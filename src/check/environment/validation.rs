//! Initial /15 ordinary validation. No whole-input verdict or public API.
use super::{Environment, kernel::Attempt};
use crate::check::environment::normalization::{Mode, Scope};
use crate::decode::primitive_decode::{
    Decoder,
    declarations::{Kind, Request, Safety, policy::Marker},
    ordinary_session::{Negative, Stop, Working},
};
use crate::report::axiom_report::Axioms;
use crate::resource::{
    Budget, Event, ReductionPath, ResourceError,
    failure::{FailureOutcome, FailureReport},
};
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;

mod copied_proposition;
mod inductives;
mod quotients;
mod schema_match;
pub(crate) mod stream;
mod theorem_judgments;
mod unsafe_candidate;

use crate::syntax::levels::OriginalScopeSummary;

// A serial stream builds its first table by scanning the preceding original
// rows. Small exports can check their declaration roots directly.
const SERIAL_SCOPE_MIN_EXPRESSIONS: usize = 1 << 16;

pub(crate) struct State {
    raw_walk: super::raw_universe::Reachability,
    scope_summary: Option<OriginalScopeSummary>,
    environment: Environment<'static>,
    retention: super::kernel::Retention,
    theorem_judgments: theorem_judgments::RootJudgments,
    axioms: Axioms,
    checked: u64,
    failure: Option<FailureReport>,
}
// Declaration entries remain unchanged.
#[cfg(target_pointer_width = "64")]
const _: [(); 1408
    + size_of::<super::raw_universe::Reachability>()
    + size_of::<theorem_judgments::RootJudgments>()
    + size_of::<Option<OriginalScopeSummary>>()] = [(); size_of::<State>()];
fn unsupported() -> FailureReport {
    FailureReport {
        outcome: FailureOutcome::Decline,
        code: "support.semantic",
    }
}

#[cfg(feature = "introspection")]
fn capture_ordinary(
    work: &mut crate::decode::primitive_decode::ordinary_session::Working<'_>,
    request: &Request<'_>,
    error: Stop,
    ty: crate::syntax::expressions::ExprId,
    value: Option<crate::syntax::expressions::ExprId>,
    mismatch: Option<crate::report::failure_snapshot::Mismatch>,
) {
    use crate::check::diagnostic::Sources;
    use crate::check::environment::normalization::HeadError;
    use crate::decode::primitive_decode::ordinary_session::Negative;
    use crate::report::failure_snapshot::{Capture, Identity, Role, Rule, Snapshot};
    if work
        .budget
        .failure_snapshot()
        .is_some_and(crate::report::failure_snapshot::Snapshot::has_rules)
    {
        return;
    }
    let rules: &[Rule] = match error {
        Stop::Judgment(Negative::RenovationInductiveMismatch) => &[Rule::ConstructorValidation],
        Stop::Judgment(
            Negative::ExpectedSort
            | Negative::ExpectedPi
            | Negative::ExpectedProposition
            | Negative::RenovationRigidNonSort,
        ) => &[Rule::Formation, Rule::Inference],
        Stop::Judgment(
            Negative::TypeMismatch
            | Negative::RenovationSortMismatch
            | Negative::RenovationRigidTypeMismatch
            | Negative::RenovationConcreteMismatch,
        ) => &[Rule::Inference, Rule::Conversion],
        Stop::Judgment(
            Negative::DuplicateUniverseParameter
            | Negative::UnknownUniverseParameter
            | Negative::OpenDeclaration,
        )
        | Stop::Scope(_) => &[Rule::DeclarationPolicy],
        Stop::Judgment(
            Negative::MissingConstant
            | Negative::RenovationLiteralCarrier
            | Negative::UnsafeReference
            | Negative::UniverseArity
            | Negative::InvalidProjection
            | Negative::RenovationProjectionFamily
            | Negative::RenovationProjectionField
            | Negative::RenovationProjectionForbidden,
        )
        | Stop::Inference(_) => &[Rule::Inference],
        Stop::Normalization(HeadError::Unsupported) | Stop::Observation(HeadError::Unsupported) => {
            &[Rule::Inference, Rule::UnsupportedReduction]
        }
        Stop::Normalization(_) | Stop::Observation(_) | Stop::Expression(_) => &[Rule::Inference],
        Stop::Copy(_) => &[Rule::Formation],
        Stop::Unsupported | Stop::ProbeYield => &[Rule::Inference],
        Stop::Resource(_) => &[Rule::Inference],
    };
    let identities = [
        Identity::name(Role::Declaration, request.name),
        Identity::expression(Role::Type, ty),
        value
            .map(|value| Identity::expression(Role::Value, value))
            .unwrap_or_else(|| Identity::expression(Role::Type, ty)),
    ];
    let identities = if value.is_some() {
        &identities[..]
    } else {
        &identities[..2]
    };
    let snapshot = Snapshot::capture(Capture {
        declaration: Some(request.name),
        rules,
        identities,
        invariant: None,
        delayed: None,
        mismatch,
        sources: Sources {
            expressions: work.expressions,
            levels: work.levels,
            names: work.names,
            locals: Some(work.context),
        },
    });
    work.budget.capture_failure(snapshot);
}

