//! Proof workers read monotone prefixes of the immutable original export.
//! Submission is provisional. All jobs must either check at their captured
//! frontiers or be replayed through the ordinary declaration checker.
//!
//! Each worker retains its own evaluation graph. Group related names while
//! the graph is likely to fit. For larger exports, keep neighbors together
//! in source order so they can reuse entries before the graph is retired.
//! Placement never changes which declarations a job can see.
use super::*;
use crate::check::environment::normalization::{Mode, Scope};
use crate::decode::primitive_decode::Decoder;
use crate::decode::primitive_decode::declarations::{Hint, Kind, Request};
use crate::decode::primitive_decode::ordinary_session::{Stop, Working};
use crate::resource::charged::{bytes, charged};
use crate::syntax::expressions::Expressions;
use crate::syntax::levels::OriginalScopeSummary;
use crate::syntax::levels::{Levels, OriginalUniverseScope};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Authorities {
    natural: natural::Certificate,
    native: native_natural::Certificate,
    predicates: predicates::Certificate,
    string: string::Certificate,
    finite: finite::Certificate,
    quotient: Option<quotient::Package>,
    annotation: [u32; 4],
    metadata: [usize; 2],
    epoch: u32,
}
impl Authorities {
    fn from(env: &Environment) -> Self {
        Self {
            natural: env.natural,
            native: env.native_natural,
            predicates: env.predicates,
            string: env.string,
            finite: env.finite,
            quotient: env.quotient,
            annotation: env.annotation_identity,
            epoch: env.epoch,
            metadata: [env.recursors.len(), env.rules.len()],
        }
    }
}
/// Only successful coverage of these exact original roots under the
/// declaration's parameters permits a job. It grants no typing judgment,
/// constant visibility or authority to use the declaration being checked.
#[derive(Clone, Copy)]
pub(super) struct ScopedRequest<'a, 'r>(&'a Request<'r>);

impl<'a, 'r> ScopedRequest<'a, 'r> {
    pub(super) fn check(
        work: &mut Working<'_>,
        request: &'a Request<'r>,
        summary: Option<&mut OriginalScopeSummary>,
    ) -> Result<Self, Stop> {
        let originals = [request.ty, request.value.unwrap_or(request.ty)];
        work.check_input_scope_with_summary(request.parameters, &originals, summary)?;
        Ok(Self(request))
    }

    pub(super) fn request(self) -> &'a Request<'r> {
        self.0
    }

    #[cfg(test)]
    pub(super) fn for_test(
        request: &'a Request<'r>,
        names: &Names,
        levels: &Levels,
        exprs: &Expressions,
        b: &mut Budget,
    ) -> Self {
        exprs
            .check_original_coverage(
                levels,
                names,
                request.parameters,
                &[request.ty, request.value.unwrap()],
                b,
                None,
            )
            .unwrap();
        Self(request)
    }
}

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attempt {
    Verified,
    Strategy,
    Storage,
    Work,
}

// Each job has exactly one worker. One byte records the first
// attempt and whether there was enough work to consider partitioning it.
// A retry is never a positive verdict. Only the owner may resolve it after
// the readers leave.
#[derive(Default)]
struct Completion(AtomicU8);
impl Completion {
    const VERIFIED: u8 = 1;
    const EXPENSIVE: u8 = 8;

    fn record(&self, attempt: Attempt, expensive: bool) -> Option<()> {
        let state = match attempt {
            Attempt::Verified => Self::VERIFIED,
            Attempt::Strategy => 2,
            Attempt::Storage => 3,
            Attempt::Work => 4,
        };
        let flag = if expensive && attempt != Attempt::Verified {
            Self::EXPENSIVE
        } else {
            0
        };
        self.0
            .compare_exchange(0, state | flag, Ordering::Release, Ordering::Relaxed)
            .ok()?;
        Some(())
    }
    fn verified(&self) -> bool {
        self.0.load(Ordering::Acquire) == Self::VERIFIED
    }
    fn retry(&self) -> Option<(Attempt, bool)> {
        let state = self.0.load(Ordering::Acquire);
        let reason = match state & !Self::EXPENSIVE {
            2 => Attempt::Strategy,
            3 => Attempt::Storage,
            4 => Attempt::Work,
            _ => return None,
        };
        Some((reason, state & Self::EXPENSIVE != 0))
    }
    fn repaired(&self) -> Option<()> {
        self.retry()?;
        self.0.store(Self::VERIFIED, Ordering::Release);
        Some(())
    }
}

struct Job {
    result: Completion,
    reflection: Option<std::num::NonZeroU32>,
    reuse_formation: bool,
    ordinal: u64,
    mark: crate::syntax::expressions::Watermark,
    before: u32,
    expr_end: u32,
    level_end: u32,
    name_end: u32,
    index_end: u32,
    labels: u32,
    hints: u32,
    authority: u32,
    universes: u32,
    name: NameId,
    ty: ExprId,
    body: ExprId,
}
type WorkerHandle<'scope> =
    std::thread::ScopedJoinHandle<'scope, Option<crate::resource::Snapshot>>;
