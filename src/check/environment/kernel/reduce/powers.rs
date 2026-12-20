use super::*;
use std::cmp::Ordering;

pub(super) type Factor = (u32, u32);

// One power or a product of two powers. Only a comparison's entire left
// operand may expose a successor, turning succ x ≤ y into x < y.
pub(super) struct PowerShape {
    pub first: Factor,
    pub second: Option<Factor>,
    strict: bool,
}

impl<'e, 'w> Kernel<'e, 'w, '_> {
    pub(super) fn natural_arguments(&self, spine: u32) -> Option<(u32, u32)> {
        let end = self.cells.get(spine);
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
        self.push(Val::constant(ci, 0, 0)).map(Some)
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
                Val::Proj { x, idx, sci, .. } => value = self.proj(x, idx, sci)?,
                Val::Const { ci, spine, .. } => {
                    let len = self.cells.get(spine).len;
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
                    } else if self.const_view(ci)?.delta().is_some() {
                        value = self.unfold_value(value)?;
                    } else {
                        return Ok(None);
                    }
                }
                _ => return Ok(None),
            }
        }
    }

    pub(super) fn power_shape(
        &mut self,
        value: u32,
        allow_successor: bool,
        lazy: bool,
    ) -> R<Option<PowerShape>> {
        let Some((op, a, b, strict)) = self.arithmetic_application(value, allow_successor, lazy)?
        else {
            return Ok(None);
        };
        match op {
            Operation::Pow => Ok(Some(PowerShape {
                first: (a, b),
                second: None,
                strict,
            })),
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
                Ok(Some(PowerShape {
                    first: (base, exponent),
                    second: Some((other, power)),
                    strict,
                }))
            }
            _ => Ok(None),
        }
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

    fn word_power(&mut self, (base, exponent): Factor, lazy: bool) -> R<Option<(u64, u64)>> {
        let Some(base) = self.word_operand(base, lazy)? else {
            return Ok(None);
        };
        Ok(self.word_operand(exponent, lazy)?.map(|e| (base, e)))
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
            let Some(left) = self.power_shape(lhs, !equality, lazy)? else {
                return Ok(None);
            };
            Ok(self
                .power_shape(rhs, false, lazy)?
                .map(|right| (left, right)))
        })();
        self.restore_bounds(saved);
        self.binders.truncate(depth);
        let (left, right) = match shapes {
            Ok(Some(pair)) => pair,
            Ok(None) | Err(KErr::Unsupported | KErr::LiteralArithmetic) => return Ok(None),
            Err(KErr::Abort) if self.steps <= self.limit => return Ok(None),
            Err(err) => return Err(err),
        };
        if left.second.is_some() != right.second.is_some() {
            return Ok(None);
        }
        let Some(x) = self.word_power(left.first, lazy)? else {
            return Ok(None);
        };
        let Some(y) = self.word_power(right.first, lazy)? else {
            return Ok(None);
        };
        self.step()?;
        let order = if let (Some(l), Some(r)) = (left.second, right.second) {
            let Some(u) = self.word_power(l, lazy)? else {
                return Ok(None);
            };
            let Some(v) = self.word_power(r, lazy)? else {
                return Ok(None);
            };
            // Each endpoint uses at most two multiplications per exponent bit
            // plus one to combine its factors. Charge for both directions.
            let bits = |n: u64| u64::from(u64::BITS - n.leading_zeros());
            self.steps_by(4 * (bits(x.1) + bits(y.1) + bits(u.1) + bits(v.1) + 1))?;
            compare_products([x, u], [y, v])
        } else {
            compare_word_powers(x.0, x.1, y.0, y.1)
        };
        Ok(order.map(|o| {
            if equality {
                o.is_eq()
            } else if left.strict {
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

type Product = [(u64, u64); 2];

// The endpoint is exactly mantissa * 2^shift. Multiplication is monotone
// on naturals, so rounding each product in the same direction preserves
// the bound through exponentiation by squaring. Even allowing one bit of
// rounding per multiply, two word powers need < 2 * 65 * 2^64 shift.
#[derive(Clone, Copy)]
struct Bound {
    mantissa: u64,
    shift: u128,
}

impl Bound {
    fn word(n: u64) -> Self {
        Self {
            mantissa: n,
            shift: 0,
        }
    }

    fn times<const UP: bool>(self, other: Self) -> Self {
        let p = u128::from(self.mantissa) * u128::from(other.mantissa);
        // Leave a bit for carry when rounding upwards. Only discarded
        // nonzero bits make the upper endpoint strictly larger.
        let cut = (u128::BITS - p.leading_zeros()).saturating_sub(u64::BITS - 1);
        let q = (p >> cut) as u64 + u64::from(UP && p.trailing_zeros() < cut);
        Self {
            mantissa: q,
            shift: self.shift + other.shift + u128::from(cut),
        }
    }

    fn power<const UP: bool>(base: u64, e: u64) -> Self {
        let mut v = Self::word(1);
        for bit in (0..(u64::BITS - e.leading_zeros())).rev() {
            v = v.times::<UP>(v);
            if e & (1 << bit) != 0 {
                v = v.times::<UP>(Self::word(base));
            }
        }
        v
    }

    // Compare by bit length, then by the aligned significant bits.
    fn product<const UP: bool>([(a, b), (c, d)]: Product) -> (u128, u64) {
        let x = Self::power::<UP>(a, b).times::<UP>(Self::power::<UP>(c, d));
        if x.mantissa == 0 {
            return (0, 0);
        }
        let left = x.mantissa.leading_zeros();
        (x.shift + u128::from(u64::BITS - left), x.mantissa << left)
    }
}

// These intervals are closed. Touching endpoints cannot prove an order.
fn compare_products(left: Product, right: Product) -> Option<Ordering> {
    let lo = Bound::product::<false>;
    let hi = Bound::product::<true>;
    if hi(left) < lo(right) {
        Some(Ordering::Less)
    } else if hi(right) < lo(left) {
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

    #[test]
    fn product_intervals_enclose_exact_integers() {
        let mut samples = Vec::new();
        for a in [0, 1, 3, 1 << 63, u64::MAX - 1, u64::MAX] {
            for b in [0, 1, 2, 7, 64, 127] {
                for (c, d) in [(0, 0), (0, 1), (17, 27), (u64::MAX, 11)] {
                    let exact = BigUint::from(a).pow(b as u32) * BigUint::from(c).pow(d as u32);
                    let product = [(a, b), (c, d)];
                    let bound = |v: Bound| BigUint::from(v.mantissa) << v.shift as usize;
                    let lo =
                        Bound::power::<false>(a, b).times::<false>(Bound::power::<false>(c, d));
                    let hi = Bound::power::<true>(a, b).times::<true>(Bound::power::<true>(c, d));
                    assert!(bound(lo) <= exact && exact <= bound(hi));
                    samples.push((product, exact));
                }
            }
        }
        for (left, x) in &samples {
            for (right, y) in &samples {
                if let Some(order) = compare_products(*left, *right) {
                    assert_eq!(order, x.cmp(y), "{left:?} and {right:?}");
                }
            }
        }
    }

    #[test]
    fn products_can_be_close_or_have_full_width_exponents() {
        let a = [(68, 73944), (2, 8460)];
        let b = [(25, 73944), (20548, 8460)];
        assert_eq!(compare_products(a, b), Some(Ordering::Less));
        assert_eq!(compare_products(b, a), Some(Ordering::Greater));
        assert_eq!(
            compare_products([(7, 30), (3, 28)], [(9, 14), (49, 15)]),
            None
        );
        assert_eq!(
            compare_products([(u64::MAX, 1), (1, 1)], [(2, 63), (2, 1)]),
            None
        );
        let max = [(u64::MAX, u64::MAX); 2];
        assert_eq!(compare_products(max, max), None);
        assert_eq!(
            compare_products(max, [(3, u64::MAX); 2]),
            Some(Ordering::Greater)
        );
    }
}
