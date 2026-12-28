//! Diagnostic-only scheduler observations. Each thread updates its own rows.
//! Publish them with the existing cache counters, after releasing lane locks.
use serde::Serialize;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Default, Serialize)]
pub(crate) struct Lock {
    calls: u64,
    wait_ns: u64,
    held_ns: u64,
}

impl Lock {
    fn add(&mut self, x: &Self) {
        self.calls += x.calls;
        self.wait_ns += x.wait_ns;
        self.held_ns += x.held_ns;
    }
}

#[derive(Default, Serialize)]
pub(crate) struct Lane {
    pub id: usize,
    pub assigned: usize,
    pub delivered: u64,
    pub superseded: u64,
    pub consumed: u64,
    pub max_pending: usize,
    pub max_ready: usize,
    pub publish: Lock,
    pub take: Lock,
    pub reclaim: Lock,
}

impl Lane {
    fn add(&mut self, x: &Self) {
        self.id = self.id.max(x.id);
        self.assigned = self.assigned.max(x.assigned);
        self.delivered += x.delivered;
        self.superseded += x.superseded;
        self.consumed += x.consumed;
        self.max_pending = self.max_pending.max(x.max_pending);
        self.max_ready = self.max_ready.max(x.max_ready);
        self.publish.add(&x.publish);
        self.take.add(&x.take);
        self.reclaim.add(&x.reclaim);
    }
}

#[derive(Default, Serialize)]
pub(crate) struct Report {
    pub snapshots: u64,
    pub reused: u64,
    pub consumed: u64,
    pub reader_inline_ns: u64,
    pub reader_pool_ns: u64,
    pub reader_drain_ns: u64,
    pub storage_retries: u64,
    pub refusals: Vec<Refusal>,
    #[serde(skip)]
    last_publication: Option<Instant>,
    #[serde(skip)]
    last_judgment: Option<Instant>,
    #[serde(skip)]
    seen: Vec<u64>,
    #[serde(skip)]
    lanes: BTreeMap<usize, Lane>,
}

#[derive(Serialize)]
pub(crate) struct Refusal {
    pub resource: &'static str,
    pub worker: bool,
    pub requested: u64,
    pub available: u64,
    pub local: u64,
}

#[derive(Default)]
struct Local {
    report: Report,
    // A prefix length identifies a publication, even if its storage is reused.
    consumed: Vec<usize>,
}

thread_local! {
    static LOCAL: RefCell<Local> = RefCell::default();
    static READER: Cell<Option<Phase>> = const { Cell::new(None) };
}

pub(crate) fn update(f: impl FnOnce(&mut Report)) {
    LOCAL.with_borrow_mut(|s| f(&mut s.report));
}

pub(crate) fn lane<T>(slot: &T, f: impl FnOnce(&mut Lane)) {
    // The slot lives until every lane joins. Its address stays internal.
    update(|s| f(s.lanes.entry(std::ptr::from_ref(slot).addr()).or_default()));
}

pub(crate) fn consume(end: usize) {
    LOCAL.with_borrow_mut(|s| s.consumed.push(end));
}

pub(crate) fn judgment() {
    update(|s| s.last_judgment = Some(Instant::now()));
}

pub(crate) fn publication(at: Instant) {
    update(|s| s.last_publication = Some(at));
}

impl Report {
    pub(super) fn flush(&mut self) {
        LOCAL.with_borrow_mut(|local| {
            let x = std::mem::take(&mut local.report);
            self.snapshots += x.snapshots;
            self.reused += x.reused;
            self.reader_inline_ns += x.reader_inline_ns;
            self.reader_pool_ns += x.reader_pool_ns;
            self.reader_drain_ns += x.reader_drain_ns;
            self.storage_retries += x.storage_retries;
            self.refusals.extend(x.refusals);
            self.last_publication = self.last_publication.max(x.last_publication);
            self.last_judgment = self.last_judgment.max(x.last_judgment);
            for (slot, row) in x.lanes {
                self.lanes.entry(slot).or_default().add(&row);
            }
            for n in local.consumed.drain(..) {
                let i = n / 64;
                if self.seen.len() <= i {
                    self.seen.resize(i + 1, 0);
                }
                let bit = 1 << (n % 64);
                self.consumed += u64::from(self.seen[i] & bit == 0);
                self.seen[i] |= bit;
            }
        });
    }

