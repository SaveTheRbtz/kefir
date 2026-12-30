//! Workers pull judgments in publication order. A cache belongs to this
//! input and one execution stack at a time, including during nested joins.
use super::*;
#[cfg(feature = "cache-stats")]
use crate::cache_stats::scheduler;
use crate::resource::{Reclaim, Reclaimed};
use rayon_core::Scope;
use std::sync::{Arc, Mutex};

struct View {
    jobs: Pending,
    env: Environment<'static>,
    source: Decoder,
}
impl View {
    /// Only the reader clones these handles. Once every worker has let go of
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

struct Queue {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    // Installation can still fail after a job has been appended.
    latest: Option<Arc<View>>,
    ready: std::ops::Range<usize>,
    workers: Vec<Option<Box<Worker>>>,
    scheduled: usize,
    failed: bool,
    #[cfg(feature = "cache-stats")]
    consumed: bool,
    #[cfg(test)]
    pause: Option<std::sync::mpsc::Receiver<()>>,
}

impl State {
    fn extend(&mut self, end: usize) -> usize {
        self.ready.end = end;
        let wake = self.ready.len().min(self.workers.len() - self.scheduled);
        self.scheduled += wake;
        wake
    }

    // Keep adjacent proofs on one warm graph. As the queue drains, leave
    // individual proofs available to steal. A worker helping a nested join
    // returns to its suspended proof after a single judgment.
    fn claim(&mut self, helping: bool) -> Option<std::ops::Range<usize>> {
        if self.ready.is_empty() {
            return None;
        }
        let start = self.ready.start;
        self.ready.start += if helping {
            1
        } else {
            self.ready.len().div_ceil(self.workers.len())
        };
        Some(start..self.ready.start)
    }
}

impl Reclaim for Queue {
    fn reclaim(&self, caller: &mut Budget) -> Result<Reclaimed, ResourceError> {
        let mut state = self.state.lock().map_err(|_| ResourceError::Invariant)?;
        if state.failed {
            return Err(ResourceError::Invariant);
        }
        // Retry the reservation after each disposable index. Only retire
        // a graph once every parked worker has given up its index.
        for w in state.workers.iter_mut().flatten() {
            if let Some((index, bytes)) = w.retention.take_source() {
                let mut storage = w.b.take_storage(bytes)?;
                drop(state);
                drop(index);
                storage.release(bytes)?;
                return Ok(Reclaimed::Released);
            }
        }
        let Some(w) = state
            .workers
            .iter_mut()
            .flatten()
            .find(|w| w.retention.has_published_graph())
        else {
            return Ok(if state.workers.iter().any(Option::is_none) {
                Reclaimed::Busy
            } else {
                Reclaimed::Empty
            });
        };
        let mut cache = std::mem::take(&mut w.retention);
        let mut storage = w.b.take_storage(w.b.snapshot().live_capacity_bytes)?;
        drop(state);
        cache.retire(&mut storage)?;
        caller.merge(storage).ok_or(ResourceError::Invariant)?;
        cache_event!(Graph, evict());
        Ok(Reclaimed::Released)
    }
}

// A panic or invariant failure must also wake a reader waiting for memory.
struct Running<'a> {
    queue: &'a Queue,
    worker: Option<Box<Worker>>,
}
impl Drop for Running<'_> {
    fn drop(&mut self) {
        if let Some(w) = &self.worker {
            self.queue
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .failed = true;
            w.b.parked();
        }
    }
}

impl Queue {
    fn schedule(self: &Arc<Self>, scope: &Scope<'_>) {
        let queue = Arc::clone(self);
        scope.spawn(move |scope| {
            #[cfg(feature = "cache-stats")]
            let _flush = crate::cache_stats::Worker;
            if queue.run() == Some(true) {
                queue.schedule(scope);
            }
        });
    }

    fn run(&self) -> Option<bool> {
        #[cfg(feature = "cache-stats")]
        return scheduler::task(|| self.execute());
        #[cfg(not(feature = "cache-stats"))]
        self.execute()
    }

    fn execute(&self) -> Option<bool> {
        // Count the activation even if another consumer got the last job.
        #[cfg(feature = "cache-stats")]
        scheduler::update(|s| s.tasks += 1);
        let mut active = Running {
            queue: self,
            worker: None,
        };
        let mut state = self.state.lock().ok()?;
        if state.ready.is_empty() {
            state.scheduled -= 1;
            return Some(false);
        }
        // A nested join may already be using this thread's preferred graph.
        let slots = &mut state.workers;
        let id = rayon_core::current_thread_index()
            .filter(|&i| slots.get(i).is_some_and(Option::is_some))
            .or_else(|| slots.iter().position(Option::is_some))?;
        active.worker = slots[id].take();
        let w = active.worker.as_deref_mut()?;
        let helping = crate::run::parallelism::helping();
        while let Some(claim) = state.claim(helping) {
            let view = state.latest.clone()?;
            #[cfg(feature = "cache-stats")]
            if !state.consumed {
                state.consumed = true;
                scheduler::update(|s| s.consumed += 1);
            }
            // A range already has independent work. Only single judgments
            // with spare workers or an empty queue offer nested premises.
            let split = claim.len() == 1
                && (state.ready.is_empty() || state.workers.iter().any(Option::is_some));
            #[cfg(test)]
            let pause = state.pause.take();
            drop(state);
            #[cfg(test)]
            if let Some(rx) = pause {
                rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
            }
            for index in claim {
                view.jobs
                    .execute(&view.env, &view.source, w, index, split)?;
                if w.failure.is_some() {
                    break;
                }
            }
            state = self.state.lock().ok()?;
            if w.failure.is_some() {
                // Later publications must not reopen this queue.
                state.ready.start = usize::MAX;
                w.b.stop_admission();
                break;
            }
            if helping || w.b.reader_waiting() {
                break;
            }
        }
        let again = !state.ready.is_empty();
        if !again {
            state.scheduled -= 1;
        }
        state.workers[id] = active.worker.take();
        state.workers[id].as_ref()?.b.parked();
        Some(again)
    }
}

