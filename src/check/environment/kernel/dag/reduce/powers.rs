//! Compare certified natural powers before reducing either side to digits.
//! Inconclusive bounds leave the original predicate to ordinary reduction.
use super::*;
use std::cmp::Ordering;

impl Dag<'_, '_, '_, '_> {
    // Follow wrappers and projections, stopping before delta would
    // evaluate a certified arithmetic operation. Only succ x ≤ y means x < y.
    fn arithmetic_head(
        &mut self,
        mut term: Id,
        allow_succ: bool,
    ) -> R<Option<(Operation, [Id; 2], bool)>> {
        let mut strict = false;
        loop {
            self.k.step()?;
            term = self.core(term)?;
            let (h, args) = self.parts(term);
            let Node::Const(ci, li) = self.node(h) else {
                return Ok(None);
            };
            if li == 0 && args.len == 2 {
                if let Some(op) = self.k.natop(ci)? {
                    return Ok(Some((op, [self.arg(args, 0), self.arg(args, 1)], strict)));
                }
                // A nested Boolean predicate cannot be a natural operand.
                if self.k.natpred(ci)?.is_some() {
                    return Ok(None);
                }
            }
            if allow_succ && !strict && args.len == 1 && self.successor(h)? {
                strict = true;
                term = self.arg(args, 0);
            } else if let Some(next) = self.delta(term)? {
                term = next;
            } else {
                return Ok(None);
            }
        }
    }

    pub(super) fn compare_powers(&mut self, lhs: Id, rhs: Id, equality: bool) -> R<Option<bool>> {
        if [lhs, rhs].iter().any(|&id| {
            matches!(
                self.node(id),
                Node::Small(..) | Node::Wide(_) | Node::Lit(_)
            )
        }) {
            return Ok(None);
        }
        let saved = self.k.limit;
        let room = ARGS_BUDGET.min(saved.saturating_sub(self.k.steps) / 2);
        if room == 0 {
            return Ok(None);
        }
        self.k.limit_total(self.k.steps + room);
        let result = self.power_order(lhs, rhs, equality);
        self.k.restore_limit(saved);
        match result {
            Err(KErr::Unsupported) => Ok(None),
            Err(KErr::Abort) if self.k.steps <= saved => Ok(None),
            other => other,
        }
    }

    fn power_order(&mut self, lhs: Id, rhs: Id, equality: bool) -> R<Option<bool>> {
        let Some((op, left, strict)) = self.arithmetic_head(lhs, !equality)? else {
            return Ok(None);
        };
        if !matches!(op, Operation::Pow | Operation::Mul) {
            return Ok(None);
        }
        let Some((other, right, _)) = self.arithmetic_head(rhs, false)? else {
            return Ok(None);
        };
        if op != other {
            return Ok(None);
        }

        // Establish both shapes before demanding any numeric operands.
        let mut powers = [left, right, left, right];
        let count = if op == Operation::Pow {
            2
        } else {
            for (slot, term) in powers.iter_mut().zip(left.into_iter().chain(right)) {
                let Some((Operation::Pow, args, _)) = self.arithmetic_head(term, false)? else {
                    return Ok(None);
                };
                *slot = args;
            }
            4
        };
        let mut words = [[0u64; 2]; 4];
        for (out, args) in words[..count].iter_mut().zip(powers) {
            for (word, term) in out.iter_mut().zip(args) {
                let Some(value) = self.natural_operand(term)? else {
                    return Ok(None);
                };
                let Node::Small(lo, hi) = self.node(value) else {
                    return Ok(None);
                };
                *word = u64::from(lo) | u64::from(hi) << 32;
            }
        }
        self.k.step()?;
        let [[a, b], [c, d], ..] = words;
        let mut order = if count == 2 {
            compare_word_powers(a, b, c, d)
        } else {
            None
        };
        if order.is_none() {
            // Two interval multiplies per exponent bit, two endpoints each.
            let bits: u64 = words
                .iter()
                .map(|[_, n]| u64::from(64 - n.leading_zeros()))
                .sum();
            self.k.steps_by(4 * bits + 4)?;
            let [a, b, c, d] = words.map(|[base, n]| Range::pow(base, n));
            order = if count == 2 {
                a.separate(b)
            } else {
                a.mul(b).separate(c.mul(d))
            };
        }
        Ok(order.map(|o| {
            if equality {
                o.is_eq()
            } else if strict {
                o.is_lt()
            } else {
                o.is_le()
            }
        }))
    }
}

