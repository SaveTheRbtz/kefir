//! Fixed pre-input report storage and single-attempt output; no public run owner.
use crate::resource::{Budget, Event, ResourceError, profile};

pub(crate) struct Emergency {
    bytes: Vec<u8>,
    attempted: bool,
}
/// Called on bootstrap failure before any output. Only a complete write
/// returns an exit code. A partial write consumes the attempt too.
pub(crate) fn attempt(
    emergency: Option<&mut Emergency>,
    envelope: &crate::report::failure_envelope::Envelope<'_>,
    output: &mut impl std::io::Write,
) -> Option<u8> {
    let emergency = emergency?;
    if std::mem::replace(&mut emergency.attempted, true) {
        return None;
    }
    let prepared = envelope
        .prepare(
            crate::report::failure_envelope::Terminal::new(),
            &mut emergency.bytes,
        )
        .ok()?;
    prepared.publish(output).ok()
}
pub(crate) struct Storage {
    ordinary: Vec<u8>,
    emergency: Emergency,
}
pub(crate) struct Failure {
    pub cause: ResourceError,
    pub emergency: Option<Emergency>,
}
impl Storage {
    /// Originating budget/identity and fresh output stream are caller premises.
    /// The shared attempt is consumed before any encoding or external callback.
    pub(crate) fn publish_acceptance(
        &mut self,
        complete: crate::check::environment::validation::stream::Complete,
        identities: crate::report::failure_envelope::Identities,
        detail: crate::report::failure_envelope::Detail,
        budget: &mut Budget,
        output: &mut impl std::io::Write,
    ) -> Option<u8> {
        use crate::report::failure_envelope::{Envelope, Frozen, Terminal, acceptance};
        use crate::resource::failure::{FailureOutcome, FailureReport};
        if std::mem::replace(&mut self.emergency.attempted, true) {
            // Retirement is mandatory even when no report can be written.
            complete.retire(budget).ok()?;
            return None;
        }
        let snapshot = budget.snapshot();
        let frozen = Frozen {
            checked_declarations: complete.checked(),
            input_bytes: complete.input_bytes(),
            records: complete.records(),
            work_charged: snapshot.work_charged,
            peak_live_capacity_bytes: snapshot.peak_live_capacity_bytes,
        };
        match acceptance::prepare(
            complete,
            identities,
            detail,
            Terminal::new(),
            &mut self.ordinary,
            budget,
        ) {
            Ok(prepared) => prepared.publish(output).ok(),
            Err(error) => {
                let mut failure = FailureReport {
                    outcome: FailureOutcome::InternalError,
                    code: "internal.output",
                };
                if let Some(retirement) = error.retirement {
                    let report = retirement.failure_report();
                    if error.encoding.is_none() || report.outcome == FailureOutcome::InternalError {
                        failure = report;
                    }
                }
                // No ordinary bytes escaped. The held attempt authorizes this
                // one emergency encoding, without recursively entering an owner.
                let fallback = Envelope {
                    failure,
                    identities,
                    frozen,
                    detail,
                    declaration_kind: None,
                    location: None,
                };
                let prepared = fallback
                    .prepare(Terminal::new(), &mut self.emergency.bytes)
                    .ok()?;
                prepared.publish(output).ok()
            }
        }
    }
    /// Call once before input, against the session's semantic ledger. A failure
    /// terminates bootstrap; even a retained emergency buffer cannot admit input.
    /// Both allocations are fixed and fully initialized, with no later growth.
    pub(crate) fn bootstrap(budget: &mut Budget) -> Result<Self, Failure> {
        let emergency = Emergency {
            bytes: allocate(profile::EMERGENCY_BYTES, budget).map_err(|cause| Failure {
                cause,
                emergency: None,
            })?,
            attempted: false,
        };
        match allocate(profile::REPORT_BYTES, budget) {
            Ok(ordinary) => Ok(Self {
                ordinary,
                emergency,
            }),
            Err(cause) => Err(Failure {
                cause,
                emergency: Some(emergency),
            }),
        }
    }
    /// Terminal owner for an already selected failure, never accept/reject.
    /// No previous output may exist. The shared attempt flag covers both paths,
    /// including a panic: neither this method nor direct emergency reporting can
    /// subsequently publish another report from this storage.
    pub(crate) fn publish_failure(
        &mut self,
        envelope: &crate::report::failure_envelope::Envelope<'_>,
        budget: &mut Budget,
        output: &mut impl std::io::Write,
    ) -> Option<crate::resource::failure::FailureOutcome> {
        use crate::report::failure_envelope::{Envelope, Error, Terminal};
        use crate::resource::failure::{FailureOutcome, FailureReport};
        if std::mem::replace(&mut self.emergency.attempted, true) {
            return None;
        }
        // An ordinary decline with requested detail first attempts
        // complete retained rows in the ordinary buffer. Any mandatory encoding
        // failure or row unavailability falls through below; rows never reach
        // the emergency envelope and never change the decline.
        #[cfg(feature = "introspection")]
        if matches!(envelope.failure.outcome, FailureOutcome::Decline)
            && matches!(
                envelope.detail,
                crate::report::failure_envelope::Detail::Unavailable
            )
            && let Ok(prepared) =
                envelope.prepare_decline(Terminal::new(), &mut self.ordinary, budget)
        {
            return prepared
                .publish(output)
                .map(|_| FailureOutcome::Decline)
                .ok();
        }
        #[cfg(not(feature = "introspection"))]
        let _ = budget;
        match envelope.prepare(Terminal::new(), &mut self.ordinary) {
            Ok(prepared) => prepared
                .publish(output)
                .map(|_| envelope.failure.outcome)
                .ok(),
            Err(Error::InvalidEnvelope | Error::Output) => {
                // No bytes escaped: only the completed emergency envelope may
                // now be published. It cannot inherit invalid optional fields.
                // The enclosing consumed flag authorizes exactly this fallback;
                // do not recursively call attempt or reset that flag.
                let fallback = Envelope {
                    failure: FailureReport {
                        outcome: FailureOutcome::InternalError,
                        code: "internal.output",
                    },
                    identities: envelope.identities,
                    frozen: envelope.frozen,
                    detail: envelope.detail,
                    declaration_kind: None,
                    location: None,
                };
                let prepared = fallback
                    .prepare(Terminal::new(), &mut self.emergency.bytes)
                    .ok()?;
                prepared
                    .publish(output)
                    .map(|_| FailureOutcome::InternalError)
                    .ok()
            }
        }
    }
}
fn allocate(bytes: u64, budget: &mut Budget) -> Result<Vec<u8>, ResourceError> {
    // Fixed profile lengths fit usize on supported targets. Do not truncate if
    // a future target cannot represent them. Charge the whole zero-fill span.
    let len = usize::try_from(bytes).map_err(|_| ResourceError::Counter)?;
    budget.charge_work(bytes.checked_add(1).ok_or(ResourceError::Counter)?)?;
    budget.reserve(bytes)?;
    let mut result = Vec::new();
    if result.try_reserve_exact(len).is_err() {
        budget.release(bytes)?;
        return Err(ResourceError::Allocation);
    }
    // Both fixed bootstrap buffers are nonempty semantic allocations. The
    // event follows allocator success, never budget denial or allocation failure.
    budget.observe(Event::Allocations, 1);
    // Capacity equality ensures the charged layout covers the entire buffer
    // and that resize cannot allocate. An unusual allocator
    // exposing excess capacity cannot continue under an understated ledger.
    if result.capacity() != len {
        drop(result);
        budget.release(bytes)?;
        return Err(ResourceError::Invariant);
    }
    result.resize(len, 0);
    Ok(result)
}
