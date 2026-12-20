//! Full traversal/cache and private positive comparison; no declaration checking.
pub(crate) mod cache;
pub(crate) mod comparison;
pub(crate) mod machine;
mod positive;

use super::{Environment, Head, HeadError, Scope, release};
use crate::resource::{Budget, ReductionPath, ResourceError, SessionCacheBudget};
use crate::syntax::expressions::{BinderInfo, ExprId, ExprKind, Expressions, binding::Binding};
use crate::syntax::levels::{Levels, NameId};
use crate::syntax::local_context::{CheckedTy, FreeId, LocalContext};
use crate::syntax::names::Names;
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;

/// Completed beta/delta/zeta normal syntax under the checked-input premises.
/// Height is the longest demanded route below the incoming counter, not total
/// rewrites or semantic work. This carries no new typing or conversion judgment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Normal {
    pub expression: ExprId,
    pub height: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Normal>() == 8);

#[derive(Clone, Copy)]
enum Frame {
    Visit(ExprId, ReductionPath),
    HeadReady(ExprId, ReductionPath),
    CacheFinish(ExprId),
    ProjectionFinish {
        head: ExprId,
        height: u32,
    },
    AppArgument {
        head: ExprId,
        path: ReductionPath,
        height: u32,
    },
    AppFinish {
        head: ExprId,
        height: u32,
        function: Normal,
    },
    BinderOpen {
        head: ExprId,
        path: ReductionPath,
        height: u32,
    },
    BinderFinish {
        head: ExprId,
        height: u32,
        domain: Normal,
        local: FreeId,
    },
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Frame>() <= 24);
#[derive(Default)]
struct Scratch {
    frames: Vec<Frame>,
}
impl Scratch {
    fn push(&mut self, frame: Frame, b: &mut Budget) -> Result<(), ResourceError> {
        let count = self
            .frames
            .len()
            .checked_add(1)
            .ok_or(ResourceError::Counter)?;
        b.reserve_frames(1)?;
        if let Err(error) = b.grow_vec(&mut self.frames, count) {
            b.release_frames(1)?;
            return Err(error);
        }
        self.frames.push(frame);
        Ok(())
    }
    fn pop(&mut self, b: &mut Budget) -> Result<Option<Frame>, ResourceError> {
        let frame = self.frames.pop();
        if frame.is_some() {
            b.release_frames(1)?;
        }
        Ok(frame)
    }
    fn retire(self, b: &mut Budget) -> Result<(), ResourceError> {
        let count = self.frames.len();
        let a = release(self.frames, b);
        let c = b.release_frames(count);
        a.and(c)
    }
}
fn take(pending: &mut Option<Normal>) -> Result<Normal, ResourceError> {
    pending.take().ok_or(ResourceError::Invariant)
}
fn height(head: u32, left: u32, right: u32) -> Result<u32, ResourceError> {
    head.checked_add(left.max(right))
        .ok_or(ResourceError::Counter)
}
/// Only copies constant-size binder fields; no borrowed payload outlives syntax
/// mutation and no temporary heap copy is needed to reconstruct a binder.
fn binder(
    head: ExprId,
    e: &Expressions,
    l: &Levels,
    b: &mut Budget,
) -> Result<(bool, NameId, ExprId, ExprId, BinderInfo), ResourceError> {
    match e.get(head, b)?.kind(e, l, b)? {
        ExprKind::Lambda(name, domain, body, annotation) => {
            Ok((true, name, domain, body, annotation))
        }
        ExprKind::Pi(name, domain, body, annotation) => Ok((false, name, domain, body, annotation)),
        _ => Err(ResourceError::Invariant),
    }
}

/// Only original alpha identity permits reusing the constructor's field
/// formation evidence. Equal normal forms can also have zero height.
pub(crate) enum ParameterEquality {
    Identical,
    Normalized(u32),
}

