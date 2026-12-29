//! Private syntax components; ownership and validation boundaries remain in their owners.
pub(crate) mod column;

pub(crate) mod expressions;
pub(crate) mod hash;
pub(crate) mod levels;
pub(crate) mod local_context;
pub(crate) mod names;

pub(crate) fn decimal(mut value: u64, buffer: &mut [u8; 20]) -> &[u8] {
    let mut start = buffer.len();
    loop {
        start -= 1;
        buffer[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            return &buffer[start..];
        }
    }
}
