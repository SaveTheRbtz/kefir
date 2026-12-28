//! Raw expression storage. This is syntax, never a typing judgment.
//! Metadata payloads are preserved as bounded raw bytes; their interpretation
//! is a separate semantic decision and every semantic path declines.
use crate::resource::{Budget, EXPRESSION_DEPTH, ResourceError};
use crate::syntax::levels::{LevelId, LevelNames, Levels, NameId};

pub(crate) mod binding;
mod compact;
pub(crate) mod dense;
mod nodes;
mod renumber;
mod shape;
pub(crate) use renumber::Hint;

pub(crate) mod reduction;

/// A handle is meaningful only in its originating expression table and ledger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ExprId(u32);
impl ExprId {
    /// Restore a slot previously captured from an original ExprId by private
    /// environment storage. The owner must preserve that table and frontier;
    /// this is never a decoder for an input integer or a checkedness witness.
    pub(crate) fn from_stored_original(slot: u32) -> Self {
        Self(slot)
    }
    pub(crate) fn slot(self) -> u32 {
        self.0
    }

    /// The owner stored a term slot from this store, including generated
    /// terms. Only for a root visit at a relocation boundary.
    pub(crate) fn visit_stored(slot: &mut u32, visit: &mut dyn FnMut(&mut Self)) {
        let mut id = Self(*slot);
        visit(&mut id);
        *slot = id.0;
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_from_slot(slot: u32) -> Self {
        Self(slot)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum BinderInfo {
    Default,
    Implicit,
    StrictImplicit,
    InstanceImplicit,
}

/// Construction input, not a serialized format. Borrowed payloads are copied
/// into owned stores before publication. An MData wrapper preserves its exact
/// borrowed payload bytes (a validated JSON object) and its wrapped
/// expression; no semantic path interprets the payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ExprKind<'a> {
    Bound(u32),
    Free(u32),
    Sort(LevelId),
    App(ExprId, ExprId),
    Lambda(NameId, ExprId, ExprId, BinderInfo),
    Pi(NameId, ExprId, ExprId, BinderInfo),
    Constant(NameId, &'a [LevelId]),
    Let(NameId, ExprId, ExprId, ExprId, bool),
    Projection(NameId, u32, ExprId),
    Natural(&'a [u8]),
    String(&'a [u8]),
    ByteArray(&'a [u8]),
    MData(&'a [u8], ExprId),
}

const FREE: u32 = 1;
const PARAM: u32 = 2;
/// Marking a node as containing metadata. Like FREE/PARAM it propagates from
/// children; value 4 is reserved for the debug free-scope mark.
const META: u32 = 8;

#[derive(Clone, Copy)]
#[repr(C)]
struct Descriptor {
    // Construction invariant: tag < 16, binder < 4, flags < 16 and depth
    // fits the EXPRESSION_DEPTH limit. Every publication uses new;
    // only the debug-scope MARK bit may change in the logical view.
    header: u32,
    fields: [u32; 3],
}
// Logical tags use bits 0..3. The stored representation uses bits 4..8
// privately, so every view dispatch masks the logical tag.
const TAG_MASK: u32 = 15;
const BINDER_SHIFT: u32 = 9;
const FLAGS_SHIFT: u32 = 11;
const FLAGS_MASK: u32 = 15;
const DEPTH_SHIFT: u32 = 15;
const DEPTH_MASK: u32 = u32::MAX >> DEPTH_SHIFT;
const _: () = assert!(EXPRESSION_DEPTH <= DEPTH_MASK);
const _: () = assert!(FREE <= FLAGS_MASK && PARAM <= FLAGS_MASK && META <= FLAGS_MASK);
const _: () = assert!(4 <= FLAGS_MASK); // Existing debug-scope mark.

impl Descriptor {
    fn new(tag: u8, binder: BinderInfo, depth: u32, flags: u32, fields: [u32; 3]) -> Self {
        debug_assert!(u32::from(tag) <= TAG_MASK);
        debug_assert!(flags <= FLAGS_MASK);
        debug_assert!(depth <= EXPRESSION_DEPTH);
        Self {
            header: u32::from(tag)
                | ((binder as u32) << BINDER_SHIFT)
                | (flags << FLAGS_SHIFT)
                | (depth << DEPTH_SHIFT),
            fields,
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
struct RawExpression {
    descriptor: Descriptor,
}

// Transient constructor arguments only; never retained with a node or handle.
// Child summaries and the existing checked depth increment precede these facts.
struct AppendFacts {
    tag: u8,
    binder: BinderInfo,
    depth: u32,
    flags: u32,
    fields: [u32; 3],
    reads: BoundReads,
}

// A view borrows a completed row in its originating store. Its loan prevents
// append/reallocation and suffix retirement while it remains in use. Consumers
// extract scalar/decoded results before mutation. Summary reads neither copy
// the row nor reconstruct operands; kind/full descriptor exposes exact words.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Expression<'a> {
    stored: &'a StoredExpression,
    id: ExprId,
}

// Bits 4..7 hold a small operand or the ordinal of an escaped one.
// Keep the escape bit beside the ordinal. The low nine bits now index
// the neutral operand table directly and depth occupies the high bits.
// raw_descriptor removes the packed operand bits and decodes depth.
const STORED_ESCAPE: u32 = 1 << 8;
const STORED_ORDINAL_SHIFT: u32 = 4;
const STORED_ORDINAL_MASK: u32 = 15 << STORED_ORDINAL_SHIFT;
const STORED_BITS: u32 = STORED_ESCAPE | STORED_ORDINAL_MASK;
const OPERAND_BLOCK: usize = 16;
const _: () = assert!(EXPRESSION_DEPTH < (1 << 17));

#[derive(Clone, Copy)]
#[repr(C)]
struct StoredExpression {
    fields: [u32; 2],
    header: u32,
    loose: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<StoredExpression>() == 16);

// The depth field has 17 bits. Keep the depth itself for an exact mask
// and for very deep expressions. The remaining codes store shallow depths
// with only a range, so the common mask test needs one comparison.
const WIDE_DEPTH_OFFSET: u32 = EXPRESSION_DEPTH + 1;
const RANGE_ONLY_DEPTH: u32 = (1 << 17) - WIDE_DEPTH_OFFSET;
const _: () = assert!(RANGE_ONLY_DEPTH > 1);

// Applications have no binder annotation. When a range fits in u16,
// this bit lets the row keep both ends of the interval in `loose`.
// Otherwise the full u32 is still available for the upper bound.
const WIDE_APP_BIT: u32 = 1 << BINDER_SHIFT;

#[derive(Clone, Copy)]
enum BoundReads {
    Mask(u32),
    Range(u32),
}

impl BoundReads {
    fn range(self) -> u32 {
        match self {
            Self::Mask(bits) => u32::BITS - bits.leading_zeros(),
            Self::Range(range) => range,
        }
    }

    fn union(self, other: Self) -> Self {
        match (self, other) {
            (Self::Mask(a), Self::Mask(b)) => Self::Mask(a | b),
            (a, b) => Self::Range(a.range().max(b.range())),
        }
    }

    fn under_binder(self) -> Self {
        match self {
            Self::Mask(bits) => Self::Mask(bits >> 1),
            Self::Range(range) => Self::Range(range.saturating_sub(1)),
        }
    }
}

fn binder_ordinal(slot: u32, body: u32) -> Option<u32> {
    slot.checked_sub(body)
        .filter(|gap| (1..=16).contains(gap))
        .map(|gap| gap - 1)
}

fn binder_summary(
    name_depth: u32,
    domain: StoredExpression,
    body: StoredExpression,
) -> (u32, BoundReads, u32) {
    (
        name_depth.max(domain.depth()).max(body.depth()),
        domain.reads().union(body.reads().under_binder()),
        domain.flags() | body.flags(),
    )
}

impl StoredExpression {
    #[inline]
    fn encode(descriptor: Descriptor, reads: BoundReads, ordinal: u32, escape: bool) -> Self {
        let depth = descriptor.header >> DEPTH_SHIFT;
        let (depth_code, loose) = match reads {
            BoundReads::Mask(bits) if depth < RANGE_ONLY_DEPTH => (depth, bits),
            _ if depth < RANGE_ONLY_DEPTH => (depth + WIDE_DEPTH_OFFSET, reads.range()),
            _ => (depth, reads.range()),
        };
        let header = (descriptor.header & ((1 << DEPTH_SHIFT) - 1))
            | (depth_code << DEPTH_SHIFT)
            | (ordinal << STORED_ORDINAL_SHIFT)
            | if escape { STORED_ESCAPE } else { 0 };
        Self {
            header,
            fields: [descriptor.fields[0], descriptor.fields[1]],
            loose,
        }
    }

    fn finish_app(&mut self, x: Self, y: Self) {
        self.header |= x.neutral_application_bits(y);
        if self.stored_depth() >= RANGE_ONLY_DEPTH && self.loose <= u16::MAX as u32 {
            // Application introduces no binder, so both children use the
            // same coordinates. A mask already supplies its own lower end.
            let lo = x.first_possible_read().min(y.first_possible_read());
            if lo != 0 && lo < self.loose {
                self.header |= WIDE_APP_BIT;
                self.loose = self.loose << 16 | lo;
            }
        }
    }

    fn stored_depth(self) -> u32 {
        self.header >> DEPTH_SHIFT
    }

    // Both masked applications and their slow path split by the larger
    // encoded depth. The lower fields can only break ties.
    fn max_stored_depth(self, other: Self) -> u32 {
        self.header.max(other.header) >> DEPTH_SHIFT
    }

    fn depth(&self) -> u32 {
        let code = self.stored_depth();
        if code >= WIDE_DEPTH_OFFSET {
            code - WIDE_DEPTH_OFFSET
        } else {
            code
        }
    }

    fn has_interval(self) -> bool {
        self.header & (TAG_MASK | WIDE_APP_BIT) == 3 | WIDE_APP_BIT
    }
    fn unpacked_loose(self) -> u32 {
        if self.has_interval() {
            self.loose >> 16
        } else {
            self.loose
        }
    }
    // No bound variables is the identity for min. For a range without
    // evidence about its lower end we must include position zero.
    fn first_possible_read(self) -> u32 {
        if self.loose == 0 {
            return u32::MAX;
        }
        if self.stored_depth() < RANGE_ONLY_DEPTH {
            self.loose.trailing_zeros()
        } else if self.has_interval() {
            self.loose & 0xffff
        } else if self.header & TAG_MASK == 0 {
            self.fields[0]
        } else {
            0
        }
    }
    fn reads(self) -> BoundReads {
        if self.stored_depth() >= RANGE_ONLY_DEPTH {
            BoundReads::Range(self.unpacked_loose())
        } else {
            BoundReads::Mask(self.loose)
        }
    }
    // Only applications lack a third operand. Their ordinal records the cost
    // of building the neutral prefix, counting shared children per incoming
    // edge. A suspended child or captured binder costs one unit. The escape
    // bit records bound variables in function position within that prefix.
    const MAX_NEUTRAL_COST: u32 = STORED_ORDINAL_MASK >> STORED_ORDINAL_SHIFT;
    // Leave a carry bit above the cost. The sum of two live operands
    // can have zero, one or two bound heads. Three means unknown.
    const BOUND_HEAD: u32 = 2 * (Self::MAX_NEUTRAL_COST + 1);
    const UNKNOWN_HEAD: u32 = 3 * Self::BOUND_HEAD;

    const fn neutral_code(header: u32, argument: bool) -> u32 {
        let ordinal = (header & STORED_ORDINAL_MASK) >> STORED_ORDINAL_SHIFT;
        match header & TAG_MASK {
            0 if argument => 0,
            0 => Self::BOUND_HEAD,
            6 if header & STORED_ESCAPE == 0 && ordinal <= 4 => 0,
            3 if ordinal != 0 => {
                ordinal
                    | if header & STORED_ESCAPE != 0 {
                        Self::BOUND_HEAD
                    } else {
                        0
                    }
            }
            // A zero-ordinal application stays lazy in thunk_general.
            // Lambdas and Pis capture the substitution without evaluating
            // their bodies. Only arguments can stop the walk this way.
            3..=5 if argument => 1,
            _ => Self::UNKNOWN_HEAD,
        }
    }

    // Only the tag, ordinal and escape bit affect neutral_code.
    const NEUTRAL_MASK: u32 = STORED_BITS | TAG_MASK;
    const fn neutral_codes(argument: bool) -> [u8; 512] {
        let mut codes = [0; 512];
        let mut i = 0;
        while i < codes.len() {
            let code = Self::neutral_code(i as u32, argument);
            assert!(code <= Self::UNKNOWN_HEAD);
            codes[i] = code as u8;
            i += 1;
        }
        codes
    }

    fn neutral_operand(self, argument: bool) -> u8 {
        const FUNCTION: [u8; 512] = StoredExpression::neutral_codes(false);
        const ARGUMENT: [u8; 512] = StoredExpression::neutral_codes(true);
        let table = if argument { &ARGUMENT } else { &FUNCTION };
        table[(self.header & Self::NEUTRAL_MASK) as usize]
    }

    // The table includes the new application itself. A cost overflow
    // or unknown head keeps the application lazy, with zero ordinal.
    const fn neutral_sums() -> [u32; 256] {
        assert!(2 * Self::UNKNOWN_HEAD <= u8::MAX as u32);
        let mut sums = [0; 256];
        let mut i = 0;
        while i + 1 < Self::UNKNOWN_HEAD as usize {
            let sum = i as u32 + 1;
            let cost = sum & (Self::BOUND_HEAD - 1);
            if cost <= Self::MAX_NEUTRAL_COST {
                sums[i] = (cost << STORED_ORDINAL_SHIFT)
                    | if sum >= Self::BOUND_HEAD {
                        STORED_ESCAPE
                    } else {
                        0
                    };
            }
            i += 1;
        }
        sums
    }

    fn neutral_application_bits(self, argument: Self) -> u32 {
        const SUMS: [u32; 256] = StoredExpression::neutral_sums();
        // Each code is at most UNKNOWN_HEAD. Even two unknown
        // children fit in the byte already used by SUMS.
        let index = self
            .neutral_operand(false)
            .wrapping_add(argument.neutral_operand(true));
        SUMS[usize::from(index)]
    }

    #[inline(always)]
    fn binding_summary(self) -> u64 {
        u64::from(self.header) | (u64::from(self.loose) << 32)
    }

    fn flags(&self) -> u32 {
        (self.header >> FLAGS_SHIFT) & FLAGS_MASK
    }
    // Shallow fingerprints derived from the row instead of a stored subtree
    // hash. Construction invariant: tag, the propagated
    // FREE/PARAM/META flags and the read summary are recomputed from the
    // children, so C1 alpha identity, which ignores binder and let
    // labels, implies equal alpha fingerprints. Depth also counts label depth,
    // so only exact syntactic identity, labels included, implies equal
    // syntax fingerprints. Neither a match nor a mismatch of either
    // establishes conversion equality or inequality.
    fn alpha_fingerprint(&self) -> u32 {
        let tag = self.header & TAG_MASK;
        let flags = self.flags() & (FREE | PARAM | META);
        mix(mix(tag, flags), self.unpacked_loose())
    }
    fn fingerprint(&self) -> u32 {
        mix(self.alpha_fingerprint(), self.depth())
    }
}

// A plan is minted before any fallible side-payload reservation. Its capacities
// and indices refer only to the current store/frontier. Until publish_node, no
// node, directory entry or escaped operand has been logically appended.
struct NodePlan {
    node: StoredExpression,
    slot: u32,
    block_base: Option<u32>,
    extra: Option<u32>,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Descriptor>() == 16);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Expression<'_>>() == 16);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<LevelId>() == 4);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<[u32; 5]>() == 20);

impl Expression<'_> {
    /// The slot that supplied this immutable row in its owning expression table.
    pub(crate) fn id(self) -> ExprId {
        self.id
    }

    // Release fusion is a code-generation hint, never a semantic mode. Forcing
    // the decoder into recursive clients without optimization inflates their
    // stack frames; assertion/debug builds retain the identical Rust body
    // under the compiler's ordinary inlining policy. Charges/limits do not vary.
    fn tag(self) -> u8 {
        (self.stored.header & TAG_MASK) as u8
    }
    fn binder(self) -> BinderInfo {
        match (self.stored.header >> BINDER_SHIFT) & 3 {
            0 => BinderInfo::Default,
            1 => BinderInfo::Implicit,
            2 => BinderInfo::StrictImplicit,
            _ => BinderInfo::InstanceImplicit,
        }
    }
    // Construction contract: expressions is the originating store. The loan
    // protects row lifetime, but does not prove identity of this separate
    // argument; callers must never exchange stores or origin identities.
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn third(self, expressions: &Expressions) -> Result<u32, ResourceError> {
        if self.tag() == 3 {
            return Ok(0);
        }
        if matches!(self.tag(), 4 | 5) {
            return self.body(expressions);
        }
        let ordinal = (self.stored.header & STORED_ORDINAL_MASK) >> STORED_ORDINAL_SHIFT;
        if self.stored.header & STORED_ESCAPE == 0 {
            return Ok(ordinal);
        }
        self.escaped_third(expressions)
    }
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn body(self, expressions: &Expressions) -> Result<u32, ResourceError> {
        if self.stored.header & STORED_ESCAPE != 0 {
            return self.escaped_third(expressions);
        }
        // Construction invariant: only Lambda/Pi readers call this method.
        // plan_node encodes a prior-slot gap 1..=16 as gap-1. Identity is the
        // immutable origin slot, so rollback/reappend cannot change this body.
        let gap = ((self.stored.header & STORED_ORDINAL_MASK) >> STORED_ORDINAL_SHIFT) + 1;
        // plan_node checked origin - body before publishing this encoding;
        // raw_get pairs the row with that same immutable origin. Retirement
        // cannot cross this loan, and reappend computes a new gap. Therefore
        // the subtraction cannot underflow for a completed inline binder.
        debug_assert!(self.id.0 >= gap);
        Ok(self.id.0.wrapping_sub(gap))
    }
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn escaped_third(self, expressions: &Expressions) -> Result<u32, ResourceError> {
        let ordinal = (self.stored.header & STORED_ORDINAL_MASK) >> STORED_ORDINAL_SHIFT;
        let base = *expressions
            .extra_bases
            .get(self.id.0 as usize / OPERAND_BLOCK)
            .ok_or(ResourceError::Invariant)?;
        let index = base.checked_add(ordinal).ok_or(ResourceError::Invariant)?;
        expressions
            .extra_operands
            .get(index as usize)
            .copied()
            .ok_or(ResourceError::Invariant)
    }
    fn raw_descriptor(self, expressions: &Expressions) -> Result<Descriptor, ResourceError> {
        let private = if self.is_application() {
            STORED_BITS | WIDE_APP_BIT
        } else {
            STORED_BITS
        };
        Ok(Descriptor {
            header: (self.stored.header & !private & ((1 << DEPTH_SHIFT) - 1))
                | (self.stored.depth() << DEPTH_SHIFT),
            fields: [
                self.stored.fields[0],
                self.stored.fields[1],
                self.third(expressions)?,
            ],
        })
    }

    pub(crate) fn depth(self) -> u32 {
        self.stored.depth()
    }
    fn flags(self) -> u32 {
        self.stored.flags()
    }
    /// Necessary condition for exact syntactic identity including binder and
    /// let labels, never semantic evidence.
    pub(crate) fn syntax_fingerprint(self) -> u32 {
        self.stored.fingerprint()
    }
    /// Necessary condition for C1 alpha identity, never semantic evidence.
    pub(crate) fn alpha_fingerprint(self) -> u32 {
        self.stored.alpha_fingerprint()
    }
    /// A packed binding mask and a range both encode absence as zero.
    /// Neither needs decoding when we only ask whether to capture a scope.
    #[inline]
    pub(crate) fn has_loose_bvars(self) -> bool {
        self.stored.loose != 0
    }
    pub(crate) fn loose_range(self) -> u32 {
        self.stored.reads().range()
    }
    /// Conservative local binding positions for this immutable source row.
    /// Universe instances, free locals and graph provenance have separate scope.
    pub(crate) fn binding_mask(self) -> Option<u32> {
        match self.stored.reads() {
            BoundReads::Mask(bits) => Some(bits),
            BoundReads::Range(_) => None,
        }
    }
    /// For the support relation shared with inference, Free and metadata
    /// retain their existing conservative treatment. An exact short mask
    /// cannot have passed through an out-of-range child.
    pub(crate) fn plain_binding_mask(self) -> Option<u32> {
        // Place the depth in the low bits and the disqualifying flags
        // above it. Either flag takes the word past the mask threshold.
        const FILTER: u32 = DEPTH_MASK | ((FREE | META) << FLAGS_SHIFT).rotate_right(DEPTH_SHIFT);
        let key = self.stored.header.rotate_right(DEPTH_SHIFT) & FILTER;
        (key < RANGE_ONLY_DEPTH).then_some(self.stored.loose)
    }
    /// A closed row or an exact mask can prove that substitution for
    /// index zero is unnecessary. A nonempty range alone cannot.
    #[inline]
    pub(crate) fn ignores_innermost_binder(self) -> bool {
        !self.has_loose_bvars() || self.plain_binding_mask().is_some_and(|m| m & 1 == 0)
    }
    /// True when one word can cover all loose variables of plain syntax.
    pub(crate) fn fits_binding_word(self) -> bool {
        self.flags() & (FREE | META) == 0 && self.loose_range() <= u64::BITS
    }
    /// A nonempty interval [first, end) covering all loose variables of
    /// a wide application. Free locals and metadata still require the
    /// full environment.
    pub(crate) fn wide_interval(self) -> Option<(u32, u32)> {
        if self.stored.has_interval() && self.flags() & (FREE | META) == 0 {
            Some((self.stored.loose & 0xffff, self.stored.loose >> 16))
        } else {
            None
        }
    }
    /// Equivalent to raw_kind's tag-zero arm, for this exact borrowed row.
    /// Reads no derived scope fact and creates no cache/checkedness authority.
    #[inline(always)]
    pub(crate) fn bound_index(self) -> Option<u32> {
        (self.tag() == 0).then_some(self.stored.fields[0])
    }
    /// The raw application arm has no side payload to validate.
    #[inline(always)]
    pub(crate) fn is_application(self) -> bool {
        self.tag() == 3
    }
    /// Only sorts and constants use the kernel's leaf cache. A sort
    /// also resolves one level slot when its operands are decoded.
    #[inline]
    pub(crate) fn leaf_lookups(self) -> Option<u64> {
        match self.tag() {
            2 => Some(2),
            6 => Some(1),
            _ => None,
        }
    }
    pub(crate) fn neutral_application_reads(self) -> Option<u32> {
        if self.tag() != 3 || self.stored.header & STORED_ORDINAL_MASK == 0 {
            return None;
        }
        if self.stored.header & STORED_ESCAPE == 0 {
            return Some(0);
        }
        self.plain_binding_mask()
    }
    /// Read the two inline operands when walking an application spine.
    /// A non-application is decoded by kind() at the head of the spine.
    #[inline]
    pub(crate) fn application_operands(self, budget: &mut Budget) -> Option<(ExprId, ExprId)> {
        if !self.is_application() {
            return None;
        }
        budget.observe(crate::resource::Event::TableLookups, 1);
        let [function, argument] = self.stored.fields;
        Some((ExprId(function), ExprId(argument)))
    }
    /// Read only the domain and body from a stored Pi or lambda. Both
    /// variants use the original row's inline or escaped body encoding.
    #[inline]
    pub(crate) fn pi_operands(
        self,
        expressions: &Expressions,
        budget: &mut Budget,
    ) -> Result<Option<(ExprId, ExprId)>, ResourceError> {
        budget.observe(crate::resource::Event::TableLookups, 1);
        if self.tag() != 5 {
            return Ok(None);
        }
        Ok(Some((
            ExprId(self.stored.fields[1]),
            ExprId(self.body(expressions)?),
        )))
    }
    #[inline]
    pub(crate) fn lambda_operands(
        self,
        expressions: &Expressions,
        budget: &mut Budget,
    ) -> Result<Option<(ExprId, ExprId)>, ResourceError> {
        budget.observe(crate::resource::Event::TableLookups, 1);
        if self.tag() != 4 {
            return Ok(None);
        }
        Ok(Some((
            ExprId(self.stored.fields[1]),
            ExprId(self.body(expressions)?),
        )))
    }
    pub(crate) fn has_free(self) -> bool {
        self.flags() & FREE != 0
    }
    /// Propagated from MData through every containing expression.
    pub(crate) fn has_metadata(self) -> bool {
        self.flags() & META != 0
    }
    pub(crate) fn has_param(self) -> bool {
        self.flags() & PARAM != 0
    }

    /// `expressions` must be the originating store; the row loan enforces
    /// lifetime but does not prove identity of this separate argument.
    #[cfg_attr(not(debug_assertions), inline(always))]
    pub(crate) fn kind<'a>(
        self,
        expressions: &'a Expressions,
        levels: &Levels,
        budget: &mut Budget,
    ) -> Result<ExprKind<'a>, ResourceError> {
        budget.observe(crate::resource::Event::TableLookups, 1);
        self.raw_kind(expressions, |slot| levels.resolve_slot(slot, budget))
    }
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn raw_kind<'a>(
        self,
        expressions: &'a Expressions,
        resolve: impl FnOnce(u32) -> Result<LevelId, ResourceError>,
    ) -> Result<ExprKind<'a>, ResourceError> {
        let [a, b] = self.stored.fields;
        Ok(match self.tag() {
            0 => ExprKind::Bound(a),
            1 => ExprKind::Free(a),
            2 => ExprKind::Sort(resolve(a)?),
            3 => ExprKind::App(ExprId(a), ExprId(b)),
            4 => ExprKind::Lambda(
                NameId(a),
                ExprId(b),
                ExprId(self.body(expressions)?),
                self.binder(),
            ),
            5 => ExprKind::Pi(
                NameId(a),
                ExprId(b),
                ExprId(self.body(expressions)?),
                self.binder(),
            ),
            6 => ExprKind::Constant(
                NameId(a),
                span(&expressions.level_lists, b, self.third(expressions)?)?,
            ),
            7 => {
                let side = expressions
                    .lets
                    .get(a as usize)
                    .ok_or(ResourceError::Invariant)?;
                ExprKind::Let(
                    NameId(side[0]),
                    ExprId(side[1]),
                    ExprId(side[2]),
                    ExprId(side[3]),
                    side[4] != 0,
                )
            }
            8 => ExprKind::Projection(NameId(a), b, ExprId(self.third(expressions)?)),
            12 => ExprKind::ByteArray(span(&expressions.bytes, a, b)?),
            9 | 10 => {
                // Construction validates UTF-8/digits once. This borrowed byte
                // view needs no scan; consumers must charge any later traversal.
                let text = span(&expressions.bytes, a, b)?;
                if self.tag() == 9 {
                    ExprKind::Natural(text)
                } else {
                    ExprKind::String(text)
                }
            }
            // Descriptor layout for tag 11 is [wrapped, offset, count] —
            // the same order append and append_metadata_span write.
            11 => ExprKind::MData(
                span(&expressions.bytes, b, self.third(expressions)?)?,
                ExprId(a),
            ),
            _ => return Err(ResourceError::Invariant),
        })
    }
}

/// NumericRange is a support limit, not an invalid-proof verdict. Resource
/// errors retain their original category; reference errors are internal here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ExpressionError {
    NumericRange,
    InvalidNatural,
    InvalidString,
    Resource(ResourceError),
}
impl From<ResourceError> for ExpressionError {
    fn from(value: ResourceError) -> Self {
        Self::Resource(value)
    }
}

/// Invariant: all operations use the same immutable name/level origins and budget.
/// Completed child handles precede their parents. Free ids are merely stored here;
/// the caller must establish local-context membership before semantic use.
/// Retiring this store retires its ledger. Generated-node watermark retention is
/// a separate integration obligation, not permission to retain declaration junk.
#[derive(Default)]
pub(crate) struct Expressions {
    nodes: nodes::Nodes,
    // Structural index, not a judgment cache: scope is this originating store.
    // One base per 16 nodes; each escaped node stores its exact local ordinal.
    // Append publishes all three owners together, and suffix rollback retires
    // them together. No identity, binder/context/declaration authority is added.
    extra_bases: crate::syntax::column::Column<'static, u32>,
    extra_operands: crate::syntax::column::Column<'static, u32>,
    level_lists: crate::syntax::column::Column<'static, LevelId>,
    lets: crate::syntax::column::Column<'static, [u32; 5]>,
    bytes: crate::syntax::column::Column<'static, u8>,
    /// Capture visibility at an earlier repair frontier without scanning.
    first_byte_literal: Option<u32>,
    /// Renumbered mode; None in streaming mode.
    renumber: Option<Box<renumber::Plan>>,
    /// A renumbered decode contradicted the hint (see renumber.rs).
    contradicted: std::sync::atomic::AtomicBool,
}

/// Inline rows can propagate their exact universe support without
/// decoding a full ExprKind or loading any external payload.
pub(crate) enum UniverseOperands {
    Empty,
    Pair(u32, u32),
    Other,
}

impl Expressions {
    #[inline(always)]
    pub(crate) fn universe_operands(&self, index: usize) -> UniverseOperands {
        let row = self.nodes[index];
        if row.flags() & PARAM == 0 {
            return UniverseOperands::Empty;
        }
        Self::inline_pair(row, index)
    }
    // Raw-universe reachability must follow constants even on rows
    // without a universe parameter. Expose only exact inline edges.
    #[inline(always)]
    pub(crate) fn raw_universe_operands(&self, index: usize) -> UniverseOperands {
        match self.nodes.get(index) {
            Some(&row) => Self::inline_pair(row, index),
            None => UniverseOperands::Other,
        }
    }
    #[inline(always)]
    fn inline_pair(row: StoredExpression, index: usize) -> UniverseOperands {
        match row.header & TAG_MASK {
            3 => UniverseOperands::Pair(row.fields[0], row.fields[1]),
            4 | 5 if row.header & STORED_ESCAPE == 0 => {
                let delta = ((row.header & STORED_ORDINAL_MASK) >> STORED_ORDINAL_SHIFT) + 1;
                match (index as u32).checked_sub(delta) {
                    Some(body) => UniverseOperands::Pair(row.fields[1], body),
                    None => UniverseOperands::Other,
                }
            }
            _ => UniverseOperands::Other,
        }
    }
}

/// A dense run can read existing nodes and the rows it just appended.
/// Fill the escape directory only when a distant body needs it or
/// the run commits.
pub(crate) struct SyntaxSpan<'a> {
    store: &'a mut Expressions,
    end: u32,
}

impl SyntaxSpan<'_> {
    #[inline(always)]
    pub(crate) fn append(&mut self, slot: u32, function: u32, argument: u32) -> bool {
        if slot >= self.end
            || slot as usize != self.store.nodes.len()
            || function >= slot
            || argument >= slot
        {
            return false;
        }
        // Borrow both operands through the depth test. Only the range
        // builder needs access to the complete rows across a call.
        let x = &self.store.nodes[function as usize];
        let y = &self.store.nodes[argument as usize];
        let depth = x.max_stored_depth(*y);
        if depth >= RANGE_ONLY_DEPTH - 1 {
            let Some(node) = Self::range_application(function, argument, x, y) else {
                return false;
            };
            self.store.nodes.push(node);
            return true;
        }
        self.store
            .push_masked_app(ExprId(function), ExprId(argument), *x, *y, depth);
        true
    }

    // A distant body can stay in the run if the side operand fits too.
    #[inline]
    pub(crate) fn append_binder(
        &mut self,
        slot: u32,
        name: NameId,
        [domain, body]: [u32; 2],
        pi: bool,
        info: BinderInfo,
        names: &impl LevelNames,
    ) -> bool {
        if slot >= self.end
            || slot as usize != self.store.nodes.len()
            || domain >= slot
            || body >= slot
        {
            return false;
        }
        let Ok(summary) = names.raw_summary(name) else {
            return false;
        };
        let (depth, reads, flags) = binder_summary(
            summary.depth,
            self.store.nodes[domain as usize],
            self.store.nodes[body as usize],
        );
        if depth >= EXPRESSION_DEPTH {
            return false;
        }
        let desc = Descriptor::new(
            if pi { 5 } else { 4 },
            info,
            depth + 1,
            flags,
            [name.0, domain, body],
        );
        let Some(ordinal) = binder_ordinal(slot, body) else {
            return self.append_escaped(desc, reads);
        };
        self.store
            .nodes
            .push(StoredExpression::encode(desc, reads, ordinal, false));
        true
    }

    #[inline(never)]
    fn append_escaped(&mut self, desc: Descriptor, reads: BoundReads) -> bool {
        let store = &mut *self.store;
        if store.extra_operands.len() == store.extra_operands.capacity() {
            return false;
        }
        // The span already covers the block containing this row. Before
        // moving the operand frontier, record it for every new block.
        let block = store.nodes.len() / OPERAND_BLOCK;
        store.finish_blocks(block + 1);
        let ordinal = store.extra_operands.len() as u32 - store.extra_bases[block];
        debug_assert!(ordinal < OPERAND_BLOCK as u32);
        store.extra_operands.push(desc.fields[2]);
        store
            .nodes
            .push(StoredExpression::encode(desc, reads, ordinal, true));
        true
    }

    // A wide binding range still needs no third operand. Decode the
    // actual depths before taking their maximum. Leave a depth failure
    // to the scalar path, which charges and reports it at the exact line.
    #[inline(never)]
    fn range_application(
        function: u32,
        argument: u32,
        x: &StoredExpression,
        y: &StoredExpression,
    ) -> Option<StoredExpression> {
        let (x, y) = (*x, *y);
        let depth = x.depth().max(y.depth());
        if depth >= EXPRESSION_DEPTH {
            return None;
        }
        let desc = Descriptor::new(
            3,
            BinderInfo::Default,
            depth + 1,
            x.flags() | y.flags(),
            [function, argument, 0],
        );
        let mut node = StoredExpression::encode(desc, x.reads().union(y.reads()), 0, false);
        node.finish_app(x, y);
        Some(node)
    }
}

/// O(1) declaration-entry snapshot of node/escape and side-payload frontiers.
/// Never exchange between stores or reuse after discarding below its frontier.
#[derive(Clone, Copy)]
pub(crate) struct Watermark {
    nodes: usize,
    extra_operands: usize,
    level_lists: usize,
    lets: usize,
    bytes: usize,
}

impl Expressions {
    pub(crate) const CHUNK: usize = nodes::CHUNK;

