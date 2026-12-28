//! One writer, one stable address range. The owner and a sealed view
//! have independent bounds. A borrowed worker prefix owns no capacity.
use crate::resource::{Budget, ResourceError, charged::Charged};
use ResourceError::{Allocation, Invariant};
use std::{
    marker::PhantomData,
    ops::{Index, IndexMut, Range, RangeFrom},
    ptr::NonNull,
    sync::Arc,
};

struct Space {
    #[cfg(any(target_os = "linux", windows))]
    base: NonNull<u8>,
    bytes: usize,
}
// SAFETY: the address and reservation size do not change. Space owns the
// reservation and releases it only after all handles are gone. All access
// to initialized values is mediated by the typed column and its cut.
unsafe impl Send for Space {}
// SAFETY: shared references never move, shrink or write to the reservation.
// Windows can additionally commit a disjoint range beyond the cut.
unsafe impl Sync for Space {}
#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn mmap(
        p: *mut std::ffi::c_void,
        n: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut std::ffi::c_void;
    fn munmap(p: *mut std::ffi::c_void, n: usize) -> i32;
}
#[cfg(windows)]
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
};

impl Space {
    #[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
    fn reserve<T>() -> Result<Self, ResourceError> {
        if size_of::<T>() == 0 || align_of::<T>() > 4096 {
            return Err(Invariant);
        }
        let rows =
            (crate::resource::profile::MANAGED_LIVE_BYTES / (size_of::<T>() as u64)).min(1 << 32);
        let bytes = usize::try_from(rows)
            .ok()
            .and_then(|r| r.checked_mul(size_of::<T>()))
            .filter(|&n| n <= isize::MAX as usize)
            .ok_or(Allocation)?;
        #[cfg(target_os = "linux")]
        // SAFETY: anonymous, fresh OS-selected range. No physical commitment on reservation.
        let ptr =
            unsafe { mmap(std::ptr::null_mut(), bytes, 3, 0x22 | 0x4000, -1, 0) }.cast::<u8>();
        #[cfg(windows)]
        // SAFETY: a fresh, page-aligned reservation. Commit precedes each extension.
        let ptr = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_RESERVE, PAGE_READWRITE) }
            .cast::<u8>();
        if ptr as isize == -1 {
            return Err(Allocation);
        }
        let base = NonNull::new(ptr).ok_or(Allocation)?;
        #[cfg(all(
            feature = "cache-stats",
            target_os = "linux",
            target_pointer_width = "64"
        ))]
        crate::cache_stats::scheduler::region(base.as_ptr().cast::<T>(), bytes);
        Ok(Self { base, bytes })
    }
    fn allow<T>(&self, old: usize, n: usize) -> Result<(), ResourceError> {
        if old > n || n > self.bytes / size_of::<T>() {
            return Err(ResourceError::Storage);
        }
        #[cfg(windows)]
        if n > old {
            let ptr = self.base.as_ptr().wrapping_add(old * size_of::<T>());
            // SAFETY: extension is in this reservation. Recommitting the partial page
            // does not change its contents.
            if unsafe {
                VirtualAlloc(
                    ptr.cast(),
                    (n - old) * size_of::<T>(),
                    MEM_COMMIT,
                    PAGE_READWRITE,
                )
            }
            .is_null()
            {
                return Err(Allocation);
            }
        }
        Ok(())
    }
}
impl Drop for Space {
    fn drop(&mut self) {
        #[cfg(all(
            feature = "cache-stats",
            target_os = "linux",
            target_pointer_width = "64"
        ))]
        crate::cache_stats::scheduler::region(self.base.as_ptr(), 0);
        // SAFETY: only the last owner releases the original complete mapping.
        #[cfg(target_os = "linux")]
        unsafe {
            munmap(self.base.as_ptr().cast(), self.bytes);
        }
        #[cfg(windows)]
        unsafe {
            VirtualFree(self.base.as_ptr().cast(), 0, MEM_RELEASE);
        }
    }
}

