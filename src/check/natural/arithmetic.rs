//! Exact BigUint arithmetic with reserved scratch and incremental work charges.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Operation {
    Add,
    Mul,
    Pow,
    Sub,
    Div,
    Mod,
    Gcd,
    Land,
    Lor,
    Xor,
    ShiftLeft,
    ShiftRight,
}

#[derive(Clone, Copy)]
enum Action {
    Zero,
    One,
    Left,
    Right,
    Add,
    Mul,
    Pow(u32),
    MeteredMul,
    MeteredPow(u32),
    SingleBit(u64),
    ShiftedPower { zeros: u64, exponent: u32 },
    SquareWord(u32, u32),
    ScalarWord(u32, u32),
    Sub,
    Div(u32),
    Mod(u32),
    GeneralDiv,
    GeneralMod,
    Gcd,
    Land,
    Lor,
    Xor,
    ShiftLeft(usize),
    ShiftSecondLeft(usize),
    ShiftRight(usize),
}

// Bound the recursive route and its scratch arithmetic on both pointer widths.
// Beyond this width retain the whole-call quotes for the bigint backend.
const MAX_DIRECT_BITS: u64 = 1 << 26;

/// Both operands are bounded before planning. The pinned borrowed division
/// backend uses normalized digit division; its quotient, remainder reuse and
/// clone/grow/shrink overlaps fit the reviewed additional envelope.
/// Zero is intercepted by the caller before this plan or any backend call.
fn general_division_plan(op: Operation, ab: u64, bb: u64) -> Result<(Action, u64, u64), Error> {
    let size = plans::add(&[ab.div_ceil(32), bb.div_ceil(32), 4])?;
    // Normalized division scans at most a divisor and
    // constant slack per quotient position, including correction.
    let span = size.min(4 * (bb.div_ceil(32) + 4));
    Ok((
        if op == Operation::Div {
            Action::GeneralDiv
        } else {
            Action::GeneralMod
        },
        plans::mul(&[128, size])?,
        plans::mul(&[128, size, span])?,
    ))
}

fn parse_plan(len: usize) -> Result<(u64, u64), Error> {
    let d = u64::try_from(len).map_err(|_| ResourceError::Counter)?;
    if d == 0 {
        return Err(ResourceError::Invariant.into());
    }
    plans::parse(d)
}

