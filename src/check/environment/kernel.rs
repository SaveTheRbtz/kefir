//! Positive-only value kernel, with bounded retention.
//!
//! A completed check establishes that the declaration’s type is a sort
//! (a proposition for theorems) and its value has that type. A miss or
//! yield settles nothing. The caller still owns the original declaration.
//! Only the independent checker can reject. Mandatory budget errors stay
//! terminal.
//!
//! Scope: exact graph/source/environment/universe identities in one attempt,
//! or the same State's completed retained graph. Borrowed views
//! and failed/speculative receipts never cross attempts. Formation, checked
//! contexts and quotient retries cannot reuse retained facts. Original syntax
//! is immutable; copied generated levels replay exact slots only at a matching
//! source frontier. No generated expression syntax is published.
//! Value identity implies equal denotation: values are immutable apart from a
//! thunk's redirection to its own value. Simultaneously open binders have
//! distinct local IDs. In ordinary shallow scopes, a type's successive
//! binders receive successive ranks. In other scopes they use absolute
//! depths in a separate key range. Universe substitution creates nodes in the
//! session's level store, which the enclosing declaration session rolls back.
use super::constant_use::{ConstantUse, UseError};
use super::frozen::ScopedRequest;
use super::{
    Environment, Formation, NullaryRule, QuotientRole, SignatureKind, StoredKind, TypeSource,
};
use crate::check::environment::normalization::{Mode, Scope};
use crate::check::natural::Operation;
use crate::decode::primitive_decode::declarations::{Hint, Kind, Request, Safety};
use crate::resource::{Budget, ResourceError};
use crate::syntax::expressions::{ExprId, ExprKind, Expression, Expressions};
use crate::syntax::hash::{FastHasher, GraphHasher};
use crate::syntax::levels::{
    LevelId, LevelKind, LevelNames, LevelZero, Levels, NameId, UniverseComparison,
};
use crate::syntax::local_context::LocalContext;
use crate::syntax::names::Names;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;
use std::num::NonZeroU32;

mod constants;
#[cfg(feature = "introspection")]
mod markers;
#[cfg(feature = "introspection")]
pub(super) use markers::repair_span;
mod parallel;
pub(super) use parallel::check_parts;
mod dag;
mod declaration_witness;
mod defeq;
mod derived;
mod eval;
mod infer;
mod levels;
mod natural;
mod node_index;
use node_index::{NodeIndex, Probe};
mod reduce;
mod spines;
use spines::Spines;
mod table;
mod values;
pub(super) use declaration_witness::{
    Witness, different as different_theorem, different_open as different_open_proposition,
    witness_probe_fits,
};
pub(super) mod negative;
mod read_key_cache;
mod read_large;
mod retention;
mod source_judgments;
pub(super) use retention::{Retention, select_cleanup};
use source_judgments::SourceJudgments;
mod scratch;
use natural::*;
use scratch::Scratch;
use table::*;

type Map<K, V> = HashMap<K, V, BuildHasherDefault<GraphHasher>>;
type ValueKey = (u32, u32, u32, u32, u32);

/// A bounded, lossy direct-mapped cache. Every use is an optimisation: a
/// miss or an overwritten entry only loses sharing, never a conclusion, so a
/// table never rehashes beyond its cap and its memory stays bounded.
///
/// A cold table starts at `LOSSY_START`; a restored table keeps its
/// charged logical size and scoped entries. It doubles under load; only that size decides placement, growth and
/// charges, so behaviour never depends on capacity kept from an earlier
/// attempt. Physical slots are reused when they exist.
struct Lossy<K: LossyKey, V> {
    slots: Vec<Option<(K::Stamp, V)>>,
    /// Logical size: zero (nothing inserted yet) or a power of two.
    size: usize,
    used: usize,
    lookups: u64,
    hits: u64,
    off: bool,
    /// Entries from earlier generations are vacant: O(1) reset.
    // Zero belongs exclusively to Option::None; live epochs are nonzero.
    generation: NonZeroU32,
}
const LOSSY_START: usize = 1 << 4;
/// Bytes of one store kept for reuse between attempts (uncharged).
const RETAIN: usize = 1 << 18;
/// Lossy tables stop doubling at this many slots; a full table evicts.
const LOSSY_CAP: usize = 1 << 19;
/// From this logical size the exact memo doubles at three-quarter load
/// instead of half load.
const MEMO_DENSE: usize = 1 << 21;
/// Loose ranges one and two already have exact binding keys. Wider read
/// plans cover at most four 64-bit words (read_wide).
const MAX_EVAL_READ_RANGE: u32 = 256;
const EVAL_READ_MIN_STEPS: u64 = 4096;
trait Resettable {
    fn reset_table(&mut self);
}
impl<K: LossyKey, V: Copy> Resettable for Lossy<K, V>
where
    Option<(K::Stamp, V)>: crate::resource::charged::Charged,
{
    fn reset_table(&mut self) {
        self.reset();
    }
}
/// Lossy table hashes select a bucket. A hit still compares the entire key.
trait LossyKey: Copy + Eq {
    // Indexes that recheck the graph insert only after a verified miss.
    // Two different graph keys can have identical stored fingerprints.
    #[cfg(feature = "cache-stats")]
    const VERIFY_CANDIDATE: bool = false;
    type Stamp: Stamp<Self>;
    #[cfg(feature = "cache-stats")]
    fn cache<V>() -> crate::cache_stats::Cache;
    fn mix(&self) -> u64;
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct SequenceKey(u32);
// The top three bits fix the length, the lowest 21 are the fingerprint.
// Every bit that can address a bucket survives, including during growth.
const SEQUENCE_BITS: u32 = u32::BITS - 3 - u8::BITS;
const SEQUENCE_HASH: u32 = (1 << SEQUENCE_BITS) - 1;
const _: () = assert!(LOSSY_CAP <= 1 << SEQUENCE_BITS);
/// The open-addressed directory holds a high hash fragment above the
/// low bits that index dense immutable keys. The fill threshold leaves
/// at least one index unused, so NONE can never identify a published
/// entry. A hit requires either the full stored key or the same source,
/// instance and exact values at every binding that source reads.
#[derive(Default)]
struct Exact {
    slots: Vec<u32>,
    entries: MemoRows,
    leaves: LeafTable,
}
/// Sorts and constants have no bound arguments. Their keys fit beside
/// their values in a single array. NONE in the value field means empty.
#[derive(Default)]
struct LeafTable {
    rows: Vec<((u32, u32), u32)>,
    len: usize,
}
/// Evaluation memo key: expression slot, level instance, read-key tag and
/// two read-key words.
type MemoKey = (u32, u32, u32, u32, u32);
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct MemoSlot {
    key: [u32; 4],
    val: u32,
}
/// The first full dense table keeps its rows when the directory doubles.
/// Each part owns a contiguous range of insertion IDs.
#[derive(Default)]
struct MemoRows {
    first: Vec<MemoSlot>,
    overflow: Vec<MemoSlot>,
}
/// A source hit always names a published value. A miss owns its
/// encoded key until the caller can publish the completed evaluation.
/// Unrepresentable keys bypass sharing.
enum MemoProbe {
    Hit(u32),
    Miss(Option<MemoVacancy>),
}
struct MemoVacancy {
    size: usize,
    index: usize,
    key: [u32; 4],
}
/// Level instances below this bound leave two bits for the read-key tag.
const MEMO_LEVEL_INSTANCES: u32 = 1 << 30;

const NONE: u32 = u32::MAX;
/// Stack capacity, not a semantic arity bound. Wider instances must not
/// introduce uncharged list copies or buffers spanning recursive inference.
const LEVEL_ARGS: usize = 16;
/// Optional attempt limits: exceeding either ends this attempt only.
const MAX_DEPTH: u32 = 400_000;
/// Stack reserved for the checking thread (`Run::check`).
#[cfg(not(target_family = "wasm"))]
pub(crate) const CHECK_STACK: usize = 2 << 30;
/// wasm32: the linear-memory stack, passed to the linker by `build.rs`.
#[cfg(target_family = "wasm")]
pub(crate) const CHECK_STACK: usize = crate::resource::wasm_layout::STACK_BYTES as usize;
/// Stack the kernel may use below its thread's base before an attempt ends:
/// the reservation less a margin for the frames between checks.
const STACK_BUDGET: usize = CHECK_STACK - (64 << 20);
/// A frozen worker gives a long declaration back to the whole team after
/// one window. A serial declaration or a part can earn another window by
/// completing new checked inferences. The mandatory work limit always holds.
pub(super) const MAX_STEPS: u64 = 1 << 28;
/// Work is charged to the mandatory budget in blocks of this many steps.
const CHARGE_BLOCK: u64 = 4096;
/// Step allowance for trying a shared head's arguments before unfolding it.
const ARGS_BUDGET: u64 = 1 << 14;
/// Maximum number of ordered scheduling facts in one declaration attempt.
const MAX_FAILED_ARGUMENT_PROBES: usize = 1 << 17;
/// Allowance for reducing a let-bound operand to a literal before `lazy_delta`
/// folds it. A value that needs more is left to delta unfolding,
/// as Lean leaves a let-bound free variable unfolded there.
const LET_FOLD_BUDGET: u64 = 1 << 14;
/// Step allowance for one support walk while computing an absent mask.
const MASK_BUDGET: u64 = 256;
/// Spines of at most this many arguments are compared from stack arrays.
const SMALL_SPINE: usize = 8;
/// Lookups before a lossy table may switch itself off for a low hit rate.
const LOSSY_REVIEW: u64 = 1 << 14;
/// Syntax probes must not rescan long suffixes before ordinary conversion.
const SYN_BUDGET: u64 = 64;
/// Amortize optional context analysis only after an attempt has done real work.
const ALPHA_MIN_STEPS: u64 = 4096;
/// Short staged formation checks often visit a wide telescope only once.
const FORMATION_CONTEXT_KEY_MIN_STEPS: u64 = 1 << 20;

#[derive(Clone, Copy, Debug)]
pub(crate) enum KErr {
    /// A completed contradiction in a fresh 3.2 theorem-body witness.
    /// Outside that isolated judgment it conveys no decision.
    Refuted,
    Unsupported,
    /// A different part closed without validating a required premise.
    FailedPremise,
    /// Exhaustion detected at an existing global step guard.
    StepLimit,
    LiteralArithmetic,
    /// A bounded optional sub-attempt ran out of its step allowance.
    Abort,
    Resource(ResourceError),
}
impl From<ResourceError> for KErr {
    fn from(e: ResourceError) -> Self {
        Self::Resource(e)
    }
}
impl From<UseError> for KErr {
    fn from(e: UseError) -> Self {
        match e {
            UseError::Resource(e) => Self::Resource(e),
            UseError::LiteralArithmetic => Self::LiteralArithmetic,
            _ => Self::Unsupported,
        }
    }
}
type R<T> = Result<T, KErr>;
#[cfg_attr(feature = "introspection", track_caller)]
fn no<T>() -> R<T> {
    #[cfg(feature = "introspection")]
    {
        let here = std::panic::Location::caller();
        probe::SITE.with(|c| c.set(Some(here)));
    }
    Err(KErr::Unsupported)
}

/// Attribute exhaustion to its detection site. The coarse guard preserves its
/// old `no` attribution; manual guards now report their own site instead of stale state.
#[cfg_attr(feature = "introspection", track_caller)]
fn step_limit<T>() -> R<T> {
    #[cfg(feature = "introspection")]
    {
        let here = std::panic::Location::caller();
        probe::SITE.with(|c| c.set(Some(here)));
    }
    Err(KErr::StepLimit)
}

/// Attempt diagnostics (introspection builds only, `KEFIR_KERNEL_TRACE`).
/// Everything here only reads counters the kernel already keeps: it forces no
/// value, renders no name and charges nothing, so it cannot change a step
/// count, budget charge or outcome.
#[cfg(feature = "introspection")]
mod probe {
    use std::cell::Cell;
    use std::panic::Location;
    thread_local! {
        /// The most recent incomplete-route site in this attempt. Caught
        /// sub-attempts can leave a stale site when the escaping error did
        /// not come from `no()` (e.g. a converted use error).
        pub(super) static SITE: Cell<Option<&'static Location<'static>>> =
            const { Cell::new(None) };
        static ATTEMPT: Cell<u64> = const { Cell::new(0) };
        // Fixed aggregates only. Abandoned spans overlap when probes nest;
        // root spans are separately reported, never summed as exclusive work.
        static RECURSOR: Cell<[u64; 6]> = const { Cell::new([0; 6]) };
        static RECURSOR_DEPTH: Cell<u32> = const { Cell::new(0) };
    }
    pub(super) fn recursor_begin() -> bool {
        RECURSOR.with(|c| {
            let mut counts = c.get();
            counts[0] = counts[0].saturating_add(1);
            c.set(counts);
        });
        RECURSOR_DEPTH.with(|c| {
            let old = c.get();
            c.set(old.saturating_add(1));
            old == 0
        })
    }
    pub(super) fn recursor_end(result: &super::R<bool>, steps: u64, root: bool) {
        RECURSOR_DEPTH.with(|c| c.set(c.get().saturating_sub(1)));
        RECURSOR.with(|c| {
            let mut counts = c.get();
            let slot = match result {
                Ok(true) => 1,
                Ok(false) => {
                    counts[3] = counts[3].saturating_add(steps);
                    if root {
                        counts[4] = counts[4].saturating_add(steps);
                    }
                    2
                }
                Err(_) => 5,
            };
            counts[slot] = counts[slot].saturating_add(1);
            c.set(counts);
        });
    }
    pub(super) fn report(
        name: u32,
        result: &super::R<()>,
        steps: u64,
        tables: [(&str, u64, u64, bool); 3],
    ) {
        let site = SITE.with(|c| c.take());
        let recursor = RECURSOR.with(|c| c.replace([0; 6]));
        let n = ATTEMPT.with(|c| {
            c.set(c.get() + 1);
            c.get()
        });
        if std::env::var_os("KEFIR_KERNEL_TRACE").is_none() {
            return;
        }
        let at = site.map_or(0, |l| l.line());
        let ok = result.is_ok();
        let error = result.as_ref().err();
        eprintln!(
            "KERNEL attempt={n} name={name} ok={ok} steps={steps} error={error:?} fallback_line={at}"
        );
        for (t, lookups, hits, off) in tables {
            eprintln!("KERNEL   table={t} lookups={lookups} hits={hits} off={off}");
        }
        let [
            admissions,
            positive,
            abandoned,
            abandoned_steps,
            root_abandoned_steps,
            terminal,
        ] = recursor;
        eprintln!(
            "KERNEL   recursor admissions={admissions} positive={positive} abandoned={abandoned} abandoned_steps_inclusive={abandoned_steps} root_abandoned_steps={root_abandoned_steps} terminal={terminal}"
        );
    }
}

type AlphaKey = (u32, u32, u32, [u32; 8], [u32; 8]);

/// A syntax body evaluated in an environment under a level instance.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Clo {
    dom: ExprId,
    body: ExprId,
    env: u32,
    li: u32,
}

