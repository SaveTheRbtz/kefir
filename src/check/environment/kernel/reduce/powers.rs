use super::*;
use std::cmp::Ordering;

impl<'e, 'w> Kernel<'e, 'w> {
    pub(super) fn natural_arguments(&self, spine: u32) -> Option<(u32, u32)> {
        let end = self.cells[spine as usize];
        if end.len != 2 {
            return None;
        }
        Some((self.arg_item(end.prev)?, self.arg_item(spine)?))
    }

    pub(super) fn predicate_answer(&mut self, answer: bool) -> R<Option<u32>> {
        let Some(name) = self.env.natural_predicate_constructor(answer) else {
            return no();
        };
        let ci = self.const_info(name)?;
        self.push(Val::Const {
            ci,
            li: 0,
            spine: 0,
        })
        .map(Some)
    }

    // Expose ordinary forwarding definitions and projections through the same
    // checked reductions as whnf. Stop at arithmetic before it builds a literal.
    // The only source of arithmetic authority is the committed kernel descriptor.
    pub(super) fn arithmetic_application(
        &mut self,
        mut value: u32,
        allow_successor: bool,
        lazy: bool,
    ) -> R<Option<(Operation, u32, u32, bool)>> {
        let mut successor = false;
        loop {
            self.step()?;
            if lazy && !self.let_fold_allowed(value)? {
                return Ok(None);
            }
            value = self.whnf_core(value)?;
            match self.vals[value as usize] {
                Val::Proj { x, idx, sci } => value = self.proj(x, idx, sci)?,
                Val::Const { ci, spine, .. } => {
                    let len = self.cells[spine as usize].len;
                    if len == 2
                        && let Some(op) = self.natop(ci)?
                    {
                        return Ok(self
                            .natural_arguments(spine)
                            .map(|(a, b)| (op, a, b, successor)));
                    }
                    if allow_successor
                        && !successor
                        && len == 1
                        && self.nat_ctors()?.is_some_and(|(_, _, succ)| succ == ci)
                    {
                        let Some(arg) = self.arg_item(spine) else {
                            return Ok(None);
                        };
                        value = arg;
                        successor = true;
                    } else if self.const_view(ci)?.delta.is_some() {
                        value = self.unfold_value(value)?;
                    } else {
                        return Ok(None);
                    }
                }
                _ => return Ok(None),
            }
        }
    }

    fn power_application(
        &mut self,
        value: u32,
        allow_successor: bool,
        lazy: bool,
    ) -> R<Option<(u32, u32, bool)>> {
        Ok(self
            .arithmetic_application(value, allow_successor, lazy)?
            .and_then(|(op, a, b, successor)| (op == Operation::Pow).then_some((a, b, successor))))
    }

    fn word_operand(&mut self, v: u32, lazy: bool) -> R<Option<u64>> {
        let Some(id) = self.nat_value_in(v, lazy)? else {
            return Ok(None);
        };
        Ok(match nat_literal(&self.nats, id) {
            NatLit::Small(word) => Some(*word),
            _ => None,
        })
    }