fn operation_plan(
    op: Operation,
    a: &BigUint,
    b: &BigUint,
    budget: &mut Budget,
) -> Result<(Action, u64, u64), Error> {
    let (ab, bb) = (a.bits(), b.bits());
    let bounded_left = || {
        let m = ab.div_ceil(32);
        Ok((
            Action::Left,
            plans::mul(&[24, plans::add(&[m, 1])?])?,
            plans::mul(&[32, plans::add(&[m, 2])?])?,
        ))
    };
    match op {
        Operation::Gcd => {
            if bb == 0 {
                return bounded_left();
            }
            if ab == 0 {
                let m = bb.div_ceil(32);
                return Ok((
                    Action::Right,
                    plans::mul(&[24, plans::add(&[m, 1])?])?,
                    plans::mul(&[32, plans::add(&[m, 2])?])?,
                ));
            }
            // Both clones fit throughout Euclidean descent. Charge each
            // remainder at the operand sizes actually reached.
            let n = plans::add(&[ab.div_ceil(32), bb.div_ceil(32), 4])?;
            Ok((Action::Gcd, plans::mul(&[192, n])?, plans::mul(&[64, n])?))
        }
        Operation::Land | Operation::Lor | Operation::Xor => {
            let n = plans::add(&[ab.max(bb).div_ceil(32), 1])?;
            let action = match op {
                Operation::Land => Action::Land,
                Operation::Lor => Action::Lor,
                _ => Action::Xor,
            };
            Ok((action, plans::mul(&[48, n])?, plans::mul(&[64, n])?))
        }
        Operation::ShiftLeft | Operation::ShiftRight => {
            if ab == 0 {
                return Ok((Action::Zero, 32, 32));
            }
            let count = u64::try_from(b).ok();
            if op == Operation::ShiftRight && count.is_none_or(|n| n >= ab) {
                return Ok((Action::Zero, 32, 32));
            }
            let count = count.ok_or(Error::Unsupported)?;
            let bits = if op == Operation::ShiftLeft {
                ab.checked_add(count).ok_or(Error::Unsupported)?
            } else {
                ab - count
            };
            let shift = usize::try_from(count).map_err(|_| Error::Unsupported)?;
            let n = ab
                .div_ceil(32)
                .checked_add(bits.div_ceil(32))
                .and_then(|n| n.checked_add(4))
                .ok_or(Error::Unsupported)?;
            // A pure optional plan's representability failure is unsupported,
            // not a counter-corruption/internal failure and never an allocation.
            let bytes = n.checked_mul(48).ok_or(Error::Unsupported)?;
            let work = n.checked_mul(64).ok_or(Error::Unsupported)?;
            let action = if op == Operation::ShiftLeft {
                Action::ShiftLeft(shift)
            } else {
                Action::ShiftRight(shift)
            };
            Ok((action, bytes, work))
        }
        Operation::Add => {
            let m = ab.max(bb).div_ceil(32);
            Ok((
                Action::Add,
                plans::mul(&[24, plans::add(&[m, 1])?])?,
                plans::mul(&[32, plans::add(&[m, 2])?])?,
            ))
        }
        Operation::Mul => {
            if ab == 0 || bb == 0 {
                return Ok((Action::Zero, 32, 32));
            }
            if ab.checked_add(bb).ok_or(ResourceError::Counter)? > SCALAR_FORMAT_BITS + 1 {
                // A nonzero operand is a power of two exactly when all bits
                // below the leading one are zero. Prepay both scans even on
                // a miss, then use the same bounds as an explicit shift.
                let digits = plans::add(&[ab.div_ceil(32), bb.div_ceil(32), 4])?;
                budget.charge_work(plans::mul(&[64, digits])?)?;
                let shift = |n| usize::try_from(n).map_err(|_| Error::Unsupported);
                let action = if b.trailing_zeros() == Some(bb - 1) {
                    Some(Action::ShiftLeft(shift(bb - 1)?))
                } else if a.trailing_zeros() == Some(ab - 1) {
                    Some(Action::ShiftSecondLeft(shift(ab - 1)?))
                } else {
                    None
                };
                if let Some(action) = action {
                    // Both the source and result fit in digits portable limbs.
                    let n = plans::mul(&[2, digits])?;
                    return Ok((action, plans::mul(&[48, n])?, plans::mul(&[64, n])?));
                }
                if ab + bb <= MAX_DIRECT_BITS {
                    return Ok((
                        Action::MeteredMul,
                        576 * (ab.div_ceil(64) + bb.div_ceil(64) + 16),
                        0,
                    ));
                }
                let (bytes, work) = plans::multiply_operands(ab.div_ceil(32), bb.div_ceil(32))?;
                return Ok((Action::Mul, bytes, work));
            }
            // The shorter operand has <=1008 bits, hence <=32 limbs even
            // with 32-bit BigDigits. The backend therefore uses schoolbook or
            // scalar multiplication, never its recursive multiplication paths.
            let (ma, mb) = (ab.div_ceil(32), bb.div_ceil(32));
            Ok((
                Action::Mul,
                32 * (ma.max(mb) + 1),
                64 * (ma + mb + 1).pow(2),
            ))
        }
        Operation::Sub => {
            // Truncating subtraction: a - b = 0 whenever a <= b. The result is at
            // most a, so a's bit length bounds its storage and formatting.
            if a <= b {
                return Ok((Action::Zero, 32, 32));
            }
            let m = ab.div_ceil(32);
            Ok((
                Action::Sub,
                plans::mul(&[24, plans::add(&[m, 1])?])?,
                plans::mul(&[32, plans::add(&[m, 2])?])?,
            ))
        }
        Operation::Pow => {
            // Ordering matters: 0^0=1. A huge exponent need not fit a host
            // integer for these exact constant results; parsing is still bounded.
            if bb == 0 || ab == 1 {
                return Ok((Action::One, 32, 32));
            }
            if ab == 0 {
                return Ok((Action::Zero, 32, 32));
            }
            let exponent = u32::try_from(b).map_err(|_| Error::Unsupported)?;
            if exponent == 1 {
                return bounded_left();
            }
            let bits = ab
                .checked_mul(u64::from(exponent))
                .ok_or(ResourceError::Counter)?;
            // Write a = odd * 2^zeros. Finding the first nonzero digit
            // may scan the entire base, even if we use the general plan.
            if ab > u64::from(u64::BITS) {
                budget.charge_work(ab.div_ceil(32))?;
            }
            let zeros = a.trailing_zeros().ok_or(ResourceError::Invariant)?;
            if zeros == ab - 1 {
                // set_bit on zero allocates one vector and fills the gap.
                // The checked product above bounds the bit index.
                let bit = bits - u64::from(exponent);
                let limbs = bit / 32 + 1;
                return Ok((
                    Action::SingleBit(bit),
                    plans::mul(&[48, limbs + 4])?,
                    plans::mul(&[64, limbs + 4])?,
                ));
            }
            let shift = if bits > SCALAR_FORMAT_BITS { zeros } else { 0 };
            let power_bits = (ab - shift) * u64::from(exponent);
            if power_bits > SCALAR_FORMAT_BITS {
                if let Ok(base) = u32::try_from(a) {
                    // Each square is priced at its own prefix width. Set bits
                    // then multiply by the original single-word factor.
                    let (bytes, work) = plans::wide_scalar_power(ab, exponent)?;
                    return Ok((Action::SquareWord(base, exponent), bytes, work));
                }
                if bits <= MAX_DIRECT_BITS {
                    return Ok((
                        Action::MeteredPow(exponent),
                        576 * (bits.div_ceil(64) + 16),
                        0,
                    ));
                }
                let (bytes, work) = plans::wide_base_power(ab, exponent)?;
                return Ok((Action::Pow(exponent), bytes, work));
            }
            // Each intermediate denotes a power whose exponent is <=exponent;
            // each multiplication's factor bit lengths sum to <=power_bits. Thus the
            // same <=32-shorter-limb bound holds throughout the library loop.
            let m = power_bits.div_ceil(32);
            let width = u64::from(u32::BITS - exponent.leading_zeros());
            let bytes = 96 * (m + 1);
            let work = 64 * (m + 2).pow(2) * (2 * width + 1);
            if shift == 0 {
                return Ok((Action::Pow(exponent), bytes, work));
            }
            // The small power and the shifted result can coexist. Cover
            // the input and output shifts at their full portable widths.
            let limbs = ab.div_ceil(32) + bits.div_ceil(32) + 4;
            Ok((
                Action::ShiftedPower { zeros, exponent },
                plans::add(&[bytes, plans::mul(&[48, limbs])?])?,
                plans::add(&[work, plans::mul(&[64, limbs])?])?,
            ))
        }
        Operation::Div => {
            // Lean's Nat.div returns zero at a zero divisor. The crate panics
            // there, so this branch must precede every backend division call.
            if bb == 0 || ab == 0 {
                return Ok((Action::Zero, 32, 32));
            }
            let Ok(divisor) = u32::try_from(b) else {
                return general_division_plan(op, ab, bb);
            };
            if divisor == 1 {
                return bounded_left();
            }
            let m = ab.div_ceil(32);
            // num-bigint's owning BigUint / u32 mutates one cloned digit vector
            // in place. The 24-byte-per-limb envelope exceeds both digit widths.
            Ok((
                Action::Div(divisor),
                plans::mul(&[24, plans::add(&[m, 1])?])?,
                plans::mul(&[64, plans::add(&[m, 2])?])?,
            ))
        }
        Operation::Mod => {
            // The exported recurrence returns the dividend at divisor zero.
            // Guard this before num-bigint's scalar remainder, which panics on
            // zero. A returned dividend still needs the formatter's bound.
            if bb == 0 {
                return bounded_left();
            }
            let Ok(divisor) = u32::try_from(b) else {
                return general_division_plan(op, ab, bb);
            };
            if divisor == 1 || ab == 0 {
                return Ok((Action::Zero, 32, 32));
            }
            let m = ab.div_ceil(32);
            // Borrowed-digit remainder scans the admitted digits and returns a
            // scalar. This exceeds its work and one-limb result reservation.
            Ok((
                Action::Mod(divisor),
                plans::mul(&[24, plans::add(&[m, 1])?])?,
                plans::mul(&[64, plans::add(&[m, 2])?])?,
            ))
        }
    }
}