#[cfg(feature = "introspection")]
fn capture_ordinary_result(
    result: &Result<Admission, FailureReport>,
    request: &Request<'_>,
    ordinal: u64,
    expected_ordinal: Option<u64>,
    decoder: &Decoder,
    budget: &mut Budget,
) {
    use crate::check::diagnostic::Sources;
    use crate::report::failure_snapshot::{
        Capture, Identity, Invariant, InvariantEvidence, Role, Rule, Snapshot, Value, ValueRole,
    };
    if budget.failure_snapshot().is_some() || matches!(result, Ok(Admission::Installed)) {
        return;
    }
    let rule = match result {
        Ok(Admission::Duplicate) => Rule::Publication,
        Err(failure) if failure.code == "support.policy" => Rule::DeclarationPolicy,
        Err(failure) if failure.code == "support.semantic" => Rule::DeclarationPolicy,
        _ => Rule::Inference,
    };
    let values = [
        Value {
            role: ValueRole::Expected,
            value: expected_ordinal.unwrap_or(0),
        },
        Value {
            role: ValueRole::Actual,
            value: ordinal,
        },
    ];
    let invariant = matches!(result, Err(failure) if failure.code == "internal.invariant")
        .then_some(expected_ordinal)
        .flatten()
        .filter(|&expected| expected != ordinal)
        .map(|_| InvariantEvidence {
            invariant: Invariant::DeclarationSequence,
            values: &values,
        })
        .or_else(|| {
            matches!(result, Err(failure) if failure.code == "internal.invariant").then_some(
                InvariantEvidence {
                    invariant: Invariant::Unavailable,
                    values: &[],
                },
            )
        });
    let (names, levels, expressions) = decoder.syntax();
    let identities = [
        Identity::name(Role::Declaration, request.name),
        Identity::expression(Role::Type, request.ty),
    ];
    budget.capture_failure(Snapshot::capture(Capture {
        declaration: Some(request.name),
        rules: &[rule],
        identities: &identities,
        invariant,
        delayed: None,
        mismatch: None,
        sources: Sources {
            expressions,
            levels,
            names,
            locals: None,
        },
    }));
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Admission {
    Installed,
    Duplicate,
    TypeMismatch,
    /// A completed format-3.2.0 permission or exact export check failed.
    RenovationMismatch,
}
impl Admission {
    /// This owner has a legacy negative but its evidence can read rules that
    /// are still unqualified for the renovation profile.
    fn profile_dependent_mismatch(decoder: &Decoder) -> Result<Self, FailureReport> {
        if matches!(
            decoder.syntax().1.profile(),
            crate::check::rules::RuleProfile::LeanExport320
        ) {
            Err(FailureReport {
                outcome: FailureOutcome::Decline,
                code: "support.semantic",
            })
        } else {
            Ok(Self::TypeMismatch)
        }
    }
}
/// Original roots only. A failed ordinary conversion merely schedules this
/// check; only the independently established typing contradiction is returned.
fn original_type_contradiction(
    work: &mut Working<'_>,
    request: &Request<'_>,
    environment: &Environment,
) -> Result<bool, Stop> {
    use crate::syntax::expressions::ExprKind;
    let kind = |id, b: &mut Budget| {
        work.expressions
            .get(id, b)?
            .kind(work.expressions, work.levels, b)
    };
    match kind(request.ty, work.budget)? {
        ExprKind::Let(_, ty, value, _, _) if ty == value => {
            let ExprKind::Constant(name, &[]) = kind(ty, work.budget)? else {
                return Ok(false);
            };
            let Some(sig) = environment.lookup(name, environment.len(), work.names, work.budget)?
            else {
                return Ok(false);
            };
            let super::TypeSource::Original(family_type) = sig.ty else {
                return Ok(false);
            };
            Ok(sig.parameters.is_empty()
                && environment
                    .inductive(name, environment.len(), work.names, work.budget)?
                    .is_some()
                && matches!(kind(family_type, work.budget)?, ExprKind::Sort(_)))
        }
        ExprKind::Pi(_, domain, codomain, _) => {
            let Some(value) = request.value else {
                return Ok(false);
            };
            let ExprKind::Lambda(_, lambda_domain, body, _) = kind(value, work.budget)? else {
                return Ok(false);
            };
            if domain != lambda_domain || !matches!(kind(body, work.budget)?, ExprKind::Bound(0)) {
                return Ok(false);
            }
            // Under x : Sort u, the identity body has type Sort u.
            // The rigid local x cannot be definitionally equal to Sort u.
            if matches!(kind(codomain, work.budget)?, ExprKind::Bound(0)) {
                return Ok(matches!(kind(domain, work.budget)?, ExprKind::Sort(_)));
            }
            let (ExprKind::Sort(a), ExprKind::Sort(b)) =
                (kind(domain, work.budget)?, kind(codomain, work.budget)?)
            else {
                return Ok(false);
            };
            Ok(work
                .levels
                .with_helpers(work.names, work.budget, |h| h.compare_universes(a, b))?
                == crate::syntax::levels::UniverseComparison::NotEqual)
        }
        _ => Ok(false),
    }
}
/// Validation has read-only access to its historical declaration prefix.
/// Only the admitting stream can prepare certificates and publish a result.
struct Ordinary<'a> {
    // Set from the original roots at admission, before any body is copied.
    raw_imax_rebuild: bool,
    environment: &'a Environment<'a>,
    retention: &'a mut super::kernel::Retention,
    theorem_judgments: &'a mut theorem_judgments::RootJudgments,
    scope_summary: &'a mut Option<OriginalScopeSummary>,
}

