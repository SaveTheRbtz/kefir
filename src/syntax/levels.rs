//! Immutable level syntax and elementary observations.
//!
//! These are construction primitives, not a universe judgment or a scope check.
//! Raw input construction never simplifies or interns a level. The eventual
//! decoder must publish its identifier mapping only after `append` succeeds.
use crate::resource::{Budget, ResourceError, STRUCTURE_DEPTH};

mod helpers;
pub(crate) use helpers::UniverseComparison;
pub(crate) use helpers::substitution::expressions::Instance;
pub(crate) use helpers::substitution::scope::{OriginalScopeSummary, ScopeError};

/// Valid only in the originating run's level table. A numeric bounds check
/// cannot distinguish foreign handles: callers must never mix run/table origins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LevelId(u32);

impl LevelId {
    pub(crate) const ZERO: Self = Self(0);

    pub(crate) fn slot(self) -> u32 {
        self.0
    }
}

/// Valid only in the originating run's name table, paired with its level table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct NameId(pub(crate) u32);

/// Supplied by the name table, never by serialized derived metadata.
pub(crate) struct NameSummary {
    pub canonical: u32,
    pub depth: u32,
}

/// Internal integration boundary with the validated name table.
/// Invariant: canonical ids are injective on exact structured names, including
/// component kinds and embedded NUL. Equal canonical names have equal depth,
/// even when their raw handles differ. An unresolved handle is an invariant
/// error and must never be treated as an unequal parameter.
/// This interface confers no declaration-scope permission.
pub(crate) trait LevelNames {
    /// Raw implementation hook: semantic callers use summary, not this hook.
    fn raw_summary(&self, name: NameId) -> Result<NameSummary, ResourceError>;
    #[inline]
    fn summary(&self, name: NameId, budget: &mut Budget) -> Result<NameSummary, ResourceError> {
        budget.observe(crate::resource::Event::TableLookups, 1);
        self.raw_summary(name)
    }
}

/// The exact structured-name order, implemented by the name table.
/// It must propagate failure, never substitute handle/canonical-id ordering.
pub(crate) trait OrderedLevelNames: LevelNames {
    fn compare_names(
        &self,
        a: NameId,
        b: NameId,
        budget: &mut Budget,
    ) -> Result<std::cmp::Ordering, ResourceError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub(crate) enum LevelKind {
    Zero,
    Succ(LevelId),
    Max(LevelId, LevelId),
    IMax(LevelId, LevelId),
    Param(NameId),
}

const HAS_PARAM: u32 = 1;
const POSITIVE: u32 = 2;
const ZERO: u32 = 4;
// A decoded parametric imax with a positive or raw max right operand can
// change shape under an identity substitution. Every ancestor inherits
// this marker, independently of whether that ancestor is itself decoded.
const DEPTH_SHIFT: u32 = (HAS_PARAM | POSITIVE | ZERO).ilog2() + 1;
const _: () = assert!(STRUCTURE_DEPTH <= u32::MAX >> DEPTH_SHIFT);

/// The total identically-zero decision, named in the type
/// : `Zero` means zero under every assignment, `NonZero` means not
/// identically zero. A `NonZero` outcome is a completed negative decision; it
/// never implies anything about positivity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LevelZero {
    Zero,
    NonZero,
}

/// The one-sided positivity probe, named in the type:
/// `Proven` means positive under every assignment; `NotProven` carries no
/// negative conclusion and never supports one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LevelPositive {
    Proven,
    NotProven,
}

#[derive(Clone, Copy)]
pub(crate) struct Level {
    kind: LevelKind,
    hash: u32,
    // Depth above the summary bits. The saved word holds the first
    // non-successor ancestor (self for a non-successor).
    summary: u32,
    base: LevelId,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<LevelKind>() == 12);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Level>() == 24);

impl Level {
    pub(crate) fn allocation_bytes(capacity: usize) -> u64 {
        capacity as u64 * crate::resource::charged::bytes::<Self>() as u64
    }

