use super::*;

type Factor = (u32, u32);
type Factors = (Factor, Option<Factor>);

impl<'e, 'w> Kernel<'e, 'w, '_> {
    fn modular_shape(&mut self, numerator: u32, lazy: bool) -> R<Option<Factors>> {
        let Some((op, a, b, _)) = self.arithmetic_application(numerator, false, lazy)? else {
            return Ok(None);
        };
        match op {
            Operation::Pow => Ok(Some(((a, b), None))),
            Operation::Mul => {
                let Some((Operation::Pow, base, exponent, _)) =
                    self.arithmetic_application(a, false, lazy)?
                else {
                    return Ok(None);
                };
                let Some((Operation::Pow, other, power, _)) =
                    self.arithmetic_application(b, false, lazy)?
                else {
                    return Ok(None);
                };
                Ok(Some(((base, exponent), Some((other, power)))))
            }
            _ => Ok(None),
        }
    }

    // Values already carried by the literal store can come from an evictable
    // recipe. The ordinary path materializes those; here we borrow immutable
    // decimal literals or stack-format a machine word after all graph queries.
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
        let shapes = self.modular_shape(numerator, lazy);
        self.probing_modular_shape = false;
        self.restore_bounds(saved);
        self.binders.truncate(depth);
        let (first, second) = match shapes {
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
        let digits = |id| match nat_literal(&self.nats, id) {
            literal @ (NatLit::Big(_) | NatLit::Small(_)) => nat_digits(literal).map(Some),
            _ => Ok(None),
        };
        let as_pair = |pair: Factor| -> R<Option<(NatDigits<'_>, NatDigits<'_>)>> {
            Ok(digits(pair.0)?.zip(digits(pair.1)?))
        };
        let Some((a, e)) = as_pair(first)? else {
            return Ok(None);
        };
        let other = match second {
            Some(pair) => {
                let Some(values) = as_pair(pair)? else {
                    return Ok(None);
                };
                Some(values)
            }
            None => None,
        };
        let Some(m) = digits(m)? else {
            return Ok(None);
        };
        let value = crate::check::natural::modular_powers(
            (a.as_bytes(), e.as_bytes()),
            other.as_ref().map(|(b, f)| (b.as_bytes(), f.as_bytes())),
            m.as_bytes(),
            self.b,
        );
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