    /// Optional diagnostics inspect immutable validated storage without touching
    /// semantic lookup events or fuel. This grants no scope or checking fact.
    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_kind<'a>(
        &'a self,
        id: ExprId,
        levels: &Levels,
    ) -> Result<ExprKind<'a>, ResourceError> {
        self.raw_get(id)?
            .raw_kind(self, |slot| levels.diagnostic_resolve_slot(slot))
    }

    /// Debug-only scope assertion scratch. Flag value 4 is otherwise zero by every node
    /// constructor. Exclusive access forbids semantic operations while marked.
    /// Children strictly precede parents, so a reverse scan visits each reachable
    /// node once and clears all marks even when membership fails. The lowest
    /// discovered free-bearing slot bounds pending marks; the prefix below it
    /// cannot contain an unvisited mark. No allocation,
    /// recursion, semantic charge or extra retained field is introduced. A panic
    /// in the caller-supplied membership check requires whole-run discard.
    #[cfg(debug_assertions)]
    pub(crate) fn debug_free_scope(
        &mut self,
        root: ExprId,
        levels: &Levels,
        active: impl Fn(u32) -> bool,
    ) -> Result<bool, ResourceError> {
        const MARK: u32 = 4;
        if !self.raw_get(root)?.has_free() {
            return Ok(true);
        }
        self.nodes[root.0 as usize].header |= MARK << FLAGS_SHIFT;
        let mut valid = true;
        let mut floor = root.0 as usize;
        for index in (0..=root.0 as usize).rev() {
            if index < floor {
                break;
            }
            if (self.nodes[index].header >> FLAGS_SHIFT) & MARK == 0 {
                continue;
            }
            self.nodes[index].header &= !(MARK << FLAGS_SHIFT);
            let children = match self
                .raw_get(ExprId(index as u32))?
                .raw_kind(self, |slot| levels.debug_resolve_slot(slot))?
            {
                ExprKind::Free(id) => {
                    valid &= active(id);
                    [None; 3]
                }
                ExprKind::App(a, b) | ExprKind::Lambda(_, a, b, _) | ExprKind::Pi(_, a, b, _) => {
                    [Some(a), Some(b), None]
                }
                ExprKind::Let(_, ty, value, body, _) => [Some(ty), Some(value), Some(body)],
                ExprKind::Projection(_, _, child) => [Some(child), None, None],
                ExprKind::MData(_, child) => [Some(child), None, None],
                _ => [None; 3],
            };
            for child in children.into_iter().flatten() {
                if child.0 as usize >= index {
                    return Err(ResourceError::Invariant);
                }
                if self.raw_get(child)?.has_free() {
                    self.nodes[child.0 as usize].header |= MARK << FLAGS_SHIFT;
                    floor = floor.min(child.0 as usize);
                }
            }
        }
        Ok(valid)
    }
    /// The physical end of the store, the frontier of every id below it. In
    /// renumbered mode it starts at the generated base: export rows decoded
    /// later take ids below it, which is sound because no frontier outlives
    /// the decoding of the next export row.
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }
    /// No row has been decoded or generated (in either mode).
    pub(crate) fn is_unused(&self) -> bool {
        self.nodes.len() == self.nodes.gap()
            && self
                .renumber
                .as_deref()
                .is_none_or(|plan| plan.exports() == 0)
    }
    /// Reserve the complete private String expansion before appending.
    /// Failure can retain charged capacity but never changes logical lengths.
    pub(crate) fn reserve_string_expansion(
        &mut self,
        scalars: usize,
        budget: &mut Budget,
    ) -> Result<(), ResourceError> {
        let added = scalars
            .checked_mul(4)
            .and_then(|n| n.checked_add(8))
            .ok_or(ResourceError::Counter)?;
        // Logical rows, as a streaming store counts them.
        let nodes = (self.nodes.len() - self.nodes.gap())
            .checked_add(added)
            .ok_or(ResourceError::Counter)?;
        let physical = self
            .nodes
            .len()
            .checked_add(added)
            .ok_or(ResourceError::Counter)?;
        let levels = self
            .level_lists
            .len()
            .checked_add(2)
            .ok_or(ResourceError::Counter)?;
        let bytes = scalars
            .checked_mul(7)
            .and_then(|n| self.bytes.len().checked_add(n))
            .ok_or(ResourceError::Counter)?;
        // Ensure the compact side spans and node handles can represent the plan.
        u32::try_from(physical).map_err(|_| ResourceError::Storage)?;
        // The node array converts the physical length to its logical one.
        u32::try_from(levels).map_err(|_| ResourceError::Storage)?;
        u32::try_from(bytes).map_err(|_| ResourceError::Storage)?;
        nodes::grow(budget, &mut self.nodes, physical)?;
        // The String expansion caller publishes only constants with 0/1
        // universe arguments, applications and natural literals: every third
        // descriptor word fits inline. Its complete reservation therefore needs
        // directory capacity, but no escaped-operand capacity.
        match self.renumber.as_deref_mut() {
            None => self
                .extra_bases
                .grow(budget, nodes.div_ceil(OPERAND_BLOCK))?,
            Some(plan) => {
                budget.grow_logical::<u32>(
                    &mut plan.bases_logical,
                    nodes.div_ceil(OPERAND_BLOCK),
                    |_| Ok(()),
                )?;
                let blocks = physical.div_ceil(OPERAND_BLOCK);
                self.extra_bases
                    .try_reserve(blocks.saturating_sub(self.extra_bases.len()))
                    .map_err(|_| ResourceError::Allocation)?;
            }
        }
        self.level_lists.grow(budget, levels)?;
        self.bytes.grow(budget, bytes)?;
        Ok(())
    }
    pub(crate) fn watermark(&self) -> Watermark {
        Watermark {
            nodes: self.nodes.len(),
            extra_operands: self.extra_operands.len(),
            level_lists: self.level_lists.len(),
            lets: self.lets.len(),
            bytes: self.bytes.len(),
        }
    }

    /// Discard only when NO generated root survives. The caller has retired
    /// locals, frames, caches, memos and candidate environment references first.
    /// `mark` belongs to this store and this generation interval. Private fields
    /// prevent fabricated combinations of node and side-store lengths, but
    /// origin/lifetime validity remains the caller's construction invariant.
    /// All retained nodes and decoded IDs predate `mark`, so truncation cannot
    /// invalidate their side spans or children. Nodes/lists/bytes have no Drop
    /// work; this is six constant-time truncations without freeing capacity.
    /// Failure changes no lengths and must propagate, never publish a verdict.
    pub(crate) fn discard_since(
        &mut self,
        mark: Watermark,
        budget: &mut Budget,
    ) -> Result<(), ResourceError> {
        budget.charge_work(7)?;
        if mark.nodes > self.nodes.len()
            || mark.extra_operands > self.extra_operands.len()
            || mark.level_lists > self.level_lists.len()
            || mark.lets > self.lets.len()
            || mark.bytes > self.bytes.len()
        {
            return Err(ResourceError::Invariant);
        }
        self.nodes.truncate(mark.nodes);
        self.extra_bases
            .truncate(mark.nodes.div_ceil(OPERAND_BLOCK));
        self.extra_operands.truncate(mark.extra_operands);
        self.level_lists.truncate(mark.level_lists);
        self.lets.truncate(mark.lets);
        self.bytes.truncate(mark.bytes);
        Ok(())
    }
    pub(crate) fn resolve_slot(
        &self,
        slot: u32,
        budget: &mut Budget,
    ) -> Result<ExprId, ResourceError> {
        budget.observe(crate::resource::Event::TableLookups, 1);
        self.raw_resolve_slot(slot)
    }
    /// The id of decoded export row `export`, as the decoder's id index
    /// holds it: a slot in streaming mode, the export number in renumbered
    /// mode, where it is translated once here.
    #[inline(always)]
    pub(crate) fn resolve_export(
        &self,
        export: u32,
        budget: &mut Budget,
    ) -> Result<ExprId, ResourceError> {
        match self.renumber.as_deref() {
            None => self.resolve_slot(export, budget),
            Some(plan) => {
                budget.observe(crate::resource::Event::TableLookups, 1);
                plan.internal(export)
                    .map(ExprId)
                    .ok_or(ResourceError::Invariant)
            }
        }
    }

    /// A declaration record's root. In renumbered mode only a theorem's value
    /// may name a proof row, and only one of the current block; any other
    /// proof-row root contradicts the hint.
    pub(crate) fn resolve_root(
        &self,
        export: u32,
        theorem_value: bool,
        budget: &mut Budget,
    ) -> Result<ExprId, ResourceError> {
        let id = self.resolve_export(export, budget)?;
        match self.renumber.as_deref() {
            Some(plan) if !plan.root_allowed(id.0, theorem_value) => Err(self.contradiction()),
            _ => Ok(id),
        }
    }

    /// The id index entry for the export row just appended: its slot in
    /// streaming mode, its export number in renumbered mode.
    #[inline(always)]
    pub(crate) fn index_slot(&self, appended: ExprId) -> u32 {
        match self.renumber.as_deref() {
            None => appended.0,
            Some(plan) => plan.exports() - 1,
        }
    }

    /// Whether rows are numbered by a pre-scan hint.
    #[inline(always)]
    pub(crate) fn is_renumbered(&self) -> bool {
        self.renumber.is_some()
    }

    /// Whether every proof row read back from the backing file was exact: no
    /// writeback to it has failed. A run publishes no verdict
    /// otherwise. Always true without a backing file.
    pub(crate) fn backing_intact(&self) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(region) = self.nodes.region() {
            return region.intact();
        }
        true
    }

    /// Whether a renumbered decode contradicted its hint. The run must then
    /// discard every result and restart in streaming mode.
    pub(crate) fn contradicted(&self) -> bool {
        self.contradicted.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Switch an empty store to renumbered mode. False, with the
    /// store still in streaming mode, when the hint is malformed or the
    /// address-space reservation is refused. With `release`, proof rows are
    /// backed by a private file in that directory and released after their
    /// block; a memory-backed or unusable directory releases nothing. Ids and
    /// charges do not depend on release.
    #[cfg(target_os = "linux")]
    pub(crate) fn renumber(&mut self, hint: Hint, release: Option<&std::path::Path>) -> bool {
        if self.renumber.is_some()
            || self.nodes.len() != 0
            || !self.extra_bases.is_empty()
            || !self.extra_operands.is_empty()
        {
            return false;
        }
        // Regions start on host page boundaries, which are also operand-block
        // boundaries (pages hold a power-of-two number of rows, at least 256).
        let Some(page_rows) = nodes::region::page_bytes()
            .and_then(|page| u32::try_from(page / std::mem::size_of::<StoredExpression>()).ok())
        else {
            return false;
        };
        let Some(plan) = renumber::Plan::new(hint, page_rows) else {
            return false;
        };
        let base = plan.generated_base as usize;
        // Room for every generated row the storage limit admits: the budget
        // always declines before the reservation is full.
        let generated =
            (crate::resource::profile::MANAGED_LIVE_BYTES / 16) as usize + OPERAND_BLOCK;
        let Some(rows) = base.checked_add(generated) else {
            return false;
        };
        // With release, one private mapping of a private file; without it, or
        // when the file is unavailable, anonymous memory. Either way one
        // mapping holds every row (region.rs).
        let region = release
            .and_then(|directory| {
                nodes::region::Region::reserve_backed(
                    rows,
                    plan.proof_lo as usize,
                    plan.proof_hi as usize,
                    directory,
                )
            })
            .or_else(|| nodes::region::Region::reserve(rows));
        let Some(region) = region else {
            return false;
        };
        let Some(nodes) = nodes::Nodes::in_region(region, base) else {
            return false;
        };
        // The export blocks' directory entries and escaped operands (by
        // region, see renumber.rs), pre-sized. Zeroed pages are committed only
        // when written.
        let (Some(bases), Some(operands)) =
            (zeroed(base / OPERAND_BLOCK), zeroed(plan.proof_hi as usize))
        else {
            return false;
        };
        self.nodes = nodes;
        self.extra_bases = bases.into();
        self.extra_operands = operands.into();
        self.renumber = Some(Box::new(plan));
        true
    }
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn renumber(&mut self, _: Hint, _: Option<&std::path::Path>) -> bool {
        false
    }

    /// A declaration record was decoded and every earlier declaration is
    /// checked: proof rows of earlier blocks may leave the process.
    pub(crate) fn declaration_decoded(&mut self) {
        let Some(plan) = self.renumber.as_deref_mut() else {
            return;
        };
        let below = plan.declaration();
        #[cfg(target_os = "linux")]
        if let Some(region) = self.nodes.region_mut() {
            region.release_below(below as usize);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = below;
    }

    fn raw_resolve_slot(&self, slot: u32) -> Result<ExprId, ResourceError> {
        self.nodes
            .get(slot as usize)
            .map(|_| ExprId(slot))
            .ok_or(ResourceError::Invariant)
    }
    pub(crate) fn get(
        &self,
        id: ExprId,
        budget: &mut Budget,
    ) -> Result<Expression<'_>, ResourceError> {
        budget.observe(crate::resource::Event::TableLookups, 1);
        self.raw_get(id)
    }
    pub(crate) fn original_capture_mask(&self, id: ExprId) -> Option<u32> {
        self.raw_get(id).ok()?.plain_binding_mask()
    }
    fn raw_get(&self, id: ExprId) -> Result<Expression<'_>, ResourceError> {
        Ok(Expression {
            stored: self
                .nodes
                .get(id.0 as usize)
                .ok_or(ResourceError::Invariant)?,
            id,
        })
    }

    // Construction needs only child summaries. Do not fetch an escaped operand
    // just to read depth/flags/loose. This is the same one lookup event as
    // get, with no cache or changed semantic charge.
    fn summary(&self, id: ExprId, budget: &mut Budget) -> Result<StoredExpression, ResourceError> {
        budget.observe(crate::resource::Event::TableLookups, 1);
        self.raw_summary(id)
    }

    fn raw_summary(&self, id: ExprId) -> Result<StoredExpression, ResourceError> {
        self.nodes
            .get(id.0 as usize)
            .copied()
            .ok_or(ResourceError::Invariant)
    }

    /// Plan the row with id `slot`. Generated rows (and, in streaming mode,
    /// every row) are appended at the physical end; renumbered export rows
    /// (`EXPORT`, only ever with a plan) are written in their pre-sized
    /// region. Charges follow the logical length a streaming store would have
    /// in both cases.
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn plan_node<const EXPORT: bool>(
        &mut self,
        expression: RawExpression,
        reads: BoundReads,
        slot: u32,
        budget: &mut Budget,
    ) -> Result<NodePlan, ResourceError> {
        let export = EXPORT;
        // Only completed raw descriptors enter here; their actual bounded
        // depth and reserved low bits cannot overlap the private encoding.
        debug_assert_eq!(expression.descriptor.header & STORED_BITS, 0);
        // Physical: the node array converts to its logical length.
        let required = self
            .nodes
            .len()
            .checked_add(1)
            .ok_or(ResourceError::Counter)?;
        let third = expression.descriptor.fields[2];
        let first = (slot as usize).is_multiple_of(OPERAND_BLOCK);
        let inline = if matches!(expression.descriptor.header & TAG_MASK, 4 | 5) {
            binder_ordinal(slot, third)
        } else {
            (third <= 15).then_some(third)
        };
        let escape = inline.is_none();
        let frontier = if first || escape {
            if export {
                self.renumber
                    .as_deref()
                    .ok_or(ResourceError::Invariant)?
                    .next_escape(slot)
            } else {
                u32::try_from(self.extra_operands.len()).map_err(|_| ResourceError::Storage)?
            }
        } else {
            0
        };
        let base = if first {
            frontier
        } else if escape {
            *self
                .extra_bases
                .get(slot as usize / OPERAND_BLOCK)
                .ok_or(ResourceError::Invariant)?
        } else {
            0
        };
        let ordinal = if escape {
            let ordinal = frontier.checked_sub(base).ok_or(ResourceError::Invariant)?;
            if ordinal > 15 {
                return Err(ResourceError::Invariant);
            }
            ordinal
        } else {
            inline.ok_or(ResourceError::Invariant)?
        };
        // The budget helper has no charges/events when capacity suffices.
        // Keep that predicate at the caller to avoid its growth-path frame on
        // ordinary appends; every actual growth still uses the same helper.
        if !nodes::has_room(&self.nodes, required) {
            nodes::grow(budget, &mut self.nodes, required)?;
        }
        if first {
            let logical = required - self.nodes.gap();
            // Renumbered export blocks need no physical growth: skip the call
            // while the charged directory already covers them.
            let charged = export
                && self
                    .renumber
                    .as_deref()
                    .is_some_and(|plan| logical.div_ceil(OPERAND_BLOCK) <= plan.bases_logical);
            if !charged {
                self.grow_bases(export, logical, budget)?;
            }
        }
        if escape {
            self.grow_operands(export, budget)?;
        }
        Ok(NodePlan {
            node: StoredExpression::encode(expression.descriptor, reads, ordinal, escape),
            slot,
            block_base: first.then_some(base),
            extra: escape.then_some(third),
        })
    }

    /// Directory capacity for a block starting at the next row. Streaming
    /// mode grows the directory itself; renumbered mode charges the streaming
    /// directory's growth for `required` logical rows and holds export blocks
    /// in a pre-sized directory.
    fn grow_bases(
        &mut self,
        export: bool,
        required: usize,
        budget: &mut Budget,
    ) -> Result<(), ResourceError> {
        let Some(plan) = self.renumber.as_deref_mut() else {
            return self
                .extra_bases
                .grow(budget, required.div_ceil(OPERAND_BLOCK));
        };
        budget.grow_logical::<u32>(
            &mut plan.bases_logical,
            required.div_ceil(OPERAND_BLOCK),
            |_| Ok(()),
        )?;
        if export {
            Ok(())
        } else {
            self.extra_bases
                .try_reserve(1)
                .map_err(|_| ResourceError::Allocation)
        }
    }

    /// Room for one more escaped operand, charged as the streaming store's
    /// single list would be. Export rows write into the pre-sized ranges.
    #[cold]
    fn grow_operands(&mut self, export: bool, budget: &mut Budget) -> Result<(), ResourceError> {
        let physical = self.extra_operands.len();
        let Some(plan) = self.renumber.as_deref_mut() else {
            let required = physical.checked_add(1).ok_or(ResourceError::Counter)?;
            return self.extra_operands.grow(budget, required);
        };
        let required = plan
            .operands(physical)
            .checked_add(1)
            .ok_or(ResourceError::Counter)?;
        budget.grow_logical::<u32>(&mut plan.operands_logical, required, |_| Ok(()))?;
        if export {
            Ok(())
        } else {
            self.extra_operands
                .try_reserve(1)
                .map_err(|_| ResourceError::Allocation)
        }
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    fn publish_node<const EXPORT: bool>(&mut self, plan: NodePlan) {
        // Construction invariant: plan_node reserved every owner, and only
        // unrelated side-payload publication can intervene. These pushes cannot
        // allocate or fail; no partially published node can be observed.
        debug_assert!(!EXPORT || self.renumber.is_some());
        if EXPORT && let Some(renumber) = self.renumber.as_deref_mut() {
            // A renumbered export row fills its pre-sized slot and directory
            // entry; ids below the generated base are never pushed.
            if let Some(base) = plan.block_base {
                self.extra_bases[plan.slot as usize / OPERAND_BLOCK] = base;
            }
            if let Some(extra) = plan.extra {
                let index = renumber.next_escape(plan.slot);
                self.extra_operands[index as usize] = extra;
                renumber.escaped(plan.slot);
            }
            self.nodes[plan.slot as usize] = plan.node;
            renumber.advance();
            self.nodes.exported();
            return;
        }
        if let Some(base) = plan.block_base {
            self.extra_bases.push(base);
        }
        if let Some(extra) = plan.extra {
            self.extra_operands.push(extra);
        }
        self.nodes.push(plan.node);
    }

    /// No simplification or interning; every successful append has a fresh id.
    /// Derive summaries from actual completed children before publishing the node.
    /// Loose range is max(domain range, body range minus one) at a binder:
    /// the binder does not bind its own domain. Names affect depth, not scope.
    pub(crate) fn append(
        &mut self,
        kind: ExprKind<'_>,
        levels: &Levels,
        names: &impl LevelNames,
        budget: &mut Budget,
    ) -> Result<ExprId, ExpressionError> {
        budget.charge_work(1)?;
        match kind {
            ExprKind::App(a, b) => self.append_app::<false>(a, b, budget),
            _ => self.append_general::<false>(kind, levels, names, budget),
        }
    }

    /// Same charged construction as append(App); handles carry no checkedness.
    #[cfg_attr(not(debug_assertions), inline(always))]
    pub(crate) fn append_application(
        &mut self,
        function: ExprId,
        argument: ExprId,
        budget: &mut Budget,
    ) -> Result<ExprId, ExpressionError> {
        budget.charge_work(1)?;
        self.append_app::<false>(function, argument, budget)
    }

    /// The decoder's append of export row `export`: `append` in streaming
    /// mode. In renumbered mode the row takes its region's next id, after its
    /// number and its children are checked against the hint.
    pub(crate) fn append_export(
        &mut self,
        export: u32,
        kind: ExprKind<'_>,
        levels: &Levels,
        names: &impl LevelNames,
        budget: &mut Budget,
    ) -> Result<ExprId, ExpressionError> {
        budget.charge_work(1)?;
        if self.renumber.is_none() {
            return match kind {
                ExprKind::App(a, b) => self.append_app::<false>(a, b, budget),
                _ => self.append_general::<false>(kind, levels, names, budget),
            };
        }
        let children = match kind {
            ExprKind::Lambda(_, a, b, _) | ExprKind::Pi(_, a, b, _) => [Some(a), Some(b), None],
            ExprKind::Let(_, a, b, c, _) => [Some(a), Some(b), Some(c)],
            ExprKind::Projection(_, _, a) | ExprKind::MData(_, a) => [Some(a), None, None],
            ExprKind::App(a, b) => [Some(a), Some(b), None],
            _ => [None; 3],
        };
        self.verify_export(export, children)?;
        match kind {
            ExprKind::App(a, b) => self.append_app::<true>(a, b, budget),
            _ => self.append_general::<true>(kind, levels, names, budget),
        }
    }

    /// Monotone input fact, including literals in retired proof rows. This
    /// enables authority checks, never interpretation by itself.
    pub(crate) fn has_byte_literal(&self) -> bool {
        self.first_byte_literal.is_some()
    }

    /// The typed plan has validated canonical lowercase hex.
    /// Decode directly into the charged store. No temporary byte vector or
    /// additional expression identifiers, even for renumbered proof rows.
    pub(crate) fn append_hex_export(
        &mut self,
        export: u32,
        hex: &[u8],
        budget: &mut Budget,
    ) -> Result<ExprId, ExpressionError> {
        budget.charge_work(1 + hex.len() as u64)?;
        let (offset, count) = new_span(self.bytes.len(), hex.len() / 2)?;
        let facts = AppendFacts {
            tag: 12,
            binder: BinderInfo::Default,
            depth: 0,
            flags: 0,
            fields: [offset, count, 0],
            reads: BoundReads::Mask(0),
        };
        let renumber = self.renumber.is_some();
        let (slot, plan) = if renumber {
            self.verify_export(export, [None; 3])?;
            self.prepare_append::<true>(facts, budget)?
        } else {
            self.prepare_append::<false>(facts, budget)?
        };
        self.bytes.grow(budget, offset as usize + count as usize)?;
        self.first_byte_literal.get_or_insert(slot);
        let nibble = |x: u8| (x & 15) + 9 * (x >> 6);
        self.bytes.extend(
            hex.as_chunks::<2>()
                .0
                .iter()
                .map(|p| nibble(p[0]) << 4 | nibble(p[1])),
        );
        if renumber {
            self.publish_node::<true>(plan)
        } else {
            self.publish_node::<false>(plan)
        }
        Ok(ExprId(slot))
    }

    /// The decoder's append of application row `export`; see append_export.
    #[cfg_attr(not(debug_assertions), inline(always))]
    pub(crate) fn append_application_export(
        &mut self,
        export: u32,
        function: ExprId,
        argument: ExprId,
        budget: &mut Budget,
    ) -> Result<ExprId, ExpressionError> {
        budget.charge_work(1)?;
        if self.renumber.is_none() {
            return self.append_app::<false>(function, argument, budget);
        }
        self.verify_export(export, [Some(function), Some(argument), None])?;
        self.append_app::<true>(function, argument, budget)
    }

    /// Check the next export row's number and children against the hint.
    #[inline(always)]
    fn verify_export(
        &self,
        export: u32,
        children: [Option<ExprId>; 3],
    ) -> Result<(), ResourceError> {
        let Some(plan) = self.renumber.as_deref() else {
            return Ok(());
        };
        if plan.expected(export)
            && children
                .into_iter()
                .flatten()
                .all(|child| plan.child_allowed(child.0))
        {
            Ok(())
        } else {
            Err(self.contradiction())
        }
    }

    #[cold]
    fn contradiction(&self) -> ResourceError {
        self.contradicted
            .store(true, std::sync::atomic::Ordering::Relaxed);
        ResourceError::Invariant
    }

    /// Lend the decoder only the span already covered by row and directory
    /// capacity and one work unit per row. No growth or other charge can
    /// intervene. Each push consumes a unit by advancing the private frontier.
    #[inline(always)]
    pub(crate) fn append_resident_syntax(
        &mut self,
        start: u32,
        budget: &mut Budget,
        fill: impl FnOnce(&mut SyntaxSpan<'_>),
    ) -> Result<u32, ResourceError> {
        if self.renumber.is_some()
            || self.nodes.len() != start as usize
            || self.extra_operands.len() > u32::MAX as usize
        {
            return Ok(start);
        }
        let limit = self
            .nodes
            .limit()
            .min(self.extra_bases.capacity().saturating_mul(OPERAND_BLOCK))
            .min(u32::MAX as usize);
        let end =
            (limit as u64).min(u64::from(start).saturating_add(budget.remaining_work())) as u32;
        fill(&mut SyntaxSpan { store: self, end });
        let next = self.nodes.len() as u32;
        budget.charge_work(u64::from(next - start))?;

        self.finish_blocks(self.nodes.len().div_ceil(OPERAND_BLOCK));
        Ok(next)
    }

    #[inline]
    fn finish_blocks(&mut self, blocks: usize) {
        if blocks > self.extra_bases.len() {
            debug_assert!(blocks <= self.extra_bases.capacity());
            self.extra_bases
                .resize(blocks, self.extra_operands.len() as u32);
        }
    }

    // Both callers have admitted this row and excluded range or overflowing depth codes.
    #[inline(always)]
    fn push_masked_app(
        &mut self,
        a: ExprId,
        b: ExprId,
        x: StoredExpression,
        y: StoredExpression,
        depth: u32,
    ) {
        // Flags and the full binding mask propagate by union. Both
        // are in the same eight bytes on little-endian targets. No
        // kind, annotation or depth bits from either child survive.
        const UNION: u64 = (!0u64 << 32) | ((FLAGS_MASK as u64) << FLAGS_SHIFT);
        let inherited = (x.binding_summary() | y.binding_summary()) & UNION;
        let descriptor = Descriptor::new(3, BinderInfo::Default, depth + 1, 0, [a.0, b.0, 0]);
        let summary = inherited | u64::from(descriptor.header | x.neutral_application_bits(y));
        self.nodes.push(StoredExpression {
            header: summary as u32,
            fields: [a.0, b.0],
            loose: (summary >> 32) as u32,
        });
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    fn append_app<const EXPORT: bool>(
        &mut self,
        a: ExprId,
        b: ExprId,
        budget: &mut Budget,
    ) -> Result<ExprId, ExpressionError> {
        // append or append_application charged before either child lookup. Keep
        // their order and use prepare_append whenever a reservation may be needed.
        let (x, y) = (self.summary(a, budget)?, self.summary(b, budget)?);
        // Between directory boundaries a streaming application with room
        // in the current allocation has no side data to reserve or publish.
        // Both children and their parent must still use binding masks. The
        // deep rows and every encoded range take the usual checked path.
        let depth = x.max_stored_depth(y);
        let slot = self.nodes.len();
        if !EXPORT
            && depth < RANGE_ONLY_DEPTH - 1
            && !slot.is_multiple_of(OPERAND_BLOCK)
            && slot < u32::MAX as usize
            && nodes::has_room(&self.nodes, slot + 1)
        {
            self.push_masked_app(a, b, x, y, depth);
            return Ok(ExprId(slot as u32));
        }
        let depth = x
            .depth()
            .max(y.depth())
            .checked_add(1)
            .ok_or(ResourceError::Counter)?;
        let (slot, mut plan) = self.prepare_append::<EXPORT>(
            AppendFacts {
                tag: 3,
                binder: BinderInfo::Default,
                depth,
                flags: x.flags() | y.flags(),
                fields: [a.0, b.0, 0],
                reads: x.reads().union(y.reads()),
            },
            budget,
        )?;
        plan.node.finish_app(x, y);
        self.publish_node::<EXPORT>(plan);
        Ok(ExprId(slot))
    }

    // Keep the multi-kind payload frame out of the small application route.
    #[inline(never)]
    fn append_general<const EXPORT: bool>(
        &mut self,
        kind: ExprKind<'_>,
        levels: &Levels,
        names: &impl LevelNames,
        budget: &mut Budget,
    ) -> Result<ExprId, ExpressionError> {
        let mut tag = 0;
        let mut binder = BinderInfo::Default;
        let mut fields = [0; 3];
        // Whole-span work is charged before scans, hashing or copying. All stores
        // keep their logical lengths until every required allocation succeeds.
        let mut literal: &[u8] = &[];
        let (depth, reads, flags) = match kind {
            ExprKind::Bound(index) => {
                fields[0] = index;
                (
                    0,
                    if index < 32 {
                        BoundReads::Mask(1 << index)
                    } else {
                        BoundReads::Range(
                            index.checked_add(1).ok_or(ExpressionError::NumericRange)?,
                        )
                    },
                    0,
                )
            }
            ExprKind::Free(id) => {
                tag = 1;
                fields[0] = id;
                (0, BoundReads::Mask(0), FREE)
            }
            ExprKind::Sort(id) => {
                let level = levels.get(id, budget)?;
                tag = 2;
                fields[0] = id.slot();
                (
                    level.depth(),
                    BoundReads::Mask(0),
                    if level.has_param() { PARAM } else { 0 },
                )
            }
            ExprKind::App(a, b) => {
                return self.append_app::<EXPORT>(a, b, budget);
            }
            ExprKind::Lambda(name, domain, body, annotation)
            | ExprKind::Pi(name, domain, body, annotation) => {
                let name_summary = names.summary(name, budget)?;
                let (domain_node, body_node) =
                    (self.summary(domain, budget)?, self.summary(body, budget)?);
                tag = if matches!(kind, ExprKind::Lambda(..)) {
                    4
                } else {
                    5
                };
                binder = annotation;
                fields = [name.0, domain.0, body.0];
                binder_summary(name_summary.depth, domain_node, body_node)
            }
            ExprKind::Constant(name, args) => {
                budget
                    .charge_work(u64::try_from(args.len()).map_err(|_| ResourceError::Counter)?)?;
                let n = names.summary(name, budget)?;
                let (offset, count) = new_span(self.level_lists.len(), args.len())?;
                tag = 6;
                fields = [name.0, offset, count];
                let mut depth = n.depth;
                let mut flags = 0;
                for arg in args {
                    let l = levels.get(*arg, budget)?;
                    depth = depth.max(l.depth());
                    flags |= if l.has_param() { PARAM } else { 0 };
                }
                (depth, BoundReads::Mask(0), flags)
            }
            ExprKind::Let(name, ty, value, body, _) => {
                let n = names.summary(name, budget)?;
                let (t, v, r) = (
                    self.summary(ty, budget)?,
                    self.summary(value, budget)?,
                    self.summary(body, budget)?,
                );
                tag = 7;
                fields[0] =
                    u32::try_from(self.lets.len()).map_err(|_| ExpressionError::NumericRange)?;
                (
                    n.depth.max(t.depth()).max(v.depth()).max(r.depth()),
                    t.reads().union(v.reads()).union(r.reads().under_binder()),
                    t.flags() | v.flags() | r.flags(),
                )
            }
            ExprKind::Projection(name, index, target) => {
                let n = names.summary(name, budget)?;
                let t = self.summary(target, budget)?;
                tag = 8;
                fields = [name.0, index, target.0];
                (n.depth.max(t.depth()), t.reads(), t.flags())
            }
            ExprKind::Natural(text) | ExprKind::String(text) => {
                budget
                    .charge_work(u64::try_from(text.len()).map_err(|_| ResourceError::Counter)?)?;
                literal = if matches!(kind, ExprKind::Natural(_)) {
                    if text.is_empty() || !text.iter().all(|b| b.is_ascii_digit()) {
                        return Err(ExpressionError::InvalidNatural);
                    }
                    let stripped =
                        &text[text.iter().position(|b| *b != b'0').unwrap_or(text.len())..];
                    if stripped.is_empty() { b"0" } else { stripped }
                } else {
                    std::str::from_utf8(text).map_err(|_| ExpressionError::InvalidString)?;
                    text
                };
                let (offset, count) = new_span(self.bytes.len(), literal.len())?;
                tag = if matches!(kind, ExprKind::Natural(_)) {
                    9
                } else {
                    10
                };
                fields = [offset, count, 0];
                (0, BoundReads::Mask(0), 0)
            }
            ExprKind::ByteArray(bytes) => {
                budget.charge_work(bytes.len() as u64)?;
                literal = bytes;
                let (offset, count) = new_span(self.bytes.len(), literal.len())?;
                tag = 12;
                fields = [offset, count, 0];
                (0, BoundReads::Mask(0), 0)
            }
            ExprKind::MData(payload, wrapped) => {
                // The payload is already a validated JSON object when it
                // reaches this store; copy it verbatim. Identity invariants and
                // the cache rules treat metadata nodes as ordinary composites:
                // byte-identical payloads rebuild to the same row, and any
                // payload difference changes the identity level.
                let child = self.summary(wrapped, budget)?;
                budget.charge_work(
                    u64::try_from(payload.len()).map_err(|_| ResourceError::Counter)? + 1,
                )?;
                literal = payload;
                let (offset, count) = new_span(self.bytes.len(), literal.len())?;
                tag = 11;
                fields = [wrapped.0, offset, count];
                (child.depth(), child.reads(), child.flags() | META)
            }
        };
        let depth = if matches!(
            kind,
            ExprKind::Bound(_)
                | ExprKind::Free(_)
                | ExprKind::Natural(_)
                | ExprKind::String(_)
                | ExprKind::ByteArray(_)
        ) {
            0
        } else {
            depth.checked_add(1).ok_or(ResourceError::Counter)?
        };
        let (slot, plan) = self.prepare_append::<EXPORT>(
            AppendFacts {
                tag,
                binder,
                depth,
                flags,
                fields,
                reads,
            },
            budget,
        )?;
        match kind {
            ExprKind::Constant(_, args) => {
                self.level_lists
                    .grow(budget, fields[1] as usize + fields[2] as usize)?;
                self.level_lists.extend_from_slice(args);
            }
            ExprKind::Let(name, ty, value, body, nondep) => {
                let required = self
                    .lets
                    .len()
                    .checked_add(1)
                    .ok_or(ResourceError::Counter)?;
                self.lets.grow(budget, required)?;
                self.lets
                    .push([name.0, ty.0, value.0, body.0, u32::from(nondep)]);
            }
            ExprKind::Natural(_)
            | ExprKind::String(_)
            | ExprKind::ByteArray(_)
            | ExprKind::MData(_, _) => {
                // Natural/String spans are [offset, count, 0]; tag 11 is
                // [wrapped, offset, count]. Both must reserve the payload end
                // (offset + count): reserving fields[0] + fields[1] for tag 11
                // would use the wrapped slot, and extend_from_slice could then
                // grow the vector outside the Budget::grow_vec ledger.
                let (offset, count) = if tag == 11 {
                    (fields[1], fields[2])
                } else {
                    (fields[0], fields[1])
                };
                self.bytes.grow(budget, offset as usize + count as usize)?;
                self.bytes.extend_from_slice(literal);
            }
            _ => {}
        }
        self.publish_node::<EXPORT>(plan);
        Ok(ExprId(slot))
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    fn prepare_append<const EXPORT: bool>(
        &mut self,
        facts: AppendFacts,
        budget: &mut Budget,
    ) -> Result<(u32, NodePlan), ExpressionError> {
        let AppendFacts {
            tag,
            binder,
            depth,
            flags,
            fields,
            reads,
        } = facts;
        if depth > EXPRESSION_DEPTH {
            return Err(ResourceError::StructureDepth.into());
        }
        let slot = if EXPORT {
            self.renumber
                .as_deref()
                .ok_or(ResourceError::Invariant)?
                .next_internal()
        } else {
            u32::try_from(self.nodes.len()).map_err(|_| ResourceError::Storage)?
        };
        let plan = self.plan_node::<EXPORT>(
            RawExpression {
                descriptor: Descriptor::new(tag, binder, depth, flags, fields),
            },
            reads,
            slot,
            budget,
        )?;
        Ok((slot, plan))
    }

    /// Rebuild a metadata wrapper around a changed child, reusing the retained
    /// payload span instead of copying its bytes a second time. The span must
    /// lie inside this store's current bytes and below every later truncation;
    /// the span is charged once more as when it was first copied. A rebuilt wrapper whose
    /// payload and child equal the original is byte-identical to it, so the
    /// Identity and cache rules see no difference.
    pub(crate) fn append_metadata_span(
        &mut self,
        wrapped: ExprId,
        payload: (u32, u32),
        budget: &mut Budget,
    ) -> Result<ExprId, ExpressionError> {
        budget.charge_work(u64::from(payload.1) + 2)?;
        span(&self.bytes, payload.0, payload.1)?;
        let child = self.summary(wrapped, budget)?;
        let depth = child.depth().checked_add(1).ok_or(ResourceError::Counter)?;
        if depth > EXPRESSION_DEPTH {
            return Err(ResourceError::StructureDepth.into());
        }
        let slot = u32::try_from(self.nodes.len()).map_err(|_| ResourceError::Storage)?;
        let plan = self.plan_node::<false>(
            RawExpression {
                descriptor: Descriptor::new(
                    11,
                    BinderInfo::Default,
                    depth,
                    child.flags() | META,
                    [wrapped.0, payload.0, payload.1],
                ),
            },
            child.reads(),
            slot,
            budget,
        )?;
        self.publish_node::<false>(plan);
        Ok(ExprId(slot))
    }
}

/// `n` zero words from the allocator's zeroed path: large requests are fresh
/// zero pages, committed only when written. None when the allocation fails.
#[cfg(target_os = "linux")]
fn zeroed(n: usize) -> Option<Vec<u32>> {
    if n == 0 {
        return Some(Vec::new());
    }
    let layout = std::alloc::Layout::array::<u32>(n).ok()?;
    // SAFETY: the layout has a nonzero size.
    let ptr = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<u32>();
    if ptr.is_null() {
        return None;
    }
    // SAFETY: allocated by the global allocator with the layout of n u32s,
    // all initialized to zero; the Vec takes ownership of that allocation.
    Some(unsafe { Vec::from_raw_parts(ptr, n, n) })
}

fn mix(hash: u32, field: u32) -> u32 {
    hash.rotate_left(7)
        .wrapping_add(field)
        .wrapping_mul(0x85eb_ca6b)
}

fn new_span(start: usize, len: usize) -> Result<(u32, u32), ExpressionError> {
    let end = start
        .checked_add(len)
        .ok_or(ExpressionError::NumericRange)?;
    u32::try_from(end).map_err(|_| ExpressionError::NumericRange)?;
    Ok((
        u32::try_from(start).map_err(|_| ExpressionError::NumericRange)?,
        u32::try_from(len).map_err(|_| ExpressionError::NumericRange)?,
    ))
}

fn span<'a, T>(
    values: &'a crate::syntax::column::Column<'_, T>,
    start: u32,
    len: u32,
) -> Result<&'a [T], ResourceError> {
    let end = (start as usize)
        .checked_add(len as usize)
        .ok_or(ResourceError::Invariant)?;
    values
        .range(start as usize..end)
        .ok_or(ResourceError::Invariant)
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    ExprId => 4,
    StoredExpression => 16,
    Option<ExprId> => 8,
    (ExprId, ExprId) => 8,
    (NameId, ExprId, BinderInfo) => 12,
    (ExprId, bool) => 8,
    (ExprId, u32, bool) => 12,
}

impl Expressions {
    pub(crate) fn reserve_source(&mut self, b: &mut Budget) -> Option<()> {
        if self.renumber.is_some() {
            return None;
        }
        self.nodes.reserve_source(b)
    }
    pub(crate) fn freeze(&mut self, b: &mut Budget) -> Option<Self> {
        if self.renumber.is_some() || self.contradicted.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        Some(Self {
            nodes: self.nodes.freeze(b)?,
            extra_bases: self.extra_bases.freeze(b)?,
            extra_operands: self.extra_operands.freeze(b)?,
            level_lists: self.level_lists.freeze(b)?,
            lets: self.lets.freeze(b)?,
            bytes: self.bytes.freeze(b)?,
            first_byte_literal: self.first_byte_literal,
            ..Default::default()
        })
    }
    /// A watermark belongs to this origin. The last partial operand block
    /// keeps its original directory entry. New escape ordinals continue at
    /// the original side frontier, but the backing rows are private.
    pub(crate) fn repair_prefix(
        &self,
        mark: Watermark,
        b: &mut Budget,
    ) -> Result<Self, ResourceError> {
        if self.renumber.is_some() || self.contradicted() {
            return Err(ResourceError::Invariant);
        }
        let before = b.snapshot().live_capacity_bytes;
        let result = (|| {
            Ok(Self {
                nodes: self.nodes.repair_prefix(mark.nodes, b)?,
                extra_bases: self
                    .extra_bases
                    .repair_prefix(mark.nodes.div_ceil(OPERAND_BLOCK), b)?,
                extra_operands: self.extra_operands.repair_prefix(mark.extra_operands, b)?,
                level_lists: self.level_lists.repair_prefix(mark.level_lists, b)?,
                lets: self.lets.repair_prefix(mark.lets, b)?,
                bytes: self.bytes.repair_prefix(mark.bytes, b)?,
                first_byte_literal: self
                    .first_byte_literal
                    .filter(|&slot| (slot as usize) < mark.nodes),
                ..Default::default()
            })
        })();
        if result.is_err() {
            // Construction never changes the source. All partially built
            // private owners have dropped and only their charges remain.
            b.release(b.snapshot().live_capacity_bytes - before)?;
        }
        result
    }
    pub(crate) fn retire_repair(self, b: &mut Budget) -> Result<(), ResourceError> {
        self.nodes
            .retire_repair(b)
            .and(self.extra_bases.retire_repair(b))
            .and(self.extra_operands.retire_repair(b))
            .and(self.level_lists.retire_repair(b))
            .and(self.lets.retire_repair(b))
            .and(self.bytes.retire_repair(b))
    }
}

#[cfg(all(
    test,
    any(target_os = "linux", all(windows, target_pointer_width = "64"))
))]
mod repair_tests {
    use super::*;
    use crate::syntax::names::Names;

