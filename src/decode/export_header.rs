//! Mandatory lean4export metadata record. This validates one
//! header, not whole-input sequencing. Its producer strings confer no trust.
use crate::decode::record_validation::Findings;
use crate::resource::ResourceError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Cause {
    Framing,
    Metadata,
    UnsupportedField,
    UnsupportedFormat,
    Resource(ResourceError),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Failure {
    pub observed: Findings,
    pub cause: Cause,
}
