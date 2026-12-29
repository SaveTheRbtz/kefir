//! Proof workers read monotone prefixes of the immutable original export.
//! Submission is provisional. All jobs must either check at their captured
//! frontiers or receive a definitive failure at their source position.
//!
//! Each job owns its completion. A worker can prove the judgment, report
//! a contradiction at its source position or decline it.
//! A later result cannot discharge an earlier obligation.
use super::*;
use crate::syntax::column::Column;
mod pipeline;
use crate::check::environment::normalization::{HeadError, Mode, Scope, UseError};
use crate::decode::primitive_decode::declarations::{Hint, Kind, Request};
use crate::decode::primitive_decode::ordinary_session::{Negative, Stop, Working};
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

#[derive(Default)]
struct Completion(AtomicU8);
impl Completion {
    // Reuse the completion byte for a rounded-up estimate of the memory
    // needed by an unfinished proof. Actual reservations enforce the limit.
    const VERIFIED: u8 = u8::MAX;
    fn unit(b: &Budget) -> u64 {
        b.storage_limit().div_ceil(254)
    }

    fn defer(&self, need: u64, unit: u64) -> Option<()> {
        let size = match self.0.load(Ordering::Relaxed) {
            Self::VERIFIED => return None,
            0 => need.div_ceil(unit).clamp(1, 254) as u8,
            // A second refusal means this estimate was too low. Give the
            // proof the whole remaining pool on its next attempt.
            _ => Self::VERIFIED - 1,
        };
        self.0.store(size, Ordering::Release);
        Some(())
    }

    fn need(&self, unit: u64) -> Option<u64> {
        match self.0.load(Ordering::Acquire) {
            0 => None,
            Self::VERIFIED => Some(0),
            units => Some(u64::from(units).saturating_mul(unit)),
        }
    }

    fn verify(&self) -> Option<()> {
        if self.verified() {
            return None;
        }
        self.0.store(Self::VERIFIED, Ordering::Release);
        Some(())
    }

    fn verified(&self) -> bool {
        self.0.load(Ordering::Acquire) == Self::VERIFIED
    }
}

// The mapped column starts on a page boundary. With a 112-byte stride,
// job starts cycle through 0, 48, 32 and 16 modulo 64. Bytes 48..64
// always lie on a line entirely inside this job.
#[repr(C)]
struct Job {
    bytes: u64,
    record: u64,
    ordinal: u64,
    before: u32,
    fresh_rows: u32,
    level_end: u32,
    name_end: u32,
    index_end: u32,
    labels: u32,
    hints: u32,
    authority: u32,
    result: Completion,
    reuse_formation: bool,
    universes: OriginalUniverseScope,
    name: NameId,
    ty: ExprId,
    body: ExprId,
    mark: crate::syntax::expressions::Watermark,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::offset_of!(Job, result) == 56);

charged! {
    Job => 112,
    Authorities => 920,
    OriginalUniverseScope => 2,
}
fn declaration_kind(request: &Request<'_>) -> Option<DeclarationKind> {
    match request.kind {
        Kind::Theorem => Some(DeclarationKind::Theorem),
        Kind::Definition => Some(DeclarationKind::Definition),
        _ => None,
    }
}
impl Job {
    // A root that predates this declaration may already have a derivation
    // in the lane's graph. Keep it with that graph. A new root can still
    // share subterms, so this is only a scheduling hint.
    fn new_body(&self) -> bool {
        self.body.slot() as usize >= self.mark.expression_end() - self.fresh_rows as usize
    }

