use super::*;

fn power_plan(a: &BigUint, e: &BigUint) -> Result<(Action, u64, u64), Error> {
    operation_plan(Operation::Pow, a, e, &mut Budget::new())
}

#[test]
fn exact_word_powers_match_arbitrary_precision() {
    for bit in [0, 1, 2, 7, 31, 32, 63] {
        let base = 1u64 << bit;
        for exponent in [0u32, 1, 2, 7, 31, 64, 256] {
            let expected = BigUint::from(base).pow(exponent);
            let mut budget = Budget::new();
            let mut retained = 0;
            let binary = binary_arithmetic(
                Operation::Pow,
                &BinaryNat::small(base),
                &BinaryNat::small(exponent.into()),
                &mut budget,
                &mut retained,
                false,
            )
            .unwrap();
            assert_eq!(binary.operand().as_ref(), &expected);
            drop(binary);
            budget.release(retained).unwrap();
            assert_eq!(budget.snapshot().live_capacity_bytes, 0);
        }
    }
    for (base, exponent) in [
        (0u64, 0u32),
        (0, 1),
        (0, u32::MAX),
        (3, 12),
        (7, 5),
        (9, 3),
        (u64::MAX, 3),
    ] {
        let a = BigUint::from(base);
        let b = BigUint::from(exponent);
        let (action, _, _) = power_plan(&a, &b).unwrap();
        assert!(!matches!(action, Action::SingleBit(_)));
        assert_eq!(
            apply(action, &a, &b, &mut Budget::new()).unwrap(),
            a.pow(exponent)
        );
    }
    let above_word = BigUint::from(1u8) << 64;
    let two = BigUint::from(2u8);
    let (plan, _, _) = power_plan(&above_word, &two).unwrap();
    assert!(matches!(plan, Action::SingleBit(128)));
    assert_eq!(
        apply(plan, &above_word, &two, &mut Budget::new()).unwrap(),
        above_word.pow(2)
    );
}

#[test]
fn power_capacity_refusal_keeps_no_binary_storage() {
    let mut budget = Budget::new();
    let mut retained = 0;
    let refused = binary_arithmetic(
        Operation::Pow,
        &BinaryNat::small(1u64 << 63),
        &BinaryNat::small(u32::MAX.into()),
        &mut budget,
        &mut retained,
        false,
    );
    assert!(matches!(
        refused,
        Err(Error::Resource(ResourceError::Storage))
    ));
    assert_eq!(retained, 0);
    assert_eq!(budget.snapshot().live_capacity_bytes, 0);
    let exponent = BigUint::from(u32::MAX) + 1u8;
    assert!(matches!(
        power_plan(&BigUint::from(2u8), &exponent),
        Err(Error::Unsupported)
    ));
}

#[test]
fn wide_word_power_uses_exact_squares_and_survives_tight_work() {
    let a = BigUint::from(1155u32);
    let e = BigUint::from(256u32);
    let (plan, _, square_work) = power_plan(&a, &e).unwrap();
    assert!(matches!(plan, Action::SquareWord(1155, 256)));
    let expected = a.pow(256);
    assert_eq!(apply(plan, &a, &e, &mut Budget::new()).unwrap(), expected);
    let limbs = (a.bits() * 256).div_ceil(32);
    let scalar_work = 64 * (limbs + 4) * 257;
    assert!(square_work > scalar_work + limbs + 1);
    let mut budget = Budget::new();
    let initial = crate::resource::profile::WORK_CHARGED - (scalar_work + limbs + 1);
    budget.charge_work(initial).unwrap();
    let mut retained = 0;
    let value = binary_arithmetic(
        Operation::Pow,
        &BinaryNat::small(1155),
        &BinaryNat::small(256),
        &mut budget,
        &mut retained,
        false,
    )
    .unwrap();
    assert_eq!(&*value.operand(), &expected);
    assert_eq!(
        budget.snapshot().work_charged - initial,
        scalar_work + expected.bits().div_ceil(32) + 1
    );
    drop(value);
    budget.release(retained).unwrap();
    assert_eq!(budget.snapshot().live_capacity_bytes, 0);
}
#[test]
fn arbitrary_word_powers_match_full_backend() {
    for n in [3u32, 11, 16, 17, 113, 1155, 131071, u32::MAX] {
        for e in [0u32, 1, 2, 7, 128, 255, 256, 257, 513] {
            let (a, z) = (BigUint::from(n), BigUint::from(e));
            let (action, _, _) = power_plan(&a, &z).unwrap();
            assert_eq!(apply(action, &a, &z, &mut Budget::new()).unwrap(), a.pow(e));
        }
    }
}

#[test]
fn shifted_powers_keep_every_significant_bit() {
    // The 7-bit odd factor straddles the small-power bound at 288.
    for zeros in [63, 64, 65, 127, 128, 129] {
        let a = BigUint::from(125u8) << zeros;
        for exponent in [2u32, 31, 288, 289] {
            let e = BigUint::from(exponent);
            let (action, _, _) = power_plan(&a, &e).unwrap();
            assert_eq!(
                matches!(action, Action::ShiftedPower { .. }),
                matches!(exponent, 31 | 288)
            );
            assert_eq!(
                apply(action, &a, &e, &mut Budget::new()).unwrap(),
                a.pow(exponent)
            );
        }
    }
}