charged! {
    Job => 104,
    Authorities => 920,
    OriginalUniverseScope => 2064,
    crate::resource::Snapshot => 24,
    WorkerHandle<'_> => 24,
}
impl Job {
    fn request<'a>(&self, source: &'a Environment) -> Option<Request<'a>> {
        let e = *source.entries.get(self.before as usize)?;
        let StoredKind::Ordinary(kind @ (Kind::Theorem | Kind::Definition)) = e.kind else {
            return None;
        };
        if e.name != self.name || e.type_slot != self.ty.slot() || e.value != Some(self.body) {
            return None;
        }
        Some(Request {
            kind,
            name: e.name,
            parameters: view(&source.names, e.parameters).ok()?,
            ty: self.ty,
            value: e.value,
            all: view(&source.names, e.all).ok()?,
            safety: e.safety,
            hint: match e.payload {
                Payload::Constructor { .. }
                | Payload::Inductive { .. }
                | Payload::Recursor { .. } => return None,
                Payload::None => None,
                Payload::Opaque => Some(Hint::Opaque),
                Payload::Abbrev => Some(Hint::Abbrev),
                Payload::Regular(span) => Some(Hint::Regular(view(&source.hints, span).ok()?)),
            },
        })
    }
}
#[derive(Default)]
pub(super) struct Pending {
    // Buckets select an earlier job. Reuse requires the full original type,
    // declaration kind and ordered universe parameters to match.
    statements: Vec<u32>,
    #[cfg(feature = "cache-stats")]
    occupied_statements: usize,
    jobs: Vec<Job>,
    reflections: u32,
    authorities: Vec<Authorities>,
    universes: Vec<OriginalUniverseScope>,
}
fn append<T: crate::resource::charged::Charged>(
    vec: &mut Vec<T>,
    value: T,
    b: &mut Budget,
) -> Result<(), ResourceError> {
    let len = vec.len().checked_add(1).ok_or(ResourceError::Counter)?;
    b.grow_vec(vec, len)?;
    vec.push(value);
    Ok(())
}
fn snapshot<T: crate::resource::charged::Charged + PartialEq>(
    vec: &mut Vec<T>,
    value: T,
    b: &mut Budget,
) -> Result<u32, ResourceError> {
    if vec.last() != Some(&value) {
        append(vec, value, b)?;
    }
    u32::try_from(vec.len() - 1).map_err(|_| ResourceError::Storage)
}
fn u32len(n: usize) -> Result<u32, ResourceError> {
    u32::try_from(n).map_err(|_| ResourceError::Storage)
}
// A very small body can ask the kernel to compute the answer to a
// decision procedure. Its input may live in much earlier definitions.
// A head name is only a scheduling hint. Every job still checks in full.
fn reflection(
    request: &Request<'_>,
    names: &Names,
    levels: &Levels,
    expressions: &Expressions,
    b: &mut Budget,
) -> Result<bool, ResourceError> {
    if request.kind != Kind::Theorem || !request.parameters.is_empty() {
        return Ok(false);
    }
    b.charge_work(4)?;
    let mut id = request.value.ok_or(ResourceError::Invariant)?;
    for _ in 0..3 {
        let Some((head, _)) = expressions.get(id, b)?.application_operands(b) else {
            return Ok(false);
        };
        id = head;
    }
    let crate::syntax::expressions::ExprKind::Constant(name, _) =
        expressions.get(id, b)?.kind(expressions, levels, b)?
    else {
        return Ok(false);
    };
    Ok(
        names.prefix_with_string(name, "of_decide_eq_true", b)? == Some(NameId::ANONYMOUS)
            || names.prefix_with_string(name, "of_decide_eq_false", b)? == Some(NameId::ANONYMOUS),
    )
}

// The ordering hint is independent of the proof frontier. For ordinary names,
// use the first two components. For very deep names, use a nearer ancestor
// so even a shared path of maximum depth costs at most 32 lookups per job.
fn family(mut name: NameId, names: &Names, b: &mut Budget) -> Option<NameId> {
    let mut key = name;
    for _ in 0..32 {
        b.charge_work(1).ok()?;
        let parent = names.prefix(name, b).ok()?;
        let Some(parent) = parent.filter(|&p| p != NameId::ANONYMOUS) else {
            break;
        };
        key = name;
        name = parent;
    }
    Some(key)
}

const END: u32 = u32::MAX;

#[derive(Default)]
struct Lanes {
    heads: Vec<u32>,
    // One slot per job. Bucket numbers during planning, then forward links.
    next: Vec<u32>,
}

impl Lanes {
    fn build(
        ends: &mut [u64],
        mut next: Vec<u32>,
        n: usize,
        mut job: impl FnMut(usize) -> Option<(u64, Option<std::num::NonZeroU32>)>,
    ) -> Option<Self> {
        let mut heads = Vec::new();
        heads.try_reserve_exact(n).ok()?;
        heads.resize(n, END);
        let mut total = 0u64;
        for end in &mut *ends {
            total = total.checked_add(*end)?;
            *end = total;
        }
        // Remove jobs from the right end of each bucket. The midpoint selects
        // the lane, so a large family can span lanes. Prepending in reverse
        // source order keeps each worker's declaration frontier monotone.
        for (i, slot) in next.iter_mut().enumerate().rev() {
            let (weight, reflection) = job(i)?;
            let lane = if let Some(rank) = reflection {
                (rank.get() as usize - 1) % n
            } else {
                let end = &mut ends[*slot as usize];
                *end = end.checked_sub(weight)?;
                let mid = *end + weight / 2;
                (u128::from(mid) * n as u128 / u128::from(total)) as usize
            };
            *slot = std::mem::replace(heads.get_mut(lane)?, i as u32);
        }
        Some(Self { heads, next })
    }
    fn assigned(&self, lane: usize, jobs: usize) -> impl Iterator<Item = usize> + '_ {
        let mut i = self.heads.get(lane).copied().unwrap_or(END);
        let sequential = if self.heads.is_empty() { jobs } else { 0 };
        (0..sequential).chain(std::iter::from_fn(move || {
            if i == END {
                return None;
            }
            let j = i as usize;
            i = self.next[j];
            Some(j)
        }))
    }
}

