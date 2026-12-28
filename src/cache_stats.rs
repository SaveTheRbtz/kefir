//! Per-thread cache observations for the optional profiling build.
use std::cell::Cell;
use std::io::Write;
use std::sync::Mutex;

#[derive(Clone, Copy)]
enum Measures {
    Probes,
    Entries,
    Direct,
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
    DenseBinderRuns => "resident_binders", Probes;
    DenseAppRuns => "resident_app_continuations", Probes;
    SourceProofs => "original_proof_frontiers", Probes;
    Normalized => "full_normalization", Limited;
    Templates => "ordinary_instantiations", Bytes;
    RulePrefixes => "closed_rule_prefixes", Probes;
    StructuralPairs => "structural_pairs", Limited;
    Exposed => "ordinary_heads", Bytes;
    SessionInference => "session_inference", Probes;
    Dependencies => "inference_dependencies", Probes;
    BindingsMemo => "binding_substitutions", Bytes;
    BindingPlans => "binding_plans", Probes;
    SharedLevels => "shared_normalized_levels", Bytes;
    LevelPairs => "universe_pairs", Probes;
    LevelTemplates => "universe_substitutions", Bytes;
    Schema => "schema_matches", Probes;
    FieldWalk => "fieldless_walks", Probes;
    NoRule => "negative_recursor_rules", Probes;
    Ancestors => "environment_ancestors", Direct;
    DirectBinding => "direct_environment_edges", Probes;
    AliasPath => "completed_alias_links", Probes;
    DagStolen => "independent_stolen_branch", Probes;
    DagGoalReuse => "independent_shared_premise", Probes;
    DagFork => "independent_argument_fork", Probes;
    DagAttempt => "independent_attempt", Probes;
    DagSteps => "independent_steps", Probes;
    ReplaySteps => "ordinary_after_independent_steps", Probes;
    DagTime => "independent_ns", Probes;
    ReplayOutcome => "ordinary_replay_completed", Probes;
    ReplayTime => "ordinary_after_independent_ns", Probes;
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
    DagSpill => "independent_protected_sources", Probes;
    Interned => "interned_graph_nodes", Bytes;
    WeakHeads => "weak_head_values", Probes;
    CorePairs => "converted_core_pairs", Probes;
    CoreHeads => "delta_free_values", Probes;
    Views => "restored_constant_views", Probes;
    Nearby => "nearby_thunks", Direct;
    BindingPrefix => "evaluation_binding_prefix", Direct;
    WideBindingPrefix => "wide_evaluation_binding_prefix", Direct;
    BoundValue => "evaluation_bound_values", Probes;
    CheckedArguments => "checked_arguments", Direct;
    NeutralSourceDemand => "bounded_neutral_sources", Probes;
    Leaves => "leaf_results", Direct;
    CopiedNodes => "theorem_copy_nodes", Bytes;
    UniverseWalk => "universe_walk", Bytes;
    HeadPairs => "compared_head_keys", Bytes;
    Readback => "derived_readback", Entries;
    Absent => "absent", Entries;
    AlphaTypes => "alpha_types", Entries;
    ArgProofStatus => "arg_proof_status", Entries;
    ArgsFail => "args_fail", Entries;
    CanonOf => "canon_of", Entries;
    ConstBody => "const_body", Entries;
    ConstByCanon => "const_by_canon", Entries;
    ConstType => "const_type", Entries;
    FreeValues => "free_values", Entries;
    Inference => "infer_cache", Entries;
    LargeReadNodes => "large_read_nodes", Entries;
    LargeReadTypes => "large_read_types", Entries;
    LevelEq => "level_eq", Entries;
    LevelIndex => "level_index", Entries;
    LevelSubst => "level_subst", Entries;
    LinstIndex => "linst_index", Entries;
    DirectLevelScope => "direct_level_scope", Probes;
    LocalIndex => "local_index", Entries;
    ReadEnvironments => "read_environments", Entries;
    DistantReuse => "distant_read_result", Probes;
    ReadBounds => "distant_read_bounds", Entries;
    ReadPlans => "read_plans", Entries;
    RenameIds => "rename_ids", Entries;
    RenamedEnvs => "renamed_envs", Entries;
    RenamedSpines => "renamed_spines", Entries;
    RenamedValues => "renamed_values", Entries;
    RuleTrees => "derived_rule_trees", Entries;
    RuleFailures => "attempt_rule_failures", Entries;
    RuleRhs => "rule_rhs", Entries;
    SourceSupport => "source_support", Entries;
    StrExpansion => "str_expansion", Entries;
    SuccOf => "succ_of", Entries;
    WideReadEnvironments => "wide_read_environments", Entries;
    ClosedChecks => "closed_source_checks", Probes;
    OpenChecks => "open_source_checks", Probes;
    KnownTypes => "evaluated_value_types", Probes;
    Producers => "committed_producers", Bytes;
    Naturals => "computed_naturals", Bytes;
    Graph => "retained_graph", Limited;
    Donors => "proof_statement_donors", Bytes;
    Evaluation => "evaluation_memo", Bytes;
    LeafValues => "evaluated_leaves", Bytes;
    Closures => "closure_index", Bytes;
    PowerComparisons => "natural_power_comparisons", Probes;
    DirectEqual => "direct_equal_values", Direct;
    FreshSpine => "uncollided_equal_spine", Probes;
    FreshEqual => "uncollided_equal_values", Probes;
    Equality => "value_equality", Bytes;
    Values => "value_index", Bytes;
    Cells => "cell_index", Bytes;
    Syntax => "syntax_equality", Bytes;
    EvalReadKeys => "evaluation_read_keys", Direct;
    TypeReadKeys => "type_read_keys", Direct;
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
static TOTAL: Mutex<[Counts; COUNT]> = Mutex::new([Counts::EMPTY; COUNT]);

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
        for (total, local) in accumulated.iter_mut().zip(table) {
            total.merge(local.take());
        }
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
/// and the caller. Each peak describes the largest individual cache instance.
pub fn write(mut out: impl Write) -> std::io::Result<()> {
    flush();
    let snapshot = *TOTAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut caches = std::collections::BTreeMap::new();
    for ((name, measures), counts) in CACHES.iter().copied().zip(snapshot) {
        let mut row = serde_json::to_value(counts)?;
        let fields = row.as_object_mut().expect("named counter fields");
        if !matches!(measures, Measures::Limited) {
            fields.remove("capacity_rejections");
        }
        match measures {
            Measures::Probes => fields.retain(|key, _| key == "hits" || key == "misses"),
            Measures::Entries => {
                fields.remove("peak_bytes");
            }
            Measures::Direct => {
                fields.remove("peak_entries");
            }
            Measures::Bytes | Measures::Limited => {}
        }
        caches.insert(name, row);
    }
    #[derive(serde::Serialize)]
    struct Report<T> {
        cache_stats_version: u8,
        caches: T,
    }
    serde_json::to_writer(
        &mut out,
        &Report {
            cache_stats_version: 1,
            caches,
        },
    )?;
    out.write_all(b"\n")
}
