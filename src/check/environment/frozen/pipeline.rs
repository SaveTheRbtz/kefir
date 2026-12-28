//! A lane owns a deterministic cache history. Independent successors
//! can run on other threads without taking the cache or its owner lock.
//! Each publication supersedes an unread view, including all unseen indices.
use super::*;
#[cfg(feature = "cache-stats")]
use crate::cache_stats::scheduler;
use rayon_core::Scope;
use std::sync::{Arc, Mutex};

macro_rules! lock {
    ($slot:expr, $mutex:ident, $metric:ident) => {{
        #[cfg(feature = "cache-stats")]
        {
            scheduler::lock($slot, &$slot.$mutex, |l| &mut l.$metric)
        }
        #[cfg(not(feature = "cache-stats"))]
        {
            $slot.$mutex.lock().ok()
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
    active: bool,
    latest: Option<Arc<View>>,
    assigned: Column<'static, u32>,
}

struct Slot {
    inbox: Mutex<Mailbox>,
    owner: Mutex<Worker>,
}

impl crate::resource::Reclaim for Slot {
    fn reclaim(&self) -> Result<(), ResourceError> {
        lock!(self, owner, reclaim)
            .ok_or(ResourceError::Invariant)?
            .displace()
    }
}

#[derive(Default)]
struct Lane {
    load: u64,
    assigned: Column<'static, u32>,
    slot: Option<Arc<Slot>>,
}

// Publication never waits on an active graph. The only other caller
// taking the ownership lock is a reader that ran out of physical memory.
fn run(slot: Arc<Slot>, #[cfg(test)] pause: Option<std::sync::mpsc::Receiver<()>>) -> Option<()> {
    #[cfg(feature = "cache-stats")]
    let _flush = crate::cache_stats::Worker;
    #[cfg(test)]
    if let Some(pause) = pause {
        pause
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }
    let mut worker = lock!(slot.as_ref(), owner, owner)?;
    let w = &mut *worker;
    let mut current = None;
    loop {
        let mut inbox = lock!(slot.as_ref(), inbox, take)?;
        let latest = inbox.latest.take();
        if latest.is_none() && current.is_none() {
            inbox.active = false;
            return Some(());
        }
        if w.b.displaced() {
            drop(inbox);
            #[cfg(feature = "cache-stats")]
            scheduler::lane(slot.as_ref(), |l| {
                l.discarded += u64::from(latest.is_some())
            });
            continue;
        };
        if latest.is_some() {
            std::mem::swap(&mut w.assigned, &mut inbox.assigned);
        }
        drop(inbox);
        // A newer prefix covers the entire unconsumed suffix. Retire
        // the old view outside the publication lock.
        #[cfg(feature = "cache-stats")]
        let delivered = latest.is_some();
        let view = latest.or(current.take())?;
        #[cfg(feature = "cache-stats")]
        {
            if delivered {
                scheduler::consume(view.jobs.jobs.len());
            }
            let jobs = &w.assigned.as_slice()[w.next..];
            let n = w.fork_end.saturating_sub(w.next).min(jobs.len());
            // A pending queue can still have a single runnable owner.
            let ready = if !jobs.is_empty() && w.failure.is_none() {
                view.jobs.independent_prefix(&jobs[..n]).max(1)
            } else {
                0
            };
            scheduler::lane(slot.as_ref(), |l| {
                l.consumed += u64::from(delivered);
                l.max_pending = l.max_pending.max(jobs.len());
                l.max_ready = l.max_ready.max(ready);
            });
        }
        view.jobs.worker(&view.env, &view.source, w)?;
        if w.b.displaced() {
            w.displace().ok()?;
        } else if w.next < w.assigned.len() {
            current = Some(view);
        }
    }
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
        (size_of::<Slot>() + 2 * size_of::<usize>() + 2 * Self::VIEW_BYTES) as u64;
    const LANE_BYTES: usize = size_of::<Lane>()
        + size_of::<Arc<dyn crate::resource::Reclaim>>()
        + 2 * size_of::<Arc<View>>();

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
    ) -> Option<()> {
        let end = jobs.jobs.len();
        if self.published == end {
            return Some(());
        }
        if end != self.published + 1 {
            return None;
        }
        if self.lanes.is_empty() {
            // Stable logical ownership even with fewer execution threads.
            let n = crate::run::parallelism::available();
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
        let total = job.mark.expression_end() as u64 + end as u64;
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
            let slot = b
                .watch(|budget| Slot {
                    inbox: Mutex::default(),
                    owner: Mutex::new(Worker::new(lanes, budget, Column::default())),
                })
                .ok()?;
            #[cfg(all(
                feature = "cache-stats",
                target_os = "linux",
                target_pointer_width = "64"
            ))]
            scheduler::region(Arc::as_ptr(&slot), size_of::<Slot>());
            #[cfg(feature = "cache-stats")]
            scheduler::lane(slot.as_ref(), |l| l.id = id);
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
                let mut state = lock!(slot.as_ref(), inbox, publish)?;
                lane.assigned.freeze_into(&mut state.assigned)?;
                let old = state.latest.replace(next);
                #[cfg(feature = "cache-stats")]
                {
                    published = std::time::Instant::now();
                }
                (!std::mem::replace(&mut state.active, true), old)
            };
            #[cfg(feature = "cache-stats")]
            {
                scheduler::publication(published);
                scheduler::lane(slot.as_ref(), |l| {
                    l.assigned = lane.assigned.len();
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
                let task = move || {
                    run(
                        slot,
                        #[cfg(test)]
                        pause,
                    )
                };
                #[cfg(feature = "cache-stats")]
                let task = move || scheduler::task(task);
                if let Some(scope) = scope {
                    scope.spawn(move |_| {
                        task();
                    });
                } else {
                    task()?;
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
    ) -> Option<Option<Problem>> {
        b.unwatch();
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
        let pinned = b.snapshot().live_capacity_bytes;
        let mut pending = self.lanes;
        // Release retained graphs before a displaced owner needs the pool.
        for lane in &mut pending {
            bytes += Self::LANE_BYTES as u64 + lane.assigned.allocation();
            let Some(slot) = &mut lane.slot else { continue };
            bytes += Self::SLOT_BYTES;
            #[cfg(all(
                feature = "cache-stats",
                target_os = "linux",
                target_pointer_width = "64"
            ))]
            scheduler::region(Arc::as_ptr(slot), 0);
            let slot = Arc::get_mut(slot)?;
            let inbox = slot.inbox.get_mut().ok()?;
            if inbox.active || inbox.latest.is_some() {
                return None;
            }
            let w = slot.owner.get_mut().ok()?;
            if !w.b.displaced() && w.next != lane.assigned.len() {
                return None;
            }
            w.retire_graph()?;
        }
        for lane in pending {
            let Some(slot) = lane.slot else { continue };
            let mut w = Arc::try_unwrap(slot).ok()?.owner.into_inner().ok()?;
            cache_event!(Displaced, lookup(!w.b.displaced()));
            if w.b.displaced() {
                w.b.resume();
                if b.conflict().is_none() {
                    w.assigned = lane.assigned;
                    jobs.worker(env, decoder, &mut w)?;
                    w.retire_graph()?;
                }
            }
            if let Some(problem) = w.failure
                && failure.is_none_or(|x| problem.index < x.index)
            {
                failure = Some(problem);
            }
            b.merge(w.b, pinned)?;
        }
        b.release(bytes).ok()?;
        b.close()?;
        jobs.resolve(self.published, failure, b)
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

#[test]
fn pressure_preserves_the_cold_prefix_and_its_scheduling_and_resource_history() {
    for saved in [0, kernel::CHARGE_BLOCK - 1, kernel::CHARGE_BLOCK + 1] {
        let mut b = Budget::new();
        b.share(1).unwrap();
        let pinned = b.snapshot().live_capacity_bytes;
        let slot = b
            .watch(|budget| Slot {
                inbox: Mutex::default(),
                owner: Mutex::new(Worker::new(2, budget, Column::default())),
            })
            .unwrap();
        {
            let mut w = slot.owner.lock().unwrap();
            w.b.reserve(64).unwrap();
            w.b.release(64).unwrap();
            w.b.charge_work(saved).unwrap();
            w.next = 2;
            w.fork_end = 4;
            w.checkpoint().unwrap();

            w.b.reserve(128).unwrap();
            w.b.charge_work(kernel::CHARGE_BLOCK * 2).unwrap();
            w.next = 7;
            w.fork_end = 8;
        }

        // The reader's request can only succeed by displacing this graph.
        let free = b.remaining_storage();
        b.reserve(free).unwrap();
        b.release(free).unwrap();
        b.unwatch();
        let mut w = Arc::try_unwrap(slot)
            .ok()
            .unwrap()
            .owner
            .into_inner()
            .unwrap();
        assert!(w.b.displaced());
        assert_eq!((w.next, w.fork_end), (2, 4));
        assert_eq!(w.b.snapshot().peak_live_capacity_bytes, 64);
        assert_eq!(w.b.snapshot().live_capacity_bytes, 0);
        w.b.resume();
        // Poison the completed indices. Revisiting either would try to
        // read a job that does not exist.
        for _ in 0..2 {
            append(&mut w.assigned, u32::MAX, &mut b).unwrap();
        }
        Pending::default()
            .worker(&Environment::default(), &Decoder::empty_view(), &mut w)
            .unwrap();
        b.release(w.assigned.allocation()).unwrap();
        w.b.charge_work(kernel::CHARGE_BLOCK).unwrap();
        let before = b.snapshot().work_charged;
        b.merge(w.b, pinned).unwrap();
        assert_eq!(
            b.snapshot().work_charged - before,
            saved + kernel::CHARGE_BLOCK
        );
        b.close().unwrap();
        assert_eq!(b.conflict(), None);
    }
}