    pub(super) fn json(&self) -> serde_json::Value {
        let mut lanes: Vec<_> = self.lanes.values().collect();
        lanes.sort_by_key(|l| l.id);
        let tail = self
            .last_judgment
            .zip(self.last_publication)
            .map(|(j, p)| ns(j.saturating_duration_since(p)));
        let mut row = serde_json::json!(self);
        row["decoder"] = serde_json::json!("inline");
        row["lanes"] = serde_json::json!(lanes);
        row["tail_ns"] = serde_json::json!(tail);
        #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
        if let Some(p) = self.last_publication {
            let elapsed = ns(p.elapsed());
            if let Some(now) = crate::run::parallelism::clock_ns(1) {
                row["publication_mono_ns"] = serde_json::json!(now.saturating_sub(elapsed));
            }
        }
        row
    }
}

fn ns(d: Duration) -> u64 {
    d.as_nanos() as u64
}

#[derive(Clone, Copy)]
enum Phase {
    Inline,
    Pool,
    Drain,
}

// Restore the caller's role on unwinding too. Ignore nested pool tasks
// while an enclosing task already accounts for this reader interval.
pub(crate) struct Reader(Option<Phase>);
impl Reader {
    pub fn start() -> Self {
        Self(READER.replace(Some(Phase::Drain)))
    }
    pub fn admitting(pool: bool) -> Self {
        Self(READER.replace(Some(if pool { Phase::Pool } else { Phase::Inline })))
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        READER.set(self.0);
    }
}

pub(crate) fn task<T>(f: impl FnOnce() -> T) -> T {
    let Some(phase) = READER.take() else {
        return f();
    };
    let _reset = Reader(Some(phase));
    let start = Instant::now();
    let result = f();
    let elapsed = ns(start.elapsed());
    update(|s| match phase {
        Phase::Inline => s.reader_inline_ns += elapsed,
        Phase::Pool => s.reader_pool_ns += elapsed,
        Phase::Drain => s.reader_drain_ns += elapsed,
    });
    result
}

// Record intervals only after unlocking. In particular TLS initialization
// and allocating a new lane row never extend a measured critical section.
pub(crate) fn lock<'a, T, S>(
    slot: &'a S,
    mutex: &'a std::sync::Mutex<T>,
    field: fn(&mut Lane) -> &mut Lock,
) -> Option<impl std::ops::DerefMut<Target = T> + 'a> {
    struct Guard<'a, T, S> {
        guard: std::sync::MutexGuard<'a, T>,
        _timer: Timer<'a, S>,
    }
    struct Timer<'a, S> {
        slot: &'a S,
        field: fn(&mut Lane) -> &mut Lock,
        begin: Instant,
        acquired: Instant,
    }
    impl<S> Drop for Timer<'_, S> {
        fn drop(&mut self) {
            let held = self.acquired.elapsed();
            lane(self.slot, |s| {
                let l = (self.field)(s);
                l.calls += 1;
                l.wait_ns += ns(self.acquired - self.begin);
                l.held_ns += ns(held);
            });
        }
    }
    impl<T, S> std::ops::Deref for Guard<'_, T, S> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.guard
        }
    }
    impl<T, S> std::ops::DerefMut for Guard<'_, T, S> {
        fn deref_mut(&mut self) -> &mut T {
            &mut self.guard
        }
    }
    let begin = Instant::now();
    let guard = mutex.lock().ok()?;
    Some(Guard {
        guard,
        _timer: Timer {
            slot,
            field,
            begin,
            acquired: Instant::now(),
        },
    })
}

// Only the local perf memory recorder requests addresses. They belong
// to the private capture, never the ordinary statistics or verdict.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub(crate) fn region<T>(addr: *const T, bytes: usize) {
    use std::io::Write;
    static RECORD: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("KEFIR_PROOF_RANGES").is_some());
    if *RECORD && let Some(t) = crate::run::parallelism::clock_ns(1) {
        let name = std::any::type_name::<T>()
            .rsplit("::")
            .next()
            .unwrap_or("unknown");
        let _ = writeln!(
            std::io::stderr().lock(),
            "PROOF_RANGE {t} {} {bytes} {name}",
            addr.addr()
        );
    }
}
