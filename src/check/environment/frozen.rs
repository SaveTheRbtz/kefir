//! Proof workers read monotone prefixes of the immutable original export.
//! Submission is provisional. All jobs must either check at their captured
//! frontiers or be replayed through the ordinary declaration checker.
//!
//! Each job owns its completion. A worker can prove the judgment, report
//! a contradiction at its source position or leave an explicit retry.
//! A later result cannot discharge an earlier obligation.
use super::*;
use crate::syntax::column::Column;
mod pipeline;
use crate::check::environment::normalization::{Mode, Scope};
use crate::decode::primitive_decode::declarations::{Hint, Kind, Request};
use crate::decode::primitive_decode::ordinary_session::{Stop, Working};
use crate::decode::primitive_decode::{DeclarationKind, Decoder};
use crate::resource::charged::{bytes, charged};
use crate::resource::failure::FailureReport;
#[cfg(test)]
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
    Stalled,
    Storage,
    Work,
}

impl Attempt {
    // Only these retries are terminal for the initial lane. A cheap
    // strategy miss may still be executing a private repair there.
    fn ordered_retry(self, expensive: bool) -> bool {
        self == Self::Stalled || (self == Self::Strategy && expensive)
    }
}

// The column stores rows without destructors. One byte records the first
// attempt and whether there was enough work to consider partitioning it.
// A retry is never a positive verdict. The lane may resolve it with private
// scratch. Stalled checks and resource misses return to the ordered pass.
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
            Attempt::Stalled => 5,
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
            5 => Attempt::Stalled,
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
    reuse_formation: bool,
    bytes: u64,
    record: u64,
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

