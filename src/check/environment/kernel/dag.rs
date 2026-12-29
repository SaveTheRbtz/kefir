//! Check a scoped declaration as a graph of immutable values.
//!
//! Before declaration entry the caller checked both original roots, including
//! the arguments of discarded redexes and the bodies of delayed binders.
//! Universe parameters in an original are names, not ordinal positions.
//! With coverage established for each declaration, unrelated formals need not
//! distinguish the same source under the same local bindings. Templates
//! retain their exact substitution and never authorize original syntax.
//!
//! Workers keep IDs private. Each graph travels with the constant and
//! universe stores those IDs address. The statement can be established
//! before the body. Only a completed declaration permits publication
//! of retained subderivations.
//!
//! See heap for structural identity, typing for the two inference modes,
//! reduce for head reduction and compare for exact conversion receipts.
use super::*;
use crate::resource::release_vec;

mod apart;
mod compare;
mod descent;
mod directory;
mod heap;
mod program;
mod readback;
mod reduce;
pub(crate) use readback::Readback;
mod typing;

// Zero is a value ID. NONE is reserved throughout the kernel.
type Id = u32;
// The source walker and compiled substitutions use the same inline width.
const MAX_ARITY: usize = 15;

#[derive(Clone, Copy, Eq, PartialEq)]
struct Scope {
    body: ExprId,
    env: u32,
    // NONE for an occurrence to be checked. Otherwise a substitution index,
    // including zero for the identity substitution.
    li: u32,
}

#[derive(Clone, Copy, Eq, PartialEq, Default)]
struct Args {
    start: u32,
    len: u32,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Node {
    Inherited(ExprId, u32),      // A checked domain and its original environment.
    InheritedLet(ExprId, Scope), // Checked annotation and unevaluated RHS.
    Var(u32, Id),                // Rank among variables with exactly this domain.
    Sort(LevelId),
    Const(u32, u32), // Constant and universe instance.
    // Head and operands are immutable. Only the unused fourth
    // payload word may change, independently of structural identity.
    App(Id, Args, u32),
    Lam(Id, Scope),
    Pi(Id, Scope),
    // The Pi inferred for a lambda. Its codomain is the type of the body.
    Fun(Id, Scope),
    // Declared type and body closure, with the value in the innermost slot.
    Let(Id, Scope, bool), // Preserve the nondependent flag for schema readback.
    Proj(u32, u32, Id),
    Ascribed(Id, Id), // A substitution that preserves a declared type.
    Small(u32, u32),  // Low and high halves of a machine natural.
    Wide(u32),        // Computed natural in the kernel's literal store.
    Lit(ExprId),
}

// These annotations are separate from the immutable identity. A type
// computed during conversion remains provisional until verification.
#[derive(Clone, Copy)]
struct Info {
    inferred: Id,
    reduction: Id,
    // Read through normal(). A tagged word holds a Pi or constant
    // program, a lambda expectation, a projected operand or a synthetic
    // Fun's constant codomain. Only the matching node can read it.
    whnf: u32,
}

const TYPED_BIT: u32 = 1 << 31;
// publish() reserves this value. It marks a lambda whose domain
// and body are verified but whose synthetic Pi was never demanded.
const CHECKED_LAMBDA: Id = TYPED_BIT - 1;
impl Info {
    // A definition or Pi can carry a substitution program until it has a WHNF.
    // No program offset or lambda expectation can be read as a WHNF.
    #[inline(always)]
    fn normal(self) -> Id {
        if self.whnf < TYPED_BIT {
            self.whnf
        } else {
            NONE
        }
    }

    #[inline]
    fn ty(self) -> Id {
        if self.inferred < CHECKED_LAMBDA {
            self.inferred
        } else {
            NONE
        }
    }
    #[inline]
    fn known(self) -> Id {
        let t = self.inferred & !TYPED_BIT;
        if t < CHECKED_LAMBDA { t } else { NONE }
    }
    #[inline]
    fn remember(&mut self, ty: Id) {
        debug_assert!(ty < TYPED_BIT - 1);
        if self.inferred == NONE {
            self.inferred = TYPED_BIT | ty;
        }
    }
    #[inline]
    fn verify(&mut self, ty: Id) {
        debug_assert!(ty <= CHECKED_LAMBDA);
        self.inferred = ty;
    }

    // A high tag implies self-core, for both a cached unfolding
    // and the first successful comparison of a bare binder.
    #[inline]
    fn core(self, id: Id) -> Id {
        if self.reduction == NONE || self.reduction < TYPED_BIT {
            self.reduction
        } else {
            id
        }
    }
}

// A bare binder is already in core form and has no delta step.
// Its reduction word can hold a smaller ID (29 bits), the comparison
// premise (2 bits) and the self-core tag. Class 3 is never used, so
// even the largest encodable receipt is distinct from NONE.
#[inline(always)]
fn binder_owner(id: Id, node: Node) -> bool {
    id < (1 << 29) && matches!(node, Node::Lam(..) | Node::Pi(..) | Node::Fun(..))
}

impl Dag<'_, '_, '_, '_> {
    // The node is part of the tag. Only this accessor can read the
    // payload as an unfolding, including during alias-path compression.
    #[inline]
    fn cached_delta(&self, id: Id) -> Id {
        let word = self.info(id).reduction;
        if word != NONE
            && word >= TYPED_BIT
            && matches!(self.node(id), Node::Const(..) | Node::App(..))
        {
            word ^ TYPED_BIT
        } else {
            NONE
        }
    }
}

// The arena identities, eigenvariable counter and payload charge are one
// ownership unit. No borrowed context, lexical cursor or pending check survives.
#[derive(Default)]
pub(super) struct Stored {
    h: heap::Heap,
    reserved: u64,
    next_local: u32,
}
crate::resource::charged::charged! {
    Vec<u64> => 24,
    Vec<Id> => 24,
}

const VACANT: ContextRow = ContextRow {
    pair: 0,
    instance: 0,
    result: NONE,
};
const CONTEXTS: usize = 1 << 18;

#[derive(Default)]
struct Contexts {
    rows: Vec<ContextRow>,
    // One monotone bit per *maximum-size* direct bucket. Travels only
    // with its graph, independent of direct table growth and replacement.
    protected: Vec<u64>,
    occupied: usize,
}

impl Contexts {
    const WORDS: usize = CONTEXTS / u64::BITS as usize;
    const BYTES: u64 = (Self::WORDS * crate::resource::charged::bytes::<u64>()) as u64;

    // This filter carries no value and grants no checking authority.
    // Mark before descent, so at most one protected miss per bucket can
    // bypass Exact. Interrupted evaluations and colliding keys merely
    // force an earlier exact probe. No word is ever cleared in a graph.
    #[inline]
    fn first_protected(
        &mut self,
        address: usize,
        budget: &mut Budget,
        reserved: &mut u64,
    ) -> R<bool> {
        if self.protected.is_empty() {
            // Exact lookup is still available when this optional filter
            // would exceed either of the remaining budgets.
            if !budget.has_storage_headroom(Self::BYTES)
                || !budget.has_work_headroom(Self::WORDS as u64)
            {
                return Ok(false);
            }
            budget.charge_work(Self::WORDS as u64)?;
            room(budget, reserved, &mut self.protected, Self::WORDS)?;
            self.protected.resize(Self::WORDS, 0);
        }
        let bucket = address & (CONTEXTS - 1);
        let word = &mut self.protected[bucket / u64::BITS as usize];
        let bit = 1u64 << (bucket % u64::BITS as usize);
        let old = *word;
        *word = old | bit;
        Ok(old & bit == 0)
    }

    #[inline]
    fn promote(&mut self, pair: u64, instance: u32, result: Id) {
        // The direct table may still be empty. A promotion cannot allocate.
        if !self.needs_room() {
            self.install(
                ContextRow {
                    pair,
                    instance,
                    result,
                },
                Self::address(pair, instance),
            );
        }
    }

    #[inline(always)]
    fn address(pair: u64, li: u32) -> usize {
        // For fixed bindings and universes, consecutive syntax rows
        // occupy consecutive buckets, wrapping at the table boundary.
        // Only placement wraps. A hit still requires the full key.
        let slot = pair as u32;
        let capture = (pair >> 32) as u32;
        let instance = if li == NONE { 0 } else { li };
        slot.wrapping_add(capture.wrapping_mul(0x6659_fd93))
            .wrapping_add(instance.wrapping_mul(0x85eb_ca6b)) as usize
    }

    // Identity templates can use original syntax. The reverse would
    // lose premises discarded by beta or zeta. Only instance zero can
    // match a vacant row, so an original (li == NONE) can determine
    // a hit entirely from the key, including a result of ID zero.
    #[inline(always)]
    fn probe<const TEMPLATE: bool>(&self, pair: u64, li: u32, address: usize) -> Option<Id> {
        if self.rows.is_empty() {
            return None;
        }
        let row = self.rows[address & (self.rows.len() - 1)];
        let hit = row.pair == pair
            && (row.instance == li || (TEMPLATE && li == 0 && row.instance == NONE))
            && (li != VACANT.instance || row.result != NONE);
        hit.then_some(row.result)
    }

    // The low bits of the address stay fixed. On doubling a row can only
    // remain in its old slot or move to its unique upper-half partner.
    #[cold]
    fn grow(&mut self, budget: &mut Budget, reserved: &mut u64) -> R<()> {
        let old = self.rows.len();
        let new = (2 * old).max(LOSSY_START);
        room(budget, reserved, &mut self.rows, new - old)?;
        self.rows.resize(new, VACANT);
        for i in 0..old {
            let row = self.rows[i];
            if row.result != NONE && Self::address(row.pair, row.instance) & old != 0 {
                self.rows[i + old] = row;
                self.rows[i] = VACANT;
            }
        }
        Ok(())
    }

    // Recompute the masked address after recursion. A child can grow the table or replace this very bucket.
    #[inline]
    fn publish(
        &mut self,
        row: ContextRow,
        address: usize,
        budget: &mut Budget,
        reserved: &mut u64,
    ) -> R<bool> {
        if self.needs_room() {
            self.grow(budget, reserved)?;
        }
        Ok(self.install(row, address))
    }

