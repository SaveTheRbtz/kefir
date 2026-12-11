use super::*;

#[test]
fn exact_word_powers_match_both_public_arithmetic_paths() {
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
            )
            .unwrap();
            assert_eq!(binary.operand().as_ref(), &expected);
            drop(binary);
            budget.release(retained).unwrap();
            assert_eq!(budget.snapshot().live_capacity_bytes, 0);
            let result = arithmetic(
                Operation::Pow,
                base.to_string().as_bytes(),
                exponent.to_string().as_bytes(),
                &mut budget,
            )
            .unwrap();
            assert_eq!(result.as_bytes(), expected.to_str_radix(10).as_bytes());
            result.retire(&mut budget).unwrap();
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
        let (action, _, _) = operation_plan(Operation::Pow, &a, &b).unwrap();
        assert!(!matches!(action, Action::SingleBit(_)));
        assert_eq!(apply(action, &a, &b), a.pow(exponent));
    }
    let above_word = BigUint::from(1u8) << 64;
    let two = BigUint::from(2u8);
    let (plan, _, _) = operation_plan(Operation::Pow, &above_word, &two).unwrap();
    assert!(!matches!(plan, Action::SingleBit(_)));
    assert_eq!(apply(plan, &above_word, &two), above_word.pow(2));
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
    );
    assert!(matches!(
        refused,
        Err(Error::Resource(ResourceError::Storage))
    ));
    assert_eq!(retained, 0);
    assert_eq!(budget.snapshot().live_capacity_bytes, 0);
    let exponent = BigUint::from(u32::MAX) + 1u8;
    assert!(matches!(
        operation_plan(Operation::Pow, &BigUint::from(2u8), &exponent),
        Err(Error::Unsupported)
    ));
}

#[test]
fn wide_word_power_uses_exact_squares_and_survives_tight_work() {
    let a = BigUint::from(1155u32);
    let e = BigUint::from(256u32);
    let (plan, _, square_work) = operation_plan(Operation::Pow, &a, &e).unwrap();
    assert!(matches!(plan, Action::SquareWord(1155, 256)));
    let expected = a.pow(256);
    assert_eq!(apply(plan, &a, &e), expected);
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
            let (action, _, _) = operation_plan(Operation::Pow, &a, &z).unwrap();
            assert_eq!(apply(action, &a, &z), a.pow(e));
        }
    }
}