    pub(crate) fn kind(self) -> LevelKind {
        self.kind
    }

    pub(crate) fn depth(self) -> u32 {
        self.summary >> DEPTH_SHIFT
    }

    pub(crate) fn has_param(self) -> bool {
        self.summary & HAS_PARAM != 0
    }

    /// The one-sided positivity probe: `Proven` means positive under
    /// every assignment; `NotProven` proves no converse.
    pub(crate) fn positive(self) -> LevelPositive {
        if self.summary & POSITIVE != 0 {
            LevelPositive::Proven
        } else {
            LevelPositive::NotProven
        }
    }

    /// The total identically-zero decision, not structural zero.
    pub(crate) fn zero(self) -> LevelZero {
        if self.summary & ZERO != 0 {
            LevelZero::Zero
        } else {
            LevelZero::NonZero
        }
    }
}

// Original syntax grows from zero. An eligible evaluator keeps its generated
// rows in a distinct range so extending the original prefix cannot recycle
// a retained handle. Keep each store's exclusive frontier representable too.
const GENERATED: usize = 1 << 31;

#[inline]
fn check_level_count(required: usize) -> Result<(), ResourceError> {
    // The high bit distinguishes generated from original level IDs.
    if required >= GENERATED {
        return Err(ResourceError::Storage);
    }
    Ok(())
}

/// Whole-input flat syntax storage. Child handles precede the node that owns
/// them, so traversal and drop never follow Rust ownership recursively. Keep
/// this store with its ledger; dropping it retires that ledger too. Declaration
/// watermark compaction remains a separate integration obligation.
pub(crate) struct Levels<'rows> {
    scope: OriginalUniverseScope,
    nodes: crate::syntax::column::Column<'rows, Level>,
    schema: &'rows [Level],
    graph: Option<Vec<Level>>,
}

/// The only universe state a job needs beyond its level prefix. Retain
/// the marker at publication, even if the decoder later encounters imax.
#[derive(Clone, Copy)]
pub(crate) struct OriginalUniverseScope {
    raw: bool,
    profile: crate::check::rules::RuleProfile,
}

impl<'rows> Levels<'rows> {
    pub(crate) fn original_scope(&self) -> OriginalUniverseScope {
        self.scope
    }
    /// A worker borrows published rows and holds the precise universe
    /// scope of the job it is checking. Its tagged graph holds every
    /// generated level, including retained ones.
    pub(crate) fn worker() -> Self {
        Self {
            scope: OriginalUniverseScope {
                raw: false,
                profile: crate::check::rules::RuleProfile::LeanExport310,
            },
            nodes: Default::default(),
            schema: &[],
            graph: None,
        }
    }
    pub(crate) fn advance_original(
        &mut self,
        end: usize,
        source: &'rows Self,
        scope: OriginalUniverseScope,
    ) -> Result<(), ResourceError> {
        if self.graph.is_some() || source.graph.is_some() || end == 0 || end < self.nodes.len() {
            return Err(ResourceError::Invariant);
        }
        // A borrowed prefix cannot be re-published or used to start a
        // repair. The column transfers neither ownership nor an Arc.
        self.nodes = source.nodes.prefix(end)?;
        self.schema = &[];
        self.scope = scope;
        Ok(())
    }

