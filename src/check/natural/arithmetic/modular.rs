use super::*;

fn parse_operand(digits: &[u8], budget: &mut Budget, scratch: &mut u64) -> Result<BigUint, Error> {
    let (space, work) = parse_plan(digits.len())?;
    budget.charge_work(work)?;
    reserve_more(space, scratch, budget)?;
    BigUint::parse_bytes(digits, 10).ok_or(ResourceError::Invariant.into())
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

/// A positive modulus bounds every intermediate residue, independently of the
/// (possibly multiword) exponents. All backend operations use the pre-existing
/// borrowed multiplication and normalized division allocations and work bounds.
pub(crate) fn modular_powers(
    first: (&[u8], &[u8]),
    second: Option<(&[u8], &[u8])>,
    modulus: &[u8],
    budget: &mut Budget,
) -> Result<Option<Digits>, Error> {
    if modulus == b"0" {
        return Ok(None);
    }
    let mut scratch = 0;
    let run = (|| {
        let m = parse_operand(modulus, budget, &mut scratch)?;
        let a = parse_operand(first.0, budget, &mut scratch)?;
        let e = parse_operand(first.1, budget, &mut scratch)?;
        let other = match second {
            Some((b, f)) => Some((
                parse_operand(b, budget, &mut scratch)?,
                parse_operand(f, budget, &mut scratch)?,
            )),
            None => None,
        };
        let n = m.bits();
        if n == 0 {
            return Err(ResourceError::Invariant.into());
        }
        let bits = plans::add(&[e.bits(), other.as_ref().map_or(0, |(_, f)| f.bits())])?;
        let bases = a.bits().max(other.as_ref().map_or(0, |(b, _)| b.bits()));
        let digits = n.div_ceil(32);
        let width = plans::mul(&[2, n])?;
        let (multiply_space, multiply_work) = plans::multiply(plans::mul(&[2, digits])?)?;
        let (_, divide_space, divide_work) = general_division_plan(Operation::Mod, width, n)?;
        let (_, base_space, base_work) = general_division_plan(Operation::Mod, bases, n)?;
        // Each exponent bit performs at most a square and a multiply. There is
        // one final product if two powers were supplied and one reduction per
        // input base. The layout also covers two live residues per power, the
        // other finished factor, and the product until its remainder returns.
        let pair = u64::from(other.is_some());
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
        if !budget.has_work_headroom(work) || !budget.has_storage_headroom(space) {
            return Ok(None);
        }
        budget.charge_work(work)?;
        reserve_more(space, &mut scratch, budget)?;
        let value = if m == BigUint::from(1u32) {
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
                    (args[0].as_bytes(), args[1].as_bytes()),
                    Some((args[2].as_bytes(), args[3].as_bytes())),
                    args[4].as_bytes(),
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
}
