//! Per-thread cache observations for the optional profiling build.
use std::cell::Cell;
use std::io::Write;
use std::sync::{LazyLock, Mutex};
pub(crate) mod scheduler;

#[derive(Clone, Copy)]
enum Measures {
    Probes,
    Capacity,
    Entries,
    Bytes,
    Limited,
}
macro_rules! caches {
    ($($id:ident => $name:literal, $measures:ident;)+) => {
        #[derive(Clone,Copy)]
        pub(crate) enum Cache { $($id),+ }
        const CACHES: &[(&str,Measures)] = &[$(($name,Measures::$measures)),+];
    };
}
caches! {
    Displaced => "worker_graphs", Probes;
    DeclarationStolen => "stolen_declaration_branch", Probes;
    ManagedStorage => "managed_storage", Capacity;
    WorkCharges => "work_charges", Probes;
    DenseBinderRuns => "resident_binders", Probes;
    DenseAppRuns => "resident_app_continuations", Probes;
    SourceProofs => "original_proof_frontiers", Probes;
    BindingsMemo => "binding_substitutions", Bytes;
    SharedLevels => "shared_normalized_levels", Bytes;
    LevelPairs => "universe_pairs", Probes;
    LevelTemplates => "universe_substitutions", Bytes;
    Schema => "schema_matches", Probes;
    FieldWalk => "fieldless_walks", Probes;
    AliasPath => "completed_alias_links", Probes;
    DagStolen => "independent_stolen_branch", Probes;
    DagBranchSteps => "independent_argument_steps", Probes;
    DagGoalReuse => "independent_shared_premise", Probes;
    DagFork => "independent_argument_fork", Probes;
    DagAttempt => "independent_attempt", Probes;
    DagSteps => "independent_steps", Probes;
    DagTime => "independent_ns", Probes;
    DagSources => "independent_sources", Probes;
    DagFieldRange => "field_ranges", Probes;
    DagAbsent => "independent_absent", Probes;
    DagFailureHint => "independent_failure_hint", Probes;
    DagInlinePair => "independent_inline_pairs", Probes;
    DagBinderPair => "independent_binder_pairs", Probes;
    DagSpilledPair => "independent_other_pairs", Probes;
    DagSharedPrefix => "independent_joint_prefix", Probes;
    DagAdjacent => "adjacent_applications", Probes;
    FlatCall => "flat_application_interning", Probes;
    ResolvedCall => "resolved_spine_interning", Probes;
    DagVisibleField => "visible_template_fields", Probes;
    DagProgramBinder => "substitution_binder_is_lambda", Probes;
    DagProgram => "named_delta_compilation", Probes;
    DagProgramRun => "named_delta_execution", Probes;
    SignaturePlan => "signature_compilations", Probes;
    SignatureTail => "signature_implicit_pi_tail", Probes;
    SignatureOpen => "signature_open_result_arguments", Probes;
    SignatureDone => "signature_executions", Probes;
    SignatureResult => "signature_result_reuse", Probes;
    SignatureLength => "signature_checked_domains", Probes;
    DeltaFlat => "flat_delta_calls", Probes;
    SignatureFlat => "flat_signature_calls", Probes;
    SignatureHint => "flat_signature_has_hint", Probes;
    SignatureIdentity => "flat_signature_match", Probes;
    DagProgramWords => "named_delta_bindings_skipped", Probes;
    DagContexts => "independent_context_rows", Bytes;
    Interned => "interned_graph_nodes", Bytes;
    Views => "restored_constant_views", Probes;
    UniverseWalk => "universe_walk", Bytes;
    CanonOf => "canon_of", Entries;
    ConstByCanon => "const_by_canon", Entries;
    LevelEq => "level_eq", Entries;
    LevelIndex => "level_index", Entries;
    LevelSubst => "level_subst", Entries;
    LinstIndex => "linst_index", Entries;
    DirectLevelScope => "direct_level_scope", Probes;
    SuccOf => "succ_of", Entries;
    Producers => "committed_producers", Bytes;
    Naturals => "computed_naturals", Bytes;
    Graph => "retained_graph", Limited;
    Donors => "proof_statement_donors", Bytes;
    Evaluation => "evaluation_memo", Bytes;
}
const COUNT: usize = CACHES.len();