fn reserve_more(bytes: u64, reserved: &mut u64, b: &mut Budget) -> Result<(), ResourceError> {
    let total = reserved.checked_add(bytes).ok_or(ResourceError::Counter)?;
    b.reserve(bytes)?;
    *reserved = total;
    Ok(())
}

// A split pays for its shifts, sums and differences. Once the shorter
// operand fits the prepaid leaf, num-bigint handles the complete subtree.
// Each child halves the longer operand (plus at most one carry bit).
fn product(x: &BigUint, y: &BigUint, b: &mut Budget) -> Result<BigUint, Error> {
    let (x, y) = if x.bits() < y.bits() { (y, x) } else { (x, y) };
    let (m, n) = (x.bits().div_ceil(64), y.bits().div_ceil(64));
    let split = 1024 * (m + n + 16);
    if n <= 256 {
        b.charge_work(split + 128 * (m + 2) * (n + 2))?;
        return Ok(x * y);
    }
    b.charge_work(split)?;
    let shift = 64 * (m / 2);
    let mask = (BigUint::from(1u8) << shift) - 1u8;
    let (xl, xh) = (x & &mask, x >> shift);
    if y.bits() <= shift {
        return Ok((product(&xh, y, b)? << shift) + product(&xl, y, b)?);
    }
    let (yl, yh) = (y & mask, y >> shift);
    let low = product(&xl, &yl, b)?;
    let high = product(&xh, &yh, b)?;
    // The cross term is xl*yh + xh*yl. Both subtractions are exact.
    let mid = product(&(xl + xh), &(yl + yh), b)? - &low - &high;
    Ok((((high << shift) + mid) << shift) + low)
}

