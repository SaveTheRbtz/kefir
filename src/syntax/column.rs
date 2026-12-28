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
        Ok(Self {
            base: NonNull::new(ptr).ok_or(Allocation)?,
            bytes,
        })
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
}
struct Owner<T> {
    storage: Storage<T>,
    cap: usize,
    cut: usize,
}
pub(crate) struct Column<'a, T> {
    ptr: NonNull<T>,
    len: usize,
    owner: Option<Box<Owner<T>>>,
    _keep: Option<Arc<Space>>,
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
            _keep: None,
            lifetime: PhantomData,
        }
    }
}
impl<T: Copy> From<Vec<T>> for Column<'_, T> {
    fn from(mut v: Vec<T>) -> Self {
        let len = v.len();
        let cap = v.capacity();
        let ptr = NonNull::new(v.as_mut_ptr()).unwrap();
        Self {
            ptr,
            len,
            owner: Some(Box::new(Owner {
                storage: Storage::Heap(v),
                cap,
                cut: 0,
            })),
            _keep: None,
            lifetime: PhantomData,
        }
    }
}
impl<T> Column<'_, T> {
    #[inline(always)]
    pub(crate) fn len(&self) -> usize {
        self.len
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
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
            _keep: None,
            lifetime: PhantomData,
        })
    }
    #[inline(always)]
    pub(crate) fn get(&self, i: usize) -> Option<&T> {
        if i >= self.len {
            return None;
        }
        // SAFETY: live initialized row, below this handle's immutable frontier.
        Some(unsafe { self.ptr.as_ptr().add(i).as_ref().unwrap() })
    }
    pub(crate) fn last(&self) -> Option<&T> {
        self.get(self.len.checked_sub(1)?)
    }
    #[inline(always)]
    pub(crate) fn range(&self, r: Range<usize>) -> Option<&[T]> {
        if r.start > r.end || r.end > self.len {
            return None;
        }
        // SAFETY: both endpoints lie in the same retained allocation.
        Some(unsafe { std::slice::from_raw_parts(self.ptr.as_ptr().add(r.start), r.len()) })
    }
    pub(crate) fn owned(&mut self) -> Result<&mut Self, ResourceError> {
        if self.len != 0 && self.owner.as_ref().is_none_or(|x| x.cap == 0) {
            return Err(Invariant);
        }
        Ok(self)
    }
    pub(crate) fn range_mut(&mut self, i: usize) -> Option<&mut [T]> {
        if i > self.len || self.owner.as_ref().is_none_or(|o| o.cap == 0 || i < o.cut) {
            return if i == self.len { Some(&mut []) } else { None };
        }
        // SAFETY: never covers exposed rows. Other handles see at most cut.
        Some(unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr().add(i), self.len - i) })
    }
    pub(crate) fn last_mut(&mut self) -> Option<&mut T> {
        let i = self.len.checked_sub(1)?;
        self.range_mut(i)?.first_mut()
    }
    pub(crate) fn truncate(&mut self, n: usize) {
        if n >= self.len {
            return;
        }
        let o = self.owner.as_mut().unwrap();
        assert!(n >= o.cut && o.cap > 0);
        self.len = n;
    }
    pub(crate) fn as_slice(&self) -> &[T] {
        self.range(0..self.len).unwrap()
    }
    #[cfg(test)]
    pub(crate) fn as_ptr(&self) -> *const T {
        self.ptr.as_ptr()
    }
}
impl<T> Column<'_, T> {
    pub(crate) fn freeze(&mut self, _: &mut Budget) -> Option<Column<'static, T>>
    where
        T: 'static,
    {
        if self.is_empty() {
            return Some(Column::default());
        }
        let o = self.owner.as_mut()?;
        let Storage::Mapped(space) = &o.storage else {
            return None;
        };
        if o.cap == 0 || self.len < o.cut {
            return None;
        }
        o.cut = self.len;
        // The publication holds an inline lifetime token. Its byte charge
        // is part of the packet. No per-column allocation on a handoff.
        Some(Column {
            ptr: self.ptr,
            len: self.len,
            owner: None,
            _keep: Some(space.clone()),
            lifetime: PhantomData,
        })
    }
    pub(crate) fn restore(&mut self, _: &mut Budget) -> Result<(), ResourceError> {
        if let Some(o) = self.owner.as_mut()
            && o.cut != 0
        {
            let Storage::Mapped(space) = &mut o.storage else {
                return Err(Invariant);
            };
            if o.cap == 0 || Arc::get_mut(space).is_none() {
                return Err(Invariant);
            }
            o.cut = 0;
        }
        Ok(())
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
    pub(crate) fn try_reserve(&mut self, n: usize) -> Result<(), ResourceError> {
        let end = self.len.checked_add(n).ok_or(Allocation)?;
        if end <= self.capacity() {
            return Ok(());
        }
        self.extend_to(end.max(self.capacity().saturating_mul(2)).max(8))
    }
    #[inline]
    pub(crate) fn grow(&mut self, b: &mut Budget, n: usize) -> Result<(), ResourceError>
    where
        T: Charged,
    {
        let mut cap = self.capacity();
        if n <= cap {
            return Ok(());
        }
        if self.owner.is_none() {
            if self.len != 0 {
                return Err(Invariant);
            }
            b.reserve((size_of::<Owner<T>>() + size_of::<Space>() + 16) as u64)?;
        }
        b.grow_logical::<T>(&mut cap, n, |amount| self.extend_to(amount))
    }
    #[inline]
    pub(crate) fn push(&mut self, x: T) {
        assert!(self.len < self.capacity());
        // SAFETY: the writer holds the only capacity beyond the sealed end.
        unsafe { self.ptr.as_ptr().add(self.len).write(x) };
        self.len += 1;
    }
    pub(crate) fn extend_from_slice(&mut self, x: &[T])
    where
        T: Copy,
    {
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
        while self.len < n {
            self.push(x)
        }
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
        self.range(r.start..self.len).unwrap()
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
    fn addresses_and_bounds_survive_growth() {
        let mut b = Budget::new();
        let mut a = Column::<u32>::default();
        a.grow(&mut b, 4).unwrap();
        a.extend_from_slice(&[1, 2, 3, 4]);
        let old = a.as_ptr();
        let prefix = a.freeze(&mut b).unwrap();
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
            assert!(a.restore(&mut b).is_err());
            h.join().unwrap();
        });
        drop(prefix);
        a.restore(&mut b).unwrap();
        a.truncate(1);
        assert_eq!(a[0], 1);
    }
}