    #[inline]
    fn needs_room(&self) -> bool {
        self.rows.len() < CONTEXTS && self.occupied * 2 >= self.rows.len()
    }

    #[inline]
    fn install(&mut self, row: ContextRow, address: usize) -> bool {
        debug_assert_ne!(row.result, NONE);
        debug_assert!(!self.needs_room());
        let size = self.rows.len();
        let slot = &mut self.rows[address & (size - 1)];
        let displaced = slot.result != NONE;
        *slot = row;
        self.occupied += usize::from(!displaced);
        #[cfg(feature = "cache-stats")]
        if displaced {
            crate::cache_stats::Cache::DagContexts.evict();
        }
        cache_event!(
            DagContexts,
            admit(
                self.occupied,
                size,
                (size * crate::resource::charged::bytes::<ContextRow>()) as u64
            )
        );
        displaced
    }
}

// Each link in the display holds an immutable environment's parent
// and bound value, in lexical order. Only the current graph can use
// these identities. The display is discarded on a graph switch.
const WINDOW: usize = 2 * u32::BITS as usize;

struct Display {
    root: u32,
    start: usize,
    // Number of edges recorded. Only the last parent may be zero.
    depth: usize,
    links: [(u32, Id); WINDOW],
}

impl Display {
    #[inline]
    fn at(&self, i: usize) -> (u32, Id) {
        debug_assert!(i < self.depth);
        self.links[self.start.wrapping_add(i) & (WINDOW - 1)]
    }

    #[inline]
    fn ancestor(&self, skip: usize) -> u32 {
        if skip == 0 {
            self.root
        } else {
            self.at(skip - 1).0
        }
    }

    #[inline]
    fn cached(&self, env: u32, skip: u32) -> Option<u32> {
        if self.root == env && skip as usize <= self.depth {
            Some(self.ancestor(skip as usize))
        } else {
            None
        }
    }
}

impl Default for Display {
    fn default() -> Self {
        Self {
            root: 0,
            start: 0,
            depth: 0,
            links: [(0, 0); WINDOW],
        }
    }
}

// Save the next unfinished step only when a bounded probe yields.
// A slot is local to this attempt and call depth. A different operation
// may replace it. Only exact immutable inputs can consume it.
#[derive(Clone, Copy)]
enum Frame {
    Empty,
    Reduce {
        root: Id,
        current: Id,
        hops: u64,
    },
    Compare {
        left: Args,
        right: Args,
        next: u32,
    },
    Apply {
        root: Id,
        args: Args,
        verify: bool,
        next: u32,
        ty: Id,
        pending: Option<Scope>,
    },
}
crate::resource::charged::charged! {
    Frame => 40,
    (ExprId, ExprId, u32) => 12,
    ((ExprId, ExprId, u32), ()) => 12,
}

struct Dag<'k, 'e, 'w, 'r> {
    // Checked statement or motive, its lexical environment and graph value.
    target: Option<(Expression<'w>, u32, Id)>,
    fork: Option<Fork<'k>>,
    k: &'k mut Kernel<'e, 'w, 'r>,
    h: heap::Heap,
    // Input syntax available for checking. Private formation queries include
    // generated syntax here, without changing the environment's authority.
    source_end: usize,
    source_levels: usize,
    reserved: u64,
    next_local: u32,
    conflict_work: u64,
    display: Display,
    // Per subject and instantiated record (including verification mode),
    // keep the last field index and the constructor Pi at that field.
    projection_prefix: Map<(Id, Id), (u32, Id)>,
    descent: descent::Descent,
    // An unfinished congruence can justify one more attempt at the
    // equation that would otherwise restart an entire declaration.
    uncertain: bool,
    // The result will be matched as syntax. Eager simplification beneath
    // the demanded head would alter the generated recursor schema.
    preserve_syntax: bool,
    // The retry of a mandatory equation inherits the enclosing work limit.
    finishing: bool,

    suspended: Vec<Frame>,
    misses: Map<(Id, Id), u32>,
    scratch_bytes: u64,
}
pub(super) fn run(
    k: &mut Kernel<'_, '_, '_>,
    scoped: ScopedRequest<'_, '_>,
    formed: &mut bool,
    fork: Option<Fork<'_>>,
) -> R<bool> {
    let depth = k.depth;
    let mut dag = Dag::new(k);
    dag.fork = fork;
    let result = dag.restore_graph().and_then(|()| {
        let mark = dag.next_local;
        let checked = dag.declaration(scoped, formed);
        if dag.next_local != mark {
            return Err(ResourceError::Invariant.into());
        }
        checked
    });
    cache_event!(DagAttempt, lookup(result.is_ok()));
    dag.finish(result, depth)
}

// A private formation graph can return a sort or reified syntax. Neither
// contains graph identities or retains the checked context.
pub(super) fn formation(
    k: &mut Kernel<'_, '_, '_>,
    input: &mut FormationInput<'_>,
    source: (usize, usize),
) -> R<Option<LevelId>> {
    k.init()?;
    let depth = k.depth;
    let mut dag = Dag::new(k);
    (dag.source_end, dag.source_levels) = source;
    let result = (|| {
        use FormationInput::*;
        match *input {
            Expression(e) => {
                let ty = dag.eval(e, 0, NONE)?;
                let inferred = dag.infer(ty)?;
                dag.require_sort::<true>(inferred).map(Some)
            }
            FormedField(field) => {
                let ty = dag.eval(field.expr(), 0, 0)?;
                let inferred = dag.known(ty)?;
                dag.sort_of(inferred).map(Some)
            }
            Head(e, ref mut out) => {
                out.expose(&mut dag, e)?;
                Ok(None)
            }
            WellTyped(e) => {
                let term = dag.eval(e, 0, NONE)?;
                dag.infer(term)?;
                Ok(None)
            }
            Rule(root, expected) => {
                let ty = dag.eval(expected, 0, NONE)?;
                let inferred = dag.infer(ty)?;
                dag.sort_of(inferred)?;
                let term = dag.eval(root, 0, NONE)?;
                dag.check(term, ty)?;
                Ok(None)
            }
            SameType(left, right) => {
                let a = dag.eval(left, 0, 0)?;
                let b = dag.eval(right, 0, 0)?;
                dag.verify_equal(a, b)?;
                Ok(None)
            }
        }
    })();
    let result = if dag.next_local == 0 {
        result
    } else {
        Err(ResourceError::Invariant.into())
    };
    // Preserve the original error after releasing the graph.
    dag.finish(result.map(drop), depth)?;
    result
}

impl<'k, 'e, 'w, 'r> Dag<'k, 'e, 'w, 'r> {
    fn new(k: &'k mut Kernel<'e, 'w, 'r>) -> Self {
        Self {
            target: None,
            fork: None,
            source_end: k.expression_end,
            source_levels: k.level_end,
            k,
            h: heap::Heap::default(),
            reserved: 0,
            next_local: 0,
            conflict_work: 0,
            display: Display::default(),
            projection_prefix: Map::default(),
            suspended: Vec::new(),
            descent: descent::Descent::default(),
            uncertain: false,
            preserve_syntax: false,
            finishing: false,

            misses: Map::default(),
            scratch_bytes: 0,
        }
    }

    // Move the payload reservation without releasing it to the allocator.
    #[inline]
    fn frame(&self) -> Option<&Frame> {
        self.suspended.get(self.k.depth as usize)
    }

    #[cold]
    fn suspend(&mut self, frame: Frame) -> R<()> {
        let depth = self.k.depth as usize;
        if depth >= self.suspended.len() {
            let extra = depth + 1 - self.suspended.len();
            room(
                self.k.b,
                &mut self.scratch_bytes,
                &mut self.suspended,
                extra,
            )?;
            self.suspended.resize(depth + 1, Frame::Empty);
        }
        self.suspended[depth] = frame;
        Ok(())
    }

    fn restore_graph(&mut self) -> R<()> {
        self.k.reserved = self
            .k
            .reserved
            .checked_sub(self.k.graph.dag.reserved)
            .ok_or(ResourceError::Invariant)?;
        let state = std::mem::take(&mut self.k.graph.dag);
        self.h = state.h;
        self.reserved = state.reserved;
        self.next_local = state.next_local;
        self.conflict_work = 0;
        self.display.root = 0;
        self.display.depth = 0;
        Ok(())
    }

    fn finish(&mut self, mut result: R<()>, depth: u32) -> R<bool> {
        drop(std::mem::take(&mut self.suspended));
        drop(std::mem::take(&mut self.misses));
        drop(std::mem::take(&mut self.projection_prefix));
        self.k.b.release(std::mem::take(&mut self.scratch_bytes))?;
        if self.k.depth != depth {
            result = Err(ResourceError::Invariant.into());
        }
        let state = Stored {
            h: std::mem::take(&mut self.h),
            reserved: std::mem::take(&mut self.reserved),
            next_local: std::mem::take(&mut self.next_local),
        };
        // Only a fully verified graph can cross a declaration boundary.
        let error = match result {
            Ok(()) => {
                if let Some(total) = self.k.reserved.checked_add(state.reserved) {
                    self.k.reserved = total;
                    self.k.graph.dag = state;
                    return Ok(true);
                }
                ResourceError::Counter.into()
            }
            Err(error) => error,
        };
        let bytes = state.reserved;
        drop(state);
        self.k.b.release(bytes)?;
        match error {
            KErr::Unsupported | KErr::LiteralArithmetic => Ok(false),
            _ => Err(error),
        }
    }

