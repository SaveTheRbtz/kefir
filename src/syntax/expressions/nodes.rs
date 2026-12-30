//! Grow small stores geometrically. Once a store reaches one 16 MiB
//! chunk, add whole chunks without copying any of the existing rows.
//!
//! On Linux and 64-bit Windows the OS maps the chunks consecutively,
//! preserving a single base pointer and direct indexing. Other targets
//! (including wasm32) index a directory of chunks. All use the same
//! logical capacity.
use crate::resource::{Budget, ResourceError};

pub(super) const CHUNK: usize = 1 << 20;

#[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
mod native;
#[cfg(any(target_os = "linux", all(windows, target_pointer_width = "64")))]
pub(super) use native::{Nodes, grow, has_room};

#[cfg(not(any(target_os = "linux", all(windows, target_pointer_width = "64"))))]
pub(super) use chunked::{Nodes, grow, has_room};

fn next_capacity(old: usize, required: usize) -> Result<usize, ResourceError> {
    if required < CHUNK {
        Ok(Budget::next_capacity(old, required)?.min(CHUNK))
    } else {
        required
            .checked_next_multiple_of(CHUNK)
            .ok_or(ResourceError::Counter)
    }
}

#[cfg(any(
    test,
    not(any(target_os = "linux", all(windows, target_pointer_width = "64")))
))]
#[cfg_attr(test, allow(dead_code))]
mod chunked {
    use super::super::StoredExpression;
    use super::{Budget, CHUNK, ResourceError};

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
        nodes.logical = grow_capacity(budget, nodes.logical, required, |next| {
            allocate(nodes, next).inspect_err(|_| nodes.chunks.truncate(old_chunks))
        })?;
        Ok(())
    }

    pub(super) fn grow_capacity(
        budget: &mut Budget,
        old: usize,
        required: usize,
        allocate: impl FnOnce(usize) -> Result<(), ResourceError>,
    ) -> Result<usize, ResourceError> {
        if required <= old {
            return Ok(old);
        }
        let next = super::next_capacity(old, required)?;
        // Whole chunks stay in place. Only a partial first vector moves.
        let replaced = old % CHUNK;
        budget
            .grow_storage::<StoredExpression>(next - old + replaced, replaced, || allocate(next))?;
        Ok(next)
    }

    fn allocate(nodes: &mut Nodes, next: usize) -> Result<(), ResourceError> {
        let count = next.div_ceil(CHUNK);
        nodes
            .chunks
            .try_reserve_exact(count - nodes.chunks.len())
            .map_err(|_| ResourceError::Allocation)?;
        nodes.chunks.resize_with(count, Vec::new);
        // Grow the existing vector last so failure can roll back by
        // dropping only the new chunks.
        for chunk in nodes.chunks[nodes.logical >> SHIFT..].iter_mut().rev() {
            chunk
                .try_reserve_exact(next.min(CHUNK) - chunk.len())
                .map_err(|_| ResourceError::Allocation)?;
            debug_assert_eq!(chunk.capacity(), next.min(CHUNK));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::StoredExpression;
    use super::chunked::grow_capacity;
    use super::*;

    #[test]
    fn replacing_a_partial_chunk_requires_room_for_both_vectors() {
        let mut budget = Budget::with_limit((8 + 16) * 16 - 1);
        let mut nodes = chunked::Nodes::default();
        chunked::grow(&mut budget, &mut nodes, 1).unwrap();
        assert_eq!(
            chunked::grow(&mut budget, &mut nodes, 9),
            Err(ResourceError::Storage)
        );
        assert_eq!(nodes.limit(), 8);
        assert_eq!(budget.snapshot().live_capacity_bytes, 8 * 16);
    }

    #[test]
    fn charge_only_the_next_chunk() {
        let bytes = CHUNK as u64 * 16;
        // Model the 32 GiB frontier without allocating the prefix. Give
        // this append precisely one chunk of remaining storage.
        let old = 1usize << 31;
        let mut budget = Budget::new();
        let limit = budget.storage_limit();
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
            // The native owner also charges a fixed mapping descriptor.
            let overhead = budget.snapshot().live_capacity_bytes - 8 * 16;
            nodes.push(row(23));
            $storage::grow(&mut budget, &mut nodes, CHUNK).unwrap();
            let first = std::ptr::from_ref(&nodes[0]);
            $storage::grow(&mut budget, &mut nodes, 2 * CHUNK + 1).unwrap();
            assert_eq!(first, std::ptr::from_ref(&nodes[0]));
            assert_eq!(nodes[0].header, 23);
            assert_eq!(
                budget.snapshot().live_capacity_bytes,
                overhead + 3 * CHUNK as u64 * 16
            );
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
            for header in [101, 102, 100] {
                nodes.truncate(CHUNK);
                nodes.push(row(header));
                assert_eq!(nodes[0].header, 23);
                assert_eq!(nodes[CHUNK - 1].header, 99);
                assert_eq!(nodes[CHUNK].header, header);
                assert_eq!(
                    budget.snapshot().live_capacity_bytes,
                    overhead + 3 * CHUNK as u64 * 16
                );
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
    pub(in crate::syntax::expressions) fn repair_prefix(
        &self,
        _: usize,
        _: &mut Budget,
    ) -> Result<Self, ResourceError> {
        Err(ResourceError::Invariant)
    }
    pub(in crate::syntax::expressions) fn retire_repair(
        self,
        _: &mut Budget,
    ) -> Result<(), ResourceError> {
        Err(ResourceError::Invariant)
    }
    pub(in crate::syntax::expressions) fn freeze_into(&mut self, _: &mut Self) -> Option<()> {
        None
    }
}
