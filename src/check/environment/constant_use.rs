//! Ordinary constant type transport and immediate delta. Does not validate entries.
use super::*;

use crate::syntax::expressions::{ExpressionError, Expressions};
use crate::syntax::levels::{LevelId, Levels, ScopeError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mode {
    Safe,
    Unsafe,
}
/// The validator fixes these frontiers and the caller's universe scope. They
/// must originate in this run; generated templates are not admitted by supplying
/// a later numeric frontier. Formation requires its live validator-minted token.
pub(crate) struct ConstantUse<'a> {
    pub name: NameId,
    pub arguments: &'a [LevelId],
    pub parameters: &'a [NameId],
    pub before: usize,
    pub formation: Option<Formation>,
    pub mode: Mode,
    pub expression_end: usize,
    pub level_end: usize,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UseError {
    Resource(ResourceError),
    Unavailable,
    UnsafeUse,
    Arity,
    /// Exact arithmetic authority and two checked closed literals were
    /// established, but their computation exceeds implemented backend bounds.
    LiteralArithmetic,
    Scope(ScopeError),
    Expression(ExpressionError),
}
impl From<ResourceError> for UseError {
    fn from(e: ResourceError) -> Self {
        Self::Resource(e)
    }
}
impl From<ScopeError> for UseError {
    fn from(e: ScopeError) -> Self {
        match e {
            ScopeError::Resource(e) => Self::Resource(e),
            e => Self::Scope(e),
        }
    }
}
impl From<ExpressionError> for UseError {
    fn from(e: ExpressionError) -> Self {
        match e {
            ExpressionError::Resource(e) => Self::Resource(e),
            e => Self::Expression(e),
        }
    }
}
/// Borrowed installed-definition classification, not transported syntax or a
/// checking certificate. Used only to schedule permitted comparison routes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DeltaCandidate {
    pub priority: (u8, u32),
    pub body: ExprId,
}

impl Environment<'_> {
    /// Failure to recognize a prelude alone is inconclusive. Only a visible
    /// contradictory declaration can refute an original literal.
    pub(crate) fn literal_mismatch(
        &self,
        name: &str,
        before: usize,
        names: &Names,
        expressions: &Expressions,
        levels: &Levels,
        budget: &mut Budget,
    ) -> Result<Option<crate::decode::primitive_decode::ordinary_session::Negative>, ResourceError>
    {
        use crate::decode::primitive_decode::ordinary_session::Negative;
        use crate::syntax::expressions::ExprKind;
        use crate::syntax::names::Component;
        let Some(id) = names.find_component(NameId::ANONYMOUS, Component::String(name), budget)?
        else {
            return Ok(None);
        };
        let Some(entry) = self.lookup(id, before, names, budget)? else {
            return Ok(None);
        };
        if entry.safety == Safety::Unsafe {
            return Ok(Some(Negative::UnsafeReference));
        }
        if !matches!(
            levels.profile(),
            crate::check::rules::RuleProfile::LeanExport320
        ) {
            return Ok(None);
        }
        let mut incompatible = || -> Result<bool, ResourceError> {
            if name == "Nat" {
                if matches!(entry.kind, StoredKind::Ordinary(_)) || !entry.parameters.is_empty() {
                    return Ok(true);
                }
                if let TypeSource::Original(ty) = entry.ty
                    && matches!(
                        expressions
                            .get(ty, budget)?
                            .kind(expressions, levels, budget)?,
                        ExprKind::Sort(crate::syntax::levels::LevelId::ZERO)
                    )
                {
                    return Ok(true);
                }
            }
            let Some(ind) = self.inductive(id, before, names, budget)? else {
                return Ok(false);
            };
            match name {
                "Nat" => {
                    let [zero, succ] = ind.constructors else {
                        return Ok(true);
                    };
                    for (ctor, required) in [(zero, "zero"), (succ, "succ")] {
                        let Some((prefix, part)) = names.view(ctor.constructor, budget)? else {
                            return Ok(false);
                        };
                        if !matches!(part, Component::String(s) if s == required)
                            || names.summary(prefix, budget)?.canonical
                                != names.summary(id, budget)?.canonical
                        {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                }
                "String" => Ok(ind.constructors.is_empty()
                    || matches!(ind.constructors, [ctor] if ctor.num_fields == 0)),
                _ => Ok(false),
            }
        };
        Ok(incompatible()?.then_some(Negative::RenovationLiteralCarrier))
    }
    // Shared preconditions do not establish typing: entries must already satisfy
    // the owning validator's invariant, and generated frontiers cannot be forged.
    pub(super) fn check_use<'a>(
        &'a self,
        use_site: &ConstantUse<'_>,
        levels: &Levels,
        names: &Names,
        b: &mut Budget,
    ) -> Result<ConstantSignature<'a>, UseError> {
        b.charge_work(1)?;
        if use_site.formation.is_some() {
            self.check_scope(
                use_site.before,
                use_site.formation,
                use_site.expression_end,
                use_site.level_end,
            )?;
        }
        let entry = self
            .lookup_visible(use_site.name, use_site.before, use_site.formation, names, b)?
            .ok_or(UseError::Unavailable)?;
        if use_site.mode == Mode::Safe && entry.safety != Safety::Safe {
            return Err(UseError::UnsafeUse);
        }
        if entry.parameters.len() != use_site.arguments.len() {
            return Err(UseError::Arity);
        }
        levels.check_scope(names, use_site.parameters, use_site.arguments, b)?;
        Ok(entry)
    }
    /// Inspect a validated candidate without transporting its body or charging a
    /// reduction. None establishes only ordinary delta inapplicability. Failed
    /// visibility, safety, arity, scope, or a promised missing body stays an error.
    pub(crate) fn delta_candidate(
        &self,
        site: ConstantUse<'_>,
        levels: &Levels,
        names: &Names,
        b: &mut Budget,
    ) -> Result<Option<DeltaCandidate>, UseError> {
        let entry = self.check_use(&site, levels, names, b)?;
        let hint = match entry.kind {
            StoredKind::Ordinary(Kind::Definition) => entry.hint.ok_or(ResourceError::Invariant)?,
            StoredKind::Ordinary(Kind::Theorem) if levels.profile().theorems_unfold() => {
                Hint::Opaque
            }
            _ => return Ok(None),
        };
        let body = entry.value.ok_or(ResourceError::Invariant)?;
        let priority = match hint {
            Hint::Abbrev => (2, 0),
            Hint::Opaque => (0, 0),
            Hint::Regular(bytes) => {
                // Exact exported UInt32 priority; no recomputation from the body.
                b.charge_work(bytes.len() as u64 + 1)?;
                let mut height = 0u32;
                for &digit in bytes {
                    if !digit.is_ascii_digit() {
                        return Err(ResourceError::Invariant.into());
                    }
                    height = height
                        .checked_mul(10)
                        .and_then(|n| n.checked_add((digit - b'0') as u32))
                        .ok_or(UseError::Unavailable)?;
                }
                (1, height)
            }
        };
        Ok(Some(DeltaCandidate { priority, body }))
    }
}
