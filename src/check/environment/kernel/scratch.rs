//! Kernel-owned temporary buffers, empty between uses. May retain the
//! pool with its graph in one State; no live cursor or borrowed view survives.
//! The logical capacity is charged while active, pooled or retained.
//! Only `Kernel::scratch_room` may grow it; mutable
//! vector access is for writes after admission, and non-growing operations.
use std::ops::{Deref, DerefMut};

#[derive(Default)]
pub(super) struct Scratch {
    pub(super) values: Vec<u32>,
    pub(super) slots: usize,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Scratch>() == 32);

impl Deref for Scratch {
    type Target = Vec<u32>;
    fn deref(&self) -> &Self::Target {
        &self.values
    }
}
impl DerefMut for Scratch {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}
impl<'a> IntoIterator for &'a Scratch {
    type Item = &'a u32;
    type IntoIter = std::slice::Iter<'a, u32>;
    fn into_iter(self) -> Self::IntoIter {
        self.values.iter()
    }
}
impl<'a> IntoIterator for &'a mut Scratch {
    type Item = &'a mut u32;
    type IntoIter = std::slice::IterMut<'a, u32>;
    fn into_iter(self) -> Self::IntoIter {
        self.values.iter_mut()
    }
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    Scratch => 32,
}

use super::*;
impl Kernel<'_, '_, '_> {
    /// Admit a buffer's new logical layout while its old layout remains owned.
    /// Reused physical capacity does not affect charges. A failed allocator
    /// reservation is undone here; every successful payload reservation stays
    /// with exactly this buffer until replacement, explicit disposal or final
    /// whole-attempt retirement.
    #[inline]
    pub(super) fn scratch_room(&mut self, v: &mut Scratch, extra: usize) -> R<()> {
        let needed = v.len().checked_add(extra).ok_or(ResourceError::Counter)?;
        if needed <= v.slots {
            return Ok(());
        }
        self.scratch_grow(v, needed)
    }
    /// Keep allocation/admission code off the already-admitted reuse path.
    /// The requested layout and all charge/cleanup ordering are unchanged.
    #[cold]
    fn scratch_grow(&mut self, v: &mut Scratch, needed: usize) -> R<()> {
        let slots = needed
            .max(8)
            .checked_next_power_of_two()
            .ok_or(ResourceError::Counter)?;
        let bytes = slots
            .checked_mul(crate::resource::charged::bytes::<u32>())
            .ok_or(ResourceError::Counter)?;
        let old = (v.slots * crate::resource::charged::bytes::<u32>()) as u64;
        charge_bytes(self.b, &mut self.reserved, bytes)?;
        if v.capacity() < slots {
            let extra = slots - v.len();
            if v.values.try_reserve_exact(extra).is_err() {
                let bytes = bytes as u64;
                let remaining = self
                    .reserved
                    .checked_sub(bytes)
                    .ok_or(ResourceError::Invariant)?;
                self.b.release(bytes)?;
                self.reserved = remaining;
                return Err(alloc_failed());
            }
        }
        let remaining = self
            .reserved
            .checked_sub(old)
            .ok_or(ResourceError::Invariant)?;
        self.b.release(old)?;
        self.reserved = remaining;
        v.slots = slots;
        Ok(())
    }
    /// Return a still-charged buffer to the pool, or free it before releasing
    /// its payload reservation. The fixed pool-container bound is in `init`.
    #[inline]
    pub(super) fn recycle(&mut self, v: Scratch) -> Result<(), ResourceError> {
        let n = self.graph.scratch.len();
        if n < 64 && n < self.graph.scratch.capacity() {
            self.graph.scratch.push(v);
            return Ok(());
        }
        self.recycle_slow(v)
    }
    /// Pool growth and disposal retain their existing admission/error order;
    /// already-allocated pool slots need neither allocator nor release code.
    #[cold]
    fn recycle_slow(&mut self, v: Scratch) -> Result<(), ResourceError> {
        if self.graph.scratch.len() < 64 && spare(&mut self.graph.scratch, 1).is_ok() {
            self.graph.scratch.push(v);
            return Ok(());
        }
        let bytes = (v.slots * crate::resource::charged::bytes::<u32>()) as u64;
        drop(v);
        let remaining = self
            .reserved
            .checked_sub(bytes)
            .ok_or(ResourceError::Invariant)?;
        self.b.release(bytes)?;
        self.reserved = remaining;
        Ok(())
    }
    /// Complete every disposal even after failure. An internal cleanup error
    /// dominates local/resource incompletion, while an existing internal
    /// operation error retains its original precedence.
    #[inline(always)]
    pub(super) fn scratch_finish<T, const N: usize>(
        &mut self,
        mut result: R<T>,
        buffers: [Scratch; N],
    ) -> R<T> {
        for buffer in buffers {
            if let Err(error) = self.recycle(buffer) {
                let internal = matches!(result, Err(KErr::Resource(e)) if
                    e.failure_report().outcome == crate::resource::failure::FailureOutcome::InternalError);
                if !internal {
                    result = Err(error.into());
                }
            }
        }
        result
    }
}
