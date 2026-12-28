//! Unsafe ordinary definitions have a private full-body candidate, never a stub.
use super::super::{frozen::ScopedRequest, kernel};
use super::*;

impl State {
    pub(super) fn check_unsafe_candidate(
        &mut self,
        request: &Request<'_>,
        next: u64,
        decoder: &mut Decoder,
        budget: &mut Budget,
    ) -> Result<Admission, FailureReport> {
        let before = self.environment.len();
        let expression_end = decoder.syntax().2.len();
        let level_end = decoder.syntax().1.len();
        let prior = Scope {
            formation: None,
            parameters: request.parameters,
            before,
            mode: Mode::Unsafe,
            expression_end,
            level_end,
        };
        if check_phase(request, prior, &self.environment, decoder, budget)?.is_some() {
            return Admission::profile_dependent_mismatch(decoder);
        }
        let phase = self
            .environment
            .stage_unsafe_candidate(
                request,
                expression_end,
                level_end,
                decoder.syntax().0,
                budget,
            )
            .map_err(ResourceError::failure_report)?;
        // No term, cache or scoped handle crosses the publication boundary.
        // Only the premise that the original type was formed survives.
        let candidate = Scope {
            formation: Some(phase),
            before: phase.before(),
            ..prior
        };
        if check_phase(request, candidate, &self.environment, decoder, budget)?.is_some() {
            return Admission::profile_dependent_mismatch(decoder);
        }
        self.environment
            .prepare_unsafe_commit(phase, budget)
            .map_err(ResourceError::failure_report)?
            .commit();
        // Infallible publication tail; no axiom or annotation certificate exists
        // for an unsafe definition. State.check supplies terminal failure poison.
        self.checked = next;
        budget.checked_declarations(next);
        budget.observe(Event::DeclarationsInstalled, 1);
        Ok(Admission::Installed)
    }
}

fn check_phase(
    request: &Request<'_>,
    scope: Scope<'_>,
    environment: &Environment,
    decoder: &mut Decoder,
    budget: &mut Budget,
) -> Result<Option<Negative>, FailureReport> {
    decoder
        .declaration_session(budget, |work| {
            let result = (|| {
                let scoped = ScopedRequest::check(work, request, None)?;
                match kernel::check(
                    environment,
                    scoped,
                    &scope,
                    work.names,
                    work.expressions,
                    work.levels,
                    work.budget,
                    None,
                    work.session.lane,
                )
                .map_err(Stop::Normalization)?
                {
                    Attempt::Checked => Ok(()),
                    Attempt::Rejected(reason) => Err(Stop::Judgment(reason)),
                    Attempt::Miss => Err(Stop::Unsupported),
                }
            })();
            #[cfg(feature = "introspection")]
            if let Err(error) = result {
                capture_ordinary(work, request, error, request.ty, request.value, None);
            }
            result
        })
        .map_err(|error| error.failure_report())
}
