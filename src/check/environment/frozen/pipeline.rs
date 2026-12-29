//! A lane owns a sequence of jobs and an optional cache. Independent successors
//! can run on other threads. The mailbox only protects the handoff.
//! Each publication supersedes an unread view, including all unseen indices.
use super::*;
#[cfg(feature = "cache-stats")]
use crate::cache_stats::scheduler;
use rayon_core::Scope;
use std::sync::{Arc, Mutex};

macro_rules! lock {
    ($slot:expr, $metric:ident) => {{
        #[cfg(feature = "cache-stats")]
        {
            scheduler::lock($slot.id, &$slot.inbox, |l| &mut l.$metric)
        }
        #[cfg(not(feature = "cache-stats"))]
        {
            $slot.inbox.lock().ok()
        }
    }};
}

struct View {
    jobs: Pending,
    env: Environment<'static>,
    source: Decoder,
}
impl View {
    /// Only the reader clones these handles. Once every lane has let go of
    /// a version it can be refreshed in place, including after a short read.
    fn publish<'a>(
        views: &'a mut Vec<Arc<Self>>,
        jobs: &mut Pending,
        env: &mut Environment,
        decoder: &mut Decoder,
    ) -> Option<&'a Arc<Self>> {
        let handle = match views.iter().position(|v| Arc::strong_count(v) == 1) {
            Some(i) => &mut views[i],
            None => {
                if views.len() == views.capacity() {
                    return None;
                }
                views.push(Arc::new(Self {
                    jobs: Pending::default(),
                    env: Environment::default(),
                    source: Decoder::empty_view(),
                }));
                let v = views.last_mut()?;
                #[cfg(all(
                    feature = "cache-stats",
                    target_os = "linux",
                    target_pointer_width = "64"
                ))]
                scheduler::region(Arc::as_ptr(v), size_of::<Self>());
                v
            }
        };
        // The count only selects a candidate. get_mut enforces exclusivity.
        let view = Arc::get_mut(handle)?;
        #[cfg(feature = "cache-stats")]
        let reused = !view.jobs.jobs.is_empty();
        jobs.jobs.freeze_into(&mut view.jobs.jobs)?;
        jobs.authorities.freeze_into(&mut view.jobs.authorities)?;
        env.freeze_into(&mut view.env)?;
        decoder.freeze_into(&mut view.source)?;
        #[cfg(feature = "cache-stats")]
        scheduler::update(|s| {
            s.snapshots += 1;
            s.reused += u64::from(reused);
        });
        Some(handle)
    }
}

#[derive(Default)]
struct Mailbox {
    // A queued task has no ownership. Only a running check takes this box.
    worker: Option<Box<Worker>>,
    failed: bool,
    retiring: bool,
    latest: Option<Arc<View>>,
    assigned: Column<'static, u32>,
}

struct Slot {
    #[cfg(feature = "cache-stats")]
    id: usize,
    inbox: Mutex<Mailbox>,
}

impl Slot {
    fn new(lanes: usize, b: Budget, _id: usize) -> Self {
        Self {
            #[cfg(feature = "cache-stats")]
            id: _id,
            inbox: Mutex::new(Mailbox {
                worker: Some(Box::new(Worker::new(lanes, b))),
                ..Default::default()
            }),
        }
    }
}

impl crate::resource::Reclaim for Slot {
    fn reclaim(&self, caller: &mut Budget) -> Result<bool, ResourceError> {
        let mut inbox = lock!(self, reclaim).ok_or(ResourceError::Invariant)?;
        if inbox.failed {
            return Err(ResourceError::Invariant);
        }
        if inbox.retiring {
            return Ok(false);
        }
        let Some(w) = &mut inbox.worker else {
            return Ok(false);
        };
        if w.retention.has_published_graph() {
            let mut cache = std::mem::take(&mut w.retention);
            let mut storage = w.b.take_storage();
            // The reader must see an in-flight release as busy until its
            // bytes are back. The worker can already take another job.
            inbox.retiring = true;
            drop(inbox);
            let result = cache.retire(&mut storage);
            lock!(self, reclaim)
                .ok_or(ResourceError::Invariant)?
                .retiring = false;
            caller.parked();
            result?;
            caller.merge(storage).ok_or(ResourceError::Invariant)?;
            cache_event!(Graph, evict());
        }
        Ok(true)
    }
}

