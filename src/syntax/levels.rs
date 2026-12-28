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
pub(crate) use helpers::{SharedMemo, SharedTable};

/// Valid only in the originating run's level table. A numeric bounds check
/// cannot distinguish foreign handles: callers must never mix run/table origins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LevelId(u32);

impl LevelId {
    pub(crate) const ZERO: Self = Self(0);

    pub(crate) fn remap(&mut self, map: &mut dyn FnMut(u32) -> u32) {
        self.0 = map(self.0);
    }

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
const RAW_IMAX: u32 = 8;
const DEPTH_SHIFT: u32 = (HAS_PARAM | POSITIVE | ZERO | RAW_IMAX).ilog2() + 1;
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

    /// Collision-prone structural filter; never evidence of equality by itself.
    pub(crate) fn structural_hash(self) -> u32 {
        self.hash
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

    pub(crate) fn has_raw_imax(self) -> bool {
        self.summary & RAW_IMAX != 0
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
fn check_level_count(required: usize, budget_bytes: u64) -> Result<(), ResourceError> {
    // The ordinary 16 GiB budget alone bounds both vectors. Larger profiles
    // can actually reach the tag bit, so guard the vector being extended.
    const ROW_BYTES: u64 = <Level as crate::resource::charged::Charged>::BYTES as u64;
    if budget_bytes / ROW_BYTES >= GENERATED as u64 && required >= GENERATED {
        return Err(ResourceError::Storage);
    }
    Ok(())
}

const DECODED_PARAM_CAPACITY: usize = 256;
// The binary-search work bound uses the exact base-two logarithm.
const _: () = assert!(DECODED_PARAM_CAPACITY.is_power_of_two());

/// Whole-input flat syntax storage. Child handles precede the node that owns
/// them, so traversal and drop never follow Rust ownership recursively. Keep
/// this store with its ledger; dropping it retires that ledger too. Declaration
/// watermark compaction remains a separate integration obligation.
pub(crate) struct Levels<'rows> {
    decoded_params: [(u32, LevelId); DECODED_PARAM_CAPACITY],
    decoded_param_count: usize,
    frozen_scope: Option<&'rows OriginalUniverseScope>,
    raw_imax_rebuild: bool,
    profile: crate::check::rules::RuleProfile,
    nodes: crate::syntax::column::Column<'rows, Level>,
    graph: Option<Vec<Level>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct OriginalUniverseScope {
    decoded_params: [(u32, LevelId); DECODED_PARAM_CAPACITY],
    count: usize,
    raw: bool,
    profile: crate::check::rules::RuleProfile,
}

impl<'rows> Levels<'rows> {
    pub(crate) fn original_scope(&self) -> OriginalUniverseScope {
        if let Some(scope) = self.frozen_scope {
            return *scope;
        }
        OriginalUniverseScope {
            decoded_params: self.decoded_params,
            count: self.decoded_param_count,
            raw: self.raw_imax_rebuild,
            profile: self.profile,
        }
    }
    /// Decoder nodes are immutable until all scoped workers join. A
    /// worker only changes the visible upper bound. Its tagged graph
    /// holds every generated level, including retained ones.
    pub(crate) fn worker() -> Self {
        Self {
            decoded_params: [(0, LevelId::ZERO); DECODED_PARAM_CAPACITY],
            decoded_param_count: 0,
            frozen_scope: None,
            raw_imax_rebuild: false,
            profile: crate::check::rules::RuleProfile::LeanExport310,
            nodes: Default::default(),
            graph: None,
        }
    }
    pub(crate) fn advance_original(
        &mut self,
        end: usize,
        source: &'rows Self,
        scope: Option<&'rows OriginalUniverseScope>,
    ) -> Result<(), ResourceError> {
        if self.graph.is_some() || source.graph.is_some() || end == 0 || end < self.nodes.len() {
            return Err(ResourceError::Invariant);
        }
        self.nodes = source.nodes.prefix(end)?;
        if let Some(s) = scope {
            self.frozen_scope = Some(s);
            self.raw_imax_rebuild = s.raw;
            self.profile = s.profile;
        }
        Ok(())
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
            decoded_params: [(0, LevelId::ZERO); DECODED_PARAM_CAPACITY],
            decoded_param_count: 0,
            frozen_scope: None,
            raw_imax_rebuild: false,
            profile: crate::check::rules::RuleProfile::LeanExport310,
            nodes,
            graph: None,
        })
    }

    /// Called once when the stream admits its header, before any user level
    /// or checked judgment has entered this store. All helper calls share it.
    pub(crate) fn set_profile(&mut self, profile: crate::check::rules::RuleProfile) {
        debug_assert_eq!(self.nodes.len(), 1);
        self.profile = profile;
    }

    pub(crate) fn profile(&self) -> crate::check::rules::RuleProfile {
        self.profile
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
            // Only the just-appended input row can be marked: changing a
            // published child would leave an earlier parent unmarked.
            let rows = self.nodes.owned()?;
            if rows.len().checked_sub(1) != Some(id.slot() as usize) {
                return Err(ResourceError::Invariant);
            }
            rows[id.slot() as usize].summary |= RAW_IMAX;
            self.raw_imax_rebuild = true;
        }
        Ok(())
    }

