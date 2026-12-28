//! A lane is a sequence of judgments, not a thread. Only its current task
//! can use its cache or spend its allowance. A thief takes both together.
//! Each publication supersedes an unread view, including all unseen indices.
use super::*;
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
struct Lane {
    assigned: Column<'static, u32>,
    slot: Arc<Mutex<Slot>>,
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
    allowance: Option<(Budget, u64)>,
    space: u64,
    published: usize,
}

impl Pipeline {
    pub(in crate::check::environment) fn complete(&self, jobs: &Pending) -> bool {
        self.published == jobs.jobs.len()
    }

    fn start(&mut self, b: &mut Budget) -> Option<()> {
        // Use the same logical partitions for all physical pool sizes on this
        // host. No running time, queue depth or cache hit can change ownership.
        let n = crate::run::parallelism::available();
        // One current and one waiting prefix per lane, plus the producer.
        let bytes = size_of::<Lane>()
            + size_of::<Mutex<Slot>>()
            + size_of::<Worker>()
            + 16
            + 2 * size_of::<View>();
        self.space = n.checked_mul(bytes)?.checked_add(size_of::<View>())? as u64;
        b.reserve(self.space).ok()?;
        if self.lanes.try_reserve_exact(n).is_err() {
            b.release(self.space).ok()?;
            return None;
        }
        let (allowance, prior) = b.fork()?;
        for _ in 0..n {
            let worker = Worker {
                b: allowance.worker_budget(n as u64)?,
                next: 0,
                failure: None,
                lane: Default::default(),
                retention: Default::default(),
                no_rule: Vec::new(),
            };
            self.lanes.push(Lane {
                assigned: Default::default(),
                slot: Arc::new(Mutex::new(Slot {
                    idle: Some(Box::new(worker)),
                    latest: None,
                })),
            });
        }
        self.allowance = Some((allowance, prior));
        Some(())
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
            self.start(b)?
        }
        let name = jobs.jobs.last()?.name;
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
        jobs.advance();
        #[cfg(test)]
        if jobs.jobs.get(127).is_some_and(|job| job.result.verified())
            && let Some(done) = crate::run::LATER_DONE.take()
        {
            assert_eq!(jobs.verified, 0);
            done.send(()).unwrap();
        }
        let lane = &mut self.lanes[id];
        // Seal every dependency before publishing the queue entry. If
        // reservation fails the previous prefix still resolves normally.
        let jobs = Pending {
            jobs: jobs.jobs.freeze(b)?,
            authorities: jobs.authorities.freeze(b)?,
            universes: jobs.universes.freeze(b)?,
            ..Default::default()
        };
        let env = env.freeze(b)?;
        let source = decoder.freeze(b)?;
        let old = lane.assigned.len();
        append(&mut lane.assigned, u32::try_from(self.published).ok()?, b).ok()?;
        let Some(assigned) = lane.assigned.freeze(b) else {
            lane.assigned.truncate(old);
            return None;
        };
        let view = Box::new(View {
            assigned,
            jobs,
            env,
            source,
        });
        let idle = {
            let mut state = lane.slot.lock().ok()?;
            state.latest = Some(view);
            state.idle.take()
        };
        if let Some(worker) = idle {
            let slot = Arc::clone(&lane.slot);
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

    // Called after the scope drains. Combine in lane order. Check the slots
    // themselves for completion, even when no task reported a failure.
    pub(in crate::check::environment) fn finish(
        mut self,
        jobs: Pending,
        env: &Environment,
        decoder: &mut Decoder,
        threads: usize,
        b: &mut Budget,
    ) -> Option<Option<Problem>> {
        let mut failure = None;
        if let Some((mut child, prior)) = self.allowance.take() {
            for lane in self.lanes.drain(..) {
                let slot = Arc::try_unwrap(lane.slot).ok()?.into_inner().ok()?;
                let mut w = slot.idle?;
                if w.next != lane.assigned.len() || slot.latest.is_some() {
                    return None;
                }
                w.retention.retire(&mut w.b).ok()?;
                if let Some(problem) = w.failure
                    && failure.is_none_or(|x: Problem| problem.index < x.index)
                {
                    failure = Some(problem);
                }
                let usage = w.b.snapshot();
                child.charge_work(usage.work_charged).ok()?;
                child.reserve(usage.peak_live_capacity_bytes).ok()?;
                let bytes = lane.assigned.allocation();
                drop((lane.assigned, w));
                b.release(bytes).ok()?;
            }
            drop(self.lanes);
            b.release(self.space).ok()?;
            b.join((child, prior))?;
        }
        jobs.resolve(self.published, failure, env, decoder, threads, b)
    }
}
