//! Completed semantic state owned by one validation::State.
//! Original syntax/name origin is the enclosing State's existing caller premise.
//! No TLS, borrowed metadata, ambient parameter slice or private staging escapes.
use super::*;

struct Owned {
    dag_graph: dag::Stored,
    consts: Vec<CInfo>,
    constant_epoch: u32,
    // This hint only schedules a fresh isolated retry after ordinary checking
    // fails. Restored positive caches may bypass the lookup that first set it.
    wants_quot: bool,
    const_by_canon: Map<u32, u32>,
    vals: Values,
    type_cache: TypePages,
    cells: Spines,
    envs: Vec<EnvNode>,
    locals: Vec<u32>,
    linsts: Vec<LInst>,
    linst_levels: Vec<LevelId>,
    linst_index: Map<u64, u32>,
    nats: Vec<NatLit>,
    let_marks: Vec<u64>,
    memo: Exact,
    clo_index: Lossy<Candidate<[u32; 2]>, u32>,
    env_index: NodeIndex,
    infer_cache: Map<(u32, u32, u32), Inferred>,
    const_type: Map<(u32, u32), u32>,
    const_body: Map<(u32, u32), u32>,
    absent: Map<u32, u64>,
    arg_proof_status: Map<(u32, u32), bool>,
    rule_rhs: Map<(u32, u32, u32), u32>,
    level_subst: Map<(u32, u32), LevelId>,
    // Completed comparisons refer to the same immutable level rows as the
    // substitutions. Both ordered inputs and the normalization rule survive.
    level_eq: Map<(u32, u32), bool>,
    canon_of: Map<u32, LevelId>,
    level_index: Map<(u8, u32, u32), LevelId>,
    succ_of: Map<u32, LevelId>,
    eq_ok: Lossy<(u32, u32), ()>,
    val_index: Lossy<Candidate<()>, u32>,
    cell_index: Lossy<SequenceKey, u32>,
    local_index: Map<(u32, u32), u32>,
    str_expansion: Map<u32, u32>,
    scratch: Vec<Scratch>,
    source_support: Map<u32, u64>,
    read_environments: Map<(u64, [u32; 16]), u32>,
    wide_read_environments: Map<read_wide::RepresentativeKey, u32>,
    read_plans: Map<u32, Option<[u64; 4]>>,
    read_bounds: Map<u32, u64>,
    large_read_nodes: Map<(u32, u32, u32), u32>,
    large_read_types: Map<read_large::LargeReadKey, u32>,
    alpha_types: Map<AlphaKey, (u32, [u32; 8])>,
    rename_ids: Map<(u32, [u32; 8], [u32; 8]), u32>,
    renamed_values: Map<(u32, u32), u32>,
    renamed_spines: Map<(u32, u32), u32>,
    renamed_envs: Map<(u32, u64, u32), u32>,
    nat_type: u32,
    nat_ctors: Option<(u32, u32, u32)>,
    derived: derived::Kept,
}
impl Owned {
    fn take(k: &mut Kernel<'_, '_, '_>) -> Self {
        Self {
            dag_graph: std::mem::take(&mut k.dag_graph),
            consts: std::mem::take(&mut k.consts),
            constant_epoch: k.constant_epoch,
            wants_quot: k.wants_quot,
            const_by_canon: std::mem::take(&mut k.const_by_canon),
            vals: std::mem::take(&mut k.vals),
            type_cache: std::mem::take(&mut k.type_cache),
            cells: std::mem::take(&mut k.cells),
            envs: std::mem::take(&mut k.envs),
            locals: std::mem::take(&mut k.locals),
            linsts: std::mem::take(&mut k.linsts),
            linst_levels: std::mem::take(&mut k.linst_levels),
            linst_index: std::mem::take(&mut k.linst_index),
            nats: std::mem::take(&mut k.nats),
            let_marks: std::mem::take(&mut k.let_marks),
            memo: std::mem::take(&mut k.memo),
            clo_index: std::mem::take(&mut k.clo_index),
            env_index: std::mem::take(&mut k.env_index),
            infer_cache: std::mem::take(&mut k.infer_cache),
            const_type: std::mem::take(&mut k.const_type),
            const_body: std::mem::take(&mut k.const_body),
            absent: std::mem::take(&mut k.absent),
            arg_proof_status: std::mem::take(&mut k.arg_proof_status),
            rule_rhs: std::mem::take(&mut k.rule_rhs),
            level_subst: std::mem::take(&mut k.level_subst),
            level_eq: std::mem::take(&mut k.level_eq),
            canon_of: std::mem::take(&mut k.canon_of),
            level_index: std::mem::take(&mut k.level_index),
            succ_of: std::mem::take(&mut k.succ_of),
            eq_ok: std::mem::take(&mut k.eq_ok),
            val_index: std::mem::take(&mut k.val_index),
            cell_index: std::mem::take(&mut k.cell_index),
            local_index: std::mem::take(&mut k.local_index),
            str_expansion: std::mem::take(&mut k.str_expansion),
            scratch: std::mem::take(&mut k.scratch),
            source_support: std::mem::take(&mut k.source_support),
            read_environments: std::mem::take(&mut k.read_environments),
            wide_read_environments: std::mem::take(&mut k.wide_read_environments),
            read_plans: std::mem::take(&mut k.read_plans),
            read_bounds: std::mem::take(&mut k.read_bounds),
            large_read_nodes: std::mem::take(&mut k.large_read_nodes),
            large_read_types: std::mem::take(&mut k.large_read_types),
            alpha_types: std::mem::take(&mut k.alpha_types),
            rename_ids: std::mem::take(&mut k.rename_ids),
            renamed_values: std::mem::take(&mut k.renamed_values),
            renamed_spines: std::mem::take(&mut k.renamed_spines),
            renamed_envs: std::mem::take(&mut k.renamed_envs),
            nat_type: k.nat_type,
            nat_ctors: k.nat_ctors,
            derived: k.derived.take_kept(),
        }
    }
    fn install(self, k: &mut Kernel<'_, '_, '_>) {
        {
            k.dag_graph = self.dag_graph;
        }
        k.consts = self.consts;
        // start checks overflow before ownership transfer; old view stamps are stale.
        k.constant_epoch = self.constant_epoch + 1;
        k.wants_quot |= self.wants_quot;
        k.const_by_canon = self.const_by_canon;
        k.vals = self.vals;
        k.type_cache = self.type_cache;
        k.cells = self.cells;
        k.envs = self.envs;
        k.bindings = eval::Bindings::default();
        k.wide_bindings = None;
        k.locals = self.locals;
        k.linsts = self.linsts;
        k.linst_levels = self.linst_levels;
        k.linst_index = self.linst_index;
        k.nats = self.nats;
        k.let_marks = self.let_marks;
        k.memo = self.memo;
        k.clo_index = self.clo_index;
        k.env_index = self.env_index;
        k.infer_cache = self.infer_cache;
        k.const_type = self.const_type;
        k.const_body = self.const_body;
        k.absent = self.absent;
        k.arg_proof_status = self.arg_proof_status;
        k.rule_rhs = self.rule_rhs;
        k.level_subst = self.level_subst;
        k.level_eq = self.level_eq;
        k.canon_of = self.canon_of;
        k.level_index = self.level_index;
        k.succ_of = self.succ_of;
        k.eq_ok = self.eq_ok;
        k.val_index = self.val_index;
        k.cell_index = self.cell_index;
        k.local_index = self.local_index;
        k.str_expansion = self.str_expansion;
        k.scratch = self.scratch;
        k.source_support = self.source_support;
        k.read_environments = self.read_environments;
        k.wide_read_environments = self.wide_read_environments;
        k.read_plans = self.read_plans;
        k.read_bounds = self.read_bounds;
        k.large_read_nodes = self.large_read_nodes;
        k.large_read_types = self.large_read_types;
        k.alpha_types = self.alpha_types;
        k.rename_ids = self.rename_ids;
        k.renamed_values = self.renamed_values;
        k.renamed_spines = self.renamed_spines;
        k.renamed_envs = self.renamed_envs;
        k.nat_type = self.nat_type;
        k.nat_ctors = self.nat_ctors;
        k.derived.install_kept(self.derived);
    }
}

