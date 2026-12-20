//! Bounded completed original theorem judgments in one State/Decoder.
//! A theorem stores T : Prop and p : T. A safe singleton definition stores
//! only that T is a type and v : T. It grants no declaration installation, name,
//! policy, metadata or whole-input verdict. Original syntax and committed names
//! cannot be recycled/rebound in this owner; extension preserves these judgments.
use crate::check::environment::{Environment, StoredKind, frozen::ScopedRequest, view};
use crate::decode::primitive_decode::declarations::{Kind, Request, Safety};
use crate::decode::primitive_decode::ordinary_session::{Stop, Working};
use crate::resource::{Budget, ResourceError};
use crate::syntax::levels::OriginalScopeSummary;

const ADMISSION: u64 = 4096;

/// Borrowed for one ordinary declaration transaction. The committed index
/// stores only a producer slot; it verifies this whole list against the
/// immutable producer before granting any typing premise.
#[derive(Clone, Copy)]
pub(super) struct RequestKey<'a> {
    kind: Kind,
    ty: u32,
    value: u32,
    policy: u8,
    parameters: &'a [crate::syntax::levels::NameId],
}
impl<'a> RequestKey<'a> {
    // The State/Decoder pair owns these original source IDs for one run.
    // No generated source, ValueId, local context or shortened hash is stored.
    fn original(request: &Request<'a>, policy: crate::AxiomPolicy) -> Option<Self> {
        if !(request.kind == Kind::Theorem
            || (request.kind == Kind::Definition && request.all == [request.name]))
            || request.safety != Safety::Safe
        {
            return None;
        }
        Some(Self {
            kind: request.kind,
            ty: request.ty.slot(),
            value: request.value?.slot(),
            parameters: request.parameters,
            policy: match policy {
                crate::AxiomPolicy::ExcludeNativeMarked => 0,
                crate::AxiomPolicy::AllowAllDeclaredAxioms => 1,
            },
        })
    }
}

pub(super) enum Obligation<'a, 'r> {
    Reused,
    Check(ScopedRequest<'a, 'r>, Option<RequestKey<'r>>),
}

const WAYS: usize = 8;
const MAX_WORDS: usize = 1 << 19;

#[derive(Default)]
pub(super) struct RootJudgments {
    poisoned: bool,
    words: Vec<u32>,
    #[cfg(feature = "cache-stats")]
    occupied: usize,
    pending: Option<(usize, u32)>,
}

impl RootJudgments {
    fn start(key: RequestKey<'_>, words: usize) -> usize {
        Self::bucket(key.ty, key.value, words)
    }

    fn bucket(ty: u32, value: u32, words: usize) -> usize {
        let mut hash = value ^ ty.wrapping_mul(0x9e37_79b9);
        hash ^= hash >> 16;
        hash = hash.wrapping_mul(0x85eb_ca6b);
        ((hash ^ (hash >> 13)) as usize & (words / WAYS - 1)) * WAYS
    }

    /// Resolve the typing obligation without granting permission to publish.
    /// Only an installed definition with the same original roots, parameters
    /// and policy can also discharge the scope check.
    pub(super) fn obligation<'a, 'r>(
        &mut self,
        request: &'a Request<'r>,
        policy: Option<crate::AxiomPolicy>,
        environment: &Environment,
        work: &mut Working<'_>,
        summary: Option<&mut OriginalScopeSummary>,
    ) -> Result<Obligation<'a, 'r>, Stop> {
        if self.poisoned || self.pending.is_some() {
            self.finish(false);
            return Err(Stop::Resource(ResourceError::Invariant));
        }
        let key = policy.and_then(|p| RequestKey::original(request, p));
        let Some(key) = key else {
            return Ok(Obligation::Check(
                ScopedRequest::check(work, request, summary)?,
                None,
            ));
        };
        if self.words.is_empty() {
            let scoped = ScopedRequest::check(work, request, summary)?;
            cache_event!(Producers, lookup(false));
            return Ok(Obligation::Check(scoped, Some(key)));
        }

        // No committed row or cache entry can change during scope checking.
        // On an early miss, defer both its charge and any error until scope
        // succeeds. Only the bounded definition probe may run speculatively.
        let charge = Self::lookup_work(key)?;
        let early = (key.kind == Kind::Definition
            && key.parameters.len() <= 4
            && work.budget.has_work_headroom(charge))
        .then(|| self.find(key, environment));
        if let Some(Ok(Some(found))) = early {
            work.budget.charge_work(charge)?;
            self.refresh(found);
            return Ok(Obligation::Reused);
        }
        let scoped = ScopedRequest::check(work, request, summary)?;
        work.budget.charge_work(charge)?;
        if let Some(found) = early.unwrap_or_else(|| self.find(key, environment))? {
            self.refresh(found);
            return Ok(Obligation::Reused);
        }
        Ok(Obligation::Check(scoped, Some(key)))
    }