    /// Only the decoder calls this after appending an input parameter. Slots
    /// are never evicted. Zero permanently marks a duplicate structured name.
    pub(crate) fn observe_decoded_param(
        &mut self,
        name: NameId,
        level: LevelId,
        names: &impl LevelNames,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        let canonical = names.summary(name, b)?.canonical;
        b.charge_work(Self::DECODED_PARAM_SEARCH_WORK)?;
        if self.frozen_scope.is_some() {
            return Err(ResourceError::Invariant);
        }
        match self.decoded_param_position(canonical) {
            Ok(i) => self.decoded_params[i].1 = LevelId::ZERO,
            Err(i) if self.decoded_param_count < DECODED_PARAM_CAPACITY => {
                // Sorting changes physical order only. A full registry still
                // recognizes all earlier admissions and never replaces one.
                let len = self.decoded_param_count;
                b.charge_work((len - i) as u64)?;
                self.decoded_params.copy_within(i..len, i + 1);
                self.decoded_params[i] = (canonical, level);
                self.decoded_param_count += 1;
            }
            Err(_) => {}
        }
        Ok(())
    }

    // At most log2(capacity) decisions and one final key comparison.
    pub(crate) const DECODED_PARAM_SEARCH_WORK: u64 = DECODED_PARAM_CAPACITY.ilog2() as u64 + 1;

    fn parameters(&self) -> &[(u32, LevelId)] {
        match self.frozen_scope {
            Some(s) => &s.decoded_params[..s.count],
            None => &self.decoded_params[..self.decoded_param_count],
        }
    }
    fn decoded_param_position(&self, canonical: u32) -> Result<usize, usize> {
        self.parameters().binary_search_by_key(&canonical, |r| r.0)
    }

    pub(crate) fn unique_decoded_param(&self, canonical: u32, effective: LevelId) -> bool {
        effective != LevelId::ZERO
            && self
                .decoded_param_position(canonical)
                .is_ok_and(|i| self.parameters()[i].1 == effective)
    }

    pub(crate) fn has_raw_imax_rebuild(&self) -> bool {
        self.raw_imax_rebuild
    }

    /// Exclusive slot frontier. While a kernel graph is active, membership
    /// below this frontier still requires resolving a row in one of its stores.
    pub(crate) fn len(&self) -> usize {
        match &self.graph {
            Some(rows) => GENERATED + rows.len(),
            None => self.nodes.len(),
        }
    }

