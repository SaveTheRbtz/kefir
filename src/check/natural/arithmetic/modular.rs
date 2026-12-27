use super::*;

use std::borrow::Cow;

pub(crate) enum ModularOperand<'a> {
    Small(u64),
    Decimal(&'a [u8]),
    Binary(&'a BinaryNat),
}

impl<'a> ModularOperand<'a> {
    fn value(self, budget: &mut Budget, scratch: &mut u64) -> Result<Cow<'a, BigUint>, Error> {
        match self {
            Self::Decimal(digits) => {
                let (space, work) = parse_plan(digits.len())?;
                budget.charge_work(work)?;
                reserve_more(space, scratch, budget)?;
                BigUint::parse_bytes(digits, 10)
                    .map(Cow::Owned)
                    .ok_or(ResourceError::Invariant.into())
            }
            Self::Small(n) => {
                // Same per-word envelope as binary_arithmetic.
                reserve_more(32, scratch, budget)?;
                budget.charge_work(1)?;
                Ok(Cow::Owned(BigUint::from(n)))
            }
            Self::Binary(n) => match &n.0 {
                Magnitude::Big(value) => Ok(Cow::Borrowed(value)),
                Magnitude::Small(x) => Self::Small(*x).value(budget, scratch),
            },
        }
    }
}

fn product_mod(a: &BigUint, b: &BigUint, modulus: &BigUint) -> BigUint {
    &(a * b) % modulus
}

// For each exponent prefix p, value is base^p modulo m. The next bit
// doubles p, then adds one when set. Every multiply has two residues as inputs.
fn power_mod(base: &BigUint, exponent: &BigUint, modulus: &BigUint) -> BigUint {
    let base = base % modulus;
    let mut value = BigUint::from(1u32);
    for bit in (0..exponent.bits()).rev() {
        value = product_mod(&value, &value, modulus);
        if exponent.bit(bit) {
            value = product_mod(&value, &base, modulus);
        }
    }
    value
}

fn power_plan(n: u64, bits: u64, bases: u64, pair: u64) -> Result<(u64, u64), Error> {
    let digits = n.div_ceil(32);
    let width = plans::mul(&[2, n])?;
    let (multiply_space, multiply_work) = plans::multiply(plans::mul(&[2, digits])?)?;
    let (_, divide_space, divide_work) = general_division_plan(Operation::Mod, width, n)?;
    let (_, base_space, base_work) = general_division_plan(Operation::Mod, bases, n)?;
    // Each exponent bit performs at most a square and a multiply. There is
    // one final product if two powers were supplied and one reduction per
    // input base. The layout also covers two live residues per power, the
    // other finished factor, and the product until its remainder returns.

    let products = plans::add(&[plans::mul(&[2, bits])?, pair])?;
    let work = plans::add(&[
        plans::mul(&[pair + 1, base_work])?,
        plans::mul(&[products, plans::add(&[multiply_work, divide_work, 16])?])?,
        plans::mul(&[32, plans::add(&[bits, digits, 4])?])?,
    ])?;
    let space = plans::add(&[
        base_space,
        multiply_space,
        divide_space,
        plans::mul(&[64, digits + 8])?,
    ])?;
    Ok((space, work))
}