    fn scope<'a>(&self, req: &Request<'a>) -> Scope<'a> {
        Scope {
            formation: None,
            parameters: req.parameters,
            before: self.before as usize,
            mode: Mode::Safe,
            expression_end: self.mark.expression_end(),
            level_end: self.level_end as usize,
        }
    }

    // Only a missing quotient schema or an inconclusive retained or
    // split graph requires private syntax. Preserve the original authority.
    fn check_private(
        &self,
        req: &Request<'_>,
        env: &Environment,
        decoder: &Decoder,
        budget: &mut Budget,
        reason: kernel::Attempt,
    ) -> Result<Option<Negative>, FailureReport> {
        let mut private = decoder
            .repair(
                self.mark,
                self.name_end as usize,
                self.level_end as usize,
                self.universes,
                budget,
            )
            .map_err(ResourceError::failure_report)?;
        let anchor = 0;
        private.set_stack_base(&anchor);
        #[cfg(feature = "introspection")]
        let _span = kernel::repair_span(self.ordinal, req.name, private.syntax().0);
        let scope = self.scope(req);
        let result = private.declaration_session(budget, |work| {
            if reason == kernel::Attempt::NeedsQuotient {
                kernel::check_with_quotient(env, ScopedRequest(req), &scope, work)
            } else {
                kernel::check(env, ScopedRequest(req), &scope, work, None)
            }
        });
        private
            .retire_repair(budget)
            .map_err(ResourceError::failure_report)?;
        result.map_err(|e| e.failure_report())
    }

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
        let all = view(&source.names, e.all).ok()?;
        if e.name != self.name
            || e.type_slot != self.ty.slot()
            || e.value != Some(self.body)
            || e.safety != Safety::Safe
            || all != [self.name]
        {
            return None;
        }
        Some(Request {
            kind,
            name: e.name,
            parameters: view(&source.names, e.parameters).ok()?,
            ty: self.ty,
            value: e.value,
            all,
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
    base: usize,
    // Buckets select an earlier job. Reuse requires the full original type,
    // declaration kind and ordered universe parameters to match.
    statements: Vec<u32>,
    #[cfg(feature = "cache-stats")]
    occupied_statements: usize,
    jobs: Column<'static, Job>,
    authorities: Column<'static, Authorities>,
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
fn u32len(n: usize) -> Result<u32, ResourceError> {
    u32::try_from(n).map_err(|_| ResourceError::Storage)
}
impl Pending {
    pub(super) fn since(base: usize) -> Self {
        Self {
            base,
            ..Self::default()
        }
    }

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
        let newest = request.ty.slot().max(body.slot()) as usize;
        if self
            .jobs
            .last()
            .is_none_or(|job| job.mark.expression_end() <= newest)
        {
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
            .partition_point(|job| job.mark.expression_end() <= newest);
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
        if env.stage.is_some()
            || env.len() != env.entries.len()
            || mark.expression_end() != expr_end
        {
            return Err(ResourceError::Invariant);
        }
        if self.jobs.len() == 128 && self.statements.is_empty() {
            b.grow_vec(&mut self.statements, 65536)?;
            b.charge_work(65536)?;
            self.statements.resize(65536, 0);
        }
        let slot = (request.ty.slot().wrapping_mul(0x9e37_79b9) >> 16) as usize;
        // A dependency always points backwards. A later body may assume its
        // earlier formation only if all published proofs eventually check.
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
        let current = Authorities::from(env);
        if self.authorities.last() != Some(&current) {
            append(&mut self.authorities, current, b)?;
        }
        let authority = u32len(self.authorities.len() - 1)?;
        // The original frontier is already in the watermark. Store
        // its delta once so a worker never has to read the preceding job
        // (which can be completing on another core) to size a proof split.
        let previous = self
            .jobs
            .last()
            .map_or(self.base, |job| job.mark.expression_end());
        let fresh_rows = u32len(expr_end)?
            .checked_sub(u32len(previous)?)
            .ok_or(ResourceError::Invariant)?;
        append(
            &mut self.jobs,
            Job {
                bytes: b.progress().input_bytes,
                record: b.progress().records,
                ordinal,
                before: u32len(env.len())?,
                fresh_rows,
                level_end: u32len(levels.len())?,
                name_end: u32len(names.len())?,
                index_end: u32len(env.by_name.len())?,
                labels: u32len(env.names.len())?,
                hints: u32len(env.hints.len())?,
                authority,
                result: Completion::default(),
                reuse_formation,
                universes: levels.original_scope(),
                name: request.name,
                ty: request.ty,
                body: request.value.ok_or(ResourceError::Invariant)?,
                mark,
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
    #[cfg(test)]
    pub(super) fn verified_prefix(&self) -> usize {
        let verified = self
            .jobs
            .as_slice()
            .iter()
            .take_while(|j| j.result.verified())
            .count();
        crate::run::LAST_VERIFIED.set(verified);
        verified
    }
    // Only an allocation that actually failed may need exclusive access.
    // The first definitive failure rules out all work after its index.
    fn resolve(
        self,
        published: usize,
        mut failure: Option<Problem>,
        source: &Environment,
        decoder: &Decoder,
        b: &mut Budget,
        lanes: usize,
    ) -> Option<Option<Problem>> {
        let mut end = failure.map_or(published, |p| p.index);
        #[cfg(test)]
        self.verified_prefix();
        let unit = Completion::unit(b);
        let mut cursor = 0;
        let mut ready = Vec::new();
        ready.try_reserve_exact(lanes).ok()?;
        while cursor < end && b.conflict().is_none() {
            // A refusal says how much the graph needed at that point, not
            // its final size. Only a refusal with no peers is conclusive.
            ready.clear();
            let mut free = b.remaining_storage();
            let mut next = end;
            for i in cursor..end {
                let need = self.jobs[i].result.need(unit)?;
                if need == 0 {
                    continue;
                }
                if lanes == 0 {
                    return None;
                }
                if !ready.is_empty() && need > free {
                    next = next.min(i);
                    continue;
                }
                ready.push(i as u32);
                free = free.saturating_sub(need);
                if ready.len() == lanes || free < unit {
                    next = next.min(i + 1);
                    break;
                }
            }
            if ready.is_empty() {
                break;
            }
            #[cfg(feature = "cache-stats")]
            crate::cache_stats::scheduler::update(|s| {
                s.storage_retries += ready.len() as u64;
                s.storage_isolated += u64::from(ready.len() == 1);
            });
            let mut branch = Worker::new(lanes, b.child());
            self.independent(source, decoder, &mut branch, &ready)?;
            b.merge(branch.b)?;
            if let Some(problem) = branch.failure {
                end = problem.index;
                failure = Some(problem);
            }
            // Only the jobs we just ran could have changed. Resume at
            // the earliest skipped, unfinished or unexamined slot.
            cursor = next;
            for &index in &ready {
                let i = index as usize;
                if i >= end || self.jobs[i].result.verified() {
                    continue;
                }
                if ready.len() == 1 {
                    let job = &self.jobs[i];
                    let kind = declaration_kind(&job.request(source)?)?;
                    failure =
                        Some(job.problem(i, kind, Some(ResourceError::Storage.failure_report())));
                    end = i;
                }
                cursor = cursor.min(i);
                break;
            }
        }
        drop(ready);
        let allocation = self.statements.capacity() as u64 * bytes::<u32>() as u64
            + self.jobs.allocation()
            + self.authorities.allocation();
        drop(self);
        b.release(allocation).ok()?;
        Some(failure)
    }

    fn independent_prefix(&self, jobs: &[u32]) -> usize {
        jobs.iter()
            .take_while(|&&i| self.jobs[i as usize].new_body())
            .count()
    }

    fn execute(
        &self,
        source: &Environment,
        decoder: &Decoder,
        worker: &mut Worker,
        mut jobs: &[u32],
    ) -> Option<()> {
        let syntax = decoder.syntax();
        let anchor = 0u8;
        let mut env = Environment::default();
        let mut levels = Levels::worker();
        let mut last_authority = None;
        worker.lane.set_stack_base(&anchor);
        let end = worker.next + jobs.len();
        while let Some((&index, rest)) = jobs.split_first() {
            if worker.failure.is_some() {
                break;
            }
            if worker.next < worker.fork_end {
                // Read boundaries can change which leaves run together, never
                // which leaves get private graphs or pay their own charges.
                let n = (worker.fork_end - worker.next).min(jobs.len());
                let ready = self.independent_prefix(&jobs[..n]);
                if ready < n {
                    worker.fork_end = worker.next + ready;
                }
                if ready == 0 {
                    continue;
                }
                let mut branch = Worker::new(worker.lanes, worker.b.child());
                self.independent(source, decoder, &mut branch, &jobs[..ready])?;
                worker.join(branch)?;
                worker.next += ready;
                jobs = &jobs[ready..];
                continue;
            }
            jobs = rest;
            worker.next += 1;
            let start = worker.b.snapshot().work_charged;
            let index = index as usize;
            let job = &self.jobs[index];
            let request = job.request(source)?;
            // A refused shared reservation ends admission on every lane.
            // Report the gap without running the rest of a queued suffix.
            if worker.b.conflict().is_some() {
                worker.failure = Some(job.problem(
                    index,
                    declaration_kind(&request)?,
                    Some(crate::resource::failure::CONCURRENT),
                ));
                break;
            }
            let authority = self.authorities.get(job.authority as usize)?;
            let names = syntax.0.borrow_prefix(job.name_end as usize).ok()?;
            levels
                .advance_original(job.level_end as usize, syntax.1, job.universes)
                .ok()?;
            env.borrow_prefix(
                source,
                job,
                (last_authority != Some(job.authority)).then_some(authority),
            )
            .ok()?;
            last_authority = Some(job.authority);
            let scope = job.scope(&request);
            let width = if job.result.0.load(Ordering::Relaxed) == 0 {
                (1 + u64::from(job.fresh_rows) / kernel::CHARGE_BLOCK).min(worker.lanes as u64)
                    as usize
            } else {
                worker.lanes
            };
            let attempt = kernel::frozen_declaration(
                &env,
                ScopedRequest(&request),
                &scope,
                &names,
                syntax.2,
                &mut levels,
                &mut worker.b,
                &mut worker.retention,
                &mut worker.lane,
                job.reuse_formation,
                (worker.lanes > 1).then_some((syntax.1, width, worker.lanes)),
            );
            if attempt != Ok(kernel::Attempt::Checked) {
                worker.retire_graph()?;
            }
            let result = match attempt {
                Ok(kernel::Attempt::Checked) => {
                    worker.retention.publish();
                    Ok(None)
                }
                Ok(kernel::Attempt::Rejected(reason)) => Ok(Some(reason)),
                Ok(reason @ (kernel::Attempt::NeedsQuotient | kernel::Attempt::Miss)) => {
                    job.check_private(&request, &env, decoder, &mut worker.b, reason)
                }
                Err(HeadError::Unsupported) => Err(super::validation::unsupported()),
                Err(HeadError::Use(UseError::Resource(e))) => Err(e.failure_report()),
                Err(_) => return None,
            };
            #[cfg(feature = "cache-stats")]
            crate::cache_stats::scheduler::judgment();
            let error = match result {
                Ok(None) => {
                    job.result.verify()?;
                    let cost = worker.b.snapshot().work_charged - start;
                    // A cold graph can spend its first block just populating
                    // shared entries, e.g. the first projection of a record.
                    if worker.lanes > 1 && start >= kernel::CHARGE_BLOCK && cost > start {
                        // The last proof alone outweighed the entire preceding
                        // lane. Offer one independent successor per prefix's
                        // worth of work, never more than another prefix.
                        let count = cost.div_ceil(start).min(worker.next as u64);
                        worker.fork_end = worker.next + count as usize;
                    }
                    // Pick up declarations published during the long proof.
                    if worker.next < worker.fork_end {
                        return Some(());
                    }
                    continue;
                }
                Ok(Some(reason)) => super::validation::Admission::negative(reason, decoder).err(),
                Err(error) if error == ResourceError::Storage.failure_report() => {
                    // The failed attempt is already retired and fully charged.
                    // Later judgments can still finish on the original input.
                    job.result
                        .defer(worker.b.defer_storage(), Completion::unit(&worker.b))?;
                    continue;
                }
                Err(error) => Some(error),
            };
            worker.failure = Some(job.problem(index, declaration_kind(&request)?, error));
            break;
        }
        worker.next = end;
        Some(())
    }

    // No graph identities cross a fork. The original cache stays pinned
    // until its continuation, and every leaf retires before we merge it.
    fn independent(
        &self,
        source: &Environment,
        decoder: &Decoder,
        branch: &mut Worker,
        jobs: &[u32],
    ) -> Option<()> {
        debug_assert!(!jobs.is_empty());
        if jobs.len() == 1 {
            self.execute(source, decoder, branch, jobs)?;
            return branch.retire_graph();
        }
        let (first, second) = jobs.split_at(jobs.len() / 2);
        let mut sibling = Worker::new(branch.lanes, branch.b.child());
        #[cfg(feature = "cache-stats")]
        let owner = std::thread::current().id();
        let left = || self.independent(source, decoder, branch, first);
        let right = || {
            #[cfg(feature = "cache-stats")]
            let _flush = crate::cache_stats::Worker;
            cache_event!(
                DeclarationStolen,
                lookup(owner != std::thread::current().id())
            );
            self.independent(source, decoder, &mut sibling, second)
        };
        let (a, b) = crate::run::parallelism::join(left, right);
        a?;
        b?;
        branch.join(sibling)
    }
}
impl<'source> Environment<'source> {
    // A canonical slot may have been filled by a later job, so
    // readers must also check the encoded declaration against before.
    fn borrow_prefix(
        &mut self,
        source: &'source Self,
        job: &Job,
        changed: Option<&Authorities>,
    ) -> Result<(), ResourceError> {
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
    fn freeze_into(&mut self, view: &mut Environment<'static>) -> Option<()> {
        if self.stage.is_some() {
            return None;
        }
        self.entries.freeze_into(&mut view.entries)?;
        self.by_name.freeze_into(&mut view.by_name)?;
        self.names.freeze_into(&mut view.names)?;
        self.hints.freeze_into(&mut view.hints)?;
        self.recursors.freeze_into(&mut view.recursors)?;
        self.rules.freeze_into(&mut view.rules)?;
        view.epoch = self.epoch;
        view.committed = self.committed;
        Some(())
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
struct Worker {
    lanes: usize,
    next: usize,
    fork_end: usize,
    failure: Option<Problem>,
    b: Budget,
    lane: kernel::Lane,
    retention: kernel::Retention,
}

impl Worker {
    fn new(lanes: usize, b: Budget) -> Self {
        Self {
            lanes,
            b,
            next: 0,
            fork_end: 0,
            failure: None,
            lane: Default::default(),
            retention: Default::default(),
        }
    }
    fn join(&mut self, later: Self) -> Option<()> {
        // All failures in the earlier slice precede every later one.
        self.failure = self.failure.or(later.failure);
        self.b.merge(later.b)
    }

    fn retire_graph(&mut self) -> Option<()> {
        // Dropping a retained graph charges its final literals. A failed
        // debit is already recorded against the entire shared run.
        match self.retention.retire(&mut self.b) {
            Ok(()) => Some(()),
            Err(ResourceError::Work) if self.b.conflict().is_some() => Some(()),
            Err(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::names::Component;

    #[test]
    fn only_consecutive_successes_advance_the_prefix() {
        let budget = Budget::new();
        let unit = Completion::unit(&budget);
        let results: [Completion; 4] = Default::default();
        let prefix = || results.iter().take_while(|r| r.verified()).count();
        results[1].defer(1, unit).unwrap();
        assert_eq!(results[1].need(unit), Some(unit));
        results[1].defer(1, unit).unwrap();
        assert!(results[1].need(unit).unwrap() >= budget.storage_limit());
        for (i, count) in [(3, 0), (0, 1), (2, 1), (1, 4)] {
            results[i].verify().unwrap();
            assert_eq!(prefix(), count);
            assert_eq!(results[i].verify(), None);
            assert_eq!(results[i].defer(1, unit), None);
        }
    }

    #[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
    #[test]
    fn private_check_distinguishes_a_rigid_contradiction_from_a_missing_schema() {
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
            let mut stream = Stream::<_, FailureReport>::new(&mut reader, &mut decoder, &mut b)
                .ok()
                .unwrap();
            let mut checked = false;
            while !checked {
                let next = stream.next(&mut b, |item, decoder, b| {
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
                    let mut frozen = Decoder::empty_view();
                    decoder.freeze_into(&mut frozen).unwrap();
                    let mut lane = Budget::new();
                    // With a schema request the next step must construct
                    // the schema. This environment has no quotient package.
                    // Replaying the plain attempt would reject instead.
                    let job = &jobs.jobs[0];
                    let absent = job.check_private(
                        &req,
                        &env,
                        &frozen,
                        &mut lane,
                        kernel::Attempt::NeedsQuotient,
                    );
                    assert_eq!(absent, Err(super::super::validation::unsupported()));
                    assert_eq!(lane.snapshot().live_capacity_bytes, 0);
                    let reason = job
                        .check_private(&req, &env, &frozen, &mut lane, kernel::Attempt::Miss)
                        .unwrap()
                        .unwrap();
                    assert!(
                        super::super::validation::Admission::negative(reason, &frozen).is_ok(),
                        "{version} {body}"
                    );
                    assert!(!jobs.jobs[0].result.verified());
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
