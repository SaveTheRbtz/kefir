//! Grow small stores geometrically. Once a store reaches one 16 MiB
//! chunk, add whole chunks without copying any of the existing rows.
//!
//! On Linux and 64-bit Windows the OS maps the chunks consecutively,
//! preserving a single base pointer and direct indexing. Other targets
//! (including wasm32) index a directory of chunks. All use the same
//! logical capacity, including when Linux preassigns export slots.
use super::StoredExpression;
use crate::resource::{Budget, ResourceError};

pub(super) const CHUNK: usize = 1 << 20;

#[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
mod native;
#[cfg(target_os = "linux")]
pub(super) mod region;
#[cfg(all(windows, target_pointer_width = "64"))]
mod windows;
#[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
pub(super) use native::{Nodes, grow, has_room};

#[cfg(not(any(target_os = "linux", all(windows, target_pointer_width = "64"))))]
pub(super) use chunked::{Nodes, grow, has_room};

/// Reverse proof repair no longer needs the suffix. Keep the partial
/// chunk and never migrate a region back to the small heap allocation.
/// Only release a charge after its backing storage has been returned.
fn trim_capacity(
    budget: &mut Budget,
    len: usize,
    old: usize,
    shrink: impl FnOnce(usize) -> Result<(), ResourceError>,
) -> Result<usize, ResourceError> {
    debug_assert!(len <= old);
    let keep = len.div_ceil(CHUNK).max(1);
    if old / CHUNK <= keep {
        return Ok(old);
    }
    let rows = keep * CHUNK;
    let row = crate::resource::charged::bytes::<StoredExpression>() as u64;
    let bytes = ((old - rows) as u64)
        .checked_mul(row)
        .ok_or(ResourceError::Counter)?;
    // The callback changes the physical limit. Check both ledgers before
    // allowing it to run, so an error never leaves the logical limit stale.
    if bytes > budget.snapshot().live_capacity_bytes {
        return Err(ResourceError::Invariant);
    }
    budget.charge_work(((old - rows) / CHUNK) as u64)?;
    shrink(rows)?;
    budget.release(bytes)?;
    Ok(rows)
}

/// Charge the possible copy up to and including the move into the first
/// chunk. Thereafter only the additional chunks need space and work.
/// A failed allocation leaves the previous capacity and its charge intact.
fn grow_capacity(
    budget: &mut Budget,
    old: usize,
    required: usize,
    allocate: impl FnOnce(usize) -> Result<(), ResourceError>,
) -> Result<usize, ResourceError> {
    if required <= old {
        return Ok(old);
    }
    let next = if required < CHUNK {
        (old * 2).clamp(8, CHUNK).max(required)
    } else {
        required
            .checked_next_multiple_of(CHUNK)
            .ok_or(ResourceError::Counter)?
    };
    let row = crate::resource::charged::bytes::<StoredExpression>() as u64;
    let copy = if old < CHUNK { old as u64 * row } else { 0 };
    let added = next - old;
    let bytes = (added as u64)
        .checked_mul(row)
        .and_then(|n| n.checked_add(copy))
        .ok_or(ResourceError::Counter)?;
    budget.charge_work(copy + added.div_ceil(CHUNK) as u64)?;
    budget.reserve(bytes)?;
    if let Err(error) = allocate(next) {
        budget.release(bytes)?;
        return Err(error);
    }
    budget.observe(crate::resource::Event::Allocations, 1);
    budget.release(copy)?;
    Ok(next)
}

#[cfg(any(
    test,
    not(any(target_os = "linux", all(windows, target_pointer_width = "64")))
))]
#[cfg_attr(test, allow(dead_code))]
mod chunked {
    use super::{Budget, CHUNK, ResourceError, StoredExpression};

    const SHIFT: u32 = CHUNK.trailing_zeros();
    const MASK: usize = CHUNK - 1;

    #[derive(Default)]
    pub(in crate::syntax::expressions) struct Nodes {
        chunks: Vec<Vec<StoredExpression>>,
        len: usize,
        logical: usize,
    }