struct Snapshot {
    raw_imax_rebuild: bool,
    state: Owned,
    levels: Vec<crate::syntax::levels::Level>,
    source_level_end: usize,
    source_expression_end: usize,
    before: usize,
    // Payload only. The persistent one-slot allocation belongs to Retention.
    reserved: u64,
}

// Both configurations charge the retained allocation to the live run budget.
pub(super) const QUOTA: u64 = if cfg!(feature = "large-graph-cache") {
    512 << 20
} else {
    20 << 20
};

// Constant-size reachability evidence in test binaries only; no production
// state, event, charge or per-declaration telemetry is added.

/// At most one exclusive attempt can borrow this State-owned container.
/// Construction invariant: slot capacity/length are at most one; a populated
/// unpublished slot is pending and cannot be queried before State installs it.
/// The header stays charged while empty; payload charges move with its graph.
#[derive(Default)]
pub(in crate::check::environment) struct Retention {
    graph: GraphRetention,
    source: SourceJudgments,
}

#[derive(Default)]
pub(super) struct GraphRetention {
    slot: Vec<Snapshot>,
    published: bool,
    checked_judgment: bool,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Retention>() == 176);

/// Evaluate every cleanup first. An internal failure dominates a resource
/// decline, matching the existing attempt/session cleanup selection.
pub(in crate::check::environment) fn select_cleanup<const N: usize>(
    results: [Result<(), ResourceError>; N],
) -> Result<(), ResourceError> {
    let errors = results.map(Result::err);
    let selected = errors
        .into_iter()
        .flatten()
        .find(|error| {
            error.failure_report().outcome
                == crate::resource::failure::FailureOutcome::InternalError
        })
        .or_else(|| errors.into_iter().flatten().next());
    selected.map_or(Ok(()), Err)
}