    // Both level stores use the same child-before-parent order. The
    // generated graph, when present, uses its own disjoint slot range.
    pub(crate) fn compact_suffix(
        &mut self,
        start: usize,
        mut roots: impl FnMut(&mut dyn FnMut(u32) -> u32) -> Result<(), ResourceError>,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        use crate::syntax::compact::Marks;
        let end = self.len();
        let base = start;
        Marks::with_suffix(start, end, b, |marks, b| {
            let rows = match self.graph.as_mut() {
                Some(v) => v
                    .get_mut(
                        start
                            .checked_sub(GENERATED)
                            .ok_or(ResourceError::Invariant)?..,
                    )
                    .ok_or(ResourceError::Invariant)?,
                None => self
                    .nodes
                    .range_mut(start)
                    .ok_or(ResourceError::Invariant)?,
            };

            roots(&mut |slot| {
                marks.mark(slot);
                slot
            })?;
            marks.trace(b, |slot, m| {
                match rows[slot as usize - base].kind {
                    LevelKind::Zero | LevelKind::Param(_) => {}
                    LevelKind::Succ(a) => m.mark(a.0),
                    LevelKind::Max(a, c) | LevelKind::IMax(a, c) => {
                        m.mark(a.0);
                        m.mark(c.0);
                    }
                }
                Ok(())
            })?;
            let live = marks.slide_suffix(rows, |node| {
                // The base is reachable through the ordinary child edges.
                node.base.0 = marks.forward(node.base.0);
                match &mut node.kind {
                    LevelKind::Zero | LevelKind::Param(_) => {}
                    LevelKind::Succ(a) => a.0 = marks.forward(a.0),
                    LevelKind::Max(a, c) | LevelKind::IMax(a, c) => {
                        a.0 = marks.forward(a.0);
                        c.0 = marks.forward(c.0);
                    }
                }
            });
            match self.graph.as_mut() {
                Some(v) => v.truncate(start - GENERATED + live),
                None => self.nodes.truncate(start + live),
            }
            roots(&mut |slot| marks.forward(slot))
        })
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
    #[cfg(debug_assertions)]
    pub(crate) fn debug_resolve_slot(&self, slot: u32) -> Result<LevelId, ResourceError> {
        self.raw_resolve_slot(slot)
    }
    fn raw_resolve_slot(&self, slot: u32) -> Result<LevelId, ResourceError> {
        let slot = slot as usize;
        if slot < self.nodes.len()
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
            self.nodes.get(slot)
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
                    (a.summary & (HAS_PARAM | RAW_IMAX)) | POSITIVE,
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
                    ((a.summary | b.summary) & (HAS_PARAM | RAW_IMAX))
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
        check_level_count(required, crate::resource::profile::MANAGED_LIVE_BYTES)?;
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
    /// The registry of unique decoded parameters and the imax marker are
    /// declaration-local. A later publication can already contain a second
    /// occurrence of an earlier parameter or the first marked imax.
    pub(crate) fn repair_prefix(
        &self,
        end: usize,
        scope: &OriginalUniverseScope,
        b: &mut Budget,
    ) -> Result<Self, ResourceError> {
        if self.graph.is_some()
            || self.frozen_scope.is_some()
            || end == 0
            || scope.profile != self.profile
            || scope.count > DECODED_PARAM_CAPACITY
        {
            return Err(ResourceError::Invariant);
        }
        b.charge_work(1 + scope.count as u64)?;
        if scope.decoded_params[..scope.count]
            .iter()
            .any(|(_, id)| id.slot() as usize >= end)
        {
            return Err(ResourceError::Invariant);
        }
        Ok(Self {
            decoded_params: scope.decoded_params,
            decoded_param_count: scope.count,
            frozen_scope: None,
            raw_imax_rebuild: scope.raw,
            profile: scope.profile,
            nodes: self.nodes.repair_prefix(end, b)?,
            graph: None,
        })
    }

    pub(crate) fn retire_repair(mut self, b: &mut Budget) -> Result<(), ResourceError> {
        self.end_graph(b).and(self.nodes.retire_repair(b))
    }

    pub(crate) fn freeze(&mut self, b: &mut crate::resource::Budget) -> Option<Self> {
        if self.graph.is_some() || self.frozen_scope.is_some() {
            return None;
        }
        Some(Self {
            nodes: self.nodes.freeze(b)?,
            decoded_params: self.decoded_params,
            decoded_param_count: self.decoded_param_count,
            frozen_scope: None,
            raw_imax_rebuild: self.raw_imax_rebuild,
            profile: self.profile,
            graph: None,
        })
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
        worker.advance_original(end, &source, Some(&early)).unwrap();
        assert!(!worker.has_raw_imax_rebuild());
        worker
            .advance_original(source.len(), &source, Some(&late))
            .unwrap();
        assert!(worker.has_raw_imax_rebuild());
        for id in [u, one, plain, base] {
            assert!(!worker.get(id, &mut b).unwrap().has_raw_imax());
        }
        worker.start_graph().unwrap();
        let generated = worker.append(Max(u, child), &names, &mut b).unwrap();
        let parent = worker.append(IMax(second, u), &names, &mut b).unwrap();
        for id in [marked, second, child, generated, parent] {
            assert!(worker.get(id, &mut b).unwrap().has_raw_imax());
        }
        assert_eq!(
            worker.get(child, &mut b).unwrap().depth(),
            worker.get(marked, &mut b).unwrap().depth() + 1
        );
        worker.end_graph(&mut b).unwrap();
    }

    #[test]
    fn high_memory_profiles_keep_each_level_store_below_the_tag_bit() {
        let grh = 96 << 30;
        check_level_count(GENERATED - 1, grh).unwrap();
        for count in [GENERATED, GENERATED + 1] {
            assert!(matches!(
                check_level_count(count, grh),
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
    fn successor_bases_follow_moved_rows_and_frozen_prefixes() {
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
            let start = levels.len();
            // A dead row forces the live base to move. A syntactic max is
            // a base even when a later normalization could simplify it.
            let dead = levels.append(LevelKind::Succ(p), &names, &mut b).unwrap();
            let base = levels.append(LevelKind::Max(p, p), &names, &mut b).unwrap();
            let mut chain = base;
            for _ in 0..32 {
                chain = levels
                    .append(LevelKind::Succ(chain), &names, &mut b)
                    .unwrap();
            }
            let mut other = levels.append(LevelKind::Succ(p), &names, &mut b).unwrap();
            levels
                .compact_suffix(
                    start,
                    |map| {
                        chain.remap(map);
                        other.remap(map);
                        Ok(())
                    },
                    &mut b,
                )
                .unwrap();
            levels
                .with_helpers(&names, &mut b, |h| {
                    assert_eq!(h.offset(dead)?, (dead, 0));
                    assert_eq!(h.offset(chain)?, (dead, 32));
                    assert_eq!(h.offset(other)?, (p, 1));
                    Ok(())
                })
                .unwrap();
        }
    }

    #[test]
    fn later_duplicates_do_not_change_a_published_parameter_scope() {
        use crate::syntax::names::Component;

        let mut budget = Budget::new();
        let mut names = Names::new(&mut budget).unwrap();
        let name = names
            .append(NameId::ANONYMOUS, Component::String("u"), &mut budget)
            .unwrap();
        let key = names.summary(name, &mut budget).unwrap().canonical;
        let mut source = Levels::new(&mut budget).unwrap();
        let mut append = |source: &mut Levels| {
            let level = source
                .append(LevelKind::Param(name), &names, &mut budget)
                .unwrap();
            source
                .observe_decoded_param(name, level, &names, &mut budget)
                .unwrap();
            level
        };
        let first = append(&mut source);
        let end = source.len();
        let early = source.original_scope();
        let second = append(&mut source);
        let late = source.original_scope();
        assert!(!source.unique_decoded_param(key, first));

        let mut reader = Levels::worker();
        reader.advance_original(end, &source, Some(&early)).unwrap();
        assert!(reader.unique_decoded_param(key, first));
        assert!(
            reader
                .observe_decoded_param(name, second, &names, &mut budget)
                .is_err()
        );
        assert!(reader.unique_decoded_param(key, first));
        reader
            .advance_original(source.len(), &source, Some(&late))
            .unwrap();
        assert!(!reader.unique_decoded_param(key, first));
        assert!(!reader.unique_decoded_param(key, second));
    }

    #[test]
    fn a_worker_borrows_only_its_original_prefix_and_owns_graph_rows() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut source = Levels::new(&mut b).unwrap();
        let old = source.original_scope();
        let next = source
            .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
            .unwrap();
        let before = b.snapshot().live_capacity_bytes;
        let mut reader = Levels::worker();
        reader.advance_original(1, &source, Some(&old)).unwrap();
        assert_eq!(reader.nodes.as_ptr(), source.nodes.as_ptr());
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
        assert!(reader.advance_original(2, &source, None).is_err());
        reader.end_graph(&mut b).unwrap();
        reader.advance_original(2, &source, None).unwrap();
        assert!(reader.get(next, &mut b).is_ok());
        assert!(reader.get(own, &mut b).is_err());
        assert!(reader.advance_original(1, &source, None).is_err());
        assert!(reader.advance_original(3, &source, None).is_err());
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