    // next_local is the sole cursor into domains. Both derive and equal
    // restore it on every return, including errors and failed speculation.
    // An unrelated binder leaves this local's graph identity unchanged.
    // At greater depths the absolute slot has a disjoint tag and needs
    // no scan. The unused range between these tags names checked locals.
    const DEPTH_KEY: u32 = 1 << 31;
    const FIRST_FREE: u32 = 129;
    #[inline]
    fn fresh(&mut self, ty: Id) -> R<Id> {
        let depth = self.next_local;
        let x = if depth < Self::FIRST_FREE {
            self.k.b.charge_work(u64::from(depth))?;
            let i = depth as usize;
            // An unchanged prefix gives exactly the same rank for ty.
            // Reuse only the variable identity, never its typing premise.
            debug_assert!(i <= self.h.locals.len() && self.h.locals.len() <= self.h.domains.len());
            if i < self.h.locals.len() && self.h.domains[i] == ty {
                let id = self.h.locals[i];
                debug_assert!(
                    self.node(id)
                        == Node::Var(super::bindings::binder_rank(&self.h.domains[..i], ty), ty)
                );
                id
            } else {
                // A changed ancestor can change the ranks of all later
                // variables, even if their own domains remain identical.
                self.h.locals.truncate(i);
                let domains = &mut self.h.domains;
                if i == domains.len() {
                    // Reserve both arrays at the high-water mark. Rewriting
                    // an inactive suffix cannot allocate or charge twice.
                    debug_assert_eq!(self.h.locals.len(), i);
                    room(self.k.b, &mut self.reserved, domains, 1)?;
                    room(self.k.b, &mut self.reserved, &mut self.h.locals, 1)?;
                    domains.push(ty);
                } else {
                    domains[i] = ty;
                }
                let rank = super::bindings::binder_rank(&domains[..i], ty);
                let id = self.mk(Node::Var(rank, ty))?;
                self.h.locals.push(id);
                id
            }
        } else if depth < Self::DEPTH_KEY {
            self.mk(Node::Var(Self::DEPTH_KEY | depth, ty))?
        } else {
            return no();
        };
        self.next_local = depth + 1;
        Ok(x)
    }

    // An active local has a fixed declaration and type for this entire
    // private query. Only generated telescope assumptions are Free nodes.
    #[cold]
    fn checked_free(&mut self, id: u32) -> R<Id> {
        let Some(context) = self.k.checked_context else {
            return no();
        };
        let local = context.get(id, self.k.b)?;
        let ty = self.eval(local.ty(), 0, 0)?;
        if id >= Self::DEPTH_KEY - Self::FIRST_FREE {
            return no();
        }
        self.mk(Node::Var(Self::FIRST_FREE + id, ty))
    }

    #[inline]
    fn binder(&mut self, lambda: bool, domain: Id, body: ExprId, env: u32, li: u32) -> R<Id> {
        let n = self.k.exprs.get(body, self.k.b)?;
        let li = if li != NONE && !n.has_param() && !n.has_free() {
            0
        } else {
            li
        };
        let scope = Scope { body, env, li };
        match n.plain_binding_mask() {
            Some(mask) => self.captured_binder(lambda, domain, scope, mask >> 1, None),
            None => self.wide_binder(lambda, domain, scope, n),
        }
    }

    // The binder owns bit zero. Any higher word or incomplete plan still
    // requires the whole environment. The exact low word can have gaps
    // that the inline range cannot represent.
    #[inline(never)]
    fn wide_binder(&mut self, lambda: bool, domain: Id, scope: Scope, n: Expression<'w>) -> R<Id> {
        if n.fits_binding_word()
            && let Some(mask) = self.wide_mask(scope.body, n.loose_range())?
        {
            return self.captured_slots::<false>(lambda, domain, scope, mask >> 1, Args::default());
        }
        self.mk(if lambda {
            Node::Lam(domain, scope)
        } else {
            Node::Pi(domain, scope)
        })
    }

    fn wide_mask(&mut self, body: ExprId, visits: u32) -> R<Option<u64>> {
        let slots = &mut self.h.masks;
        if slots.is_empty() {
            // Index by the low half of a source ID. Compare the whole ID on
            // every hit. Even on the largest inputs this costs 768 KiB per
            // graph. Leave short probes and tight budgets on the old path.
            const ROWS: usize = 1 << u16::BITS;
            const BYTES: u64 = (ROWS * crate::resource::charged::bytes::<[u32; 3]>()) as u64;
            if self.k.limit.saturating_sub(self.k.steps) < ROWS as u64
                || !self.k.b.has_storage_headroom(BYTES)
                || !self.k.b.has_work_headroom(ROWS as u64)
            {
                return Ok(None);
            }
            self.k.steps_by(ROWS as u64)?;
            room(self.k.b, &mut self.reserved, slots, ROWS)?;
            slots.resize(ROWS, [NONE, 0, 0]);
        }
        self.k.binder_mask(body, visits, slots)
    }

    #[inline]
    fn extend_for_body(&mut self, env: u32, x: Id, n: Expression<'w>) -> R<u32> {
        match n.plain_binding_mask() {
            Some(0) => Ok(0),
            Some(mask) if mask & 1 == 0 => {
                cache_event!(DagAbsent, lookup(true));
                self.push(env, 0)
            }
            _ => {
                cache_event!(DagAbsent, lookup(false));
                self.push(env, x)
            }
        }
    }
    #[inline]
    fn body(&mut self, s: Scope, arg: Id) -> R<Id> {
        let row = self.k.exprs.get(s.body, self.k.b)?;
        self.open_body(s, row, arg)
    }
    #[inline]
    fn open_body(&mut self, s: Scope, row: Expression<'w>, arg: Id) -> R<Id> {
        if s.li == NONE && s.body.slot() as usize >= self.source_end {
            return no();
        }
        if let Some(i) = row.bound_index() {
            return if i == 0 {
                Ok(arg)
            } else {
                self.slot(s.env, i - 1)
            };
        }
        debug_assert_ne!(arg, NONE);
        if s.li == NONE {
            if let Some((base, outer, id)) = self.target
                && row.depth() == base.depth()
                && row.loose_range() > base.loose_range()
                && self.weakened(base, outer, row, s.env)?
            {
                return Ok(id);
            }
            self.read_scoped::<true>(row, s.env, NONE, arg)
        } else {
            self.read_scoped::<false>(row, s.env, s.li, arg)
        }
    }
    // A motive often repeats the checked statement under extra binders.
    // Its newest slot is still pending. Neither depth nor ancestry proves
    // equality: verify every shifted free index and every local binder.
    fn weakened(
        &mut self,
        base: Expression<'w>,
        outer: u32,
        row: Expression<'w>,
        env: u32,
    ) -> R<bool> {
        let by = row.loose_range() - base.loose_range();
        self.k.steps_by(u64::from(by))?;
        let prefix = self.ancestor(env, by - 1)?;
        let skip = u32::from(prefix != outer);
        // A motive may have been checked with a different scrutinee.
        // In that case its body must never read the mismatched slot.
        if skip != 0 && (prefix == 0 || outer == 0 || self.outer(prefix) != self.outer(outer)) {
            return Ok(false);
        }
        let mut bytes = 0;
        let mut todo = Vec::new();
        let result = (|| {
            use ExprKind::*;
            let exprs = self.k.exprs;
            let mut seen = Map::default();
            self.k.b.grow_vec(&mut todo, 1)?;
            todo.push((base.id(), row.id(), 0));
            while let Some((x, y, bound)) = todo.pop() {
                self.k.step()?;
                let a = exprs.get(x, self.k.b)?;
                if x == y && a.loose_range() <= bound || seen.contains_key(&(x, y, bound)) {
                    continue;
                }
                let b = exprs.get(y, self.k.b)?;
                if a.depth() != b.depth() {
                    return Ok(false);
                }
                map_put(self.k.b, &mut bytes, &mut seen, (x, y, bound), ())?;
                let needed = todo.len() + 3;
                self.k.b.grow_vec(&mut todo, needed)?;
                let a = a.kind(exprs, self.k.levels, self.k.b)?;
                let b = b.kind(exprs, self.k.levels, self.k.b)?;
                match (a, b) {
                    (Bound(i), Bound(j)) if i < bound && i == j => (),
                    (Bound(i), Bound(j)) if i >= bound + skip && i.checked_add(by) == Some(j) => (),
                    (App(f, x), App(g, y)) => todo.extend([(x, y, bound), (f, g, bound)]),
                    (Lambda(_, d, t, _), Lambda(_, e, u, _)) | (Pi(_, d, t, _), Pi(_, e, u, _)) => {
                        todo.extend([(t, u, bound + 1), (d, e, bound)])
                    }
                    (Projection(c, i, x), Projection(d, j, y)) if c == d && i == j => {
                        todo.push((x, y, bound))
                    }
                    (Let(_, d, v, t, k), Let(_, e, w, u, l)) if k == l => {
                        todo.extend([(t, u, bound + 1), (v, w, bound), (d, e, bound)])
                    }
                    _ => return Ok(false),
                }
            }
            Ok(true)
        })();
        release_vec(todo, self.k.b)?;
        self.k.b.release(bytes)?;
        result
    }

    #[inline]
    fn inst(&mut self, binder: Id, arg: Id) -> R<Id> {
        match self.node(binder) {
            Node::Lam(_, s) | Node::Pi(_, s) => self.body(s, arg),
            Node::Let(_, s, _) => self.body(
                Scope {
                    env: self.outer(s.env),
                    ..s
                },
                arg,
            ),
            Node::Fun(domain, s) => {
                let result = self.info(binder).whnf;
                if result >= TYPED_BIT && result != NONE {
                    return Ok(result ^ TYPED_BIT);
                }
                let arg = if self.info(arg).known() == domain {
                    arg
                } else {
                    self.mk(Node::Ascribed(domain, arg))?
                };
                let body = self.body(s, arg)?;
                self.known(body)
            }
            _ => no(),
        }
    }
    // li==NONE is reserved for occurrences needing checking. A typed template
    // with no universe substitution must not satisfy a source-use check.
    #[inline]
    fn eval(&mut self, e: ExprId, env: u32, li: u32) -> R<Id> {
        if li == NONE {
            self.read::<true>(e, env, NONE)
        } else {
            self.read::<false>(e, env, li)
        }
    }
    // Select the origin once per tree. Nested application operands share
    // it, including operands that occur only under a discarded redex.
    #[inline]
    fn read<const SRC: bool>(&mut self, e: ExprId, env: u32, li: u32) -> R<Id> {
        let li = if SRC { NONE } else { li };
        if li == NONE && e.slot() as usize >= self.source_end {
            return no();
        }
        let n = self.k.exprs.get(e, self.k.b)?;
        self.read_row::<SRC>(n, env, li)
    }
    #[inline(always)]
    fn read_row<const SRC: bool>(&mut self, n: Expression<'w>, env: u32, li: u32) -> R<Id> {
        if let Some(i) = n.bound_index() {
            return self.slot(env, i);
        }
        self.read_scoped::<SRC>(n, env, li, NONE)
    }