    #[test]
    fn isolated_repair_survives_compaction_across_a_partial_operand_block() {
        let mut b = Budget::new();
        let levels = Levels::new(&mut b).unwrap();
        let names = Names::new(&mut b).unwrap();
        let mut src = Expressions::default();
        src.reserve_source(&mut b).unwrap();
        let name = NameId::ANONYMOUS;
        let first = ExprKind::Constant(name, &[LevelId::ZERO; 17]);
        let old = src.append(first, &levels, &names, &mut b).unwrap();
        src.append(ExprKind::String(b"origin"), &levels, &names, &mut b)
            .unwrap();
        let mark = src.watermark();
        let future = src.append_hex_export(2, b"ff", &mut b).unwrap();
        let frozen = src.freeze(&mut b).unwrap();
        let baseline = b.snapshot().live_capacity_bytes;
        let mut repair = frozen.repair_prefix(mark, &mut b).unwrap();
        assert!(std::ptr::eq(&src.nodes[0], &repair.nodes[0]));
        assert!(repair.raw_get(future).is_err());
        assert!(src.has_byte_literal() && !repair.has_byte_literal());
        let text = ExprKind::String(b"private");
        let local = repair.append(text, &levels, &names, &mut b).unwrap();
        assert_eq!(local, future);
        assert!(!std::ptr::eq(&src.nodes[2], &repair.nodes[2]));
        for _ in 0..=OPERAND_BLOCK {
            repair.append(first, &levels, &names, &mut b).unwrap();
        }
        let escaped = ExprKind::Constant(name, &[LevelId::ZERO; 21]);
        let new = repair.append(escaped, &levels, &names, &mut b).unwrap();
        let mut root = repair
            .append(
                ExprKind::Let(name, old, local, new, false),
                &levels,
                &names,
                &mut b,
            )
            .unwrap();
        repair
            .compact_suffix(mark.nodes, |visit| visit(&mut root), &mut b)
            .unwrap();
        repair.visit_levels(mark, &mut |id| id).unwrap();
        assert_eq!(repair.len(), mark.nodes + 3);
        let ExprKind::Let(_, ty, value, body, _) = repair
            .raw_get(root)
            .unwrap()
            .kind(&repair, &levels, &mut b)
            .unwrap()
        else {
            panic!()
        };
        for (id, expected) in [(ty, first), (value, text), (body, escaped)] {
            assert_eq!(
                repair
                    .raw_get(id)
                    .unwrap()
                    .kind(&repair, &levels, &mut b)
                    .unwrap(),
                expected
            );
        }
        repair.discard_since(mark, &mut b).unwrap();
        assert_eq!(repair.len(), mark.nodes);
        assert_eq!(
            src.raw_get(future)
                .unwrap()
                .kind(&src, &levels, &mut b)
                .unwrap(),
            ExprKind::ByteArray(&[255])
        );
        repair.retire_repair(&mut b).unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, baseline);
    }

    #[test]
    fn unsuccessful_repair_owner_construction_releases_all_prior_charges() {
        let mut b = Budget::new();
        let mut src = Expressions::default();
        src.reserve_source(&mut b).unwrap();
        src.append_hex_export(0, b"00", &mut b).unwrap();
        let mark = src.watermark();
        let frozen = src.freeze(&mut b).unwrap();
        let before = b.snapshot().live_capacity_bytes;
        assert!(
            frozen
                .repair_prefix(Watermark { bytes: 2, ..mark }, &mut b)
                .is_err()
        );
        assert_eq!(b.snapshot().live_capacity_bytes, before);
        let private = src.repair_prefix(mark, &mut b).unwrap();
        assert!(private.has_byte_literal());
        private.retire_repair(&mut b).unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, before);
        drop(frozen);
        assert_eq!(src.len(), 1);
    }
}