fn apply(action: Action, a: &BigUint, z: &BigUint, b: &mut Budget) -> Result<BigUint, Error> {
    Ok(match action {
        Action::Zero => BigUint::ZERO,
        Action::One => BigUint::from(1u32),
        Action::Left => a.clone(),
        Action::Right => z.clone(),
        Action::Add => a + z,
        Action::Mul => a * z,
        Action::MeteredMul => product(a, z, b)?,
        Action::MeteredPow(exponent) => {
            b.charge_work(a.bits().div_ceil(64))?;
            let mut value = a.clone();
            for bit in (0..exponent.ilog2()).rev() {
                value = product(&value, &value, b)?;
                if exponent & (1 << bit) != 0 {
                    value = product(&value, a, b)?;
                }
            }
            value
        }
        Action::Pow(exponent) => a.pow(exponent),
        Action::ShiftedPower { zeros, exponent } => {
            (a >> zeros).pow(exponent) << (zeros * u64::from(exponent))
        }
        Action::SquareWord(base, exponent) => square_power(base, exponent),
        Action::ScalarWord(base, exponent) => scalar_power(base as usize, exponent),
        Action::SingleBit(bit) => {
            let mut value = BigUint::ZERO;
            value.set_bit(bit, true);
            value
        }
        Action::Sub => a - z,
        Action::Div(divisor) => a.clone() / divisor,
        Action::Mod(divisor) => a % divisor,
        Action::GeneralDiv => a / z,
        Action::GeneralMod => a % z,
        Action::Gcd => {
            let (mut x, mut y) = (a.clone(), z.clone());
            while y != BigUint::ZERO {
                // A nonzero divisor and a strictly smaller remainder keep
                // both widths within the initial joint storage envelope.
                let (_, _, work) = general_division_plan(Operation::Mod, x.bits(), y.bits())?;
                b.charge_work(work)?;
                let next = &x % &y;
                x = y;
                y = next;
            }
            x
        }
        Action::Land => a & z,
        Action::Lor => a | z,
        Action::Xor => a ^ z,
        Action::ShiftLeft(n) => a << n,
        Action::ShiftSecondLeft(n) => z << n,
        Action::ShiftRight(n) => a >> n,
    })
}

