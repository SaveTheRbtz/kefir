//! Complete original group alternatives only. Internal dependencies are allowed
//! while matching, but no member bit is retained until every member matches the
//! same pin. Returned evidence is inert until the validator atomically publishes.
use super::super::certification::members;
use super::*;
use crate::decode::primitive_decode::inductives::Request as Group;

static REFERENT_BY_NAME: [u16; manifest::NAMES.len()] =
    certification::inverse_referents(&manifest::REFERENT_NAMES);

impl Environment<'_> {
    /// The caller has completed ordinary original group validation and all
    /// session cleanup. This copy is not committed authority. Auxiliary stages
    /// cannot call this endpoint; its original signatures must still be live.
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn prepare_string_group(
        &self,
        previous: Certificate,
        request: &Group<'_>,
        n: &Names,
        l: &Levels,
        e: &Expressions,
        b: &mut Budget,
    ) -> Result<Certificate, ResourceError> {
        self.require_public_stage()?;
        let previous = self.prepare_string_interface_group(previous, request, n, l, e, b)?;
        if previous.frontier != 0 {
            return Ok(previous);
        }
        let Some(first) = request.types.first() else {
            return Err(ResourceError::Invariant);
        };
        let Some(first_ref) = profile_candidate(first.name, n, l, b)? else {
            return Ok(previous);
        };
        let first_name = manifest::REFERENT_NAMES[first_ref];
        let (phase, after) = certification::checked_group(self, request)?;
        let mut next = previous;
        b.charge_work(manifest::GROUPS.len() as u64 + 1)?;
        for (group_index, &group) in manifest::GROUPS.iter().enumerate() {
            let Some(expected_names) = MANIFEST.group_names(group, first_name, request, n, b)?
            else {
                continue;
            };
            let group_id = u32::try_from(group_index + 1).map_err(|_| ResourceError::Counter)?;
            let mut internal = [0u32; manifest::MASK_WORDS];
            for expected in expected_names.clone() {
                let referent = certification::expected_referent(&REFERENT_BY_NAME, expected)?;
                let bit = 1 << (referent % 32);
                if internal[referent / 32] & bit != 0 {
                    return Err(ResourceError::Invariant);
                }
                internal[referent / 32] |= bit;
            }
            for pin in 0..PIN_COUNT {
                if pin == BYTE_PIN
                    && !matches!(l.profile(), crate::check::rules::RuleProfile::LeanExport320)
                {
                    continue;
                }
                // Discard even the revision selection on an incomplete group.
                let mut pending_word = next.masks[pin][BYTE_WORD];
                let matcher = if pin == BYTE_PIN {
                    &BYTE_MANIFEST
                } else {
                    &MANIFEST
                };
                let mut complete = true;
                for (member, expected) in members(request).zip(expected_names.clone()) {
                    let referent = certification::expected_referent(&REFERENT_BY_NAME, expected)?;
                    let expected_name = manifest::REFERENT_NAMES[referent];
                    let mut matched = false;
                    b.charge_work(declaration_count(l) + manifest::MASK_WORDS as u64)?;
                    for alternative in REFERENT_ALTERNATIVES[referent] {
                        if alternative == 0 {
                            continue;
                        }
                        let index = (alternative - 1) as usize;
                        let row = manifest::DECLARATIONS
                            .get(index)
                            .ok_or(ResourceError::Invariant)?;
                        if renovation::pins(l.profile(), referent) & (1 << pin) == 0
                            || row[0] != expected_name
                            || row[1] != member.kind()
                            || row[11] != group_id
                            || manifest::ALTERNATIVE_PIN_MASKS[index] & (1 << pin) == 0
                            || !previous.dependencies(pin, row[10], &internal)?
                        {
                            continue;
                        }
                        if member.matches(matcher, row, request, n, l, e, b)?
                            && (pin != BYTE_PIN || select_byte_revision(&mut pending_word, index))
                        {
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
                next.masks[pin][BYTE_WORD] = pending_word;
                for (member, expected) in members(request).zip(expected_names.clone()) {
                    let referent = certification::expected_referent(&REFERENT_BY_NAME, expected)?;
                    next.insert(pin, referent, member.slot(self, phase, n, b)?)?;
                }
            }
        }
        next.finish(after)?;
        Ok(next)
    }
}