#[cfg(test)]
mod neutral_shape_tests {
    use super::*;

    fn node(header: u32) -> StoredExpression {
        StoredExpression {
            header,
            fields: [0; 2],
            loose: 0,
        }
    }

    #[test]
    fn every_legal_depth_keeps_the_original_range_transition() {
        for depth in 0..=EXPRESSION_DEPTH {
            for flags in [0, PARAM, FREE, META, FREE | META] {
                let tag = if depth == 0 { 0 } else { 3 };
                let d = Descriptor::new(tag, BinderInfo::Default, depth, flags, [0, 0, 0]);
                for reads in [BoundReads::Mask(1 << 31), BoundReads::Range(65)] {
                    let stored = StoredExpression::encode(d, reads, 0, false);
                    let view = Expression {
                        stored: &stored,
                        id: ExprId(0),
                    };
                    assert_eq!(view.depth(), depth);
                    assert_eq!(view.loose_range(), reads.range());
                    let masked = depth < RANGE_ONLY_DEPTH && matches!(reads, BoundReads::Mask(_));
                    assert_eq!(view.binding_mask(), masked.then_some(1 << 31));
                    assert_eq!(
                        view.plain_binding_mask(),
                        (masked && flags & (FREE | META) == 0).then_some(1 << 31)
                    );
                }
            }
        }
    }
    #[test]
    fn stored_depth_and_escape_are_independent_at_the_range_boundary() {
        for depth in [1, RANGE_ONLY_DEPTH - 1, RANGE_ONLY_DEPTH, EXPRESSION_DEPTH] {
            let d = Descriptor::new(
                5,
                BinderInfo::InstanceImplicit,
                depth,
                FLAGS_MASK,
                [1, 2, 3],
            );
            for escape in [false, true] {
                let stored = StoredExpression::encode(d, BoundReads::Range(33), 15, escape);
                let view = Expression {
                    stored: &stored,
                    id: ExprId(0),
                };
                assert_eq!(stored.depth(), depth);
                let previous = node((stored.stored_depth() << DEPTH_SHIFT) - 1);
                assert_eq!(stored.max_stored_depth(previous), stored.stored_depth());
                assert_eq!(previous.max_stored_depth(stored), stored.stored_depth());
                assert_eq!(view.tag(), 5);
                assert_eq!(view.binder(), BinderInfo::InstanceImplicit);
                assert_eq!(view.flags(), FLAGS_MASK);
                assert_eq!(view.loose_range(), 33);
                assert_eq!(stored.header & STORED_ESCAPE != 0, escape);
                assert_eq!(stored.header & STORED_ORDINAL_MASK, STORED_ORDINAL_MASK);
            }
        }
    }

