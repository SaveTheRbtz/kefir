//! A lane is a sequence of judgments, not a thread. Only its current task
//! can use its cache. A thief takes the owner and its ledger together.
//! Each publication supersedes an unread view, including all unseen indices.
use super::*;
use rayon_core::Scope;
use std::sync::{Arc, Mutex};

struct View {
    jobs: Pending,
    env: Environment<'static>,
    source: Decoder,
}
#[derive(Default)]
struct Mailbox {
    active: bool,
    latest: Option<(Arc<View>, Column<'static, u32>)>,
}

struct Slot {
    inbox: Mutex<Mailbox>,
    owner: Mutex<Option<Box<Worker>>>,
}

impl crate::resource::Reclaim for Slot {
    fn reclaim(&self) -> Result<(), ResourceError> {
        let worker = self
            .owner
            .lock()
            .map_err(|_| ResourceError::Invariant)?
            .take();
        if let Some(w) = worker {
            w.discard()?;
        }
        Ok(())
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
    let mut owner = slot.owner.lock().ok()?;
    loop {
        let mut inbox = slot.inbox.lock().ok()?;
        let Some((view, assigned)) = inbox.latest.take() else {
            inbox.active = false;
            return Some(());
        };
        drop(inbox);
        let Some(worker) = owner.as_mut() else {
            continue;
        };
        let indices = assigned.as_slice().get(worker.next..)?;
        view.jobs.worker(
            indices.iter().map(|&i| i as usize),
            &view.env,
            &view.source,
            worker,
        )?;
        worker.next = assigned.len();
        if worker.b.displaced() {
            owner.take()?.discard().ok()?;
        }
    }
}

#[derive(Default)]
pub(in crate::check::environment) struct Pipeline {
    lanes: Vec<Lane>,
    published: usize,
    largest: u64,
    dirty: bool,
}

impl Pipeline {
    pub(in crate::check::environment) fn has_pending(&self) -> bool {
        self.dirty
    }
    pub(in crate::check::environment) fn complete(&self, jobs: &Pending) -> bool {
        self.published == jobs.jobs.len()
    }

    // One assignment per running lane, one in its inbox, one under
    // construction. Each may pin a distinct version, including the Arc header.
    const VIEW_BYTES: usize = size_of::<View>() + 2 * size_of::<usize>();
    const ASSIGNMENT_BYTES: usize = Self::VIEW_BYTES + size_of::<Column<'static, u32>>();
    const SLOT_BYTES: u64 = (size_of::<Slot>()
        + 2 * size_of::<usize>()
        + size_of::<Worker>()
        + Self::VIEW_BYTES
        + Self::ASSIGNMENT_BYTES) as u64;

