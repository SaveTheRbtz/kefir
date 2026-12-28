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
const _: [(); 1240
    + size_of::<theorem_judgments::RootJudgments>()
    + size_of::<Option<OriginalScopeSummary>>()] = [(); size_of::<State>()];
pub(super) fn unsupported() -> FailureReport {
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
            | Negative::RenovationProjectionFamily
            | Negative::RenovationProjectionField
            | Negative::RenovationProjectionForbidden,
        )
        | Stop::Inference(_) => &[Rule::Inference],
        Stop::Normalization(HeadError::Unsupported) | Stop::Observation(HeadError::Unsupported) => {
            &[Rule::Inference, Rule::UnsupportedReduction]
        }
        Stop::Normalization(_) | Stop::Observation(_) | Stop::Expression(_) => &[Rule::Inference],
        Stop::Unsupported => &[Rule::Inference],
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
/// Validation has read-only access to its historical declaration prefix.
/// Only the admitting stream can prepare certificates and publish a result.
struct Ordinary<'a> {
    // Set from the original roots at admission, before any body is copied.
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
        let mut producer_key = None;
        let root_work_before = budget.snapshot().work_charged;
        let mut positive = |work: &mut Working<'_>, scoped| {
            super::kernel::check(
                self.environment,
                scoped,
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
        let check = |work: &mut Working<'_>| {
            let result = (|| {
                let kernel_scope = scope();
                let eligible = super::kernel::eligible(request, &kernel_scope);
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
                    match positive(work, scoped)? {
                        Attempt::Checked => return Ok(()),
                        Attempt::Rejected(reason) => return Err(Stop::Judgment(reason)),
                        Attempt::Miss => {}
                    }
                }
                Err(Stop::Unsupported)
            })();
            #[cfg(feature = "introspection")]
            if let Err(stop) = result {
                capture_ordinary(work, request, stop, request.ty, request.value, None);
            }
            result
        };
        let formation_negative = decoder
            .declaration_session(budget, check)
            .map_err(|error| error.failure_report())?;
        // A captured negative is usable only after all session cleanup succeeds.
        // It never installs this declaration or enables further semantic checking.
        if let Some(negative) = formation_negative {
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
                Negative::ExpectedSort | Negative::ExpectedPi | Negative::TypeMismatch => {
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
            // Admission already excluded raw imax rebuilds. Only the
            // original-positive kernel can stage a retained graph. Copied
            // syntax and the private quotient-schema retry never use it.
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
        let judgment = Ordinary {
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
        super::kernel::select_cleanup([retained, judgments, summary])
    }
    pub(crate) fn retire(self, budget: &mut Budget) -> Result<(), ResourceError> {
        let Self {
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
            env_release,
            axiom_release,
        ])
    }
}
