//! Direct indexing in both streaming and renumbered stores.
//!
//! Streaming starts on the heap. At the first chunk boundary, move the
//! initialized prefix once into a contiguous reservation. Further growth
//! extends the mapping. Linux renumbering starts in a reservation immediately,
//! with zeroes for undecoded export rows and alignment gaps.
//!
//! The logical length is the physical length minus the gap. In renumbered
//! mode the gap counts rows below the generated base that are not yet decoded.
//! The limit includes the gap so both modes do the same check on append.
use super::super::StoredExpression;
#[cfg(target_os = "linux")]
use super::region::Region;
#[cfg(windows)]
use super::windows::Region;
use crate::resource::{Budget, ResourceError};
use std::alloc::{Layout, alloc, dealloc, realloc};
use std::ptr::NonNull;

pub(in crate::syntax::expressions) struct Nodes {
    // Invariant: `ptr` addresses `cap` rows owned by this value (allocated from
    // the global allocator with `layout(cap)` when `region` is None, or inside
    // the region's reservation otherwise); rows `0..len` are initialized and
    // `len <= cap`. A dangling `ptr` has `cap == 0`.
    ptr: NonNull<StoredExpression>,
    len: usize,
    cap: usize,
    /// Charged capacity, excluding gaps.
    logical: usize,
    /// Physical length minus logical length (zero in streaming mode).
    gap: usize,
    /// `logical + gap`: the physical length admitted without growing.
    limit: usize,
    region: Option<Region>,
}

// SAFETY: `Nodes` exclusively owns its rows, like `Vec<StoredExpression>`; the
// raw pointer is never shared outside a borrow of `self`.
unsafe impl Send for Nodes {}
// SAFETY: shared access only reads initialized rows.
unsafe impl Sync for Nodes {}

impl Default for Nodes {
    fn default() -> Self {
        Self {
            ptr: NonNull::dangling(),
            len: 0,
            cap: 0,
            logical: 0,
            gap: 0,
            limit: 0,
            region: None,
        }
    }
}

fn layout(rows: usize) -> Result<Layout, ResourceError> {
    Layout::array::<StoredExpression>(rows).map_err(|_| ResourceError::Allocation)
}

impl Nodes {
    /// Renumbered mode: rows `0..len` of `region` are readable (zero until
    /// written), and generated rows are pushed from `len`. None of them is
    /// decoded yet, so the logical length is zero.
    #[cfg(target_os = "linux")]
    pub(in crate::syntax::expressions) fn in_region(region: Region, len: usize) -> Option<Self> {
        let cap = region.rows();
        if len > cap {
            return None;
        }
        Some(Self {
            ptr: region.base(),
            len,
            cap,
            logical: 0,
            gap: len,
            limit: len,
            region: Some(region),
        })
    }
    #[cfg(target_os = "linux")]
    pub(in crate::syntax::expressions) fn region_mut(&mut self) -> Option<&mut Region> {
        self.region.as_mut()
    }
    #[cfg(target_os = "linux")]
    pub(in crate::syntax::expressions) fn region(&self) -> Option<&Region> {
        self.region.as_ref()
    }
    #[inline(always)]
    pub(in crate::syntax::expressions) fn limit(&self) -> usize {
        self.limit
    }
    #[inline(always)]
    pub(in crate::syntax::expressions) fn len(&self) -> usize {
        self.len
    }
    /// Physical length minus the logical length a streaming store would have.
    #[inline(always)]
    pub(in crate::syntax::expressions) fn gap(&self) -> usize {
        self.gap
    }
    /// A renumbered export row below the physical length was written: the
    /// logical length grows by one and the physical length does not.
    #[inline(always)]
    pub(in crate::syntax::expressions) fn exported(&mut self) {
        self.gap -= 1;
        self.limit -= 1;
    }
    #[inline(always)]
    pub(in crate::syntax::expressions) fn get(&self, index: usize) -> Option<&StoredExpression> {
        if index < self.len {
            // SAFETY: index < len <= cap, and rows below len are initialized.
            Some(unsafe { &*self.ptr.as_ptr().add(index) })
        } else {
            None
        }
    }
    /// Append after `has_room`/`grow` admitted the logical length. Physical
    /// room is checked here: a renumbered reservation is sized so that the
    /// storage limit is reached first. Streaming always covers logical capacity.
    #[inline(always)]
    pub(in crate::syntax::expressions) fn push(&mut self, node: StoredExpression) {
        assert!(self.len < self.cap, "node capacity reserved before push");
        // SAFETY: len < cap; the row is within the owned allocation.
        unsafe { self.ptr.as_ptr().add(self.len).write(node) };
        self.len += 1;
    }
    pub(in crate::syntax::expressions) fn trim(
        &mut self,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        debug_assert_eq!(self.gap, 0);
        debug_assert_eq!(self.cap, self.logical);
        self.logical = super::trim_capacity(b, self.len, self.logical, |rows| {
            let region = self.region.as_mut().ok_or(ResourceError::Invariant)?;
            region.resize(self.cap, rows)?;
            self.ptr = region.base();
            self.cap = rows;
            Ok(())
        })?;
        self.limit = self.logical;
        Ok(())
    }
    pub(in crate::syntax::expressions) fn truncate(&mut self, len: usize) {
        if len < self.len {
            self.len = len;
        }
    }
    /// No change to ownership or accessible rows on failure.
    fn extend(&mut self, rows: usize) -> Result<(), ResourceError> {
        if rows <= self.cap {
            return Ok(());
        }
        if let Some(region) = &mut self.region {
            region.resize(self.cap, rows)?;
            self.ptr = region.base();
            self.cap = rows;
            return Ok(());
        }
        if rows < super::CHUNK {
            return self.reallocate(rows);
        }
        let region = Region::reserve(rows).ok_or(ResourceError::Allocation)?;
        let ptr = region.base();
        if self.cap != 0 {
            let old = layout(self.cap)?;
            // SAFETY: the fresh mapping covers at least rows > cap >= len
            // slots. Only the initialized prefix is copied. The old allocation
            // is exclusively owned, from the global allocator with this layout.
            unsafe {
                self.ptr
                    .as_ptr()
                    .copy_to_nonoverlapping(ptr.as_ptr(), self.len);
                dealloc(self.ptr.as_ptr().cast(), old);
            }
        }
        self.ptr = ptr;
        self.cap = rows;
        self.region = Some(region);
        Ok(())
    }