// A failed task or panic must wake a waiting reader. The join also
// checks that every borrowed worker was returned successfully.
struct Running<'a> {
    slot: &'a Slot,
    worker: Option<Box<Worker>>,
}
impl Drop for Running<'_> {
    fn drop(&mut self) {
        if let Some(w) = &self.worker {
            let mut inbox = self.slot.inbox.lock().unwrap_or_else(|e| e.into_inner());
            inbox.failed = true;
            w.b.parked();
        }
    }
}

#[derive(Default)]
struct Lane {
    load: u64,
    assigned: Column<'static, u32>,
    slot: Option<Arc<Slot>>,
}

// Return to Rayon between deliveries. A thread awaiting a stolen
// premise can run this lane without draining every later publication
// before it can resume the original proof.
fn schedule(
    scope: &Scope<'_>,
    slot: Arc<Slot>,
    #[cfg(test)] pause: Option<std::sync::mpsc::Receiver<()>>,
) {
    scope.spawn(move |scope| {
        let task = || {
            run(
                &slot,
                #[cfg(test)]
                pause,
            )
        };
        #[cfg(feature = "cache-stats")]
        let task = || scheduler::task(task);
        if task() == Some(true) {
            schedule(
                scope,
                slot,
                #[cfg(test)]
                None,
            );
        }
    });
}

// Consume one published frontier. A newer view covers the unseen suffix.
fn run(slot: &Slot, #[cfg(test)] pause: Option<std::sync::mpsc::Receiver<()>>) -> Option<bool> {
    #[cfg(feature = "cache-stats")]
    let _flush = crate::cache_stats::Worker;
    #[cfg(test)]
    if let Some(pause) = pause {
        pause
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }
    let mut active = Running { slot, worker: None };
    // The assignment belongs to this delivery. Neither forked proofs nor
    // exclusive attempts need a copy of the lane's assignment column.
    let mut inbox = lock!(slot, take)?;
    active.worker = inbox.worker.take();
    let w = active.worker.as_deref_mut()?;
    let view = inbox.latest.take()?;
    let assigned = std::mem::take(&mut inbox.assigned);
    drop(inbox);
    #[cfg(feature = "cache-stats")]
    {
        scheduler::consume(view.jobs.jobs.last()?.ordinal as usize);
        scheduler::lane(slot.id, |l| l.consumed += 1);
    }
    while w.next < assigned.len() {
        let jobs = assigned.as_slice().get(w.next..)?;
        #[cfg(feature = "cache-stats")]
        {
            let n = w.fork_end.saturating_sub(w.next).min(jobs.len());
            let ready = if w.failure.is_none() {
                view.jobs.independent_prefix(&jobs[..n]).max(1)
            } else {
                0
            };
            scheduler::lane(slot.id, |l| {
                l.max_pending = l.max_pending.max(jobs.len());
                l.max_ready = l.max_ready.max(ready);
            });
        }
        view.jobs.execute(&view.env, &view.source, w, jobs)?;
    }
    drop(view);
    let mut inbox = lock!(slot, take)?;
    inbox.worker = active.worker.take();
    inbox.worker.as_ref()?.b.parked();
    // A pending view keeps the task queued. If the inbox was empty,
    // the next publisher sees the returned worker and wakes it up.
    let pending = inbox.latest.is_some();
    if !pending {
        inbox.assigned = assigned;
    }
    Some(pending)
}

#[derive(Default)]
pub(in crate::check::environment) struct Pipeline {
    lanes: Vec<Lane>,
    views: Vec<Arc<View>>,
    published: usize,
    largest: u64,
    previous: Option<(NameId, usize)>,
    dirty: bool,
}

