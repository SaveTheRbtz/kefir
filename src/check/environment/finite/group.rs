//! Complete original group alternatives only. Internal dependencies are allowed
//! while matching, but no member bit is retained until every member matches the
//! same pin. Returned evidence is inert until the validator atomically publishes.
use super::super::certification::members;
use super::*;
use crate::decode::primitive_decode::inductives::Request as Group;

impl Environment<'_> {
    /// The caller has completed ordinary original group validation and all
    /// session cleanup. This copy is not committed authority. Auxiliary stages
    /// cannot call this endpoint; its original signatures must still be live.
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn prepare_finite_group(
        &self,
        previous: Certificate,
        request: &Group<'_>,
        n: &Names,
        l: &Levels,
        e: &Expressions,
        b: &mut Budget,
    ) -> Result<Certificate, ResourceError> {
        self.require_public_stage()?;
        if previous.frontier != 0
            || matches!(l.profile(), crate::check::rules::RuleProfile::LeanExport320)
        {
            return Ok(previous);
        }
        let Some(first) = request.types.first() else {
            return Err(ResourceError::Invariant);
        };
        let Some(first_ref) = MANIFEST.candidate(first.name, n, b, None)? else {
            return Ok(previous);
        };
        let first_name = manifest::REFERENT_NAMES[first_ref];
        let (phase, after) = certification::checked_group(self, request)?;
        let mut next = previous;
        b.charge_work(manifest::GROUPS.len() as u64 + 1)?;
        for (group_index, &group) in manifest::GROUPS.iter().enumerate() {
            if MANIFEST
                .group_names(group, first_name, request, n, b)?
                .is_none()
            {
                continue;
            }
            let group_id = u32::try_from(group_index + 1).map_err(|_| ResourceError::Counter)?;
            let mut internal = [0u32; manifest::MASK_WORDS];
            for member in members(request) {
                let referent = MANIFEST
                    .candidate(member.name(), n, b, None)?
                    .ok_or(ResourceError::Invariant)?;
                let bit = 1 << (referent % 32);
                if internal[referent / 32] & bit != 0 {
                    return Err(ResourceError::Invariant);
                }
                internal[referent / 32] |= bit;
            }
            for pin in 0..2 {
                let mut complete = true;
                for member in members(request) {
                    let referent = MANIFEST
                        .candidate(member.name(), n, b, None)?
                        .ok_or(ResourceError::Invariant)?;
                    let expected_name = manifest::REFERENT_NAMES[referent];
                    let mut matched = false;
                    b.charge_work(
                        manifest::DECLARATIONS.len() as u64 + manifest::MASK_WORDS as u64,
                    )?;
                    for (index, row) in manifest::DECLARATIONS.iter().enumerate() {
                        if row[0] != expected_name
                            || row[1] != member.kind()
                            || row[11] != group_id
                            || manifest::ALTERNATIVE_PIN_MASKS[index] & (1 << pin) == 0
                            || !previous.dependencies(pin, row[10], &internal)?
                        {
                            continue;
                        }
                        if member.matches(&MANIFEST, row, request, n, l, e, b)? {
                            matched = true;
                            break;
                        }
                    }
                    if !matched {
                        complete = false;
                        break;
                    }
                }
                if !complete {
                    continue;
                }
                for member in members(request) {
                    let referent = MANIFEST
                        .candidate(member.name(), n, b, None)?
                        .ok_or(ResourceError::Invariant)?;
                    next.insert(pin, referent, member.slot(self, phase, n, b)?)?;
                }
            }
        }
        next.finish(after)?;
        Ok(next)
    }
}