    impl Nodes {
        #[inline(always)]
        pub(in crate::syntax::expressions) fn limit(&self) -> usize {
            self.logical
        }
        #[inline(always)]
        pub(in crate::syntax::expressions) fn len(&self) -> usize {
            self.len
        }
        /// Chunked stores always stream, so there are no gaps.
        #[inline(always)]
        pub(in crate::syntax::expressions) fn gap(&self) -> usize {
            0
        }
        /// Unreachable in streaming mode; kept so the export path compiles.
        pub(in crate::syntax::expressions) fn exported(&mut self) {}
        #[inline(always)]
        pub(in crate::syntax::expressions) fn get(
            &self,
            index: usize,
        ) -> Option<&StoredExpression> {
            if index >= self.len {
                return None;
            }
            self.chunks.get(index >> SHIFT)?.get(index & MASK)
        }
        #[inline(always)]
        pub(in crate::syntax::expressions) fn push(&mut self, node: StoredExpression) {
            // has_room/grow allocated the chunk holding index `len` before any
            // push; a batch reservation may have allocated later chunks too.
            let chunk = &mut self.chunks[self.len >> SHIFT];
            // A previous truncation may have left a suffix here.
            chunk.truncate(self.len & MASK);
            chunk.push(node);
            self.len += 1;
        }
        pub(in crate::syntax::expressions) fn trim(
            &mut self,
            b: &mut Budget,
        ) -> Result<(), ResourceError> {
            self.logical = super::trim_capacity(b, self.len, self.logical, |rows| {
                self.chunks.truncate(rows / CHUNK);
                Ok(())
            })?;
            Ok(())
        }
        pub(in crate::syntax::expressions) fn truncate(&mut self, len: usize) {
            self.len = self.len.min(len);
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
            &mut self.chunks[index >> SHIFT][index & MASK]
        }
    }

    #[inline(always)]
    pub(in crate::syntax::expressions) fn has_room(nodes: &Nodes, required: usize) -> bool {
        required <= nodes.limit()
    }