impl Pipeline {
    pub(in crate::check::environment) fn has_pending(&self) -> bool {
        self.dirty
    }
    pub(in crate::check::environment) fn complete(&self, jobs: &Pending) -> bool {
        self.published == jobs.jobs.len()
    }

    // A lane can pin two versions (running and queued). The writer needs
    // one more. Reserve their handles up front, and charge the payloads
    // only for active lanes, independently of thread interleavings.
    const VIEW_BYTES: usize = size_of::<View>() + 2 * size_of::<usize>();
    const WRITER_BYTES: usize = Self::VIEW_BYTES + size_of::<Arc<View>>();
    const SLOT_BYTES: u64 =
        (size_of::<Slot>() + size_of::<Worker>() + 2 * size_of::<usize>() + 2 * Self::VIEW_BYTES)
            as u64;
    const LANE_BYTES: usize =
        size_of::<Lane>() + size_of::<crate::resource::Owner>() + 2 * size_of::<Arc<View>>();

    fn assign(&mut self, parent: NameId, cost: u64, total: u64, b: &mut Budget) -> Option<usize> {
        let lanes = self.lanes.len();
        // After moving an overloaded namespace, try its new lane for
        // subsequent siblings. Apply the same load bound to every job.
        let id = match self.previous {
            Some((prefix, id)) if prefix == parent => id,
            _ => ((u128::from(parent.0.wrapping_mul(0x9e37_79b9)) * lanes as u128) >> 32) as usize,
        };
        // Preserve namespace locality within one indivisible proof of
        // the mean. A single namespace can then feed the entire pool.
        // Count each new source row and each obligation once. Unlike
        // queue length this estimate is independent of completion order.
        self.largest = self.largest.max(cost);
        let mean = total.div_ceil(lanes as u64);
        let id = if self.lanes[id].load + cost <= mean + self.largest {
            id
        } else {
            b.charge_work(lanes as u64).ok()?;
            self.lanes
                .iter()
                .enumerate()
                .min_by_key(|(_, lane)| lane.load)?
                .0
        };
        self.previous = Some((parent, id));
        self.lanes[id].load += cost;
        Some(id)
    }

