//! A single writer publishes immutable source prefixes in order. Workers
//! retain one lookahead interval per lane. Only an explicit
//! end of input and a complete, gap-free review permit acceptance.
use super::*;
use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{Builder, Scope},
};

struct Publication {
    jobs: Pending,
    env: Environment<'static>,
    source: Decoder,
    order: Lanes,
}

struct Port<'s> {
    send: SyncSender<Arc<Publication>>,
    ack: Receiver<(usize, Option<usize>)>,
    thread: WorkerHandle<'s>,
}

fn run_lane(
    id: usize,
    b: Budget,
    input: Receiver<Arc<Publication>>,
    done: SyncSender<(usize, Option<usize>)>,
) -> Option<WorkerResult> {
    #[cfg(feature = "cache-stats")]
    let _flush = crate::cache_stats::Worker;
    let mut worker = Worker {
        b,
        lane: Default::default(),
        retention: Default::default(),
        missed: Vec::new(),
        no_rule: Vec::new(),
    };
    let mut next = 0;
    for packet in input {
        let batch = &packet.jobs;
        if batch.start != next {
            return None;
        }
        let end = batch.jobs.len();
        let range = packet.order.assigned(id, end - next).map(|i| next + i);
        batch.worker(range, &packet.env, packet.source.syntax(), &mut worker)?;
        // Drop every reader view before the producer can publish again.
        drop(packet);
        next = end;
        let gap = worker.missed.first().map(|m| m.index as usize);
        done.send((end, gap)).ok()?;
    }
    worker.retention.retire(&mut worker.b).ok()?;
    Some((worker.b.snapshot(), worker.missed))
}

pub(in crate::check::environment) struct Pipeline<'s, 'e> {
    scope: &'s Scope<'s, 'e>,
    threads: usize,
    ports: Vec<Port<'s>>,
    allowance: Option<Budget>,
    // Each message covers an adjacent interval in source order. Only the
    // leading interval can retire. A failed check pins the verified frontier.
    flight: std::collections::VecDeque<(usize, u64)>,
    published: usize,
    verified: usize,
}
impl<'s, 'e> Pipeline<'s, 'e> {
    pub(in crate::check::environment) fn new(scope: &'s Scope<'s, 'e>, threads: usize) -> Self {
        Self {
            scope,
            threads,
            ports: Vec::new(),
            allowance: None,
            flight: Default::default(),
            published: 0,
            verified: 0,
        }
    }
    fn start(&mut self, n: usize, b: &mut Budget) -> Option<()> {
        // One active publication plus one queued interval per lane.
        // A slow lane need not stall all independent lanes on every block.
        let depth = n.checked_add(1)?;
        self.flight.try_reserve_exact(depth).ok()?;
        let overhead = size_of::<Port<'_>>()
            + size_of::<Worker>()
            + size_of::<WorkerResult>()
            + depth
                .checked_mul(size_of::<(usize, Option<usize>)>() + size_of::<Arc<Publication>>())?
            + size_of::<(usize, u64)>();
        b.reserve(n.checked_mul(overhead)? as u64).ok()?;
        self.ports.try_reserve_exact(n).ok()?;
        let allowance = b.fork_reader()?;
        for id in 0..n {
            let budget = allowance.worker_budget(n as u64)?;
            let (send, input) = mpsc::sync_channel(depth);
            let (done, ack) = mpsc::sync_channel(depth);
            let thread = Builder::new()
                .stack_size(kernel::CHECK_STACK)
                .spawn_scoped(self.scope, move || run_lane(id, budget, input, done))
                .ok()?;
            self.ports.push(Port { send, ack, thread });
        }
        self.allowance = Some(allowance);
        Some(())
    }