impl Ordinary<'_> {
    fn check(
        self,
        request: &Request<'_>,
        ordinal: u64,
        decoder: &mut Decoder,
        budget: &mut Budget,
        // A repair has already passed admission and cannot publish another producer.
        axiom_policy: Option<crate::AxiomPolicy>,
        mut pending: Option<&mut super::frozen::Pending>,
    ) -> Result<Option<Admission>, FailureReport> {
        let (_, levels, expressions) = decoder.syntax();
        let expression_end = expressions.len();
        let level_end = levels.len();
        let before = self.environment.len();
        let mode = if request.kind == Kind::Axiom && request.safety == Safety::Unsafe {
            Mode::Unsafe
        } else {
            Mode::Safe
        };
        let scope = || Scope {
            formation: None,
            parameters: request.parameters,
            before,
            mode,
            expression_end,
            level_end,
        };
        // Original decoded roots only. This State is paired with the stream's
        // single Decoder throughout; generated/staged requests never enter here.
        let raw_imax_rebuild = self.raw_imax_rebuild;
        let mut producer_key = None;
        let root_work_before = budget.snapshot().work_charged;
        let witness = |work: &mut Working<'_>, bound_naturals| {
            if raw_imax_rebuild {
                return Ok(super::kernel::Witness::Inconclusive);
            }
            super::kernel::different_theorem(
                self.environment,
                request,
                &scope(),
                work.names,
                work.expressions,
                work.levels,
                work.budget,
                bound_naturals,
                work.session.lane,
            )
            .map_err(Stop::Normalization)
        };
        let allow_open = |levels: &crate::syntax::levels::Levels| {
            matches!(request.kind, Kind::Theorem | Kind::Definition)
                && !raw_imax_rebuild
                && matches!(
                    levels.profile(),
                    crate::check::rules::RuleProfile::LeanExport320
                )
        };
        let open_witness = |work: &mut Working<'_>| {
            let result = super::kernel::different_open_proposition(
                self.environment,
                request,
                &scope(),
                work.names,
                work.expressions,
                work.levels,
                work.budget,
                work.session.lane,
            )
            .map_err(Stop::Normalization)?;
            if result == super::kernel::Witness::RenovationDifferent {
                return Err(Stop::Judgment(Negative::RenovationConcreteMismatch));
            }
            Ok(())
        };
        let retry_open = std::cell::Cell::new(None);
        let ordinary = |work: &mut Working<'_>| {
            #[cfg(feature = "introspection")]
            let mut captured_roots = (request.ty, request.value);
            #[cfg(feature = "introspection")]
            let mut compared = None;
            let result = (|| {
                let (value, ty) = if request.kind == Kind::Theorem {
                    let (value, ty) =
                        work.copy_theorem(request.value.ok_or(Stop::Unsupported)?, request.ty)?;
                    #[cfg(feature = "introspection")]
                    {
                        captured_roots = (ty, Some(value));
                    }
                    // Only the copied roots need another scope check.
                    work.check_root_scope(request.parameters, &[ty, value])?;
                    (Some(value), ty)
                } else {
                    (request.value, request.ty)
                };
                let sensitive_theorem = raw_imax_rebuild && request.kind == Kind::Theorem;
                let original_path = if sensitive_theorem {
                    work.check_type(
                        request.ty,
                        false,
                        ReductionPath::start(),
                        scope(),
                        self.environment,
                    )?
                } else {
                    ReductionPath::start()
                };
                let mut checked_body = None;
                if sensitive_theorem
                    && let Some(head) = copied_proposition::constant_application(
                        work,
                        ty,
                        scope(),
                        self.environment,
                    )?
                {
                    let checked = work.infer_at(
                        value.ok_or(Stop::Unsupported)?,
                        ReductionPath::start(),
                        scope(),
                        self.environment,
                    )?;
                    // Each independent judgment has enforced its own path limit.
                    // Raw reflexivity adds no reduction step to their maximum.
                    if checked.ty == ty || schema_match::nested_key(work, checked.ty, ty)? {
                        return Ok(());
                    }
                    if copied_proposition::sort_against_rigid_proposition(
                        work,
                        checked.ty,
                        head,
                        original_path,
                        checked.path,
                        scope(),
                        self.environment,
                    )? {
                        return Err(Stop::Judgment(Negative::TypeMismatch));
                    }
                    checked_body = Some(checked);
                }
                let type_path = work
                    .check_type(
                        ty,
                        request.kind == Kind::Theorem,
                        ReductionPath::start(),
                        scope(),
                        self.environment,
                    )
                    .map_err(|stop| {
                        if sensitive_theorem {
                            stop.copied_proposition_failure()
                        } else {
                            stop
                        }
                    })?
                    .maximum(original_path);
                if let Some(value) = value {
                    let body_type = match checked_body {
                        Some(checked) => checked,
                        None => {
                            work.infer_at(value, ReductionPath::start(), scope(), self.environment)?
                        }
                    };
                    let incoming = type_path.maximum(body_type.path);
                    #[cfg(feature = "introspection")]
                    {
                        compared = Some(crate::report::failure_snapshot::Mismatch {
                            expected: ty,
                            actual: body_type.ty,
                        });
                    }
                    if matches!(
                        work.levels.profile(),
                        crate::check::rules::RuleProfile::LeanExport320
                    ) {
                        use crate::syntax::expressions::ExprKind;
                        let actual = work.expressions.get(body_type.ty, work.budget)?;
                        let expected = work.expressions.get(ty, work.budget)?;
                        if let (ExprKind::Sort(a), ExprKind::Sort(b)) = (
                            actual.kind(work.expressions, work.levels, work.budget)?,
                            expected.kind(work.expressions, work.levels, work.budget)?,
                        ) {
                            let comparison =
                                work.levels.with_helpers(work.names, work.budget, |h| {
                                    h.compare_universes(a, b)
                                })?;
                            return if comparison == crate::syntax::levels::UniverseComparison::Equal
                            {
                                Ok(())
                            } else {
                                Err(Stop::Judgment(Negative::RenovationSortMismatch))
                            };
                        }
                    }
                    work.compare_checked_types(
                        body_type.ty,
                        ty,
                        incoming,
                        scope(),
                        self.environment,
                    )?;
                }
                Ok(())
            })();
            #[cfg(feature = "introspection")]
            if let Err(error) = result {
                capture_ordinary(
                    work,
                    request,
                    error,
                    captured_roots.0,
                    captured_roots.1,
                    compared,
                );
            }
            result
        };
        let mut retry = None;
        let mut positive = |work: &mut Working<'_>, scoped, repair| {
            super::kernel::check(
                self.environment,
                scoped,
                repair,
                &scope(),
                work.names,
                work.expressions,
                work.levels,
                work.budget,
                Some(&mut *self.retention),
                work.session.lane,
            )
            .map_err(Stop::Normalization)
        };
        let check = |work: &mut Working<'_>, trial: Option<&mut bool>| {
            let result = (|| {
                let Some(deferred) = trial else {
                    // This is a new session. Only the scope check of the
                    // immutable original roots crosses the rollback. A repair
                    // skips the graph and has no second speculation window.
                    if let Some(scoped) = retry.take()
                        && positive(work, scoped, true)? == Attempt::Checked
                    {
                        return Ok(());
                    }
                    // A previous inconclusive comparison can still ask for
                    // a negative witness. It cannot cancel a pending check.
                    if let Some(prior) = retry_open.get() {
                        open_witness(work)?;
                        return Err(prior);
                    }
                    match witness(work, false)? {
                        super::kernel::Witness::Different => {
                            return Err(Stop::Judgment(Negative::TypeMismatch));
                        }
                        super::kernel::Witness::RenovationDifferent => {
                            return Err(Stop::Judgment(Negative::RenovationConcreteMismatch));
                        }
                        super::kernel::Witness::Deferred | super::kernel::Witness::Inconclusive => {
                        }
                    }
                    return ordinary(work);
                };
                // The decoded roots themselves, before any route
                // copies or evaluates them.
                let kernel_scope = scope();
                let eligible = !raw_imax_rebuild && super::kernel::eligible(request, &kernel_scope);
                let theorem_judgments::Obligation::Check(scoped, key) =
                    self.theorem_judgments.obligation(
                        request,
                        axiom_policy.filter(|_| eligible),
                        self.environment,
                        work,
                        self.scope_summary.as_mut().filter(|_| {
                            pending.is_some() || expression_end >= SERIAL_SCOPE_MIN_EXPRESSIONS
                        }),
                    )?
                else {
                    // Reusing the typing premise still requires session cleanup,
                    // certificate preparation and publication of this declaration.
                    return Ok(());
                };
                producer_key = key;
                if eligible {
                    if let Some(jobs) = pending.as_deref_mut()
                        && matches!(request.kind, Kind::Theorem | Kind::Definition)
                        && request.safety == Safety::Safe
                        && request.all == [request.name]
                        && request.value.is_some()
                    {
                        jobs.submit(self.environment, work, expression_end, ordinal, scoped)
                            .map_err(Stop::Resource)?;
                        producer_key = None;
                        return Ok(());
                    }
                    // The worker already attempted a private repair's positive
                    // judgment. Keep the negative witness available even when
                    // deferring a cold positive retry until the probe yields.
                    if axiom_policy.is_none() && super::kernel::witness_probe_fits(work.budget) {
                        retry = Some(scoped);
                    } else {
                        match positive(work, scoped, axiom_policy.is_none())? {
                            Attempt::Checked => return Ok(()),
                            Attempt::NotProposition => {
                                return Err(Stop::Judgment(Negative::ExpectedProposition));
                            }
                            Attempt::Yield => retry = Some(scoped),
                            Attempt::Miss => {}
                        }
                    }
                }
                match witness(work, super::kernel::witness_probe_fits(work.budget))? {
                    super::kernel::Witness::Different => {
                        return Err(Stop::Judgment(Negative::TypeMismatch));
                    }
                    super::kernel::Witness::RenovationDifferent => {
                        return Err(Stop::Judgment(Negative::RenovationConcreteMismatch));
                    }
                    super::kernel::Witness::Deferred => *deferred = true,
                    super::kernel::Witness::Inconclusive => *deferred = retry.is_some(),
                }
                if *deferred {
                    work.begin_witness_probe();
                }
                let result = ordinary(work);
                if let Err(stop) = result
                    && stop != Stop::ProbeYield
                    && stop.semantically_inconclusive()
                    && allow_open(work.levels)
                {
                    retry_open.set(Some(stop));
                    *deferred = true;
                }
                result
            })();
            #[cfg(feature = "introspection")]
            if let Err(stop) = result {
                capture_ordinary(work, request, stop, request.ty, request.value, None);
            }
            result
        };
        let formation_negative = decoder
            .declaration_with_deferred_witness(budget, check)
            .map_err(|error| error.failure_report())?;
        // A captured negative is usable only after all session cleanup succeeds.
        // It never installs this declaration or enables further semantic checking.
        if let Some(negative) = formation_negative {
            if negative == Negative::TypeMismatch
                && matches!(
                    decoder.syntax().1.profile(),
                    crate::check::rules::RuleProfile::LeanExport320
                )
            {
                let contradiction = decoder
                    .declaration_session(budget, |work| {
                        if original_type_contradiction(work, request, self.environment)? {
                            return Err(Stop::Judgment(Negative::RenovationRigidTypeMismatch));
                        }
                        Ok(())
                    })
                    .map_err(|error| error.failure_report())?;
                if contradiction == Some(Negative::RenovationRigidTypeMismatch) {
                    return Ok(Some(Admission::RenovationMismatch));
                }
            }
            if negative == Negative::TypeMismatch && allow_open(decoder.syntax().1) {
                let witness = decoder
                    .declaration_session(budget, open_witness)
                    .map_err(|error| error.failure_report())?;
                if witness == Some(Negative::RenovationConcreteMismatch) {
                    return Ok(Some(Admission::RenovationMismatch));
                }
            }
            return match negative {
                Negative::RenovationInductiveMismatch => {
                    Err(ResourceError::Invariant.failure_report())
                }
                Negative::RenovationSortMismatch
                | Negative::RenovationRigidTypeMismatch
                | Negative::RenovationConcreteMismatch
                | Negative::RenovationProjectionForbidden
                | Negative::RenovationProjectionFamily
                | Negative::RenovationProjectionField
                | Negative::RenovationLiteralCarrier
                | Negative::RenovationRigidNonSort => Ok(Some(Admission::RenovationMismatch)),
                Negative::ExpectedProposition
                | Negative::DuplicateUniverseParameter
                | Negative::UnknownUniverseParameter
                | Negative::OpenDeclaration
                | Negative::MissingConstant
                | Negative::UnsafeReference
                | Negative::UniverseArity => Ok(Some(Admission::TypeMismatch)),
                Negative::ExpectedSort
                | Negative::ExpectedPi
                | Negative::InvalidProjection
                | Negative::TypeMismatch => {
                    Admission::profile_dependent_mismatch(decoder).map(Some)
                }
            };
        }
        let root_work = budget
            .snapshot()
            .work_charged
            .saturating_sub(root_work_before);
        self.theorem_judgments
            .prepare(producer_key, root_work, self.environment, budget)
            .map_err(ResourceError::failure_report)?;
        Ok(None)
    }
}

