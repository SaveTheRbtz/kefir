//! Proof workers read monotone prefixes of the immutable original export.
//! Submission is provisional. All jobs must either check at their captured
//! frontiers or be replayed through the ordinary declaration checker.
//!
//! Each job owns its completion. A worker can prove the judgment or leave
//! an explicit retry. Neither seeing a later result nor a worker exiting
//! constitutes evidence for an unfinished job.
use super::*;
use crate::syntax::column::Column;
mod pipeline;
use crate::check::environment::normalization::{Mode, Scope};
use crate::decode::primitive_decode::Decoder;
use crate::decode::primitive_decode::declarations::{Hint, Kind, Request};
use crate::decode::primitive_decode::ordinary_session::{Stop, Working};
use crate::resource::charged::{bytes, charged};
use crate::syntax::expressions::Expressions;
use crate::syntax::levels::OriginalScopeSummary;
use crate::syntax::levels::{Levels, OriginalUniverseScope};
pub(in crate::check::environment) use pipeline::Pipeline;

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

// The column stores rows without destructors. One byte records the first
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
    formed_by: Option<std::num::NonZeroU32>,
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
    verified: usize,
    // Buckets select an earlier job. Reuse requires the full original type,
    // declaration kind and ordered universe parameters to match.
    statements: Vec<u32>,
    #[cfg(feature = "cache-stats")]
    occupied_statements: usize,
    jobs: Column<'static, Job>,
    authorities: Column<'static, Authorities>,
    universes: Column<'static, OriginalUniverseScope>,
}
fn append<T: crate::resource::charged::Charged>(
    vec: &mut Column<'static, T>,
    value: T,
    b: &mut Budget,
) -> Result<(), ResourceError> {
    let len = vec.len().checked_add(1).ok_or(ResourceError::Counter)?;
    vec.grow(b, len)?;
    vec.push(value);
    Ok(())
}
fn snapshot<T: crate::resource::charged::Charged + Copy + PartialEq>(
    vec: &mut Column<'static, T>,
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
        let first = self
            .jobs
            .as_slice()
            .partition_point(|job| job.expr_end <= newest);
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
        let mut formed_by = None;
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
                    formed_by = Some(donor);
                }
            }
        }
        if self.original_proof(env, request, b)? {
            cache_event!(Donors, lookup(true));
            return Ok(());
        }
        cache_event!(Donors, lookup(formed_by.is_some()));
        b.charge_work((bytes::<Authorities>() + bytes::<OriginalUniverseScope>()) as u64)?;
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
                formed_by,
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
    fn advance(&mut self) {
        while self
            .jobs
            .get(self.verified)
            .is_some_and(|j| j.result.verified())
        {
            self.verified += 1;
        }
        #[cfg(test)]
        crate::run::LAST_VERIFIED.set(self.verified);
    }
    pub(super) fn verify(
        mut self,
        env: &Environment,
        decoder: &mut Decoder,
        policy: crate::AxiomPolicy,
        threads: usize,
        b: &mut Budget,
    ) -> bool {
        let allocation = self.allocation();
        let checked = b.progress().checked_declarations;
        self.advance();
        let ok = self.verified == self.jobs.len()
            || (self.repair(env, decoder, policy, threads, b).is_some() && {
                self.advance();
                self.verified == self.jobs.len()
            });
        b.checked_declarations(checked);
        drop(self);
        b.release(allocation).is_ok() && ok
    }
    pub(super) fn allocation(&self) -> u64 {
        self.statements.capacity() as u64 * bytes::<u32>() as u64
            + self.jobs.capacity() as u64 * bytes::<Job>() as u64
            + self.authorities.capacity() as u64 * bytes::<Authorities>() as u64
            + self.universes.capacity() as u64 * bytes::<OriginalUniverseScope>() as u64
    }
    fn repair(
        &self,
        source: &Environment,
        decoder: &mut Decoder,
        policy: crate::AxiomPolicy,
        threads: usize,
        b: &mut Budget,
    ) -> Option<()> {
        let mut env = Environment::default();
        for index in (self.verified..self.jobs.len()).rev() {
            let job = self.jobs.get(index)?;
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
                return None;
            }
            job.result.repaired()?;
        }
        env.retire(b).ok()
    }
    fn worker(
        &self,
        indices: impl Iterator<Item = usize>,
        source: &Environment,
        syntax: (&Names, &Levels, &Expressions),
        worker: &mut Worker,
    ) -> Option<()> {
        let Worker {
            b,
            lane,
            retention,
            no_rule,
        } = worker;
        let anchor = 0u8;
        let mut env = Environment {
            no_rule: std::mem::take(no_rule),
            ..Environment::default()
        };
        let mut levels = Levels::worker();
        let mut last_universes = None;
        let mut last_authority = None;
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
                            b,
                        )
                    });
                match advance {
                    Ok(()) => break,
                    Err(ResourceError::Storage) if previous_graph => {
                        retention.retire(b).ok()?;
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
            if job.formed_by.is_some_and(|v| v.get() as usize > index) {
                return None;
            }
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
                    b,
                    retention,
                    lane,
                    job.formed_by.is_some(),
                ) {
                    Ok(true) => break Attempt::Verified,
                    Ok(false) => break Attempt::Strategy,
                    Err(e) if e == ResourceError::Storage.into() && retry_cold => {
                        retention.retire(b).ok()?;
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
                retention.retire(b).ok()?;
            }
            job.result.record(
                attempt,
                b.snapshot().work_charged - start >= kernel::MAX_STEPS,
            )?;
        }
        *no_rule = env.no_rule;
        Some(())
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

impl Environment<'_> {
    fn freeze(&mut self, b: &mut Budget) -> Option<Environment<'static>> {
        if self.stage.is_some() {
            return None;
        }
        Some(Environment {
            entries: self.entries.freeze(b)?,
            by_name: self.by_name.freeze(b)?,
            names: self.names.freeze(b)?,
            hints: self.hints.freeze(b)?,
            recursors: self.recursors.freeze(b)?,
            rules: self.rules.freeze(b)?,
            epoch: self.epoch,
            committed: self.committed,
            ..Default::default()
        })
    }
}
struct Worker {
    b: Budget,
    lane: kernel::Lane,
    retention: kernel::Retention,
    no_rule: Vec<std::sync::atomic::AtomicU64>,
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
    fn later_binding_in_an_existing_name_slot_is_invisible() {
        let mut budget = Budget::new();
        let mut names = Names::new(&mut budget).unwrap();
        let future = names
            .append(NameId::ANONYMOUS, Component::String("future"), &mut budget)
            .unwrap();
        let key = names.summary(future, &mut budget).unwrap().canonical as usize;
        let mut source = Environment::default();
        let index = source.by_name.owned().unwrap();
        index.grow(&mut budget, key + 2).unwrap();
        while index.len() < key + 2 {
            index.push(std::sync::atomic::AtomicU32::new(0));
        }
        index[key].store(1, std::sync::atomic::Ordering::Relaxed);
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
