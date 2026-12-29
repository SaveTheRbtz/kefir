//! Staged inductive and quotient queries. The declaration session owns
//! generated syntax and local certificates. Only the value graph infers types.
use super::*;
use crate::check::environment::kernel::{self, FormationInput};
use crate::syntax::levels::LevelZero;
use crate::syntax::local_context::CheckedTy;

impl From<ResourceError> for Stop {
    fn from(error: ResourceError) -> Self {
        Self::Resource(error)
    }
}
impl From<ExpressionError> for Stop {
    fn from(error: ExpressionError) -> Self {
        Self::Expression(error)
    }
}
impl From<HeadError> for Stop {
    fn from(error: HeadError) -> Self {
        Self::Inference(error)
    }
}

impl Working<'_> {
    fn query(
        &mut self,
        input: FormationInput<'_>,
        path: &mut ReductionPath,
        scope: Scope<'_>,
        environment: &Environment,
    ) -> Result<Option<LevelId>, Stop> {
        if let Some(e) = self.owned_cleanup {
            return Err(e.into());
        }
        if let Some(e) = self.owned_failure {
            return Err(e);
        }
        self.check_formation_origin(scope)?;
        let pre = self.pre_staging_sorts();
        self.owned_failure = Some(Stop::Resource(ResourceError::Invariant));
        let result = kernel::formation(
            environment,
            input,
            path,
            &scope,
            pre,
            self.context,
            self.names,
            self.expressions,
            self.levels,
            self.budget,
            *self.stack_range,
        );
        self.owned_failure = result.as_ref().err().copied();
        result
    }

    pub(crate) fn formation_sort(
        &mut self,
        root: ExprId,
        scope: Scope<'_>,
        environment: &Environment,
    ) -> Result<LevelId, Stop> {
        self.query(
            FormationInput::Expression(root),
            &mut ReductionPath::start(),
            scope,
            environment,
        )?
        .ok_or(ResourceError::Invariant.into())
    }

    pub(crate) fn formed_field_sort(
        &mut self,
        field: CheckedTy,
        scope: Scope<'_>,
        environment: &Environment,
    ) -> Result<LevelId, Stop> {
        self.query(
            FormationInput::FormedField(field),
            &mut ReductionPath::start(),
            scope,
            environment,
        )?
        .ok_or(ResourceError::Invariant.into())
    }

    pub(crate) fn check_term(
        &mut self,
        root: ExprId,
        scope: Scope<'_>,
        environment: &Environment,
    ) -> Result<(), Stop> {
        self.query(
            FormationInput::WellTyped(root),
            &mut ReductionPath::start(),
            scope,
            environment,
        )
        .map(drop)
    }

    fn check_formation_origin(&self, scope: Scope<'_>) -> Result<(), Stop> {
        if scope.expression_end != self.original_expressions
            || scope.level_end != self.original_levels
        {
            return Err(ResourceError::Invariant.into());
        }
        Ok(())
    }

    /// Generated rules have no authority to refute an input. Check the
    /// expected type independently before checking the rule against it.
    pub(crate) fn check_formation_rule(
        &mut self,
        root: ExprId,
        expected: ExprId,
        scope: Scope<'_>,
        environment: &Environment,
    ) -> Result<bool, Stop> {
        match self.query(
            FormationInput::Rule(root, expected),
            &mut ReductionPath::start(),
            scope,
            environment,
        ) {
            Ok(_) => Ok(true),
            Err(Stop::Unsupported | Stop::Judgment(_)) => {
                self.owned_failure = None;
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn retire_rule_probe(
        &mut self,
        expressions: crate::syntax::expressions::Watermark,
        levels: usize,
    ) -> Result<(), Stop> {
        if let Some(error) = self.owned_cleanup {
            return Err(error.into());
        }
        if let Some(error) = self.owned_failure {
            return Err(error);
        }
        self.owned_cleanup = Some(ResourceError::Invariant);
        let result = self
            .expressions
            .discard_since(expressions, self.budget)
            .and_then(|()| self.levels.discard_since(levels, self.budget));
        self.owned_cleanup = result.as_ref().err().copied();
        result.map_err(Stop::Resource)
    }

    /// Establish type formation, including the demanded inferred-type exposure.
    /// Used at declaration roots; errors remain owned even if a caller ignores one.
    pub(crate) fn check_type(
        &mut self,
        root: ExprId,
        require_proposition: bool,
        incoming: ReductionPath,
        scope: Scope<'_>,
        environment: &Environment,
    ) -> Result<ReductionPath, Stop> {
        if let Some(error) = self.owned_cleanup {
            return Err(error.into());
        }
        // This consumer returns only a scalar path. Its input root and every
        // caller-owned local/source predate these marks; the inferred type and
        // Sort level below must not escape them.
        let expression_mark = self.expressions.watermark();
        let level_end = self.levels.len();
        let name_end = self.names.len();

        let mut path = incoming;
        let level = self
            .query(
                FormationInput::Expression(root),
                &mut path,
                scope,
                environment,
            )?
            .ok_or(ResourceError::Invariant)?;
        self.owned_failure = Some(Stop::Resource(ResourceError::Invariant));
        let result = (|| {
            // Test the sort of the declared type, not the type
            // expression itself. The summary is valid for this immutable
            // level store, including nonliteral identically-zero levels.
            // Total decision: NonZero rejects the
            // declaration as not a proposition.
            if require_proposition && self.levels.get(level, self.budget)?.zero() != LevelZero::Zero
            {
                return Err(Stop::Judgment(Negative::ExpectedProposition));
            }
            Ok(path)
        })()
        .and_then(|path| {
            // Both inference/exposure drivers and their semantic tables
            // have retired. Preserve terminal cleanup independently from
            // operation poison, including an unwind or partial name removal.
            self.owned_cleanup.get_or_insert(ResourceError::Invariant);
            let cleanup = (|| {
                self.expressions
                    .discard_since(expression_mark, self.budget)?;
                self.levels.discard_since(level_end, self.budget)?;
                self.names.discard_since(name_end, self.budget)
            })();
            self.owned_cleanup = cleanup.as_ref().err().copied();
            cleanup.map(|()| path).map_err(Stop::Resource)
        });
        self.owned_failure = result.as_ref().err().copied();
        result
    }

    /// Caller supplies an already checked expression (including checked active
    /// locals) in this exact session and scope. This exposes it, never infers
    /// unchecked syntax or authorizes a new negative. Demanded observations and
    /// comparisons retain the driver's restricted staging policy.
    pub(crate) fn expose_checked(
        &mut self,
        root: ExprId,
        mut path: ReductionPath,
        scope: Scope<'_>,
        environment: &Environment,
    ) -> Result<crate::check::environment::normalization::Head, Stop> {
        if let Some(error) = self.owned_failure {
            return Err(error);
        }
        use crate::check::environment::normalization::Head;
        if matches!(
            self.expressions.get(root, self.budget)?.kind(
                self.expressions,
                self.levels,
                self.budget
            )?,
            ExprKind::Pi(..) | ExprKind::Sort(..)
        ) {
            return Ok(Head {
                expression: root,
                path,
            });
        }
        let mut out = kernel::Readback::default();
        let checked = self
            .query(
                FormationInput::Head(root, &mut out),
                &mut path,
                scope,
                environment,
            )
            .map(drop);
        let result = out
            .finish(checked, root, self)
            .map(|expression| Head { expression, path });
        self.owned_failure = result.as_ref().err().copied();
        result
    }

    /// Both operands have completed checking in this exact ordinary scope.
    /// No failed comparison or abandoned child supplies negative evidence.
    pub(crate) fn compare_checked_types(
        &mut self,
        left: ExprId,
        right: ExprId,
        incoming: ReductionPath,
        scope: Scope<'_>,
        environment: &Environment,
    ) -> Result<ReductionPath, Stop> {
        let mut path = incoming;
        self.query(
            FormationInput::SameType(left, right),
            &mut path,
            scope,
            environment,
        )?;
        Ok(path)
    }
}