charged! {
    Job => 120,
    Authorities => 920,
    OriginalUniverseScope => 2064,

}
fn declaration_kind(request: &Request<'_>) -> Option<DeclarationKind> {
    match request.kind {
        Kind::Theorem => Some(DeclarationKind::Theorem),
        Kind::Definition => Some(DeclarationKind::Definition),
        _ => None,
    }
}
impl Job {
    fn problem(
        &self,
        index: usize,
        kind: DeclarationKind,
        error: Option<FailureReport>,
    ) -> Problem {
        Problem {
            index,
            ordinal: self.ordinal,
            record: self.record,
            bytes: self.bytes,
            kind,
            error,
        }
    }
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
// A cold ordered lane can preserve a positive graph on its own ledger.
// All other private repairs retire every charge with their child ledger.
enum Repair<'a> {
    Isolated(usize),
    Ordered(&'a mut kernel::Retention),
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
                reuse_formation,
                bytes: b.progress().input_bytes,
                record: b.progress().records,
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
    pub(super) fn allocation(&self) -> u64 {
        self.statements.capacity() as u64 * bytes::<u32>() as u64
            + self.jobs.allocation()
            + self.authorities.allocation()
            + self.universes.allocation()
    }
    // An outstanding job after the pool drains gets the released capacity.
    // A definitive negative stops resolution in declaration order. Never
    // evaluate the suffix again or report a later decoder error over it.
    fn resolve(
        mut self,
        published: usize,
        failure: Option<Problem>,
        source: &Environment,
        decoder: &Decoder,
        partitions: usize,
        b: &mut Budget,
    ) -> Option<Option<Problem>> {
        self.advance();
        let mut problem = None;
        for index in self.verified..published {
            let job = self.jobs.get(index)?;
            if job.result.verified() {
                continue;
            }
            if failure.is_some_and(|p| p.index == index) {
                problem = failure;
                break;
            }
            let (_, expensive) = job.result.retry()?;
            let mut env = Environment::default();
            env.borrow_prefix(
                source,
                job,
                Some(self.authorities.get(job.authority as usize)?),
                b,
            )
            .ok()?;
            let req = job.request(source)?;
            if source.raw_universe(job.before) {
                return None;
            }
            problem = self.repair(
                index,
                &req,
                &env,
                decoder,
                Repair::Isolated(if expensive { partitions } else { 1 }),
                b,
            )?;
            env.retire(b).ok()?;
            if problem.is_some() {
                break;
            }
        }
        self.advance();
        if problem.map_or(published, |p| p.index) != self.verified {
            return None;
        }
        let allocation = self.allocation();
        drop(self);
        b.release(allocation).ok()?;
        Some(problem)
    }

    // Every repair gets a fresh private tail at the original IDs. Neither
    // partial construction nor failure can modify any published syntax.
    fn repair(
        &self,
        index: usize,
        req: &Request<'_>,
        env: &Environment,
        decoder: &Decoder,
        pass: Repair<'_>,
        b: &mut Budget,
    ) -> Option<Option<Problem>> {
        let job = self.jobs.get(index)?;
        let universes = self.universes.get(job.universes as usize)?;
        let mut scratch = None;
        let (partitions, mut retained, budget) = match pass {
            Repair::Isolated(n) => (n, None, scratch.insert(b.worker_budget(1)?)),
            Repair::Ordered(owner) => (1, Some(owner), &mut *b),
        };
        let result = match decoder.repair(
            job.mark,
            job.name_end as usize,
            job.level_end as usize,
            universes,
            budget,
        ) {
            Ok(mut private) => {
                let anchor = 0;
                private.set_stack_base(&anchor);
                let split = if partitions > 1 {
                    let scope = Scope {
                        formation: None,
                        parameters: req.parameters,
                        before: env.len(),
                        mode: Mode::Safe,
                        expression_end: job.expr_end as usize,
                        level_end: job.level_end as usize,
                    };
                    let previous = index.checked_sub(1).map_or(0, |i| self.jobs[i].expr_end);
                    kernel::check_parts(
                        env,
                        req,
                        &scope,
                        private.syntax(),
                        previous,
                        partitions,
                        budget,
                    )
                } else {
                    Some(false)
                };
                let outcome = match split {
                    Some(true) => Ok(None),
                    None => Err(ResourceError::Invariant.failure_report()),
                    Some(false) => super::validation::State::verify_original_declaration(
                        env,
                        req,
                        retained.as_deref_mut(),
                        job.ordinal,
                        &mut private,
                        budget,
                    ),
                };
                private.retire_repair(budget).ok()?;
                outcome
            }
            Err(e) => Err(e.failure_report()),
        };
        if let Some(scratch) = scratch {
            let usage = scratch.snapshot();
            b.charge_work(usage.work_charged).ok()?;
            b.reserve(usage.peak_live_capacity_bytes).ok()?;
            b.release(usage.peak_live_capacity_bytes).ok()?;
        }
        if let Some(owner) = retained {
            if matches!(result, Ok(None)) {
                owner.take_checked_judgment();
                owner.publish();
            } else {
                owner.retire(b).ok()?;
            }
        }
        if matches!(result, Ok(None)) {
            job.result.repaired()?;
            return Some(None);
        }
        Some(Some(job.problem(
            index,
            declaration_kind(req)?,
            result.err(),
        )))
    }
    fn worker(
        &self,
        indices: impl Iterator<Item = usize>,
        source: &Environment,
        decoder: &Decoder,
        worker: &mut Worker,
        recovery: bool,
    ) -> Option<bool> {
        let mut offered = false;
        let syntax = decoder.syntax();
        let Worker {
            failure,
            next: _,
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
        'jobs: for index in indices {
            if failure.is_some() {
                break;
            }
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
                    Err(ResourceError::Storage) if recovery => break 'jobs,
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
            if recovery
                && !retention.has_published_graph()
                && job.result.retry()? == (Attempt::Stalled, false)
            {
                // Keep split-eligible jobs on the existing partitioned path.
                // A cold positive replay can dwarf the ordinary mismatch
                // proof. Use the same bounded trial and diagnostics as an
                // isolated repair, at the exact original syntax watermark.
                match self.repair(
                    index,
                    &request,
                    &env,
                    decoder,
                    Repair::Ordered(retention),
                    b,
                )? {
                    None => break,
                    Some(p) if p.resource_miss() => break,
                    // A decline (including an unqualified 3.2 difference)
                    // cannot veto a positive check on the original roots.
                    Some(p)
                        if p.error.is_some_and(|e| {
                            e.outcome == crate::resource::failure::FailureOutcome::Decline
                        }) => {}
                    Some(p) => {
                        *failure = Some(p);
                        break;
                    }
                }
            }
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
                    b,
                    retention,
                    lane,
                    job.reuse_formation,
                    recovery,
                    // Offer a new work unit only after a full block of fresh input.
                    {
                        let start = index.checked_sub(1).map_or(0, |i| self.jobs[i].expr_end);
                        let blocks =
                            u64::from(job.expr_end.saturating_sub(start)) / kernel::CHARGE_BLOCK;
                        (blocks > 0).then_some((syntax.1, blocks as usize))
                    },
                ) {
                    Ok(kernel::Attempt::Checked) => break Attempt::Verified,
                    Ok(kernel::Attempt::Rejected(_)) => {
                        // Leave the obligation unverified. Resolution still
                        // checks every earlier job before selecting this one.
                        retention.retire(b).ok()?;
                        *failure = Some(job.problem(index, declaration_kind(&request)?, None));
                        break 'jobs;
                    }
                    Ok(kernel::Attempt::Miss) => break Attempt::Strategy,
                    // An unproductive attempt can be much more expensive
                    // cold. Resolve these in order so an earlier failure
                    // obviates later cold retries regardless of task timing.
                    Ok(kernel::Attempt::Yield) => break Attempt::Stalled,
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
            if recovery {
                // A miss leaves the original retry intact. The ordered
                // resolver can still use the entire post-join allowance.
                if attempt == Attempt::Verified {
                    job.result.repaired()?;
                }
                break;
            }
            let expensive = b.snapshot().work_charged - start >= kernel::MAX_STEPS;
            job.result.record(attempt, expensive)?;
            offered |= attempt.ordered_retry(expensive);
            if attempt == Attempt::Strategy && !expensive {
                let problem =
                    self.repair(index, &request, &env, decoder, Repair::Isolated(1), b)?;
                if let Some(p) = problem
                    && !p.resource_miss()
                {
                    *failure = Some(p);
                }
            }
        }
        *no_rule = env.no_rule;
        Some(offered)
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
#[derive(Clone, Copy)]
pub(super) struct Problem {
    index: usize,
    pub(super) ordinal: u64,
    pub(super) record: u64,
    pub(super) bytes: u64,
    pub(super) kind: DeclarationKind,
    pub(super) error: Option<FailureReport>,
}
impl Problem {
    fn resource_miss(self) -> bool {
        self.error.is_some_and(|e| {
            e == ResourceError::Work.failure_report()
                || e == ResourceError::Storage.failure_report()
        })
    }
}

struct Worker {
    next: usize,
    failure: Option<Problem>,
    b: Budget,
    lane: kernel::Lane,
    retention: kernel::Retention,
    no_rule: Vec<std::sync::atomic::AtomicU64>,
}

// This lane follows a single monotone source cursor, independent of which
// task lent it a view. A stale view can only cut the walk short. A failed
// retry blocks later cold work until ordinary ordered resolution.
struct Recovery {
    worker: Worker,
    blocked: bool,
}

fn first_retry<'a>(
    next: &mut usize,
    results: impl Iterator<Item = &'a Completion>,
) -> Option<usize> {
    for result in results.skip(*next) {
        if !result.verified() {
            let (reason, expensive) = result.retry()?;
            return reason.ordered_retry(expensive).then_some(*next);
        }
        *next += 1;
    }
    None
}

impl Recovery {
    fn advance(&mut self, jobs: &Pending, env: &Environment, decoder: &Decoder) -> Option<()> {
        if self.blocked {
            return Some(());
        }
        let results = || jobs.jobs.as_slice().iter().map(|job| &job.result);
        while let Some(index) = first_retry(&mut self.worker.next, results()) {
            jobs.worker(std::iter::once(index), env, decoder, &mut self.worker, true)?;
            if !jobs.jobs[index].result.verified() {
                self.blocked = true;
                break;
            }
            self.worker.next += 1;
        }
        Some(())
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
    fn reordered_arrivals_cannot_bypass_an_earlier_obligation() {
        for earlier in [Attempt::Strategy, Attempt::Storage, Attempt::Work] {
            let results: [Completion; 4] = Default::default();
            let mut next = 0;
            results[3].record(Attempt::Strategy, true).unwrap();
            results[2].record(Attempt::Stalled, false).unwrap();
            results[1].record(earlier, false).unwrap();
            // A still-running job and a failed predecessor both bar retries.
            assert_eq!(first_retry(&mut next, results.iter()), None);
            results[0].record(Attempt::Verified, false).unwrap();
            assert_eq!(first_retry(&mut next, results.iter()), None);
            assert_eq!(next, 1);
            results[1].repaired().unwrap();
            assert_eq!(first_retry(&mut next, results.iter()), Some(2));
            // Even a stale view cannot rewind the cursor. Seeing the same
            // unfinished job again gives no authority over the following one.
            assert_eq!(first_retry(&mut next, results[..1].iter()), None);
            assert_eq!(first_retry(&mut next, results.iter()), Some(2));
            results[2].repaired().unwrap();
            assert_eq!(first_retry(&mut next, results.iter()), Some(3));
            results[3].repaired().unwrap();
            assert_eq!(first_retry(&mut next, results.iter()), None);
            assert_eq!(next, results.len());
        }
    }

    #[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
    #[test]
    fn cold_repair_distinguishes_a_rigid_contradiction_from_a_retry() {
        use crate::decode::primitive_decode::{
            Item,
            stream::{Next, Stream},
        };
        // The private decoder has no graph. It must also be able to
        // distinguish (P : Prop) -> P and (P : Prop) -> Type from the
        // actual type of the identity body, (P : Prop) -> Prop.
        for (version, body) in [("3.1.0", 1), ("3.2.0", 1), ("3.2.0", 2)] {
            let input = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"VERSION"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"bad"}}
{"il":1,"succ":0}
{"ie":0,"sort":0}
{"ie":1,"bvar":0}
{"ie":2,"sort":1}
{"ie":3,"forallE":{"binderInfo":"default","name":0,"type":0,"body":BODY}}
{"ie":4,"lam":{"binderInfo":"default","name":0,"type":0,"body":1}}
DECL
"#.replace("VERSION",version).replace("BODY",&body.to_string()).replace("DECL",if body==1{
r#"{"thm":{"name":1,"all":[1],"levelParams":[],"type":3,"value":4}}"#
}else{
r#"{"def":{"all":[1],"hints":"abbrev","levelParams":[],"name":1,"safety":"safe","type":3,"value":4}}"#
});
            let mut reader = std::io::Cursor::new(input);
            let mut b = Budget::new();
            let mut decoder = Decoder::new(&mut b).unwrap();
            decoder.reserve_source(&mut b).unwrap();
            let mut stream = Stream::<_, FailureReport>::new(&mut reader, &mut decoder, &mut b)
                .ok()
                .unwrap();
            let mut checked = false;
            while !checked {
                let next = stream.next_ignoring_syntax(&mut b, |item, decoder, b| {
                    let Item::Declaration(req) = item else {
                        return Ok(());
                    };
                    let env = Environment::default();
                    let mut jobs = Pending::default();
                    let end = decoder.syntax().2.len();
                    decoder
                        .declaration_session(b, |work| {
                            let scoped = ScopedRequest::check(work, &req, None)?;
                            jobs.submit(&env, work, end, 1, scoped)
                                .map_err(Stop::Resource)
                        })
                        .unwrap();
                    let frozen = decoder.freeze(b).unwrap();
                    let mut lane = Budget::new();
                    let mut owner = kernel::Retention::default();
                    jobs.jobs[0].result.record(Attempt::Stalled, false).unwrap();
                    let problem = jobs
                        .repair(
                            0,
                            &req,
                            &env,
                            &frozen,
                            Repair::Ordered(&mut owner),
                            &mut lane,
                        )
                        .unwrap()
                        .unwrap();
                    assert_eq!(problem.ordinal, 1);
                    assert!(problem.error.is_none(), "{version} {body}");
                    assert!(!jobs.jobs[0].result.verified());
                    assert!(!owner.has_published_graph());
                    assert_eq!(lane.snapshot().live_capacity_bytes, 0);
                    checked = true;
                    Ok(())
                });
                assert!(matches!(next, Ok(Next::Header | Next::Item(()))));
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