#[derive(Clone, Copy, Default, serde::Serialize)]
struct Counts {
    hits: u64,
    misses: u64,
    admissions: u64,
    evictions: u64,
    capacity_rejections: u64,
    peak_entries: u64,
    peak_slots: u64,
    peak_bytes: u64,
}
impl Counts {
    const EMPTY: Self = Self {
        hits: 0,
        misses: 0,
        admissions: 0,
        evictions: 0,
        capacity_rejections: 0,
        peak_entries: 0,
        peak_slots: 0,
        peak_bytes: 0,
    };
    fn merge(&mut self, other: Self) {
        self.hits = self.hits.saturating_add(other.hits);
        self.misses = self.misses.saturating_add(other.misses);
        self.admissions = self.admissions.saturating_add(other.admissions);
        self.evictions = self.evictions.saturating_add(other.evictions);
        self.capacity_rejections = self
            .capacity_rejections
            .saturating_add(other.capacity_rejections);
        self.peak_entries = self.peak_entries.max(other.peak_entries);
        self.peak_slots = self.peak_slots.max(other.peak_slots);
        self.peak_bytes = self.peak_bytes.max(other.peak_bytes);
    }
}

// A constant, destructor-free TLS block keeps every lookup thread-private.
// Each worker merges its block once after it has finished checking.
thread_local! {
    static LOCAL: [Cell<Counts>; COUNT] = const { [const { Cell::new(Counts::EMPTY) }; COUNT] };
}
static TOTAL: LazyLock<Mutex<([Counts; COUNT], scheduler::Report)>> =
    LazyLock::new(|| Mutex::new(([Counts::EMPTY; COUNT], scheduler::Report::default())));

impl Cache {
    #[inline(always)]
    fn change(self, f: impl FnOnce(&mut Counts)) {
        LOCAL.with(|table| {
            let slot = &table[self as usize];
            let mut counts = slot.get();
            f(&mut counts);
            slot.set(counts);
        });
    }

    #[inline(always)]
    pub(crate) fn score(self, hit: bool, n: u64) {
        self.change(|c| if hit { c.hits += n } else { c.misses += n });
    }
    #[inline(always)]
    pub(crate) fn lookup(self, hit: bool) {
        self.change(|counts| {
            if hit {
                counts.hits = counts.hits.wrapping_add(1);
            } else {
                counts.misses = counts.misses.wrapping_add(1);
            }
        });
    }

    #[inline(always)]
    pub(crate) fn peak(self, bytes: u64) {
        self.change(|c| c.peak_bytes = c.peak_bytes.max(bytes));
    }
    #[inline(always)]
    pub(crate) fn admit(self, entries: usize, slots: usize, bytes: u64) {
        self.change(|c| {
            c.admissions = c.admissions.wrapping_add(1);
            c.peak_entries = c.peak_entries.max(entries as u64);
            c.peak_slots = c.peak_slots.max(slots as u64);
            c.peak_bytes = c.peak_bytes.max(bytes);
        });
    }

    #[inline(always)]
    pub(crate) fn capacity_rejection(self) {
        self.change(|c| c.capacity_rejections = c.capacity_rejections.wrapping_add(1));
    }
    #[inline(always)]
    pub(crate) fn evict(self) {
        self.change(|c| c.evictions = c.evictions.wrapping_add(1));
    }
}

fn flush() {
    LOCAL.with(|table| {
        let mut accumulated = TOTAL.lock().unwrap_or_else(|e| e.into_inner());
        for (total, local) in accumulated.0.iter_mut().zip(table) {
            total.merge(local.take());
        }
        accumulated.1.flush();
    });
}

/// Flush on worker return or unwind. Nested calls on the same thread are safe.
pub(crate) struct Worker;
impl Drop for Worker {
    fn drop(&mut self) {
        flush();
    }
}

/// Write one JSON line with process-wide counts from joined checker threads
/// and the caller. Cache peaks describe individual caches. Managed storage
/// records the largest simultaneous reservation total within a single run.
pub fn write(mut out: impl Write) -> std::io::Result<()> {
    flush();
    let (snapshot, scheduler) = {
        let total = TOTAL.lock().unwrap_or_else(|e| e.into_inner());
        (total.0, total.1.json())
    };
    let mut caches = std::collections::BTreeMap::new();
    for ((name, measures), counts) in CACHES.iter().copied().zip(snapshot) {
        let mut row = serde_json::to_value(counts)?;
        let fields = row.as_object_mut().expect("named counter fields");
        if !matches!(measures, Measures::Limited) {
            fields.remove("capacity_rejections");
        }
        match measures {
            Measures::Capacity => {
                fields.retain(|key, _| matches!(key.as_str(), "hits" | "misses" | "peak_bytes"))
            }
            Measures::Probes => fields.retain(|key, _| key == "hits" || key == "misses"),
            Measures::Entries => {
                fields.remove("peak_bytes");
            }
            Measures::Bytes | Measures::Limited => {}
        }
        caches.insert(name, row);
    }
    #[derive(serde::Serialize)]
    struct Report<T> {
        cache_stats_version: u8,
        caches: T,
        scheduler: serde_json::Value,
    }
    serde_json::to_writer(
        &mut out,
        &Report {
            cache_stats_version: 1,
            caches,
            scheduler,
        },
    )?;
    out.write_all(b"\n")
}