fn retire_snapshot(snapshot: Snapshot, budget: &mut Budget) -> Result<(), ResourceError> {
    let bytes = snapshot.reserved;
    // All other retained elements have constant-time destruction. Big literal
    // digit buffers need one deallocation per literal, charged once by count.
    let work = budget.charge_work(snapshot.state.nats.len() as u64 + 1);
    drop(snapshot);
    let release = budget.release(bytes);
    select_cleanup([work, release])
}

fn release(k: &mut Kernel<'_, '_, '_>, bytes: u64) -> R<()> {
    let remaining = k
        .reserved
        .checked_sub(bytes)
        .ok_or(ResourceError::Invariant)?;
    k.b.release(bytes)?;
    k.reserved = remaining;
    Ok(())
}
fn drop_vec<T: crate::resource::charged::Charged>(
    k: &mut Kernel<'_, '_, '_>,
    values: Vec<T>,
) -> R<()> {
    let bytes = if values.is_empty() {
        0
    } else {
        logical(values.len()) * crate::resource::charged::bytes::<T>()
    };
    drop(values);
    release(k, bytes as u64)
}
pub(super) fn drop_map<K, V>(k: &mut Kernel<'_, '_, '_>, values: Map<K, V>) -> R<()>
where
    (K, V): crate::resource::charged::Charged,
{
    let bytes = if values.is_empty() {
        0
    } else {
        map_bytes::<K, V>(logical(values.len()))
    };
    drop(values);
    release(k, bytes as u64)
}
fn index_charge<K: LossyKey, V: Copy>(index: &Lossy<K, V>) -> usize
where
    Option<(K::Stamp, V)>: crate::resource::charged::Charged,
{
    index.size * Lossy::<K, V>::SLOT
}

fn drop_lossy<K: LossyKey, V: Copy>(k: &mut Kernel<'_, '_, '_>, values: Lossy<K, V>) -> R<()>
where
    Option<(K::Stamp, V)>: crate::resource::charged::Charged,
{
    let bytes = index_charge(&values);
    drop(values);
    release(k, bytes as u64)
}

// Keep the graph retention policy independent of how the inference
// result is packed. Price a full ID and checked flag on every profile.
// Only the handoff estimate includes this difference. Real allocations,
// releases and the snapshot reservation always use the stored layout.
fn inference_padding(len: usize) -> u64 {
    if len == 0 {
        return 0;
    }
    let capacity = logical(len);
    let separate = map_bytes::<(u32, u32, u32), (u32, bool)>(capacity);
    let stored = map_bytes::<(u32, u32, u32), Inferred>(capacity);
    (separate - stored) as u64
}

#[test]
fn inference_retention_weight_tracks_capacity_across_profiles() {
    assert_eq!(inference_padding(0), 0);
    for len in [1, 4, 5, 8, 9, 4096, 4097] {
        let capacity = logical(len);
        let stored = map_bytes::<(u32, u32, u32), Inferred>(capacity);
        let separate = map_bytes::<(u32, u32, u32), (u32, bool)>(capacity);
        assert_eq!(stored as u64 + inference_padding(len), separate as u64);
    }
}

// Estimate the size of one graph per worker when grouping jobs. Price
// one value, binding, cell, index entry, inference and evaluation per
// input expression, assuming half-full arrays. Include the next evaluation
// table and pad narrow rows just as capture does. This is a scheduling
// hint. The real allocations and retention checks are unchanged.
const BYTES_PER_SOURCE: u64 = {
    use crate::resource::charged::bytes;
    let value = bytes::<ValueRow>() + if EXTRA_CORE == 0 { bytes::<u32>() } else { 0 };
    let graph = value + bytes::<EnvNode>() + bytes::<Cell>() + 2 * bytes::<u32>();
    let inference = bytes::<((u32, u32, u32), (u32, bool))>() + 1;
    2 * (graph + inference + 3 * Exact::SLOT) as u64
};

#[test]
fn scheduling_estimate_respects_graph_quota_and_remaining_storage() {
    let mut b = Budget::new();
    let n = 3;
    let rows = (n as u64 * QUOTA / BYTES_PER_SOURCE) as u32;
    assert!(Retention::fits_source(rows, n, &b));
    assert!(!Retention::fits_source(rows + 1, n, &b));
    let available = crate::resource::profile::MANAGED_LIVE_BYTES - b.snapshot().live_capacity_bytes;
    b.reserve(available - BYTES_PER_SOURCE).unwrap();
    assert!(Retention::fits_source(1, n, &b));
    assert!(!Retention::fits_source(2, n, &b));
}

impl Retention {
    pub(in crate::check::environment) fn fits_source(rows: u32, lanes: usize, b: &Budget) -> bool {
        let total = u64::from(rows) * BYTES_PER_SOURCE;
        total.div_ceil(lanes as u64) <= QUOTA && b.has_storage_headroom(total)
    }

    pub(in crate::check::environment) fn has_published_graph(&self) -> bool {
        self.graph.published
    }

    pub(super) fn stores_for_attempt(&mut self) -> (&mut GraphRetention, &mut SourceJudgments) {
        (&mut self.graph, &mut self.source)
    }

    pub(super) fn record_checked_judgment(&mut self, checked: bool) {
        self.graph.checked_judgment = checked;
    }

    pub(in crate::check::environment) fn take_checked_judgment(&mut self) -> bool {
        std::mem::take(&mut self.graph.checked_judgment)
    }

    pub(super) fn abandon_source_judgments(&mut self) {
        self.graph.checked_judgment = false;
        self.source.abandon();
    }

    pub(super) fn eligible(k: &Kernel<'_, '_, '_>, request: &Request<'_>) -> bool {
        k.quot_types.is_none()
            && k.formation.is_none()
            && k.checked_context.is_none()
            && k.mode == Mode::Safe
            && request.safety == Safety::Safe
            && matches!(request.kind, Kind::Definition | Kind::Theorem)
    }

    /// Called only after session cleanup, publication and checked-count update.
    /// No allocation, charge or other fallible operation follows installation.
    pub(in crate::check::environment) fn publish(&mut self) {
        self.source.publish();
        self.graph.published = !self.graph.slot.is_empty();
    }

    /// Idempotent terminal retirement, including early justified rejection.
    /// Drop every owner before selecting errors; a resource failure proves no
    /// negative and can never leave enough state to resume checking.
    pub(in crate::check::environment) fn retire(
        &mut self,
        budget: &mut Budget,
    ) -> Result<(), ResourceError> {
        let graph = self.graph.retire(budget);
        let judgments = self.source.retire(budget);
        select_cleanup([graph, judgments])
    }
}

impl GraphRetention {
    fn allocate_header(&mut self, budget: &mut Budget) -> Result<(), ResourceError> {
        if self.slot.capacity() == 1 {
            return Ok(());
        }
        if self.slot.capacity() != 0 || !self.slot.is_empty() {
            return Err(ResourceError::Invariant);
        }
        budget.charge_work(1)?;
        let bytes = crate::resource::charged::bytes::<Snapshot>() as u64;
        budget.reserve(bytes)?;
        let mut slot = Vec::new();
        if slot.try_reserve_exact(1).is_err() {
            let release = budget.release(bytes);
            return select_cleanup([Err(ResourceError::Allocation), release]);
        }
        if slot.capacity() != 1 {
            drop(slot);
            let release = budget.release(bytes);
            return select_cleanup([Err(ResourceError::Invariant), release]);
        }
        budget.observe(crate::resource::Event::Allocations, 1);
        self.slot = slot;
        Ok(())
    }

    pub(super) fn restore(&mut self, k: &mut Kernel<'_, '_, '_>) -> R<bool> {
        if k.reserved != 0
            || self.slot.len() > 1
            || self.slot.capacity() > 1
            || self.published == self.slot.is_empty()
        {
            return Err(ResourceError::Invariant.into());
        }
        self.published = false; // clear before any fallible work or ownership move
        let Some(snapshot) = self.slot.pop() else {
            cache_event!(Graph, lookup(false));
            return Ok(false);
        };
        if snapshot.source_expression_end > k.expression_end
            || snapshot.source_level_end > k.level_end
            || snapshot.raw_imax_rebuild != k.levels.has_raw_imax_rebuild()
            || snapshot.before > k.before
            || snapshot.state.constant_epoch == u32::MAX
        {
            cache_event!(Graph, lookup(false));
            cache_event!(Graph, evict());
            retire_snapshot(snapshot, k.b)?;
            return Ok(false);
        }
        let Snapshot {
            state,
            levels,
            source_level_end: _,
            source_expression_end: _,
            before: _,
            raw_imax_rebuild: _,
            reserved,
        } = snapshot;
        // The graph owns its generated level handles independently of the
        // decoder. Transfer its charged allocation without copying any rows.
        k.reserved = reserved
            .checked_sub(crate::syntax::levels::Level::allocation_bytes(
                levels.capacity(),
            ))
            .ok_or(ResourceError::Invariant)?;
        k.levels.restore_graph(levels)?;
        state.install(k);
        cache_event!(Graph, lookup(true));
        // The substitution frontier remains the original source frontier.
        // Restoring generated rows grants no additional input scope.
        Ok(true)
    }

    pub(super) fn capture(&mut self, k: &mut Kernel<'_, '_, '_>) -> R<()> {
        if !k.natural_store.is_empty()
            || !k.binders.is_empty()
            || !k.free_values.is_empty()
            || k.quot_types.is_some()
        {
            return Ok(());
        }
        if !self.slot.is_empty() || self.published {
            return Err(ResourceError::Invariant.into());
        }

        let level_bytes = k.levels.graph_bytes();
        // Each cached declaration span indexes the immutable committed prefix.
        if !k.distant.is_empty() {
            let links = std::mem::take(&mut k.distant);
            drop_vec(k, links)?;
        }
        let failures = std::mem::take(&mut k.args_fail);
        drop_map(k, failures)?;
        let syntax = std::mem::take(&mut k.syn_ok);
        drop_lossy(k, syntax)?;
        // Only positive rule trees travel with the graph.
        k.keep_trees()?;
        // Leave room for the next evaluation table when deciding whether
        // to carry this graph into another declaration. Doubling admits
        // the replacement while the current table is still charged.
        // This estimate affects retention only. The real reservation
        // still happens at growth, including within a single declaration.
        let replacement = k.memo.slots.len() as u64 * 2 * Exact::SLOT as u64;
        // The tables grow independently. Reserve space here for the
        // larger possible replacement. Each real allocation is charged in full.
        let leaf_bytes = k.memo.leaves.rows.len() as u64 * 2 * LeafTable::BYTES as u64;
        let replacement = replacement.max(leaf_bytes).max(k.dag_graph.replacement());
        let footprint = k
            .reserved
            .saturating_add(if EXTRA_CORE == 0 && !k.vals.rows.is_empty() {
                4 * logical(k.vals.len()) as u64
            } else {
                0
            })
            .saturating_add(inference_padding(k.infer_cache.len()))
            .saturating_add(k.dag_graph.row_padding())
            .saturating_add(replacement)
            .saturating_add(level_bytes)
            // Exclude the spill directory header from the policy weight.
            // allocate_header always charges the actual Snapshot.
            .saturating_add(
                (crate::resource::charged::bytes::<Snapshot>() - dag::Stored::SPILL_HEADER) as u64,
            );
        if footprint > QUOTA {
            let need = footprint - QUOTA;
            // Construction indexes point into the owned graph. No graph edge
            // points back into an index, and a miss grants no typing judgment.
            let sizes = [
                index_charge(&k.val_index),
                index_charge(&k.cell_index),
                index_charge(&k.clo_index),
            ];
            let single = sizes
                .iter()
                .enumerate()
                .filter(|(_, size)| **size as u64 >= need)
                .min_by_key(|(_, size)| **size)
                .map(|(index, _)| index);
            macro_rules! discard {
                ($field:ident) => {{
                    let old = std::mem::take(&mut k.$field);
                    drop_lossy(k, old)?;
                }};
            }
            match single {
                Some(0) => discard!(val_index),
                Some(1) => discard!(cell_index),
                Some(2) => discard!(clo_index),
                Some(_) => return Err(ResourceError::Invariant.into()),
                None if sizes.iter().map(|&size| size as u64).sum::<u64>() >= need => {
                    discard!(val_index);
                    discard!(cell_index);
                    discard!(clo_index);
                }
                None => {
                    cache_event!(Graph, capacity_rejection());
                    return Ok(());
                }
            }
        }
        self.allocate_header(k.b)?;
        k.reserved = k
            .reserved
            .checked_add(level_bytes)
            .ok_or(ResourceError::Counter)?;
        let levels = k.levels.take_graph()?;
        // No semantic operation may use k after this take; only attempt cleanup
        // follows. Every retained reference is original or inside this graph.
        let state = Owned::take(k);
        let reserved = std::mem::replace(&mut k.reserved, 0);
        cache_event!(Graph, admit(1, 1, reserved));
        self.slot.push(Snapshot {
            raw_imax_rebuild: k.levels.has_raw_imax_rebuild(),
            state,
            levels,
            source_level_end: k.level_end,
            source_expression_end: k.expression_end,
            before: k.before,
            reserved,
        });
        Ok(())
    }

    fn retire(&mut self, budget: &mut Budget) -> Result<(), ResourceError> {
        self.checked_judgment = false;
        self.published = false;
        let mut slot = std::mem::take(&mut self.slot);
        let header = (slot.capacity() * crate::resource::charged::bytes::<Snapshot>()) as u64;
        let invalid = slot.capacity() > 1 || slot.len() > 1;
        let snapshot = slot.pop();
        // The single-slot invariant is by construction; retain an internal
        // failure if a future edit violates it rather than dropping extra facts.
        let mut result = if invalid {
            Err(ResourceError::Invariant)
        } else {
            Ok(())
        };
        for extra in slot.drain(..) {
            let cleanup = retire_snapshot(extra, budget);
            result = select_cleanup([result, cleanup]);
        }
        drop(slot);
        if let Some(snapshot) = snapshot {
            let cleanup = retire_snapshot(snapshot, budget);
            result = select_cleanup([result, cleanup]);
        }
        let release = budget.release(header);
        select_cleanup([result, release])
    }
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    Snapshot => 1816 + crate::resource::charged::bytes::<dag::Stored>(),
}

#[test]
fn level_comparisons_expire_with_the_generated_rows() {
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let zero = LevelId::ZERO;
    let one = levels
        .append(LevelKind::Succ(zero), &names, &mut b)
        .unwrap();
    let exprs = Expressions::default();
    let env = Environment::default();
    let scope = Scope {
        formation: None,
        parameters: &[],
        before: env.len(),
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let mut lane = Lane::default();
    let mut keep = Retention::default();

    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    k.init().unwrap();
    let generated = k
        .levels
        .append(LevelKind::Max(one, zero), k.names, k.b)
        .unwrap();
    assert!(k.level_eq(generated, one).unwrap());
    assert!(!k.level_eq(generated, zero).unwrap());
    keep.stores_for_attempt().0.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();

    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    assert!(keep.stores_for_attempt().0.restore(&mut k).unwrap());
    assert_eq!(k.level_eq.len(), 2);
    assert!(k.level_eq(one, generated).unwrap());
    assert!(!k.level_eq(zero, generated).unwrap());
    keep.stores_for_attempt().0.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();
    keep.retire(&mut b).unwrap();

    // The next graph owns the same numerical slot, now denoting zero.
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    assert!(!keep.stores_for_attempt().0.restore(&mut k).unwrap());
    k.init().unwrap();
    let other = k
        .levels
        .append(LevelKind::Max(zero, zero), k.names, k.b)
        .unwrap();
    assert_eq!(generated, other);
    assert!(!k.level_eq(one, other).unwrap());
    assert!(k.level_eq(zero, other).unwrap());
}
