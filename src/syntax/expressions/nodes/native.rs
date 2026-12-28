//! Direct indexing in both streaming and renumbered stores.
//!
//! The parallel reader reserves one stable address range before decoding.
//! Serial readers start on the heap and promote to a private mapping at
//! the first chunk boundary. Linux renumbering starts in a reservation,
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
use std::sync::Arc;

/// Every publication shares this mapping. Only the producer owns capacity.
/// The last remaining handle releases the mapping.
struct Publication {
    region: Region,
}

// SAFETY: the mapping is moved or unmapped only under unique ownership.
// Each reader sees only its initialized prefix. The producer can write
// only past the longest such prefix, including when it commits more pages.
unsafe impl Send for Publication {}
// SAFETY: every shared mapping reference obeys that same disjoint split.
unsafe impl Sync for Publication {}

pub(in crate::syntax::expressions) struct Nodes {
    // Invariant: `ptr` addresses `cap` rows owned by this value (allocated from
    // the global allocator with `layout(cap)` when neither mapping is present,
    // or inside the private or shared region); rows `0..len` are initialized and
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
    published: Option<Arc<Publication>>,
    /// The reader's own length or the longest prefix ever published by
    /// this writer. No shared mutable frontier.
    sealed: usize,
    /// False for renumbered stores and frozen readers.
    streaming: bool,
    /// A proof repair reads its immutable prefix directly and numbers its
    /// private append-only store from `len`. No suffix aliases the producer.
    tail: Option<Box<Nodes>>,
}

