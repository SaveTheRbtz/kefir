//! Check declarations using one immutable value graph. Every attempt has
//! its own stack and work bounds. Retained graphs belong to one validated
//! environment and cannot be used in formation or quotient-schema queries.
//! Only a completed judgment or an independently witnessed contradiction can
//! settle an obligation. Incomplete attempts carry no semantic verdict.
use super::constant_use::{ConstantUse, UseError};
use super::frozen::ScopedRequest;
use super::{
    Environment, Formation, NullaryRule, QuotientRole, SignatureKind, StoredKind, TypeSource,
};
use crate::check::environment::normalization::{Mode, Scope};
use crate::check::natural::Operation;
use crate::decode::primitive_decode::declarations::{Hint, Kind, Request, Safety};
use crate::decode::primitive_decode::ordinary_session::{Negative, Stop};
use crate::resource::{Budget, ReductionPath, ResourceError};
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

mod constants;
#[cfg(feature = "introspection")]
mod markers;
#[cfg(feature = "introspection")]
pub(super) use markers::repair_span;
mod bindings;
mod dag;
pub(crate) use dag::Readback;
mod levels;
mod natural;
mod parallel;
mod retention;
mod table;
pub(super) use retention::{Retention, select_cleanup};
mod scratch;
use natural::*;
use scratch::Scratch;
use table::*;

type Map<K, V> = HashMap<K, V, BuildHasherDefault<GraphHasher>>;

const LOSSY_START: usize = 1 << 4;
/// Large source tables double at three-quarter load.
const MEMO_DENSE: usize = 1 << 21;
enum Probe {
    Found(u32),
    Vacant(usize),
}
/// The open-addressed directory holds a high hash fragment above the
/// low bits that index dense immutable keys. The fill threshold leaves
/// at least one index unused, so NONE can never identify a published
/// entry. A hit requires either the full stored key or the same source,
/// instance and exact values at every binding that source reads.
#[derive(Default)]
struct Exact {
    slots: Vec<u32>,
    entries: MemoRows,
}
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
enum MemoProbe {
    Hit(u32),
    Miss(MemoVacancy),
}
struct MemoVacancy {
    size: usize,
    index: usize,
    key: [u32; 4],
}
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
/// Work is charged to the mandatory budget in blocks of this many steps.
pub(super) const CHARGE_BLOCK: u64 = 4096;
/// Step allowance for trying a shared head's arguments before unfolding it.
const ARGS_BUDGET: u64 = 1 << 14;
/// A fresh graph for an independent argument earns a larger deadline
/// as it discharges premises.
const ARGUMENT_WORK: u64 = 1 << 20;

