//! Exact remaining Nat operation certificates. Prepared evidence
//! is inert until successful original installation; pin masks never mix.
use super::certification::{Encoding, Manifest};
use super::*;
use crate::{
    check::rules::RuleProfile,
    syntax::{expressions::Expressions, levels::Levels},
};
mod group;
mod manifest;

static MANIFEST: Manifest = Manifest {
    encoding: Encoding::Natural,
    utf8: &manifest::UTF8_BYTES,
    sequences: &manifest::SEQUENCES,
    words: &manifest::SEQUENCE_WORDS,
    names: &manifest::NAMES,
    referents: &manifest::REFERENT_NAMES,
    levels: &manifest::LEVELS,
    expressions: &manifest::EXPRESSIONS,
};

const PIN_COUNT: usize = manifest::OPERATION_CLOSURES.len();

fn pins(profile: RuleProfile) -> u32 {
    match profile {
        RuleProfile::LeanExport310 => manifest::PINS_310,
        RuleProfile::LeanExport320 => manifest::PINS_320,
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) struct Certificate {
    masks: [[u32; manifest::MASK_WORDS]; PIN_COUNT],
    slots: [u32; 6],
    frontiers: [u32; 6],
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Certificate>() == 468);
impl Certificate {
    pub(super) fn complete(&self) -> bool {
        self.frontiers.iter().all(|&x| x != 0)
    }
    pub(super) fn any_ready(&self) -> bool {
        self.frontiers.iter().any(|&x| x != 0)
    }
    fn dependencies(
        &self,
        pin: usize,
        mask: u32,
        internal: &[u32; manifest::MASK_WORDS],
    ) -> Result<bool, ResourceError> {
        certification::dependencies(
            &manifest::DEPENDENCY_MASKS,
            mask,
            &self.masks[pin],
            internal,
        )
    }
    fn insert(&mut self, pin: usize, referent: usize, slot: u32) -> Result<(), ResourceError> {
        if pin >= PIN_COUNT || referent >= manifest::REFERENTS || slot == 0 {
            return Err(ResourceError::Invariant);
        }
        self.masks[pin][referent / 32] |= 1 << (referent % 32);
        if let Some(index) = manifest::ROOTS.iter().position(|&r| r == referent) {
            if self.slots[index] != 0 && self.slots[index] != slot {
                return Err(ResourceError::Invariant);
            }
            self.slots[index] = slot;
        }
        Ok(())
    }
    fn finish(&mut self, after: u32) -> Result<(), ResourceError> {
        if after == 0 {
            return Err(ResourceError::Invariant);
        }
        for i in 0..6 {
            if self.frontiers[i] != 0 {
                continue;
            }
            if (0..PIN_COUNT).any(|pin| {
                self.masks[pin]
                    .iter()
                    .zip(manifest::OPERATION_CLOSURES[pin][i])
                    .all(|(&present, required)| present & required == required)
            }) {
                if self.slots[i] == 0 || self.slots[i] > after {
                    return Err(ResourceError::Invariant);
                }
                self.frontiers[i] = after;
            }
        }
        Ok(())
    }
    pub(super) fn operation(
        &self,
        encoded: u32,
        before: usize,
        committed: u32,
    ) -> Result<Option<crate::check::natural::Operation>, ResourceError> {
        use crate::check::natural::Operation::*;
        let Some(i) = self.slots.iter().position(|&s| s == encoded) else {
            return Ok(None);
        };
        let frontier = self.frontiers[i];
        if frontier == 0 {
            return Ok(None);
        }
        if frontier > committed || encoded == 0 || encoded > frontier {
            return Err(ResourceError::Invariant);
        }
        if before < frontier as usize {
            return Ok(None);
        }
        Ok(Some([Gcd, Land, Lor, Xor, ShiftLeft, ShiftRight][i]))
    }
}
fn inherited_shape(
    string: &super::string::Certificate,
    alternative: usize,
) -> Result<bool, ResourceError> {
    let witnesses = manifest::STRING_WITNESSES
        .get(alternative)
        .ok_or(ResourceError::Invariant)?;
    for (pin, &referent) in witnesses.iter().enumerate() {
        if string.exact_referent(pin, referent)? {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Environment<'_> {
    /// Called after complete ordinary validation and cleanup, before installing
    /// the same original. A pending returned copy grants no execution authority.
    /// Construction invariant: string is self.string or the successful pending
    /// String preparation for exactly this request in this same Environment.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_native_natural_definition(
        &self,
        previous: Certificate,
        string: &super::string::Certificate,
        request: &Request<'_>,
        n: &Names,
        l: &Levels,
        e: &Expressions,
        b: &mut Budget,
    ) -> Result<Certificate, ResourceError> {
        if self.stage.is_some() || self.entries.len() != self.committed as usize {
            return Err(ResourceError::Invariant);
        }
        if previous.complete() || request.safety != Safety::Safe {
            return Ok(previous);
        }
        let kind = match request.kind {
            Kind::Definition => 3,
            Kind::Theorem => 4,
            Kind::Axiom => 5,
            _ => return Ok(previous),
        };
        let Some(referent) = MANIFEST.candidate(request.name, n, b, Some(&manifest::ORDER))? else {
            return Ok(previous);
        };
        let expected_name = manifest::REFERENT_NAMES[referent];
        let profile = l.profile();
        let profile_pins = pins(profile);
        let mut next = previous;
        // Retain the full-scan envelope: it also covers dependency-mask and
        // frontier bookkeeping when an indexed whole-shape fact is reused.
        b.charge_work(manifest::DECLARATIONS.len() as u64 + 24)?;
        for alternative in manifest::REFERENT_ALTERNATIVES[referent] {
            if alternative == 0 {
                continue;
            }
            let index = (alternative - 1) as usize;
            let row = manifest::DECLARATIONS
                .get(index)
                .ok_or(ResourceError::Invariant)?;
            if row[0] != expected_name || row[1] != kind {
                continue;
            }
            let pins = manifest::ALTERNATIVE_PIN_MASKS[index] & profile_pins;
            let mut eligible = 0;
            for pin in 0..PIN_COUNT {
                if pins & (1 << pin) != 0
                    && previous.dependencies(pin, row[10], &[0; manifest::MASK_WORDS])?
                {
                    eligible |= 1 << pin;
                }
            }
            if eligible == 0 {
                continue;
            }
            if !matches!(profile, RuleProfile::LeanExport310) || !inherited_shape(string, index)? {
                let metadata = MANIFEST.sequence(row[8])?;
                if (kind == 3 && metadata != [0, 0])
                    || (kind == 4 && !metadata.is_empty())
                    || (kind == 5 && metadata != [1, 0])
                {
                    return Err(ResourceError::Invariant);
                }
                if !MANIFEST.names(row[2], request.parameters, n, b)?
                    || !MANIFEST.names(row[5], request.all, n, b)?
                    || !MANIFEST.expression(row[3], request.ty, e, l, n, b)?
                {
                    continue;
                }
                match (row[4], request.value) {
                    (0, None) if kind == 5 => {}
                    (expected, Some(value)) if kind != 5 && expected != 0 => {
                        if !MANIFEST.expression(expected, value, e, l, n, b)? {
                            continue;
                        }
                    }
                    _ => continue,
                }
            }
            let slot = self
                .committed
                .checked_add(1)
                .ok_or(ResourceError::Counter)?;
            for pin in 0..PIN_COUNT {
                if eligible & (1 << pin) != 0 {
                    next.insert(pin, referent, slot)?;
                }
            }
        }
        next.finish(
            self.committed
                .checked_add(1)
                .ok_or(ResourceError::Counter)?,
        )?;
        Ok(next)
    }
}

#[test]
fn each_operation_requires_one_complete_dependency_closure_per_pin() {
    use manifest::*;
    assert_eq!(PINS_310 & PINS_320, 0);
    assert_eq!(PINS_310 | PINS_320, (1 << PIN_COUNT) - 1);
    for (pin, required) in OPERATION_CLOSURES.iter().enumerate() {
        for (root, expected) in ROOTS.into_iter().zip(required) {
            let mut seen = [0u32; MASK_WORDS];
            let mut pending = vec![root];
            while let Some(i) = pending.pop() {
                let bit = 1 << (i % 32);
                if seen[i / 32] & bit != 0 {
                    continue;
                }
                seen[i / 32] |= bit;
                let mut rows = REFERENT_ALTERNATIVES[i]
                    .into_iter()
                    .filter_map(|id| id.checked_sub(1).map(|j| j as usize))
                    .filter(|&j| ALTERNATIVE_PIN_MASKS[j] & (1 << pin) != 0);
                let row = DECLARATIONS[rows.next().unwrap()];
                assert!(rows.next().is_none());
                assert_eq!(row[0], REFERENT_NAMES[i]);
                let deps = DEPENDENCY_MASKS[row[10] as usize - 1];
                pending.extend((0..REFERENTS).filter(|&j| deps[j / 32] & (1 << (j % 32)) != 0));
            }
            assert_eq!(&seen, expected);
        }
    }
}
