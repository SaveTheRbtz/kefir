//! Linux CLI allocator for the proof workers' large, growing arrays.
//!
//! Keep a mapping for each large block. Linux can move the backing pages
//! when a Vec grows, and a finished worker can return the entire block
//! without waiting for an allocator arena to empty. The library leaves
//! allocator selection to its caller.
use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::c_void;
use std::ptr;

// A 2 MiB block can fill a transparent huge page on x86-64. This threshold
// only controls routing. Neither huge pages nor a particular page size is
// required. Both supported Linux ABIs align mappings to at least 4 KiB.
const DIRECT_BYTES: usize = 2 << 20;
const PROT_READ_WRITE: i32 = 3;
const MAP_PRIVATE_ANONYMOUS: i32 = 2 | 32;
const MREMAP_MAYMOVE: i32 = 1;

unsafe extern "C" {
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn mremap(addr: *mut c_void, old: usize, new: usize, flags: i32, ...) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
}

#[global_allocator]
static ALLOCATOR: Blocks = Blocks;
struct Blocks;

#[inline]
fn direct(size: usize, align: usize) -> bool {
    size >= DIRECT_BYTES && align <= 4096
}

fn map(size: usize) -> *mut u8 {
    // SAFETY: the kernel chooses the address of a new, zeroed mapping.
    let p = unsafe {
        mmap(
            ptr::null_mut(),
            size,
            PROT_READ_WRITE,
            MAP_PRIVATE_ANONYMOUS,
            -1,
            0,
        )
    };
    if p as isize == -1 {
        return ptr::null_mut();
    }
    if p.is_null() {
        // SAFETY: a successful mapping at zero cannot be handed to Rust.
        unsafe {
            munmap(p, size);
        }
    }
    p.cast()
}

// SAFETY: the caller supplies the same layout at release, so it uniquely
// identifies the allocator. No direct request can fall back to System.
// No pointers or other state are shared across allocations.
unsafe impl GlobalAlloc for Blocks {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if direct(layout.size(), layout.align()) {
            map(layout.size())
        } else {
            // SAFETY: forward the original valid layout unchanged.
            unsafe { System.alloc(layout) }
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if direct(layout.size(), layout.align()) {
            map(layout.size())
        } else {
            // SAFETY: forward the original valid layout unchanged.
            unsafe { System.alloc_zeroed(layout) }
        }
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        if direct(layout.size(), layout.align()) {
            // SAFETY: p uniquely owns the mapping. Linux rounds the length
            // up to the same whole pages used at allocation or remap.
            unsafe {
                munmap(p.cast(), layout.size());
            }
        } else {
            // SAFETY: this layout was allocated by System.
            unsafe { System.dealloc(p, layout) }
        }
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let old = direct(layout.size(), layout.align());
        let new = direct(size, layout.align());
        if !old && !new {
            // SAFETY: both layouts belong to System.
            return unsafe { System.realloc(p, layout, size) };
        }
        if old && new {
            // SAFETY: p exclusively owns the old mapping. Linux preserves
            // the common prefix on success and the entire block on failure.
            let moved = unsafe { mremap(p.cast(), layout.size(), size, MREMAP_MAYMOVE) };
            if moved as isize == -1 {
                return ptr::null_mut();
            }
            if moved.is_null() {
                // A successful move to zero consumed the old allocation.
                // Reporting a realloc failure would leave a dangling pointer.
                std::process::abort();
            }
            return moved.cast();
        }
        // SAFETY: realloc guarantees a valid new layout. On failure keep
        // the original allocation intact. On success the blocks are disjoint.
        unsafe {
            let next = self.alloc(Layout::from_size_align_unchecked(size, layout.align()));
            if !next.is_null() {
                ptr::copy_nonoverlapping(p, next, size.min(layout.size()));
                self.dealloc(p, layout);
            }
            next
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_bytes_and_alignment_across_growth_and_shrinkage() {
        for align in [1, 64, 4096, 8192] {
            for initial in [DIRECT_BYTES - 1, DIRECT_BYTES + 1] {
                let mut layout = Layout::from_size_align(initial, align).unwrap();
                // SAFETY: use the current allocation's matching layout and
                // initialize all bytes before inspecting a preserved prefix.
                unsafe {
                    let mut p = ALLOCATOR.alloc_zeroed(layout);
                    assert!(!p.is_null());
                    assert!(
                        std::slice::from_raw_parts(p, initial)
                            .iter()
                            .all(|&b| b == 0)
                    );
                    for size in [DIRECT_BYTES, 2 * DIRECT_BYTES + 3, DIRECT_BYTES + 7, 17] {
                        p.write_bytes(0x59, layout.size());
                        p = ALLOCATOR.realloc(p, layout, size);
                        assert!(!p.is_null());
                        assert!(p.addr().is_multiple_of(align));
                        let kept = std::slice::from_raw_parts(p, size.min(layout.size()));
                        assert!(kept.iter().all(|&b| b == 0x59));
                        layout = Layout::from_size_align(size, align).unwrap();
                    }
                    ALLOCATOR.dealloc(p, layout);
                }
            }
        }
    }

    #[test]
    fn failed_resize_leaves_the_original_allocation_live() {
        for size in [32, DIRECT_BYTES] {
            let layout = Layout::from_size_align(size, 1).unwrap();
            // SAFETY: the requested size is a valid Layout, but larger
            // than Linux's entire user address space on either target.
            unsafe {
                let p = ALLOCATOR.alloc(layout);
                assert!(!p.is_null());
                p.write(29);
                assert!(ALLOCATOR.realloc(p, layout, isize::MAX as usize).is_null());
                assert_eq!(p.read(), 29);
                ALLOCATOR.dealloc(p, layout);
            }
        }
    }
}