    fn lookup_work(key: RequestKey<'_>) -> Result<u64, ResourceError> {
        // Bound every full slice comparison before inspecting the bucket.
        let names =
            u64::try_from(key.parameters.len().max(4)).map_err(|_| ResourceError::Counter)?;
        names
            .checked_add(1 + u64::from(key.kind == Kind::Definition))
            .and_then(|work| work.checked_mul(WAYS as u64))
            .and_then(|work| work.checked_add(1))
            .ok_or(ResourceError::Counter)
    }

    fn refresh(&mut self, (start, way): (usize, usize)) {
        self.words[start..=start + way].rotate_right(1);
    }

    fn find(
        &self,
        key: RequestKey<'_>,
        environment: &Environment,
    ) -> Result<Option<(usize, usize)>, ResourceError> {
        let start = Self::start(key, self.words.len());
        let set = self
            .words
            .get(start..start + WAYS)
            .ok_or(ResourceError::Invariant)?;
        for (i, &word) in set.iter().enumerate() {
            if word == 0 {
                break;
            }
            let slot = ((word >> 1) as usize)
                .checked_sub(1)
                .ok_or(ResourceError::Invariant)?;
            if slot >= environment.len() {
                return Err(ResourceError::Invariant);
            }
            if word & 1 != u32::from(key.policy) {
                continue;
            }
            let entry = environment
                .entries
                .get(slot)
                .ok_or(ResourceError::Invariant)?;
            if !matches!(
                entry.kind,
                StoredKind::Ordinary(Kind::Theorem | Kind::Definition)
            ) || entry.safety != Safety::Safe
            {
                return Err(ResourceError::Invariant);
            }
            // Definition producers are ordinary safe singletons at preparation.
            // Re-read their committed group before using the saved typing premise.
            if entry.kind == StoredKind::Ordinary(key.kind)
                && entry.type_slot == key.ty
                && entry.value.is_some_and(|v| v.slot() == key.value)
                && view(&environment.names, entry.parameters)? == key.parameters
                && (key.kind != Kind::Definition
                    || view(&environment.names, entry.all)? == [entry.name])
            {
                cache_event!(Producers, lookup(true));
                return Ok(Some((start, i)));
            }
        }
        cache_event!(Producers, lookup(false));
        Ok(None)
    }

    fn relocate(&mut self, width: usize, environment: &Environment) -> Result<(), ResourceError> {
        let committed = environment
            .entries
            .get(..environment.len())
            .ok_or(ResourceError::Invariant)?;
        for old in (0..width).step_by(WAYS) {
            let mut previous = [0; WAYS];
            previous.copy_from_slice(&self.words[old..old + WAYS]);
            self.words[old..old + WAYS].fill(0);
            let mut occupied = [0; 2];
            for word in previous {
                if word == 0 {
                    break;
                }
                let slot = ((word >> 1) as usize)
                    .checked_sub(1)
                    .ok_or(ResourceError::Invariant)?;
                let entry = committed.get(slot).ok_or(ResourceError::Invariant)?;
                let value = entry.value.ok_or(ResourceError::Invariant)?;
                let new = Self::bucket(entry.type_slot, value.slot(), self.words.len());
                // Enlarging the mask preserves the old low bits. Each old
                // set owns these destinations exclusively, including itself.
                if new & (width - 1) != old {
                    return Err(ResourceError::Invariant);
                }
                let count = &mut occupied[usize::from(new >= width)];
                self.words[new + *count] = word;
                *count += 1;
            }
        }
        Ok(())
    }

    pub(super) fn prepare(
        &mut self,
        key: Option<RequestKey<'_>>,
        work: u64,
        environment: &Environment,
        budget: &mut Budget,
    ) -> Result<(), ResourceError> {
        if self.poisoned || self.pending.is_some() {
            self.finish(false);
            return Err(ResourceError::Invariant);
        }
        let Some(key) = key else { return Ok(()) };
        let slot = environment.len();
        let Some(address) = u32::try_from(slot)
            .ok()
            .and_then(|n| n.checked_add(1))
            .and_then(|n| n.checked_mul(2))
        else {
            return Ok(());
        };
        if self.words.is_empty()
            && (key.kind != Kind::Theorem || key.parameters.len() > 4 || work < ADMISSION)
        {
            return Ok(());
        }
        // The declaration count includes deferred proofs that never
        // enter this index. Only a full bucket needs more space. Split
        // once per insertion even if all the producers still collide.
        let width = self.words.len();
        let grow = if width == 0 {
            true
        } else {
            budget.charge_work(1)?;
            width < MAX_WORDS && self.words[Self::start(key, width) + WAYS - 1] != 0
        };
        if grow {
            let words = (2 * width).max(WAYS);
            budget.charge_work((words - width + 5 * width) as u64)?;
            budget.grow_vec(&mut self.words, words)?;
            self.words.resize(words, 0);
            if width != 0
                && let Err(error) = self.relocate(width, environment)
            {
                self.poisoned = true;
                return Err(error);
            }
        }
        budget.charge_work(WAYS as u64)?;
        self.pending = Some((
            Self::start(key, self.words.len()),
            address | u32::from(key.policy),
        ));
        Ok(())
    }