    #[test]
    fn loose_presence_agrees_with_both_range_encodings() {
        for depth in [0, RANGE_ONLY_DEPTH - 1, RANGE_ONLY_DEPTH, WIDE_DEPTH_OFFSET] {
            for loose in [0, 1, 31, 32, 33, 1 << 31, u32::MAX] {
                let mut stored = node(depth << DEPTH_SHIFT);
                stored.loose = loose;
                let row = Expression {
                    stored: &stored,
                    id: ExprId(0),
                };
                assert_eq!(row.has_loose_bvars(), row.loose_range() != 0);
            }
        }
    }

    #[test]
    fn neutral_operand_uses_only_the_packed_tag_ordinal_and_escape() {
        for index in 0..=StoredExpression::NEUTRAL_MASK {
            for extra in [0, !(STORED_BITS | TAG_MASK)] {
                let header = index | extra;
                for argument in [false, true] {
                    assert_eq!(
                        u32::from(node(header).neutral_operand(argument)),
                        StoredExpression::neutral_code(header, argument)
                    );
                }
            }
        }
    }

    #[test]
    fn adding_parents_preserves_the_logical_application() {
        use crate::syntax::names::Names;
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let levels = Levels::new(&mut b).unwrap();
        let mut store = Expressions::default();
        let x = store
            .append(ExprKind::Bound(1), &levels, &names, &mut b)
            .unwrap();
        let child = store.append_application(x, x, &mut b).unwrap();
        let descriptor = |s: &Expressions, b: &mut Budget| {
            let d = s.get(child, b).unwrap().raw_descriptor(s).unwrap();
            (d.header, d.fields)
        };
        let original = descriptor(&store, &mut b);
        store.append_application(x, child, &mut b).unwrap();
        assert_eq!(descriptor(&store, &mut b), original);
        store.append_application(child, x, &mut b).unwrap();
        assert_eq!(descriptor(&store, &mut b), original);
    }