impl Pending {
    fn lanes(&self, threads: usize) -> usize {
        if self.jobs.len() < 2048 {
            1
        } else {
            threads.min(self.jobs.len())
        }
    }

    fn plan(
        &self,
        syntax: (&Names, &Levels, &Expressions),
        n: usize,
        b: &mut Budget,
    ) -> Option<Lanes> {
        match n {
            0 => return None,
            1 => return Some(Lanes::default()),
            _ => {}
        }
        let scratch = self
            .jobs
            .len()
            .checked_next_power_of_two()?
            .checked_mul(bytes::<u64>())? as u64;
        if !b.has_storage_headroom(scratch)
            || !kernel::Retention::fits_source(self.jobs.last()?.expr_end, n, b)
        {
            return self.by_range(n, b);
        }
        b.reserve(scratch).ok()?;
        let plan = self.by_namespace(syntax, n, b);
        b.release(scratch).ok()?;
        plan
    }

    // Keep temporal neighbors together when the per-lane working set
    // outlives its graph. Use the same complementary ranges as the source
    // schedule and keep decision lemmas strided by their original rank.
    fn by_range(&self, n: usize, b: &mut Budget) -> Option<Lanes> {
        let jobs = self.jobs.len();
        if jobs > END as usize {
            return None;
        }
        b.charge_work(jobs as u64 * 2 + n as u64 * 2).ok()?;
        let mut heads = Vec::new();
        heads.try_reserve_exact(n).ok()?;
        heads.resize(n, END);
        let mut next = Vec::new();
        next.try_reserve_exact(jobs).ok()?;
        next.resize(jobs, END);
        let cost = |j: &Job| u128::from(j.expr_end) + u128::from(j.ordinal) * 32;
        let total = cost(self.jobs.last()?);
        let parts = n.checked_mul(2)?;
        let mut part = parts - 1;
        let threshold = |i: usize| total * i as u128 / parts as u128;
        let mut start = threshold(part);
        for (i, j) in self.jobs.iter().enumerate().rev() {
            while cost(j) < start {
                part -= 1;
                start = threshold(part);
            }
            let lane = match j.reflection {
                Some(rank) => (rank.get() as usize - 1) % n,
                None => part.min(parts - 1 - part),
            };
            next[i] = std::mem::replace(&mut heads[lane], i as u32);
        }
        Some(Lanes { heads, next })
    }