    pub(super) fn compare_power_terms(
        &mut self,
        lhs: u32,
        rhs: u32,
        equality: bool,
        lazy: bool,
    ) -> R<Option<bool>> {
        if matches!(self.vals[lhs as usize], Val::Nat(_))
            || matches!(self.vals[rhs as usize], Val::Nat(_))
        {
            return Ok(None);
        }
        // Inspect both shapes before asking for any numeric operands. Share the
        // existing optional fold allowance and preserve outer comparison bounds.
        let room = self.limit.saturating_sub(self.steps) / 2;
        if room == 0 {
            return Ok(None);
        }
        let saved = self.bounds;
        let depth = self.binders.len();
        self.limit_total(self.steps.saturating_add(LET_FOLD_BUDGET.min(room)));
        let shapes = (|| {
            let Some(left) = self.power_application(lhs, !equality, lazy)? else {
                return Ok(None);
            };
            Ok(self
                .power_application(rhs, false, lazy)?
                .map(|right| (left, right)))
        })();
        self.restore_bounds(saved);
        self.binders.truncate(depth);
        let ((a, b, strict), (c, d, _)) = match shapes {
            Ok(Some(pair)) => pair,
            Ok(None) | Err(KErr::Unsupported | KErr::LiteralArithmetic) => return Ok(None),
            Err(KErr::Abort) if self.steps <= self.limit => return Ok(None),
            Err(err) => return Err(err),
        };
        let Some(a) = self.word_operand(a, lazy)? else {
            return Ok(None);
        };
        let Some(b) = self.word_operand(b, lazy)? else {
            return Ok(None);
        };
        let Some(c) = self.word_operand(c, lazy)? else {
            return Ok(None);
        };
        let Some(d) = self.word_operand(d, lazy)? else {
            return Ok(None);
        };
        self.step()?;
        Ok(compare_word_powers(a, b, c, d).map(|o| {
            if equality {
                o.is_eq()
            } else if strict {
                o.is_lt()
            } else {
                !o.is_gt()
            }
        }))
    }
}

fn compare_word_powers(a: u64, b: u64, c: u64, d: u64) -> Option<Ordering> {
    // Zero is the only result outside the logarithmic intervals. Nat has 0^0 = 1.
    let (zero_left, zero_right) = (a == 0 && b != 0, c == 0 && d != 0);
    if zero_left || zero_right {
        return Some(zero_right.cmp(&zero_left));
    }
    if b == d {
        return Some(if b == 0 { Ordering::Equal } else { a.cmp(&c) });
    }
    if a == c && a > 1 {
        return Some(b.cmp(&d));
    }

    // For a positive power, its base-2 logarithm is exactly lo if lo == hi.
    // Otherwise it lies strictly between lo and hi. The largest endpoint is
    // 64 * u64::MAX, which fits u128. An overlapping pair remains undecided.
    fn bounds(base: u64, exponent: u64) -> (u128, u128) {
        if exponent == 0 {
            return (0, 0);
        }
        let floor = u128::from(base.ilog2());
        let lo = floor * u128::from(exponent);
        let hi = if base.is_power_of_two() {
            lo
        } else {
            lo + u128::from(exponent)
        };
        (lo, hi)
    }
    let ((lo, hi), (other_lo, other_hi)) = (bounds(a, b), bounds(c, d));
    if lo == hi && lo == other_lo && other_lo == other_hi {
        Some(Ordering::Equal)
    } else if hi <= other_lo {
        Some(Ordering::Less)
    } else if other_hi <= lo {
        Some(Ordering::Greater)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use num_bigint::BigUint;

    #[test]
    fn every_decided_order_matches_integer_exponentiation() {
        let samples: Vec<_> = (0..=20u64)
            .flat_map(|base| (0..=12).map(move |e| (base, e, BigUint::from(base).pow(e as u32))))
            .collect();
        for (a, b, left) in &samples {
            for (c, d, right) in &samples {
                if let Some(order) = compare_word_powers(*a, *b, *c, *d) {
                    assert_eq!(order, left.cmp(right), "{a}^{b} and {c}^{d}");
                }
            }
        }
    }
    #[test]
    fn equal_open_endpoints_and_full_width_exponents() {
        assert_eq!(compare_word_powers(8, 2, 4, 3), Some(Ordering::Equal));
        assert_eq!(compare_word_powers(5, 3, 2, 6), Some(Ordering::Greater));
        assert_eq!(compare_word_powers(14, 2, 2, 8), Some(Ordering::Less));
        assert_eq!(compare_word_powers(3, 10, 2, 15), None);
        assert_eq!(
            compare_word_powers(u64::MAX, u64::MAX, 2, u64::MAX),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_word_powers(u64::MAX, u64::MAX - 1, 2, u64::MAX),
            Some(Ordering::Greater)
        );
    }
}
