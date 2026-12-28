//! One address range per large streaming store. Only the committed
//! prefix consumes Windows commit charge.
use super::StoredExpression;
use crate::resource::ResourceError;
use std::ptr::NonNull;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
};

const ROW: usize = std::mem::size_of::<StoredExpression>();

pub(super) struct Region {
    base: NonNull<StoredExpression>,
    rows: usize,
}

impl Region {
    pub(super) fn reserve(rows: usize) -> Option<Self> {
        // No valid store can exceed either the u32 id space or the
        // profile limit. Reserve addresses for that many rows once.
        let capacity =
            (crate::resource::profile::MANAGED_LIVE_BYTES / ROW as u64).min(1 << 32) as usize;
        let bytes = capacity.checked_mul(ROW)?;
        // SAFETY: Windows chooses a fresh range and owns its page alignment.
        let ptr = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_RESERVE, PAGE_READWRITE) };
        let mut region = Self {
            base: NonNull::new(ptr.cast())?,
            rows: capacity,
        };
        if rows > 0 {
            region.resize(0, rows).ok()?;
        }
        Some(region)
    }

    pub(super) fn resize(&mut self, old: usize, rows: usize) -> Result<(), ResourceError> {
        if rows > self.rows || old > self.rows || rows == 0 || rows == old {
            return Err(ResourceError::Storage);
        }
        if rows < old {
            let start = self.base.as_ptr().wrapping_add(rows);
            // SAFETY: old and rows are chunk boundaries inside this
            // reservation. No live rows remain in the decommitted suffix.
            if unsafe { VirtualFree(start.cast(), (old - rows) * ROW, MEM_DECOMMIT) } == 0 {
                return Err(ResourceError::Allocation);
            }
            return Ok(());
        }
        self.commit(old, rows)
    }

    /// Only the streaming producer may commit new suffix pages. Decommit
    /// still requires an exclusive borrow of the entire reservation.
    pub(super) fn commit(&self, old: usize, rows: usize) -> Result<(), ResourceError> {
        if rows <= old || rows > self.rows {
            return Err(ResourceError::Storage);
        }
        let start = self.base.as_ptr().wrapping_add(old);
        // SAFETY: this nonempty suffix fits wholly in our reservation.
        // A small producer can grow within a partially occupied page.
        // MEM_COMMIT preserves any page already committed, including the
        // prefix of such a page, and never moves the reservation.
        let ptr =
            unsafe { VirtualAlloc(start.cast(), (rows - old) * ROW, MEM_COMMIT, PAGE_READWRITE) };
        if ptr.is_null() {
            return Err(ResourceError::Allocation);
        }
        Ok(())
    }

    pub(super) fn base(&self) -> NonNull<StoredExpression> {
        self.base
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: release the whole original reservation exactly once.
        unsafe { VirtualFree(self.base.as_ptr().cast(), 0, MEM_RELEASE) };
    }
}