    fn reallocate(&mut self, rows: usize) -> Result<(), ResourceError> {
        let new = layout(rows)?;
        let ptr = if self.cap == 0 {
            // SAFETY: the layout has a nonzero size.
            unsafe { alloc(new) }
        } else {
            // SAFETY: ptr was allocated with layout(cap) by this allocator and
            // the new size is nonzero and fits isize (Layout::array checked it).
            unsafe { realloc(self.ptr.as_ptr().cast(), layout(self.cap)?, new.size()) }
        };
        self.ptr = NonNull::new(ptr.cast()).ok_or(ResourceError::Allocation)?;
        self.cap = rows;
        Ok(())
    }
}

impl Drop for Nodes {
    fn drop(&mut self) {
        if self.region.is_some() || self.cap == 0 {
            return; // The region unmaps itself.
        }
        if let Ok(layout) = layout(self.cap) {
            // SAFETY: ptr was allocated with this layout and is freed once.
            unsafe { dealloc(self.ptr.as_ptr().cast(), layout) };
        }
    }
}

impl std::ops::Index<usize> for Nodes {
    type Output = StoredExpression;
    #[inline(always)]
    fn index(&self, index: usize) -> &StoredExpression {
        self.get(index).expect("node index in range")
    }
}

impl std::ops::IndexMut<usize> for Nodes {
    #[inline(always)]
    fn index_mut(&mut self, index: usize) -> &mut StoredExpression {
        assert!(index < self.len, "node index in range");
        // SAFETY: index < len <= cap; `&mut self` makes the borrow exclusive.
        unsafe { &mut *self.ptr.as_ptr().add(index) }
    }
}

/// Whether a physical length of `required` rows fits without growing.
#[inline(always)]
pub(in crate::syntax::expressions) fn has_room(nodes: &Nodes, required: usize) -> bool {
    required <= nodes.limit()
}

/// Translate the physical frontier to its streaming equivalent before charging.
#[inline(never)]
pub(in crate::syntax::expressions) fn grow(
    budget: &mut Budget,
    nodes: &mut Nodes,
    required: usize,
) -> Result<(), ResourceError> {
    let logical_required = required
        .checked_sub(nodes.gap)
        .ok_or(ResourceError::Invariant)?;
    let logical = super::grow_capacity(budget, nodes.logical, logical_required, |capacity| {
        nodes.extend(capacity)
    })?;
    nodes.logical = logical;
    nodes.limit = logical + nodes.gap;
    Ok(())
}