    #[test]
    fn application_span_repeats_the_escape_base_across_blocks() {
        use crate::syntax::names::Names;
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let levels = Levels::new(&mut b).unwrap();
        let mut store = Expressions::default();
        let x = store
            .append(ExprKind::Bound(0), &levels, &names, &mut b)
            .unwrap();
        for _ in 1..=OPERAND_BLOCK {
            store.append_application(x, x, &mut b).unwrap();
        }
        // A far binder body consumes a third operand before the app span.
        let binder = ExprKind::Lambda(NameId::ANONYMOUS, x, x, BinderInfo::Default);
        store.append(binder, &levels, &names, &mut b).unwrap();
        assert_eq!(store.extra_operands.len(), 1);
        nodes::grow(&mut b, &mut store.nodes, 4 * OPERAND_BLOCK).unwrap();
        store.extra_bases.grow(&mut b, 4).unwrap();
        let start = store.len() as u32;
        let next = store
            .append_resident_syntax(start, &mut b, |span| {
                for i in start..51 {
                    assert!(span.append(i, i - 1, 0));
                }
                assert!(!span.append(51, 51, 0));
            })
            .unwrap();
        assert_eq!(next, 51);
        assert_eq!(store.extra_bases.range(0..4).unwrap(), [0, 0, 1, 1]);
        let id = store.append(binder, &levels, &names, &mut b).unwrap();
        assert_eq!(
            store
                .raw_get(id)
                .unwrap()
                .raw_descriptor(&store)
                .unwrap()
                .fields[2],
            x.slot()
        );
        assert_eq!(store.extra_operands.len(), 2);
    }

