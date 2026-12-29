//! Diagnostic-only scheduler observations. Each thread updates its own rows.
//! Publish them with the existing cache counters.
use serde::Serialize;
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

#[derive(Default, Serialize)]
pub(crate) struct Report {
    pub snapshots: u64,
    pub reused: u64,
    pub consumed: u64,
    pub tasks: u64,
    pub judgments: u64,
    pub reader_inline_ns: u64,
    pub reader_pool_ns: u64,
    pub reader_drain_ns: u64,
    pub storage_retries: u64,
    pub storage_isolated: u64,
    pub refusals: Vec<Refusal>,
    #[serde(skip)]
    last_publication: Option<Instant>,
    #[serde(skip)]
    last_judgment: Option<Instant>,
}

#[derive(Serialize)]
pub(crate) struct Refusal {
    pub resource: &'static str,
    pub worker: bool,
    pub requested: u64,
    pub available: u64,
    pub local: u64,
}

thread_local! {
    static LOCAL: RefCell<Report> = RefCell::default();
    static READER: Cell<Option<Phase>> = const { Cell::new(None) };
}

pub(crate) fn update(f: impl FnOnce(&mut Report)) {
    LOCAL.with_borrow_mut(f);
}

pub(crate) fn judgment() {
    update(|s| {
        s.judgments += 1;
        s.last_judgment = Some(Instant::now())
    });
}

pub(crate) fn publication(at: Instant) {
    update(|s| s.last_publication = Some(at));
}

impl Report {
    pub(super) fn flush(&mut self) {
        LOCAL.with_borrow_mut(|local| {
            let x = std::mem::take(local);
            self.tasks += x.tasks;
            self.judgments += x.judgments;
            self.consumed += x.consumed;
            self.snapshots += x.snapshots;
            self.reused += x.reused;
            self.reader_inline_ns += x.reader_inline_ns;
            self.reader_pool_ns += x.reader_pool_ns;
            self.reader_drain_ns += x.reader_drain_ns;
            self.storage_retries += x.storage_retries;
            self.storage_isolated += x.storage_isolated;
            self.refusals.extend(x.refusals);
            self.last_publication = self.last_publication.max(x.last_publication);
            self.last_judgment = self.last_judgment.max(x.last_judgment);
        });
    }

    pub(super) fn json(&self) -> serde_json::Value {
        let tail = self
            .last_judgment
            .zip(self.last_publication)
            .map(|(j, p)| ns(j.saturating_duration_since(p)));
        let mut row = serde_json::json!(self);
        row["decoder"] = serde_json::json!("inline");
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