/// A positive modulus bounds every intermediate residue, independently of the
/// (possibly multiword) exponents. All backend operations use the pre-existing
/// borrowed multiplication and normalized division allocations and work bounds.
pub(crate) fn modular_powers(
    first: (ModularOperand<'_>, ModularOperand<'_>),
    second: Option<(ModularOperand<'_>, ModularOperand<'_>)>,
    modulus: ModularOperand<'_>,
    budget: &mut Budget,
) -> Result<Option<Digits>, Error> {
    let mut scratch = 0;
    let run = (|| {
        let m = modulus.value(budget, &mut scratch)?;
        if m.bits() == 0 {
            return Ok(None);
        }
        let a = first.0.value(budget, &mut scratch)?;
        let e = first.1.value(budget, &mut scratch)?;
        let other = match second {
            Some((b, f)) => Some((
                b.value(budget, &mut scratch)?,
                f.value(budget, &mut scratch)?,
            )),
            None => None,
        };
        let n = m.bits();
        let bits = plans::add(&[e.bits(), other.as_ref().map_or(0, |(_, f)| f.bits())])?;
        let bases = a.bits().max(other.as_ref().map_or(0, |(b, _)| b.bits()));
        let (space, work) = match power_plan(n, bits, bases, u64::from(other.is_some())) {
            Ok(plan) => plan,
            // This estimate is optional. A large modulus can make it overflow
            // even for a cheap ordinary reduction such as (1 ^ m) % m.
            Err(Error::Resource(ResourceError::Counter)) => return Ok(None),
            Err(error) => return Err(error),
        };
        if !budget.has_work_headroom(work) || !budget.has_storage_headroom(space) {
            return Ok(None);
        }
        budget.charge_work(work)?;
        reserve_more(space, &mut scratch, budget)?;
        let value = if m.bits() == 1 {
            BigUint::ZERO
        } else {
            let first = power_mod(&a, &e, &m);
            if let Some((base, exponent)) = other {
                product_mod(&first, &power_mod(&base, &exponent, &m), &m)
            } else {
                first
            }
        };
        let (space, work) = plans::format(value.bits())?;
        budget.charge_work(work)?;
        reserve_more(space, &mut scratch, budget)?;
        Ok(Some(value.to_str_radix(10)))
    })();
    match run {
        Ok(Some(text)) => Ok(Some(Digits {
            text,
            reserved: scratch,
        })),
        other => {
            budget.release(scratch)?;
            other.map(|_| None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reduced_power_products_match_integer_arithmetic_and_retire() {
        for m in [0u32, 1, 16, 17, 65537] {
            for (a, e, b, f) in [
                (0u32, 0u32, 0u32, 0u32),
                (0, 8, 1, 0),
                (3, 13, 5, 7),
                (9, 21, 8, 0),
            ] {
                let mut budget = Budget::new();
                let args = [a, e, b, f, m].map(|x| x.to_string());
                let result = modular_powers(
                    (
                        ModularOperand::Decimal(args[0].as_bytes()),
                        ModularOperand::Decimal(args[1].as_bytes()),
                    ),
                    Some((
                        ModularOperand::Decimal(args[2].as_bytes()),
                        ModularOperand::Decimal(args[3].as_bytes()),
                    )),
                    ModularOperand::Decimal(args[4].as_bytes()),
                    &mut budget,
                )
                .unwrap();
                if m == 0 {
                    assert!(result.is_none());
                } else {
                    let got = result.unwrap();
                    let want =
                        (BigUint::from(a).pow(e) * BigUint::from(b).pow(f)) % BigUint::from(m);
                    assert_eq!(got.as_bytes(), want.to_str_radix(10).as_bytes());
                    got.retire(&mut budget).unwrap();
                }
                assert_eq!(budget.snapshot().live_capacity_bytes, 0);
            }
        }
    }

    #[test]
    fn computed_operands_survive_modular_reduction() {
        let mut budget = Budget::new();
        let mut retained = 0;
        let wide = parse_binary(b"18446744073709551616", &mut budget, &mut retained).unwrap();
        let before = budget.snapshot().live_capacity_bytes;
        // (2^64)^2 * 3^1 mod 17 = 3. Include a borrowed base and all three forms.
        let result = modular_powers(
            (ModularOperand::Binary(&wide), ModularOperand::Small(2)),
            Some((ModularOperand::Decimal(b"3"), ModularOperand::Small(1))),
            ModularOperand::Small(17),
            &mut budget,
        )
        .unwrap()
        .unwrap();
        assert_eq!(result.as_bytes(), b"3");
        result.retire(&mut budget).unwrap();
        assert_eq!(budget.snapshot().live_capacity_bytes, before);
        drop(wide);
        budget.release(retained).unwrap();
    }

    #[test]
    fn overflowing_optional_quote_leaves_the_ordinary_path_available() {
        let mut budget = Budget::new();
        let wide = BinaryNat(Magnitude::Big(BigUint::from(1u32) << 524288usize));
        assert_eq!(
            power_plan(524289, 524289, 1, 0).unwrap_err(),
            Error::Resource(ResourceError::Counter)
        );
        let answer = modular_powers(
            (ModularOperand::Small(1), ModularOperand::Binary(&wide)),
            None,
            ModularOperand::Binary(&wide),
            &mut budget,
        )
        .unwrap();
        assert!(answer.is_none());
        assert_eq!(budget.snapshot().live_capacity_bytes, 0);
    }

    #[test]
    fn computed_exponent_need_not_fit_a_machine_word() {
        let mut budget = Budget::new();
        let power = BinaryNat(Magnitude::Big(BigUint::from(3u32).pow(1500)));
        let result = modular_powers(
            (ModularOperand::Small(2), ModularOperand::Binary(&power)),
            None,
            ModularOperand::Small(17),
            &mut budget,
        )
        .unwrap()
        .unwrap();
        assert_eq!(result.as_bytes(), b"2");
        result.retire(&mut budget).unwrap();
        assert_eq!(budget.snapshot().live_capacity_bytes, 0);
    }
}
