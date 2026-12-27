//! Append-only index for the value graph. A group fits eight full hashes
//! and eight one-based IDs into one cache line. Linear probing advances by
//! whole groups. With no deletion, a vacancy rules out all later groups.
//! IDs still come from the arenas. Only the caller's exact match can return one.
use super::*;

#[repr(C, align(64))]
#[derive(Clone, Copy, Default)]
struct Group {
    hashes: [u32; 8],
    ids: [u32; 8],
}
crate::resource::charged::charged! { Group => 64 }
const OWNER_BITS: u32 = 12;
const BYTES: usize = crate::resource::charged::bytes::<Group>();

#[inline(always)]
fn find_eight(keys: &[u32; 8], target: u32) -> u32 {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    {
        use std::arch::x86_64::*;
        // SAFETY: x86-64 AVX2 build and eight initialized words, no alignment constraint.
        unsafe {
            let values = _mm256_loadu_si256(keys.as_ptr().cast());
            let bits = _mm256_cmpeq_epi32(values, _mm256_set1_epi32(target as i32));
            _mm256_movemask_ps(_mm256_castsi256_ps(bits)) as u32
        }
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
    {
        let mut mask = 0;
        for (i, &v) in keys.iter().enumerate() {
            mask |= u32::from(v == target) << i;
        }
        mask
    }
}

#[derive(Default)]
pub(super) struct Page {
    groups: Vec<Group>,
    // Number of insertions before the next 3/4-load resize.
    remaining: usize,
}

impl Page {
    // Start even a sparse range with just two groups. On its first
    // overflow allocate one slot per possible owner, then double as
    // usual. Even if every range overflows, these initial tables use
    // at most eight bytes per owner, plus a partial final range.
    fn next_groups(&self) -> usize {
        match self.groups.len() {
            0 => 2,
            2 => (1 << OWNER_BITS) / 8,
            n => n * 2,
        }
    }

    pub(super) fn replacement_bytes(&self) -> u64 {
        self.next_groups() as u64 * BYTES as u64
    }

    #[inline]
    pub(super) fn probe(&self, hash: u32, same: impl Fn(u32) -> bool) -> Probe {
        if self.groups.is_empty() {
            cache_event!(Interned, lookup(false));
            return Probe::Vacant(0);
        }
        let mask = self.groups.len() - 1;
        let mut group = hash as usize & mask;
        loop {
            let g = &self.groups[group];
            let mut candidates = find_eight(&g.hashes, hash);
            while candidates != 0 {
                let i = candidates.trailing_zeros() as usize & 7;
                let id = g.ids[i];
                // Hash zero also matches the cleared tail of a group.
                if id != 0 && same(id) {
                    cache_event!(Interned, lookup(true));
                    return Probe::Found(id);
                }
                candidates &= candidates - 1;
            }
            let free = find_eight(&g.ids, 0);
            if free != 0 {
                cache_event!(Interned, lookup(false));
                return Probe::Vacant(group * 8 + free.trailing_zeros() as usize);
            }
            group = (group + 1) & mask;
        }
    }

    /// The caller has reserved the arena row and made no index changes
    /// since the vacant probe. Return whether this insertion grew the page.
    /// At six entries per group this has the same 3/4 load as NodeIndex.
    #[inline(always)]
    pub(super) fn insert(
        &mut self,
        mut at: usize,
        hash: u32,
        id: u32,
        b: &mut Budget,
        reserved: &mut u64,
    ) -> R<bool> {
        let exhausted = self.remaining == 0;
        if exhausted {
            self.grow(b, reserved)?;
            at = Self::empty(&self.groups, hash);
        }
        let g = &mut self.groups[at / 8];
        debug_assert_ne!(id, 0);
        debug_assert_eq!(g.ids[at % 8], 0);
        g.hashes[at % 8] = hash;
        g.ids[at % 8] = id;
        self.remaining -= 1;
        Ok(exhausted)
    }

    fn empty(groups: &[Group], hash: u32) -> usize {
        let mask = groups.len() - 1;
        let mut j = hash as usize & mask;
        loop {
            let free = find_eight(&groups[j].ids, 0);
            if free != 0 {
                return 8 * j + free.trailing_zeros() as usize;
            }
            j = (j + 1) & mask;
        }
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self, b: &mut Budget, reserved: &mut u64) -> R<()> {
        let old = self.groups.len();
        let size = self.next_groups();
        charge_bytes(
            b,
            reserved,
            size.checked_mul(BYTES).ok_or(ResourceError::Counter)?,
        )?;
        let mut next = Vec::new();
        next.try_reserve_exact(size).map_err(|_| alloc_failed())?;
        next.resize(size, Group::default());
        for g in &self.groups {
            for (&id, &hash) in g.ids.iter().zip(&g.hashes) {
                if id == 0 {
                    break;
                }
                let i = Self::empty(&next, hash);
                next[i / 8].hashes[i % 8] = hash;
                next[i / 8].ids[i % 8] = id;
            }
        }
        self.groups = next;
        // Exactly six insertions per previous group led to this growth.
        // New groups now contribute six more entries apiece.
        self.remaining = (size - old) * 6;
        let freed = old as u64 * BYTES as u64;
        b.release(freed)?;
        *reserved = reserved
            .checked_sub(freed)
            .ok_or(ResourceError::Invariant)?;
        Ok(())
    }
}

crate::resource::charged::charged! { Page => 32 }

// Equal keys must select the same page regardless of the graph's current size.
// Keep recent applications and environment extensions in small working sets,
// even when a graph survives many declarations. Each page grows independently.
#[derive(Default)]
pub(super) struct Directory {
    pages: Vec<Page>,
    replacement: u64,
    // Keep the charge identical in counter builds. Release builds never
    // update the two diagnostic totals on the probe or insertion path.
    #[cfg_attr(not(feature = "cache-stats"), allow(dead_code))]
    totals: (usize, usize),
}
impl Directory {
    #[inline(always)]
    fn page(owner: u32) -> usize {
        // At one key per ID, a block of 4,096 typically takes 64 KiB.
        // Skew changes only the size of this particular table.
        (owner >> OWNER_BITS) as usize
    }

    pub(super) fn replacement_bytes(&self) -> u64 {
        self.replacement.max(
            logical(self.pages.len()) as u64 * crate::resource::charged::bytes::<Page>() as u64,
        )
    }

    #[inline]
    pub(super) fn probe(&self, owner: u32, hash: u32, same: impl Fn(u32) -> bool) -> Probe {
        match self.pages.get(Self::page(owner)) {
            Some(page) => page.probe(hash, same),
            None => {
                cache_event!(Interned, lookup(false));
                Probe::Vacant(0)
            }
        }
    }

    #[cold]
    #[inline(never)]
    fn ensure_page(&mut self, i: usize, b: &mut Budget, reserved: &mut u64) -> R<()> {
        let extra = i + 1 - self.pages.len();
        room(b, reserved, &mut self.pages, extra)?;
        self.pages.resize_with(i + 1, Page::default);
        Ok(())
    }

    #[inline(always)]
    pub(super) fn insert(
        &mut self,
        owner: u32,
        at: usize,
        hash: u32,
        id: u32,
        b: &mut Budget,
        reserved: &mut u64,
    ) -> R<()> {
        let i = Self::page(owner);
        if i >= self.pages.len() {
            self.ensure_page(i, b, reserved)?;
        }
        let page = &mut self.pages[i];
        #[cfg(feature = "cache-stats")]
        let old = page.groups.len();
        if page.insert(at, hash, id, b, reserved)? {
            self.replacement = self.replacement.max(page.replacement_bytes());
        }
        #[cfg(feature = "cache-stats")]
        {
            self.totals.0 += 1;
            self.totals.1 += page.groups.len() - old;
            cache_event!(
                Interned,
                admit(
                    self.totals.0,
                    self.totals.1 * 8,
                    (self.totals.1 * BYTES
                        + logical(self.pages.len()) * crate::resource::charged::bytes::<Page>())
                        as u64
                )
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_pages_keep_full_collisions_and_have_independent_capacity() {
        let mut d = Directory::default();
        let mut b = Budget::new();
        let mut reserved = 0;
        let hash = u32::MAX;
        for i in 1..=160 {
            for owner in [4095, 4096, 32769] {
                let value = owner + 100_000 * i;
                let Probe::Vacant(at) = d.probe(owner, hash, |word| word == value) else {
                    panic!("unexpected match")
                };
                d.insert(owner, at, hash, value, &mut b, &mut reserved)
                    .unwrap();
            }
        }
        let high = d.replacement_bytes();
        let before = d.pages[0].groups.len();
        for i in 161..=4096 {
            let Probe::Vacant(at) = d.probe(4096, hash, |_| false) else {
                unreachable!()
            };
            d.insert(4096, at, hash, i, &mut b, &mut reserved).unwrap();
        }
        assert_eq!(d.pages[0].groups.len(), before);
        assert!(d.replacement_bytes() > high);
        for i in 1..=160 {
            for owner in [4095, 4096, 32769] {
                let value = owner + 100_000 * i;
                assert!(
                    matches!(d.probe(owner,hash,|word| word==value),Probe::Found(word) if word==value)
                );
                assert!(matches!(d.probe(8192, hash, |_| true), Probe::Vacant(_)));
            }
        }
        drop(d);
        b.release(reserved).unwrap();
    }

    #[test]
    fn comparisons_keep_lane_order_and_all_hash_bits() {
        for mask in 0..256 {
            let keys = std::array::from_fn(|i| {
                if mask & (1 << i) != 0 {
                    u32::MAX
                } else {
                    0x7fff_ffff
                }
            });
            assert_eq!(find_eight(&keys, u32::MAX), mask);
            assert_eq!(find_eight(&keys, 0x7fff_ffff), mask ^ 255);
        }
    }

    #[test]
    fn full_hash_collisions_survive_wraparound_and_resizing() {
        let mut index = Page::default();
        let mut b = Budget::new();
        let mut reserved = 0;
        let hash = |id: u32| [0, u32::MAX, 1 << 31][(id % 3) as usize];
        for id in 1..=200 {
            let Probe::Vacant(at) = index.probe(hash(id), |x| {
                assert_ne!(x, 0);
                x == id
            }) else {
                panic!("unpublished ID")
            };
            index
                .insert(at, hash(id), id, &mut b, &mut reserved)
                .unwrap();
            for key in 1..=id {
                let hit = index.probe(hash(key), |x| x == key);
                assert!(matches!(hit, Probe::Found(v) if v == key));
            }
            assert_eq!(index.remaining + id as usize, index.groups.len() * 6);
            assert_eq!(reserved, index.groups.len() as u64 * BYTES as u64);
        }
        drop(index);
        b.release(reserved).unwrap();
    }

    #[test]
    fn failed_growth_keeps_old_groups_and_charges() {
        let mut index = Page::default();
        let mut b = Budget::new();
        let mut reserved = 0;
        for id in 1..=12 {
            let Probe::Vacant(at) = index.probe(0, |_| false) else {
                unreachable!()
            };
            index.insert(at, 0, id, &mut b, &mut reserved).unwrap();
        }
        assert_eq!(reserved, 128);
        let Probe::Vacant(at) = index.probe(0, |_| false) else {
            unreachable!()
        };
        // Leave one byte less than the replacement needs, then retry.
        let next = index.replacement_bytes();
        assert_eq!(next, (1 << OWNER_BITS) * 8);
        let extra = crate::resource::profile::MANAGED_LIVE_BYTES - reserved - (next - 1);
        b.reserve(extra).unwrap();
        assert!(matches!(
            index.insert(at, 0, 13, &mut b, &mut reserved),
            Err(KErr::Resource(ResourceError::Storage))
        ));
        assert_eq!(reserved, 128);
        assert_eq!(b.snapshot().live_capacity_bytes, extra + reserved);
        assert_eq!(index.remaining, 0);
        assert!(matches!(index.probe(0, |id| id == 12), Probe::Found(12)));
        assert!(matches!(index.probe(0, |id| id == 13), Probe::Vacant(i) if i == at));
        b.release(extra).unwrap();
        index.insert(at, 0, 13, &mut b, &mut reserved).unwrap();
        assert_eq!(reserved, next);
        assert!(matches!(index.probe(0, |id| id == 13), Probe::Found(13)));
        drop(index);
        b.release(reserved).unwrap();
    }
}