    pub(in crate::syntax::expressions) fn grow(
        budget: &mut Budget,
        nodes: &mut Nodes,
        required: usize,
    ) -> Result<(), ResourceError> {
        let old_chunks = nodes.chunks.len();
        nodes.logical = super::grow_capacity(budget, nodes.logical, required, |next| {
            if let Err(error) = allocate(nodes, next) {
                nodes.chunks.truncate(old_chunks);
                return Err(error);
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Allocate whole chunks until `required` nodes fit; nothing is charged here.
    fn allocate(nodes: &mut Nodes, required: usize) -> Result<(), ResourceError> {
        while nodes.chunks.len() < required.div_ceil(CHUNK) {
            let mut chunk = Vec::new();
            chunk
                .try_reserve_exact(CHUNK)
                .map_err(|_| ResourceError::Allocation)?;
            nodes
                .chunks
                .try_reserve(1)
                .map_err(|_| ResourceError::Allocation)?;
            nodes.chunks.push(chunk);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_only_the_next_chunk() {
        let bytes = CHUNK as u64 * 16;
        // Model the 32 GiB frontier without allocating the prefix. Give
        // this append precisely one chunk of remaining storage.
        let old = 1usize << 31;
        let mut budget = Budget::new();
        let limit = crate::resource::profile::MANAGED_LIVE_BYTES;
        budget.reserve(limit - bytes).unwrap();
        let next = grow_capacity(&mut budget, old, old + 1, |_| Ok(())).unwrap();
        assert_eq!(next, old + CHUNK);
        assert_eq!(budget.snapshot().peak_live_capacity_bytes, limit);
        assert_eq!(budget.snapshot().work_charged, 1);
        budget.release(bytes - 1).unwrap();
        assert_eq!(
            grow_capacity(&mut budget, next, next + 1, |_| unreachable!()),
            Err(ResourceError::Storage)
        );
    }

    #[test]
    fn allocation_failure_preserves_old_charge() {
        for old in [CHUNK / 2, CHUNK] {
            let mut budget = Budget::new();
            let bytes = old as u64 * 16;
            budget.reserve(bytes).unwrap();
            assert_eq!(
                grow_capacity(&mut budget, old, old + 1, |_| Err(
                    ResourceError::Allocation
                )),
                Err(ResourceError::Allocation)
            );
            assert_eq!(budget.snapshot().live_capacity_bytes, bytes);
            assert_eq!(
                budget.snapshot().peak_live_capacity_bytes,
                bytes + CHUNK as u64 * 16
            );
        }
    }

    #[test]
    fn trim_failure_keeps_the_original_charge() {
        let mut b = Budget::new();
        let original = 3 * CHUNK as u64 * 16;
        b.reserve(original).unwrap();
        let result = trim_capacity(&mut b, CHUNK + 1, 3 * CHUNK, |rows| {
            assert_eq!(rows, 2 * CHUNK);
            Err(ResourceError::Allocation)
        });
        assert_eq!(result, Err(ResourceError::Allocation));
        assert_eq!(b.snapshot().live_capacity_bytes, original);
    }

    #[test]
    fn check_both_charges_before_releasing_chunks() {
        let mut budget = Budget::new();
        let bytes = 2 * CHUNK as u64 * 16;
        assert_eq!(
            trim_capacity(&mut budget, CHUNK, 2 * CHUNK, |_| unreachable!()),
            Err(ResourceError::Invariant)
        );
        budget.reserve(bytes).unwrap();
        budget.charge_work(budget.remaining_work()).unwrap();
        assert_eq!(
            trim_capacity(&mut budget, CHUNK, 2 * CHUNK, |_| unreachable!()),
            Err(ResourceError::Work)
        );
        assert_eq!(budget.snapshot().live_capacity_bytes, bytes);
    }

    #[test]
    fn keep_the_first_chunk_and_small_allocations() {
        let mut budget = Budget::new();
        let chunk_bytes = CHUNK as u64 * 16;
        budget.reserve(3 * chunk_bytes).unwrap();
        for old in [0, 8, CHUNK] {
            assert_eq!(
                trim_capacity(&mut budget, 0, old, |_| unreachable!()).unwrap(),
                old
            );
        }
        assert_eq!(
            trim_capacity(&mut budget, 0, 3 * CHUNK, |rows| {
                assert_eq!(rows, CHUNK);
                Ok(())
            })
            .unwrap(),
            CHUNK
        );
        let account = budget.snapshot();
        assert_eq!(account.work_charged, 2);
        assert_eq!(account.peak_live_capacity_bytes, 3 * chunk_bytes);
        assert_eq!(account.live_capacity_bytes, chunk_bytes);
    }

    // Exercise both physical backends on the same host. Include a bulk
    // reservation, an actual boundary crossing, rollback and reuse.
    macro_rules! exercise {
        ($storage:ident) => {{
            let mut budget = Budget::new();
            let mut nodes = $storage::Nodes::default();
            let row = |header| StoredExpression {
                header,
                fields: [1, 2],
                loose: 0,
            };
            $storage::grow(&mut budget, &mut nodes, 1).unwrap();
            nodes.push(row(23));
            $storage::grow(&mut budget, &mut nodes, CHUNK).unwrap();
            #[cfg(windows)]
            let first = std::ptr::from_ref(&nodes[0]);
            $storage::grow(&mut budget, &mut nodes, 2 * CHUNK + 1).unwrap();
            #[cfg(windows)]
            assert_eq!(first, std::ptr::from_ref(&nodes[0]));
            assert_eq!(nodes[0].header, 23);
            assert_eq!(budget.snapshot().live_capacity_bytes, 3 * CHUNK as u64 * 16);
            for i in 1..=CHUNK {
                nodes.push(row(i as u32));
            }
            assert_eq!(nodes[CHUNK].header, CHUNK as u32);
            nodes.truncate(CHUNK - 1);
            assert!(nodes.get(CHUNK - 1).is_none());
            assert!($storage::has_room(&nodes, 3 * CHUNK));
            nodes.push(row(99));
            nodes.push(row(100));
            assert_eq!(nodes[CHUNK - 1].header, 99);
            nodes.trim(&mut budget).unwrap();
            assert_eq!(nodes.limit(), 2 * CHUNK);
            assert_eq!(budget.snapshot().live_capacity_bytes, 2 * CHUNK as u64 * 16);
            for header in [101, 102, 100] {
                nodes.truncate(CHUNK);
                nodes.trim(&mut budget).unwrap();
                nodes.trim(&mut budget).unwrap();
                assert_eq!(nodes.limit(), CHUNK);
                assert!(!$storage::has_room(&nodes, CHUNK + 1));
                assert_eq!(budget.snapshot().live_capacity_bytes, CHUNK as u64 * 16);
                $storage::grow(&mut budget, &mut nodes, CHUNK + 1).unwrap();
                nodes.push(row(header));
                assert_eq!(nodes[0].header, 23);
                assert_eq!(nodes[CHUNK - 1].header, 99);
                assert_eq!(nodes[CHUNK].header, header);
                assert_eq!(budget.snapshot().live_capacity_bytes, 2 * CHUNK as u64 * 16);
            }
            assert_eq!(nodes[CHUNK].header, 100);
        }};
    }

    #[test]
    fn reuse_chunks_across_rollback() {
        exercise!(chunked);
        #[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
        exercise!(native);
    }
}
#[cfg(not(any(target_os = "linux", all(windows, target_pointer_width = "64"))))]
impl Nodes {
    pub(in crate::syntax::expressions) fn reserve_source(&mut self, _: &mut Budget) -> Option<()> {
        None
    }
    pub(in crate::syntax::expressions) fn freeze(&mut self, _: &mut Budget) -> Option<Self> {
        None
    }
    pub(in crate::syntax::expressions) fn thaw(&mut self) -> Option<()> {
        None
    }
}
