//! Natural-literal representation and exact arithmetic helpers.

use super::*;

pub(super) fn binary_error(error: crate::check::natural::Error) -> KErr {
    match error {
        crate::check::natural::Error::Resource(e) => KErr::Resource(e),
        crate::check::natural::Error::Unsupported => KErr::LiteralArithmetic,
        crate::check::natural::Error::Deferred => KErr::Abort,
    }
}

pub(super) fn nat_small(
    op: Operation,
    x: u64,
    y: u64,
    k: &mut Kernel<'_, '_, '_>,
) -> R<Option<u64>> {
    use Operation::*;
    Ok(match op {
        Add => x.checked_add(y),
        Mul => x.checked_mul(y),
        Sub => Some(x.saturating_sub(y)),
        Div => Some(x.checked_div(y).unwrap_or(0)),
        Mod => Some(if y == 0 { x } else { x % y }),
        Pow => u32::try_from(y).ok().and_then(|y| x.checked_pow(y)),
        Land => Some(x & y),
        Lor => Some(x | y),
        Xor => Some(x ^ y),
        ShiftRight => Some(if y >= 64 { 0 } else { x >> y }),
        ShiftLeft => {
            if x == 0 {
                Some(0)
            } else if y < 64 && x <= (u64::MAX >> y) {
                Some(x << y)
            } else {
                None
            }
        }
        Gcd => {
            let (mut a, mut b) = (x, y);
            while b != 0 {
                k.step()?;
                let next = a % b;
                a = b;
                b = next;
            }
            Some(a)
        }
    })
}
