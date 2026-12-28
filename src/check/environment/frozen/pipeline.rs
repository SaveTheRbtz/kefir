//! A reader pulls a newer view only when it runs out of work. The writer
//! can replace any unread view: the new prefix includes every earlier job.
//! The only queue entries are indices into the shared job column.
use super::*;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{Builder, Scope};

// The ordering hint is independent of the proof frontier. For ordinary names,
// use the first two components. For very deep names, use a nearer ancestor
// so even a shared path of maximum depth costs at most 32 lookups per job.
fn family(mut name: NameId, names: &Names, b: &mut Budget) -> Option<NameId> {
    let mut key = name;
    for _ in 0..32 {
        b.charge_work(1).ok()?;
        let parent = names.prefix(name, b).ok()?;
        let Some(parent) = parent.filter(|&p| p != NameId::ANONYMOUS) else {
            break;
        };
        key = name;
        name = parent;
    }
    Some(key)
}

struct View {
    assigned: Column<'static, u32>,
    jobs: Pending,
    env: Environment<'static>,
    source: Decoder,
}

#[derive(Default)]
struct Frontier {
    latest: Option<Box<View>>,
    closed: bool,
}
#[derive(Default)]
struct Inbox {
    state: Mutex<Frontier>,
    ready: Condvar,
}

struct Lane<'a> {
    assigned: Column<'static, u32>,
    inbox: Arc<Inbox>,
    handle: WorkerHandle<'a>,
}

fn run_lane(
    b: Budget,
    inbox: Arc<Inbox>,
    #[cfg(test)] pause: Option<std::sync::mpsc::Receiver<()>>,
) -> Option<crate::resource::Snapshot> {
    #[cfg(feature = "cache-stats")]
    let _flush = crate::cache_stats::Worker;
    #[cfg(test)]
    if let Some(pause) = pause {
        pause
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }
    let mut worker = Worker {
        b,
        lane: Default::default(),
        retention: Default::default(),
        no_rule: Vec::new(),
    };
    let mut next = 0;
    loop {
        let mut state = inbox
            .ready
            .wait_while(inbox.state.lock().ok()?, |f| {
                !f.closed && f.latest.is_none()
            })
            .ok()?;
        let Some(view) = state.latest.take() else {
            break;
        };
        drop(state);
        let indices = view.assigned.as_slice().get(next..)?;
        view.jobs.worker(
            indices.iter().map(|&i| i as usize),
            &view.env,
            view.source.syntax(),
            &mut worker,
        )?;
        next = view.assigned.len();
    }
    worker.retention.retire(&mut worker.b).ok()?;
    Some(worker.b.snapshot())
}

pub(in crate::check::environment) struct Pipeline<'s, 'e> {
    scope: &'s Scope<'s, 'e>,
    lanes: usize,
    workers: Vec<Lane<'s>>,
    space: u64,
    allowance: Option<Budget>,
    published: usize,
}
impl Drop for Pipeline<'_, '_> {
    fn drop(&mut self) {
        // Also wake readers if decoding fails or a thread cannot start.
        self.close();
    }
}
impl<'s, 'e> Pipeline<'s, 'e> {
    pub(in crate::check::environment) fn new(scope: &'s Scope<'s, 'e>, threads: usize) -> Self {
        Self {
            scope,
            lanes: threads.saturating_sub(1).max(1),
            space: 0,
            workers: Vec::new(),
            allowance: None,
            published: 0,
        }
    }
    fn close(&self) {
        for lane in &self.workers {
            lane.inbox
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .closed = true;
            lane.inbox.ready.notify_one();
        }
    }
    fn start(&mut self, _first: usize, b: &mut Budget) -> Option<()> {
        let n = self.lanes;
        // At most a current and an unread view per worker, plus the writer.
        let bytes = size_of::<Lane>()
            + size_of::<Worker>()
            + size_of::<crate::resource::Snapshot>()
            + size_of::<Inbox>()
            + 16
            + 2 * size_of::<View>();
        self.space = n.checked_mul(bytes)?.checked_add(size_of::<View>())? as u64;
        b.reserve(self.space).ok()?;
        self.workers.try_reserve_exact(n).ok()?;
        let allowance = b.fork_reader()?;
        for _id in 0..n {
            let budget = allowance.worker_budget(n as u64)?;
            let inbox = Arc::<Inbox>::default();
            let input = Arc::clone(&inbox);
            #[cfg(test)]
            let pause = if _id == _first {
                crate::run::PAUSE_FIRST.take()
            } else {
                None
            };
            let handle = Builder::new()
                .stack_size(kernel::CHECK_STACK)
                .spawn_scoped(self.scope, move || {
                    run_lane(
                        budget,
                        input,
                        #[cfg(test)]
                        pause,
                    )
                })
                .ok()?;
            self.workers.push(Lane {
                assigned: Default::default(),
                inbox,
                handle,
            });
        }
        self.allowance = Some(allowance);
        Some(())
    }

    pub(in crate::check::environment) fn offer(
        &mut self,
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
        let family = family(jobs.jobs.last()?.name, decoder.syntax().0, b)?;
        let owner = family.0.wrapping_mul(0x9e37_79b9);
        let id = ((owner as u128 * self.lanes as u128) >> 32) as usize;
        if self.workers.is_empty() {
            self.start(id, b)?;
        }
        jobs.advance();
        #[cfg(test)]
        if jobs.jobs.get(127).is_some_and(|job| job.result.verified())
            && let Some(done) = crate::run::LATER_DONE.take()
        {
            assert_eq!(jobs.verified, 0);
            done.send(()).unwrap();
        }
        let lane = &mut self.workers[id];
        append(&mut lane.assigned, u32::try_from(self.published).ok()?, b).ok()?;
        let view = Box::new(View {
            assigned: lane.assigned.freeze(b)?,
            jobs: Pending {
                jobs: jobs.jobs.freeze(b)?,
                authorities: jobs.authorities.freeze(b)?,
                universes: jobs.universes.freeze(b)?,
                ..Default::default()
            },
            env: env.freeze(b)?,
            source: decoder.freeze(b)?,
        });
        if lane.inbox.state.lock().ok()?.latest.replace(view).is_none() {
            lane.inbox.ready.notify_one();
        }
        self.published = end;
        Some(())
    }

    pub(in crate::check::environment) fn finish(
        mut self,
        jobs: &mut Pending,
        decoder: &mut Decoder,
        b: &mut Budget,
    ) -> Option<()> {
        if self.published != jobs.jobs.len() {
            return None;
        }
        if self.published == 0 {
            return Some(());
        }
        self.close();
        let mut child = self.allowance.take()?;
        for lane in self.workers.drain(..) {
            let usage = lane.handle.join().ok()??;
            b.release((lane.assigned.capacity() * bytes::<u32>()) as u64)
                .ok()?;
            child.charge_work(usage.work_charged).ok()?;
            child.reserve(usage.peak_live_capacity_bytes).ok()?;
        }
        b.release(self.space).ok()?;
        b.join_reader(child)?;
        decoder.thaw()?;
        decoder.restore_publication(b)?;
        jobs.advance();
        Some(())
    }
}
