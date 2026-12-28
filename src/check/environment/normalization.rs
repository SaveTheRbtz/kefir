//! Visibility and error precedence shared by declaration and formation judgments.
use super::Formation;
pub(crate) use super::constant_use::{Mode, UseError};
use crate::resource::{ReductionPath, ResourceError};
use crate::syntax::expressions::ExprId;
use crate::syntax::levels::NameId;
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;

/// Fixed validated environment or private checked-signature phase, with original
/// template frontiers. A larger numeric frontier alone grants no staging access.
/// Parameters belong to the same immutable name origin.
#[derive(Clone, Copy)]
pub(crate) struct Scope<'a> {
    pub parameters: &'a [NameId],
    pub before: usize,
    pub formation: Option<Formation>,
    pub mode: Mode,
    pub expression_end: usize,
    pub level_end: usize,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Scope<'_>>() == 56);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HeadError {
    Use(UseError),
    Unsupported,
}
impl From<UseError> for HeadError {
    fn from(error: UseError) -> Self {
        Self::Use(error)
    }
}
impl From<ResourceError> for HeadError {
    fn from(error: ResourceError) -> Self {
        Self::Use(error.into())
    }
}
impl From<crate::syntax::expressions::ExpressionError> for HeadError {
    fn from(error: crate::syntax::expressions::ExpressionError) -> Self {
        Self::Use(error.into())
    }
}

/// Only the head route completed. Children beneath binders and neutral
/// applications may still reduce. This is neither a full normal form nor a
/// conversion/typing judgment, even when the returned handle equals the input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Head {
    pub expression: ExprId,
    pub path: ReductionPath,
}

pub(crate) fn select_failure<const N: usize>(errors: [Option<HeadError>; N]) -> Option<HeadError> {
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