// A value in a single value-kernel graph. All large values are normalized
// magnitudes greater than u64::MAX, so a mixed pair cannot compare equal.
#[derive(Clone)]
pub(crate) struct BinaryNat(Magnitude);

#[derive(Clone)]
enum Magnitude {
    Small(u64),
    Big(BigUint),
}

impl BinaryNat {
    pub(crate) fn small(value: u64) -> Self {
        Self(Magnitude::Small(value))
    }
    /// Values up to the scalar formatter boundary used to stay resident
    /// as decimal digits. Keep that lifetime for binary intermediates.
    pub(crate) fn fits_scalar_format(&self) -> bool {
        match &self.0 {
            Magnitude::Small(_) => true,
            Magnitude::Big(n) => n.bits() <= SCALAR_FORMAT_BITS,
        }
    }
    pub(crate) fn as_small(&self) -> Option<u64> {
        match self.0 {
            Magnitude::Small(n) => Some(n),
            _ => None,
        }
    }

    fn operand(&self) -> std::borrow::Cow<'_, BigUint> {
        use std::borrow::Cow;
        match &self.0 {
            Magnitude::Small(n) => Cow::Owned(BigUint::from(*n)),
            Magnitude::Big(n) => Cow::Borrowed(n),
        }
    }

    pub(crate) fn compare(
        &self,
        rhs: &Self,
        budget: &mut Budget,
    ) -> Result<std::cmp::Ordering, ResourceError> {
        use std::cmp::Ordering;
        match (&self.0, &rhs.0) {
            (Magnitude::Small(a), Magnitude::Small(b)) => return Ok(a.cmp(b)),
            (Magnitude::Small(_), _) => return Ok(Ordering::Less),
            (_, Magnitude::Small(_)) => return Ok(Ordering::Greater),
            _ => {}
        }
        let (Magnitude::Big(a), Magnitude::Big(b)) = (&self.0, &rhs.0) else {
            return Err(ResourceError::Invariant);
        };
        budget.charge_work(a.bits().min(b.bits()).div_ceil(32) + 1)?;
        Ok(a.cmp(b))
    }
}

fn keep_binary(result: &BigUint, b: &mut Budget, retained: &mut u64) -> Result<BinaryNat, Error> {
    if let Ok(small) = u64::try_from(result) {
        return Ok(BinaryNat::small(small));
    }
    // Clone the normalized digits, not the possibly larger scratch capacity.
    // The portable envelope covers the minimum allocation and rounding to a
    // machine digit on both targets.
    let limbs = result.bits().div_ceil(32);
    b.charge_work(limbs + 1)?;
    reserve_more(plans::mul(&[8, limbs + 4])?, retained, b)?;
    Ok(BinaryNat(Magnitude::Big(result.clone())))
}

pub(crate) fn parse_binary(
    bytes: &[u8],
    b: &mut Budget,
    retained: &mut u64,
) -> Result<BinaryNat, Error> {
    let (space, work) = parse_plan(bytes.len())?;
    b.charge_work(work)?;
    b.reserve(space)?;
    let result = BigUint::parse_bytes(bytes, 10)
        .ok_or(ResourceError::Invariant.into())
        .and_then(|n| keep_binary(&n, b, retained));
    b.release(space)?;
    result
}