// A graph value and its cached results share one lifetime. Grow, move
// and clear a single vector. The index operator exposes only the term
// because cached reductions never participate in the term's identity.
#[derive(Default)]
struct Values {
    rows: Vec<ValueRow>,
}
struct ValueRow {
    value: Val,
    meta: Meta,
}
impl Values {
    #[inline(always)]
    fn len(&self) -> usize {
        self.rows.len()
    }
    #[inline(always)]
    fn get(&self, i: usize) -> Option<&Val> {
        self.rows.get(i).map(|row| &row.value)
    }
}
impl std::ops::Index<usize> for Values {
    type Output = Val;
    #[inline(always)]
    fn index(&self, i: usize) -> &Val {
        &self.rows[i].value
    }
}
impl std::ops::IndexMut<usize> for Values {
    #[inline(always)]
    fn index_mut(&mut self, i: usize) -> &mut Val {
        &mut self.rows[i].value
    }
}

/// Per-value caches for weak head normal form and its delta-free form.
#[derive(Clone, Copy)]
struct Meta {
    head_or_peer: u32,
    wide: [u32; EXTRA_CORE],
}
// A narrow row needs two status bits and an empty sentinel above
// every possible head. Wider profiles keep a separate full-width ID.
const fn core_words(live_bytes: u64) -> usize {
    let narrow = crate::resource::charged::bytes::<Val>() as u64 + 4;
    (live_bytes.div_ceil(narrow) >= 1 << 30) as usize
}
const EXTRA_CORE: usize = core_words(crate::resource::profile::MANAGED_LIVE_BYTES);
const META_BYTES: usize = 4 * (1 + EXTRA_CORE);
const _: () = assert!(EnvNode::UNTYPED <= Meta::MASK);

#[test]
fn core_layout_reserves_the_vacant_head_at_the_exact_boundary() {
    let last = ((1u64 << 30) - 1) * (crate::resource::charged::bytes::<Val>() as u64 + 4);
    assert_eq!(core_words(last), 0);
    assert_eq!(core_words(last + 1), 1);
    assert_eq!(core_words(24 << 30), 1);
    assert_eq!(core_words(16 << 30), 0);
    assert_eq!(core_words(96 << 30), 1);
    assert_eq!(Meta::EMPTY.head(), NONE);
    let mut m = Meta::EMPTY;
    m.publish_head(EnvNode::UNTYPED - 1);
    assert_eq!(m.head(), EnvNode::UNTYPED - 1);
}

// Issued IDs are ordered within one value graph. For a confirmed pair
// use the newer endpoint as the owner and store the older ID verbatim.
// An edge only proves this pair, never an equality through a common peer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PairState {
    Confirmed,
    Fresh,
    Spill,
}

impl Meta {
    // Each value charges Val and Meta, hence its ID is below UNTYPED.
    // Below MASK, a peer p occupies MASK - 2 * (p + 1), one less
    // after a collision. MASK and MASK - 1 remain vacant, respectively
    // without and with a previous spill. Reserve the collision bit at
    // the last peer too. Out-of-range peers always probe the pair table.
    const EMPTY: Self = Self {
        head_or_peer: NONE,
        wide: [NONE; EXTRA_CORE],
    };
    // Both status bits start set. Clear one on successful completion.
    // A self result needs no payload. A different result lives in Val.
    const SELF_CORE: u32 = 1 << 30;
    const OTHER_CORE: u32 = 1 << 31;
    const MASK: u32 = if EXTRA_CORE == 0 { (1 << 30) - 1 } else { NONE };
    const PEER_END: u32 = Self::MASK
        .saturating_sub(EnvNode::UNTYPED)
        .saturating_sub(1)
        / 2;
    #[inline(always)]
    fn moved(self) -> bool {
        EXTRA_CORE == 0 && self.head_or_peer & Self::OTHER_CORE == 0
    }

    #[inline(always)]
    fn head(self) -> u32 {
        let low = self.head_or_peer & Self::MASK;
        if low < EnvNode::UNTYPED { low } else { NONE }
    }

    // A genuine normal form always wins. A replaced witness may be
    // recomputed, just like one evicted from the pair table. The word
    // can never become vacant again in the lifetime of this graph.
    #[inline(always)]
    fn publish_head(&mut self, result: u32) {
        debug_assert!(result < EnvNode::UNTYPED);
        #[cfg(feature = "cache-stats")]
        if self.head_or_peer & Self::MASK >= EnvNode::UNTYPED
            && self.head_or_peer & Self::MASK < Self::MASK - 1
        {
            crate::cache_stats::Cache::DirectEqual.evict();
        }
        self.head_or_peer = result | (self.head_or_peer & !Self::MASK);
    }

    #[inline(always)]
    fn pair(self, older: u32) -> PairState {
        let word = self.head_or_peer & Self::MASK;
        if older < Self::PEER_END && word >= EnvNode::UNTYPED {
            if (Self::MASK ^ word) >> 1 == older + 1 {
                return PairState::Confirmed;
            }
            if word & 1 != 0 {
                return PairState::Fresh;
            }
        }
        PairState::Spill
    }