#[derive(Default)]
pub(in crate::check::environment) struct Pipeline {
    queue: Option<Arc<Queue>>,
    views: Vec<Arc<View>>,
    published: usize,
    dirty: bool,
}

impl Pipeline {
    pub(in crate::check::environment) fn has_pending(&self) -> bool {
        self.dirty
    }
    pub(in crate::check::environment) fn complete(&self, jobs: &Pending) -> bool {
        self.published == jobs.jobs.len()
    }

    // One view per running task, the latest publication and the writer.
    fn bytes(n: usize) -> u64 {
        let arc = 2 * size_of::<usize>();
        (size_of::<Queue>()
            + arc
            + n * (size_of::<Option<Box<Worker>>>() + size_of::<Worker>())
            + (n + 2) * (size_of::<View>() + arc + size_of::<Arc<View>>())) as u64
    }
    pub(in crate::check::environment) fn offer(
        &mut self,
        jobs: &Pending,
        b: &mut Budget,
        threads: usize,
    ) -> Option<()> {
        let end = jobs.jobs.len();
        if end == self.published {
            return Some(());
        }
        b.charge_work(1).ok()?;
        if self.queue.is_none() {
            let mut state = State::default();
            b.reserve(Self::bytes(threads)).ok()?;
            self.views.try_reserve_exact(threads + 2).ok()?;
            state.workers.try_reserve_exact(threads).ok()?;
            b.share().ok()?;
            state.workers.resize_with(threads, || {
                Some(Box::new(Worker::new(threads > 1, b.child())))
            });
            self.queue = Some(
                b.watch(Queue {
                    state: Mutex::new(state),
                })
                .ok()?,
            );
        }
        self.published = end;
        self.dirty = true;
        Some(())
    }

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
        let queue = self.queue.as_ref()?;
        let view = View::publish(&mut self.views, jobs, env, decoder)?;
        let mut state = queue.state.lock().ok()?;
        if state.failed {
            return None;
        }
        #[cfg(test)]
        if state.latest.is_none() {
            state.pause = crate::run::PAUSE_FIRST.take();
        }
        #[cfg(feature = "cache-stats")]
        {
            state.consumed = false;
        }
        let retired = state.latest.replace(Arc::clone(view));
        let wake = state.extend(self.published);
        drop(state);
        drop(retired);
        #[cfg(feature = "cache-stats")]
        scheduler::publication(std::time::Instant::now());
        for _ in 0..wake {
            if let Some(scope) = scope {
                queue.schedule(scope);
            } else {
                while queue.run()? {}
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
        let mut threads = 0;
        if let Some(queue) = self.queue {
            let state = Arc::try_unwrap(queue).ok()?.state.into_inner().ok()?;
            if state.failed || state.scheduled != 0 {
                return None;
            }
            drop(state.latest);
            let mut workers = state.workers;
            threads = workers.len();
            // Retire each graph against its own ledger. Only the merge and
            // failure selection need to wait for the other workers.
            crate::run::parallelism::scope(team, |scope| {
                for slot in &mut workers {
                    let mut worker = slot.take()?;
                    if let Some(scope) = scope
                        && worker.retention.has_published_graph()
                    {
                        scope.spawn(move |_| {
                            #[cfg(feature = "cache-stats")]
                            let _flush = crate::cache_stats::Worker;
                            if worker.retention.retire_worker(&mut worker.b).is_some() {
                                *slot = Some(worker);
                            }
                        });
                    } else {
                        worker.retention.retire_worker(&mut worker.b)?;
                        *slot = Some(worker);
                    }
                }
                Some(())
            })?;
            for worker in workers {
                worker?.merge(b, &mut failure)?;
            }
        }
        let pending = if b.deferred() { threads } else { 0 };
        let scratch = (pending * size_of::<u32>()) as u64;
        if threads > 0 {
            b.retire_workers(Self::bytes(threads) - scratch)?;
        }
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
fn a_failure_stops_new_claims_without_cancelling_earlier_work() {
    let mut state = State::default();
    state.workers.resize_with(3, || None);
    assert_eq!(state.extend(8), 3);
    let first = state.claim(false);
    assert_eq!(state.claim(true), Some(3..4));
    assert_eq!(state.extend(10), 0);
    assert_eq!(state.claim(false), Some(4..6));
    assert_eq!(state.claim(false), Some(6..8));
    assert_eq!(state.claim(false), Some(8..9));
    state.ready.start = usize::MAX;
    state.scheduled -= 1;
    assert_eq!(state.extend(12), 0);
    assert_eq!(state.claim(false), None);
    assert_eq!(first, Some(0..3));
}