    pub(super) fn finish(&mut self, installed: bool) {
        self.poisoned |= !installed && self.pending.is_some();
        if let Some((start, word)) = self.pending.take()
            && installed
        {
            #[cfg(feature = "cache-stats")]
            {
                if self.words[start + WAYS - 1] == 0 {
                    self.occupied += 1;
                } else {
                    crate::cache_stats::Cache::Producers.evict();
                }
                crate::cache_stats::Cache::Producers.admit(
                    self.occupied,
                    self.words.len(),
                    self.words.capacity() as u64 * 4,
                );
            }
            let set = &mut self.words[start..start + WAYS];
            // Slot zero holds the most recently confirmed producer. Seed an
            // empty set with its first installation to keep all eight slots
            // usable and the occupied prefix dense before the first hit.
            let at = usize::from(set[0] != 0);
            set[at..].rotate_right(1);
            set[at] = word;
        }
    }

    pub(super) fn retire(&mut self, budget: &mut Budget) -> Result<(), ResourceError> {
        #[cfg(feature = "cache-stats")]
        {
            self.occupied = 0;
        }
        self.poisoned = false;
        self.pending = None;
        let words = std::mem::take(&mut self.words);
        let bytes = words.capacity() as u64 * 4;
        drop(words);
        if bytes > 0 {
            budget.release(bytes)?
        }
        Ok(())
    }
}

#[test]
fn costly_theorems_use_the_exact_committed_producer() {
    use crate::syntax::{
        expressions::ExprId,
        levels::NameId,
        names::{Component, Names},
    };

    // Storage test. Identical roots select the same set regardless of
    // policy, declaration kind and parameter order. None may be ignored.
    let mut budget = Budget::new();
    let mut names = Names::new(&mut budget).unwrap();
    let [name, u, v] = ["producer", "u", "v"].map(|s| {
        names
            .append(NameId::ANONYMOUS, Component::String(s), &mut budget)
            .unwrap()
    });
    let req = Request {
        kind: Kind::Theorem,
        name,
        parameters: &[u, v],
        ty: ExprId::from_stored_original(1),
        value: Some(ExprId::from_stored_original(2)),
        all: &[name],
        safety: Safety::Safe,
        hint: None,
    };
    let key = RequestKey::original(&req, crate::AxiomPolicy::ExcludeNativeMarked).unwrap();
    let mut cache = RootJudgments::default();
    let mut env = Environment::default();
    cache
        .prepare(Some(key), 1 << 20, &env, &mut budget)
        .unwrap();
    env.publish_validated(&req, &names, &mut budget).unwrap();
    assert_eq!(cache.find(key, &env), Ok(None));
    cache.finish(true);
    assert!(cache.find(key, &env).unwrap().is_some());
    for other in [
        RequestKey {
            parameters: &[v, u],
            ..key
        },
        RequestKey {
            kind: Kind::Definition,
            ..key
        },
        RequestKey {
            policy: key.policy ^ 1,
            ..key
        },
    ] {
        assert_eq!(cache.find(other, &env), Ok(None));
    }
    // The ninth producer splits the first eight entries between two
    // sets. Relocation can expose only previously committed producers.
    for i in 1..=WAYS {
        let label = format!("thm{i}");
        let name = names
            .append(NameId::ANONYMOUS, Component::String(&label), &mut budget)
            .unwrap();
        let value = key.value + i as u32;
        let next = RequestKey { value, ..key };
        let request = Request {
            name,
            all: &[name],
            value: Some(ExprId::from_stored_original(value)),
            hint: None,
            ..req
        };
        cache
            .prepare(Some(next), 1 << 20, &env, &mut budget)
            .unwrap();
        env.publish_validated(&request, &names, &mut budget)
            .unwrap();
        assert_eq!(cache.find(next, &env), Ok(None));
        cache.finish(true);
    }
    assert_eq!(cache.words.len(), 2 * WAYS);
    for value in key.value..=key.value + WAYS as u32 {
        assert!(
            cache
                .find(RequestKey { value, ..key }, &env)
                .unwrap()
                .is_some()
        );
    }
    cache.retire(&mut budget).unwrap();
}