    #[test]
    fn wide_applications_bound_reads_without_changing_the_raw_row() {
        use crate::syntax::names::Names;
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let levels = Levels::new(&mut b).unwrap();
        let mut store = Expressions::default();
        let mut var = |index| {
            store
                .append(ExprKind::Bound(index), &levels, &names, &mut b)
                .unwrap()
        };
        let (inner, short, far, last, huge) =
            (var(0), var(2), var(32), var(65534), var(u32::MAX - 1));
        let same = store.append_application(far, far, &mut b).unwrap();
        let mut pair = |x, y, range, interval| {
            let id = store.append_application(x, y, &mut b).unwrap();
            let row = store.get(id, &mut b).unwrap();
            assert_eq!(row.wide_interval(), interval);
            assert_eq!(row.loose_range(), range);
            assert_eq!(row.plain_binding_mask(), None);
            let raw = row.raw_descriptor(&store).unwrap();
            assert_eq!(raw.header & (3 << BINDER_SHIFT), 0);
            assert_eq!(raw.fields, [x.slot(), y.slot(), 0]);
            id
        };
        let spread = pair(same, short, 33, Some((2, 33)));
        pair(spread, inner, 33, None);
        pair(last, spread, 65535, Some((2, 65535)));
        pair(huge, spread, u32::MAX, None);
        pair(same, far, 33, Some((32, 33)));
    }