    // Mark overflow before inserting into the pair table. A failed
    // insert can leave the owner pessimistic, never optimistic.
    #[inline(always)]
    fn delayed_spill(&mut self, older: u32) {
        if older < Self::PEER_END && self.head_or_peer & Self::MASK >= EnvNode::UNTYPED {
            // Collision bit follows this owner through any later
            // publication. An unrepresentable peer always probes.
            self.head_or_peer &= !1;
        }
    }

    #[inline(always)]
    fn record_pair(&mut self, older: u32) -> bool {
        let word = self.head_or_peer & Self::MASK;
        if older < Self::PEER_END && word >= EnvNode::UNTYPED {
            if word >= Self::MASK - 1 {
                // Retain the possible delayed spill in bit zero.
                self.head_or_peer -= (older + 1) << 1;
                return true;
            }
            if (Self::MASK ^ word) >> 1 == older + 1 {
                return true;
            }
            self.head_or_peer &= !1;
        }
        false
    }
}

#[test]
fn a_comparison_has_one_direct_peer_and_no_transitive_authority() {
    if Meta::PEER_END < 3 {
        return;
    }
    let mut m = Meta::EMPTY;
    assert!(m.pair(0) == PairState::Fresh);
    assert!(m.record_pair(0));
    assert!(m.pair(0) == PairState::Confirmed);
    assert!(m.pair(1) == PairState::Fresh);
    assert_eq!(m.head(), NONE);
    assert!(!m.record_pair(1));
    assert!(m.pair(1) == PairState::Spill);
    assert!(m.pair(0) == PairState::Confirmed);
    assert!(m.record_pair(0));
    assert!(m.pair(2) == PairState::Spill);
    let mut pending = Meta::EMPTY;
    pending.delayed_spill(0);
    assert!(pending.pair(0) == PairState::Spill);
    assert!(pending.pair(1) == PairState::Spill);
    assert_eq!(pending.head(), NONE);
    assert!(pending.record_pair(1));
    assert!(pending.pair(0) == PairState::Spill);
    assert!(pending.pair(1) == PairState::Confirmed);
    pending.delayed_spill(2);
    assert!(pending.pair(1) == PairState::Confirmed);
    assert!(pending.pair(2) == PairState::Spill);
    pending.publish_head(1);
    pending.delayed_spill(0);
    assert_eq!(pending.head(), 1);
    m.publish_head(0);
    assert_eq!(m.head(), 0);
    assert!(!m.record_pair(0));
    assert!(m.pair(0) == PairState::Spill);
    m.publish_head(EnvNode::UNTYPED - 1);
    assert_eq!(m.head(), EnvNode::UNTYPED - 1);
    assert!(m.pair(Meta::PEER_END - 1) == PairState::Spill);
    let top = Meta::PEER_END - 1;
    m.head_or_peer = NONE;
    assert!(m.record_pair(top));
    assert_eq!(m.head(), NONE);
    assert!(m.pair(top) == PairState::Confirmed);
    assert!(!m.record_pair(1));
    assert_eq!(m.head(), NONE);
    assert!(m.pair(top) == PairState::Confirmed);
    assert!(m.pair(0) == PairState::Spill);
    assert!(m.head_or_peer & Meta::MASK >= EnvNode::UNTYPED);
    assert!(m.pair(Meta::PEER_END) == PairState::Spill);
    assert!(!m.record_pair(Meta::PEER_END));
    // Sharing one endpoint must never prove equality of a different pair.
    let mut n = Meta::EMPTY;
    assert!(n.record_pair(top));
    assert!(n.pair(1) == PairState::Fresh);
    assert!(m.pair(1) == PairState::Spill);
}

// Completed intrinsic types indexed by exact value ID.
// Scope: this owned graph/source/typed-context instance. Both vectors move
// with retention and clear before capacity-only Arena reuse. No eviction.
#[derive(Default)]
struct TypePages {
    // Zero: absent page. Otherwise one plus a 256-aligned offset in values.
    directory: Vec<u32>,
    values: Vec<u32>,
}

#[derive(Clone, Copy)]
enum Val {
    /// Unforced thunk.
    Delayed {
        e: ExprId,
        env: u32,
        li: u32,
    },
    /// A private split-check suspension. It cannot be evaluated until
    /// the corresponding occurrence has passed its assigned check.
    Await {
        e: ExprId,
        env: u32,
        owner: u32,
        ticket: u32,
    },
    /// Forced thunk: same meaning as the target value.
    Ind(u32),
    Sort(LevelId),
    Lam(Clo),
    Pi(Clo),
    /// The type of a lambda: `Π x : dom, typeof(body)` in the closure.
    LamTy(Clo),
    /// A non-dependent function type with evaluated domain and codomain.
    Arrow {
        dom: u32,
        cod: u32,
    },
    /// A projection whose structure has not been reduced yet.
    Proj {
        x: u32,
        idx: u32,
        sci: u32,
        core: u32,
    },
    Local {
        id: u32,
        spine: u32,
    },
    Const {
        ci: u32,
        li: u32,
        spine: u32,
        // Ordinary definitions can unfold. Recursors and quotient
        // eliminators can instead reduce without unfolding. Their
        // declaration kinds are disjoint. Never intern this cache.
        reduction: u32,
    },
    Nat(u32),
    /// A string literal (its original expression); expanded on demand.
    Str(ExprId),
}

impl Val {
    fn constant(ci: u32, li: u32, spine: u32) -> Self {
        Self::Const {
            ci,
            li,
            spine,
            reduction: NONE,
        }
    }
}

/// Persistent spine cell; `tag == 0` is an argument, otherwise projection of
/// field `tag - 1` of structure constant `item`.
#[derive(Clone, Copy)]
struct Cell {
    prev: u32,
    item: u32,
    tag: u32,
    len: u32,
}

/// Construction invariant: ID zero is the initialized empty environment. Every
/// nonzero ID names an already appended node whose parent precedes it.
/// Retention moves IDs with their owning graph, and arena reset clears
/// every ID-bearing value and index before the graph is reused.
#[derive(Clone, Copy)]
struct EnvNode {
    parent: u32,
    val: u32,
    annotation: u32,
}
impl EnvNode {
    // A typed binding holds a value ID. Each live graph value owns
    // both a Val and a Meta, so even the entire storage budget could
    // only allocate IDs strictly below UNTYPED. For untyped bindings
    // NONE means no direct child, and !id names a nonzero child.
    const UNTYPED: u32 = crate::resource::profile::MANAGED_LIVE_BYTES.div_ceil(
        (crate::resource::charged::bytes::<Val>() + crate::resource::charged::bytes::<Meta>())
            as u64,
    ) as u32;
    #[inline]
    fn ty(self) -> u32 {
        if self.annotation >= Self::UNTYPED {
            NONE
        } else {
            self.annotation
        }
    }
}
const _: () = assert!(
    crate::resource::profile::MANAGED_LIVE_BYTES
        <= EnvNode::UNTYPED as u64
            * (crate::resource::charged::bytes::<Val>() + crate::resource::charged::bytes::<Meta>())
                as u64
);

// Inference records must distinguish checked terms from types obtained
// without checking the term. EnvNode::UNTYPED bounds all allocated value
// IDs. Only borrow bit 31 when it cannot be part of an ID. Wider profiles
// (including 96 GiB) put the flag in its own word.
const INFERENCE_WORDS: usize = 1 + (EnvNode::UNTYPED > 1 << 31) as usize;

#[derive(Clone, Copy)]
struct Inferred([u32; INFERENCE_WORDS]);

impl Inferred {
    const CHECKED: u32 = 1 << 31;

    #[inline]
    fn new(id: u32, checked: bool) -> Self {
        debug_assert!(id < EnvNode::UNTYPED);
        let mut words = [0; INFERENCE_WORDS];
        words[0] = id;
        if checked {
            words[INFERENCE_WORDS - 1] |= Self::CHECKED;
        }
        Self(words)
    }

    #[inline]
    fn checked(self) -> bool {
        self.0[INFERENCE_WORDS - 1] & Self::CHECKED != 0
    }

    #[inline]
    fn id(self) -> u32 {
        if INFERENCE_WORDS == 1 {
            self.0[0] & !Self::CHECKED
        } else {
            self.0[0]
        }
    }
}