    const LANE_BYTES: usize = size_of::<Lane>() + size_of::<Arc<dyn crate::resource::Reclaim>>();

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
            // The producer can hold one new view while replacing a pending one.
            let bytes = n
                .checked_mul(Self::LANE_BYTES)?
                .checked_add(Self::ASSIGNMENT_BYTES)? as u64;
            b.reserve(bytes).ok()?;
            if self.lanes.try_reserve_exact(n).is_err() {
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
        let id = ((u128::from(parent.0.wrapping_mul(0x9e37_79b9)) * self.lanes.len() as u128) >> 32)
            as usize;
        // Preserve namespace locality within one indivisible proof of
        // the mean. A single namespace can then feed the entire pool.
        // Count each new source row and each obligation once. Unlike
        // queue length this estimate is independent of completion order.
        let lanes = self.lanes.len();
        let cost = jobs.fresh_rows(self.published)? + 1;
        self.largest = self.largest.max(cost);
        let total = u64::from(job.expr_end) + end as u64;
        let mean = total.div_ceil(self.lanes.len() as u64);
        let id = if self.lanes[id].load + cost <= mean + self.largest {
            id
        } else {
            b.charge_work(self.lanes.len() as u64).ok()?;
            self.lanes
                .iter()
                .enumerate()
                .min_by_key(|(_, lane)| lane.load)?
                .0
        };
        let lane = &mut self.lanes[id];
        lane.load += cost;
        // Charge the logical publication independently of input chunking.
        b.charge_work(1).ok()?;
        let old = lane.assigned.len();
        append(&mut lane.assigned, u32::try_from(self.published).ok()?, b).ok()?;
        if lane.slot.is_none() {
            if b.reserve(Self::SLOT_BYTES).is_err() {
                lane.assigned.truncate(old);
                return None;
            }
            let slot = Arc::new(Slot {
                inbox: Mutex::default(),
                owner: Mutex::default(),
            });
            let budget = b.watch(slot.clone()).ok()?;
            *slot.owner.lock().ok()? = Some(Box::new(Worker::new(lanes, budget)));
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
        jobs.advance();
        #[cfg(test)]
        if let Some(done) = crate::run::LATER_DONE.take() {
            if jobs
                .jobs
                .as_slice()
                .iter()
                .skip(127)
                .any(|job| job.result.verified())
            {
                assert_eq!(jobs.verified, 0);
                done.send(()).unwrap();
            } else {
                crate::run::LATER_DONE.set(Some(done));
            }
        }
        let jobs = Pending {
            jobs: jobs.jobs.freeze()?,
            authorities: jobs.authorities.freeze()?,
            ..Default::default()
        };
        let env = env.freeze()?;
        let source = decoder.freeze()?;
        let view = Arc::new(View { jobs, env, source });
        for lane in &mut self.lanes {
            if !lane.assigned.unpublished() {
                continue;
            }
            let assignment = (Arc::clone(&view), lane.assigned.freeze()?);
            let slot = lane.slot.as_ref()?;
            let (idle, retired) = {
                let mut state = slot.inbox.lock().ok()?;
                (
                    !std::mem::replace(&mut state.active, true),
                    state.latest.replace(assignment),
                )
            };
            // The last reference can release every column in the snapshot.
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
        let mut failure: Option<Problem> = None;
        let mut bytes = if self.lanes.is_empty() {
            0
        } else {
            Self::ASSIGNMENT_BYTES as u64
        };
        let lanes = self.lanes.len();
        let pinned = b.snapshot().live_capacity_bytes;
        let mut finish = |mut w: Worker, b: &mut Budget| {
            w.retire_graph()?;
            if let Some(problem) = w.failure
                && failure.is_none_or(|x| problem.index < x.index)
            {
                failure = Some(problem);
            }
            b.merge(w.b, pinned)
        };
        let mut pending = self.lanes;
        for lane in &mut pending {
            bytes += Self::LANE_BYTES as u64 + lane.assigned.allocation();
            let Some(slot) = lane.slot.take() else {
                continue;
            };
            bytes += Self::SLOT_BYTES;
            let slot = Arc::try_unwrap(slot).ok()?;
            let inbox = slot.inbox.into_inner().ok()?;
            if inbox.active || inbox.latest.is_some() {
                return None;
            }
            if let Some(w) = slot.owner.into_inner().ok()? {
                if w.next != lane.assigned.len() {
                    return None;
                }
                cache_event!(Displaced, lookup(true));
                finish(*w, b)?;
                lane.assigned = Default::default();
            }
        }
        // A forced eviction loses graph-local identities. Reconstruct only
        // affected sequences, with all the available storage, at most once.
        for lane in pending {
            if !lane.assigned.is_empty() && b.conflict().is_none() {
                cache_event!(Displaced, lookup(false));
                let mut w = Worker::new(lanes, b.child());
                jobs.worker(
                    lane.assigned.as_slice().iter().map(|&i| i as usize),
                    env,
                    decoder,
                    &mut w,
                )?;
                finish(w, b)?;
            }
        }
        b.release(bytes).ok()?;
        b.close()?;
        jobs.resolve(self.published, failure, b)
    }
}