    // The private quotient templates extend the original prefix. Share
    // these immutable rows, never a later input row or a graph-local ID.
    pub(crate) fn schema_view(&self, end: usize) -> Result<Levels<'_>, ResourceError> {
        if self.graph.is_some() || end == 0 || end != self.nodes.base().len() {
            return Err(ResourceError::Invariant);
        }
        Ok(Levels {
            nodes: self.nodes.prefix(end)?,
            schema: self
                .nodes
                .range(end..self.nodes.len())
                .ok_or(ResourceError::Invariant)?,
            scope: self.scope,
            graph: None,
        })
    }
    pub(crate) fn retire_repair(mut self, b: &mut Budget) -> Result<(), ResourceError> {
        self.end_graph(b).and(self.nodes.retire_repair(b))
    }

    /// Optional read-only inspection; unlike semantic accessors this is uncharged.
    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_kind(&self, id: LevelId) -> Result<LevelKind, ResourceError> {
        self.raw_get(id).map(Level::kind)
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_resolve_slot(&self, slot: u32) -> Result<LevelId, ResourceError> {
        self.raw_resolve_slot(slot)
    }

    pub(crate) fn new(budget: &mut Budget) -> Result<Self, ResourceError> {
        budget.charge_work(1)?;
        let mut nodes = crate::syntax::column::Column::default();
        nodes.grow(budget, 1)?;
        nodes.push(Level {
            kind: LevelKind::Zero,
            hash: mix(0, 0, 0),
            summary: ZERO,
            base: LevelId::ZERO,
        });
        Ok(Self {
            nodes,
            ..Self::worker()
        })
    }

    /// Called once when the stream admits its header, before any user level
    /// or checked judgment has entered this store. All helper calls share it.
    pub(crate) fn set_profile(&mut self, profile: crate::check::rules::RuleProfile) {
        debug_assert_eq!(self.nodes.len(), 1);
        self.scope.profile = profile;
    }

    pub(crate) fn profile(&self) -> crate::check::rules::RuleProfile {
        self.scope.profile
    }

    /// Only decoded input levels set this monotone flag. A fresh substitution
    /// can rebuild imax as max on a positive right, or expose a raw right max
    /// through cheap I. An outer successor can distinguish the latter shapes.
    pub(crate) fn observe_input_imax(&mut self, id: LevelId) -> Result<(), ResourceError> {
        let row = self.raw_get(id)?;
        let LevelKind::IMax(_, right) = row.kind() else {
            return Err(ResourceError::Invariant);
        };
        if row.has_param()
            && (row.positive() == LevelPositive::Proven
                || matches!(self.raw_get(right)?.kind(), LevelKind::Max(_, _)))
        {
            self.scope.raw = true;
        }
        Ok(())
    }

    pub(crate) fn has_raw_imax_rebuild(&self) -> bool {
        self.scope.raw
    }

    /// Exclusive slot frontier. While a kernel graph is active, membership
    /// below this frontier still requires resolving a row in one of its stores.
    pub(crate) fn len(&self) -> usize {
        match &self.graph {
            Some(rows) => GENERATED + rows.len(),
            None => self.nodes.len() + self.schema.len(),
        }
    }

    pub(crate) fn start_graph(&mut self) -> Result<(), ResourceError> {
        if self.graph.is_some() {
            return Err(ResourceError::Invariant);
        }
        self.graph = Some(Vec::new());
        Ok(())
    }
    /// The allocation stays charged while it moves between this table and the
    /// evaluator snapshot, including any spare capacity after truncation.
    pub(crate) fn graph_bytes(&self) -> u64 {
        self.graph
            .as_ref()
            .map_or(0, |rows| Level::allocation_bytes(rows.capacity()))
    }
    pub(crate) fn take_graph(&mut self) -> Result<Vec<Level>, ResourceError> {
        self.graph
            .as_mut()
            .map(std::mem::take)
            .ok_or(ResourceError::Invariant)
    }
    pub(crate) fn restore_graph(&mut self, rows: Vec<Level>) -> Result<(), ResourceError> {
        let dst = self.graph.as_mut().ok_or(ResourceError::Invariant)?;
        if dst.capacity() != 0 {
            return Err(ResourceError::Invariant);
        }
        *dst = rows;
        Ok(())
    }
    pub(crate) fn end_graph(&mut self, b: &mut Budget) -> Result<(), ResourceError> {
        let bytes = self.graph_bytes();
        drop(self.graph.take());
        b.release(bytes)
    }

    /// No-retained-root rollback: `end` was captured from this store before
    /// generation. All generated references (including expression references)
    /// must already be retired. Decoded IDs and retained roots lie below `end`.
    /// Caller must enforce that invariant before any slot can be reused.
    /// Flat Copy nodes need no destructor work; capacity remains charged.
    pub(crate) fn discard_since(
        &mut self,
        end: usize,
        budget: &mut Budget,
    ) -> Result<(), ResourceError> {
        budget.charge_work(2)?;
        if let Some(rows) = &mut self.graph {
            let n = end.checked_sub(GENERATED).ok_or(ResourceError::Invariant)?;
            if n > rows.len() {
                return Err(ResourceError::Invariant);
            }
            rows.truncate(n);
            return Ok(());
        }
        if end == 0 || end > self.nodes.len() {
            return Err(ResourceError::Invariant);
        }
        let rows = self.nodes.owned()?;
        if rows.range_mut(end).is_none() {
            return Err(ResourceError::Invariant);
        }
        rows.truncate(end);
        Ok(())
    }

    /// Only resolves an already completed slot. It does not resolve serialized
    /// ids or validate scope. In particular a future slot is never fabricated.
    pub(crate) fn resolve_slot(
        &self,
        slot: u32,
        budget: &mut Budget,
    ) -> Result<LevelId, ResourceError> {
        budget.observe(crate::resource::Event::TableLookups, 1);
        self.raw_resolve_slot(slot)
    }
    fn raw_resolve_slot(&self, slot: u32) -> Result<LevelId, ResourceError> {
        let slot = slot as usize;
        if slot < self.nodes.len() + self.schema.len()
            || (slot >= GENERATED
                && self
                    .graph
                    .as_ref()
                    .is_some_and(|rows| slot - GENERATED < rows.len()))
        {
            Ok(LevelId(slot as u32))
        } else {
            Err(ResourceError::Invariant)
        }
    }

    pub(crate) fn get(&self, id: LevelId, budget: &mut Budget) -> Result<Level, ResourceError> {
        budget.observe(crate::resource::Event::TableLookups, 1);
        self.raw_get(id)
    }

    fn raw_get(&self, id: LevelId) -> Result<Level, ResourceError> {
        let slot = id.0 as usize;
        let row = if slot < GENERATED {
            self.nodes
                .get(slot)
                .or_else(|| self.schema.get(slot.checked_sub(self.nodes.len())?))
        } else {
            self.graph
                .as_ref()
                .and_then(|rows| rows.get(slot - GENERATED))
        };
        row.copied().ok_or(ResourceError::Invariant)
    }

    /// Fixed work per child, one coarse charge per construction. The caller
    /// resolves every name through the real name table; input data cannot supply
    /// a canonical id, hash, depth, or flag. Failure appends no node. Successful
    /// nonzero construction always allocates a new identity, even for equal data.
    /// Invariant: every call uses the same ledger and name-table origin as this
    /// run's previous construction. Existing names/summaries are immutable and
    /// canonical ids are stable. Existing child handles originate in this table.
    pub(crate) fn append(
        &mut self,
        kind: LevelKind,
        names: &impl LevelNames,
        budget: &mut Budget,
    ) -> Result<LevelId, ResourceError> {
        budget.charge_work(1)?;
        let mut base = None;
        let (hash, child_depth, flags) = match kind {
            LevelKind::Zero => return Ok(LevelId::ZERO),
            LevelKind::Param(name) => {
                let name = names.summary(name, budget)?;
                (mix(4, name.canonical, 0), name.depth, HAS_PARAM)
            }
            LevelKind::Succ(a) => {
                let a = self.get(a, budget)?;
                base = Some(a.base);
                (
                    mix(1, a.hash, 0),
                    a.depth(),
                    (a.summary & HAS_PARAM) | POSITIVE,
                )
            }
            LevelKind::Max(a, b) | LevelKind::IMax(a, b) => {
                let (a, b) = (self.get(a, budget)?, self.get(b, budget)?);
                let is_max = matches!(kind, LevelKind::Max(..));
                // Flag-bit construction is the sole bool boundary of the
                // The cached POSITIVE/ZERO bits are
                // exactly what positive()/zero() later report.
                let positive = if is_max {
                    a.positive() == LevelPositive::Proven || b.positive() == LevelPositive::Proven
                } else {
                    b.positive() == LevelPositive::Proven
                };
                let zero = if is_max {
                    a.zero() == LevelZero::Zero && b.zero() == LevelZero::Zero
                } else {
                    b.zero() == LevelZero::Zero
                };
                (
                    mix(if is_max { 2 } else { 3 }, a.hash, b.hash),
                    a.depth().max(b.depth()),
                    ((a.summary | b.summary) & HAS_PARAM)
                        | if positive { POSITIVE } else { 0 }
                        | if zero { ZERO } else { 0 },
                )
            }
        };
        let depth = child_depth.checked_add(1).ok_or(ResourceError::Counter)?;
        if depth > STRUCTURE_DEPTH {
            return Err(ResourceError::StructureDepth);
        }
        let next = self.len();
        let slot = u32::try_from(next).map_err(|_| ResourceError::Storage)?;
        let required = self
            .graph
            .as_ref()
            .map_or(self.nodes.len(), Vec::len)
            .checked_add(1)
            .ok_or(ResourceError::Counter)?;
        check_level_count(required)?;
        let entry = Level {
            kind,
            hash,
            summary: (depth << DEPTH_SHIFT) | flags,
            base: base.unwrap_or(LevelId(slot)),
        };
        match self.graph.as_mut() {
            Some(v) => {
                budget.grow_vec(v, required)?;
                v.push(entry);
            }
            None => {
                self.nodes.grow(budget, required)?;
                self.nodes.push(entry);
            }
        }
        Ok(LevelId(slot))
    }
}