    // The caller charges the entire skipped distance, including any
    // pending slot. A short prefix can already be in the display from
    // a deeper read. Only fill the display on a long miss.
    #[inline]
    fn ancestor(&mut self, mut env: u32, skip: u32) -> R<u32> {
        if let Some(owner) = self.display.cached(env, skip) {
            return Ok(owner);
        }
        if skip >= 8 {
            if env == 0 {
                return no();
            }
            return self.resolve_ancestor(env, skip);
        }
        for _ in 0..skip {
            if env == 0 {
                return no();
            }
            env = self.outer(env);
        }
        Ok(env)
    }

    // Only the cache key drops the unused prefix. A miss still evaluates
    // the expression at its original de Bruijn indices.
    #[inline(never)]
    fn range_key(&mut self, n: Expression<'w>, env: u32) -> R<u32> {
        let Some((skip, end)) = n.wide_interval() else {
            return Ok(env);
        };
        // Beyond the lexical display, even a warm lookup would have
        // to walk the tail again. Keep the constant-time full key there.
        if skip >= WINDOW as u32 {
            return Ok(env);
        }
        if skip + 1 == end {
            return self.slot(env, skip);
        }
        self.k.steps_by(u64::from(skip))?;
        self.ancestor(env, skip)
    }
    // A binder can leave its newest slot pending until a context miss.
    // The key is either one captured value, an ancestor environment, or
    // the whole environment. Only the last case needs the extension to
    // probe. An ordinary read has no pending slot and compiles as before.
    #[inline(always)]
    fn read_scoped<const SRC: bool>(
        &mut self,
        n: Expression<'w>,
        mut env: u32,
        li: u32,
        mut pending: Id,
    ) -> R<Id> {
        let e = n.id();
        // Both a range of zero and an empty mask ignore all bindings.
        // No need to decode the representation or flags in this case.
        let capture = if !n.has_loose_bvars() {
            env = 0;
            pending = NONE;
            0
        } else {
            let mask = n.plain_binding_mask();
            if pending != NONE {
                let absent = mask.is_some_and(|m| m & 1 == 0);
                cache_event!(DagAbsent, lookup(absent));
                if absent {
                    // Keep the existing canonical placeholder on a miss.
                    pending = 0;
                } else if mask != Some(1) {
                    env = self.push(env, pending)?;
                    pending = NONE;
                }
            }
            match mask {
                Some(mask) if mask.is_power_of_two() => {
                    let i = mask.trailing_zeros();
                    if pending == NONE {
                        self.slot(env, i)?
                    } else {
                        self.k.step()?; // logical read of the pending slot
                        if i == 0 {
                            pending
                        } else {
                            self.slot(env, i - 1)?
                        }
                    }
                }
                Some(mask) if mask & 1 == 0 => {
                    let skip = mask.trailing_zeros();
                    self.k.steps_by(u64::from(skip))?;
                    let skip = skip - u32::from(pending != NONE);
                    self.ancestor(env, skip)?
                }
                None => self.range_key(n, env)?,
                _ => env,
            }
        };
        let li = if li != NONE && !n.has_param() && !n.has_free() {
            0
        } else {
            li
        };
        let pair = u64::from(e.slot()) | (u64::from(capture) << 32);
        let address = Contexts::address(pair, li);
        // A checked local's identity includes its type. Reusing an
        // original Pi for an identity template would change that type's
        // closure marker whenever a source read displaced the template.
        let hit = if SRC || self.k.checked_context.is_some() {
            self.h.contexts.probe::<false>(pair, li, address)
        } else {
            self.h.contexts.probe::<true>(pair, li, address)
        };
        cache_event!(DagContexts, lookup(hit.is_some()));
        if let Some(id) = hit {
            cache_event!(DagSources, lookup(true));
            return Ok(id);
        }
        if pending != NONE {
            env = self.push(env, pending)?;
        }
        self.eval_new::<SRC>(n, env, li, pair, address)
    }

    #[inline(never)]
    fn eval_new<const SRC: bool>(
        &mut self,
        n: Expression<'w>,
        env: u32,
        li: u32,
        pair: u64,
        address: usize,
    ) -> R<Id> {
        // Repeatedly colliding parents of a shared DAG can amplify work
        // exponentially in an unguarded direct cache. When conflicting
        // writes cost a table's worth of steps in this attempt, resolve
        // further misses exactly. The existing meter includes the children,
        // so wide rows consume this allowance faster than cheap leaves.
        if self.conflict_work >= CONTEXTS as u64 {
            return self.eval_protected(n, env, li, (pair >> 32) as u32);
        }
        cache_event!(DagSources, lookup(false));
        let before = self.k.steps;
        let prior = self.conflict_work;
        self.k.enter()?;
        let result = self.build::<SRC>(n, env, li);
        self.k.leave();
        let id = result?;
        let row = ContextRow {
            pair,
            instance: li,
            result: id,
        };
        if self
            .h
            .contexts
            .publish(row, address, self.k.b, &mut self.reserved)?
        {
            // Charge the union of conflicting subtrees to the heuristic.
            // The parent interval already covers any displaced children.
            // The actual step and storage ledgers are unchanged.
            self.conflict_work = prior.saturating_add(self.k.steps - before);
        }
        Ok(id)
    }

    // Existing exact directory, only used to break conflict amplification.
    // A direct insertion pending in an older frame cannot evict these rows.
    #[cold]
    fn eval_protected(&mut self, n: Expression<'w>, env: u32, li: u32, capture: u32) -> R<Id> {
        let pair = u64::from(n.id().slot()) | (u64::from(capture) << 32);
        if n.is_application()
            && self.h.contexts.first_protected(
                Contexts::address(pair, li),
                self.k.b,
                &mut self.reserved,
            )?
        {
            cache_event!(DagSources, lookup(false));
            let id = self.evaluate_source(n, env, li)?;
            self.h.contexts.promote(pair, li, id);
            return Ok(id);
        }
        let vacancy = match self.h.source.dag_source(n.id().slot(), capture, li) {
            MemoProbe::Hit(id) => {
                cache_event!(Evaluation, lookup(true));
                cache_event!(DagSources, lookup(true));
                // Keep the exact entry as the backstop against direct collisions.
                self.h.contexts.promote(pair, li, id);
                return Ok(id);
            }
            MemoProbe::Miss(place) => place,
        };
        cache_event!(Evaluation, lookup(false));
        cache_event!(DagSources, lookup(false));
        let id = self.evaluate_source(n, env, li)?;
        self.h
            .source
            .insert_probed(id, vacancy, self.k.b, &mut self.reserved)?;
        Ok(id)
    }

    #[inline]
    fn evaluate_source(&mut self, n: Expression<'w>, env: u32, li: u32) -> R<Id> {
        self.k.enter()?;
        let r = if li == NONE {
            self.build::<true>(n, env, li)
        } else {
            self.build::<false>(n, env, li)
        };
        self.k.leave();
        r
    }
    // Collect a wide application spine once, in reverse order.
    #[cold]
    fn wide(&mut self, mut head: ExprId, suffix: &[u32], env: u32, li: u32) -> R<Id> {
        let mut args = Vec::new();
        let r = (|| {
            self.k.b.grow_vec(&mut args, suffix.len())?;
            args.extend(suffix.iter().rev().copied());
            loop {
                let node = self.k.exprs.get(head, self.k.b)?;
                let Some((f, a)) = node.application_operands(self.k.b) else {
                    break;
                };
                self.k.step()?;
                let needed = args.len() + 1;
                self.k.b.grow_vec(&mut args, needed)?;
                args.push(a.slot());
                head = f;
            }
            args.reverse();
            let f = self.eval(head, env, li)?;
            for x in args.iter_mut() {
                *x = self.eval(ExprId::from_stored_original(*x), env, li)?;
            }
            self.apps(f, &args)
        })();
        release_vec(args, self.k.b)?;
        r
    }

    // Only a typed template may reduce on entry. Original
    // applications keep an ordinary ordered node so their checker
    // cannot lose a premise by reducing a redex.
    #[inline(never)]
    fn template_call(&mut self, s: Scope, args: &[Id]) -> R<Id> {
        let (value, used) = self.apply_binders(s, args.len(), |_, i, _| Ok(args[i]))?;
        self.apps(value, &args[used..])
    }

    // An already typed substitution can instantiate a lambda before
    // building its operands. A complete mask with a zero low bit proves
    // that the current binder is absent, even under another binder.
    // Use the same inactive slot as extend_for_body(). Original syntax
    // never enters this path. Remaining applied operands are mandatory.
    #[inline(never)]
    fn read_beta(&mut self, s: Scope, ids: &mut [Id], env: u32, li: u32) -> R<Id> {
        let (value, used) = self.apply_binders(s, ids.len(), |d, i, row| {
            if row.ignores_innermost_binder() {
                Ok(0)
            } else {
                d.read::<false>(ExprId::from_stored_original(ids[i]), env, li)
            }
        })?;
        let rest = &mut ids[used..];
        for arg in rest.iter_mut() {
            *arg = self.read::<false>(ExprId::from_stored_original(*arg), env, li)?;
        }
        self.apps(value, rest)
    }

