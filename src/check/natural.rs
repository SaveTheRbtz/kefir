//! Checked operations on machine-sized and arbitrary-precision naturals.
//! Input is canonical decimal storage from Expressions, never raw JSON text.
use crate::resource::{Budget, ResourceError};
use num_bigint::BigUint;

mod arithmetic;
mod plans;
pub(crate) use arithmetic::{BinaryNat, Operation, binary_arithmetic, parse_binary};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Error {
    Resource(ResourceError),
    Unsupported,
    Deferred,
}
impl From<ResourceError> for Error {
    fn from(value: ResourceError) -> Self {
        Self::Resource(value)
    }
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<BigUint>() == 24);
const SCALAR_FORMAT_BITS: u64 = 2016;
