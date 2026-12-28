//! Compact an append-only syntax DAG. A mark word covers 32 consecutive
//! rows. All incoming edges are known by the time a row is scanned in reverse
//! slot order, including edges within a word. No worklist or recursion.
//! In forward order the rank of a set bit gives the row's new slot.
use crate::resource::{Budget, ResourceError};

#[derive(Default, Clone, Copy)]
pub(super) struct Block {
    pub(super) live: u32,
    before: u32,
}
crate::resource::charged::charged! { Block => 8 }

pub(crate) struct Marks {
    pub(super) start: usize,
    pub(super) blocks: Vec<Block>,
}

impl Marks {
    pub(crate) fn mark(&mut self, slot: u32) {
        if let Some(i) = (slot as usize).checked_sub(self.start) {
            self.blocks[i / 32].live |= 1 << (i % 32);
        }
    }

    pub(crate) fn forward(&self, slot: u32) -> u32 {
        let Some(i) = (slot as usize).checked_sub(self.start) else {
            return slot;
        };
        let Block { live, before } = self.blocks[i / 32];
        let bit = 1 << (i % 32);
        debug_assert_ne!(live & bit, 0);
        before + (live & (bit - 1)).count_ones()
    }

    pub(crate) fn trace(
        &mut self,
        b: &mut Budget,
        mut edges: impl FnMut(u32, &mut Self) -> Result<(), ResourceError>,
    ) -> Result<(), ResourceError> {
        for block in (0..self.blocks.len()).rev() {
            let mut bits = self.blocks[block].live;
            while bits != 0 {
                b.charge_work(1)?;
                let bit = 31 - bits.leading_zeros();
                let slot = self.start + block * 32 + bit as usize;
                edges(slot as u32, self)?;
                // A child may have just been marked in this same block.
                bits = self.blocks[block].live & ((1 << bit) - 1);
            }
        }
        let mut count = 0usize;
        for block in &mut self.blocks {
            block.before = (self.start + count) as u32;
            count += block.live.count_ones() as usize;
        }
        b.charge_work(count as u64)
    }

    // For plain vectors, the index of a row is its slot minus the
    // store's base. Forward references before overwriting the old prefix.
    pub(crate) fn slide<T: Copy>(&self, rows: &mut Vec<T>, base: usize, remap: impl FnMut(&mut T)) {
        let first = self.start - base;
        let live = self.slide_suffix(&mut rows[first..], remap);
        rows.truncate(first + live)
    }
    pub(crate) fn slide_suffix<T: Copy>(
        &self,
        rows: &mut [T],
        mut remap: impl FnMut(&mut T),
    ) -> usize {
        let first = 0;
        let mut dst = first;
        for (i, block) in self.blocks.iter().enumerate() {
            let mut bits = block.live;
            while bits != 0 {
                let src = first + 32 * i + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let mut node = rows[src];
                remap(&mut node);
                rows[dst] = node;
                dst += 1;
            }
        }
        dst
    }

    pub(crate) fn with_suffix(
        start: usize,
        end: usize,
        b: &mut Budget,
        body: impl FnOnce(&mut Self, &mut Budget) -> Result<(), ResourceError>,
    ) -> Result<(), ResourceError> {
        let n = end
            .checked_sub(start)
            .ok_or(ResourceError::Invariant)?
            .div_ceil(32);
        if n == 0 || !b.has_storage_headroom(n.max(8) as u64 * 8) {
            return Ok(());
        }
        b.charge_work(n as u64 * 4)?;
        let mut marks = Self {
            start,
            blocks: Vec::new(),
        };
        b.grow_vec(&mut marks.blocks, n)?;
        marks.blocks.resize(n, Block::default());
        let result = body(&mut marks, b);
        let bytes = marks.blocks.capacity() as u64 * 8;
        drop(marks);
        b.release(bytes)?;
        result
    }
}
