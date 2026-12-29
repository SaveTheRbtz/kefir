//! Workers pull judgments in publication order. A cache belongs to this
//! input and one execution stack at a time, including during nested joins.
use super::*;
#[cfg(feature = "cache-stats")]
use crate::cache_stats::scheduler;
use crate::resource::{Reclaim, Reclaimed};
use rayon_core::Scope;
use std::sync::{Arc, Mutex, atomic::AtomicUsize};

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

// Only the cursor is shared on the judgment path. The lock protects the
// current input view and exclusive checkout of a graph between deliveries.
struct Queue {
    next: AtomicUsize,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    // Installation can still fail after a job has been appended.
    latest: Option<(Arc<View>, usize)>,
    workers: Vec<Option<Box<Worker>>>,
    scheduled: usize,
    failed: bool,
    #[cfg(feature = "cache-stats")]
    consumed: bool,
    #[cfg(test)]
    pause: Option<std::sync::mpsc::Receiver<()>>,
}

impl Reclaim for Queue {
    fn reclaim(&self, caller: &mut Budget) -> Result<Reclaimed, ResourceError> {
        let mut state = self.state.lock().map_err(|_| ResourceError::Invariant)?;
        if state.failed {
            return Err(ResourceError::Invariant);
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
        let mut storage = w.b.take_storage();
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

    // The mutex published the view. This cursor only assigns indices.
    // Take a shrinking share of the backlog to reuse nearby computations.
    // With at most one proof per worker left, every claim is a single proof.
    fn claims(&self, end: usize, threads: usize) -> impl Iterator<Item = usize> {
        let until = move |i: usize| i + (end - i).div_ceil(threads);
        std::iter::from_fn(move || {
            let i = self
                .next
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |i| {
                    (i < end).then(|| until(i))
                })
                .ok()?;
            #[cfg(test)]
            if i == 0 {
                let pause = self.state.lock().unwrap().pause.take();
                if let Some(rx) = pause {
                    rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
                }
            }
            Some(i..until(i))
        })
        .flatten()
    }

    fn execute(&self) -> Option<bool> {
        let mut state = self.state.lock().ok()?;
        let (view, end) = state.latest.as_ref()?;
        let end = *end;
        if self.next.load(Ordering::Relaxed) >= end {
            state.scheduled -= 1;
            return Some(false);
        }
        let view = Arc::clone(view);
        #[cfg(feature = "cache-stats")]
        {
            let first = !std::mem::replace(&mut state.consumed, true);
            scheduler::update(|s| {
                s.consumed += u64::from(first);
                s.tasks += 1;
            });
        }
        // A nested join may already be using this thread's preferred graph.
        let slots = &mut state.workers;
        let id = rayon_core::current_thread_index()
            .filter(|&i| slots.get(i).is_some_and(Option::is_some))
            .or_else(|| slots.iter().position(Option::is_some))?;
        let mut active = Running {
            queue: self,
            worker: slots[id].take(),
        };
        drop(state);
        let w = active.worker.as_deref_mut()?;
        let jobs = self.claims(end, w.threads);
        view.jobs.execute(&view.env, &view.source, w, jobs)?;
        // Earlier jobs have all been claimed. They still have to finish
        // before we can select the first failure in source order.
        if w.failure.is_some() {
            self.next.store(usize::MAX, Ordering::Relaxed);
        }
        drop(view);
        let mut state = self.state.lock().ok()?;
        let again = self.next.load(Ordering::Relaxed) < state.latest.as_ref()?.1;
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
            state
                .workers
                .resize_with(threads, || Some(Box::new(Worker::new(threads, b.child()))));
            self.queue = Some(
                b.watch(Queue {
                    next: AtomicUsize::new(0),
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
        let retired = state.latest.replace((Arc::clone(view), self.published));
        let ready = self
            .published
            .saturating_sub(queue.next.load(Ordering::Relaxed));
        let wake = ready.min(state.workers.len() - state.scheduled);
        state.scheduled += wake;
        drop(state);
        drop(retired);
        #[cfg(feature = "cache-stats")]
        scheduler::publication(std::time::Instant::now());
        for _ in 0..wake {
            if let Some(scope) = scope {
                queue.schedule(scope);
            } else {
                queue.run()?;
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
            threads = state.workers.len();
            for worker in state.workers {
                let mut w = worker?;
                w.retire_graph()?;
                if let Some(problem) = w.failure
                    && failure.is_none_or(|x| problem.index < x.index)
                {
                    failure = Some(problem);
                }
                b.merge(w.b)?;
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
    let queue = Queue {
        next: AtomicUsize::new(0),
        state: Mutex::default(),
    };
    let mut early = queue.claims(8, 2);
    assert_eq!(early.next(), Some(0));
    // A later publication extends visibility while the first proof is busy.
    assert_eq!(queue.claims(10, 2).next(), Some(4));
    queue.next.store(usize::MAX, Ordering::Relaxed);
    assert!(early.eq(1..4));
    assert_eq!(queue.claims(12, 2).next(), None);
}