    pub(in crate::check::environment) fn offer(
        &mut self,
        jobs: &mut Pending,
        decoder: &Decoder,
        b: &mut Budget,
        threads: usize,
    ) -> Option<()> {
        let end = jobs.jobs.len();
        if self.published == end {
            return Some(());
        }
        if end != self.published + 1 {
            return None;
        }
        if self.lanes.is_empty() {
            let n = threads;
            let bytes = n
                .checked_mul(Self::LANE_BYTES)?
                .checked_add(Self::WRITER_BYTES)? as u64;
            b.reserve(bytes).ok()?;
            if self.lanes.try_reserve_exact(n).is_err()
                || self.views.try_reserve_exact(2 * n + 1).is_err()
            {
                self.lanes = Vec::new();
                b.release(bytes).ok()?;
                return None;
            }
            self.lanes.resize_with(n, Lane::default);
            b.share(n).ok()?;
        }
        let job = jobs.jobs.last()?;
        let name = job.name;
        b.charge_work(1).ok()?;
        let parent = decoder
            .syntax()
            .0
            .prefix(name, b)
            .ok()?
            .filter(|&p| p != NameId::ANONYMOUS)
            .unwrap_or(name);
        let lanes = self.lanes.len();
        let cost = u64::from(job.fresh_rows) + 1;
        let total = (job.mark.expression_end() - jobs.base) as u64 + end as u64;
        let id = self.assign(parent, cost, total, b)?;
        let lane = &mut self.lanes[id];
        // Charge the logical publication independently of input chunking.
        b.charge_work(1).ok()?;
        let old = lane.assigned.len();
        // Each successive job goes to exactly one lane. Only its owner
        // can consume that lane's growing assignment prefix.
        append(&mut lane.assigned, u32::try_from(self.published).ok()?, b).ok()?;
        if lane.slot.is_none() {
            if b.reserve(Self::SLOT_BYTES).is_err() {
                lane.assigned.truncate(old);
                return None;
            }
            let slot = b.watch(id, |budget| Slot::new(lanes, budget, id)).ok()?;
            #[cfg(all(
                feature = "cache-stats",
                target_os = "linux",
                target_pointer_width = "64"
            ))]
            scheduler::region(Arc::as_ptr(&slot), size_of::<Slot>());
            lane.slot = Some(slot);
        }
        self.published = end;
        self.dirty = true;
        Some(())
    }

    /// Publish one immutable snapshot to all lanes with new work. An active
    /// lane can consume it without a wakeup. No lane waits for another.
    pub(in crate::check::environment) fn dispatch(
        &mut self,
        scope: Option<&Scope<'_>>,
        jobs: Option<&mut Pending>,
        env: &mut Environment,
        decoder: &mut Decoder,
    ) -> Option<()> {
        if !std::mem::take(&mut self.dirty) {
            return Some(());
        }
        let jobs = jobs?;
        // The open-stream test observes progress before the next read.
        #[cfg(test)]
        let verified = jobs.verified_prefix();
        #[cfg(test)]
        if let Some(done) = crate::run::LATER_DONE.take() {
            if jobs
                .jobs
                .as_slice()
                .iter()
                .skip(127)
                .any(|job| job.result.verified())
            {
                assert_eq!(verified, 0);
                done.send(()).unwrap();
            } else {
                crate::run::LATER_DONE.set(Some(done));
            }
        }
        let view = View::publish(&mut self.views, jobs, env, decoder)?;
        for lane in &mut self.lanes {
            if !lane.assigned.unpublished() {
                continue;
            }
            let slot = lane.slot.as_ref()?;
            let next = Arc::clone(view);
            #[cfg(feature = "cache-stats")]
            let published;
            let (idle, retired) = {
                let mut state = lock!(slot.as_ref(), publish)?;
                if state.failed {
                    return None;
                }
                lane.assigned.freeze_into(&mut state.assigned)?;
                let old = state.latest.replace(next);
                #[cfg(feature = "cache-stats")]
                {
                    published = std::time::Instant::now();
                }
                (state.worker.is_some() && old.is_none(), old)
            };
            #[cfg(feature = "cache-stats")]
            {
                scheduler::publication(published);
                scheduler::lane(slot.id, |l| {
                    l.delivered += 1;
                    l.superseded += u64::from(retired.is_some());
                });
            }
            drop(retired);
            if idle {
                let slot = Arc::clone(slot);
                #[cfg(test)]
                let pause = (lane.assigned[0] == 0)
                    .then(|| crate::run::PAUSE_FIRST.take())
                    .flatten();
                if let Some(scope) = scope {
                    schedule(
                        scope,
                        slot,
                        #[cfg(test)]
                        pause,
                    );
                } else {
                    run(
                        &slot,
                        #[cfg(test)]
                        pause,
                    )?;
                }
            }
        }
        Some(())
    }

    pub(in crate::check::environment) fn finish(
        self,
        jobs: Pending,
        env: &Environment,
        decoder: &Decoder,
        b: &mut Budget,
        team: Option<&rayon_core::ThreadPool>,
    ) -> Option<Option<Problem>> {
        let lanes = self.lanes.len();
        #[cfg(all(
            feature = "cache-stats",
            target_os = "linux",
            target_pointer_width = "64"
        ))]
        for v in &self.views {
            scheduler::region(Arc::as_ptr(v), 0);
        }
        drop(self.views);
        let mut failure: Option<Problem> = None;
        let mut bytes = if self.lanes.is_empty() {
            0
        } else {
            Self::WRITER_BYTES as u64
        };
        for lane in self.lanes {
            bytes += Self::LANE_BYTES as u64 + lane.assigned.allocation();
            let Some(slot) = lane.slot else { continue };
            bytes += Self::SLOT_BYTES;
            #[cfg(feature = "cache-stats")]
            scheduler::lane(slot.id, |l| l.assigned += lane.assigned.len());
            #[cfg(all(
                feature = "cache-stats",
                target_os = "linux",
                target_pointer_width = "64"
            ))]
            scheduler::region(Arc::as_ptr(&slot), 0);
            let inbox = Arc::try_unwrap(slot).ok()?.inbox.into_inner().ok()?;
            let mut w = inbox.worker?;
            if inbox.failed || inbox.latest.is_some() || w.next != lane.assigned.len() {
                return None;
            }
            w.retire_graph()?;
            if let Some(problem) = w.failure
                && failure.is_none_or(|x| problem.index < x.index)
            {
                failure = Some(problem);
            }
            b.merge(w.b)?;
        }
        // A lane's reservation now covers at most one pending job index.
        let pending = if b.deferred() { lanes } else { 0 };
        let scratch = (pending * size_of::<u32>()) as u64;
        b.retire_lanes(bytes - scratch)?;
        let resolve = || jobs.resolve(self.published, failure, env, decoder, b, pending);
        // A retry may leave the reader for a pool thread, including when
        // checking a pipe. Flush that thread's counters before returning.
        #[cfg(feature = "cache-stats")]
        let resolve = || {
            let _flush = crate::cache_stats::Worker;
            scheduler::task(resolve)
        };
        let result = match team {
            Some(pool) if pending > 0 => pool.install(resolve),
            _ => resolve(),
        };
        b.release(scratch).ok()?;
        b.close()?;
        result
    }
}