/// A structural hash is a rejection filter only. Its exact bits carry no
/// semantic authority; collisions must reach a full constructor/name comparison.
fn mix(tag: u32, a: u32, b: u32) -> u32 {
    let x = tag.wrapping_add(0x9e37_79b9) ^ a.rotate_left(7) ^ b.rotate_left(19);
    x.wrapping_mul(0x85eb_ca6b) ^ (x >> 13)
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    LevelId => 4,
    NameId => 4,
    Level => 24,
}

impl Levels<'static> {
    /// A later publication may contain the first marked imax.
    pub(crate) fn repair_prefix(
        &self,
        end: usize,
        scope: OriginalUniverseScope,
        b: &mut Budget,
    ) -> Result<Self, ResourceError> {
        if self.graph.is_some() || end == 0 || scope.profile != self.scope.profile {
            return Err(ResourceError::Invariant);
        }
        b.charge_work(1)?;
        Ok(Self {
            scope,
            nodes: self.nodes.repair_prefix(end, b)?,
            schema: &[],
            graph: None,
        })
    }

    pub(crate) fn freeze_into(&mut self, view: &mut Self) -> Option<()> {
        if self.graph.is_some() {
            return None;
        }
        self.nodes.freeze_into(&mut view.nodes)?;
        view.scope = self.scope;
        Some(())
    }
}

