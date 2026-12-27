use super::powers::{Factor, PowerShape};
use super::*;

impl<'e, 'w> Kernel<'e, 'w, '_> {
    fn modular_ids(&mut self, factor: Factor, lazy: bool) -> R<Option<Factor>> {
        let Some(a) = self.nat_value_in(factor.0, lazy)? else {
            return Ok(None);
        };
        let Some(e) = self.nat_value_in(factor.1, lazy)? else {
            return Ok(None);
        };
        Ok(Some((a, e)))
    }

    pub(super) fn reduce_modular_powers(
        &mut self,
        numerator: u32,
        modulus: u32,
        lazy: bool,
    ) -> R<Option<u32>> {
        if self.probing_modular_shape || matches!(self.vals[numerator as usize], Val::Nat(_)) {
            return Ok(None);
        }
        let room = self.limit.saturating_sub(self.steps) / 2;
        if room == 0 {
            return Ok(None);
        }
        let saved = self.bounds;
        let depth = self.binders.len();
        self.limit_total(self.steps.saturating_add(LET_FOLD_BUDGET.min(room)));
        // Following transparent arithmetic instances can itself demand a remainder.
        // Its ordinary reduction supplies the head we need. Starting a fresh
        // optional search at every nested remainder repeats that ancestry.
        self.probing_modular_shape = true;
        let shapes = self.power_shape(numerator, false, lazy);
        self.probing_modular_shape = false;
        self.restore_bounds(saved);
        self.binders.truncate(depth);
        let PowerShape { first, second, .. } = match shapes {
            Ok(Some(pair)) => pair,
            Ok(None) | Err(KErr::Unsupported | KErr::LiteralArithmetic) => return Ok(None),
            Err(KErr::Abort) if self.steps <= self.limit => return Ok(None),
            Err(e) => return Err(e),
        };
        let Some(m) = self.nat_value_in(modulus, lazy)? else {
            return Ok(None);
        };
        if matches!(nat_literal(&self.nats, m), NatLit::Small(0)) {
            return Ok(None);
        }
        let Some(first) = self.modular_ids(first, lazy)? else {
            return Ok(None);
        };
        let second = match second {
            Some(pair) => {
                let Some(ids) = self.modular_ids(pair, lazy)? else {
                    return Ok(None);
                };
                Some(ids)
            }
            None => None,
        };
        // A later operand can evict an earlier one. Only borrow after every
        // graph query, and leave replay of evicted recipes to the ordinary path.
        use crate::check::natural::ModularOperand;
        let operand = |id| match nat_literal(&self.nats, id) {
            NatLit::Small(n) => Some(ModularOperand::Small(*n)),
            NatLit::Big(digits) => Some(ModularOperand::Decimal(digits)),
            NatLit::Computed(value, _) => Some(ModularOperand::Binary(&value[0])),
            NatLit::Evicted(_) => None,
        };
        let operands = |(base, exponent): Factor| operand(base).zip(operand(exponent));
        let Some(first) = operands(first) else {
            return Ok(None);
        };
        let other = match second {
            Some(pair) => {
                let Some(values) = operands(pair) else {
                    return Ok(None);
                };
                Some(values)
            }
            None => None,
        };
        let Some(m) = operand(m) else { return Ok(None) };
        let value = crate::check::natural::modular_powers(first, other, m, self.b);
        match value {
            Ok(Some(result)) => {
                let lit = parse_nat(result.as_bytes(), self.b, &mut self.reserved);
                result.retire(self.b)?;
                self.nat(lit?).map(Some)
            }
            Ok(None) | Err(crate::check::natural::Error::Unsupported) => Ok(None),
            Err(crate::check::natural::Error::Resource(e)) => Err(e.into()),
        }
    }
}