#[test]
fn inference_status_is_independent_of_the_entire_value_range() {
    for id in [
        0,
        EnvNode::UNTYPED - 1,
        Inferred::CHECKED - 1,
        Inferred::CHECKED,
    ] {
        if id < EnvNode::UNTYPED {
            for checked in [false, true] {
                let cached = Inferred::new(id, checked);
                assert_eq!((cached.id(), cached.checked()), (id, checked));
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Rec {
    data_major: bool,
    family: u32,
    k: bool,
    /// Validated nonrecursive, zero-index, single-constructor family.
    eta: bool,
    common: u32,
    cparams: u32,
    nidx: u32,
    rules: super::Span,
}
#[derive(Clone, Copy)]
struct Ind {
    nparams: u32,
    nidx: u32,
    nonrecursive: bool,
    permissions: super::InductivePermissions,
    ctors: super::Span,
}
impl Ind {
    /// Shape premise for the conservative rigid-projection witness.
    /// Eta reads the permission published with the family.
    fn structure_like(&self) -> bool {
        self.ctors.len() == 1 && self.nidx == 0 && self.nonrecursive
    }
}

impl super::Span {
    fn len(self) -> usize {
        self.len as usize
    }
    fn is_empty(self) -> bool {
        self.len == 0
    }
    fn rule_slice<'e>(self, env: &'e Environment<'_>) -> R<&'e [NullaryRule]> {
        Ok(super::view(&env.rules, self)?)
    }
}

/// A syntactic lambda prefix and the original body following it.
/// Holds no graph value, evaluated type or comparison result.
#[derive(Clone, Copy)]
enum Selector {
    Unknown,
    Other,
    Projection { arity: u32, body: ExprId },
}

/// One row per canonical name, addressed directly by a constant value.
/// Spans survive allocation moves. Only committed prefixes can accompany
/// a graph to its next declaration. The epoch guards context-dependent facts.
#[derive(Clone, Copy)]
struct CInfo {
    name: NameId,
    canon: u32,
    ty: Option<ExprId>,
    params: super::Span,
    epoch: u32,
    natop: u8,
    natpred: u8,
    // Largest number of supplied arguments guaranteed to leave a nonproof,
    // plus one. Zero means no fact and u16::MAX has not been inspected.
    nonproof: u16,
    body: Body,
}

/// The declaration kind selects exactly one source of computation rules.
#[derive(Clone, Copy)]
enum Body {
    Plain {
        value: Option<ExprId>,
        delta: Option<(u8, u32)>,
        selector: Selector,
    },
    Rec(Rec),
    Ind(Ind),
    Ctor((u32, u32)),
    Quot(QuotientRole),
}

impl CInfo {
    #[inline]
    fn ind(&self) -> Option<Ind> {
        if let Body::Ind(i) = self.body {
            Some(i)
        } else {
            None
        }
    }
    #[inline]
    fn ctor(&self) -> Option<(u32, u32)> {
        if let Body::Ctor(i) = self.body {
            Some(i)
        } else {
            None
        }
    }
    #[inline]
    fn rec(&self) -> Option<Rec> {
        if let Body::Rec(i) = self.body {
            Some(i)
        } else {
            None
        }
    }
    #[inline]
    fn quot(&self) -> Option<QuotientRole> {
        if let Body::Quot(i) = self.body {
            Some(i)
        } else {
            None
        }
    }
    #[inline]
    fn value(&self) -> Option<ExprId> {
        if let Body::Plain { value, .. } = self.body {
            value
        } else {
            None
        }
    }
    #[inline]
    fn delta(&self) -> Option<(u8, u32)> {
        if let Body::Plain { delta, .. } = self.body {
            delta
        } else {
            None
        }
    }
    #[inline]
    fn selector(&self) -> Selector {
        if let Body::Plain { selector, .. } = self.body {
            selector
        } else {
            Selector::Other
        }
    }
}

enum Lazy {
    Decided(bool),
    Stuck(u32, u32),
}

#[derive(Clone, Copy)]
struct LInst {
    owner: InstanceOwner,
    start: u32,
    next: u32,
}

/// A short mapping names its formals directly, so using a retained substitution
/// never requires reloading the first constant that happened to use it.
#[derive(Clone, Copy, Eq, PartialEq)]
enum InstanceOwner {
    Declared { ci: u32, arity: u32 },
    Singleton(NameId),
    Pair([NameId; 2]),
    Committed(super::Span),
}

impl InstanceOwner {
    fn arity(self) -> u32 {
        match self {
            Self::Declared { arity, .. } => arity,
            Self::Singleton(_) => 1,
            Self::Pair(_) => 2,
            Self::Committed(span) => span.len,
        }
    }
}

mod natural_store;
use natural_store::{Recipe, Store};
enum NatLit {
    Small(u64),
    /// Canonical decimal digits of a value above `u64::MAX`.
    Big(Vec<u8>),
    Computed(Box<[crate::check::natural::BinaryNat; 1]>, u32),
    Evicted(Recipe),
}

/// Capacity reused across declaration attempts on one thread. Contents are
/// always cleared before reuse: no value, environment or cache entry survives
/// an attempt. Charges and table behaviour follow logical sizes, which depend
/// only on the attempt itself; reused capacity is bounded by `RETAIN`.
#[derive(Default)]
struct Arena {
    vals: Values,
    type_cache: TypePages,
    cells: Spines,
    envs: Vec<EnvNode>,
    locals: Vec<u32>,
    memo: Exact,
    clo_index: Lossy<Candidate<[u32; 2]>, u32>,
    env_index: NodeIndex,
    infer_cache: Map<(u32, u32, u32), Inferred>,
    eq_ok: Lossy<(u32, u32), ()>,
    val_index: Lossy<Candidate<()>, u32>,
    cell_index: Lossy<SequenceKey, u32>,
    syn_ok: Lossy<(u32, u32, u32, u32, u32, u32), ()>,
    args_fail: Map<(u32, u32), ()>,
    local_index: Map<(u32, u32), u32>,
}

/// Owns reusable value-kernel capacity for one checking lane. Each attempt
/// resets all table entries before use, including after a failed trial. No
/// judgment or handle can be read from these buffers between attempts.
/// The stack origin belongs to the stack on which this lane is checked.
#[derive(Default)]
pub(crate) struct Lane {
    arena: Option<Arena>,
    stack_base: usize,
}
impl Lane {
    pub(crate) fn set_stack_base(&mut self, anchor: &u8) {
        self.stack_base = std::ptr::from_ref(anchor) as usize;
    }
}

/// Bounds belong to one attempt. Total scopes count every admission; argument
/// scopes count total steps minus tracked span credit. They never
/// travel with a retained graph, and nested scopes only narrow their own clock.
#[derive(Clone, Copy)]
struct ProbeBounds {
    total: u64,
    arguments: u64,
}

#[derive(Clone, Copy)]
enum OriginalBodyProbe {
    Inactive,
    Seeking { root: ExprId, subject: ExprId },
    Confirmed,
}

#[derive(Clone, Copy)]
struct StackRange {
    low: usize,
    width: usize,
}

impl StackRange {
    fn from_base(base: usize) -> Self {
        if base == 0 {
            return Self {
                low: 0,
                width: usize::MAX,
            };
        }
        let low = base.saturating_sub(STACK_BUDGET);
        let high = base.saturating_add(STACK_BUDGET);
        Self {
            low,
            width: high - low,
        }
    }

    #[inline]
    fn contains(self, address: usize) -> bool {
        // A pointer below low wraps above width, including at either
        // endpoint of the machine address space.
        address.wrapping_sub(self.low) <= self.width
    }
}

pub(crate) struct Kernel<'e, 'w, 'rows> {
    body_probe: OriginalBodyProbe,
    env: &'e Environment<'e>,
    names: &'w Names<'w>,
    exprs: &'w Expressions,
    levels: &'w mut Levels<'rows>,
    b: &'w mut Budget,
    params: &'e [NameId],
    before: usize,
    formation: Option<Formation>,
    checked_context: Option<&'w LocalContext>,
    /// Completed values of checked free locals, scoped to this immutable query/context.
    /// Never transferred between queries, contexts, formation epochs or universe scopes.
    free_values: Map<u32, u32>,
    mode: Mode,
    expression_end: usize,
    level_end: usize,
    /// Source bound for universe substitution: original levels plus any
    /// quotient-schema or frozen auxiliary template levels present at query entry.
    subst_end: usize,
    dag_graph: dag::Stored,

    vals: Values,
    type_cache: TypePages,
    cells: Spines,
    envs: Vec<EnvNode>,
    locals: Vec<u32>,
    consts: Vec<CInfo>,
    constant_epoch: u32,
    const_by_canon: Map<u32, u32>,
    linsts: Vec<LInst>,
    linst_levels: Vec<LevelId>,
    linst_index: Map<u64, u32>,
    nats: Vec<NatLit>,
    natural_store: Store,
    /// Let-bound fold restriction: two bits per value ID, set
    /// only for let-bound thunks. Bit `2v` marks a let-bound value; bit
    /// `2v + 1` records that reducing it exceeded `LET_FOLD_BUDGET` with the
    /// whole allowance available. Scope: these exact value IDs in this State's
    /// retained graph; never another origin or formation context.
    /// It only withholds an optional literal fold; no result,
    /// equality or failure is stored or concluded from it.
    let_marks: Vec<u64>,
    // (starting environment, ancestor) for long de Bruijn walks only.
    // Parents never change. A new attempt always starts with an empty cache.
    distant: Vec<(u32, u32)>,

    /// Evaluation results and pending thunks by (expression, environment,
    /// level instance); closed expressions use environment 0.
    memo: Exact,
    /// Closures interned by (form, domain, body, level instance, read key).
    clo_index: Lossy<Candidate<[u32; 2]>, u32>,
    /// Environment nodes interned by (parent, value, type).
    /// Exact: the inference cache is keyed by environment identity.
    env_index: NodeIndex,
    // Original lambda root and its exact application, valid only in this
    // eligible attempt with the supplier's ordered universe parameters.
    probing_modular_shape: bool,
    equation_body: Option<(ExprId, ExprId)>,
    // Committed definition's original Pi root and terminal application. Valid
    // only in this attempt after checking the issuer's kind, scope and formals.
    equation_carrier: Option<(ExprId, ExprId)>,
    // Present only for the eligible positive declaration attempt.
    source_judgments: Option<&'w mut SourceJudgments>,
    /// Exact: DAG-shared subterms must be checked once (losing an entry can
    /// make checking exponential), so this one is not lossy.
    infer_cache: Map<(u32, u32, u32), Inferred>,
    const_type: Map<(u32, u32), u32>,
    const_body: Map<(u32, u32), u32>,
    /// Arguments a definition ignores (see `absent_args`), by constant.
    absent: Map<u32, u64>,
    /// (instantiated domain, 0) known not to be a proposition for these exact
    /// value IDs; retained only with their graph and original source in the
    /// same State, without formation or checked-context queries.
    // Isolated trial: completed argument-sort facts for the same immutable
    // graph, including only existing eligible retention. Original
    // type/context/universe identities and typed substitutions stay fixed.
    // Position zero keys an instantiated domain and stores non-proof only;
    // positions 1..=8 require explicit_proof_prefix before publication.
    // True means proof, not checkedness of an argument. No failed observation
    // or abandoned guard is stored; terminal retirement drops the owner.
    arg_proof_status: Map<(u32, u32), bool>,
    rule_rhs: Map<(u32, u32, u32), u32>,
    level_subst: Map<(u32, u32), LevelId>,
    level_eq: Map<(u32, u32), bool>,
    canon_of: Map<u32, LevelId>,
    level_index: Map<(u8, u32, u32), LevelId>,
    succ_of: Map<u32, LevelId>,
    eq_ok: Lossy<(u32, u32), ()>,
    /// Structural interning of value forms and spine cells (hash-consing).
    val_index: Lossy<Candidate<()>, u32>,
    cell_index: Lossy<SequenceKey, u32>,
    lexical: source_judgments::Lexical,
    // Types of currently open binders, outermost first.
    // Count types only in the bounded prefix used by binder_rank.
    // The binders stack itself must name the active locals for witnesses.
    binder_types: [u32; 128],
    binders: Vec<u32>,
    syn_ok: Lossy<(u32, u32, u32, u32, u32, u32), ()>,
    local_index: Map<(u32, u32), u32>,
    args_fail: Map<(u32, u32), ()>,
    nat_type: u32,
    quot_types: Option<[ExprId; 4]>,
    wants_quot: bool,
    /// Derived rule trees and unfolding heat; this attempt only.
    derived: derived::Derived,
    str_expansion: Map<u32, u32>,
    nat_ctors: Option<(u32, u32, u32)>,
    scratch: Vec<Scratch>,

    depth: u32,
    /// Two-sided address interval of the checking stack for this attempt.
    stack_range: StackRange,
    steps: u64,
    deadline: u64,
    checked_at_review: Option<usize>,
    progress: Option<&'w [parallel::Progress]>,
    prefix: parallel::Prefix,
    charged: u64,
    reserved: u64,
    /// Cached min(bounds.total, bounds.arguments + span_work), saturated.
    /// steps_by uses only this total-step bound; no second clock in its hot path.
    limit: u64,
    /// Largest step count that passes the current soft limit and needs no ledger flush.
    fast_step_limit: u64,
    natural_probe_depth: u8,
    refute_body: bool,
    neutral_head_only: bool,
    /// Scheduling only, reset at every new attempt. A failed full comparison
    /// of captures has no bearing on equality of the source terms.
    full_capture_after: u64,
    // Attempt-local scheduling hints for optional capture agreement only.
    // Each exact pair previously returned Ok(false) from recursive comparison.
    // Never retained with the graph or read by ordinary term comparison.
    capture_misses: [u64; 8],
    /// Scheduling of optional same-head probes in this attempt only.
    full_argument_probe_after: u64,
    // An ordinary attempt that has settled an outer argument comparison
    // keeps full opportunities. This scheduling bit is never retained.
    ordinary_argument_success: bool,
    ordinary_argument_overrun: bool,
    bounds: ProbeBounds,
    span_work: u64,
    completed_value_keys: read_key_cache::ReadKeyCache,
    completed_type_keys: read_key_cache::ReadKeyCache<true>,
    context_sources: [u64; 64],
    bindings: eval::Bindings,
    // Wide plans have four mask words. Keep their last environment
    // separate so shallow recursive calls cannot displace it.
    wide_bindings: Option<eval::Bindings<{ 4 * u64::BITS as usize }>>,
    leaf_results: [(u32, u32, u32); 128],
    // Last application or recipe per slot. Only the source, universe
    // instance and bindings it can read determine its denotation.
    nearby_thunks: [[u32; 4]; 128],
    // Positive checks only. Like nearby_thunks this is fixed stack storage
    // for one attempt, never part of the arena or the retained graph.
    checked_arguments: [Option<(ExprId, u32, u32)>; 128],
    source_support: Map<u32, u64>,
    /// Bounded eval/thunk environment representatives.
    /// Exact raw values at complete source-fixed positions select an actual
    /// representative environment. No result or checkedness is stored here.
    /// Scope: ordinary, nonstaged queries in one State's retained graph; no
    /// Free-containing sources or checked formation contexts. Source and
    /// universe remain in the memo key. Forcing preserves each value ID's
    /// meaning. Retains exact graph/environment IDs only with their
    /// immutable source and name origin, never across State or staging owners.
    read_environments: Map<(u64, [u32; 16]), u32>,
    /// Wide-mask representatives, same exact graph/source/owner scope as above.
    /// Combined with read_environments, at most131072 entries; no eviction.
    wide_read_environments: Map<read_wide::RepresentativeKey, u32>,
    // Exact source read masks, typed context-list tokens and completed actual
    // judgments. Retains these only with exact graph/context IDs and
    // the same immutable source/name origin; no Free or formation context.
    read_plans: Map<u32, Option<[u64; 4]>>,
    read_bounds: Map<u32, u64>,
    large_read_nodes: Map<(u32, u32, u32), u32>,
    large_read_types: Map<read_large::LargeReadKey, u32>,
    alpha_types: Map<AlphaKey, (u32, [u32; 8])>,
    rename_ids: Map<(u32, [u32; 8], [u32; 8]), u32>,
    renamed_values: Map<(u32, u32), u32>,
    renamed_spines: Map<(u32, u32), u32>,
    renamed_envs: Map<(u32, u64, u32), u32>,
}

impl<'e, 'w, 'rows> Kernel<'e, 'w, 'rows> {
    #[allow(clippy::too_many_arguments)]
    fn new_in(
        env: &'e Environment<'e>,
        names: &'w Names<'w>,
        exprs: &'w Expressions,
        levels: &'w mut Levels<'rows>,
        b: &'w mut Budget,
        scope: &Scope<'e>,
        lane: &mut Lane,
    ) -> Self {
        let subst_end = levels.len();
        let mut a = lane.arena.take().unwrap_or_default();
        a.vals.rows.clear();
        a.type_cache.directory.clear();
        a.type_cache.values.clear();
        a.cells.clear();
        a.envs.clear();
        a.locals.clear();
        for l in [
            &mut a.clo_index as &mut dyn Resettable,
            &mut a.eq_ok,
            &mut a.val_index,
            &mut a.cell_index,
            &mut a.syn_ok,
        ] {
            l.reset_table();
        }
        a.args_fail.clear();
        a.memo.reset_table();
        a.env_index.clear();
        a.infer_cache.clear();
        a.local_index.clear();
        Self {
            env,
            names,
            exprs,
            levels,
            b,
            params: scope.parameters,
            before: scope.before,
            formation: scope.formation,
            checked_context: None,
            free_values: Map::default(),
            mode: scope.mode,
            expression_end: scope.expression_end,
            level_end: scope.level_end,
            subst_end,
            dag_graph: dag::Stored::default(),
            vals: a.vals,
            type_cache: a.type_cache,
            cells: a.cells,
            envs: a.envs,
            locals: a.locals,
            consts: Vec::new(),
            constant_epoch: 1,
            const_by_canon: Map::default(),
            linsts: Vec::new(),
            linst_levels: Vec::new(),
            linst_index: Map::default(),
            nats: Vec::new(),
            natural_store: Store::default(),
            let_marks: Vec::new(),
            distant: Vec::new(),
            memo: a.memo,
            clo_index: a.clo_index,
            env_index: a.env_index,
            body_probe: OriginalBodyProbe::Inactive,
            probing_modular_shape: false,
            equation_body: None,
            equation_carrier: None,
            source_judgments: None,
            infer_cache: a.infer_cache,
            const_type: Map::default(),
            const_body: Map::default(),
            absent: Map::default(),
            arg_proof_status: Map::default(),
            rule_rhs: Map::default(),
            level_subst: Map::default(),
            level_eq: Map::default(),
            canon_of: Map::default(),
            level_index: Map::default(),
            succ_of: Map::default(),
            eq_ok: a.eq_ok,
            val_index: a.val_index,
            cell_index: a.cell_index,
            lexical: Default::default(),
            binder_types: [0; 128],
            binders: Vec::new(),
            syn_ok: a.syn_ok,
            local_index: a.local_index,
            args_fail: a.args_fail,
            nat_type: NONE,
            quot_types: None,
            wants_quot: false,
            derived: derived::Derived::default(),
            str_expansion: Map::default(),
            nat_ctors: None,
            scratch: Vec::new(),
            depth: 0,
            stack_range: StackRange::from_base(lane.stack_base),
            steps: 0,
            deadline: MAX_STEPS,
            checked_at_review: None,
            progress: None,
            prefix: parallel::Prefix::default(),
            charged: 0,
            reserved: 0,
            limit: u64::MAX,
            fast_step_limit: CHARGE_BLOCK - 1,
            natural_probe_depth: 0,
            refute_body: false,
            neutral_head_only: false,
            full_capture_after: 0,
            capture_misses: [0; 8],
            full_argument_probe_after: 0,
            ordinary_argument_success: false,
            ordinary_argument_overrun: false,
            bounds: ProbeBounds {
                total: u64::MAX,
                arguments: u64::MAX,
            },
            span_work: 0,
            alpha_types: Map::default(),
            rename_ids: Map::default(),
            renamed_values: Map::default(),
            renamed_spines: Map::default(),
            renamed_envs: Map::default(),
            completed_value_keys: Default::default(),
            completed_type_keys: Default::default(),
            context_sources: [0; 64],
            bindings: eval::Bindings::default(),
            wide_bindings: None,
            leaf_results: [(0, 0, NONE); 128],
            nearby_thunks: [[NONE; 4]; 128],
            checked_arguments: [None; 128],
            source_support: Map::default(),
            read_environments: Map::default(),
            wide_read_environments: Map::default(),
            read_plans: Map::default(),
            read_bounds: Map::default(),
            large_read_nodes: Map::default(),
            large_read_types: Map::default(),
        }
    }

    // ---------- accounting ----------

    /// Reserve the reused arena capacity, then create the root spine cell,
    /// environment and level instance. Nothing allocates before this.
    fn init(&mut self) -> R<()> {
        // A fixed upper bound for the existing optional 64-entry pool itself.
        // Buffer payloads have separate live reservations, including in-pool.
        charge_bytes(
            self.b,
            &mut self.reserved,
            64 * crate::resource::charged::bytes::<Scratch>(),
        )?;
        self.cells.init(self.b, &mut self.reserved)?;
        room(self.b, &mut self.reserved, &mut self.envs, 1)?;
        self.envs.push(EnvNode {
            parent: 0,
            val: NONE,
            annotation: NONE,
        });
        room(self.b, &mut self.reserved, &mut self.linsts, 1)?;
        self.linsts.push(LInst {
            owner: InstanceOwner::Declared { ci: NONE, arity: 0 },
            start: 0,
            next: NONE,
        });
        Ok(())
    }

    #[inline]
    fn exhausted(&mut self) -> R<bool> {
        if self.steps <= self.deadline {
            return Ok(false);
        }
        self.review_progress()
    }

    // Nested probes check the same deadline when restoring their own limits.
    // Inspect only at the window boundary, with no counters on inference hits.
    #[cold]
    fn review_progress(&mut self) -> R<bool> {
        let Some(previous) = self.checked_at_review else {
            return Ok(true);
        };
        let scan = self.infer_cache.capacity() as u64;
        // Completing one dependent argument can take longer than the
        // initial window. After progress, allow at most the work already
        // earned. Doubling also bounds the number of full cache scans.
        let window = if self.b.has_work_headroom(scan.saturating_add(self.deadline)) {
            self.deadline
        } else if self.b.has_work_headroom(scan.saturating_add(MAX_STEPS)) {
            MAX_STEPS
        } else {
            return Ok(true);
        };
        self.b.charge_work(scan)?;
        let checked = self.infer_cache.values().filter(|t| t.checked()).count();
        if checked <= previous {
            return Ok(true);
        }
        self.checked_at_review = Some(checked);
        self.deadline = self.steps.saturating_add(window);
        Ok(false)
    }

    fn argument_steps(&self) -> u64 {
        // Construction invariant: every installed span credit is also admitted
        // to total steps before returning, including when admission aborts.
        // Untracked outside-scope spans shift the next origin and bound equally.
        self.steps - self.span_work
    }
    fn refresh_limit(&mut self) {
        self.limit = self
            .bounds
            .total
            .min(self.bounds.arguments.saturating_add(self.span_work));
        self.fast_step_limit = self
            .limit
            .min(self.charged.saturating_add(CHARGE_BLOCK - 1));
    }
    fn limit_arguments(&mut self, end: u64) {
        self.bounds.arguments = self.bounds.arguments.min(end);
        self.refresh_limit();
    }
    fn limit_total(&mut self, end: u64) {
        self.bounds.total = self.bounds.total.min(end);
        self.refresh_limit();
    }
    fn restore_bounds(&mut self, saved: ProbeBounds) {
        self.bounds = saved;
        self.refresh_limit();
    }
    /// Keep the mandatory ledger and attempt cap on total work, while granting
    /// only argument scopes credit for this known span. A strict total scope
    /// (syntax, support or let folding) remains authoritative.
    fn application_span(&mut self, count: u64) -> R<()> {
        // With no argument scope, shifting its future origin needs no stored
        // credit. Strict total scopes and the mandatory ledger still see it.
        if self.bounds.arguments == u64::MAX {
            return self.steps_by(count);
        }
        self.steps
            .checked_add(count)
            .ok_or(ResourceError::Counter)?;
        self.span_work = self
            .span_work
            .checked_add(count)
            .ok_or(ResourceError::Counter)?;
        self.refresh_limit();
        self.steps_by(count)
    }

    #[inline]
    fn step(&mut self) -> R<()> {
        if self.steps < self.fast_step_limit {
            self.steps = self.steps.wrapping_add(1);
            Ok(())
        } else {
            self.advance_steps(1)
        }
    }
    /// The original loop contains only unit steps. Between two charge flushes
    /// those steps only advance the counter. At any possible flush, local limit
    /// or overflow, preserve the original ordering and partial progress.
    #[inline]
    fn precharge_congruence_spine(&mut self, count: u64) -> R<()> {
        if let Some(end) = self.steps.checked_add(count)
            && end <= self.fast_step_limit
        {
            self.steps = end;
            return Ok(());
        }
        for _ in 0..count {
            self.step()?;
        }
        Ok(())
    }

    /// One coarse admission for known traversal work. Lookups include their
    /// final entry read. The existing local allowance and global block flush
    /// count this work even on the cheap Bound-thunk path.
    #[inline]
    fn steps_by(&mut self, count: u64) -> R<()> {
        if let Some(end) = self.steps.checked_add(count)
            && end <= self.fast_step_limit
        {
            self.steps = end;
            Ok(())
        } else {
            self.advance_steps(count)
        }
    }
    #[cold]
    fn advance_steps(&mut self, count: u64) -> R<()> {
        self.steps = self
            .steps
            .checked_add(count)
            .ok_or(ResourceError::Counter)?;
        if self.steps > self.limit {
            return Err(KErr::Abort);
        }
        let pending = self.steps - self.charged;
        if pending >= CHARGE_BLOCK {
            self.flush_steps(pending)?;
        }
        Ok(())
    }
    /// Admission checkpoints are rare compared with individual step updates.
    /// Preserve charge, review and exhaustion ordering outside their hot path.
    #[cold]
    fn flush_steps(&mut self, pending: u64) -> R<()> {
        self.b.charge_work(pending)?;
        self.charged = self.steps;
        self.fast_step_limit = self
            .limit
            .min(self.charged.saturating_add(CHARGE_BLOCK - 1));
        self.val_index.review();
        self.prefix.review(self.progress, self.steps)?;
        if self.exhausted()? {
            return step_limit();
        }
        Ok(())
    }
    #[inline]
    fn enter(&mut self) -> R<()> {
        let probe = 0u8;
        if self.depth >= MAX_DEPTH
            || !self
                .stack_range
                .contains(std::ptr::addr_of!(probe) as usize)
        {
            return no();
        }
        // Count the frame only once the step is allowed, so an error here
        // (an exhausted allowance or budget) leaves the depth balanced.
        self.step()?;
        self.depth += 1;
        Ok(())
    }
    #[inline]
    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Transfer reusable capacity to the lane. The next attempt clears it
    /// before use.
    fn retire_into(&mut self, arena: &mut Option<Arena>) {
        self.read_environments = Map::default();
        self.wide_read_environments = Map::default();
        // Attempt-local judgments are dead before value stores retire. Free
        // these owners first; their existing logical charge stays in reserved
        // until the unchanged attempt cleanup releases it. No receipt survives.
        self.read_plans = Map::default();
        self.read_bounds = Map::default();
        self.large_read_nodes = Map::default();
        self.large_read_types = Map::default();
        // Keep only small stores between attempts: their capacity is not
        // charged to later attempts, so it stays a fixed per-lane amount
        // (at most `RETAIN` bytes per store; 16 stores, two buffers per lossy
        // table, so under 8 MiB). Larger stores are freed now.
        fn vec<T: crate::resource::charged::Charged>(v: &mut Vec<T>) -> Vec<T> {
            let v = std::mem::take(v);
            if v.capacity() * crate::resource::charged::bytes::<T>() <= RETAIN {
                v
            } else {
                Vec::new()
            }
        }
        fn map<K, V>(m: &mut Map<K, V>) -> Map<K, V>
        where
            (K, V): crate::resource::charged::Charged,
        {
            let m = std::mem::take(m);
            if map_bytes::<K, V>(m.capacity()) <= RETAIN {
                m
            } else {
                Map::default()
            }
        }
        fn lossy<K: LossyKey, V: Copy>(t: &mut Lossy<K, V>) -> Lossy<K, V>
        where
            Option<(K::Stamp, V)>: crate::resource::charged::Charged,
        {
            let t = std::mem::take(t);
            if t.held() <= 2 * RETAIN {
                t
            } else {
                Lossy::default()
            }
        }
        *arena = None;
        *arena = Some(Arena {
            vals: Values {
                rows: vec(&mut self.vals.rows),
            },
            type_cache: TypePages {
                directory: vec(&mut self.type_cache.directory),
                values: vec(&mut self.type_cache.values),
            },
            cells: self.cells.retire(),
            envs: vec(&mut self.envs),
            locals: vec(&mut self.locals),
            memo: {
                let t = std::mem::take(&mut self.memo);
                if t.held() <= 2 * RETAIN {
                    t
                } else {
                    Exact::default()
                }
            },
            clo_index: lossy(&mut self.clo_index),
            env_index: self.env_index.retire(),
            infer_cache: map(&mut self.infer_cache),
            eq_ok: lossy(&mut self.eq_ok),
            val_index: lossy(&mut self.val_index),
            cell_index: lossy(&mut self.cell_index),
            syn_ok: lossy(&mut self.syn_ok),
            args_fail: map(&mut self.args_fail),
            local_index: map(&mut self.local_index),
        });
    }

    // ---------- values ----------
}

/// Whether the kernel attempts this declaration at all: safe declarations in
/// a safe scope outside formation phases.
pub(crate) fn eligible(request: &Request<'_>, scope: &Scope<'_>) -> bool {
    request.safety == Safety::Safe && scope.mode == Mode::Safe && scope.formation.is_none()
}

/// Outcome of a positive-only declaration check.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Attempt {
    Checked,
    Miss,
    // A replay stopped making progress. The ordinary checker
    // can try a mismatch now and resume the positive route if inconclusive.
    Yield,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check(
    environment: &Environment,
    scoped: ScopedRequest<'_, '_>,
    repair: bool,
    scope: &Scope<'_>,
    names: &Names,
    exprs: &mut Expressions,
    levels: &mut Levels,
    budget: &mut Budget,
    retention: Option<&mut Retention>,
    lane: &mut Lane,
) -> Result<Attempt, super::normalization::HeadError> {
    if !eligible(scoped.request(), scope) {
        return Ok(Attempt::Miss);
    }
    let trial = Trial::Serial { scoped, repair };
    let (answer, wants_quot) = attempt(
        environment,
        scope,
        names,
        exprs,
        levels,
        budget,
        None,
        retention,
        lane,
        trial,
    )?;
    if answer != Attempt::Miss || !wants_quot {
        return Ok(answer);
    }
    with_quotient_types(
        environment,
        exprs,
        levels,
        names,
        budget,
        |exprs, levels, budget, types| {
            attempt(
                environment,
                scope,
                names,
                exprs,
                levels,
                budget,
                Some(types),
                None, // private quotient-schema retry never sees the ordinary cache
                lane,
                trial,
            )
            .map(|(answer, _)| answer)
        },
    )
    .map(|answer| answer.unwrap_or(Attempt::Miss))
}

/// Construct session-local types from the committed package and retire the
/// syntax after the consumer's own local graph has retired.
fn with_quotient_types<T>(
    environment: &Environment,
    exprs: &mut Expressions,
    levels: &mut Levels,
    names: &Names,
    budget: &mut Budget,
    retry: impl FnOnce(
        &mut Expressions,
        &mut Levels,
        &mut Budget,
        [ExprId; 4],
    ) -> Result<T, super::normalization::HeadError>,
) -> Result<Option<T>, super::normalization::HeadError> {
    let Some(package) = environment.quotient.as_ref() else {
        return Ok(None);
    };
    let expression_mark = exprs.watermark();
    let level_mark = levels.len();
    let mut types = [ExprId::from_stored_original(0); 4];
    for role in [
        QuotientRole::Type,
        QuotientRole::Constructor,
        QuotientRole::Lift,
        QuotientRole::Induction,
    ] {
        let mut params = Vec::new();
        params
            .try_reserve_exact(2)
            .map_err(|_| ResourceError::Allocation)?;
        for &n in &package.names[5..5 + role.arity()] {
            params.push(levels.append(LevelKind::Param(n), names, budget)?);
        }
        types[role.index()] = match super::quotient::schema::build(
            role,
            &package.names,
            &params,
            exprs,
            levels,
            names,
            budget,
        ) {
            Ok(t) => t,
            Err(crate::syntax::expressions::ExpressionError::Resource(e)) => return Err(e.into()),
            Err(_) => {
                exprs.discard_since(expression_mark, budget)?;
                levels.discard_since(level_mark, budget)?;
                return Ok(None);
            }
        };
    }
    let result = retry(exprs, levels, budget, types).map(Some);
    // Nothing built for the attempt survives it; the existing checker, if it
    // runs next, sees the session exactly as before.
    // Levels remain referenced if expression rollback fails. Preserve an
    // earlier internal failure even when this dependent cleanup exhausts work.
    let cleanup = exprs
        .discard_since(expression_mark, budget)
        .and_then(|()| levels.discard_since(level_mark, budget));
    finish_rollback(result, cleanup)
}

fn finish_rollback<T>(
    result: Result<T, super::normalization::HeadError>,
    cleanup: Result<(), ResourceError>,
) -> Result<T, super::normalization::HeadError> {
    if let Some(error) = super::normalization::full::select_failure([
        result.as_ref().err().copied(),
        cleanup.err().map(Into::into),
    ]) {
        return Err(error);
    }
    result
}

/// A formed field is scoped to the active staged constructor telescope that
/// opened it. Its owner supplies the checked-substitution premise immediately
/// before reconstruction. Ordinary queries always check the input expression.
pub(crate) enum FormationInput {
    Expression(ExprId),
    FormedField(crate::syntax::local_context::CheckedTy),
}

/// Completed checked formation under the caller's immutable context and exact
/// signature-only staging phase. Computation metadata is committed only. Every
/// incomplete attempt falls back; mandatory charge/cleanup failures propagate.
/// Caller owns generated levels until its existing session retirement.
#[allow(clippy::too_many_arguments)]
pub(crate) fn formation_sort(
    environment: &Environment,
    input: FormationInput,
    scope: &Scope<'_>,
    pre_staging: bool,
    context: &LocalContext,
    names: &Names,
    exprs: &Expressions,
    levels: &mut Levels,
    budget: &mut Budget,
    lane: &mut Lane,
) -> Result<Option<LevelId>, super::normalization::HeadError> {
    // A formation-free query needs the inductive pre-staging
    // authority; `check_scope` then requires exactly the committed
    // environment, so no staged signature or generated artifact is visible.
    if (scope.formation.is_none() && !pre_staging) || scope.mode != Mode::Safe {
        return Ok(None);
    }
    environment.check_scope(
        scope.before,
        scope.formation,
        scope.expression_end,
        scope.level_end,
    )?;
    let (root, check) = match input {
        FormationInput::Expression(root) => (root, true),
        FormationInput::FormedField(field) if scope.formation.is_some() => (field.expr(), false),
        FormationInput::FormedField(_) => return Ok(None),
    };
    let mut k = Kernel::new_in(environment, names, exprs, levels, budget, scope, lane);
    k.checked_context = Some(context);
    let result = (|| {
        k.init()?;
        let ty = k.infer(root, 0, 0, check)?;
        k.sort_of(ty)
    })();
    let steps = k.steps - k.charged;
    let reserved = k.reserved;
    k.retire_into(&mut lane.arena);
    drop(k);
    let charge = budget.charge_work(steps);
    let release = budget.release(reserved);
    let (completed, _) = finish_attempt(
        result.as_ref().map(|_| ()).map_err(|e| *e),
        charge,
        release,
        false,
    )?;
    Ok(if completed { result.ok() } else { None })
}

/// Positive-only typed checking: check a generated rule against its independently
/// inferred expected type. No type syntax or checkedness escapes this query.
#[allow(clippy::too_many_arguments)]
pub(crate) fn formation_check(
    environment: &Environment,
    root: ExprId,
    expected: ExprId,
    scope: &Scope<'_>,
    context: &LocalContext,
    names: &Names,
    exprs: &Expressions,
    levels: &mut Levels,
    budget: &mut Budget,
    lane: &mut Lane,
) -> Result<bool, super::normalization::HeadError> {
    if scope.formation.is_none() || scope.mode != Mode::Safe {
        return Ok(false);
    }
    environment.check_scope(
        scope.before,
        scope.formation,
        scope.expression_end,
        scope.level_end,
    )?;
    let mut k = Kernel::new_in(environment, names, exprs, levels, budget, scope, lane);
    k.checked_context = Some(context);
    let result = (|| {
        k.init()?;
        // Expected syntax is generated by the caller. Its construction alone
        // does not establish typing: this query checks it before consuming it.
        let et = k.infer(expected, 0, 0, true)?;
        k.sort_of(et)?;
        let expected = k.eval(expected, 0, 0)?;
        k.check_expr(root, expected, 0)
    })();
    let steps = k.steps - k.charged;
    let reserved = k.reserved;
    k.retire_into(&mut lane.arena);
    drop(k);
    let charge = budget.charge_work(steps);
    let release = budget.release(reserved);
    let (completed, _) = finish_attempt(result, charge, release, false)?;
    Ok(completed)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn frozen_declaration(
    environment: &Environment,
    scoped: ScopedRequest<'_, '_>,
    scope: &Scope<'_>,
    names: &Names,
    exprs: &Expressions,
    levels: &mut Levels,
    budget: &mut Budget,
    retention: &mut Retention,
    lane: &mut Lane,
    formation_proven: bool,
) -> Result<bool, super::normalization::HeadError> {
    let request = scoped.request();
    // Only original roots screened by Ordinary::check can become jobs.
    // Another declaration seeing a raw imax does not change their scope.
    if !eligible(request, scope) || !matches!(request.kind, Kind::Theorem | Kind::Definition) {
        return Ok(false);
    }
    environment.check_scope(scope.before, None, scope.expression_end, scope.level_end)?;
    let (ok, _) = attempt(
        environment,
        scope,
        names,
        exprs,
        levels,
        budget,
        None,
        Some(retention),
        lane,
        Trial::Frozen {
            formation_proven,
            scoped,
        },
    )?;
    Ok(ok == Attempt::Checked)
}

#[derive(Clone, Copy)]
enum Trial<'a, 'r> {
    Serial {
        scoped: ScopedRequest<'a, 'r>,
        repair: bool,
    },
    Frozen {
        formation_proven: bool,
        scoped: ScopedRequest<'a, 'r>,
    },
}

#[allow(clippy::too_many_arguments)]
fn attempt(
    environment: &Environment,
    scope: &Scope<'_>,
    names: &Names,
    exprs: &Expressions,
    levels: &mut Levels,
    budget: &mut Budget,
    quot_types: Option<[ExprId; 4]>,
    mut retention: Option<&mut Retention>,
    lane: &mut Lane,
    trial: Trial<'_, '_>,
) -> Result<(Attempt, bool), super::normalization::HeadError> {
    let mut k = Kernel::new_in(environment, names, exprs, levels, budget, scope, lane);
    #[cfg(feature = "introspection")]
    let begin = markers::start();
    let (scoped, formation_proven) = match trial {
        Trial::Serial { scoped, .. } => (scoped, false),
        Trial::Frozen {
            formation_proven,
            scoped,
        } => (scoped, formation_proven),
    };
    let request = scoped.request();
    k.quot_types = quot_types;
    let retain =
        retention.is_some() && k.levels.len() == k.level_end && Retention::eligible(&k, request);
    // Borrow the disjoint State-owned stores. Even a panic leaves their
    // allocations reachable for retirement by the poisoned State.
    let mut graph = None;
    if retain && let Some(owner) = retention.as_deref_mut() {
        let (snapshot, judgments) = owner.stores_for_attempt();
        // Retention::eligible established immutable Safe, ordinary, non-quotient
        // scope. The lexical cursor starts disabled for all other attempts.
        if k.params.len() <= 8 {
            k.lexical.enable();
        }
        k.source_judgments = Some(judgments);
        graph = Some(snapshot);
    }

    // A reverse repair already attempted these exact roots on a worker.
    // A private quotient retry cannot retain a graph.
    let use_dag = retain
        && !matches!(trial, Trial::Serial { repair: true, .. })
        && request.all == [request.name]
        && request.value.is_some();

    let mut graph_started = false;
    let mut restored_graph = false;

    #[cfg(feature = "cache-stats")]
    let mut replay = None;
    let mut checked_original_judgment = false;
    let result = (|| -> R<()> {
        let restored = if retain {
            k.levels.start_graph()?;
            graph_started = true;
            graph
                .as_deref_mut()
                .ok_or(ResourceError::Invariant)?
                .restore(&mut k)?
        } else {
            false
        };
        restored_graph = restored;
        if !restored {
            k.init()?;
        }
        if use_dag {
            #[cfg(feature = "cache-stats")]
            let start = (k.steps, std::time::Instant::now());
            // The serial reader is on the publication path. Give the
            // graph the same speculation window as an argument probe.
            // A stopped attempt drops its graph and pays for every step.
            // Workers have their own independent declaration window.
            let verified = if matches!(trial, Trial::Serial { .. }) {
                let saved = k.bounds;
                k.limit_total(k.steps.saturating_add(ARGS_BUDGET));
                let result = dag::run(&mut k, scoped, formation_proven);
                k.restore_bounds(saved);
                match result {
                    Err(KErr::Abort) => {
                        // Copying the theorem can cost more than finishing
                        // this check. Review progress after the ordinary
                        // probe's allowance. New checked inferences earn
                        // another window under the usual doubling rule.
                        if request.kind == Kind::Theorem
                            && request.parameters.is_empty()
                            && witness_probe_fits(k.b)
                        {
                            use crate::decode::primitive_decode::ordinary_session::WITNESS_PROBE_WORK;
                            k.deadline = k.steps.saturating_add(WITNESS_PROBE_WORK).min(MAX_STEPS);
                        }
                        false
                    }
                    other => other?,
                }
            } else {
                dag::run(&mut k, scoped, formation_proven)?
            };
            // A miss falls through to the full ordinary check. Both attempts
            // pay for their work, and use the same publication boundary.
            cache_event!(DagSteps, score(verified, k.steps - start.0));
            cache_event!(
                DagTime,
                score(verified, start.1.elapsed().as_nanos() as u64)
            );
            if verified {
                return Ok(());
            }
            #[cfg(feature = "cache-stats")]
            {
                replay = Some((verified, k.steps, std::time::Instant::now()));
            }
        }
        if matches!(trial, Trial::Serial { .. }) && retain {
            // Entries inherited from a previous declaration cannot earn time.
            k.checked_at_review = Some(k.infer_cache.len());
        }
        if retain && request.kind == Kind::Theorem {
            k.equation_body = k.checked_equation_body(request.name)?;
        }
        let alias_source = if retain {
            k.checked_alias_source(request)?
        } else {
            None
        };
        let checked_alias = alias_source == Some(true);
        if checked_alias && request.kind == Kind::Definition {
            return Ok(());
        }
        if retain
            && !formation_proven
            && request.kind == Kind::Theorem
            && alias_source.is_none()
            && request.all == [request.name]
            && let Some(value) = request.value
            && let Some(level) = k.joint_telescope(request.ty, value, 0, 0)?
        {
            if !k.is_zero(level)? {
                return no();
            }
            checked_original_judgment = true;
            return Ok(());
        }
        if !checked_alias && !formation_proven {
            let tt = k.infer(request.ty, 0, 0, true)?;
            let s = k.sort_of(tt)?;
            if request.kind == Kind::Theorem && !k.is_zero(s)? {
                return no();
            }
        }
        if let Some(value) = request.value {
            let tv = k.eval(request.ty, 0, 0)?;
            if request.kind == Kind::Theorem && alias_source.is_some() {
                k.seed_alias_type(value, tv)?;
            }
            if retain
                && request.kind == Kind::Definition
                && request.all == [request.name]
                && k.params.len() <= 8
                && (value.slot() as usize) < k.expression_end
                && !k.levels.has_raw_imax_rebuild()
            {
                k.body_probe = OriginalBodyProbe::Seeking {
                    root: value,
                    subject: value,
                };
            }
            k.check_expr(value, tv, 0)?;
            if matches!(k.body_probe, OriginalBodyProbe::Confirmed) {
                checked_original_judgment = true;
            }
            // Issue only from a completed check of both original roots. A
            // consumer of the formation fact can never certify another donor.
            if retain
                && request.kind == Kind::Theorem
                && !checked_alias
                && request.all == [request.name]
            {
                checked_original_judgment = true;
            }
        }
        Ok(())
    })();
    #[cfg(feature = "cache-stats")]
    if let Some((verified, before, when)) = replay {
        cache_event!(ReplaySteps, score(verified, k.steps - before));
        cache_event!(
            ReplayTime,
            score(verified, when.elapsed().as_nanos() as u64)
        );
        cache_event!(ReplayOutcome, lookup(result.is_ok()));
    }
    // Only a completed attempt may stage a snapshot. Publication belongs to
    // State, after all attempt/session cleanup and declaration installation.
    let result = match result {
        Ok(())
            if retain
                && (restored_graph
                    || k.steps >= CHARGE_BLOCK
                    || matches!(trial, Trial::Frozen { .. })) =>
        {
            graph
                .ok_or(ResourceError::Invariant)
                .map_err(KErr::from)
                .and_then(|owner| owner.capture(&mut k))
        }
        other => other,
    };
    let wants_quot = k.wants_quot && quot_types.is_none();
    let yielded = k.deadline < MAX_STEPS && matches!(result, Err(KErr::StepLimit)) && !wants_quot;
    let steps = k.steps - k.charged;
    let reserved = k.reserved;
    #[cfg(feature = "introspection")]
    markers::finish(
        begin,
        if matches!(trial, Trial::Serial { .. }) {
            "Serial"
        } else {
            "Frozen"
        },
        request.name,
        names,
        scope.before,
        k.steps,
        result.is_ok(),
    );
    #[cfg(feature = "introspection")]
    probe::report(
        request.name.0,
        &result,
        k.steps,
        [
            (
                "clo",
                k.clo_index.lookups,
                k.clo_index.hits,
                k.clo_index.off,
            ),
            (
                "val",
                k.val_index.lookups,
                k.val_index.hits,
                k.val_index.off,
            ),
            (
                "cell",
                k.cell_index.lookups,
                k.cell_index.hits,
                k.cell_index.off,
            ),
        ],
    );
    k.retire_into(&mut lane.arena);
    drop(k);
    let charge = budget.charge_work(steps);
    let release = budget.release(reserved);
    let cleanup = if graph_started {
        levels.end_graph(budget)
    } else {
        Ok(())
    };
    let finished = finish_attempt(
        result,
        charge,
        select_cleanup([release, cleanup]),
        wants_quot,
    );
    if let Some(owner) = retention {
        if matches!(finished, Ok((true, _))) {
            owner.record_checked_judgment(checked_original_judgment);
        } else {
            owner.abandon_source_judgments();
        }
    }
    finished.map(|(ok, quotient)| {
        let answer = if ok {
            Attempt::Checked
        } else if yielded {
            Attempt::Yield
        } else {
            Attempt::Miss
        };
        (answer, quotient)
    })
}

/// All three operations have completed before selecting a failure. A cleanup
/// internal error must dominate every support/resource decline.
fn finish_attempt(
    result: R<()>,
    charge: Result<(), ResourceError>,
    release: Result<(), ResourceError>,
    wants_quot: bool,
) -> Result<(bool, bool), super::normalization::HeadError> {
    let operation = match result {
        Err(KErr::Resource(error)) => Some(error.into()),
        _ => None,
    };
    let unsupported = matches!(result, Err(KErr::LiteralArithmetic))
        .then_some(UseError::LiteralArithmetic.into());
    if let Some(error) = super::normalization::full::select_failure([
        operation,
        charge.err().map(Into::into),
        release.err().map(Into::into),
        unsupported,
    ]) {
        return Err(error);
    }
    // Exhaustion supplies no judgment. The serial caller distinguishes
    // a stalled replay only after this cleanup has succeeded.
    Ok((matches!(result, Ok(())), wants_quot))
}

mod read_wide;

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    NatLit => 24,
    LInst => 20,
    ((u32, u32, u32, [u32; 8], [u32; 8]), (u32, [u32; 8])) => 112,
    ((u32, u32, u32, u32), u32) => 20,
    ((u32, [u32; 8], [u32; 8]), u32) => 72,
    ((u32, u64, u32), u32) => 24,
    (u32, u64) => 16,
    (u64, u32) => 16,
    ((u32, u32), ()) => 8,
    ((u32, u32), bool) => 12,
    (u32, LevelId) => 8,
    ((u8, u32, u32), LevelId) => 16,
    ((u32, u32), LevelId) => 12,
    ((u64, [u32; 16]), u32) => 80,
    ((u32, u32), (u32, u32)) => 16,
    ((u32, u32), u32) => 12,
    ((u32, u32, u32), (u32, bool)) => 20,
    ((u32, u32, u32), Inferred) => 12 + 4 * INFERENCE_WORDS,
    ((u32, u32, u32), u32) => 16,
    EnvNode => 12,
    Cell => 16,
    Meta => META_BYTES,
    Val => 20,
    ValueRow => 20 + META_BYTES,
    Option<(CandidateStamp<[u32; 2]>, u32)> => 16,
    Option<((NonZeroU32, (u32, u32, u32, u32, u32, u32)), ())> => 28,
    Option<((NonZeroU32, (u32, u32, u32)), u32)> => 20,
    Option<(NonZeroU32, u32)> => 8,
    Option<(CandidateStamp<()>, u32)> => 8,
    Option<((NonZeroU32, (u32, u32)), ())> => 12,
    CInfo => 64,
    MemoSlot => 20,
}

#[cfg(test)]
#[test]
fn stack_range_preserves_both_sides_of_the_frame_guard() {
    for base in [
        0,
        1,
        STACK_BUDGET - 1,
        STACK_BUDGET,
        STACK_BUDGET + 1,
        usize::MAX / 2,
        usize::MAX - STACK_BUDGET,
        usize::MAX - 1,
        usize::MAX,
    ] {
        let range = StackRange::from_base(base);
        for edge in [
            0,
            usize::MAX,
            base,
            base.saturating_sub(STACK_BUDGET),
            base.saturating_add(STACK_BUDGET),
        ] {
            for address in [edge.saturating_sub(1), edge, edge.saturating_add(1)] {
                assert_eq!(
                    range.contains(address),
                    base == 0 || base.abs_diff(address) <= STACK_BUDGET
                );
            }
        }
    }
}

struct KCandidate {
    constructor: u32,
    spine: u32,
    constructor_type: u32,
    major_type: u32,
}