#[cfg(test)]
mod graph_tests {
    use super::*;
    use crate::syntax::names::Names;

    #[test]
    fn decoded_imax_markers_are_ancestry_local_in_frozen_and_generated_rows() {
        use crate::syntax::names::Component;
        use LevelKind::*;
        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let name = names
            .append(NameId::ANONYMOUS, Component::String("u"), &mut b)
            .unwrap();
        let mut source = Levels::new(&mut b).unwrap();
        let u = source.append(Param(name), &names, &mut b).unwrap();
        let one = source.append(Succ(LevelId::ZERO), &names, &mut b).unwrap();
        let plain = source.append(IMax(one, u), &names, &mut b).unwrap();
        source.observe_input_imax(plain).unwrap();
        let end = source.len();
        let early = source.original_scope();
        let marked = source.append(IMax(u, one), &names, &mut b).unwrap();
        source.observe_input_imax(marked).unwrap();
        let base = source
            .append(Max(LevelId::ZERO, plain), &names, &mut b)
            .unwrap();
        let second = source.append(IMax(u, base), &names, &mut b).unwrap();
        source.observe_input_imax(second).unwrap();
        let child = source.append(Succ(marked), &names, &mut b).unwrap();
        let late = source.original_scope();
        let mut worker = Levels::worker();
        worker.advance_original(end, &source, early).unwrap();
        assert!(!worker.has_raw_imax_rebuild());
        worker
            .advance_original(source.len(), &source, late)
            .unwrap();
        assert!(worker.has_raw_imax_rebuild());
        worker.start_graph().unwrap();
        let generated = worker.append(Max(u, child), &names, &mut b).unwrap();
        let parent = worker.append(IMax(second, u), &names, &mut b).unwrap();
        for id in [generated, parent] {
            assert!(worker.get(id, &mut b).unwrap().has_param());
        }
        assert_eq!(
            worker.get(child, &mut b).unwrap().depth(),
            worker.get(marked, &mut b).unwrap().depth() + 1
        );
        worker.end_graph(&mut b).unwrap();
    }