    // A name here is a scheduling hint, never a visibility decision.
    // Charge at most one visit per new expression and one per job, even
    // if every body starts with the same deep, shared application.
    fn body_head(
        mut body: ExprId,
        limit: u32,
        levels: &Levels,
        xs: &Expressions,
        b: &mut Budget,
    ) -> Result<Option<NameId>, ResourceError> {
        use crate::syntax::expressions::ExprKind;
        for _ in 0..=limit {
            b.charge_work(1)?;
            let row = xs.get(body, b)?;
            if let Some((f, _)) = row.application_operands(b) {
                body = f;
                continue;
            }
            if let Some((_, v)) = row.lambda_operands(xs, b)? {
                body = v;
                continue;
            }
            match row.kind(xs, levels, b)? {
                ExprKind::Constant(name, _) => return Ok(Some(name)),
                ExprKind::Let(_, _, _, v, _) => body = v,
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    // Each scratch word is a family size in its low half. Use the high
    // half as a separate, direct index of earlier jobs by exact name.
    // A collision hides a possible move. It cannot create a dependency.
    fn group_singletons(
        &self,
        keys: &mut [u32],
        scratch: &mut [u64],
        levels: &Levels,
        xs: &Expressions,
        b: &mut Budget,
    ) -> Option<()> {
        let width = scratch.len() as u64;
        let bucket =
            |name: NameId| ((u64::from(name.0.wrapping_mul(0x9e37_79b9)) * width) >> 32) as usize;
        let mut start = 0;
        for (i, j) in self.jobs.iter().enumerate() {
            let limit = j.expr_end.checked_sub(start)?;
            start = j.expr_end;
            if j.reflection.is_some() {
                continue;
            }
            if scratch[keys[i] as usize] as u32 == 1
                && let Some(name) = Self::body_head(j.body, limit, levels, xs, b).ok()?
                && let Some(prior) = ((scratch[bucket(name)] >> 32) as usize).checked_sub(1)
                && self.jobs[prior].name == name
            {
                keys[i] = keys[prior];
            }
            let slot = &mut scratch[bucket(j.name)];
            *slot = (*slot & u64::from(u32::MAX)) | (((i + 1) as u64) << 32);
        }
        Some(())
    }

    fn by_namespace(
        &self,
        (names, levels, xs): (&Names, &Levels, &Expressions),
        n: usize,
        b: &mut Budget,
    ) -> Option<Lanes> {
        let len = self.jobs.len();
        let buckets = len.checked_next_power_of_two()?;
        if len > END as usize {
            return None;
        }
        b.charge_work(len as u64 * 16 + 2 * buckets as u64).ok()?;
        let mut weights = Vec::new();
        weights.try_reserve_exact(buckets).ok()?;
        weights.resize(buckets, 0u64);
        let mut keys = Vec::new();
        keys.try_reserve_exact(len).ok()?;
        let cost = |j: &Job| {
            j.ordinal
                .checked_mul(32)?
                .checked_add(u64::from(j.expr_end))
        };
        let weight = |i: usize| {
            let prior = if i == 0 { 0 } else { cost(&self.jobs[i - 1])? };
            cost(&self.jobs[i])?.checked_sub(prior)
        };
        for j in &self.jobs {
            if j.reflection.is_some() {
                keys.push(0);
                continue;
            }
            let key = family(j.name, names, b)?;
            let bucket = (u64::from(key.0.wrapping_mul(0x9e37_79b9)) * buckets as u64) >> 32;
            keys.push(bucket as u32);
            // len <= END, so the count always fits the low word.
            weights[bucket as usize] += 1;
        }
        self.group_singletons(&mut keys, &mut weights, levels, xs, b)?;
        weights.fill(0);
        for (i, &key) in keys.iter().enumerate() {
            if self.jobs[i].reflection.is_some() {
                continue;
            }
            let amount = weight(i)?;
            if amount == 0 {
                return None;
            }
            let sum = &mut weights[key as usize];
            *sum = sum.checked_add(amount)?;
        }
        Lanes::build(&mut weights, keys, n, |i| {
            Some((weight(i)?, self.jobs[i].reflection))
        })
    }
}

impl Pending {
    /// Original expression IDs enter the stream once. When both requested
    /// roots were already present, the first job that could see them often
    /// owns the original proof. Its job remains available after a bucket is
    /// replaced. Reuse still requires the complete ordinary typing premise.
    fn original_proof(
        &self,
        env: &Environment,
        request: &Request<'_>,
        budget: &mut Budget,
    ) -> Result<bool, ResourceError> {
        let body = request.value.ok_or(ResourceError::Invariant)?;
        let newest = request.ty.slot().max(body.slot());
        if self.jobs.last().is_none_or(|job| job.expr_end <= newest) {
            return Ok(false);
        }
        let work = u64::from(self.jobs.len().ilog2()) + 3 + request.parameters.len() as u64;
        if !budget.has_work_headroom(work) {
            return Ok(false);
        }
        budget.charge_work(work)?;
        let first = self.jobs.partition_point(|job| job.expr_end <= newest);
        let older = self.jobs.get(first).ok_or(ResourceError::Invariant)?;
        let same = if older.ty == request.ty && older.body == body {
            let original = older.request(env).ok_or(ResourceError::Invariant)?;
            original.kind == request.kind && original.parameters == request.parameters
        } else {
            false
        };
        cache_event!(SourceProofs, lookup(same));
        Ok(same)
    }

    pub(super) fn submit(
        &mut self,
        env: &Environment,
        work: &mut Working<'_>,
        expr_end: usize,
        ordinal: u64,
        scoped: ScopedRequest<'_, '_>,
    ) -> Result<(), ResourceError> {
        let request = scoped.request();
        let names = &*work.names;
        let levels = &*work.levels;
        let mark = work.expressions.watermark();
        let b = &mut *work.budget;
        if env.stage.is_some() || env.len() != env.entries.len() {
            return Err(ResourceError::Invariant);
        }
        if self.jobs.len() == 128 && self.statements.is_empty() {
            b.grow_vec(&mut self.statements, 65536)?;
            b.charge_work(65536)?;
            self.statements.resize(65536, 0);
        }
        let slot = (request.ty.slot().wrapping_mul(0x9e37_79b9) >> 16) as usize;
        // A dependency always points backwards. A later body may assume its
        // earlier formation only if the complete batch eventually checks.
        let mut reuse_formation = false;
        if let Some(donor) = self
            .statements
            .get(slot)
            .copied()
            .and_then(std::num::NonZeroU32::new)
        {
            let older = self
                .jobs
                .get((donor.get() - 1) as usize)
                .ok_or(ResourceError::Invariant)?;
            if older.ty == request.ty {
                let previous = older.request(env).ok_or(ResourceError::Invariant)?;
                b.charge_work(1 + request.parameters.len() as u64)?;
                if previous.kind == request.kind && previous.parameters == request.parameters {
                    if previous.value == request.value {
                        cache_event!(Donors, lookup(true));
                        return Ok(());
                    }
                    // get() above proved that the donor is already in the
                    // append-only prefix. The worker needs only that fact.
                    // Its formation premise remains conditional on the
                    // complete set of jobs succeeding, including the donor.
                    reuse_formation = true;
                }
            }
        }
        if self.original_proof(env, request, b)? {
            cache_event!(Donors, lookup(true));
            return Ok(());
        }
        cache_event!(Donors, lookup(reuse_formation));
        b.charge_work((bytes::<Authorities>() + bytes::<OriginalUniverseScope>()) as u64)?;
        let reflection = if reflection(request, names, levels, work.expressions, b)? {
            self.reflections = self
                .reflections
                .checked_add(1)
                .ok_or(ResourceError::Counter)?;
            std::num::NonZeroU32::new(self.reflections)
        } else {
            None
        };
        let authority = snapshot(&mut self.authorities, Authorities::from(env), b)?;
        let universes = if let Some(last) = self.jobs.last()
            && last.level_end as usize == levels.len()
        {
            last.universes
        } else {
            snapshot(&mut self.universes, levels.original_scope(), b)?
        };
        append(
            &mut self.jobs,
            Job {
                result: Completion::default(),
                reflection,
                reuse_formation,
                mark,
                ordinal,
                before: u32len(env.len())?,
                expr_end: u32len(expr_end)?,
                level_end: u32len(levels.len())?,
                name_end: u32len(names.len())?,
                index_end: u32len(env.by_name.len())?,
                labels: u32len(env.names.len())?,
                hints: u32len(env.hints.len())?,
                authority,
                universes,
                name: request.name,
                ty: request.ty,
                body: request.value.ok_or(ResourceError::Invariant)?,
            },
            b,
        )?;
        if let Some(cell) = self.statements.get_mut(slot) {
            #[cfg(feature = "cache-stats")]
            {
                if *cell == 0 {
                    self.occupied_statements += 1;
                } else {
                    crate::cache_stats::Cache::Donors.evict();
                }
                crate::cache_stats::Cache::Donors.admit(
                    self.occupied_statements,
                    65_536,
                    65_536 * 4,
                );
            }
            *cell = u32len(self.jobs.len())?;
        }
        Ok(())
    }
    pub(super) fn verify(
        self,
        env: &Environment,
        decoder: &mut Decoder,
        policy: crate::AxiomPolicy,
        threads: usize,
        b: &mut Budget,
    ) -> bool {
        let allocation = self.statements.capacity() as u64 * bytes::<u32>() as u64
            + self.jobs.capacity() as u64 * bytes::<Job>() as u64
            + self.authorities.capacity() as u64 * bytes::<Authorities>() as u64
            + self.universes.capacity() as u64 * bytes::<OriginalUniverseScope>() as u64;
        let checked = self.verify_all(env, decoder, policy, threads, b);
        drop(self);
        b.release(allocation).is_ok() && checked == Some(true)
    }
    fn verify_all(
        &self,
        env: &Environment,
        decoder: &mut Decoder,
        policy: crate::AxiomPolicy,
        threads: usize,
        b: &mut Budget,
    ) -> Option<bool> {
        if self.jobs.is_empty() {
            return Some(true);
        }
        let n = self.lanes(threads);
        let links = if n == 1 {
            0
        } else {
            self.jobs.len().checked_add(n)?
        };
        let control =
            links
                .checked_mul(bytes::<u32>())?
                .checked_add(n.checked_mul(
                    bytes::<crate::resource::Snapshot>() + bytes::<WorkerHandle<'_>>(),
                )?)?;
        let control = u64::try_from(control).ok()?;
        b.reserve(control).ok()?;
        let result = self.verify_partition(env, decoder, policy, n, threads, b);
        b.release(control).ok()?;
        result
    }

    fn verify_partition(
        &self,
        env: &Environment,
        decoder: &mut Decoder,
        policy: crate::AxiomPolicy,
        n: usize,
        threads: usize,
        b: &mut Budget,
    ) -> Option<bool> {
        let order = self.plan(decoder.syntax(), n, b)?;
        let mut peak = 0u64;
        let mut work = 0u64;
        let syntax = decoder.syntax();
        let lanes = &order;
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            handles.try_reserve_exact(n).ok()?;
            let mut complete = true;
            for id in 0..n {
                let Some(budget) = b.worker_budget(n as u64) else {
                    complete = false;
                    break;
                };
                let handle = std::thread::Builder::new()
                    .stack_size(kernel::CHECK_STACK)
                    .spawn_scoped(scope, move || {
                        #[cfg(feature = "cache-stats")]
                        let _flush = crate::cache_stats::Worker;
                        self.worker(lanes.assigned(id, self.jobs.len()), env, syntax, budget)
                    })
                    .ok();
                if let Some(handle) = handle {
                    handles.push(handle);
                } else {
                    complete = false;
                    break;
                }
            }
            for handle in handles {
                if let Some(result) = handle.join().ok().flatten() {
                    peak = peak.checked_add(result.peak_live_capacity_bytes)?;
                    work = work.checked_add(result.work_charged)?;
                } else {
                    complete = false;
                }
            }
            complete.then_some(())
        })?;
        b.charge_work(work).ok()?;
        b.reserve(peak).ok()?;
        b.release(peak).ok()?;
        drop(order);
        b.charge_work(self.jobs.len() as u64).ok()?;
        let first = self.verified_prefix();
        if first == self.jobs.len() {
            return Some(true);
        }
        let checked = b.progress().checked_declarations;
        let completed = self.repair(first, env, decoder, policy, threads, b);
        b.checked_declarations(checked);
        completed
    }
    fn verified_prefix(&self) -> usize {
        self.jobs.iter().take_while(|j| j.result.verified()).count()
    }

    fn repair(
        &self,
        first: usize,
        source: &Environment,
        decoder: &mut Decoder,
        policy: crate::AxiomPolicy,
        threads: usize,
        b: &mut Budget,
    ) -> Option<bool> {
        let mut env = Environment::default();
        for index in (first..self.jobs.len()).rev() {
            let job = &self.jobs[index];
            if job.result.verified() {
                continue;
            }
            let (_, expensive) = job.result.retry()?;
            let authority = self.authorities.get(job.authority as usize)?;
            let universes = self.universes.get(job.universes as usize)?;
            // All workers have joined. Visit frontiers in reverse order.
            // The decoder rewinds, but no declaration table is modified.
            env.borrow_prefix(source, job, Some(authority), b).ok()?;
            decoder
                .restore_original_prefix(
                    job.mark,
                    job.name_end as usize,
                    job.level_end as usize,
                    universes,
                    b,
                )
                .ok()?;
            let request = job.request(source)?;
            // A small batch can still contain a single expensive proof. The
            // whole thread allowance is available after the outer join.
            // The restored prefix ends just before the current declaration.
            // Read its own mark from the source row matched by job.request.
            let raw_imax_rebuild = source.raw_universe(job.before);
            if !raw_imax_rebuild && expensive && threads > 1 {
                let scope = Scope {
                    formation: None,
                    parameters: request.parameters,
                    before: env.len(),
                    mode: Mode::Safe,
                    expression_end: job.expr_end as usize,
                    level_end: job.level_end as usize,
                };
                let previous = index.checked_sub(1).map_or(0, |i| self.jobs[i].expr_end);
                if kernel::check_parts(
                    &env,
                    &request,
                    &scope,
                    decoder.syntax(),
                    previous,
                    threads,
                    b,
                )? {
                    job.result.repaired()?;
                    continue;
                }
            }
            if super::validation::State::verify_original_declaration(
                &env,
                &request,
                raw_imax_rebuild,
                job.ordinal,
                decoder,
                b,
                policy,
            )
            .ok()?
            .is_some()
            {
                return Some(false);
            }
            job.result.repaired()?;
        }
        env.retire(b).ok()?;
        Some(true)
    }
    fn worker(
        &self,
        indices: impl Iterator<Item = usize>,
        source: &Environment,
        syntax: (&Names, &Levels, &Expressions),
        mut b: Budget,
    ) -> Option<crate::resource::Snapshot> {
        let anchor = 0u8;
        let mut env = Environment::default();
        let mut levels = Levels::worker();
        let mut last_universes = None;
        let mut last_authority = None;
        let mut retention = kernel::Retention::default();
        let mut lane = kernel::Lane::default();
        lane.set_stack_base(&anchor);
        for index in indices {
            let job = &self.jobs[index];
            let authority = self.authorities.get(job.authority as usize)?;
            let universes = self.universes.get(job.universes as usize)?;
            let names = Names::try_from((syntax.0, job.name_end as usize)).ok()?;
            let change = (last_universes != Some(job.universes)).then_some(universes);
            // The private no-rule memo can still grow with the name index.
            // Retire the optional graph before retrying the same frontier.
            let mut previous_graph = retention.has_published_graph();
            loop {
                let advance = levels
                    .advance_original(job.level_end as usize, syntax.1, change)
                    .and_then(|()| {
                        env.borrow_prefix(
                            source,
                            job,
                            (last_authority != Some(job.authority)).then_some(authority),
                            &mut b,
                        )
                    });
                match advance {
                    Ok(()) => break,
                    Err(ResourceError::Storage) if previous_graph => {
                        retention.retire(&mut b).ok()?;
                        previous_graph = false;
                    }
                    Err(_) => return None,
                }
            }
            last_universes = Some(job.universes);
            last_authority = Some(job.authority);
            // Sensitive originals cannot enter the graph queue. If admission
            // and publication ever disagree, abandon this parallel attempt.
            if source.raw_universe(job.before) {
                return None;
            }
            let request = job.request(source)?;
            let scope = Scope {
                formation: None,
                parameters: request.parameters,
                before: env.len(),
                mode: Mode::Safe,
                expression_end: job.expr_end as usize,
                level_end: job.level_end as usize,
            };
            // Optional results from earlier jobs can exhaust this worker's
            // private allowance. Retry this exact declaration once with the
            // graph retired. The source, scope and remaining work are identical.
            let mut retry_cold = retention.has_published_graph();
            let start = b.snapshot().work_charged;
            let attempt = loop {
                // Job::request recovered both exact roots and the original
                // parameter slice from the job's own committed entry.
                match kernel::frozen_declaration(
                    &env,
                    ScopedRequest(&request),
                    &scope,
                    &names,
                    syntax.2,
                    &mut levels,
                    &mut b,
                    &mut retention,
                    &mut lane,
                    job.reuse_formation,
                ) {
                    Ok(true) => break Attempt::Verified,
                    Ok(false) => break Attempt::Strategy,
                    Err(e) if e == ResourceError::Storage.into() && retry_cold => {
                        retention.retire(&mut b).ok()?;
                        retry_cold = false;
                    }
                    Err(e) if e == ResourceError::Storage.into() => break Attempt::Storage,
                    Err(e) if e == ResourceError::Work.into() => break Attempt::Work,
                    Err(_) => return None,
                }
            };
            if attempt == Attempt::Verified {
                retention.take_checked_judgment();
                retention.publish();
            } else {
                retention.retire(&mut b).ok()?;
            }
            job.result.record(
                attempt,
                b.snapshot().work_charged - start >= kernel::MAX_STEPS,
            )?;
        }
        retention.retire(&mut b).ok()?;
        Some(b.snapshot())
    }
}
impl<'source> Environment<'source> {
    // The scope joins all workers before the decoder can rewind any
    // table. A canonical slot may have been filled by a later job, so
    // readers must also check the encoded declaration against before.
    fn borrow_prefix(
        &mut self,
        source: &'source Self,
        job: &Job,
        changed: Option<&Authorities>,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        let words = (job.index_end as usize).div_ceil(64);
        b.grow_vec(&mut self.no_rule, words)?;
        self.no_rule.resize_with(words, Default::default);
        self.entries = source.entries.prefix(job.before as usize)?;
        self.by_name = source.by_name.prefix(job.index_end as usize)?;
        self.names = source.names.prefix(job.labels as usize)?;
        self.hints = source.hints.prefix(job.hints as usize)?;
        // Reuse the worker's scalar certificates while the captured
        // authority version (including both metadata ends) is unchanged.
        if let Some(a) = changed {
            let [recursors, rules] = a.metadata;
            self.recursors = source.recursors.prefix(recursors)?;
            self.rules = source.rules.prefix(rules)?;
            self.install_authorities(job, a);
        } else {
            self.committed = job.before;
        }
        Ok(())
    }
    fn install_authorities(&mut self, job: &Job, a: &Authorities) {
        self.natural = a.natural;
        self.native_natural = a.native;
        self.string = a.string;
        self.predicates = a.predicates;
        self.finite = a.finite;
        self.quotient = a.quotient;
        self.annotation_identity = a.annotation;
        self.epoch = a.epoch;
        self.committed = job.before;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::names::Component;

    #[test]
    fn unassigned_slots_are_not_repairs_and_retries_are_not_successes() {
        let results: [Completion; 4] = Default::default();
        let prefix = || results.iter().take_while(|r| r.verified()).count();
        results[3].record(Attempt::Verified, true).unwrap();
        assert_eq!(prefix(), 0);
        assert_eq!(results[0].repaired(), None);
        results[0].record(Attempt::Verified, false).unwrap();
        assert_eq!(prefix(), 1);
        for (slot, reason) in results[1..3].iter().zip([Attempt::Work, Attempt::Storage]) {
            slot.record(reason, true).unwrap();
            assert_eq!(slot.retry(), Some((reason, true)));
            assert_eq!(slot.record(Attempt::Verified, false), None);
        }
        results[2].repaired().unwrap();
        assert_eq!(prefix(), 1);
        results[1].repaired().unwrap();
        assert_eq!(prefix(), 4);
        assert_eq!(results[1].repaired(), None);
    }

    #[test]
    fn pressure_restores_complementary_ranges_even_on_boundary_ties() {
        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let name = names
            .append(NameId::ANONYMOUS, Component::String("a"), &mut b)
            .unwrap();
        let mark = Expressions::default().watermark();
        let mut pending = Pending::default();
        for i in 0..2048 {
            if i == 2047 {
                assert_eq!(pending.lanes(4), 1);
            }
            pending.jobs.push(Job {
                result: Completion::default(),
                reflection: None,
                reuse_formation: false,
                ordinal: i + 1,
                mark,
                before: 0,
                expr_end: if i < 1024 { 1 } else { 2 },
                level_end: 0,
                name_end: 0,
                index_end: 0,
                labels: 0,
                hints: 0,
                authority: 0,
                universes: 0,
                name,
                ty: ExprId::from_stored_original(0),
                body: ExprId::from_stored_original(0),
            });
        }
        assert_eq!(pending.lanes(4), 4);
        let levels = Levels::new(&mut b).unwrap();
        let xs = Expressions::default();
        let normal = pending.plan((&names, &levels, &xs), 4, &mut b).unwrap();
        assert!(normal.assigned(0, 2048).eq(0..512));
        // Even a batch with two expressions can require a large
        // histogram. Deny just the temporary storage for that histogram.
        let available =
            crate::resource::profile::MANAGED_LIVE_BYTES - b.snapshot().live_capacity_bytes;
        b.reserve(available - (2048 * 8 - 1)).unwrap();
        let tight = pending.plan((&names, &levels, &xs), 4, &mut b).unwrap();
        let cost = |j: &Job| u128::from(j.expr_end) + 32 * u128::from(j.ordinal);
        let total = cost(pending.jobs.last().unwrap());
        assert_eq!(cost(&pending.jobs[1023]), total / 2);
        let boundary = |i: usize| {
            if i == 8 {
                pending.jobs.len()
            } else {
                pending
                    .jobs
                    .partition_point(|j| cost(j) < total * i as u128 / 8)
            }
        };
        for i in 0..4 {
            let expected = (boundary(i)..boundary(i + 1)).chain(boundary(7 - i)..boundary(8 - i));
            assert!(tight.assigned(i, 2048).eq(expected));
        }
    }

    #[test]
    fn singleton_producers_respect_scope_and_do_not_split_families() {
        use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};
        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let ids = ["a", "b", "c", "d", "e", "f", "g"].map(|s| {
            names
                .append(NameId::ANONYMOUS, Component::String(s), &mut b)
                .unwrap()
        });
        let levels = Levels::new(&mut b).unwrap();
        let mut xs = Expressions::default();
        let mut push = |kind| xs.append(kind, &levels, &names, &mut b).unwrap();
        let a = push(Constant(ids[0], &[]));
        let later = push(Constant(ids[6], &[]));
        let v = push(Bound(0));
        let call = push(App(a, v));
        let body = push(Lambda(NameId::ANONYMOUS, a, call, Explicit));
        let c = push(Constant(ids[2], &[]));
        let d = push(Constant(ids[3], &[]));
        assert_eq!(
            Pending::body_head(body, 1, &levels, &xs, &mut b).unwrap(),
            None
        );
        assert_eq!(
            Pending::body_head(body, 2, &levels, &xs, &mut b).unwrap(),
            Some(ids[0])
        );
        let mut pending = Pending::default();
        for (i, body) in [later, later, body, c, d, d, a].into_iter().enumerate() {
            pending.jobs.push(Job {
                result: Completion::default(),
                reflection: if i == 4 {
                    std::num::NonZeroU32::new(1)
                } else {
                    None
                },
                reuse_formation: false,
                ordinal: i as u64 + 1,
                mark: xs.watermark(),
                before: 0,
                expr_end: 8 * (i as u32 + 1),
                level_end: 0,
                name_end: 0,
                index_end: 0,
                labels: 0,
                hints: 0,
                authority: 0,
                universes: 0,
                name: ids[i],
                ty: a,
                body,
            });
        }
        let mut bins = [0u64; 16];
        let mut keys = [0, 1, 2, 3, 0, 5, 5];
        bins[..6].copy_from_slice(&[1, 1, 1, 1, 0, 2]);
        pending
            .group_singletons(&mut keys, &mut bins, &levels, &xs, &mut b)
            .unwrap();
        // Two forward references cannot move. The next jobs form a
        // chain headed by a. Reflections and multiple users keep their keys.
        assert_eq!(keys, [0, 1, 0, 0, 0, 5, 5]);
    }