#[test]
fn large_binary_powers_charge_the_scan_and_release_scratch() {
    for (odd, zeros, exponent) in [(1u32, 14_000u32, 1_000u32), (125, 14_000_004, 2)] {
        let a = BigUint::from(odd) << zeros;
        let scan = a.bits().div_ceil(32);
        let base = BinaryNat(Magnitude::Big(a));
        let e = BinaryNat::small(exponent.into());
        let mut budget = Budget::new();
        let mut retained = 0;
        let result =
            binary_arithmetic(Operation::Pow, &base, &e, &mut budget, &mut retained, false)
                .unwrap();
        let expected = BigUint::from(odd.pow(exponent)) << (zeros * exponent);
        assert_eq!(*result.operand(), expected);
        assert_eq!(budget.snapshot().live_capacity_bytes, retained);
        drop(result);
        budget.release(retained).unwrap();

        let mut tight = Budget::new();
        tight
            .charge_work(crate::resource::profile::WORK_CHARGED - scan + 1)
            .unwrap();
        assert!(matches!(
            operation_plan(Operation::Pow, &base.operand(), &e.operand(), &mut tight),
            Err(Error::Resource(ResourceError::Work))
        ));
        assert_eq!(tight.snapshot().live_capacity_bytes, 0);
    }
}

#[test]
fn wide_multiplication_recognizes_only_exact_binary_powers() {
    let power = BigUint::from(1u8) << 1_119_744usize;
    let factor = (BigUint::from(1u8) << 191_951usize) + 3u32;
    let expected = &factor << 1_119_744usize;
    for (x, y) in [(&factor, &power), (&power, &factor)] {
        let mut budget = Budget::new();
        let mut retained = 0;
        let result = binary_arithmetic(
            Operation::Mul,
            &BinaryNat(Magnitude::Big(x.clone())),
            &BinaryNat(Magnitude::Big(y.clone())),
            &mut budget,
            &mut retained,
            false,
        )
        .unwrap();
        assert_eq!(result.operand().as_ref(), &expected);
        drop(result);
        budget.release(retained).unwrap();
        assert_eq!(budget.snapshot().live_capacity_bytes, 0);
    }
    let mut budget = Budget::new();
    let (action, _, _) =
        operation_plan(Operation::Mul, &factor, &(power + 1u32), &mut budget).unwrap();
    assert!(matches!(action, Action::MeteredMul));
    assert!(budget.snapshot().work_charged > 0);
}

#[test]
fn gcd_charges_the_remainders_it_computes() {
    // At this size even one exact division used to exceed the entire
    // budget when priced as a worst-case sequence of remainders.
    let y = (BigUint::from(1u8) << 100_000usize) + 3u8;
    let x = &y * 9u8;
    let (mut b, mut retained) = (Budget::new(), 0);
    let (_, _, setup) = operation_plan(Operation::Gcd, &x, &y, &mut b).unwrap();
    let (_, _, division) = general_division_plan(Operation::Mod, x.bits(), y.bits()).unwrap();
    let gcd = |x, b: &mut Budget, retained: &mut u64| {
        binary_arithmetic(
            Operation::Gcd,
            &BinaryNat(Magnitude::Big(x)),
            &BinaryNat(Magnitude::Big(y.clone())),
            b,
            retained,
            false,
        )
    };
    let result = gcd(x.clone(), &mut b, &mut retained).unwrap();
    assert_eq!(*result.operand(), y);
    assert_eq!(
        b.snapshot().work_charged,
        setup + division + y.bits().div_ceil(32) + 1
    );
    drop(result);
    b.release(retained).unwrap();

    let mut b = Budget::new();
    b.charge_work(b.remaining_work() - setup - division)
        .unwrap();
    retained = 0;
    assert!(matches!(
        gcd(x + 1u8, &mut b, &mut retained),
        Err(Error::Resource(ResourceError::Work))
    ));
    assert_eq!(
        (
            b.remaining_work(),
            b.snapshot().live_capacity_bytes,
            retained
        ),
        (0, 0, 0)
    );
}

#[test]
fn metered_products_and_powers_match_the_backend_and_stop_midway() {
    let ones = |bits: usize| (BigUint::from(1u8) << bits) - 1u8;
    for (x, y) in [
        (16_384, 16_385),
        (16_385, 16_387),
        (65_535, 32_768),
        (100_002, 19_001),
    ] {
        let (a, z) = (ones(x), ones(y) - 32u8);
        for (l, r) in [(&a, &z), (&z, &a)] {
            let mut b = Budget::new();
            assert_eq!(product(l, r, &mut b).unwrap(), l * r);
        }
    }
    for (op, rhs) in [
        (Operation::Pow, BinaryNat::small(5)),
        (Operation::Mul, BinaryNat(Magnitude::Big(ones(20_000)))),
    ] {
        let x = BinaryNat(Magnitude::Big(ones(19_001)));
        let mut b = Budget::new();
        let mut retained = 0;
        let expected = if op == Operation::Pow {
            x.operand().pow(5)
        } else {
            &*x.operand() * &*rhs.operand()
        };
        let result = binary_arithmetic(op, &x, &rhs, &mut b, &mut retained, false).unwrap();
        assert_eq!(*result.operand(), expected);
        drop(result);
        b.release(retained).unwrap();
        let before_last = b.snapshot().work_charged - expected.bits().div_ceil(32) - 2;
        let mut b = Budget::new();
        b.charge_work(b.remaining_work() - before_last).unwrap();
        retained = 0;
        assert!(matches!(
            binary_arithmetic(op, &x, &rhs, &mut b, &mut retained, false),
            Err(Error::Resource(ResourceError::Work))
        ));
        assert!(b.remaining_work() < before_last);
        assert_eq!((retained, b.snapshot().live_capacity_bytes), (0, 0));
    }
}