impl State {
    pub(crate) fn new(budget: &mut Budget) -> Result<Self, ResourceError> {
        budget.charge_work(1)?; // prepay flat final owner retirement
        Ok(Self {
            scope_summary: None,
            raw_walk: Default::default(),
            environment: Environment::default(),
            retention: super::kernel::Retention::default(),
            theorem_judgments: theorem_judgments::RootJudgments::default(),
            axioms: Axioms::default(),
            checked: 0,
            failure: None,
        })
    }
    // The stream already admitted this exact safe singleton provisionally,
    // including policy, freshness and all certificate preparation. Verify the
    // remaining judgment at its original frontier. Publishing it a second
    // time would require a private copy of the entire preceding environment.
    pub(super) fn verify_original_declaration(
        env: &Environment,
        req: &Request<'_>,
        raw_imax_rebuild: bool,
        ordinal: u64,
        decoder: &mut Decoder,
        budget: &mut Budget,
    ) -> Result<Option<Admission>, FailureReport> {
        if !matches!(req.kind, Kind::Theorem | Kind::Definition)
            || req.safety != Safety::Safe
            || req.value.is_none()
            || req.all != [req.name]
        {
            return Err(ResourceError::Invariant.failure_report());
        }
        let mut state = Self::new(budget).map_err(ResourceError::failure_report)?;
        #[cfg(feature = "introspection")]
        let _span = super::kernel::repair_span(ordinal, req.name, decoder.syntax().0);
        budget.begin_declaration(ordinal, req.name, decoder.syntax().0);
        let result = Ordinary {
            raw_imax_rebuild,
            environment: env,
            retention: &mut state.retention,
            theorem_judgments: &mut state.theorem_judgments,
            scope_summary: &mut state.scope_summary,
        }
        .check(req, ordinal, decoder, budget, None, None);
        state.theorem_judgments.finish(matches!(result, Ok(None)));
        budget.switch_bucket(crate::resource::Bucket::Input);
        state
            .retire(budget)
            .map_err(ResourceError::failure_report)?;
        result
    }
    pub(super) fn check_with_axiom_policy(
        &mut self,
        request: &Request<'_>,
        ordinal: u64,
        decoder: &mut Decoder,
        budget: &mut Budget,
        axiom_policy: crate::AxiomPolicy,
        pending: Option<&mut super::frozen::Pending>,
    ) -> Result<Admission, FailureReport> {
        if let Some(failure) = self.failure {
            return Err(failure);
        }
        self.failure = Some(ResourceError::Invariant.failure_report());
        budget.begin_declaration(ordinal, request.name, decoder.syntax().0);
        #[cfg(feature = "introspection")]
        let expected_ordinal = self.checked.checked_add(1);
        let mut result = self.check_inner(request, ordinal, decoder, budget, axiom_policy, pending);
        if matches!(result, Ok(Admission::Installed)) {
            // All fallible checks, session rollback, publication and checked-count
            // updates completed. This phase flip cannot allocate or fail.
            if self.retention.take_checked_judgment() {
                // check_inner installed this singleton and committed its checked count.
                let entry = self
                    .environment
                    .entries
                    .owned()
                    .expect("decoder owns entries")
                    .last_mut()
                    .expect("installed declaration");
                debug_assert_eq!(entry.name, request.name);
                entry.marks |= super::CHECKED_ORIGINAL_JUDGMENT;
            }
            self.retention.publish();
        } else if let Err(cleanup) = self.retention.retire(budget) {
            let cleanup = cleanup.failure_report();
            result = match result {
                Err(operation)
                    if operation.outcome == FailureOutcome::InternalError
                        || cleanup.outcome != FailureOutcome::InternalError =>
                {
                    Err(operation)
                }
                _ => Err(cleanup),
            };
        }
        self.theorem_judgments
            .finish(matches!(result, Ok(Admission::Installed)));
        #[cfg(feature = "introspection")]
        capture_ordinary_result(&result, request, ordinal, expected_ordinal, decoder, budget);
        budget.switch_bucket(crate::resource::Bucket::Input);
        self.failure = match result {
            Ok(Admission::Duplicate | Admission::TypeMismatch | Admission::RenovationMismatch) => {
                Some(ResourceError::Invariant.failure_report())
            }
            _ => result.as_ref().err().copied(),
        };
        result
    }
    /// A reader introduced after a literal escaped in a definition could
    /// otherwise reduce without ever forcing its argument. Recheck the current
    /// committed prefix before any new judgment, including theorem reuse.
    fn guard_byte_readers(
        &self,
        decoder: &Decoder,
        budget: &mut Budget,
    ) -> Result<(), FailureReport> {
        if decoder.syntax().2.has_byte_literal()
            && self
                .environment
                .byte_symbols(self.environment.len(), None, decoder.syntax().0, budget)
                .map_err(ResourceError::failure_report)?
                .is_none()
        {
            return Err(unsupported());
        }
        Ok(())
    }

