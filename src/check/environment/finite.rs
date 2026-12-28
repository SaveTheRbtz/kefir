//! Exact finite closure. Preparation grants no computation permission.
//! Coherent old/current alternatives are tracked separately; never mix pins.
//! Partial masks are inert; evidence publishes only with ordinary installation.
use super::certification::{Encoding, Manifest};
use super::*;
use crate::syntax::expressions::Expressions;
use crate::syntax::levels::Levels;
mod group;
mod manifest;
mod schema;

static MANIFEST: Manifest = Manifest {
    encoding: Encoding::Finite(&manifest::LET_PAYLOADS),
    utf8: &manifest::UTF8_BYTES,
    sequences: &manifest::SEQUENCES,
    words: &manifest::SEQUENCE_WORDS,
    names: &manifest::NAMES,
    referents: &manifest::REFERENT_NAMES,
    levels: &manifest::LEVELS,
    expressions: &manifest::EXPRESSIONS,
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Certificate {
    masks: [[u32; manifest::MASK_WORDS]; 2],
    slots: [u32; 5],
    frontier: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Certificate>() == 72);
impl Certificate {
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
        if pin >= 2 || referent >= manifest::REFERENTS || slot == 0 {
            return Err(ResourceError::Invariant);
        }
        self.masks[pin][referent / 32] |= 1 << (referent % 32);
        if let Some(index) = manifest::ROOTS.iter().position(|&root| root == referent) {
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
        if self
            .masks
            .iter()
            .zip(manifest::PIN_CLOSURE_MASKS)
            .any(|(present, required)| present.iter().zip(required).all(|(&p, r)| p & r == r))
        {
            if self.slots.iter().any(|&slot| slot == 0 || slot > after) {
                return Err(ResourceError::Invariant);
            }
            self.frontier = after;
        }
        Ok(())
    }
}

impl Environment<'_> {
    /// Called only for an original declaration after successful ordinary
    /// validation and session cleanup. The returned copy remains private until
    /// the same declaration is installed; theorem-copy never calls this path.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_finite_definition(
        &self,
        previous: Certificate,
        request: &Request<'_>,
        n: &Names,
        l: &Levels,
        e: &Expressions,
        b: &mut Budget,
    ) -> Result<Certificate, ResourceError> {
        if self.stage.is_some() || self.entries.len() != self.committed as usize {
            return Err(ResourceError::Invariant);
        }
        if previous.frontier != 0
            || request.safety != Safety::Safe
            || matches!(l.profile(), crate::check::rules::RuleProfile::LeanExport320)
        {
            return Ok(previous);
        }
        let kind = match request.kind {
            Kind::Definition => 3,
            Kind::Theorem => 4,
            _ => return Ok(previous),
        };
        let Some(referent) = MANIFEST.candidate(request.name, n, b, None)? else {
            return Ok(previous);
        };
        let expected_name = manifest::REFERENT_NAMES[referent];
        let value = request.value;
        let mut next = previous;
        b.charge_work(manifest::DECLARATIONS.len() as u64 + 24)?;
        for (index, row) in manifest::DECLARATIONS.iter().enumerate() {
            if row[0] != expected_name || row[1] != kind {
                continue;
            }
            let pins = manifest::ALTERNATIVE_PIN_MASKS[index];
            let mut eligible = 0;
            for pin in 0..2 {
                if pins & (1 << pin) != 0
                    && previous.dependencies(pin, row[10], &[0; manifest::MASK_WORDS])?
                {
                    eligible |= 1 << pin;
                }
            }
            if eligible == 0 {
                continue;
            }
            let metadata = MANIFEST.sequence(row[8])?;
            if (kind == 3 && metadata != [0, 0])
                || (kind == 4 && !metadata.is_empty())
                || (matches!(kind, 5 | 6) && metadata != [1, 0])
            {
                return Err(ResourceError::Invariant);
            }
            if !MANIFEST.names(row[2], request.parameters, n, b)?
                || !MANIFEST.names(row[5], request.all, n, b)?
                || !MANIFEST.expression(row[3], request.ty, e, l, n, b)?
                || match value {
                    Some(value) => {
                        row[4] == 0 || !MANIFEST.expression(row[4], value, e, l, n, b)?
                    }
                    None => row[4] != 0,
                }
            {
                continue;
            }
            let slot = self
                .committed
                .checked_add(1)
                .ok_or(ResourceError::Counter)?;
            for pin in 0..2 {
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