    #[test]
    fn wide_application_spans_match_scalar_rows_and_stop_before_overflow() {
        use crate::syntax::names::Names;
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let levels = Levels::new(&mut b).unwrap();
        let mut store = Expressions::default();
        let mut var = |i| {
            store
                .append(ExprKind::Bound(i), &levels, &names, &mut b)
                .unwrap()
        };
        let (a, z, wide, far) = (var(0), var(31), var(32), var(65535));
        nodes::grow(&mut b, &mut store.nodes, 2 * OPERAND_BLOCK).unwrap();
        store.extra_bases.grow(&mut b, 2).unwrap();
        // Compare a packed interval, its extension, loss of its lower
        // bound, and a range too large to pack.
        let mut pair = |x: ExprId, y: ExprId| {
            let i = store.len() as u32;
            let end = store
                .append_resident_syntax(i, &mut b, |span| {
                    assert!(span.append(i, x.slot(), y.slot()));
                })
                .unwrap();
            assert_eq!(end, i + 1);
            let j = store.append_application(x, y, &mut b).unwrap();
            let (r, s) = (store.nodes[i as usize], store.nodes[j.slot() as usize]);
            assert_eq!((r.header, r.fields, r.loose), (s.header, s.fields, s.loose));
            ExprId(i)
        };
        let first = pair(z, wide);
        let next = pair(wide, first);
        pair(a, next);
        pair(next, far);

        // A shallow wide child has a larger stored code than a very deep
        // child. The actual depth limit still applies to the latter.
        let mut f = a;
        for _ in 1..EXPRESSION_DEPTH - 1 {
            f = store.append_application(f, z, &mut b).unwrap();
        }
        let i = store.len();
        nodes::grow(&mut b, &mut store.nodes, i + 3).unwrap();
        store
            .extra_bases
            .grow(&mut b, (i + 3).div_ceil(OPERAND_BLOCK))
            .unwrap();
        let start = i as u32;
        let end = store
            .append_resident_syntax(start, &mut b, |span| {
                assert!(span.append(start, f.slot(), z.slot()));
                assert!(span.append(start + 1, start, next.slot()));
                assert!(!span.append(start + 2, start + 1, next.slot()));
            })
            .unwrap();
        assert_eq!(end, start + 2);
        assert_eq!(store.nodes[i].depth(), EXPRESSION_DEPTH - 1);
        assert_eq!(store.nodes[i + 1].depth(), EXPRESSION_DEPTH);
        assert_eq!(
            store.append_application(ExprId(end - 1), next, &mut b),
            Err(ResourceError::StructureDepth.into())
        );
        assert_eq!(store.len(), i + 2);
    }

    #[test]
    fn application_masks_stop_at_range_and_depth_boundaries() {
        use crate::syntax::names::Names;
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let levels = Levels::new(&mut b).unwrap();
        let mut store = Expressions::default();
        let mut var = |i| {
            store
                .append(ExprKind::Bound(i), &levels, &names, &mut b)
                .unwrap()
        };
        let (a, z, wide) = (var(0), var(31), var(32));
        // Cross directory and capacity boundaries with both depth encodings.
        let mut f = a;
        for _ in 0..2 * OPERAND_BLOCK {
            f = store.append_application(f, z, &mut b).unwrap();
            let row = store.get(f, &mut b).unwrap();
            assert_eq!(row.plain_binding_mask(), Some(1 | 1 << 31));
            let app = store.append_application(f, wide, &mut b).unwrap();
            let row = store.get(app, &mut b).unwrap();
            assert_eq!(row.plain_binding_mask(), None);
            assert_eq!(row.loose_range(), 33);
            assert_eq!(row.application_operands(&mut b), Some((f, wide)));
        }
        let mut f = a;
        for depth in 1..=EXPRESSION_DEPTH {
            f = store.append_application(f, z, &mut b).unwrap();
            if depth >= RANGE_ONLY_DEPTH - 1 {
                let row = store.get(f, &mut b).unwrap();
                assert_eq!(row.depth(), depth);
                assert_eq!(row.loose_range(), 32);
                assert_eq!(
                    row.plain_binding_mask(),
                    (depth < RANGE_ONLY_DEPTH).then_some(1 | 1 << 31)
                );
            }
        }
        let len = store.len();
        assert_eq!(
            store.append_application(f, z, &mut b),
            Err(ResourceError::StructureDepth.into())
        );
        assert_eq!(store.len(), len);
    }

    #[test]
    fn neutral_prefix_stops_at_a_lazy_argument() {
        let constant = node(6);
        // Once a child overflows the cost field it must stay suspended,
        // even when an enclosing application has room for the child itself.
        let full = node(3 | STORED_ORDINAL_MASK);
        let lazy = node(3 | full.neutral_application_bits(constant));
        assert_eq!(lazy.header, 3);
        for arg in [lazy, node(4), node(5)] {
            assert_eq!(
                constant.neutral_application_bits(arg),
                2 << STORED_ORDINAL_SHIFT
            );
            assert_eq!(arg.neutral_application_bits(constant), 0);
            assert_eq!(
                node(0).neutral_application_bits(arg),
                STORED_ESCAPE | (2 << STORED_ORDINAL_SHIFT)
            );
            assert_eq!(full.neutral_application_bits(arg), 0);
        }
    }

    #[test]
    fn summed_neutral_costs_match_separate_child_flags() {
        type Row = StoredExpression;
        for i in 0..=Row::NEUTRAL_MASK {
            let x = node(i);
            let f = Row::neutral_code(x.header, false);
            for j in 0..=Row::NEUTRAL_MASK {
                let y = node(j);
                let a = Row::neutral_code(y.header, true);
                let cost = 1 + (f & Row::MAX_NEUTRAL_COST) + (a & Row::MAX_NEUTRAL_COST);
                let expected = if f == Row::UNKNOWN_HEAD
                    || a == Row::UNKNOWN_HEAD
                    || cost > Row::MAX_NEUTRAL_COST
                {
                    0
                } else {
                    (cost << STORED_ORDINAL_SHIFT)
                        | if (f | a) & Row::BOUND_HEAD != 0 {
                            STORED_ESCAPE
                        } else {
                            0
                        }
                };
                assert_eq!(x.neutral_application_bits(y), expected);
            }
        }
    }

    #[test]
    fn neutral_applications_count_shared_children_and_bound_heads() {
        let constant = node(6);
        let bound = node(0);
        let lambda = node(4);
        assert_eq!(
            constant.neutral_application_bits(bound),
            1 << STORED_ORDINAL_SHIFT
        );
        assert_eq!(
            bound.neutral_application_bits(constant),
            STORED_ESCAPE | (1 << STORED_ORDINAL_SHIFT)
        );
        assert_eq!(lambda.neutral_application_bits(constant), 0);
        let mut shared = constant;
        for cost in [1, 3, 7, 15] {
            let bits = shared.neutral_application_bits(shared);
            assert_eq!(bits, cost << STORED_ORDINAL_SHIFT);
            shared = node(3 | bits);
        }
        assert_eq!(shared.neutral_application_bits(shared), 0);
        let unknown_constant = node(6 | STORED_ESCAPE);
        assert_eq!(unknown_constant.neutral_application_bits(bound), 0);
    }
}
