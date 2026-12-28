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
    /// Construction invariant: string is self.string or the successful pending
    /// String preparation for exactly this group in this same Environment.
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn prepare_native_natural_group(
        &self,
        previous: Certificate,
        string: &super::super::string::Certificate,
        request: &Group<'_>,
        n: &Names,
        l: &Levels,
        e: &Expressions,
        b: &mut Budget,
    ) -> Result<Certificate, ResourceError> {
        self.require_public_stage()?;
        if previous.complete() {
            return Ok(previous);
        }
        let Some(first) = request.types.first() else {
            return Err(ResourceError::Invariant);
        };
        let Some(first_ref) = MANIFEST.candidate(first.name, n, b, None)? else {
            return Ok(previous);
        };
        let first_name = manifest::REFERENT_NAMES[first_ref];
        let profile = l.profile();
        let profile_pins = pins(profile);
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
            for pin in 0..super::PIN_COUNT {
                if profile_pins & (1 << pin) == 0 {
                    continue;
                }
                let mut complete = true;
                for (member, expected) in members(request).zip(expected_names.clone()) {
                    let referent = certification::expected_referent(&REFERENT_BY_NAME, expected)?;
                    let expected_name = manifest::REFERENT_NAMES[referent];
                    let mut matched = false;
                    // Conservative original full-scan envelope includes this
                    // pin's dependency-mask and inherited-shape query work.
                    b.charge_work(manifest::DECLARATIONS.len() as u64 + 12)?;
                    for alternative in manifest::REFERENT_ALTERNATIVES[referent] {
                        if alternative == 0 {
                            continue;
                        }
                        let index = (alternative - 1) as usize;
                        let row = manifest::DECLARATIONS
                            .get(index)
                            .ok_or(ResourceError::Invariant)?;
                        if row[0] != expected_name
                            || row[1] != member.kind()
                            || row[11] != group_id
                            || manifest::ALTERNATIVE_PIN_MASKS[index] & (1 << pin) == 0
                            || !previous.dependencies(pin, row[10], &internal)?
                        {
                            continue;
                        }
                        let inherited = matches!(profile, RuleProfile::LeanExport310)
                            && inherited_shape(string, index)?;
                        if inherited || member.matches(&MANIFEST, row, request, n, l, e, b)? {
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