    fn retire(&mut self, b: &mut Budget) -> Option<()> {
        let (end, space) = self.flight.pop_front()?;
        let mut through = end;
        for p in &self.ports {
            let (seen, gap) = p.ack.recv().ok()?;
            if seen != end {
                return None;
            }
            through = through.min(gap.unwrap_or(end));
        }
        if through < self.verified {
            return None;
        }
        self.verified = through;
        #[cfg(test)]
        crate::run::LAST_VERIFIED.set(through);

        b.release(space).ok()?;
        Some(())
    }

    pub(in crate::check::environment) fn offer(
        &mut self,
        jobs: &mut Pending,
        env: &mut Environment,
        decoder: &mut Decoder,
        b: &mut Budget,
        eof: bool,
    ) -> Option<()> {
        let end = jobs.jobs.len();
        let count = end.checked_sub(self.published)?;
        // Amortize each publication over at least its own size of job
        // descriptors, with enough work for every lane.
        let available = self.threads.checked_sub(1)?.max(1);
        if count == 0
            || !eof && count < available.max(size_of::<Publication>().div_ceil(size_of::<Job>()))
        {
            return Some(());
        }
        if self.ports.is_empty() {
            self.start(available.min(count), b)?;
        }
        if self.flight.len() > self.ports.len() {
            self.retire(b)?;
        }
        let n = self.ports.len();
        let space = (size_of::<Publication>() + 16)
            .checked_add(count.checked_add(n)?.checked_mul(size_of::<u32>())?)?
            as u64;
        b.reserve(space).ok()?;
        let snapshot = Pending {
            start: self.published,
            jobs: jobs.jobs.freeze(b)?,
            authorities: jobs.authorities.freeze(b)?,
            universes: jobs.universes.freeze(b)?,
            ..Pending::default()
        };
        let order = snapshot.plan(decoder.syntax(), n, b)?;
        let publication = Arc::new(Publication {
            jobs: snapshot,
            env: env.freeze(b)?,
            source: decoder.freeze(b)?,
            order,
        });
        for port in &self.ports {
            port.send.send(publication.clone()).ok()?;
        }
        self.published = end;
        self.flight.push_back((end, space));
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
        while !self.flight.is_empty() {
            self.retire(b)?;
        }
        let mut workers = Vec::new();
        workers.try_reserve_exact(self.ports.len()).ok()?;
        let mut child = self.allowance.take()?;
        let mut capacity = 0_u64;
        let mut missed = 0;
        for port in self.ports {
            drop(port.send);
            let w = port.thread.join().ok()??;
            child.charge_work(w.0.work_charged).ok()?;
            child.reserve(w.0.peak_live_capacity_bytes).ok()?;
            missed += w.1.len();
            capacity = capacity.checked_add((w.1.capacity() * size_of::<Miss>()) as u64)?;
            workers.push(w);
        }
        b.join_reader(child)?;
        decoder.thaw()?;
        decoder.restore_publication(b)?;
        if (missed == 0) != (self.verified == self.published) {
            return None;
        }
        b.reserve(capacity).ok()?;
        jobs.outstanding = Some(merge_misses(workers, b)?);
        b.release(capacity).ok()?;
        Some(())
    }
}

// The number of repairs can be far smaller than the number of jobs.
// Retain just their indices and flags, never a job-sized owner array.
pub(super) fn merge_misses(workers: Vec<WorkerResult>, b: &mut Budget) -> Option<Vec<Miss>> {
    let mut rows = Vec::new();
    let total = workers
        .iter()
        .try_fold(0usize, |n, (_, v)| n.checked_add(v.len()))?;
    if total == 0 {
        return Some(rows);
    }
    b.grow_vec(&mut rows, total).ok()?;
    b.charge_work((total as u64).checked_mul(u64::from(total.ilog2()) + 2)?)
        .ok()?;
    for (_, part) in workers {
        rows.extend(part);
    }
    rows.sort_unstable_by_key(|v| v.index);
    if rows.windows(2).any(|p| p[0].index == p[1].index) {
        return None;
    }
    Some(rows)
}
