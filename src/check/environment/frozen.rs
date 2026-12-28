//! Proof workers read monotone prefixes of the immutable original export.
//! Submission is provisional. All jobs must either check at their captured
//! frontiers or receive a definitive failure at their source position.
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
    Fresh,
    Quotient,
    Storage,
    Work,
}

// Zero means no worker has completed the obligation. Neither a miss nor
// the publication of a later result can advance the acceptance cursor.
#[derive(Default)]
struct Completion(AtomicU8);
impl Completion {
    const VERIFIED: u8 = 1;
    fn record(&self, attempt: Attempt) -> Option<()> {
        let state = match attempt {
            Attempt::Verified => Self::VERIFIED,
            Attempt::Fresh => 2,
            Attempt::Storage => 3,
            Attempt::Work => 4,
            Attempt::Quotient => 5,
        };
        self.0
            .compare_exchange(0, state, Ordering::Release, Ordering::Relaxed)
            .ok()?;
        Some(())
    }
    fn verified(&self) -> bool {
        self.0.load(Ordering::Acquire) == Self::VERIFIED
    }
    fn retry(&self) -> Option<Attempt> {
        match self.0.load(Ordering::Acquire) {
            2 => Some(Attempt::Fresh),
            3 => Some(Attempt::Storage),
            4 => Some(Attempt::Work),
            5 => Some(Attempt::Quotient),
            _ => None,
        }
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
    universes: OriginalUniverseScope,
    name: NameId,
    ty: ExprId,
    body: ExprId,
}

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
    fn scope<'a>(&self, req: &Request<'a>) -> Scope<'a> {
        Scope {
            formation: None,
            parameters: req.parameters,
            before: self.before as usize,
            mode: Mode::Safe,
            expression_end: self.expr_end as usize,
            level_end: self.level_end as usize,
        }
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
    verified: usize,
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
    // Publication and graph splitting use the same deterministic estimate.
    // Each full block of fresh input can open one more independent premise.
    fn demand(&self, index: usize, lanes: usize) -> Option<(u64, usize)> {
        let before = index.checked_sub(1).map_or(0, |i| self.jobs[i].expr_end);
        let fresh = u64::from(self.jobs.get(index)?.expr_end.checked_sub(before)?);
        let width = (1 + fresh / kernel::CHARGE_BLOCK).min(lanes.max(2) as u64);
        Some((fresh + 1, width as usize))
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
        let current = Authorities::from(env);
        if self.authorities.last() != Some(&current) {
            append(&mut self.authorities, current, b)?;
        }
        let authority = u32len(self.authorities.len() - 1)?;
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
                universes: levels.original_scope(),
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
            let mut env = Environment::default();
            env.borrow_prefix(
                source,
                job,
                Some(self.authorities.get(job.authority as usize)?),
            )
            .ok()?;
            let req = job.request(source)?;
            problem = self.repair(index, &req, &env, decoder, b)?;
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
        b: &mut Budget,
    ) -> Option<Option<Problem>> {
        let job = self.jobs.get(index)?;
        let reason = job.result.retry()?;
        let (mut scratch, prior) = b.fork(1, 1);
        let budget = &mut scratch;
        let result = match decoder.repair(
            job.mark,
            job.name_end as usize,
            job.level_end as usize,
            job.universes,
            budget,
        ) {
            Ok(mut private) => {
                let anchor = 0;
                private.set_stack_base(&anchor);
                #[cfg(feature = "introspection")]
                let _span = kernel::repair_span(job.ordinal, req.name, private.syntax().0);
                // Job::request recovered the scoped roots, parameters and
                // authority. Never repeat admission or publish a second time.
                let scope = job.scope(req);
                let result = private.declaration_session(budget, |work| {
                    let scoped = ScopedRequest(req);
                    if reason == Attempt::Quotient {
                        kernel::check_with_quotient(env, scoped, &scope, work)
                    } else {
                        kernel::check(env, scoped, &scope, work, None)
                    }
                });
                let result = match result {
                    Ok(None) => Ok(None),
                    Ok(Some(reason)) => {
                        super::validation::Admission::negative(reason, &private).map(Some)
                    }
                    Err(e) => Err(e.failure_report()),
                };
                private
                    .retire_repair(budget)
                    .map_err(ResourceError::failure_report)
                    .and(result)
            }
            Err(e) => Err(e.failure_report()),
        };
        b.join((scratch, prior))?;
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
    ) -> Option<()> {
        let syntax = decoder.syntax();
        let Worker {
            failure,
            next: _,
            lanes,
            b,
            lane,
            retention,
        } = worker;
        let anchor = 0u8;
        let mut env = Environment::default();
        let mut levels = Levels::worker();
        let mut last_authority = None;
        lane.set_stack_base(&anchor);
        for index in indices {
            if failure.is_some() {
                break;
            }
            let job = &self.jobs[index];
            let authority = self.authorities.get(job.authority as usize)?;
            let names = Names::try_from((syntax.0, job.name_end as usize)).ok()?;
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
            let request = job.request(source)?;
            let scope = job.scope(&request);
            // A storage refusal retires this lane's retained state. Retry
            // once in resolution, when the other lanes have returned their
            // allowances and this job can use the remaining file budget.
            let (_, width) = self.demand(index, *lanes)?;
            let attempt = match kernel::frozen_declaration(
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
                (width > 1).then_some((syntax.1, width)),
            ) {
                Ok(kernel::Attempt::Checked) => Attempt::Verified,
                Ok(kernel::Attempt::Rejected(reason)) => {
                    // Leave the obligation unverified. Resolution still
                    // checks every earlier job before selecting this one.
                    retention.retire(b).ok()?;
                    *failure = Some(job.problem(
                        index,
                        declaration_kind(&request)?,
                        super::validation::Admission::negative(reason, decoder).err(),
                    ));
                    break;
                }
                Ok(kernel::Attempt::NeedsQuotient) => Attempt::Quotient,
                Ok(kernel::Attempt::Miss) => Attempt::Fresh,
                Err(super::normalization::HeadError::Unsupported) => {
                    retention.retire(b).ok()?;
                    *failure = Some(job.problem(
                        index,
                        declaration_kind(&request)?,
                        Some(super::validation::unsupported()),
                    ));
                    break;
                }
                Err(e) if e == ResourceError::Storage.into() => Attempt::Storage,
                Err(e) if e == ResourceError::Work.into() => Attempt::Work,
                Err(_) => return None,
            };
            if attempt == Attempt::Verified {
                retention.publish();
            } else {
                retention.retire(b).ok()?;
            }
            job.result.record(attempt)?;
            if matches!(attempt, Attempt::Fresh | Attempt::Quotient) {
                let problem = self.repair(index, &request, &env, decoder, b)?;
                if let Some(p) = problem
                    && !p.resource_miss()
                {
                    *failure = Some(p);
                }
            }
        }
        Some(())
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
    lanes: usize,
    next: usize,
    failure: Option<Problem>,
    b: Budget,
    lane: kernel::Lane,
    retention: kernel::Retention,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::names::Component;

    #[test]
    fn unassigned_slots_are_not_repairs_and_retries_are_not_successes() {
        let results: [Completion; 4] = Default::default();
        let prefix = || results.iter().take_while(|r| r.verified()).count();
        results[3].record(Attempt::Verified).unwrap();
        assert_eq!(prefix(), 0);
        assert_eq!(results[0].repaired(), None);
        results[0].record(Attempt::Verified).unwrap();
        assert_eq!(prefix(), 1);
        for (slot, reason) in results[1..3].iter().zip([Attempt::Work, Attempt::Storage]) {
            slot.record(reason).unwrap();
            assert_eq!(slot.retry(), Some(reason));
            assert_eq!(slot.record(Attempt::Verified), None);
        }
        results[2].repaired().unwrap();
        assert_eq!(prefix(), 1);
        results[1].repaired().unwrap();
        assert_eq!(prefix(), 4);
        assert_eq!(results[1].repaired(), None);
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
                    // With a schema request the next step must construct
                    // the schema. This environment has no quotient package.
                    // Replaying the plain attempt would reject instead.
                    let slot = &mut jobs.jobs[0].result;
                    slot.record(Attempt::Quotient).unwrap();
                    let absent = jobs
                        .repair(0, &req, &env, &frozen, &mut lane)
                        .unwrap()
                        .unwrap();
                    assert_eq!(absent.error, Some(super::super::validation::unsupported()));
                    assert_eq!(lane.snapshot().live_capacity_bytes, 0);
                    jobs.jobs[0].result = Completion::default();
                    jobs.jobs[0].result.record(Attempt::Fresh).unwrap();
                    let problem = jobs
                        .repair(0, &req, &env, &frozen, &mut lane)
                        .unwrap()
                        .unwrap();
                    assert_eq!(problem.ordinal, 1);
                    assert!(problem.error.is_none(), "{version} {body}");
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