enum Storage<T> {
    #[cfg_attr(
        not(any(target_os = "linux", all(windows, target_pointer_width = "64"))),
        expect(dead_code)
    )]
    Mapped(Arc<Space>),
    Heap(Vec<T>),
    /// Private rows after a fixed, borrowed prefix. Only these rows are
    /// allocated by the repair, and their IDs begin at the prefix length.
    Repair(Vec<T>),
}
struct Owner<T> {
    storage: Storage<T>,
    cap: usize,
    cut: usize,
}
pub(crate) struct Column<'a, T> {
    ptr: NonNull<T>,
    /// Number of contiguous initialized rows at ptr. A repair keeps its
    /// appended rows in a separate vector, never over the producer's data.
    len: usize,
    owner: Option<Box<Owner<T>>>,
    keep: Option<Arc<Space>>,
    lifetime: PhantomData<&'a [T]>,
}
// SAFETY: one mutable suffix, immutable prefix, and the mapping stays alive
// until the last owner drops. Nonowning views are tied to a borrow.
unsafe impl<T: Send + Sync> Send for Column<'_, T> {}
unsafe impl<T: Sync> Sync for Column<'_, T> {}
impl<T> Default for Column<'_, T> {
    fn default() -> Self {
        Self {
            ptr: NonNull::dangling(),
            len: 0,
            owner: None,
            keep: None,
            lifetime: PhantomData,
        }
    }
}
impl<T> Column<'_, T> {
    const OWNER_BYTES: u64 = size_of::<Owner<T>>() as u64;
    const GROW_OVERHEAD: u64 = Self::OWNER_BYTES
        + if cfg!(any(
            target_os = "linux",
            all(windows, target_pointer_width = "64")
        )) {
            // Space plus the Arc's two reference counts.
            size_of::<Space>() as u64 + 16
        } else {
            0
        };

    /// Outstanding charges owned by this column. Borrowed and frozen
    /// handles add no capacity. A repair owns only its private suffix.
    pub(crate) fn allocation(&self) -> u64
    where
        T: Charged,
    {
        let Some(o) = &self.owner else { return 0 };
        let overhead = match &o.storage {
            Storage::Repair(_) | Storage::Heap(_) => Self::OWNER_BYTES,
            _ => Self::GROW_OVERHEAD,
        };
        // Both charges were admitted by the same bounded storage ledger.
        overhead + o.cap as u64 * T::BYTES as u64
    }
    #[inline]
    fn tail(&self) -> Option<&Vec<T>> {
        match &self.owner.as_ref()?.storage {
            Storage::Repair(v) => Some(v),
            _ => None,
        }
    }
    #[inline(always)]
    pub(crate) fn len(&self) -> usize {
        self.len + self.tail().map_or(0, Vec::len)
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0 && self.tail().is_none_or(Vec::is_empty)
    }
    pub(crate) fn capacity(&self) -> usize {
        self.owner.as_ref().map_or(0, |x| x.cap)
    }
    pub(crate) fn prefix(&self, end: usize) -> Result<Column<'_, T>, ResourceError> {
        if end > self.len {
            return Err(Invariant);
        }
        Ok(Column {
            ptr: self.ptr,
            len: end,
            owner: None,
            keep: None,
            lifetime: PhantomData,
        })
    }
    #[inline(always)]
    pub(crate) fn get(&self, i: usize) -> Option<&T> {
        if i >= self.len {
            return self.tail()?.get(i - self.len);
        }
        // SAFETY: live initialized row, below this handle's immutable frontier.
        Some(unsafe { self.ptr.as_ptr().add(i).as_ref().unwrap() })
    }
    pub(crate) fn last(&self) -> Option<&T> {
        self.get(self.len().checked_sub(1)?)
    }
    #[inline(always)]
    pub(crate) fn range(&self, r: Range<usize>) -> Option<&[T]> {
        if r.start > r.end {
            return None;
        }
        if r.end > self.len {
            // Every payload is published as one span. Never manufacture a
            // slice across the boundary of two distinct allocations.
            return self
                .tail()?
                .get(r.start.checked_sub(self.len)?..r.end - self.len);
        }
        // SAFETY: both endpoints lie in the same retained allocation.
        Some(unsafe { std::slice::from_raw_parts(self.ptr.as_ptr().add(r.start), r.len()) })
    }
    pub(crate) fn owned(&mut self) -> Result<&mut Self, ResourceError> {
        if self.len != 0 && self.owner.is_none() {
            return Err(Invariant);
        }
        Ok(self)
    }
    pub(crate) fn range_mut(&mut self, i: usize) -> Option<&mut [T]> {
        if self.tail().is_some() {
            let Storage::Repair(v) = &mut self.owner.as_mut()?.storage else {
                return None;
            };
            return v.get_mut(i.checked_sub(self.len)?..);
        }
        if i > self.len || self.owner.as_ref().is_none_or(|o| o.cap == 0 || i < o.cut) {
            return if i == self.len { Some(&mut []) } else { None };
        }
        // SAFETY: never covers exposed rows. Other handles see at most cut.
        Some(unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr().add(i), self.len - i) })
    }
    pub(crate) fn truncate(&mut self, n: usize) {
        if n >= self.len {
            if let Some(owner) = &mut self.owner
                && let Storage::Repair(v) = &mut owner.storage
            {
                v.truncate(n - self.len);
            }
            return;
        }
        let o = self.owner.as_mut().unwrap();
        assert!(n >= o.cut && o.cap > 0);
        self.len = n;
    }
    /// Contiguous rows, excluding any private repair suffix.
    #[inline]
    pub(crate) fn base(&self) -> &[T] {
        self.range(0..self.len).unwrap()
    }
    pub(crate) fn as_slice(&self) -> &[T] {
        self.range(0..self.len()).unwrap()
    }
    #[cfg(test)]
    pub(crate) fn as_ptr(&self) -> *const T {
        self.ptr.as_ptr()
    }
}
impl<T> Column<'_, T> {
    /// Retain only an already published prefix. Never borrow a pointer
    /// from a transient slice or from the producer's mutable tail.
    pub(crate) fn sealed_prefix(&self, end: usize) -> Result<Column<'static, T>, ResourceError>
    where
        T: Copy + 'static,
    {
        if end > self.len {
            return Err(Invariant);
        }
        let keep = if end == 0 {
            None
        } else if let Some(o) = &self.owner {
            let Storage::Mapped(space) = &o.storage else {
                return Err(Invariant);
            };
            if end > o.cut {
                return Err(Invariant);
            }
            Some(Arc::clone(space))
        } else {
            Some(Arc::clone(self.keep.as_ref().ok_or(Invariant)?))
        };
        Ok(Column {
            ptr: if end == 0 {
                NonNull::dangling()
            } else {
                self.ptr
            },
            len: end,
            owner: None,
            keep,
            lifetime: PhantomData,
        })
    }
    pub(crate) fn repair_prefix(
        &self,
        end: usize,
        b: &mut Budget,
    ) -> Result<Column<'static, T>, ResourceError>
    where
        T: Copy + 'static,
    {
        let mut view = self.sealed_prefix(end)?;
        b.charge_work(1)?;
        b.reserve(Self::OWNER_BYTES)?;
        view.owner = Some(Box::new(Owner {
            storage: Storage::Repair(Vec::new()),
            cap: 0,
            cut: end,
        }));
        Ok(view)
    }
    pub(crate) fn retire_repair(self, b: &mut Budget) -> Result<(), ResourceError>
    where
        T: Charged,
    {
        self.tail().ok_or(Invariant)?;
        let bytes = self.allocation();
        drop(self);
        b.release(bytes)
    }
    pub(crate) fn unpublished(&self) -> bool {
        self.owner.as_ref().is_some_and(|o| self.len > o.cut)
    }
    /// Advance a private snapshot before handing it to a reader. Reuse the
    /// mapping handle only for the same origin. Empty columns can acquire
    /// their first mapping at any later publication.
    pub(crate) fn freeze_into(&mut self, view: &mut Column<'static, T>) -> Option<()>
    where
        T: 'static,
    {
        if view.owner.is_some() {
            return None;
        }
        if self.is_empty() {
            return view.is_empty().then_some(());
        }
        let o = self.owner.as_mut()?;
        let Storage::Mapped(space) = &o.storage else {
            return None;
        };
        if o.cap == 0 || self.len < o.cut {
            return None;
        }
        if let Some(old) = &view.keep {
            if !Arc::ptr_eq(old, space) {
                return None;
            }
        } else {
            view.keep = Some(space.clone());
            view.ptr = self.ptr;
        }
        o.cut = self.len;
        view.len = self.len;
        Some(())
    }
    fn extend_to(&mut self, n: usize) -> Result<(), ResourceError> {
        if std::mem::needs_drop::<T>() {
            return Err(Invariant);
        }
        if self.owner.is_none() {
            if self.len != 0 {
                return Err(Invariant);
            }
            #[cfg(not(any(target_os = "linux", all(windows, target_pointer_width = "64"))))]
            {
                self.owner = Some(Box::new(Owner {
                    storage: Storage::Heap(Vec::new()),
                    cap: 0,
                    cut: 0,
                }));
            }
            #[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
            {
                let space = Space::reserve::<T>()?;
                self.ptr = space.base.cast();
                self.owner = Some(Box::new(Owner {
                    storage: Storage::Mapped(Arc::new(space)),
                    cap: 0,
                    cut: 0,
                }));
            }
        }
        let o = self.owner.as_mut().unwrap();
        if o.cap == 0 && self.len != 0 {
            return Err(Invariant);
        }
        match &mut o.storage {
            Storage::Repair(_) => return Err(Invariant),
            Storage::Mapped(space) => space.allow::<T>(o.cap, n)?,
            Storage::Heap(v) => {
                // SAFETY: pushes initialize exactly len elements. Publish that
                // length to the unique heap owner before a possible reallocation.
                unsafe { v.set_len(self.len) };
                v.try_reserve_exact(n.saturating_sub(v.len()))
                    .map_err(|_| Allocation)?;
                self.ptr = NonNull::new(v.as_mut_ptr()).unwrap();
            }
        }
        o.cap = n;
        Ok(())
    }
    #[inline]
    pub(crate) fn grow(&mut self, b: &mut Budget, n: usize) -> Result<(), ResourceError>
    where
        T: Charged,
    {
        if let Some(o) = &mut self.owner
            && let Storage::Repair(v) = &mut o.storage
        {
            b.grow_vec(v, n.saturating_sub(self.len))?;
            o.cap = v.capacity();
            return Ok(());
        }
        self.grow_with(b, n, |b, mut cap, extend| {
            b.grow_logical::<T>(&mut cap, n, extend)
        })
    }

    /// Private graph columns have no published pointers. Grow in a Vec
    /// through the first 64 KiB (one Windows reservation granule). Larger
    /// columns move once into stable storage and then grow in place.
    pub(crate) fn grow_exact(&mut self, b: &mut Budget, n: usize) -> Result<u64, ResourceError>
    where
        T: Charged + Copy,
    {
        if n <= self.capacity() {
            return Ok(0);
        }
        let before = self.allocation();
        let bytes = (n as u64)
            .checked_mul(T::BYTES as u64)
            .ok_or(ResourceError::Counter)?;
        if cfg!(any(
            target_os = "linux",
            all(windows, target_pointer_width = "64")
        )) && bytes > 64 * 1024
        {
            if matches!(
                self.owner.as_deref(),
                Some(Owner {
                    storage: Storage::Heap(_),
                    ..
                })
            ) {
                let mut mapped = Self::default();
                let cost = mapped.grow_exact(b, n)?;
                mapped.extend_from_slice(self.base());
                *self = mapped;
                b.release(before)?;
                return Ok(cost - before);
            }
            self.grow_with(b, n, |b, old, extend| {
                let delta = bytes - old as u64 * T::BYTES as u64;
                b.reserve(delta)?;
                if let Err(e) = extend(n) {
                    b.release(delta)?;
                    return Err(e);
                }
                Ok(())
            })?;
        } else {
            let first = self.owner.is_none();
            let charge = bytes + if first { Self::OWNER_BYTES } else { 0 };
            b.reserve(charge)?;
            self.owner.get_or_insert_with(|| {
                Box::new(Owner {
                    storage: Storage::Heap(Vec::new()),
                    cap: 0,
                    cut: 0,
                })
            });
            if let Err(e) = self.extend_to(n) {
                if first {
                    self.owner = None;
                }
                b.release(charge)?;
                return Err(e);
            }
            b.release(before.saturating_sub(Self::OWNER_BYTES))?;
        }
        Ok(self.allocation() - before)
    }

    /// An owning column can choose its charged growth law, while allocation,
    /// rollback and the publication boundary stay here.
    #[inline]
    pub(super) fn grow_with(
        &mut self,
        b: &mut Budget,
        n: usize,
        grow: impl FnOnce(
            &mut Budget,
            usize,
            &mut dyn FnMut(usize) -> Result<(), ResourceError>,
        ) -> Result<(), ResourceError>,
    ) -> Result<(), ResourceError> {
        let cap = self.capacity();
        if n <= cap {
            return Ok(());
        }
        let first = self.owner.is_none();
        if first {
            if self.len != 0 {
                return Err(Invariant);
            }
            b.reserve(Self::GROW_OVERHEAD)?;
        }
        let result = grow(b, cap, &mut |amount| self.extend_to(amount));
        if first && result.is_err() {
            // extend_to may already have reserved an address range before
            // failing to commit the first page. Release that owner as well.
            self.owner = None;
            self.ptr = NonNull::dangling();
            b.release(Self::GROW_OVERHEAD)?;
        }
        result
    }
    #[inline]
    pub(crate) fn push(&mut self, x: T) {
        if let Some(o) = &mut self.owner
            && let Storage::Repair(v) = &mut o.storage
        {
            assert!(v.len() < v.capacity());
            v.push(x);
            return;
        }
        assert!(self.len < self.capacity());
        // SAFETY: the writer holds the only capacity beyond the sealed end.
        unsafe { self.ptr.as_ptr().add(self.len).write(x) };
        self.len += 1;
    }
    pub(crate) fn extend_from_slice(&mut self, x: &[T])
    where
        T: Copy,
    {
        if let Some(o) = &mut self.owner
            && let Storage::Repair(v) = &mut o.storage
        {
            assert!(x.len() <= v.capacity() - v.len());
            v.extend_from_slice(x);
            return;
        }
        assert!(x.len() <= self.capacity().checked_sub(self.len).unwrap());
        // SAFETY: source slices can only overlap the published prefix.
        unsafe {
            self.ptr
                .as_ptr()
                .add(self.len)
                .copy_from_nonoverlapping(x.as_ptr(), x.len())
        }
        self.len += x.len()
    }
    pub(crate) fn extend(&mut self, values: impl IntoIterator<Item = T>) {
        for x in values {
            self.push(x)
        }
    }
    pub(crate) fn resize(&mut self, n: usize, x: T)
    where
        T: Copy,
    {
        self.truncate(n);
        if self.len == n {
            return;
        }
        let owner = self.owner.as_mut().expect("allocated column");
        if let Storage::Repair(v) = &mut owner.storage {
            assert!(n - self.len <= v.capacity());
            v.resize(n - self.len, x);
            return;
        }
        assert!(n <= owner.cap);
        // SAFETY: the writer exclusively owns the uninitialized suffix.
        // Publish its length only after every new row is initialized.
        for i in self.len..n {
            unsafe { self.ptr.as_ptr().add(i).write(x) };
        }
        self.len = n;
    }
}
impl<T> Index<usize> for Column<'_, T> {
    type Output = T;
    fn index(&self, i: usize) -> &T {
        self.get(i).unwrap()
    }
}
impl<T> IndexMut<usize> for Column<'_, T> {
    fn index_mut(&mut self, i: usize) -> &mut T {
        self.range_mut(i).unwrap().first_mut().unwrap()
    }
}
impl<T> Index<RangeFrom<usize>> for Column<'_, T> {
    type Output = [T];
    fn index(&self, r: RangeFrom<usize>) -> &[T] {
        self.range(r.start..self.len()).unwrap()
    }
}
impl<T> IndexMut<RangeFrom<usize>> for Column<'_, T> {
    fn index_mut(&mut self, r: RangeFrom<usize>) -> &mut [T] {
        self.range_mut(r.start).unwrap()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
    fn a_private_column_only_moves_after_its_replacement_fits() {
        let mut b = Budget::new();
        let mut rows = Column::<u32>::default();
        let n = 16 * 1024;
        let old = rows.grow_exact(&mut b, n).unwrap();
        rows.extend(0..n as u32);
        let next = Column::<u32>::GROW_OVERHEAD + (2 * n * 4) as u64;
        let hold = b.remaining_storage() - next + 1;
        b.reserve(hold).unwrap();
        assert_eq!(rows.grow_exact(&mut b, 2 * n), Err(ResourceError::Storage));
        assert_eq!(rows.allocation(), old);
        assert_eq!(b.snapshot().live_capacity_bytes, hold + old);
        assert!(rows.base().iter().copied().eq(0..n as u32));
        b.release(hold).unwrap();
        assert_eq!(rows.grow_exact(&mut b, 2 * n), Ok(next - old));
        let base = rows.as_ptr();
        assert_eq!(b.snapshot().live_capacity_bytes, next);
        let delta = (n * 4) as u64;
        let hold = b.remaining_storage() - delta;
        b.reserve(hold).unwrap();
        assert_eq!(rows.grow_exact(&mut b, 3 * n), Ok(delta));
        assert_eq!(rows.as_ptr(), base);
        assert!(rows.base().iter().copied().eq(0..n as u32));
        drop(rows);
        b.release(hold + next + delta).unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, 0);
    }

    #[test]
    fn allocation_follows_the_owner_and_rolls_back_on_failed_growth() {
        let mut b = Budget::new();
        let mut rows = Column::<u32>::default();
        assert_eq!(rows.allocation(), 0);
        let spare = crate::resource::profile::MANAGED_LIVE_BYTES - Column::<u32>::GROW_OVERHEAD;
        b.reserve(spare).unwrap();
        assert_eq!(rows.grow(&mut b, 1), Err(ResourceError::Storage));
        assert_eq!(rows.allocation(), 0);
        assert_eq!(b.snapshot().live_capacity_bytes, spare);
        b.release(spare).unwrap();

        for n in [1, 8, 9, 1000] {
            rows.grow(&mut b, n).unwrap();
            assert_eq!(rows.allocation(), b.snapshot().live_capacity_bytes);
            assert_eq!(
                rows.allocation(),
                Column::<u32>::GROW_OVERHEAD + rows.capacity() as u64 * 4
            );
        }
        rows.push(7);
        assert_eq!(rows.prefix(1).unwrap().allocation(), 0);
        let live = rows.allocation();
        let fill = crate::resource::profile::MANAGED_LIVE_BYTES - live;
        b.reserve(fill).unwrap();
        assert_eq!(rows.grow(&mut b, 1001), Err(ResourceError::Storage));
        b.release(fill).unwrap();
        assert_eq!(rows.allocation(), live);
        assert_eq!(rows[0], 7);
    }

    #[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
    #[test]
    fn repairs_keep_borrowed_rows_and_charge_only_the_private_suffix() {
        let mut b = Budget::new();
        let mut input = Column::<u32>::default();
        input.grow(&mut b, 1024).unwrap();
        input.extend(0..1024);
        assert!(input.repair_prefix(512, &mut b).is_err());
        let mut frozen = Column::default();
        input.freeze_into(&mut frozen).unwrap();
        assert_eq!(frozen.allocation(), 0);
        let baseline = b.snapshot().live_capacity_bytes;
        let mut a = frozen.repair_prefix(512, &mut b).unwrap();
        let mut z = input.repair_prefix(512, &mut b).unwrap();
        assert_eq!(input.as_ptr(), a.as_ptr());
        assert!(a.get(512).is_none());
        assert!(a.range_mut(511).is_none());
        a.owned().unwrap().truncate(512);
        a.grow(&mut b, 514).unwrap();
        assert_eq!(a.capacity(), 8);
        a.extend_from_slice(&[42, 43]);
        z.grow(&mut b, 513).unwrap();
        z.push(97);
        z.resize(516, 98);
        assert_eq!(z.base(), &input.as_slice()[..512]);
        assert_eq!(z.range(512..516), Some(&[97, 98, 98, 98][..]));
        z.resize(513, 0);
        assert_eq!(
            a.allocation() + z.allocation() + baseline,
            b.snapshot().live_capacity_bytes
        );
        assert_eq!((input[512], a[512], z[512]), (512, 42, 97));
        assert!(a.range(511..513).is_none());
        assert_eq!(a.range(510..512), Some(&[510, 511][..]));
        assert_eq!(a.range(512..514), Some(&[42, 43][..]));
        assert!(a.prefix(513).is_err());
        assert!(input.range_mut(512).is_none());
        drop(frozen);
        drop(input);
        a[512] = 44;
        a.truncate(513);
        assert_eq!(a.last(), Some(&44));
        assert_eq!(z[511], 511);
        z.retire_repair(&mut b).unwrap();
        a.retire_repair(&mut b).unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, baseline);
    }

    #[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
    #[test]
    fn refreshing_a_view_pins_one_origin_even_if_initially_empty() {
        let mut b = Budget::new();
        let mut view = Column::default();
        let mut source = Column::<u32>::default();
        source.freeze_into(&mut view).unwrap();
        assert!(view.keep.is_none());
        source.grow(&mut b, 1).unwrap();
        source.push(11);
        source.freeze_into(&mut view).unwrap();
        source.grow(&mut b, 100_000).unwrap();
        source.push(22);
        assert_eq!(view.as_slice(), &[11]);
        source.freeze_into(&mut view).unwrap();
        assert_eq!(Arc::strong_count(view.keep.as_ref().unwrap()), 2);

        let mut other = Column::<u32>::default();
        other.grow(&mut b, 1).unwrap();
        other.push(33);
        assert!(other.freeze_into(&mut view).is_none());
        assert!(source.freeze_into(&mut other).is_none());
        assert!(other.unpublished());
        drop(source);
        assert_eq!(view.as_slice(), &[11, 22]);
    }

    #[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
    #[test]
    fn addresses_and_bounds_survive_growth() {
        let mut b = Budget::new();
        let mut a = Column::<u32>::default();
        a.grow(&mut b, 4).unwrap();
        a.extend_from_slice(&[1, 2, 3, 4]);
        let old = a.as_ptr();
        let mut prefix = Column::default();
        a.freeze_into(&mut prefix).unwrap();
        std::thread::scope(|s| {
            let h = s.spawn(|| {
                for _ in 0..1024 {
                    assert_eq!(prefix[3], 4);
                    assert!(prefix.get(4).is_none());
                }
            });
            a.grow(&mut b, 100000).unwrap();
            a.extend(4..100000);
            assert_eq!(old, a.as_ptr());
            assert_eq!(old, prefix.as_ptr());
            assert!(a.range_mut(3).is_none());
            h.join().unwrap();
        });
        drop(prefix);
        assert!(a.range_mut(3).is_none());
        a.truncate(4);
        assert_eq!(a[0], 1);
    }
}