pub(crate) fn binary_arithmetic(
    op: Operation,
    left: &BinaryNat,
    right: &BinaryNat,
    b: &mut Budget,
    retained: &mut u64,
    probe: bool,
) -> Result<BinaryNat, Error> {
    // Both potential u64-to-BigUint temporaries remain covered until drop.
    let mut scratch = 0;
    reserve_more(64, &mut scratch, b)?;
    let result = (|| {
        let a = left.operand();
        let z = right.operand();
        let (ab, bb) = (a.bits(), z.bits());
        // Subtraction compares equal-width operands while choosing between
        // zero and a difference. Borrowed operands have no parsing charge.
        if op == Operation::Sub && ab == bb && ab > 64 {
            b.charge_work(ab.div_ceil(32))?;
        }
        let value = {
            let asymmetric = op == Operation::Mul
                && ab.min(bb) > 0
                && ab.min(bb) <= 1024
                && ab.max(bb) > SCALAR_FORMAT_BITS;
            let plan = if asymmetric {
                // The shorter operand has at most 32 portable digits. This
                // selects a schoolbook leaf even for an asymmetric wide pair.
                let s = plans::add(&[ab.div_ceil(32), bb.div_ceil(32)])?;
                let work = plans::add(&[
                    plans::mul(&[128, ab.min(bb).div_ceil(32) + 2, s + 4])?,
                    plans::mul(&[1024, s + 16])?,
                ])?;
                Ok((Action::Mul, plans::mul(&[576, s + 16])?, work))
            } else {
                operation_plan(op, &a, &z, b)
            };
            // For a wide word power, repeated digit multiplication trades
            // CPU time for a smaller reservation when the square plan cannot fit.
            let (action, space, work) = if op == Operation::Pow
                && ab > 1
                && ab <= 32
                && let Ok(exponent) = u32::try_from(z.as_ref())
                && ab * u64::from(exponent) > SCALAR_FORMAT_BITS
                && !plan.as_ref().is_ok_and(|(_, space, work)| {
                    b.has_work_headroom(*work) && b.has_storage_headroom(*space)
                }) {
                let base = u32::try_from(a.as_ref()).map_err(|_| ResourceError::Invariant)?;
                let limbs = (ab * u64::from(exponent)).div_ceil(32);
                (
                    Action::ScalarWord(base, exponent),
                    plans::mul(&[64, limbs + 4])?,
                    plans::mul(&[64, limbs + 4, u64::from(exponent) + 1])?,
                )
            } else {
                plan?
            };
            if probe {
                // A recursive plan has no up-front price. Use the existing
                // whole-operation estimates for admission only. A demanded
                // computation always pays for the steps it actually reaches.
                let estimate = match action {
                    Action::MeteredPow(e) => plans::wide_base_power(ab, e).map(|(_, w)| w),
                    Action::MeteredMul => {
                        plans::multiply_operands(ab.div_ceil(32), bb.div_ceil(32)).map(|(_, w)| w)
                    }
                    Action::Gcd => {
                        // Each pair of Euclidean steps at least halves the divisor.
                        let width = ab.max(bb);
                        general_division_plan(Operation::Mod, width, width).and_then(
                            |(_, _, step)| plans::add(&[work, plans::mul(&[step, 2 * bb + 1])?]),
                        )
                    }
                    _ => Ok(work),
                };
                // Allow for keeping the normalized output while scratch is live.
                let bytes = space.saturating_mul(2).saturating_add(40);
                if !estimate.is_ok_and(|w| b.probe_fits(w.saturating_add(space), bytes)) {
                    return Err(Error::Deferred);
                }
            }
            b.charge_work(work)?;
            reserve_more(space, &mut scratch, b)?;
            if asymmetric {
                let (long, short) = if ab >= bb { (&*a, &*z) } else { (&*z, &*a) };
                match separated_product(long, short, b)? {
                    Some(value) => value,
                    None => apply(action, &a, &z, b)?,
                }
            } else {
                apply(action, &a, &z, b)?
            }
        };
        keep_binary(&value, b, retained)
    })();
    b.release(scratch)?;
    result
}

/// At the start of each step, the accumulator is the power whose exponent
/// is the already consumed prefix. A bit doubles that exponent and adds
/// one when set, matching the schedule charged by `wide_scalar_power`.
fn square_power(base: u32, exponent: u32) -> BigUint {
    let mut value = BigUint::from(base);
    for bit in (0..exponent.ilog2()).rev() {
        value = &value * &value;
        if exponent & (1 << bit) != 0 {
            value *= base;
        }
    }
    value
}