    #[test]
    fn namespace_hints_bound_work_on_shared_deep_paths() {
        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let mut name = NameId::ANONYMOUS;
        assert_eq!(family(name, &names, &mut b), Some(name));
        let mut path = Vec::new();
        for _ in 0..100 {
            name = names.append(name, Component::String("A"), &mut b).unwrap();
            path.push(name);
        }
        for (i, expected) in [(0, 0), (1, 1), (2, 1), (31, 1), (99, 68)] {
            let before = b.snapshot().work_charged;
            assert_eq!(family(path[i], &names, &mut b), Some(path[expected]));
            assert!(b.snapshot().work_charged - before <= 32);
        }
        let single = Lanes::default();
        assert!(single.assigned(0, 100).eq(0..100));
    }

    #[test]
    fn namespace_partition_preserves_frontiers_and_unique_ownership() {
        const JOBS: usize = 9;
        for n in [1, 2, 3, 4, 8, JOBS] {
            for mask in 0..(1usize << JOBS) {
                let mut weights = [0; 4];
                let mut rank = 0;
                let mut jobs = Vec::new();
                let mut keys = Vec::new();
                for i in 0..JOBS {
                    let slot = i % 4;
                    let w = (i + 1) as u64;
                    let special = if mask & (1 << i) != 0 {
                        rank += 1;
                        std::num::NonZeroU32::new(rank)
                    } else {
                        weights[slot] += w;
                        None
                    };
                    keys.push(slot as u32);
                    jobs.push((w, special));
                }
                let order = Lanes::build(&mut weights, keys, n, |i| Some(jobs[i])).unwrap();
                let mut owners = [None; JOBS];
                for lane in 0..n {
                    let mut last = None;
                    for index in order.assigned(lane, JOBS) {
                        assert!(last < Some(index));
                        last = Some(index);
                        assert!(owners[index].replace(lane).is_none());
                    }
                }
                for (i, owner) in owners.into_iter().enumerate() {
                    assert!(owner.is_some());
                    if let Some(r) = jobs[i].1 {
                        assert_eq!(owner, Some((r.get() as usize - 1) % n));
                    }
                }
            }
        }
    }

    #[test]
    fn later_binding_in_an_existing_name_slot_is_invisible() {
        let mut budget = Budget::new();
        let mut names = Names::new(&mut budget).unwrap();
        let future = names
            .append(NameId::ANONYMOUS, Component::String("future"), &mut budget)
            .unwrap();
        let key = names.summary(future, &mut budget).unwrap().canonical as usize;
        let mut source = Environment::default();
        let index = source.by_name.owned().unwrap();
        index.resize(key + 2, 0);
        index[key] = 1;
        // The decoder has since published the first declaration. Even an
        // in-bounds name now resolving to it must still look absent here.
        let reader = Environment {
            by_name: source.by_name.prefix(key + 2).unwrap(),
            ..Environment::default()
        };
        assert_eq!(reader.by_name.as_ptr(), source.by_name.as_ptr());
        assert_eq!(reader.by_name.capacity(), 0);
        assert!(
            reader
                .lookup(future, 0, &names, &mut budget)
                .unwrap()
                .is_none()
        );
        assert!(reader.lookup(future, 1, &names, &mut budget).is_err());
    }
}