// The exact natural lies in [lo, hi] * 2^scale. Both endpoints
// use one scale so rounding never requires a second power walk.
#[derive(Clone, Copy)]
struct Range {
    lo: u64,
    hi: u64,
    scale: u128,
}
impl Range {
    fn exact(x: u64) -> Self {
        Self {
            lo: x,
            hi: x,
            scale: 0,
        }
    }
    fn mul(self, rhs: Self) -> Self {
        let upper = u128::from(self.hi) * u128::from(rhs.hi);
        let lower = u128::from(self.lo) * u128::from(rhs.lo);
        // Keep 62 significant bits in the upper endpoint plus a carry.
        // The smaller endpoint is rounded down at that same precision.
        let discard = 66u32.saturating_sub(upper.leading_zeros());
        Self {
            lo: (lower >> discard) as u64,
            hi: upper.div_ceil(1u128 << discard) as u64,
            scale: self.scale + rhs.scale + u128::from(discard),
        }
    }
    fn pow(base: u64, mut n: u64) -> Self {
        // Each multiplication contributes at most 66 to the scale.
        // The expanded product has at most 2*u64::MAX factors per
        // side, so even the fully expanded scale fits u128.
        let mut factor = Self::exact(base);
        let mut acc = Self::exact(1);
        while n != 0 {
            if n & 1 != 0 {
                acc = acc.mul(factor)
            }
            n >>= 1;
            if n != 0 {
                factor = factor.mul(factor)
            }
        }
        acc
    }
    fn below(self, rhs: Self) -> bool {
        if rhs.lo == 0 {
            return false;
        }
        if self.hi == 0 {
            return true;
        }
        // For a scale difference >=64 the nonzero operand with larger
        // scale wins even against the largest possible 64-bit endpoint.
        if self.scale > rhs.scale {
            let gap = self.scale - rhs.scale;
            gap < 64 && (u128::from(self.hi) << gap) < u128::from(rhs.lo)
        } else {
            let gap = rhs.scale - self.scale;
            gap >= 64 || u128::from(self.hi) < (u128::from(rhs.lo) << gap)
        }
    }
    fn separate(self, rhs: Self) -> Option<Ordering> {
        if self.below(rhs) {
            Some(Ordering::Less)
        } else if rhs.below(self) {
            Some(Ordering::Greater)
        } else {
            None
        }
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

#[test]
fn bounds_agree_with_exact_arithmetic() {
    use num_bigint::BigUint;
    let mut cases = Vec::new();
    for a in [0u64, 1, 2, 3, 4, 5, 7, 11, 16, 63, 127, 1 << 63, u64::MAX] {
        for n in [0, 1, 2, 3, 5, 11, 32, 63, 137] {
            let x = BigUint::from(a).pow(n);
            let range = Range::pow(a, n.into());
            assert!(BigUint::from(range.lo) << (range.scale as usize) <= x);
            assert!(x <= BigUint::from(range.hi) << (range.scale as usize));
            cases.push((a, u64::from(n), x, range));
        }
    }
    for &(a, b, ref x, l) in &cases {
        for &(c, d, ref y, r) in &cases {
            for order in [compare_word_powers(a, b, c, d), l.separate(r)]
                .into_iter()
                .flatten()
            {
                assert_eq!(order, x.cmp(y));
            }
        }
    }
    assert_eq!(compare_word_powers(3, 6, 9, 3), None);
    assert_eq!(Range::pow(3, 6).separate(Range::pow(9, 3)), None);
    assert!(Range::pow(3, u64::MAX).below(Range::pow(4, u64::MAX)));
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn certified_powers_and_products_do_not_need_digits() {
    with_projection_fixture(&binary_fixture(), [146, 147], |d, [pow, mul]| {
        let [two, three, four, e, n] = [2, 3, 4, 1 << 62, 1 << 63].map(|v| d.small(v).unwrap());
        let a = d.apps(pow, &[two, n]).unwrap();
        let b = d.apps(pow, &[four, e]).unwrap();
        let c = d.apps(pow, &[three, e]).unwrap();
        // The fixture defines an ordinary recursive function and its alias.
        let [power, product] = [pow, mul].map(|f| match d.node(f) {
            Node::Const(ci, 0) => ci,
            _ => panic!(),
        });
        assert_eq!(d.k.natop(power).unwrap(), None);
        let plain = d.apps(pow, &[two, two]).unwrap();
        assert_eq!(d.compare_powers(plain, plain, true).unwrap(), None);

        // Model the descriptor cache after certification. The alias should
        // first forward to the original operation, then act as a product.
        d.k.const_view_mut(power).unwrap().natop = 4;
        let alias = d.apps(mul, &[two, n]).unwrap();
        assert_eq!(d.compare_powers(alias, b, true).unwrap(), Some(true));
        let (_, _, s) = d.k.nat_ctors().unwrap().unwrap();
        let succ = d.mk(Node::Const(s, 0)).unwrap();
        let strict = d.apps(succ, &[a]).unwrap();
        assert_eq!(d.compare_powers(a, b, false).unwrap(), Some(true));
        assert_eq!(d.compare_powers(strict, b, false).unwrap(), Some(false));
        assert_eq!(d.compare_powers(strict, b, true).unwrap(), None);
        d.k.const_view_mut(product).unwrap().natop = 3;
        let x = d.apps(mul, &[a, c]).unwrap();
        let y = d.apps(mul, &[b, b]).unwrap();
        assert_eq!(d.compare_powers(x, y, false).unwrap(), Some(true));
        assert_eq!(d.compare_powers(x, y, true).unwrap(), Some(false));
        assert_eq!(d.compare_powers(x, x, true).unwrap(), None);
        assert_eq!(d.k.limit, u64::MAX);
        assert!(d.k.graph.nats.is_empty());
        for id in [a, b, c, x, y] {
            assert_eq!(d.info(id).normal(), NONE);
        }
    });
}
