//! Typed-store integration for real 3.1.0 names, levels and an expression subset.
//! No header/session policy or proof verdict. The declaration child module
//! constructs temporary requests without semantic validation or installation.
//! Other shapes receive grammar/schema/prior-reference checks before this slice
//! declines them; no semantic checking is implied.
use crate::decode::identifiers::{IdIndex, IndexError};
use crate::decode::record_references::{CheckedShape, Resolved};
use crate::decode::record_validation::Findings;
use crate::resource::{Budget, ResourceError};
use crate::syntax::expressions::{BinderInfo, ExprId, ExprKind, ExpressionError, Expressions};
use crate::syntax::levels::{LevelId, LevelKind, Levels, NameId};
use crate::syntax::names::{Component, NameError, Names};

pub(crate) mod ordinary_session;
mod typed;

// Group transport conveys schema/reference validity only, never admission.
pub(crate) mod inductives;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Cause {
    Resource(ResourceError),
    Framing,
    InvalidRecord,
    Metadata,
    DuplicateId,
    Unsupported(Unsupported),
    NumericRange,
}
/// Bounded support classification; input-derived tag text is never retained.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Unsupported {
    Field,
    Record(DeclarationKind),
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum DeclarationKind {
    Axiom,
    Definition,
    Theorem,
    Opaque,
    Quotient,
    Inductive,
    #[default]
    Unknown,
}
impl DeclarationKind {
    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::Axiom => "axiom",
            Self::Definition => "def",
            Self::Theorem => "thm",
            Self::Opaque => "opaque",
            Self::Quotient => "quot",
            Self::Inductive => "inductive",
            Self::Unknown => "unknown",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Failure {
    /// Observed input errors must not be lost when cause is a later decline.
    pub observed: CheckedShape,
    pub cause: Cause,
}
fn empty() -> CheckedShape {
    CheckedShape {
        shape: Findings::default(),
        missing_reference: false,
    }
}
fn resource(error: ResourceError) -> Failure {
    Failure {
        observed: empty(),
        cause: Cause::Resource(error),
    }
}
fn expression_error(error: ExpressionError) -> Cause {
    match error {
        ExpressionError::Resource(error) => Cause::Resource(error),
        ExpressionError::NumericRange => Cause::NumericRange,
        ExpressionError::InvalidNatural | ExpressionError::InvalidString => {
            Cause::Resource(ResourceError::Invariant)
        }
    }
}
fn index_error(error: IndexError) -> Cause {
    match error {
        IndexError::Resource(e) => Cause::Resource(e),
        IndexError::Duplicate => Cause::DuplicateId,
        _ => Cause::Resource(ResourceError::Invariant),
    }
}
#[derive(Clone, Copy)]
enum Kind {
    Str,
    Num,
    Succ,
    Max,
    IMax,
    Param,
    Bvar,
    Sort,
    App,
    NatVal,
    StrVal,
    ByteArrayVal,
    Lambda,
    Pi,
    Let,
    Projection,
    Constant,
    MData,
}
// Four fixed child slots cost 32 bytes per active record, not per stored node.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Option<Resolved>>() == 8);
#[derive(Clone, Copy)]
enum PendingComponent<'a> {
    // All constructors borrow an already validated Rust string. UTF-8 only;
    // this grants no JSON/schema validity or semantic authority.
    Text(&'a str),
    Number(&'a [u8]),
    Boolean(bool),
}
#[derive(Default)]
struct Pending<'a> {
    kind: Option<Kind>,
    unsupported_kind: DeclarationKind,
    id: Option<&'a [u8]>,
    // Record-local lexical fact only; never a slot or a checkedness certificate.
    id_number: Option<u32>,
    component: Option<PendingComponent<'a>>,
    refs: [Option<Resolved>; 4],
}
#[derive(Default)]
pub(crate) struct Scratch {
    universes: Vec<LevelId>,
    declaration: declarations::Payload,
    inductive: inductives::Payload,
}
impl Scratch {
    pub(crate) fn retire(self, b: &mut Budget) -> Result<(), ResourceError> {
        let bytes = self.universes.capacity() * crate::resource::charged::bytes::<LevelId>();
        drop(self.universes);
        let e = self.declaration.retire(b);
        let e = e.and(self.inductive.retire(b));
        e.and(b.release(bytes as u64))
    }
}
/// Tables and indices have one owner/origin. Intrinsic zeros are constructed
/// together; expression zero is not intrinsic and is published only by a record.
/// Any failure is terminal: an append followed by failed ID insertion may leave
/// an unreachable raw node, never a published mapping or reusable session.
pub(crate) struct Decoder {
    lane: crate::check::environment::kernel::Lane,
    names: Names<'static>,
    levels: Levels<'static>,
    expressions: Expressions,
    name_ids: IdIndex,
    // Serialized name ordinals exclude the one persistent quotient-name gap.
    name_gap: [u32; 2],
    level_ids: IdIndex,
    expression_ids: IdIndex,
    failure: Option<Failure>,
    // Current-record observation retained even if later parsing exhausts a budget.
    metadata_seen: bool,
    pub(crate) malformed_literal: bool,
}
pub(crate) enum Item<'a> {
    Syntax,
    Declaration(declarations::Request<'a>),
    Inductive(inductives::Request<'a>),
    Quotient(quotients::Request<'a>),
}
enum Parsed {
    Syntax,
    Declaration(declarations::Fields),
    Inductive,
    Quotient(quotients::Fields),
}
/// The value of a canonical decimal spelling (no sign, no leading zero) that
/// fits u32.
fn canonical_u32(digits: &[u8]) -> Option<u32> {
    if digits.is_empty() || digits.len() > 10 || digits.len() > 1 && digits[0] == b'0' {
        return None;
    }
    let mut value = 0u64;
    for &digit in digits {
        if !digit.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u64::from(digit - b'0');
    }
    u32::try_from(value).ok()
}

impl Decoder {
    /// Check a deferred singleton at its original frontier. The source is a
    /// sealed publication (or its still-sealed producer), possibly covering
    /// later declarations. Only private copies and reductions can append.
    /// The caller sets the new lane's stack base and retires it on every exit.
    pub(crate) fn repair(
        &self,
        mark: crate::syntax::expressions::Watermark,
        name_end: usize,
        level_end: usize,
        universes: &crate::syntax::levels::OriginalUniverseScope,
        b: &mut Budget,
    ) -> Result<Self, ResourceError> {
        let names = self.names.repair_prefix(name_end, b)?;
        let levels = match self.levels.repair_prefix(level_end, universes, b) {
            Ok(levels) => levels,
            Err(error) => {
                names.retire_repair(b)?;
                return Err(error);
            }
        };
        let expressions = match self.expressions.repair_prefix(mark, b) {
            Ok(expressions) => expressions,
            Err(error) => {
                levels.retire_repair(b).and(names.retire_repair(b))?;
                return Err(error);
            }
        };
        Ok(Self::from_syntax(names, levels, expressions, [0, 0]))
    }

    pub(crate) fn retire_repair(self, b: &mut Budget) -> Result<(), ResourceError> {
        drop(self.lane);
        self.expressions
            .retire_repair(b)
            .and(self.levels.retire_repair(b))
            .and(self.names.retire_repair(b))
    }

    /// Read-only original syntax access for the owning semantic validator.
    /// Handles retain this decoder's origin; availability is not checkedness.
    pub(crate) fn syntax(&self) -> (&Names<'static>, &Levels<'static>, &Expressions) {
        (&self.names, &self.levels, &self.expressions)
    }

    pub(crate) fn new(b: &mut Budget) -> Result<Self, ResourceError> {
        Ok(Self::from_syntax(
            Names::new(b)?,
            Levels::new(b)?,
            Expressions::default(),
            [0, 0],
        ))
    }

    fn from_syntax(
        names: Names<'static>,
        levels: Levels<'static>,
        expressions: Expressions,
        name_gap: [u32; 2],
    ) -> Self {
        Self {
            lane: Default::default(),
            names,
            levels,
            expressions,
            name_ids: IdIndex::new(true),
            name_gap,
            level_ids: IdIndex::new(true),
            expression_ids: IdIndex::new(false),
            failure: None,
            metadata_seen: false,
            malformed_literal: false,
        }
    }

    /// Number expression rows from a pre-scan hint, before any
    /// input is decoded. False leaves the decoder in streaming mode.
    pub(crate) fn renumber(
        &mut self,
        hint: crate::syntax::expressions::Hint,
        release: Option<&std::path::Path>,
    ) -> bool {
        self.expressions.renumber(hint, release)
    }
    /// The decode contradicted its hint; discard every result.
    pub(crate) fn contradicted(&self) -> bool {
        self.expressions.contradicted()
    }
    /// Every released proof row was read back exactly (no
    /// writeback to the backing file failed). False forbids any verdict.
    pub(crate) fn backing_intact(&self) -> bool {
        self.expressions.backing_intact()
    }
    pub(crate) fn set_stack_base(&mut self, anchor: &u8) {
        self.lane.set_stack_base(anchor);
    }

    /// One grammar/reference pass selects syntax or a temporary declaration.
    /// The fixed-chunk framer must precharge all record bytes before this call;
    /// lexical scans rely on that invariant. Input spans cannot survive scratch
    /// reuse: syntax owns copied payloads and requests borrow owned scratch.
    /// No declaration request conveys checkedness or grants installation.
    pub(crate) fn item<'a>(
        &mut self,
        input: &[u8],
        scratch: &'a mut Scratch,
        b: &mut Budget,
    ) -> Result<Item<'a>, Failure> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        self.metadata_seen = false;
        let parsed = self.decode(input, scratch, b);
        // A declaration record closes its block. Every earlier
        // declaration has been checked, so earlier blocks' proof rows may go.
        if matches!(
            parsed,
            Ok(Parsed::Quotient(_) | Parsed::Inductive | Parsed::Declaration(_))
        ) {
            self.expressions.declaration_decoded();
        }
        match parsed {
            Ok(Parsed::Syntax) => Ok(Item::Syntax),
            Ok(Parsed::Quotient(fields)) => Ok(Item::Quotient(quotients::Request {
                role: fields.role,
                name: fields.name,
                ty: fields.ty,
                parameters: &scratch.declaration.parameters,
            })),
            Ok(Parsed::Inductive) => Ok(Item::Inductive(scratch.inductive.request())),
            Ok(Parsed::Declaration(fields)) => {
                Ok(Item::Declaration(scratch.declaration.request(fields)))
            }
            Err(error) => {
                self.failure = Some(error);
                Err(error)
            }
        }
    }
    fn decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch,
        b: &mut Budget,
    ) -> Result<Parsed, Failure> {
        self.typed_decode(input, scratch, b)
    }
    fn append_imported_name(
        &mut self,
        prefix: NameId,
        component: Component<'_>,
        b: &mut Budget,
    ) -> Result<u32, Cause> {
        let name = self
            .names
            .append(prefix, component, b)
            .map_err(|e| match e {
                NameError::Resource(e) => Cause::Resource(e),
                NameError::NumericRange => Cause::NumericRange,
                NameError::InvalidNumber => Cause::Resource(ResourceError::Invariant),
            })?;
        self.imported_name_ordinal(name.0).map_err(Cause::Resource)
    }
    fn publish(
        &mut self,
        pending: Pending<'_>,
        observed: CheckedShape,
        universes: &[LevelId],
        b: &mut Budget,
    ) -> Result<(), Failure> {
        let fail = |cause| Failure { observed, cause };
        if observed.shape.duplicate || observed.shape.field || observed.missing_reference {
            return Err(fail(Cause::InvalidRecord));
        }
        let kind = pending.kind.ok_or_else(|| {
            fail(Cause::Unsupported(if observed.shape.unknown_record {
                Unsupported::Record(DeclarationKind::Unknown)
            } else if observed.shape.extension {
                Unsupported::Field
            } else {
                Unsupported::Record(pending.unsupported_kind)
            }))
        })?;
        let id = pending
            .id
            .ok_or_else(|| fail(Cause::Resource(ResourceError::Invariant)))?;
        let index = match kind {
            Kind::Str | Kind::Num => &self.name_ids,
            Kind::Succ | Kind::Max | Kind::IMax | Kind::Param => &self.level_ids,
            _ => &self.expression_ids,
        };
        let duplicate = match pending.id_number {
            Some(number) => index.resolve_canonical_u32(id, number, b),
            None => index.resolve(id, b),
        };
        if duplicate.map_err(|e| fail(index_error(e)))?.is_some() {
            return Err(fail(Cause::DuplicateId));
        }
        let insert_id = |index: &mut IdIndex, slot: u32, b: &mut Budget| match pending.id_number {
            Some(number) => index.insert_canonical_u32(id, number, slot, b),
            None => index.insert(id, slot, b),
        };
        if observed.shape.extension || observed.shape.unknown_record {
            return Err(fail(Cause::Unsupported(Unsupported::Field)));
        }
        // Complete, duplicate-free schema validation guarantees these captured
        // positions are exactly the constructor's required component/references.
        // Names/param have one Name reference; succ and ordered max/imax children
        // have Level references. No extension or conflicting tag reaches append.
        let first = || {
            pending.refs[0]
                .map(|r| r.slot)
                .ok_or_else(|| fail(Cause::Resource(ResourceError::Invariant)))
        };
        match kind {
            Kind::Str | Kind::Num => {
                let prefix = self
                    .names
                    .resolve_slot(first()?, b)
                    .map_err(|e| fail(Cause::Resource(e)))?;
                let component = pending
                    .component
                    .ok_or_else(|| fail(Cause::Resource(ResourceError::Invariant)))?;
                let component = match (kind, component) {
                    (Kind::Str, PendingComponent::Text(text)) => Component::String(text),
                    (Kind::Num, PendingComponent::Number(number)) => Component::Number(number),
                    _ => return Err(fail(Cause::Resource(ResourceError::Invariant))),
                };
                let ordinal = self
                    .append_imported_name(prefix, component, b)
                    .map_err(fail)?;
                insert_id(&mut self.name_ids, ordinal, b).map_err(|e| fail(index_error(e)))?;
            }
            Kind::Succ | Kind::Max | Kind::IMax | Kind::Param => {
                let value = match kind {
                    Kind::Param => LevelKind::Param(
                        self.names
                            .resolve_slot(first()?, b)
                            .map_err(|e| fail(Cause::Resource(e)))?,
                    ),
                    Kind::Succ => LevelKind::Succ(
                        self.levels
                            .resolve_slot(first()?, b)
                            .map_err(|e| fail(Cause::Resource(e)))?,
                    ),
                    Kind::Max | Kind::IMax => {
                        let second = pending.refs[1]
                            .ok_or_else(|| fail(Cause::Resource(ResourceError::Invariant)))?
                            .slot;
                        let a = self
                            .levels
                            .resolve_slot(first()?, b)
                            .map_err(|e| fail(Cause::Resource(e)))?;
                        let c = self
                            .levels
                            .resolve_slot(second, b)
                            .map_err(|e| fail(Cause::Resource(e)))?;
                        if matches!(kind, Kind::Max) {
                            LevelKind::Max(a, c)
                        } else {
                            LevelKind::IMax(a, c)
                        }
                    }
                    _ => unreachable!(),
                };
                let level = self
                    .levels
                    .append(value, &self.names, b)
                    .map_err(|e| fail(Cause::Resource(e)))?;
                if let LevelKind::Param(name) = value {
                    self.levels
                        .observe_decoded_param(name, level, &self.names, b)
                        .map_err(|e| fail(Cause::Resource(e)))?;
                }
                if matches!(kind, Kind::IMax) {
                    self.levels
                        .observe_input_imax(level)
                        .map_err(|e| fail(Cause::Resource(e)))?;
                }
                insert_id(&mut self.level_ids, level.slot(), b)
                    .map_err(|e| fail(index_error(e)))?;
            }
            Kind::Bvar
            | Kind::Sort
            | Kind::App
            | Kind::NatVal
            | Kind::StrVal
            | Kind::ByteArrayVal
            | Kind::Lambda
            | Kind::Pi
            | Kind::Let
            | Kind::Projection
            | Kind::Constant
            | Kind::MData => {
                // Valid schemas fix the named slots: name/type/body/value for
                // binders and lets, typeName/struct for projections. Their order
                // in JSON is irrelevant. These handles remain syntax only.
                // A renumbered row's number must be the next export
                // number; a non-canonical spelling never is.
                let export = pending
                    .id_number
                    .or_else(|| canonical_u32(id))
                    .unwrap_or(u32::MAX);
                let expr = |position: usize, b: &mut Budget| {
                    let slot = pending.refs[position]
                        .ok_or_else(|| fail(Cause::Resource(ResourceError::Invariant)))?
                        .slot;
                    self.expressions
                        .resolve_export(slot, b)
                        .map_err(|e| fail(Cause::Resource(e)))
                };
                let appended = if matches!(kind, Kind::ByteArrayVal) {
                    let Some(PendingComponent::Text(hex)) = pending.component else {
                        return Err(fail(Cause::Resource(ResourceError::Invariant)));
                    };

                    self.expressions
                        .append_hex_export(export, hex.as_bytes(), b)
                } else if matches!(kind, Kind::App) {
                    // Preserve Pending presence checks and fn-then-arg resolution
                    // before the construction charge and common ID insertion.
                    let second = pending.refs[1]
                        .ok_or_else(|| fail(Cause::Resource(ResourceError::Invariant)))?
                        .slot;
                    let function = self
                        .expressions
                        .resolve_export(first()?, b)
                        .map_err(|e| fail(Cause::Resource(e)))?;
                    let argument = self
                        .expressions
                        .resolve_export(second, b)
                        .map_err(|e| fail(Cause::Resource(e)))?;
                    self.expressions
                        .append_application_export(export, function, argument, b)
                } else {
                    let value = match kind {
                        Kind::Bvar => {
                            let digits = match pending
                                .component
                                .ok_or_else(|| fail(Cause::Resource(ResourceError::Invariant)))?
                            {
                                PendingComponent::Number(digits) => digits,
                                _ => return Err(fail(Cause::Resource(ResourceError::Invariant))),
                            };
                            let index = digits
                                .iter()
                                .try_fold(0u32, |n, digit| {
                                    n.checked_mul(10)?.checked_add(u32::from(digit - b'0'))
                                })
                                .ok_or_else(|| fail(Cause::NumericRange))?;
                            ExprKind::Bound(index)
                        }
                        Kind::Sort => ExprKind::Sort(
                            self.levels
                                .resolve_slot(first()?, b)
                                .map_err(|e| fail(Cause::Resource(e)))?,
                        ),
                        Kind::App => {
                            // Named fields determine fn/arg positions; JSON member
                            // order must not reverse the application graph.
                            let second = pending.refs[1]
                                .ok_or_else(|| fail(Cause::Resource(ResourceError::Invariant)))?
                                .slot;
                            ExprKind::App(
                                self.expressions
                                    .resolve_export(first()?, b)
                                    .map_err(|e| fail(Cause::Resource(e)))?,
                                self.expressions
                                    .resolve_export(second, b)
                                    .map_err(|e| fail(Cause::Resource(e)))?,
                            )
                        }
                        Kind::Constant => ExprKind::Constant(
                            self.names
                                .resolve_slot(first()?, b)
                                .map_err(|e| fail(Cause::Resource(e)))?,
                            universes,
                        ),
                        Kind::Lambda | Kind::Pi => {
                            let Some(PendingComponent::Text(text)) = pending.component else {
                                return Err(fail(Cause::Resource(ResourceError::Invariant)));
                            };
                            let binder = match text {
                                "default" => BinderInfo::Default,
                                "implicit" => BinderInfo::Implicit,
                                "strictImplicit" => BinderInfo::StrictImplicit,
                                "instImplicit" => BinderInfo::InstanceImplicit,
                                _ => return Err(fail(Cause::Resource(ResourceError::Invariant))),
                            };
                            let name = self
                                .names
                                .resolve_slot(first()?, b)
                                .map_err(|e| fail(Cause::Resource(e)))?;
                            if matches!(kind, Kind::Lambda) {
                                ExprKind::Lambda(name, expr(1, b)?, expr(2, b)?, binder)
                            } else {
                                ExprKind::Pi(name, expr(1, b)?, expr(2, b)?, binder)
                            }
                        }
                        Kind::Let => {
                            let Some(PendingComponent::Boolean(nondep)) = pending.component else {
                                return Err(fail(Cause::Resource(ResourceError::Invariant)));
                            };
                            ExprKind::Let(
                                self.names
                                    .resolve_slot(first()?, b)
                                    .map_err(|e| fail(Cause::Resource(e)))?,
                                expr(1, b)?,
                                expr(3, b)?,
                                expr(2, b)?,
                                nondep,
                            )
                        }
                        Kind::Projection => {
                            let digits = match pending
                                .component
                                .ok_or_else(|| fail(Cause::Resource(ResourceError::Invariant)))?
                            {
                                PendingComponent::Number(digits) => digits,
                                _ => return Err(fail(Cause::Resource(ResourceError::Invariant))),
                            };
                            let index = digits
                                .iter()
                                .try_fold(0u32, |n, digit| {
                                    n.checked_mul(10)?.checked_add(u32::from(digit - b'0'))
                                })
                                .ok_or_else(|| fail(Cause::NumericRange))?;
                            ExprKind::Projection(
                                self.names
                                    .resolve_slot(first()?, b)
                                    .map_err(|e| fail(Cause::Resource(e)))?,
                                index,
                                expr(1, b)?,
                            )
                        }
                        Kind::NatVal | Kind::StrVal => {
                            let Some(PendingComponent::Text(bytes)) = pending.component else {
                                return Err(fail(Cause::Resource(ResourceError::Invariant)));
                            };
                            if matches!(kind, Kind::NatVal) {
                                ExprKind::Natural(bytes.as_bytes())
                            } else {
                                ExprKind::String(bytes.as_bytes())
                            }
                        }
                        Kind::MData => {
                            // The payload was validated as a JSON object
                            // before any node exists; append copies it verbatim.
                            let Some(PendingComponent::Text(payload)) = pending.component else {
                                return Err(fail(Cause::Resource(ResourceError::Invariant)));
                            };
                            ExprKind::MData(payload.as_bytes(), expr(0, b)?)
                        }
                        _ => unreachable!("expression kind matched above"),
                    };
                    self.expressions
                        .append_export(export, value, &self.levels, &self.names, b)
                };
                let expression = appended.map_err(|error| fail(expression_error(error)))?;
                insert_id(
                    &mut self.expression_ids,
                    self.expressions.index_slot(expression),
                    b,
                )
                .map_err(|e| fail(index_error(e)))?;
            }
        }
        Ok(())
    }
}

