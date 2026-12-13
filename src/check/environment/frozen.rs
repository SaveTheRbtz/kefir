//! Proof workers read monotone prefixes of the immutable original export.
//! Submission is provisional. All jobs must either check at their captured
//! frontiers or be replayed through the ordinary declaration checker.
use super::*;
use crate::check::environment::normalization::{Mode, Scope};
use crate::decode::primitive_decode::Decoder;
use crate::decode::primitive_decode::declarations::{Hint, Kind, Request};
use crate::resource::charged::{bytes, charged};
use crate::syntax::expressions::Expressions;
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
#[derive(Clone, Copy)]
struct Job {
    reflection: Option<std::num::NonZeroU32>,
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
struct Miss {
    index: u32,
    expensive: bool,
}
type WorkerResult = (crate::resource::Snapshot, Vec<Miss>);
type WorkerHandle<'scope> = std::thread::ScopedJoinHandle<'scope, Option<WorkerResult>>;
charged! {
    Job => 104,
    Miss => 8,
    Authorities => 648,
    OriginalUniverseScope => 2064,
    WorkerResult => 48,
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
    reflections: Vec<u32>,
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

// Merge the lane's contiguous ranges with a sparse, strided list in
// source order. This keeps every worker's declaration frontier monotone.
fn assigned(
    ranges: [std::ops::Range<usize>; 2],
    reflections: &[u32],
    lane: usize,
    workers: usize,
    is_reflection: impl Fn(usize) -> bool,
) -> impl Iterator<Item = usize> {
    let mut regular = ranges
        .into_iter()
        .flatten()
        .filter(move |&i| !is_reflection(i))
        .peekable();
    let mut extra = reflections
        .iter()
        .skip(lane)
        .step_by(workers)
        .map(|&i| i as usize)
        .peekable();
    std::iter::from_fn(move || {
        if extra
            .peek()
            .is_some_and(|&i| regular.peek().is_none_or(|&j| i < j))
        {
            extra.next()
        } else {
            regular.next()
        }
    })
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
        work: &mut crate::decode::primitive_decode::ordinary_session::Working<'_>,
        expr_end: usize,
        ordinal: u64,
        request: &Request<'_>,
    ) -> Result<(), ResourceError> {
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
        let reflection = if reflection(request, names, levels, work.expressions, b)? {
            append(&mut self.reflections, u32len(self.jobs.len())?, b)?;
            std::num::NonZeroU32::new(u32len(self.reflections.len())?)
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
                reflection,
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
    pub(super) fn verify(
        self,
        env: &Environment,
        decoder: &mut Decoder,
        policy: crate::AxiomPolicy,
        threads: usize,
        b: &mut Budget,
    ) -> bool {
        let allocation = self.statements.capacity() as u64 * bytes::<u32>() as u64
            + self.reflections.capacity() as u64 * bytes::<u32>() as u64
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
        let n = if self.jobs.len() < 2048 {
            1
        } else {
            threads.min(self.jobs.len())
        };
        let parts = n.checked_mul(2)?;
        // Each worker has two boundary entries, one result and one join handle.
        // Reserve the control tables before splitting the remaining worker budgets.
        let control = (parts + 1)
            .checked_mul(bytes::<usize>())?
            .checked_add(n.checked_mul(bytes::<WorkerResult>() + bytes::<WorkerHandle<'_>>())?)?;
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
        // Adjacent declarations share source subterms and often access the
        // same library entries. Partition contiguous ranges using both the
        // original expression frontier and the declaration ordinal.
        // Give each lane an early range and a late range. Each lane still
        // advances its declaration frontier monotonically in source order.
        let parts = n.checked_mul(2)?;
        let mut boundaries = Vec::new();
        boundaries.try_reserve_exact(parts + 1).ok()?;
        boundaries.resize(parts + 1, 0);
        let last = self.jobs.last()?;
        let cost = |j: &Job| u128::from(j.expr_end) + u128::from(j.ordinal) * 32;
        let total = cost(last);
        for (id, boundary) in boundaries[1..parts].iter_mut().enumerate() {
            let target = total * (id + 1) as u128 / parts as u128;
            *boundary = self.jobs.partition_point(|j| cost(j) < target);
        }
        boundaries[parts] = self.jobs.len();
        let mut workers = Vec::<WorkerResult>::new();
        workers.try_reserve_exact(n).ok()?;
        let syntax = decoder.syntax();
        let boundaries = boundaries.as_slice();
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
                        let late = parts - 1 - id;
                        self.worker(
                            assigned(
                                [
                                    boundaries[id]..boundaries[id + 1],
                                    boundaries[late]..boundaries[late + 1],
                                ],
                                &self.reflections,
                                id,
                                n,
                                |i| self.jobs[i].reflection.is_some(),
                            ),
                            env,
                            syntax,
                            budget,
                        )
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
                    workers.push(result);
                } else {
                    complete = false;
                }
            }
            complete.then_some(())
        })?;
        let (mut peak, mut work, mut missed) = (0u64, 0u64, 0usize);
        for (budget, indices) in workers.iter() {
            peak = peak.checked_add(budget.peak_live_capacity_bytes)?;
            work = work.checked_add(budget.work_charged)?;
            missed += indices.len();
        }
        b.charge_work(work).ok()?;
        b.reserve(peak).ok()?;
        b.release(peak).ok()?;
        if missed == 0 {
            return Some(true);
        }
        let capacity = workers.iter().try_fold(0u64, |sum, (_, v)| {
            sum.checked_add(v.capacity() as u64 * bytes::<Miss>() as u64)
        })?;
        b.reserve(capacity).ok()?;
        let checked = b.progress().checked_declarations;
        let completed = self.repair(&mut workers, boundaries, env, decoder, policy, threads, b);
        b.checked_declarations(checked);
        b.release(capacity).ok()?;
        completed
    }
    #[allow(clippy::too_many_arguments)]
    fn repair(
        &self,
        workers: &mut [WorkerResult],
        boundaries: &[usize],
        source: &Environment,
        decoder: &mut Decoder,
        policy: crate::AxiomPolicy,
        threads: usize,
        b: &mut Budget,
    ) -> Option<bool> {
        let mut env = Environment::default();
        let last_part = boundaries.len() - 2;
        let mut part = last_part;
        for (index, job) in self.jobs.iter().enumerate().rev() {
            while part > 0 && index < boundaries[part] {
                part -= 1;
            }
            let owner = job.reflection.map_or_else(
                || part.min(last_part - part),
                |slot| (slot.get() as usize - 1) % workers.len(),
            );
            let last = &mut workers[owner].1;
            if last.last().map(|m| m.index) != Some(u32::try_from(index).ok()?) {
                continue;
            }
            let miss = last.pop()?;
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
            if miss.expensive && threads > 1 {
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
                    continue;
                }
            }
            if !super::validation::State::verify_original_declaration(
                &env,
                &request,
                job.ordinal,
                decoder,
                b,
                policy,
            )? {
                return Some(false);
            }
        }
        env.retire(b).ok()?;
        Some(workers.iter().all(|(_, v)| v.is_empty()))
    }
    fn worker(
        &self,
        indices: impl Iterator<Item = usize>,
        source: &Environment,
        syntax: (&Names, &Levels, &Expressions),
        mut b: Budget,
    ) -> Option<WorkerResult> {
        let anchor = 0u8;
        let mut env = Environment::default();
        let mut levels = Levels::worker();
        let mut last_universes = None;
        let mut last_authority = None;
        let mut retention = kernel::Retention::default();
        let mut lane = kernel::Lane::default();
        lane.set_stack_base(&anchor);
        let mut missed = Vec::new();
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
            let checked = loop {
                match kernel::frozen_declaration(
                    &env,
                    &request,
                    &scope,
                    &names,
                    syntax.2,
                    &mut levels,
                    &mut b,
                    &mut retention,
                    &mut lane,
                    job.formed_by.is_some(),
                ) {
                    Ok(checked) => break checked,
                    Err(e) if e == ResourceError::Storage.into() && retry_cold => {
                        retention.retire(&mut b).ok()?;
                        retry_cold = false;
                    }
                    Err(e) if e == ResourceError::Storage.into() => break false,
                    Err(_) => return None,
                }
            };
            if checked {
                retention.take_checked_judgment();
                retention.publish();
            } else {
                retention.retire(&mut b).ok()?;
                let miss = Miss {
                    index: u32::try_from(index).ok()?,
                    expensive: b.snapshot().work_charged - start >= kernel::MAX_STEPS,
                };
                append(&mut missed, miss, &mut b).ok()?;
            }
        }
        retention.retire(&mut b).ok()?;
        Some((b.snapshot(), missed))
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
    fn sparse_merge_preserves_frontiers_and_retry_ownership() {
        const JOBS: usize = 9;
        for n in [1, 2, 3, 4, 8, JOBS] {
            let boundary = |i| i * JOBS / (2 * n);
            for mask in 0..(1usize << JOBS) {
                let marked = |i: usize| mask & (1 << i) != 0;
                let indices: Vec<u32> =
                    (0..JOBS).filter(|&i| marked(i)).map(|i| i as u32).collect();
                let mut owners = [None; JOBS];
                for lane in 0..n {
                    let late = 2 * n - 1 - lane;
                    let piece = |i| boundary(i)..boundary(i + 1);
                    let mut last = None;
                    for index in assigned([piece(lane), piece(late)], &indices, lane, n, marked) {
                        assert!(last < Some(index));
                        last = Some(index);
                        assert!(owners[index].replace(lane).is_none());
                    }
                }
                for (i, owner) in owners.into_iter().enumerate() {
                    let part = (0..2 * n).rfind(|&k| boundary(k) <= i).unwrap();
                    let expected = indices
                        .iter()
                        .position(|&x| x as usize == i)
                        .map_or_else(|| part.min(2 * n - 1 - part), |rank| rank % n);
                    assert_eq!(owner, Some(expected));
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