/// Both traversals borrow the same checked context and share the completed
/// normal forms. No generated expression leaves the comparison.
struct Domains<'a> {
    scope: Scope<'a>,
    environment: &'a Environment<'a>,
    expressions: &'a mut Expressions,
    levels: &'a mut Levels<'static>,
    names: &'a Names<'a>,
    locals: &'a mut LocalContext,
    ledger: &'a mut SessionCacheBudget,
    budget: &'a mut Budget,
    cache: cache::Cache,
}
impl Domains<'_> {
    /// Checked syntax in this fixed scope only. Every child inherits the
    /// exposed head's path. Sibling paths combine by maximum. Fresh locals
    /// use original checked domains, never their normalized forms.
    /// Failure leaves opened locals and syntax for declaration retirement.
    fn normalize(&mut self, root: ExprId, path: ReductionPath) -> Result<Normal, HeadError> {
        let mut machine = machine::Machine::new(root, path, self.locals.depth(), self.budget)?;
        let result = (|| loop {
            let demand = machine.advance(
                self.expressions,
                self.levels,
                self.names,
                self.locals,
                self.budget,
                &mut self.cache,
                self.ledger,
            )?;
            match demand {
                machine::Demand::Head { root, incoming } => {
                    let head = self.scope.expose(
                        root,
                        incoming,
                        self.environment,
                        self.expressions,
                        self.levels,
                        self.names,
                        self.locals,
                        self.budget,
                    )?;
                    machine.resume_head(head)?;
                }
                machine::Demand::Complete(normal) => return Ok(normal),
            }
        })();
        let cleanup = machine.retire(self.budget).err();
        match select_failure([result.as_ref().err().copied(), cleanup]) {
            Some(error) => Err(error),
            None => result,
        }
    }
}
pub(crate) fn select_failure<const N: usize>(errors: [Option<HeadError>; N]) -> Option<HeadError> {
    use super::UseError;
    use crate::resource::failure::FailureOutcome;
    use crate::syntax::expressions::ExpressionError;
    use crate::syntax::levels::ScopeError;
    let internal = |error: &HeadError| match error {
        HeadError::Use(
            UseError::Resource(error)
            | UseError::Scope(ScopeError::Resource(error))
            | UseError::Expression(ExpressionError::Resource(error)),
        ) => error.failure_report().outcome == FailureOutcome::InternalError,
        // Checked stored literal bytes cannot become invalid during rebuilding.
        // Keep this invariant classification even before the outer report adapter.
        HeadError::Use(UseError::Expression(
            ExpressionError::InvalidNatural | ExpressionError::InvalidString,
        )) => true,
        _ => false,
    };
    errors
        .into_iter()
        .flatten()
        .find(internal)
        // A locally unsupported operation may be retried. Its retirement
        // error must remain visible to that owner.
        .or_else(|| {
            errors
                .into_iter()
                .flatten()
                .find(|error| *error != HeadError::Unsupported)
        })
        .or_else(|| errors.into_iter().flatten().next())
}

impl Scope<'_> {
    /// Compare a checked constructor domain with its checked family parameter.
    /// The declaration owner fixes the scope and validates both frontiers
    /// before entry. It remains poisoned until the result and cleanup return.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn compare_parameter_domains(
        self,
        left: ExprId,
        right: ExprId,
        incoming: ReductionPath,
        environment: &Environment,
        expressions: &mut Expressions,
        levels: &mut Levels<'static>,
        names: &Names,
        locals: &mut LocalContext,
        ledger: &mut SessionCacheBudget,
        budget: &mut Budget,
    ) -> Result<ParameterEquality, HeadError> {
        budget.charge_work(1)?;
        match positive::compare_structure(
            left,
            right,
            positive::LevelRule::Identity(levels),
            expressions,
            names,
            budget,
            None,
        ) {
            Ok(()) => return Ok(ParameterEquality::Identical),
            Err(HeadError::Unsupported) => {}
            Err(error) => return Err(error),
        }
        let mut domains = Domains {
            scope: self,
            environment,
            expressions,
            levels,
            names,
            locals,
            ledger,
            budget,
            cache: cache::Cache::default(),
        };
        let result = (|| {
            let left = domains.normalize(left, incoming)?;
            let right = domains.normalize(right, incoming)?;
            positive::compare_structure(
                left.expression,
                right.expression,
                positive::LevelRule::Universe(domains.levels, None),
                domains.expressions,
                domains.names,
                domains.budget,
                None,
            )?;
            Ok(ParameterEquality::Normalized(left.height.max(right.height)))
        })();
        let cleanup = domains.cache.retire(domains.ledger, domains.budget);
        match select_failure([
            result.as_ref().err().copied(),
            cleanup.err().map(HeadError::from),
        ]) {
            Some(error) => Err(error),
            None => result,
        }
    }
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    Frame => 24,
}