#[cfg(all(
    test,
    any(target_os = "linux", all(windows, target_pointer_width = "64"))
))]
#[test]
fn a_slow_reader_only_pins_its_own_version() {
    let mut b = Budget::new();
    let mut decoder = Decoder::new(&mut b).unwrap();
    let mut jobs = Pending::default();
    let mut env = Environment::default();
    let mut views = Vec::with_capacity(3);
    // A refused publication must leave a reusable, unpublished slot.
    assert!(View::publish(&mut views, &mut jobs, &mut env, &mut decoder).is_none());
    let mut publish = |row: &[u8]| {
        b.charge_work(row.len() as u64).unwrap();
        decoder.item(row, &mut Default::default(), &mut b).unwrap();
        Arc::clone(View::publish(&mut views, &mut jobs, &mut env, &mut decoder).unwrap())
    };
    let first = publish(br#"{"ie":0,"sort":0}"#);
    let second = publish(br#"{"ie":1,"sort":0}"#);
    let released = Arc::as_ptr(&second);
    drop(second);
    let third = publish(br#"{"ie":2,"sort":0}"#);
    assert_eq!(Arc::as_ptr(&third), released);
    assert_eq!(views.len(), 2);
    drop(views);
    drop(decoder);
    assert_eq!(first.source.syntax().2.len(), 1);
    assert_eq!(third.source.syntax().2.len(), 3);
}

#[test]
fn a_moved_namespace_keeps_its_new_lane_only_while_it_fits() {
    let mut p = Pipeline::default();
    p.lanes.resize_with(4, Lane::default);
    let mut b = Budget::new();
    // One large job followed by many tiny siblings. An overflow should
    // not scatter those siblings across every other cold graph.
    let prefix = NameId(1);
    let mut previous = p.assign(prefix, 12, 12, &mut b).unwrap();
    for total in 13u64..=72 {
        let bound = total.div_ceil(4) + 12;
        let fits = p.lanes[previous].load < bound;
        let lane = p.assign(prefix, 1, total, &mut b).unwrap();
        assert_eq!(lane == previous, fits);
        assert!(p.lanes.iter().all(|l| l.load <= bound));
        previous = lane;
    }
    assert!(p.lanes.iter().all(|l| l.load > 0));
}