// SAFETY: exclusive ownership except for the immutable published prefix.
// Its Arc keeps the reservation alive even if the producer is dropped first.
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
            published: None,
            sealed: 0,
            streaming: true,
            tail: None,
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
            published: None,
            sealed: 0,
            streaming: false,
            tail: None,
        })
    }
    /// Start a forward parallel check before admitting any rows. This is
    /// the only opportunity to reserve space. Even the first publication
    /// must leave the writer's address unchanged.
    pub(in crate::syntax::expressions) fn reserve_source(&mut self, b: &mut Budget) -> Option<()> {
        if !self.streaming || self.cap != 0 || self.published.is_some() || self.region.is_some() {
            return None;
        }
        #[cfg(target_os = "linux")]
        let rows = Region::publication_limit()?;
        #[cfg(windows)]
        let rows = 0;
        let region = Region::reserve(rows)?;
        b.reserve(size_of::<Publication>() as u64 + 16).ok()?;
        self.ptr = region.base();
        self.published = Some(Arc::new(Publication { region }));
        Some(())
    }
    pub(in crate::syntax::expressions) fn freeze(&mut self, b: &mut Budget) -> Option<Self> {
        if !self.streaming || self.len == 0 || self.published.is_none() {
            return None;
        }
        b.charge_work(1).ok()?;
        self.sealed = self.len;
        Some(Self {
            ptr: self.ptr,
            len: self.len,
            cap: self.len,
            logical: self.len,
            gap: 0,
            limit: self.len,
            region: None,
            published: self.published.clone(),
            sealed: self.len,
            streaming: false,
            tail: None,
        })
    }
    pub(in crate::syntax::expressions) fn repair_prefix(
        &self,
        end: usize,
        b: &mut Budget,
    ) -> Result<Self, ResourceError> {
        let owner = self.published.as_ref().ok_or(ResourceError::Invariant)?;
        if end > self.sealed || self.tail.is_some() {
            return Err(ResourceError::Invariant);
        }
        b.charge_work(1)?;
        b.reserve(size_of::<Self>() as u64)?;
        Ok(Self {
            ptr: self.ptr,
            len: end,
            cap: end,
            logical: end,
            gap: 0,
            limit: end,
            region: None,
            published: Some(Arc::clone(owner)),
            sealed: end,
            streaming: false,
            tail: Some(Box::default()),
        })
    }
    pub(in crate::syntax::expressions) fn retire_repair(
        self,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        let rows = self.tail.as_ref().ok_or(ResourceError::Invariant)?.logical;
        let bytes = (rows as u64)
            .checked_mul(crate::resource::charged::bytes::<StoredExpression>() as u64)
            .and_then(|n| n.checked_add(size_of::<Self>() as u64))
            .ok_or(ResourceError::Counter)?;
        drop(self);
        b.release(bytes)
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
        self.len + self.tail.as_ref().map_or(0, |tail| tail.len)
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
            self.tail.as_ref()?.get_private(index - self.len)
        }
    }
    fn get_private(&self, i: usize) -> Option<&StoredExpression> {
        if i >= self.len {
            return None;
        }
        // SAFETY: the private tail owns every initialized row below len.
        Some(unsafe { &*self.ptr.as_ptr().add(i) })
    }
    /// Append after `has_room`/`grow` admitted the logical length. Physical
    /// room is checked here: a renumbered reservation is sized so that the
    /// storage limit is reached first. Streaming always covers logical capacity.
    #[inline(always)]
    pub(in crate::syntax::expressions) fn push(&mut self, node: StoredExpression) {
        if self.len == self.cap
            && let Some(tail) = &mut self.tail
        {
            return tail.push_reserved(node);
        }
        self.push_reserved(node);
    }
    #[inline(always)]
    fn push_reserved(&mut self, node: StoredExpression) {
        assert!(self.len < self.cap, "node capacity reserved before push");
        // SAFETY: len < cap excludes the reader. Truncation cannot cross
        // the publication frontier, so this slot belongs to the producer.
        unsafe { self.ptr.as_ptr().add(self.len).write(node) };
        self.len += 1;
    }
    pub(in crate::syntax::expressions) fn truncate(&mut self, len: usize) {
        if len < self.len {
            assert!(len >= self.sealed, "truncate of published nodes");
            self.len = len;
        } else if let Some(tail) = &mut self.tail {
            tail.len = tail.len.min(len - self.len);
        }
    }
    /// No change to ownership or accessible rows on failure.
    fn extend(&mut self, rows: usize) -> Result<(), ResourceError> {
        if rows <= self.cap {
            return Ok(());
        }
        if let Some(owner) = &self.published {
            if !self.streaming {
                return Err(ResourceError::Invariant);
            }
            let region = &owner.region;
            #[cfg(target_os = "linux")]
            if rows > region.rows() {
                return Err(ResourceError::Storage);
            }
            #[cfg(windows)]
            region.extend(self.cap, rows)?;
            self.cap = rows;
            return Ok(());
        }
        if let Some(region) = &mut self.region {
            region.extend(self.cap, rows)?;
            self.ptr = region.base();
            self.cap = rows;
            return Ok(());
        }
        if rows < super::CHUNK {
            return self.reallocate(rows);
        }
        self.move_to_region(rows)?;
        self.cap = rows;
        Ok(())
    }

    /// Transfer ownership without changing the logical capacity. During
    /// publication the reserved address space can far exceed that capacity.
    fn move_to_region(&mut self, rows: usize) -> Result<(), ResourceError> {
        assert!(self.published.is_none() && self.region.is_none() && rows >= self.cap);
        let region = Region::reserve(rows).ok_or(ResourceError::Allocation)?;
        let ptr = region.base();
        if self.cap != 0 {
            let old = layout(self.cap)?;
            // SAFETY: the fresh mapping covers at least rows >= cap >= len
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
        if self.region.is_some() || self.published.is_some() || self.cap == 0 {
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
        if index >= self.len {
            return self
                .tail
                .as_mut()
                .expect("node index in range")
                .private_mut(index - self.len);
        }
        self.private_mut(index)
    }
}

impl Nodes {
    fn private_mut(&mut self, index: usize) -> &mut StoredExpression {
        assert!(index < self.len, "node index in range");
        assert!(index >= self.sealed, "mutation of published node");
        // SAFETY: index < len <= cap and outside the shared prefix.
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
    if let Some(tail) = &mut nodes.tail {
        grow_private(budget, tail, required.saturating_sub(nodes.len))?;
        nodes.limit = nodes
            .len
            .checked_add(tail.limit)
            .ok_or(ResourceError::Counter)?;
        return Ok(());
    }
    grow_private(budget, nodes, required)
}

fn grow_private(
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

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use super::super::CHUNK;
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    fn row(header: u32) -> StoredExpression {
        StoredExpression {
            header,
            fields: [0; 2],
            loose: 0,
        }
    }

    #[test]
    fn stable_prefix_during_growth_and_after_join() {
        let mut budget = Budget::new();
        let mut child = Budget::new();
        let mut writer = Nodes::default();
        writer.reserve_source(&mut budget).unwrap();
        let original = writer.ptr;
        grow(&mut budget, &mut writer, CHUNK).unwrap();
        writer.push(row(7));
        let mut reader = writer.freeze(&mut child).unwrap();
        assert!(child.snapshot().live_capacity_bytes < 1024);
        let base = reader.ptr;
        assert_eq!(base, original);
        assert_eq!(base, writer.ptr);
        assert!(reader.freeze(&mut child).is_none());
        assert!(grow(&mut child, &mut reader, 2).is_err());
        assert!(catch_unwind(AssertUnwindSafe(|| writer[0] = row(9))).is_err());
        assert!(catch_unwind(AssertUnwindSafe(|| writer.truncate(0))).is_err());
        assert!(catch_unwind(AssertUnwindSafe(|| reader[0] = row(9))).is_err());
        std::thread::scope(|s| {
            s.spawn(move || {
                assert_eq!(reader[0].header, 7);
                assert!(reader.get(1).is_none());
            });
            grow(&mut budget, &mut writer, CHUNK + 1).unwrap();
            assert_eq!(base, writer.ptr);
            for i in 1..=CHUNK {
                writer.push(row(i as u32));
            }
            writer[1] = row(11);
            writer.truncate(2);
        });
        assert_eq!(writer[0].header, 7);
        assert_eq!(writer[1].header, 11);
        assert!(catch_unwind(AssertUnwindSafe(|| writer.truncate(0))).is_err());
        writer.truncate(1);
        writer.push(row(13));
        assert!(writer.reserve_source(&mut budget).is_none());
        assert_eq!(writer[1].header, 13);
    }

    #[test]
    fn small_store_reuses_one_mapping_and_respects_each_frontier() {
        let mut budget = Budget::new();
        let mut child = Budget::new();
        let mut writer = Nodes::default();
        writer.reserve_source(&mut budget).unwrap();
        let original = writer.ptr;
        assert!(writer.freeze(&mut child).is_none());
        grow(&mut budget, &mut writer, 1).unwrap();
        writer.push(row(1));
        let old = writer.freeze(&mut child).unwrap();
        let first = child.snapshot();
        assert_eq!(first.peak_live_capacity_bytes, 0);
        assert_eq!(original, old.ptr);
        grow(&mut budget, &mut writer, 9).unwrap();
        writer.push(row(2));
        let new = writer.freeze(&mut child).unwrap();
        assert_eq!(
            child.snapshot().live_capacity_bytes,
            first.live_capacity_bytes
        );
        assert_eq!(old.ptr, new.ptr);
        assert!(old.get(1).is_none());
        assert_eq!(new[1].header, 2);
        assert!(new.get(2).is_none());
        assert!(catch_unwind(AssertUnwindSafe(|| writer[1] = row(3))).is_err());
        drop(new);
        assert!(catch_unwind(AssertUnwindSafe(|| writer.truncate(1))).is_err());
        // Retaining a reader keeps the allocation alive even if the writer exits.
        drop(writer);
        assert_eq!(old[0].header, 1);
    }

    #[test]
    fn failed_freeze_keeps_the_private_store_usable() {
        let mut budget = Budget::new();
        let mut writer = Nodes::default();
        grow(&mut budget, &mut writer, 1).unwrap();
        writer.push(row(7));
        let mut full = Budget::new();
        full.reserve(crate::resource::profile::MANAGED_LIVE_BYTES)
            .unwrap();
        assert!(Nodes::default().reserve_source(&mut full).is_none());
        assert!(writer.freeze(&mut full).is_none());
        grow(&mut budget, &mut writer, CHUNK).unwrap();
        assert!(writer.freeze(&mut full).is_none());
        writer[0] = row(11);
        assert_eq!(writer[0].header, 11);
        #[cfg(target_os = "linux")]
        {
            let region = Region::reserve(CHUNK).unwrap();
            let mut gaps = Nodes::in_region(region, CHUNK).unwrap();
            assert!(gaps.freeze(&mut budget).is_none());
        }
    }
}