#[derive(Clone, Copy, Debug)]
pub(crate) enum KErr {
    /// Only a completed declaration-root judgment in the graph can issue
    /// this contradiction. It carries no handles through graph retirement.
    Rejected(Negative),
    Unsupported,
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
    }
    pub(super) fn report(name: u32, result: &super::R<()>, steps: u64) {
        let site = SITE.with(|c| c.take());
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
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Compared {
    Terms,
    NonProof,
    Types,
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
    permissions: super::InductivePermissions,
    ctors: super::Span,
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

/// The anchor belongs to the stack on which this lane is checked.
#[derive(Default)]
pub(crate) struct Lane {
    stack_base: usize,
}
impl Lane {
    pub(crate) fn set_stack_base(&mut self, anchor: &u8) {
        self.stack_base = std::ptr::from_ref(anchor) as usize;
    }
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
    env: &'e Environment<'e>,
    names: &'w Names<'w>,
    exprs: &'w Expressions,
    levels: &'w mut Levels<'rows>,
    b: &'w mut Budget,
    params: &'e [NameId],
    before: usize,
    formation: Option<Formation>,
    checked_context: Option<&'w LocalContext>,
    mode: Mode,
    expression_end: usize,
    level_end: usize,
    subst_end: usize,
    dag_graph: dag::Stored,
    consts: Vec<CInfo>,
    constant_epoch: u32,
    const_by_canon: Map<u32, u32>,
    linsts: Vec<LInst>,
    linst_levels: Vec<LevelId>,
    linst_index: Map<u64, u32>,
    nats: Vec<NatLit>,
    natural_store: Store,
    level_subst: Map<(u32, u32), LevelId>,
    level_eq: Map<(u32, u32), bool>,
    canon_of: Map<u32, LevelId>,
    level_index: Map<(u8, u32, u32), LevelId>,
    succ_of: Map<u32, LevelId>,
    quot_types: Option<[ExprId; 4]>,
    wants_quot: bool,
    formation_path: ReductionPath,
    nat_ctors: Option<(u32, u32, u32)>,
    scratch: Vec<Scratch>,
    depth: u32,
    stack_range: StackRange,
    steps: u64,
    deadline: u64,
    charged: u64,
    reserved: u64,
    limit: u64,
    fast_step_limit: u64,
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
            mode: scope.mode,
            expression_end: scope.expression_end,
            level_end: scope.level_end,
            subst_end,
            dag_graph: dag::Stored::default(),
            consts: Vec::new(),
            constant_epoch: 1,
            const_by_canon: Map::default(),
            linsts: Vec::new(),
            linst_levels: Vec::new(),
            linst_index: Map::default(),
            nats: Vec::new(),
            natural_store: Store::default(),
            level_subst: Map::default(),
            level_eq: Map::default(),
            canon_of: Map::default(),
            level_index: Map::default(),
            succ_of: Map::default(),
            quot_types: None,
            wants_quot: false,
            formation_path: ReductionPath::start(),
            nat_ctors: None,
            scratch: Vec::new(),
            depth: 0,
            stack_range: StackRange::from_base(lane.stack_base),
            steps: 0,
            // Only optional splits have an additional effort limit.
            // Mandatory checking is charged to the public work budget.
            deadline: u64::MAX,
            charged: 0,
            reserved: 0,
            limit: u64::MAX,
            fast_step_limit: CHARGE_BLOCK - 1,
        }
    }

    // ---------- accounting ----------

    /// Reserve the scratch pool and seed the identity universe instance.
    fn init(&mut self) -> R<()> {
        // A fixed upper bound for the existing optional 64-entry pool itself.
        // Buffer payloads have separate live reservations, including in-pool.
        charge_bytes(
            self.b,
            &mut self.reserved,
            64 * crate::resource::charged::bytes::<Scratch>(),
        )?;
        room(self.b, &mut self.reserved, &mut self.linsts, 1)?;
        self.linsts.push(LInst {
            owner: InstanceOwner::Declared { ci: NONE, arity: 0 },
            start: 0,
            next: NONE,
        });
        Ok(())
    }

    #[inline]
    fn exhausted(&self) -> bool {
        self.steps > self.deadline
    }
    fn limit_total(&mut self, end: u64) {
        self.restore_limit(self.limit.min(end));
    }
    fn restore_limit(&mut self, limit: u64) {
        self.limit = limit;
        self.fast_step_limit = limit.min(self.charged.saturating_add(CHARGE_BLOCK - 1));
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
    /// Charge mandatory work before testing the attempt deadline.
    #[cold]
    fn flush_steps(&mut self, pending: u64) -> R<()> {
        self.b.charge_work(pending)?;
        self.charged = self.steps;
        self.fast_step_limit = self
            .limit
            .min(self.charged.saturating_add(CHARGE_BLOCK - 1));
        if self.exhausted() {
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
}

/// Ordinary declarations use a committed prefix. Unsafe definitions enter
/// the graph only through their two private validation phases.
pub(crate) fn eligible(request: &Request<'_>, scope: &Scope<'_>) -> bool {
    scope.formation.is_none()
        && (scope.mode == Mode::Safe || request.kind == Kind::Axiom)
        && !(request.kind == Kind::Definition && request.safety == Safety::Unsafe)
}

/// Declaration outcome after charging the attempt and retiring its scratch.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Attempt {
    Checked,
    Rejected(Negative),
    Miss,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check(
    environment: &Environment,
    scoped: ScopedRequest<'_, '_>,
    scope: &Scope<'_>,
    names: &Names,
    exprs: &mut Expressions,
    levels: &mut Levels,
    budget: &mut Budget,
    retention: Option<&mut Retention>,
    lane: &mut Lane,
) -> Result<Attempt, super::normalization::HeadError> {
    let request = scoped.request();
    if request.kind == Kind::Definition && request.safety == Safety::Unsafe {
        if scope.mode != Mode::Unsafe || retention.is_some() || request.value.is_none() {
            return Err(ResourceError::Invariant.into());
        }
        environment.check_scope(
            scope.before,
            scope.formation,
            scope.expression_end,
            scope.level_end,
        )?;
    } else if !eligible(request, scope) {
        return Ok(Attempt::Miss);
    }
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
        scoped,
        None,
    )?;
    if answer != Attempt::Miss || !wants_quot {
        return Ok(answer);
    }
    let expression_mark = exprs.watermark();
    let level_mark = levels.len();
    let result = match quotient_types(environment, exprs, levels, names, budget)? {
        Some(types) => attempt(
            environment,
            scope,
            names,
            exprs,
            levels,
            budget,
            Some(types),
            None, // private schemas never enter a retained graph
            lane,
            scoped,
            None,
        )
        .map(|(answer, _)| answer),
        None => Ok(Attempt::Miss),
    };
    // Levels remain referenced if expression rollback fails. Preserve an
    // earlier internal failure even when this dependent cleanup exhausts work.
    let cleanup = exprs
        .discard_since(expression_mark, budget)
        .and_then(|()| levels.discard_since(level_mark, budget));
    finish_rollback(result, cleanup)
}

/// Derive private type templates. Only a successful lookup at the
/// caller's exact frontier can use one. The templates themselves confer
/// neither visibility nor computation authority.
fn quotient_types(
    environment: &Environment,
    exprs: &mut Expressions,
    levels: &mut Levels,
    names: &Names,
    budget: &mut Budget,
) -> Result<Option<[ExprId; 4]>, super::normalization::HeadError> {
    let Some(package) = environment.quotient.as_ref() else {
        return Ok(None);
    };
    let mut types = [ExprId::from_stored_original(0); 4];
    for role in [
        QuotientRole::Type,
        QuotientRole::Constructor,
        QuotientRole::Lift,
        QuotientRole::Induction,
    ] {
        let mut params = [LevelId::ZERO; 2];
        for (out, &name) in params.iter_mut().zip(&package.names[5..5 + role.arity()]) {
            *out = levels.append(LevelKind::Param(name), names, budget)?;
        }
        types[role.index()] = match super::quotient::schema::build(
            role,
            &package.names,
            &params[..role.arity()],
            exprs,
            levels,
            names,
            budget,
        ) {
            Ok(t) => t,
            Err(crate::syntax::expressions::ExpressionError::Resource(e)) => return Err(e.into()),
            Err(_) => return Ok(None),
        };
    }
    Ok(Some(types))
}

fn finish_rollback<T>(
    result: Result<T, super::normalization::HeadError>,
    cleanup: Result<(), ResourceError>,
) -> Result<T, super::normalization::HeadError> {
    if let Some(error) = super::normalization::select_failure([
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
pub(crate) enum FormationInput<'a> {
    Head(ExprId, &'a mut Readback),
    Expression(ExprId),
    WellTyped(ExprId),
    Rule(ExprId, ExprId),
    SameType(ExprId, ExprId),
    FormedField(crate::syntax::local_context::CheckedTy),
}

/// Run one judgment against the exact staging phase. A sort level may
/// escape into the caller's telescope, graph identities never do.
#[allow(clippy::too_many_arguments)]
pub(crate) fn formation(
    environment: &Environment,
    mut input: FormationInput<'_>,
    path: &mut ReductionPath,
    scope: &Scope<'_>,
    pre_staging: bool,
    context: &LocalContext,
    names: &Names,
    exprs: &mut Expressions,
    levels: &mut Levels,
    budget: &mut Budget,
    lane: &mut Lane,
) -> Result<Option<LevelId>, Stop> {
    if scope.mode != Mode::Safe
        || (scope.formation.is_none()
            && !(pre_staging
                && matches!(
                    input,
                    FormationInput::Expression(_)
                        | FormationInput::SameType(..)
                        | FormationInput::Head(..)
                )))
    {
        return Err(Stop::Unsupported);
    }
    environment.check_scope(
        scope.before,
        scope.formation,
        scope.expression_end,
        scope.level_end,
    )?;
    // Capture the actual input before adding any private templates.
    // No state from this graph can enter a retained declaration.
    let source = (exprs.len(), levels.len());
    let mut types = None;
    loop {
        let mut k = Kernel::new_in(environment, names, exprs, levels, budget, scope, lane);
        k.quot_types = types;
        k.checked_context = Some(context);
        k.formation_path = *path;
        let result = dag::formation(&mut k, &mut input, source);
        let steps = k.steps - k.charged;
        let reserved = k.reserved;
        let wants = k.wants_quot;
        let completed = k.formation_path;
        drop(k);
        let charge = budget.charge_work(steps);
        let release = budget.release(reserved);
        match finish_attempt(result.map(drop), charge, release)? {
            Attempt::Checked => {
                *path = completed;
                return result.map_err(|_| ResourceError::Invariant.into());
            }
            Attempt::Rejected(reason) => return Err(Stop::Judgment(reason)),
            Attempt::Miss if wants && types.is_none() => {
                // The session owns the scratch suffix. Unlike ordinary
                // declaration checking, the returned sort may still need it.
                types = Some(
                    quotient_types(environment, exprs, levels, names, budget)?
                        .ok_or(Stop::Unsupported)?,
                );
            }
            Attempt::Miss => return Err(Stop::Unsupported),
        }
    }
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
    source: Option<(&Levels, usize)>,
) -> Result<Attempt, super::normalization::HeadError> {
    let request = scoped.request();
    if !eligible(request, scope) || !matches!(request.kind, Kind::Theorem | Kind::Definition) {
        return Ok(Attempt::Miss);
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
        scoped,
        Some(Frozen {
            formation_proven,
            source,
        }),
    )?;
    Ok(ok)
}

#[derive(Clone, Copy, Default)]
struct Frozen<'a> {
    formation_proven: bool,
    source: Option<(&'a Levels<'a>, usize)>,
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
    scoped: ScopedRequest<'_, '_>,
    frozen: Option<Frozen<'_>>,
) -> Result<(Attempt, bool), super::normalization::HeadError> {
    let mut k = Kernel::new_in(environment, names, exprs, levels, budget, scope, lane);
    #[cfg(feature = "introspection")]
    let begin = markers::start();
    let Frozen {
        mut formation_proven,
        source,
    } = frozen.unwrap_or_default();
    let fork = source.map(|(s, blocks)| (s, scope, blocks));
    let request = scoped.request();
    k.quot_types = quot_types;
    let retain =
        retention.is_some() && k.levels.len() == k.level_end && Retention::eligible(&k, request);
    let mut graph_started = false;
    let mut restored_graph = false;

    let result = (|| -> R<()> {
        let restored = if retain {
            k.levels.start_graph()?;
            graph_started = true;
            retention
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
        #[cfg(feature = "cache-stats")]
        let start = (k.steps, std::time::Instant::now());
        let result = dag::run(&mut k, scoped, &mut formation_proven, fork);
        #[cfg(feature = "cache-stats")]
        let verified = matches!(result, Ok(true));
        cache_event!(DagSteps, score(verified, k.steps - start.0));
        cache_event!(
            DagTime,
            score(verified, start.1.elapsed().as_nanos() as u64)
        );
        if result? { Ok(()) } else { no() }
    })();
    // Only a completed attempt may stage a snapshot. Publication belongs to
    // State, after all attempt/session cleanup and declaration installation.
    let result = match result {
        Ok(()) if retain && (restored_graph || k.steps >= CHARGE_BLOCK || frozen.is_some()) => {
            retention
                .ok_or(ResourceError::Invariant)
                .map_err(KErr::from)
                .and_then(|owner| owner.capture(&mut k))
        }
        other => other,
    };
    let wants_quot = k.wants_quot && quot_types.is_none();
    let steps = k.steps - k.charged;
    let reserved = k.reserved;
    #[cfg(feature = "introspection")]
    markers::finish(
        begin,
        if frozen.is_none() { "Serial" } else { "Frozen" },
        request.name,
        names,
        scope.before,
        k.steps,
        result.is_ok(),
    );
    #[cfg(feature = "introspection")]
    probe::report(request.name.0, &result, k.steps);
    drop(k);
    let charge = budget.charge_work(steps);
    let release = budget.release(reserved);
    let cleanup = if graph_started {
        levels.end_graph(budget)
    } else {
        Ok(())
    };
    let answer = finish_attempt(result, charge, select_cleanup([release, cleanup]))?;
    // A fresh serial graph with the same authority would repeat this miss.
    // Repair can supply quotient types, discard a retained graph or retry
    // a split proof without partitioning.
    if frozen.is_some()
        && answer == Attempt::Miss
        && !wants_quot
        && !restored_graph
        && source.is_none()
    {
        return Err(super::normalization::HeadError::Unsupported);
    }
    Ok((answer, wants_quot))
}

/// All three operations have completed before selecting a failure. A cleanup
/// internal error must dominate every support/resource decline.
fn finish_attempt(
    result: R<()>,
    charge: Result<(), ResourceError>,
    release: Result<(), ResourceError>,
) -> Result<Attempt, super::normalization::HeadError> {
    let operation = match result {
        Err(KErr::Resource(error)) => Some(error.into()),
        _ => None,
    };
    let unsupported = matches!(result, Err(KErr::LiteralArithmetic))
        .then_some(UseError::LiteralArithmetic.into());
    if let Some(error) = super::normalization::select_failure([
        operation,
        charge.err().map(Into::into),
        release.err().map(Into::into),
        unsupported,
    ]) {
        return Err(error);
    }
    Ok(match result {
        Ok(()) => Attempt::Checked,
        Err(KErr::Rejected(reason)) => Attempt::Rejected(reason),
        Err(_) => Attempt::Miss,
    })
}

crate::resource::charged::charged! {
    NatLit => 24,
    LInst => 20,
    (u64, u32) => 16,
    ((u32, u32), ()) => 8,
    ((u32, u32), bool) => 12,
    (u32, LevelId) => 8,
    ((u8, u32, u32), LevelId) => 16,
    ((u32, u32), LevelId) => 12,
    ((u32, u32), (u32, u32)) => 16,
    ((u32, u32), u32) => 12,
    CInfo => 60,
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
