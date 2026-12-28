//! A lane is a sequence of judgments, not a thread. Only its current task
//! can use its cache or spend its allowance. A thief takes both together.
//! Each publication supersedes an unread view, including all unseen indices.
use super::*;
use crate::resource::Snapshot;
use rayon_core::Scope;
use std::sync::{Arc, Mutex};

struct View {
    assigned: Column<'static, u32>,
    jobs: Pending,
    env: Environment<'static>,
    source: Decoder,
}
struct Slot {
    idle: Option<Box<Worker>>,
    latest: Option<Box<View>>,
}
#[derive(Default)]
struct Lane {
    load: u64,
    assigned: Column<'static, u32>,
    slot: Option<Arc<Mutex<Slot>>>,
}

// Publication and the transition to idle use the same short critical section.
// No lock spans a judgment. If a task unwinds or stops, the missing owner
// makes finish fail closed. Rayon propagates a panic after draining the scope.
fn run(
    slot: Arc<Mutex<Slot>>,
    mut worker: Box<Worker>,
    #[cfg(test)] pause: Option<std::sync::mpsc::Receiver<()>>,
) -> Option<()> {
    #[cfg(feature = "cache-stats")]
    let _flush = crate::cache_stats::Worker;
    #[cfg(test)]
    if let Some(pause) = pause {
        pause
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }
    loop {
        let mut state = slot.lock().ok()?;
        let Some(view) = state.latest.take() else {
            state.idle = Some(worker);
            return Some(());
        };
        drop(state);
        let indices = view.assigned.as_slice().get(worker.next..)?;
        view.jobs.worker(
            indices.iter().map(|&i| i as usize),
            &view.env,
            &view.source,
            &mut worker,
        )?;
        worker.next = view.assigned.len();
    }
}

#[derive(Default)]
pub(in crate::check::environment) struct Pipeline {
    lanes: Vec<Lane>,
    start: Option<Snapshot>,
    active: usize,
    failure: Option<Problem>,
    published: usize,
    largest: u64,
}

impl Pipeline {
    pub(in crate::check::environment) fn complete(&self, jobs: &Pending) -> bool {
        self.published == jobs.jobs.len()
    }

    // Each active lane has at most a current and a pending view.
    const SLOT_BYTES: u64 =
        (size_of::<Mutex<Slot>>() + 16 + size_of::<Worker>() + 2 * size_of::<View>()) as u64;

    // If another interval of the same reader growth would not fit, return
    // unused loans before reading more. Only the reader ledger controls
    // this boundary. Observing a racing worker here would change verdicts.
    pub(in crate::check::environment) fn needs_credit(&self, b: &Budget) -> bool {
        self.start.is_some_and(|start| {
            let now = b.snapshot();
            now.peak_live_capacity_bytes - start.live_capacity_bytes > b.remaining_storage()
                || now.work_charged - start.work_charged > b.remaining_work()
        })
    }

    pub(in crate::check::environment) fn offer(
        &mut self,
        scope: Option<&Scope<'_>>,
        jobs: &mut Pending,
        env: &mut Environment,
        decoder: &mut Decoder,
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
                .checked_mul(size_of::<Lane>())?
                .checked_add(size_of::<View>())? as u64;
            b.reserve(bytes).ok()?;
            if self.lanes.try_reserve_exact(n).is_err() {
                b.release(bytes).ok()?;
                return None;
            }
            self.lanes.resize_with(n, Lane::default);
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
        let (cost, width) = jobs.demand(self.published, lanes)?;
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
        let borrowers = lanes - self.active;
        let lane = &mut self.lanes[id];
        lane.load += cost;
        // Seal every dependency before publishing the queue entry. If
        // reservation fails the previous prefix still resolves normally.
        let jobs = Pending {
            jobs: jobs.jobs.freeze(b)?,
            authorities: jobs.authorities.freeze(b)?,
            ..Default::default()
        };
        let env = env.freeze(b)?;
        let source = decoder.freeze(b)?;
        let old = lane.assigned.len();
        append(&mut lane.assigned, u32::try_from(self.published).ok()?, b).ok()?;
        // A lane borrows only when it has a job. Preserve credit for the
        // reader and other potential borrowers. A declined demand can use
        // all unspent credit in source order after the loans are returned.
        if lane.slot.is_none() {
            if b.reserve(Self::SLOT_BYTES).is_err() {
                lane.assigned.truncate(old);
                return None;
            }
            self.start.get_or_insert_with(|| b.begin_overlap());
            let worker = Worker {
                lanes,
                b: b.lend(width, borrowers + width),
                next: old,
                failure: None,
                lane: Default::default(),
                retention: Default::default(),
            };
            lane.slot = Some(Arc::new(Mutex::new(Slot {
                idle: Some(Box::new(worker)),
                latest: None,
            })));
            self.active += 1;
        }
        let Some(assigned) = lane.assigned.freeze(b) else {
            lane.assigned.truncate(old);
            return None;
        };
        let slot = lane.slot.as_ref()?;
        let view = Box::new(View {
            assigned,
            jobs,
            env,
            source,
        });
        let (idle, retired) = {
            let mut state = slot.lock().ok()?;
            (state.idle.take(), state.latest.replace(view))
        };
        // Releasing a snapshot can drop many column handles and free its box.
        drop(retired);
        if let Some(worker) = idle {
            let slot = Arc::clone(slot);
            #[cfg(test)]
            let pause = crate::run::PAUSE_FIRST.take();
            let task = move || {
                run(
                    slot,
                    worker,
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
        self.published = end;
        Some(())
    }

    // The scope has joined. Return actual charges in lane order, retiring
    // optional graphs and preserving job slots and their verified prefix.
    pub(in crate::check::environment) fn settle(&mut self, b: &mut Budget) -> Option<bool> {
        let Some(prior) = self.start.take() else {
            return Some(self.failure.is_none());
        };
        for lane in &mut self.lanes {
            let Some(slot) = lane.slot.take() else {
                continue;
            };
            let slot = Arc::try_unwrap(slot).ok()?.into_inner().ok()?;
            let mut w = slot.idle?;
            if w.next != lane.assigned.len() || slot.latest.is_some() {
                return None;
            }
            w.retention.retire(&mut w.b).ok()?;
            if let Some(problem) = w.failure
                && self.failure.is_none_or(|x| problem.index < x.index)
            {
                self.failure = Some(problem);
            }
            b.reclaim(w.b)?;
        }
        b.end_overlap(prior);
        b.release(Self::SLOT_BYTES * self.active as u64).ok()?;
        self.active = 0;
        Some(self.failure.is_none())
    }

    pub(in crate::check::environment) fn finish(
        mut self,
        jobs: Pending,
        env: &Environment,
        decoder: &Decoder,
        b: &mut Budget,
    ) -> Option<Option<Problem>> {
        self.settle(b)?;
        let mut bytes = if self.lanes.is_empty() {
            0
        } else {
            size_of::<View>() as u64
        };
        for lane in &self.lanes {
            bytes += size_of::<Lane>() as u64 + lane.assigned.allocation();
        }
        drop(self.lanes);
        b.release(bytes).ok()?;
        jobs.resolve(self.published, self.failure, env, decoder, b)
    }
}