    // Consume the literal lambda prefix before evaluating its body. Graph
    // arguments are read by index: evaluation can grow the edge array.
    #[inline]
    fn apply_binders(
        &mut self,
        mut s: Scope,
        count: usize,
        arg: impl Fn(&mut Self, usize, Expression<'w>) -> R<Id>,
    ) -> R<(Id, usize)> {
        let mut used = 0;
        while used < count {
            self.k.steps_by(1)?;
            let row = self.k.exprs.get(s.body, self.k.b)?;
            let value = arg(self, used, row)?;
            used += 1;
            if used < count
                && let Some((_, body)) = row.lambda_operands(self.k.exprs, self.k.b)?
            {
                s.env = self.extend_for_body(s.env, value, row)?;
                s.body = body;
                continue;
            }
            // The last slot can stay pending through the body probe. A
            // bare variable used to read this slot in the final eval.
            self.k.steps_by(1)?;
            if row.bound_index().is_some() {
                self.k.step()?;
            }
            return Ok((self.open_body(s, row, value)?, used));
        }
        self.k.steps_by(1)?;
        Ok((self.eval(s.body, s.env, s.li)?, used))
    }

    #[cold]
    fn check_reference(&mut self, name: NameId, arguments: &[LevelId]) -> R<Id> {
        let k = &mut self.k;
        let site = ConstantUse {
            name,
            arguments,
            parameters: k.params,
            before: k.before,
            formation: k.formation,
            mode: k.mode,
            expression_end: k.expression_end,
            level_end: k.level_end,
        };
        match k.env.check_use(&site, k.levels, k.names, k.b) {
            Err(UseError::Unavailable) => Err(KErr::Rejected(Negative::MissingConstant)),
            Err(UseError::UnsafeUse) => Err(KErr::Rejected(Negative::UnsafeReference)),
            Err(UseError::Arity) => Err(KErr::Rejected(Negative::UniverseArity)),
            Err(e) => Err(e.into()),
            Ok(_) => no(),
        }
    }

    #[inline(always)]
    fn build<const SRC: bool>(&mut self, n: Expression<'w>, env: u32, li: u32) -> R<Id> {
        let src = SRC;
        let li = if SRC { NONE } else { li };
        let inst = if src { 0 } else { li };
        let tag = match n.kind(self.k.exprs, self.k.levels, self.k.b)? {
            ExprKind::App(f, a) => {
                // Flatten only syntactic application edges. Every supplied
                // argument remains in the final graph, including redexes.
                let mut ids = [0u32; MAX_ARITY + 1];
                let mut i = ids.len() - 1;
                ids[i] = a.slot();
                let mut head = f;
                let fun = loop {
                    if i == 0 {
                        return self.wide(head, &ids, env, li);
                    }
                    let node = self.k.exprs.get(head, self.k.b)?;
                    let Some((fun, arg)) = node.application_operands(self.k.b) else {
                        debug_assert!(!src || (head.slot() as usize) < self.source_end);
                        // The spine walk already resolved this source slot.
                        break self.read_row::<SRC>(node, env, li)?;
                    };
                    i -= 1;
                    ids[i] = arg.slot();
                    head = fun;
                };
                return self.read_call::<SRC>(fun, &mut ids[i..], env, li);
            }
            ExprKind::Free(id) => return self.checked_free(id),
            ExprKind::Sort(l) => {
                if src && l.slot() as usize >= self.source_levels {
                    return no();
                }
                if src && self.k.checked_context.is_some() && n.has_param() {
                    self.k
                        .levels
                        .check_scope(self.k.names, self.k.params, &[l], self.k.b)
                        .map_err(UseError::from)?;
                }
                Node::Sort(self.k.canonical_substitution(l, inst)?)
            }
            ExprKind::Constant(name, levels) => {
                // Only original declaration roots carry prechecked coverage
                // for all level lists. Validate each generated occurrence in
                // the unchanged scope, including unused universe arguments.
                let check_use = src && self.k.checked_context.is_some();
                let value = if !check_use && matches!(levels.len(), 1 | 2) {
                    self.short_constant(name, levels, inst)
                } else {
                    self.k
                        .inference_instance(name, levels, inst, check_use)
                        .and_then(|(ci, cli)| {
                            if cli == NONE {
                                return no();
                            }
                            self.mk(Node::Const(ci, cli))
                        })
                };
                return match value {
                    Err(KErr::Unsupported) if src => self.check_reference(name, levels),
                    result => result,
                };
            }
            ExprKind::Lambda(_, dom, body, _) => {
                let d = self.read::<SRC>(dom, env, li)?;
                return self.binder(true, d, body, env, li);
            }
            ExprKind::Pi(_, dom, body, _) => {
                let d = self.read::<SRC>(dom, env, li)?;
                return self.binder(false, d, body, env, li);
            }
            ExprKind::Projection(name, idx, x) => {
                let sci = self.k.const_info(name)?;
                let subject = self.read::<SRC>(x, env, li)?;
                if !src && !self.preserve_syntax {
                    return self.template_projection(sci, idx, subject);
                }
                Node::Proj(sci, idx, subject)
            }
            ExprKind::Let(_, _, v, body, _) if !src && !self.preserve_syntax => {
                let n = self.k.exprs.get(body, self.k.b)?;
                // This let is already checked. A free outer binding does
                // not by itself demand the value at index zero. Carry a
                // pending slot just like beta reduction. Source lets keep
                // their value and annotation for independent checking.
                let arg = if n.ignores_innermost_binder() {
                    0
                } else {
                    self.read::<false>(v, env, li)?
                };
                return self.open_body(Scope { body, env, li }, n, arg);
            }
            ExprKind::Let(_, ty, v, body, nondep) => {
                let ty = self.read::<SRC>(ty, env, li)?;
                let v = self.read::<SRC>(v, env, li)?;
                Node::Let(
                    ty,
                    Scope {
                        body,
                        env: self.push(env, v)?,
                        li,
                    },
                    nondep,
                )
            }
            ExprKind::Natural(bytes) => {
                if bytes.len() <= 20 {
                    self.k.steps_by(bytes.len() as u64)?;
                    if let Some(x) = bytes.iter().try_fold(0u64, |n, &d| {
                        n.checked_mul(10)?.checked_add(u64::from(d - b'0'))
                    }) {
                        return self.small(x);
                    }
                }
                Node::Lit(n.id())
            }
            ExprKind::String(_) | ExprKind::ByteArray(_) => Node::Lit(n.id()),
            _ => return no(),
        };
        self.mk(tag)
    }
}

#[cfg(test)]
#[test]
fn lexical_display_follows_siblings_returns_and_unrelated_bindings() {
    with_empty(|d| {
        let ty = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let mut chain = Vec::new();
        let mut root = 0;
        for _ in 0..(WINDOW + 18) {
            let x = d.fresh(ty).unwrap();
            let y = d.fresh(ty).unwrap();
            // Interleave two extensions to make the retained edges
            // non-contiguous even when the display wraps.
            let sibling = d.push(root, y).unwrap();
            root = d.push(root, x).unwrap();
            chain.push((root, sibling, x));
            if chain.len() > 8 {
                let index = (chain.len() - 1).min(WINDOW - 1);
                let expected = chain[chain.len() - index - 1].2;
                assert_eq!(d.slot(root, index as u32).unwrap(), expected);
                assert_eq!(d.slot(sibling, index as u32).unwrap(), expected);
            }
        }
        for j in (8..chain.len()).rev() {
            let (env, sibling, _) = chain[j];
            for offset in [8, j, j / 2] {
                let before = d.k.steps;
                assert_eq!(d.slot(env, offset as u32).unwrap(), chain[j - offset].2);
                assert_eq!(d.k.steps - before, offset as u64 + 1);
                assert_eq!(d.slot(sibling, offset as u32).unwrap(), chain[j - offset].2);
            }
            assert_eq!(d.displayed(env, (j + 1) as u32).unwrap(), 0);
            assert!(d.slot(env, (j + 1) as u32).is_err());
            assert!(d.slot(env, (j + 2) as u32).is_err());
        }
        // A high environment ID can be a short, unrelated scope.
        let unrelated = d.push(0, ty).unwrap();
        assert!(d.slot(unrelated, 8).is_err());
        assert_eq!(d.slot(root, 9).unwrap(), chain[chain.len() - 10].2);
    });
}

#[cfg(test)]
#[test]
fn saturated_display_wraps_and_drops_discarded_paths() {
    with_empty(|d| {
        let n = WINDOW as u32;
        let zero = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        assert_eq!(zero, 0);
        let other = d.fresh(zero).unwrap();
        let mut root = d.push(0, zero).unwrap();
        for _ in 1..n {
            root = d.push(root, other).unwrap();
        }
        assert_eq!(d.slot(root, n - 1).unwrap(), zero);
        for i in 0..8 {
            assert_eq!(d.display.cached(root, i), Some(root - i));
            let before = d.k.steps;
            assert_eq!(d.slot(root, i).unwrap(), other);
            assert_eq!(d.k.steps - before, u64::from(i) + 1);
        }
        // A push onto the very same chain drops its oldest display entry.
        let child = d.push(root, other).unwrap();
        assert_eq!(d.slot(child, n - 2).unwrap(), other);
        assert_eq!(d.slot(child, n - 1).unwrap(), other);
        assert_eq!(d.slot(child, n).unwrap(), zero);
        assert_eq!(d.slot(root, n - 1).unwrap(), zero);

        assert!(matches!(d.finish(Err(KErr::Abort), 0), Err(KErr::Abort)));
        d.restore_graph().unwrap();
        // Root zero is the empty environment. Neither a cached parent
        // nor a binding from the discarded graph exists there.
        assert_eq!(d.ancestor(0, 0).unwrap(), 0);
        assert!(d.ancestor(0, 1).is_err());
        let before = d.k.steps;
        assert!(d.slot(0, 0).is_err());
        assert_eq!(d.k.steps, before);
        let zero = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let other = d.fresh(zero).unwrap();
        d.push(0, zero).unwrap();
        // Reuse the numeric root with a shorter path. Env 1 exists,
        // but it is no longer an ancestor of this binding.
        let mut shorter = d.push(0, other).unwrap();
        for _ in 2..n {
            shorter = d.push(shorter, zero).unwrap();
        }
        assert_eq!(shorter, root);
        assert_eq!(d.display.cached(shorter, 1), None);
        assert_eq!(d.slot(shorter, 1).unwrap(), zero);
        let before = d.k.steps;
        assert!(d.slot(shorter, n - 1).is_err());
        assert_eq!(d.k.steps - before, u64::from(n));
        assert_eq!(d.slot(shorter, n - 2).unwrap(), other);
    });
}

#[cfg(test)]
#[test]
fn display_edges_keep_the_empty_parent_separate_from_value_zero() {
    fn check(d: &mut Dag<'_, '_, '_, '_>, root: u32, depth: u32) {
        assert_eq!(d.display.depth, depth as usize);
        let mut env = root;
        for i in 0..depth {
            assert_eq!(d.ancestor(root, i).unwrap(), env);
            assert_eq!(d.display.cached(root, i), Some(env));
            let link = d.h.envs[(env - 1) as usize];
            assert_eq!(d.display.at(i as usize), link);
            assert_eq!(d.slot(root, i).unwrap(), link.1);
            env = link.0;
        }
        assert_eq!(env, 0);
        assert_eq!(d.ancestor(root, depth).unwrap(), 0);
        assert!(d.ancestor(root, depth + 1).is_err());
        assert_eq!(d.display.cached(root, depth), Some(0));
        assert_eq!(d.display.cached(root, depth + 1), None);
        assert!(matches!(d.slot(root, depth), Err(KErr::Unsupported)));
    }

    with_empty(|d| {
        let n = WINDOW as u32;
        let zero = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        assert_eq!(zero, 0);
        let x = d.fresh(zero).unwrap();
        // A detached row keeps the invalid slot below the numeric root ID.
        d.push(0, x).unwrap();
        let mut parent = d.push(0, zero).unwrap();
        for _ in 1..n - 1 {
            let y = d.fresh(zero).unwrap();
            parent = d.push(parent, y).unwrap();
        }
        let left = d.push(parent, x).unwrap();
        let right = d.push(parent, zero).unwrap();

        // The extension writes a partial suffix before finding the empty parent.
        assert!(parent >= n);
        assert_eq!(d.ancestor(0, 0).unwrap(), 0);
        assert!(d.ancestor(0, 1).is_err());
        d.displayed(parent, 8).unwrap();
        // A different root, even one with a shared suffix, must miss.
        assert_eq!(d.ancestor(right, 1).unwrap(), parent);
        assert_eq!(d.ancestor(parent, 1).unwrap(), d.outer(parent));
        let before = d.k.steps;
        assert!(matches!(d.slot(parent, n - 1), Err(KErr::Unsupported)));
        assert_eq!(d.k.steps - before, u64::from(n));
        assert_eq!(d.display.cached(parent, n), None);
        assert_eq!(d.displayed(parent, n - 1).unwrap(), 0);
        check(d, parent, n - 1);

        // Push across the ring boundary, replace only the first edge, then pop.
        assert_eq!(d.displayed(left, 1).unwrap(), parent);
        check(d, left, n);
        assert_eq!(d.displayed(right, 1).unwrap(), parent);
        check(d, right, n);
        assert_eq!(d.displayed(parent, 0).unwrap(), parent);
        check(d, parent, n - 1);
    });
}

#[cfg(test)]
#[test]
fn pi_sorts_keep_the_raw_imax_representative() {
    with_empty(|d| {
        let k = &mut d.k;
        let zero = LevelId::ZERO;
        let one = k.succ(zero).unwrap();
        let raw_zero = k
            .levels
            .append(LevelKind::Max(zero, zero), k.names, k.b)
            .unwrap();
        let raw_one = k
            .levels
            .append(LevelKind::Max(one, zero), k.names, k.b)
            .unwrap();
        assert_ne!(zero, raw_zero);
        for u in [zero, one, raw_zero, raw_one] {
            for (a, b) in [(zero, u), (u, zero), (u, u)] {
                let expected = k
                    .levels
                    .with_helpers(k.names, k.b, |h| h.imax(a, b))
                    .unwrap();
                assert_eq!(k.imax(a, b).unwrap(), expected);
                assert_eq!(expected, b);
            }
        }
        // A zero-valued expression need not be the literal zero slot.
        assert_eq!(k.imax(one, raw_zero).unwrap(), raw_zero);
        let result = k.imax(raw_zero, one).unwrap();
        assert_eq!(
            k.levels.get(result, k.b).unwrap().kind(),
            LevelKind::Max(raw_zero, one)
        );
    });
}

#[cfg(test)]
fn with_empty(check: impl FnOnce(&mut Dag<'_, '_, '_, '_>)) {
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let exprs = Expressions::default();
    let scope = super::Scope {
        formation: None,
        parameters: &[],
        before: 0,
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let env = Environment::default();
    let stack = StackRange::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
    k.init().unwrap();
    let mut dag = Dag::new(&mut k);
    check(&mut dag);
    let bytes = dag.reserved + dag.scratch_bytes;
    drop(dag);
    k.b.release(bytes).unwrap();
}

#[cfg(test)]
#[test]
fn formation_keeps_generated_locals_distinct_from_bound_variables() {
    use crate::check::environment::CheckednessMint;
    use crate::syntax::expressions::{BinderInfo, ExprKind::*};
    use crate::syntax::local_context::CheckedTy;

    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let mut exprs = Expressions::default();
    let mut env = Environment::default();
    let stack = StackRange::default();
    let mut locals = LocalContext::new(&mut b).unwrap();
    let mut scope = super::Scope {
        formation: None,
        parameters: &[],
        before: 0,
        mode: Mode::Safe,
        expression_end: 0,
        level_end: levels.len(),
    };

    let n = NameId::ANONYMOUS;
    let bi = BinderInfo::Default;
    let one = levels
        .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
        .unwrap();
    let prop = exprs
        .append(Sort(LevelId::ZERO), &levels, &names, &mut b)
        .unwrap();
    let arrow = exprs
        .append(Pi(n, prop, prop, bi), &levels, &names, &mut b)
        .unwrap();
    let mut bind = |ty| {
        let id = locals
            .enter_checked(
                CheckedTy::checked(ty, CheckednessMint::mint()),
                n,
                bi,
                &exprs,
                &names,
                &mut b,
            )
            .unwrap();
        (
            id,
            exprs
                .append(Free(id.slot()), &levels, &names, &mut b)
                .unwrap(),
        )
    };
    let (f_id, _) = bind(arrow);
    let (_, p) = bind(prop);
    let (h_id, h) = bind(p);
    let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
    let type_ = push(Sort(one));
    let body = push(Bound(0));
    let term = push(Lambda(n, prop, h, bi));
    let good = push(Pi(n, prop, p, bi));
    let bad = push(Pi(n, prop, body, bi));
    let bad_rule = push(Let(n, prop, prop, prop, false));
    let bad_type = push(Let(n, prop, prop, type_, false));
    let once = push(Let(n, prop, h, p, false));
    let twice = push(Let(n, prop, h, once, false));

    // A source read of the very same Pi overwrites the direct cache
    // between two occurrences of one checked local. Its identity is fixed.
    {
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
        k.checked_context = Some(&locals);
        k.init().unwrap();
        let mut dag = Dag::new(&mut k);
        dag.source_end = exprs.len();
        let f = dag.checked_free(f_id.slot()).unwrap();
        dag.eval(arrow, 0, NONE).unwrap();
        assert_eq!(dag.checked_free(f_id.slot()).unwrap(), f);

        // One changed head can require several reductions.
        let start = ReductionPath::start().after_reduction().unwrap();
        dag.k.formation_path = start;
        let delayed = dag.eval(twice, 0, NONE).unwrap();
        let exposed = dag.whnf(delayed).unwrap();
        assert_eq!(exposed, dag.eval(p, 0, NONE).unwrap());
        assert_eq!(
            dag.k.formation_path,
            start.after_reduction().unwrap().after_reduction().unwrap()
        );
        let bytes = dag.reserved + dag.scratch_bytes + dag.k.reserved;
        drop(dag);
        drop(k);
        b.release(bytes).unwrap();
    }

    // Before staging only an explicitly authorized sort query is allowed.
    let mut sort = |allow| {
        super::formation(
            &env,
            FormationInput::Expression(p),
            &mut ReductionPath::start(),
            &scope,
            allow,
            &locals,
            &names,
            &mut exprs,
            &mut levels,
            &mut b,
            stack,
        )
    };
    assert_eq!(sort(false), Err(Stop::Unsupported));
    assert_eq!(sort(true), Ok(Some(LevelId::ZERO)));
    scope.formation = Some(
        env.begin_stage(scope.expression_end, scope.level_end, &mut b)
            .unwrap(),
    );
    let mut check = |v, t| {
        super::formation(
            &env,
            FormationInput::Rule(v, t),
            &mut ReductionPath::start(),
            &scope,
            false,
            &locals,
            &names,
            &mut exprs,
            &mut levels,
            &mut b,
            stack,
        )
        .is_ok()
    };
    // A proof of the outer P cannot prove an arbitrary new proposition Q.
    assert!(check(h, p));
    assert!(check(term, good));
    assert!(!check(term, bad));
    assert!(check(prop, type_));
    assert!(!check(bad_rule, type_));
    assert!(!check(prop, bad_type));

    // Even with the same graph a previous success cannot outlive its context.
    locals.leave(h_id, &mut b).unwrap();
    let live = b.snapshot().live_capacity_bytes;
    assert_eq!(
        super::formation(
            &env,
            FormationInput::Rule(h, p),
            &mut ReductionPath::start(),
            &scope,
            false,
            &locals,
            &names,
            &mut exprs,
            &mut levels,
            &mut b,
            stack
        ),
        Err(Stop::Inference(ResourceError::Invariant.into()))
    );
    assert_eq!(b.snapshot().live_capacity_bytes, live);
}

#[cfg(test)]
#[test]
fn formation_uses_staged_signatures_and_checks_unused_level_arguments() {
    use crate::check::environment::{CheckednessMint, SignatureInput};
    use crate::syntax::expressions::ExprKind::*;
    use crate::syntax::local_context::CheckedTy;
    use crate::syntax::names::Component;
    use FormationInput::{Expression, FormedField};
    let mut b = Budget::new();
    let mut names = Names::new(&mut b).unwrap();
    let [name, u, v] = ["Family", "u", "v"].map(|s| {
        names
            .append(NameId::ANONYMOUS, Component::String(s), &mut b)
            .unwrap()
    });
    let mut levels = Levels::new(&mut b).unwrap();
    let mut exprs = Expressions::default();
    let mut env = Environment::default();
    let stack = StackRange::default();
    let locals = LocalContext::new(&mut b).unwrap();
    let level_end = levels.len();
    let prop = exprs
        .append(Sort(LevelId::ZERO), &levels, &names, &mut b)
        .unwrap();
    let start = env
        .begin_auxiliary_stage(0, level_end, &exprs, &levels, &mut b)
        .unwrap();
    let phase = env
        .stage_signature(
            start,
            SignatureInput {
                kind: SignatureKind::Inductive,
                name,
                parameters: &[u],
                ty: prop,
                all: &[name],
            },
            &names,
            &mut b,
        )
        .unwrap();
    let scope = super::Scope {
        formation: Some(phase),
        parameters: &[],
        before: phase.before(),
        mode: Mode::Safe,
        expression_end: 0,
        level_end,
    };
    let outside = levels.append(LevelKind::Param(v), &names, &mut b).unwrap();
    let good = exprs
        .append(Constant(name, &[LevelId::ZERO]), &levels, &names, &mut b)
        .unwrap();
    let bad = exprs
        .append(Constant(name, &[outside]), &levels, &names, &mut b)
        .unwrap();
    let unknown = exprs
        .append(Sort(outside), &levels, &names, &mut b)
        .unwrap();
    let mut sort = |input, scope: super::Scope<'_>| {
        super::formation(
            &env,
            input,
            &mut ReductionPath::start(),
            &scope,
            false,
            &locals,
            &names,
            &mut exprs,
            &mut levels,
            &mut b,
            stack,
        )
    };
    assert_eq!(sort(Expression(good), scope).unwrap(), Some(LevelId::ZERO));
    let field = CheckedTy::checked(good, CheckednessMint::mint());
    assert_eq!(
        sort(FormedField(field), scope).unwrap(),
        Some(LevelId::ZERO)
    );
    assert!(sort(Expression(bad), scope).is_err());
    assert!(sort(Expression(unknown), scope).is_err());
    assert_eq!(
        sort(
            Expression(good),
            super::Scope {
                formation: Some(start),
                before: start.before(),
                ..scope
            }
        ),
        Err(ResourceError::Invariant.into())
    );
}

#[cfg(test)]
#[test]
fn replaying_locals_invalidates_the_suffix_on_divergence() {
    with_empty(|d| {
        let sort = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let p = d.fresh(sort).unwrap();
        let mark = d.next_local;
        let first = d.fresh(p).unwrap();
        let second = d.fresh(p).unwrap();
        assert_ne!(first, second);
        d.next_local = mark;
        assert_eq!(d.fresh(p).unwrap(), first);
        assert_eq!(d.fresh(p).unwrap(), second);
        d.next_local = mark;
        let q = d.fresh(sort).unwrap();
        assert_ne!(q, p);
        // The old rank-one p at the same depth would be a stale answer.
        assert_eq!(d.fresh(p).unwrap(), first);
        d.next_local = mark;
        assert_eq!(d.fresh(p).unwrap(), first);
        assert_eq!(d.fresh(p).unwrap(), second);
    });
}

#[cfg(test)]
#[test]
fn weakening_preserves_exact_domain_ranks_until_the_deep_boundary() {
    with_empty(|d| {
        let prop = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let p = d.fresh(prop).unwrap();
        let mark = d.next_local;
        let q = d.fresh(prop).unwrap();
        assert_ne!(p, q);
        d.next_local = mark;
        let h = d.fresh(p).unwrap();
        assert_eq!(d.fresh(prop).unwrap(), q);
        assert_ne!(d.fresh(p).unwrap(), h);
        while d.next_local < 128 {
            d.fresh(p).unwrap();
        }
        assert!(matches!(d.node(q), Node::Var(1, _)));
        let shallow = d.fresh(prop).unwrap();
        let deep = d.fresh(prop).unwrap();
        assert!(matches!(d.node(shallow), Node::Var(2, _)));
        assert!(matches!(d.node(deep), Node::Var(rank, _) if rank == ((1 << 31) | 129)));
        assert_ne!(d.fresh(prop).unwrap(), deep);
        assert_eq!(d.h.domains.len(), 129);
        d.next_local = mark;
        assert_eq!(d.fresh(prop).unwrap(), q);
    });
}

#[cfg(test)]
#[test]
fn restored_judgments_respect_captured_universe_parameters() {
    use crate::syntax::expressions::{BinderInfo, ExprKind::*};
    use crate::syntax::names::Component;
    let mut b = Budget::new();
    let mut names = Names::new(&mut b).unwrap();
    let [u, v, alias] = ["u", "v", "u"].map(|s| {
        names
            .append(NameId::ANONYMOUS, Component::String(s), &mut b)
            .unwrap()
    });
    let mut levels = Levels::new(&mut b).unwrap();
    let a = levels.append(LevelKind::Param(u), &names, &mut b).unwrap();
    let su = levels.append(LevelKind::Succ(a), &names, &mut b).unwrap();
    let one = levels
        .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
        .unwrap();
    let mut exprs = Expressions::default();
    let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
    let prop = push(Sort(LevelId::ZERO));
    let body = push(Sort(a));
    let lam = push(Lambda(NameId::ANONYMOUS, prop, body, BinderInfo::Default));
    let name = NameId::ANONYMOUS;
    let bi = BinderInfo::Default;
    let sort_one = push(Sort(one));
    let sort_su = push(Sort(su));
    let bound = push(Bound(0));
    let previous = push(Bound(1));
    let discarded = push(Let(name, sort_su, body, previous, false));
    let lambda = push(Lambda(name, bound, discarded, bi));
    let value = push(Lambda(name, sort_one, lambda, bi));
    let pi = push(Pi(name, bound, previous, bi));
    let expected = push(Pi(name, sort_one, pi, bi));
    let bad_call = push(App(lam, prop));
    let ignore = push(Lambda(name, sort_one, prop, bi));
    let erased = push(App(ignore, body));
    let occurrence = push(Constant(name, &[a]));
    let old_params = [u];
    let more_params = [v, alias];
    // The input gate must cover even a hidden universe whose syntax
    // reduction would discard. Check the set summary and the full walk.
    use crate::syntax::levels::{OriginalScopeSummary, ScopeError};
    let mut summary = OriginalScopeSummary::default();
    for cached in [false, true] {
        for root in [lam, value, bad_call, erased, occurrence] {
            for params in [&old_params[..], &more_params[..]] {
                exprs
                    .check_original_coverage(
                        &levels,
                        &names,
                        params,
                        &[expected, root],
                        &mut b,
                        cached.then_some(&mut summary),
                    )
                    .unwrap();
            }
            assert!(matches!(
                exprs.check_original_coverage(
                    &levels,
                    &names,
                    &[v],
                    &[expected, root],
                    &mut b,
                    cached.then_some(&mut summary)
                ),
                Err(ScopeError::UnknownParameter(_))
            ));
        }
        assert!(matches!(
            exprs.check_original_coverage(
                &levels,
                &names,
                &[u, alias],
                &[prop],
                &mut b,
                cached.then_some(&mut summary)
            ),
            Err(ScopeError::DuplicateParameter(_))
        ));
    }
    summary.retire(&mut b).unwrap();
    let scope = super::Scope {
        formation: None,
        parameters: &old_params,
        before: 0,
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let env = Environment::default();
    let stack = StackRange::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
    let mut owner = Retention::default();
    k.levels.start_graph().unwrap();
    k.init().unwrap();
    let mut d = Dag::new(&mut k);
    d.restore_graph().unwrap();
    d.check_roots(expected, value, Kind::Definition, &mut false)
        .unwrap();
    let original = d.eval(lam, 0, NONE).unwrap();
    let t = d.infer(original).unwrap();
    let p = d.eval(prop, 0, NONE).unwrap();
    let first = d.fresh(p).unwrap();
    let payload = d.reserved;
    let non_dag = d.k.reserved;
    assert!(d.finish(Ok(()), 0).unwrap());
    assert_eq!(d.k.reserved, non_dag + payload);
    owner.capture(d.k).unwrap();
    d.k.levels.end_graph(d.k.b).unwrap();
    assert_eq!(d.k.reserved, 0);
    owner.publish();
    assert!(owner.has_published_graph());

    // Reuse even when an unrelated parameter precedes the covered one.
    // Its actual name is unchanged, spelled here by a distinct alias.
    d.k.params = &more_params;
    d.k.levels.start_graph().unwrap();
    assert!(owner.restore(d.k).unwrap());
    d.restore_graph().unwrap();
    assert_eq!(d.eval(lam, 0, NONE).unwrap(), original);
    assert_eq!(d.info(original).ty(), t);
    assert_eq!(d.reserved, payload);
    assert_eq!(d.k.reserved, non_dag);
    assert_ne!(d.fresh(p).unwrap(), first);
    assert!(d.finish(Ok(()), 0).unwrap());

    // The restored lambda ignores its operand. The already checked
    // universe scope of the application cannot authorize a bad argument.
    d.restore_graph().unwrap();
    assert_eq!(d.eval(prop, 0, NONE).unwrap(), p);
    let other = d.eval(bad_call, 0, NONE).unwrap();
    assert_ne!(other, original);
    assert_eq!(d.info(other).ty(), NONE);
    let failed = d.infer(other).map(|_| ());
    assert!(matches!(
        failed,
        Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
    ));
    assert_eq!(d.info(other).ty(), NONE);
    assert!(d.scratch_bytes > 0);
    let parked = d.k.b.snapshot().live_capacity_bytes - d.scratch_bytes;
    let discarded = d.reserved;
    assert!(matches!(
        d.finish(failed, 0),
        Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
    ));
    assert_eq!(d.scratch_bytes, 0);
    assert!(d.misses.is_empty());
    assert!(!owner.has_published_graph());
    assert_eq!(d.k.b.snapshot().live_capacity_bytes, parked - discarded);
    assert_eq!(d.k.graph.dag.reserved, 0);
    owner.retire(d.k.b).unwrap();
    d.k.levels.end_graph(d.k.b).unwrap();
}

#[cfg(test)]
#[test]
fn shrinking_prefix_retires_the_entire_graph_and_charge() {
    with_empty(|d| {
        let mut owner = Retention::default();
        let base = d.k.b.snapshot().live_capacity_bytes - d.k.reserved;
        d.k.before = 1;
        d.k.levels.start_graph().unwrap();
        d.restore_graph().unwrap();
        let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        d.infer(t).unwrap();
        assert!(d.finish(Ok(()), 0).unwrap());
        owner.capture(d.k).unwrap();
        d.k.levels.end_graph(d.k.b).unwrap();
        owner.publish();
        assert!(owner.has_published_graph());
        d.k.before = 0;
        d.k.levels.start_graph().unwrap();
        assert!(!owner.restore(d.k).unwrap());
        d.k.levels.end_graph(d.k.b).unwrap();
        owner.retire(d.k.b).unwrap();
        assert_eq!(d.k.graph.dag.reserved, 0);
        assert_eq!(d.k.b.snapshot().live_capacity_bytes, base);
    });
}

#[cfg(test)]
#[test]
fn context_rows_keep_full_keys_and_handle_zero_across_doubling() {
    let mut b = Budget::new();
    let mut reserved = 0;
    let mut c = Contexts::default();
    assert_eq!(c.probe::<false>(0, NONE, 0), None);
    assert_ne!(VACANT.instance, NONE);
    c.grow(&mut b, &mut reserved).unwrap();
    assert_eq!(c.probe::<false>(0, NONE, 0), None);
    assert_eq!(c.probe::<true>(0, 0, 0), None);
    // The low half is source, the high half capture. These placements
    // are all distinct at the initial size (the multiplier is odd).
    for i in 0..=LOSSY_START / 2 {
        let pair = (i as u64) << 32;
        let row = ContextRow {
            pair,
            instance: NONE,
            result: i as Id,
        };
        let addr = Contexts::address(pair, NONE);
        assert!(!c.publish(row, addr, &mut b, &mut reserved).unwrap());
    }
    assert_eq!(c.rows.len(), 2 * LOSSY_START);
    assert_eq!(reserved, (c.rows.len() * 16) as u64);
    for i in 0..=LOSSY_START / 2 {
        let pair = (i as u64) << 32;
        let addr = Contexts::address(pair, NONE);
        assert_eq!(c.probe::<false>(pair, NONE, addr), Some(i as Id));
        // Consecutive source slots stay adjacent across wraparound.
        // A full turn through the table must miss on the source key.
        let mask = c.rows.len() - 1;
        let next = Contexts::address(pair + 1, NONE);
        assert_eq!(next & mask, addr.wrapping_add(1) & mask);
        let alias = pair + c.rows.len() as u64;
        let same_bucket = Contexts::address(alias, NONE);
        assert_eq!(same_bucket & mask, addr & mask);
        assert_eq!(c.probe::<false>(alias, NONE, same_bucket), None);
        assert_eq!(c.probe::<true>(alias, 0, same_bucket), None);
        // Even a deliberately wrong caller-supplied address cannot alias.
        assert_eq!(c.probe::<false>(pair ^ 1, NONE, addr), None);
        assert_eq!(c.probe::<false>(pair ^ (1 << 63), NONE, addr), None);
        assert_eq!(c.probe::<false>(pair, 0, addr), None);
        assert_eq!(Contexts::address(pair, 0), addr);
        assert_eq!(c.probe::<true>(pair, 0, addr), Some(i as Id));
        assert_eq!(c.probe::<true>(pair, 1, addr), None);
        assert_eq!(c.probe::<true>(pair ^ 1, 0, addr), None);
        // A substitution can displace an original, never authorize it.
        let template = ContextRow {
            pair,
            instance: 0,
            result: i as Id,
        };
        assert!(c.publish(template, addr, &mut b, &mut reserved).unwrap());
        assert_eq!(c.probe::<false>(pair, NONE, addr), None);
        assert_eq!(c.probe::<true>(pair, 0, addr), Some(i as Id));
    }
    drop(c);
    b.release(reserved).unwrap();
}

#[cfg(test)]
#[test]
fn repeated_conflicts_promote_uncovered_source_work_to_exact_storage() {
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let mut exprs = Expressions::default();
    let prop = exprs
        .append(ExprKind::Sort(LevelId::ZERO), &levels, &names, &mut b)
        .unwrap();
    let other = exprs
        .append(ExprKind::Sort(LevelId::ZERO), &levels, &names, &mut b)
        .unwrap();
    let scope = super::Scope {
        formation: None,
        parameters: &[],
        before: 0,
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let env = Environment::default();
    let stack = StackRange::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
    k.init().unwrap();
    let mut d = Dag::new(&mut k);
    d.restore_graph().unwrap();
    let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
    let wrong = d.fresh(t).unwrap();
    let pair = u64::from(prop.slot()) | (1 << 63);
    let addr = Contexts::address(pair, NONE);
    assert_eq!(
        addr % CONTEXTS,
        Contexts::address(u64::from(prop.slot()), NONE) % CONTEXTS
    );
    let row = ContextRow {
        pair,
        instance: NONE,
        result: wrong,
    };
    d.h.contexts
        .publish(row, addr, d.k.b, &mut d.reserved)
        .unwrap();
    d.conflict_work = CONTEXTS as u64 - 1;
    assert_eq!(d.eval(prop, 0, NONE).unwrap(), t);
    assert!(d.conflict_work >= CONTEXTS as u64);
    assert_eq!(d.eval(other, 0, NONE).unwrap(), t);
    assert_eq!(d.cached(other, 0, NONE), Some(t));
    assert_eq!(d.cached(other, 0, 0), None);
    // The first use fills only the exact directory. A repeat can now
    // serve the same source directly without losing collision protection.
    let key = u64::from(other.slot());
    let slot = Contexts::address(key, NONE);
    assert_eq!(d.h.contexts.probe::<false>(key, NONE, slot), None);
    let before = (d.k.steps, d.reserved);
    assert_eq!(d.eval(other, 0, NONE).unwrap(), t);
    assert_eq!((d.k.steps, d.reserved), before);
    assert_eq!(d.h.contexts.probe::<false>(key, NONE, slot), Some(t));
    assert_eq!(d.cached(other, 0, NONE), Some(t));
    assert!(d.finish(Ok(()), 0).unwrap());
    d.restore_graph().unwrap();
    assert_eq!(d.conflict_work, 0);
    assert_eq!(d.eval(prop, 0, NONE).unwrap(), t);
    assert!(matches!(d.finish(Err(KErr::Abort), 0), Err(KErr::Abort)));
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn restored_formals_can_move_but_constant_actuals_cannot() {
    use crate::check::environment::frozen::ScopedRequest;
    use crate::check::environment::validation::stream::with_theorem_fixture;

    // Expression 1 is both the original goal P.{u,v} and the type template
    // of p. Reusing the original as the instantiated type would let
    // p.{v,u} pass even though its type is P.{v,u}.
    const INPUT: &str = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"u"}}
{"in":2,"str":{"pre":0,"str":"v"}}
{"in":3,"str":{"pre":0,"str":"P"}}
{"in":4,"str":{"pre":0,"str":"p"}}
{"in":5,"str":{"pre":0,"str":"first"}}
{"in":6,"str":{"pre":0,"str":"u"}}
{"in":7,"str":{"pre":0,"str":"second"}}
{"il":1,"param":1}
{"il":2,"param":2}
{"il":3,"param":6}
{"ie":0,"sort":0}
{"axiom":{"isUnsafe":false,"levelParams":[1,2],"name":3,"type":0}}
{"ie":1,"const":{"name":3,"us":[1,2]}}
{"axiom":{"isUnsafe":false,"levelParams":[1,2],"name":4,"type":1}}
{"ie":2,"const":{"name":4,"us":[1,2]}}
{"ie":3,"const":{"name":4,"us":[3,2]}}
{"ie":4,"const":{"name":4,"us":[2,1]}}
{"ie":5,"const":{"name":4,"us":[1]}}
{"thm":{"all":[5],"levelParams":[1,2],"name":5,"type":1,"value":2}}
"#;
    for (slot, expected) in [(2, true), (3, true), (4, false), (5, false)] {
        with_theorem_fixture(INPUT, |env, req, scope, decoder, b| {
            let (names, source, exprs) = decoder.syntax();
            let parameters = [2, 6].map(|i| names.resolve_slot(i, b).unwrap());
            let name = names.resolve_slot(7, b).unwrap();
            let next = Request {
                name,
                parameters: &parameters,
                all: &[name],
                value: Some(exprs.resolve_slot(slot, b).unwrap()),
                ..*req
            };
            let first = ScopedRequest::for_test(req, names, source, exprs, b);
            let second = ScopedRequest::for_test(&next, names, source, exprs, b);
            let universes = source.original_scope();
            let mut levels = Levels::worker();
            levels
                .advance_original(scope.level_end, source, universes)
                .unwrap();
            let mut owner = Retention::default();
            let stack = StackRange::default();
            let mut k = Kernel::new_in(env, names, exprs, &mut levels, b, scope, stack);
            k.levels.start_graph().unwrap();
            k.init().unwrap();
            assert!(run(&mut k, first, &mut false, None).unwrap());
            owner.capture(&mut k).unwrap();
            k.levels.end_graph(k.b).unwrap();
            owner.publish();
            k.params = next.parameters;
            k.levels.start_graph().unwrap();
            assert!(owner.restore(&mut k).unwrap());
            let answer = run(&mut k, second, &mut false, None);
            if expected {
                assert!(answer.unwrap(), "row {slot}");
            } else if slot == 5 {
                assert!(matches!(
                    answer,
                    Err(KErr::Rejected(Negative::UniverseArity))
                ));
            } else {
                assert!(
                    matches!(
                        answer,
                        Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
                    ),
                    "row {slot} {answer:?}"
                );
            }
            assert_eq!(k.depth, 0);
            assert!(!owner.has_published_graph());
            let bytes = k.reserved;
            drop(k);
            b.release(bytes).unwrap();
            levels.end_graph(b).unwrap();
            owner.retire(b).unwrap();
        });
    }
}