/// Precondition: the admitted base is at least two and fits in a backend digit.
fn scalar_power(base: usize, exponent: u32) -> BigUint {
    debug_assert!(base >= 2);
    // In the pinned backend, usize multiplication uses a single digit on both
    // supported pointer widths. Every intermediate remains a power of base
    // with exponent at most the original exponent, so the same plan covers it.
    let mut digit = base;
    let mut width = 1;
    while let Some(next) = digit.checked_mul(base) {
        digit = next;
        width += 1;
    }

    let mut value = BigUint::from(base.pow(exponent % width));
    for _ in 0..exponent / width {
        value *= digit;
    }
    value
}

/// Each set bit in `long` contributes one shifted copy of `short`.
/// Disjoint bit ranges add with no carries; overlap abandons this shortcut.
/// The caller has already reserved the full asymmetric multiplication envelope.
fn separated_product(
    long: &BigUint,
    short: &BigUint,
    b: &mut Budget,
) -> Result<Option<BigUint>, Error> {
    let width = short.bits();
    let words = plans::add(&[long.bits(), width])?.div_ceil(32);
    // A successful placement advances at least width bits. Charge each
    // placement for initializing its digit iterator, copying and the carry.
    // A late overlap still leaves all backend fallback work prepaid.
    if width == 0 {
        return Ok(Some(BigUint::from(0u32)));
    }
    let copies = long.bits().div_ceil(width);
    let scan = plans::mul(&[128, words + 4])?;
    let place = plans::mul(&[64, copies, width.div_ceil(32) + 1])?;
    b.charge_work(plans::add(&[scan, place])?)?;
    let length = usize::try_from(words).map_err(|_| ResourceError::Storage)?;
    let mut out = Vec::new();
    out.try_reserve_exact(length)
        .map_err(|_| ResourceError::Allocation)?;
    out.resize(length, 0u32);
    #[cfg(target_pointer_width = "64")]
    let mut cached = [0u32; 32];
    #[cfg(target_pointer_width = "64")]
    let digits = {
        let digits = cached
            .get_mut(..width.div_ceil(32) as usize)
            .ok_or(ResourceError::Invariant)?;
        for (slot, limb) in digits.iter_mut().zip(short.iter_u32_digits()) {
            *slot = limb;
        }
        &*digits
    };
    // Match the backend's physical digits. Its u64 iterator on the 32-bit
    // target assembles pairs while walking the mostly zero long operand.
    #[cfg(target_pointer_width = "64")]
    let (long_digits, word_bits) = (long.iter_u64_digits(), 64);
    #[cfg(target_pointer_width = "32")]
    let (long_digits, word_bits) = (long.iter_u32_digits(), 32);
    let mut next = 0;
    for (i, mut bits) in long_digits.enumerate() {
        while bits != 0 {
            let pos = word_bits * i as u64 + u64::from(bits.trailing_zeros());
            if pos < next {
                return Ok(None);
            }
            next = pos + width;
            let start = (pos / 32) as usize;
            let shift = pos % 32;
            #[cfg(target_pointer_width = "64")]
            append_shifted_words(&mut out[start..], digits, shift as u32);
            #[cfg(target_pointer_width = "32")]
            {
                let mut carry = 0;
                let mut end = start;
                let short_digits = short.iter_u32_digits();
                for word in short_digits {
                    let part = (u64::from(word) << shift) | carry;
                    out[end] |= part as u32;
                    carry = part >> 32;
                    end += 1;
                }
                if carry != 0 {
                    out[end] |= carry as u32
                }
            }
            bits &= bits - 1;
        }
    }
    Ok(Some(BigUint::new(out)))
}

/// Earlier disjoint placements can share the first output word. Every later
/// word starts past the previous placement; its two source limbs determine it.
#[cfg(target_pointer_width = "64")]
fn append_shifted_words(output: &mut [u32], digits: &[u32], shift: u32) {
    output[0] |= digits[0] << shift;
    let n = digits.len();
    if shift == 0 {
        output[1..n].copy_from_slice(&digits[1..]);
    } else {
        let reverse = u32::BITS - shift;
        for (dst, pair) in output[1..n].iter_mut().zip(digits.windows(2)) {
            *dst = (pair[1] << shift) | (pair[0] >> reverse);
        }
        let carry = digits[n - 1] >> reverse;
        if carry != 0 {
            output[n] = carry;
        }
    }
}

#[cfg(test)]
mod tests;