    fn check_inner(
        &mut self,
        request: &Request<'_>,
        ordinal: u64,
        decoder: &mut Decoder,
        budget: &mut Budget,
        axiom_policy: crate::AxiomPolicy,
        pending: Option<&mut super::frozen::Pending>,
    ) -> Result<Admission, FailureReport> {
        self.guard_byte_readers(decoder, budget)?;
        budget
            .charge_work(1)
            .map_err(ResourceError::failure_report)?;
        let next = self
            .checked
            .checked_add(1)
            .ok_or_else(|| ResourceError::Counter.failure_report())?;
        if ordinal != next {
            return Err(ResourceError::Invariant.failure_report());
        }
        if (request.kind == Kind::Axiom) != request.value.is_none() {
            return Err(unsupported());
        }
        let names = decoder.syntax().0;
        // Policy permits an attempt only. Checkedness still comes from all
        // ordinary validation below; no policy state is installed or cached.
        if axiom_policy == crate::AxiomPolicy::ExcludeNativeMarked
            && request
                .axiom_marker(names, budget)
                .map_err(ResourceError::failure_report)?
                == Marker::Excluded
        {
            return Err(FailureReport {
                outcome: FailureOutcome::Decline,
                code: "support.policy",
            });
        }
        if self
            .environment
            .lookup(request.name, self.environment.len(), names, budget)
            .map_err(ResourceError::failure_report)?
            .is_some()
        {
            // Exact lookup found an earlier validated declaration. This is the
            // Freshness negative, not a failed typing/conversion route.
            // The owner remains poisoned; only retirement and reporting may follow.
            return Ok(Admission::Duplicate);
        }
        if request.kind == Kind::Definition && request.safety == Safety::Unsafe {
            return self.check_unsafe_candidate(request, next, decoder, budget);
        }
        // The same decision governs checking and publication, including
        // declarations provisionally installed for the proof workers.
        let (_, levels, expressions) = decoder.syntax();
        let raw_imax_rebuild = self
            .raw_walk
            .reaches(
                &self.environment,
                self.environment.len(),
                &[request.ty, request.value.unwrap_or(request.ty)],
                names,
                expressions,
                levels,
                budget,
            )
            .map_err(ResourceError::failure_report)?;
        let judgment = Ordinary {
            raw_imax_rebuild,
            environment: &self.environment,
            retention: &mut self.retention,
            theorem_judgments: &mut self.theorem_judgments,
            scope_summary: &mut self.scope_summary,
        };
        let result = judgment.check(
            request,
            ordinal,
            decoder,
            budget,
            Some(axiom_policy),
            pending,
        )?;
        if let Some(negative) = result {
            return Ok(negative);
        }
        // Original fields only. All generated syntax/locals/cache retirement
        // succeeded before publication; no fallible check follows insertion.
        let (names, levels, expressions) = decoder.syntax();
        let certificate =
            Environment::prepare_annotation(request, names, levels, expressions, budget)
                .map_err(ResourceError::failure_report)?;
        let predicates = self
            .environment
            .prepare_predicate_definition(request, names, levels, expressions, budget)
            .map_err(ResourceError::failure_report)?;
        let string = self
            .environment
            .prepare_string_definition(
                self.environment.string,
                request,
                names,
                levels,
                expressions,
                budget,
            )
            .map_err(ResourceError::failure_report)?;
        let native_natural = self
            .environment
            .prepare_native_natural_definition(
                self.environment.native_natural,
                &string,
                request,
                names,
                levels,
                expressions,
                budget,
            )
            .map_err(ResourceError::failure_report)?;
        let finite = self
            .environment
            .prepare_finite_definition(
                self.environment.finite,
                request,
                names,
                levels,
                expressions,
                budget,
            )
            .map_err(ResourceError::failure_report)?;
        let pending = if request.kind == Kind::Axiom {
            budget.switch_bucket(crate::resource::Bucket::Report);
            let pending = self.axioms.prepare(ordinal, request.name, names, budget);
            budget.switch_bucket(crate::resource::Bucket::Declaration);
            Some(pending.map_err(ResourceError::failure_report)?)
        } else {
            None
        };
        self.environment
            .publish_validated(request, names, budget)
            .map_err(ResourceError::failure_report)?;
        if raw_imax_rebuild {
            // publish_validated just appended this singleton. No further
            // operation that can decline is permitted before commit.
            let entry = self
                .environment
                .entries
                .owned()
                .expect("decoder owns entries")
                .last_mut()
                .expect("installed declaration");
            debug_assert_eq!(entry.name, request.name);
            entry.marks |= super::RAW_UNIVERSE;
        }
        self.environment.commit_annotation(certificate);
        self.environment.commit_predicates(predicates);
        self.environment.native_natural = native_natural;
        self.environment.string = string;
        self.environment.finite = finite;
        if let Some(pending) = pending {
            pending.commit();
        }
        self.checked = next;
        budget.checked_declarations(next);
        budget.observe(Event::DeclarationsInstalled, 1);
        Ok(Admission::Installed)
    }
    /// Usable prefix only: this is not evidence of clean EOF or whole-file
    /// acceptance. An interrupted owner cannot expose a success-shaped summary.
    pub(crate) fn prefix(&self) -> Result<(u64, &[u8]), FailureReport> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        Ok((self.checked, self.axioms.encoded()))
    }
    // Stream completion calls this on EOF and early justified rejection; the
    // later State retirement is idempotent. No semantic cache enters Complete.
    pub(super) fn retire_retention(&mut self, budget: &mut Budget) -> Result<(), ResourceError> {
        let retained = self.retention.retire(budget);
        let judgments = self.theorem_judgments.retire(budget);
        let summary = self
            .scope_summary
            .take()
            .map_or(Ok(()), |s| s.retire(budget));
        super::kernel::select_cleanup([retained, judgments, summary, self.raw_walk.retire(budget)])
    }
    pub(crate) fn retire(self, budget: &mut Budget) -> Result<(), ResourceError> {
        let Self {
            mut raw_walk,
            environment,
            mut retention,
            scope_summary,
            theorem_judgments: mut judgments,
            axioms,
            ..
        } = self;
        let summary_release = scope_summary.map_or(Ok(()), |s| s.retire(budget));
        let retained_release = retention.retire(budget);
        let judgment_release = judgments.retire(budget);
        let env_release = environment.retire(budget);
        let axiom_release = axioms.retire(budget);
        super::kernel::select_cleanup([
            retained_release,
            judgment_release,
            summary_release,
            raw_walk.retire(budget),
            env_release,
            axiom_release,
        ])
    }
}