    #[test]
    fn level_stores_stay_below_the_tag_bit() {
        check_level_count(GENERATED - 1).unwrap();
        for count in [GENERATED, GENERATED + 1] {
            assert!(matches!(
                check_level_count(count),
                Err(ResourceError::Storage)
            ));
        }
    }

    #[test]
    fn max_preserves_raw_choices_across_structurally_equal_bases() {
        use crate::syntax::names::Component;

        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let mut parameter = || {
            let u = names
                .append(NameId::ANONYMOUS, Component::String("u"), &mut b)
                .unwrap();
            levels.append(LevelKind::Param(u), &names, &mut b).unwrap()
        };
        let p = parameter();
        let q = parameter();
        assert_ne!(p, q);
        let mut append = |kind| levels.append(kind, &names, &mut b).unwrap();
        let a = append(LevelKind::Max(p, LevelId::ZERO));
        let b_alias = append(LevelKind::Max(q, LevelId::ZERO));
        let left = append(LevelKind::Succ(a));
        let right = append(LevelKind::Succ(b_alias));
        let higher = append(LevelKind::Succ(right));
        let parent = append(LevelKind::Max(right, q));
        let fresh = levels
            .with_helpers(&names, &mut b, |h| {
                assert_eq!(h.max(a, b_alias)?, a);
                assert_eq!(h.max(right, left)?, right);
                assert_eq!(h.max(left, higher)?, higher);
                assert_eq!(h.max(higher, left)?, higher);
                assert_eq!(h.max(left, parent)?, parent);
                assert_eq!(h.max(parent, p)?, parent);
                // A raw max is never simplified just to obtain its base.
                h.max(p, left)
            })
            .unwrap();
        assert_eq!(
            levels.get(fresh, &mut b).unwrap().kind(),
            LevelKind::Max(p, left)
        );
    }

    #[test]
    fn successor_bases_distinguish_both_level_stores() {
        use crate::syntax::names::Component;
        for graph in [false, true] {
            let mut b = Budget::new();
            let mut names = Names::new(&mut b).unwrap();
            let u = names
                .append(NameId::ANONYMOUS, Component::String("u"), &mut b)
                .unwrap();
            let mut levels = Levels::new(&mut b).unwrap();
            let p = levels.append(LevelKind::Param(u), &names, &mut b).unwrap();
            if graph {
                levels.start_graph().unwrap();
            }
            let base = levels.append(LevelKind::Max(p, p), &names, &mut b).unwrap();
            let mut chain = base;
            for _ in 0..32 {
                chain = levels
                    .append(LevelKind::Succ(chain), &names, &mut b)
                    .unwrap();
            }
            let other = levels.append(LevelKind::Succ(p), &names, &mut b).unwrap();
            levels
                .with_helpers(&names, &mut b, |h| {
                    assert_eq!(h.offset(base)?, (base, 0));
                    assert_eq!(h.offset(chain)?, (base, 32));
                    assert_eq!(h.offset(other)?, (p, 1));
                    Ok(())
                })
                .unwrap();
        }
    }