pub(crate) mod declarations;
pub(crate) mod quotients;

pub(crate) mod stream;

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<PendingComponent>() == 24);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Pending>() == 88);

impl Decoder {
    pub(crate) fn freeze(&mut self, b: &mut Budget) -> Option<Self> {
        // Only expression publication requires work and a nonempty source.
        // Do that first so a refused offer cannot seal unrelated suffixes.
        let expressions = self.expressions.freeze(b)?;
        Some(Self::from_syntax(
            self.names.freeze(b)?,
            self.levels.freeze(b)?,
            expressions,
            self.name_gap,
        ))
    }

    pub(crate) fn reserve_source(&mut self, b: &mut Budget) -> Option<()> {
        self.expressions.reserve_source(b)
    }
}

#[cfg(all(
    test,
    any(target_os = "linux", all(windows, target_pointer_width = "64"))
))]
mod repair_tests {
    use super::*;
    use crate::syntax::levels::LevelNames;

    #[test]
    fn earlier_repair_shares_originals_and_owns_its_generated_suffix() {
        let mut b = Budget::new();
        let mut d = Decoder::new(&mut b).unwrap();
        d.reserve_source(&mut b).unwrap();
        let root = NameId::ANONYMOUS;
        let parent = d
            .names
            .append(root, Component::String("p"), &mut b)
            .unwrap();
        let alias = d
            .names
            .append(root, Component::String("p"), &mut b)
            .unwrap();
        let child = d
            .names
            .append(alias, Component::Number(b"1"), &mut b)
            .unwrap();
        let u = d
            .levels
            .append(LevelKind::Param(parent), &d.names, &mut b)
            .unwrap();
        d.levels
            .observe_decoded_param(parent, u, &d.names, &mut b)
            .unwrap();
        let value = d
            .expressions
            .append(ExprKind::Constant(child, &[u]), &d.levels, &d.names, &mut b)
            .unwrap();
        let (mark, names, levels, scope) = (
            d.expressions.watermark(),
            d.names.len(),
            d.levels.len(),
            d.levels.original_scope(),
        );
        let early = d.freeze(&mut b).unwrap();

        // Later rows shadow the slots that will be reused for the copy,
        // invalidate the unique parameter and set the global imax marker.
        let future = d
            .names
            .append(root, Component::String("future"), &mut b)
            .unwrap();
        let duplicate = d
            .levels
            .append(LevelKind::Param(alias), &d.names, &mut b)
            .unwrap();
        d.levels
            .observe_decoded_param(alias, duplicate, &d.names, &mut b)
            .unwrap();
        let one = d
            .levels
            .append(LevelKind::Succ(LevelId::ZERO), &d.names, &mut b)
            .unwrap();
        let imax = d
            .levels
            .append(LevelKind::IMax(u, one), &d.names, &mut b)
            .unwrap();
        d.levels.observe_input_imax(imax).unwrap();
        let later = d
            .expressions
            .append(ExprKind::Sort(imax), &d.levels, &d.names, &mut b)
            .unwrap();
        let late = d.freeze(&mut b).unwrap();
        assert!(!late.levels.unique_decoded_param(parent.0, u));
        assert!(late.levels.has_raw_imax_rebuild());

        for source in [&early, &late, &d] {
            let mut scratch = Budget::new();
            let mut r = source
                .repair(mark, names, levels, &scope, &mut scratch)
                .unwrap();
            assert!(r.levels.unique_decoded_param(parent.0, u));
            assert!(!r.levels.has_raw_imax_rebuild());
            assert!(r.names.resolve_slot(future.0, &mut scratch).is_err());
            assert!(r.levels.get(duplicate, &mut scratch).is_err());
            assert!(r.expressions.get(later, &mut scratch).is_err());
            assert!(r.names.discard_since(names - 1, &mut scratch).is_err());
            assert!(r.levels.discard_since(levels - 1, &mut scratch).is_err());
            // None of a wrong tag, a different prefix or an out-of-cut
            // source may furnish an existing canonical ID.
            for (src, p, c) in [
                (child, parent, Component::String("1")),
                (child, root, Component::Number(b"1")),
                (future, root, Component::String("future")),
            ] {
                assert!(r.names.append_copy(src, p, c, &mut scratch).is_err());
            }
            let result = r.declaration_session(&mut scratch, |w| {
                let (copied, ty) = w.copy_theorem(value, value)?;
                assert_eq!(copied, ty);
                assert_eq!(copied.slot(), later.slot());
                let row = w.expressions.get(copied, w.budget).unwrap();
                let kind = row.kind(w.expressions, w.levels, w.budget).unwrap();
                let ExprKind::Constant(name, us) = kind else {
                    panic!("copied root must still be a constant")
                };
                assert_eq!(us, &[duplicate]);
                assert_eq!(w.names.raw_summary(name).unwrap().canonical, child.0);
                let Some((prefix, Component::Number(b"1"))) = w.names.view(name, w.budget).unwrap()
                else {
                    panic!("copied component lost its tag or payload")
                };
                assert_eq!(prefix, future);
                assert_eq!(w.names.raw_summary(prefix).unwrap().canonical, parent.0);
                assert_eq!(late.names.raw_summary(future).unwrap().canonical, future.0);
                Ok(())
            });
            assert!(matches!(result, Ok(None)));
            assert_eq!(r.names.len(), names);
            assert_eq!(r.levels.len(), levels);
            assert_eq!(r.expressions.len(), later.slot() as usize);
            r.retire_repair(&mut scratch).unwrap();
            assert_eq!(scratch.snapshot().live_capacity_bytes, 0);
        }

        drop((early, late));
        // The producer still owns a sealed prefix after all readers join.
        let live = b.snapshot().live_capacity_bytes;
        d.repair(mark, names, levels, &scope, &mut b)
            .unwrap()
            .retire_repair(&mut b)
            .unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, live);
        assert_eq!(
            d.names
                .find_component(root, Component::String("future"), &mut b)
                .unwrap(),
            Some(future)
        );
        assert_eq!(
            d.expressions
                .get(later, &mut b)
                .unwrap()
                .kind(&d.expressions, &d.levels, &mut b)
                .unwrap(),
            ExprKind::Sort(imax)
        );
    }

    #[test]
    fn partial_repair_setup_returns_all_charged_descriptors() {
        let mut b = Budget::new();
        let mut d = Decoder::new(&mut b).unwrap();
        d.reserve_source(&mut b).unwrap();
        // With no expression there can be no pending proof. A refused
        // publication must leave both mutable staging suffixes disposable.
        d.names
            .append(NameId::ANONYMOUS, Component::String("staged"), &mut b)
            .unwrap();
        d.levels
            .append(LevelKind::Succ(LevelId::ZERO), &d.names, &mut b)
            .unwrap();
        assert!(d.freeze(&mut b).is_none());
        d.levels.discard_since(1, &mut b).unwrap();
        d.names.discard_since(1, &mut b).unwrap();
        d.expressions
            .append(ExprKind::Sort(LevelId::ZERO), &d.levels, &d.names, &mut b)
            .unwrap();
        let src = d.freeze(&mut b).unwrap();
        let mark = src.expressions.watermark();
        let scope = src.levels.original_scope();
        let repair = |b: &mut Budget| src.repair(mark, 1, 1, &scope, b);
        let mut scratch = Budget::new();
        let r = repair(&mut scratch).unwrap();
        let setup = scratch.snapshot().live_capacity_bytes;
        r.retire_repair(&mut scratch).unwrap();
        assert!(setup > 0);
        assert_eq!(scratch.snapshot().live_capacity_bytes, 0);
        for available in [0, setup / 2, setup - 1] {
            let occupied = scratch.remaining_storage() - available;
            scratch.reserve(occupied).unwrap();
            assert!(matches!(repair(&mut scratch), Err(ResourceError::Storage)));
            assert_eq!(scratch.snapshot().live_capacity_bytes, occupied);
            scratch.release(occupied).unwrap();
        }
        assert!(src.repair(mark, 1, 2, &scope, &mut scratch).is_err());
        assert_eq!(scratch.snapshot().live_capacity_bytes, 0);

        // Setup fits but a subsequent private level allocation fails.
        let mut r = repair(&mut scratch).unwrap();
        let occupied = scratch.remaining_storage();
        scratch.reserve(occupied).unwrap();
        assert_eq!(
            r.levels
                .append(LevelKind::Succ(LevelId::ZERO), &r.names, &mut scratch),
            Err(ResourceError::Storage)
        );
        r.retire_repair(&mut scratch).unwrap();
        assert_eq!(scratch.snapshot().live_capacity_bytes, occupied);
        scratch.release(occupied).unwrap();
    }
}