    #[test]
    fn a_worker_inherits_the_profile_and_keeps_its_graph_private() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut source = Levels::new(&mut b).unwrap();
        source.set_profile(crate::check::rules::RuleProfile::LeanExport320);
        let old = source.original_scope();
        let next = source
            .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
            .unwrap();
        let before = b.snapshot().live_capacity_bytes;
        let mut reader = Levels::worker();
        reader.advance_original(1, &source, old).unwrap();
        assert_eq!(reader.nodes.as_ptr(), source.nodes.as_ptr());
        assert!(reader.profile() == source.profile());
        assert!(reader.get(next, &mut b).is_err());
        assert!(
            reader
                .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
                .is_err()
        );
        reader.start_graph().unwrap();
        let own = reader
            .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
            .unwrap();
        assert!(reader.get(own, &mut b).is_ok());
        assert!(source.get(own, &mut b).is_err());
        assert!(reader.advance_original(2, &source, old).is_err());
        reader.end_graph(&mut b).unwrap();
        reader.advance_original(2, &source, old).unwrap();
        assert!(reader.get(next, &mut b).is_ok());
        assert!(reader.get(own, &mut b).is_err());
        assert!(reader.advance_original(1, &source, old).is_err());
        assert!(reader.advance_original(3, &source, old).is_err());
        assert_eq!(b.snapshot().live_capacity_bytes, before);
    }

    #[test]
    fn retained_handles_survive_original_growth_and_retire_with_their_allocation() {
        let mut budget = Budget::new();
        let names = Names::new(&mut budget).unwrap();
        let mut levels = Levels::new(&mut budget).unwrap();
        let original = levels
            .append(LevelKind::Succ(LevelId::ZERO), &names, &mut budget)
            .unwrap();
        let before = budget.snapshot().live_capacity_bytes;
        levels.start_graph().unwrap();
        let generated = levels
            .append(LevelKind::Succ(original), &names, &mut budget)
            .unwrap();
        let frontier = levels.len();
        let retired = levels
            .append(LevelKind::Succ(generated), &names, &mut budget)
            .unwrap();
        levels.discard_since(frontier, &mut budget).unwrap();
        assert!(levels.resolve_slot(retired.slot(), &mut budget).is_err());
        assert!(
            levels
                .resolve_slot(original.slot() + 1, &mut budget)
                .is_err()
        );
        let bytes = levels.graph_bytes();
        let rows = levels.take_graph().unwrap();
        levels.end_graph(&mut budget).unwrap();
        assert_eq!(budget.snapshot().live_capacity_bytes, before + bytes);
        assert!(levels.resolve_slot(generated.slot(), &mut budget).is_err());
        let newer = levels
            .append(LevelKind::Max(original, original), &names, &mut budget)
            .unwrap();
        assert_eq!(newer.slot(), original.slot() + 1);
        levels.start_graph().unwrap();
        levels.restore_graph(rows).unwrap();
        assert_eq!(
            levels.get(generated, &mut budget).unwrap().kind(),
            LevelKind::Succ(original)
        );
        assert_eq!(
            levels.get(newer, &mut budget).unwrap().kind(),
            LevelKind::Max(original, original)
        );
        levels.end_graph(&mut budget).unwrap();
        assert_eq!(budget.snapshot().live_capacity_bytes, before);
        assert!(levels.resolve_slot(generated.slot(), &mut budget).is_err());
    }
}
