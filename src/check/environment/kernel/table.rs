//! Bounded cache operations and charged storage growth.

use super::*;

#[inline]
fn hash_source(a: u32, b: u32, c: u32) -> u32 {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse4.2"))]
    {
        use std::arch::x86_64::{_mm_crc32_u32, _mm_crc32_u64};
        // SAFETY: this build requires SSE4.2.
        unsafe {
            _mm_crc32_u32(
                _mm_crc32_u64(0, u64::from(a) | (u64::from(b) << 32)) as u32,
                c,
            )
        }
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "sse4.2")))]
    {
        let h = [a, b, c].into_iter().fold(0x243f_6a88u64, |h, x| {
            (h ^ u64::from(x))
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .rotate_left(29)
        });
        (h ^ (h >> 31)) as u32
    }
}

impl MemoRows {
    // Keep the first dense allocation for the lifetime of this table.
    // Even while split_groups borrows spare rows, the first part must
    // fill before the second can hold any entries.
    const FIRST: usize = Exact::grow_at(MEMO_DENSE);

    #[inline(always)]
    fn len(&self) -> usize {
        self.first.len() + self.overflow.len()
    }
    #[inline]
    fn capacity(&self) -> usize {
        self.first.capacity() + self.overflow.capacity()
    }
    fn ensure(&mut self, n: usize) -> R<()> {
        debug_assert!(n >= self.len());
        // Once the first vector can hold the first dense table it
        // cannot grow again. Use any spare capacity it actually got.
        self.first
            .try_reserve_exact(Self::FIRST.min(n).saturating_sub(self.first.len()))
            .map_err(|_| alloc_failed())?;
        let first = self.first.capacity();
        if n > first {
            self.overflow
                .try_reserve_exact(n - first - self.overflow.len())
                .map_err(|_| alloc_failed())?;
        }
        Ok(())
    }
    #[inline(always)]
    fn push(&mut self, value: MemoSlot) {
        if self.first.len() < self.first.capacity() {
            self.first.push(value)
        } else {
            self.overflow.push(value)
        }
    }
    fn pop(&mut self) -> Option<MemoSlot> {
        self.overflow.pop().or_else(|| self.first.pop())
    }
}
impl std::ops::Index<usize> for MemoRows {
    type Output = MemoSlot;
    #[inline(always)]
    fn index(&self, i: usize) -> &MemoSlot {
        if i < self.first.len() {
            &self.first[i]
        } else {
            &self.overflow[i - self.first.len()]
        }
    }
}
impl std::ops::IndexMut<usize> for MemoRows {
    #[inline(always)]
    fn index_mut(&mut self, i: usize) -> &mut MemoSlot {
        if i < self.first.len() {
            &mut self.first[i]
        } else {
            &mut self.overflow[i - self.first.len()]
        }
    }
}

const _: () = assert!(
    4 * crate::resource::charged::bytes::<u32>()
        + 3 * crate::resource::charged::bytes::<MemoSlot>()
        <= 4 * Exact::SLOT
);
impl Exact {
    // Preserve the previous per-bucket reservation, including replacement
    // headroom. Each four buckets need four u32 words and at most three
    // MemoSlots. This bound also covers the smaller half-full tables.
    pub(super) const SLOT: usize = crate::resource::charged::bytes::<MemoSlot>();
    /// Double at half load, or three quarters from `MEMO_DENSE` onward,
    /// so a vacancy remains for migration and probing.
    #[inline]
    const fn grow_at(size: usize) -> usize {
        if size >= MEMO_DENSE {
            size / 4 * 3
        } else {
            size / 2
        }
    }
    // There can be holes in a group after a split. Compare all matching
    // fingerprints before taking the first available lane. A key in a
    // following group is possible only after every earlier group fills.
    #[inline(always)]
    fn locate(&self, key: &[u32; 4]) -> Probe {
        let mask = self.slots.len() - 1;
        let (groups, tail) = self.slots.as_chunks::<8>();
        debug_assert!(tail.is_empty());
        let mut at = key[0] as usize & mask & !7;
        loop {
            let lanes = &groups[at >> 3];
            let (mut hits, vacant) = Self::masks(lanes, key[0], mask as u32);
            while hits != 0 {
                let word = lanes[hits.trailing_zeros() as usize];
                let id = word & mask as u32;
                if self.entries[id as usize].key == *key {
                    return Probe::Found(id);
                }
                hits &= hits - 1;
            }
            if vacant != 0 {
                return Probe::Vacant(at + vacant.trailing_zeros() as usize);
            }
            at = (at + 8) & mask;
        }
    }
    const HOME: u32 = 1 << 31;
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    #[inline(always)]
    fn masks(lanes: &[u32; 8], hash: u32, mask: u32) -> (u32, u32) {
        use std::arch::x86_64::*;
        // SAFETY: one group has eight initialized 32-bit words, the load
        // is unaligned, and this binary requires AVX2.
        unsafe {
            let block = _mm256_loadu_si256(lanes.as_ptr().cast());
            let different = _mm256_xor_si256(block, _mm256_set1_epi32(hash as i32));
            let tags =
                _mm256_andnot_si256(_mm256_set1_epi32((mask | Self::HOME) as i32), different);
            let hits = _mm256_cmpeq_epi32(tags, _mm256_setzero_si256());
            let free = _mm256_cmpeq_epi32(block, _mm256_set1_epi32(-1));
            let matching = _mm256_andnot_si256(free, hits);
            (
                _mm256_movemask_ps(_mm256_castsi256_ps(matching)) as u32,
                _mm256_movemask_ps(_mm256_castsi256_ps(free)) as u32,
            )
        }
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
    #[inline(always)]
    fn masks(lanes: &[u32; 8], hash: u32, mask: u32) -> (u32, u32) {
        let mut hits = 0;
        let mut free = 0;
        for (i, &word) in lanes.iter().enumerate() {
            if word == NONE {
                free |= 1 << i;
            } else if (word ^ hash) & !(mask | Self::HOME) == 0 {
                hits |= 1 << i;
            }
        }
        (hits, free)
    }
    // The high bit marks an entry in its home group. The low bits index
    // dense rows. The unused all-ones index distinguishes a vacant lane.
    #[inline(always)]
    fn word(hash: u32, id: u32, mask: u32, at: usize) -> u32 {
        let home = (hash & mask) >> 3 == at as u32 >> 3;
        (hash & !(mask | Self::HOME)) | id | ((home as u32) << 31)
    }
    fn migrate(&mut self, id: u32, mask: u32) {
        let hash = self.entries[id as usize].key[0];
        let mut at = (hash & mask & !7) as usize;
        while self.slots[at] != NONE {
            at = (at + 1) & mask as usize;
        }
        self.slots[at] = Self::word(hash, id, mask, at);
    }

    #[inline]
    pub(super) fn dag_source(&self, e: u32, env: u32, li: u32) -> MemoProbe {
        let k = [hash_source(e, env, li), e, env, li];
        let size = self.slots.len();
        let index = if size == 0 {
            0
        } else {
            match self.locate(&k) {
                Probe::Found(id) => return MemoProbe::Hit(self.entries[id as usize].val),
                Probe::Vacant(index) => index,
            }
        };
        MemoProbe::Miss(MemoVacancy {
            size,
            index,
            key: k,
        })
    }
    /// Reuse the vacant slot from this key's probe in the current attempt.
    /// Entries are never removed or moved without a resize during an attempt.
    /// A filled vacancy or a resize therefore needs the ordinary insertion.
    #[inline]
    pub(super) fn insert_probed(
        &mut self,
        v: u32,
        vacancy: MemoVacancy,
        b: &mut Budget,
        reserved: &mut u64,
    ) -> R<()> {
        if v == NONE {
            return Err(KErr::Resource(ResourceError::Invariant));
        }
        let size = self.slots.len();
        if vacancy.size == size
            && self.entries.len() < Self::grow_at(size)
            && self.slots[vacancy.index] == NONE
        {
            self.publish(vacancy.index, vacancy.key, v);
            Ok(())
        } else {
            self.insert(vacancy.key, v, b, reserved)
        }
    }
    fn insert(&mut self, k: [u32; 4], v: u32, b: &mut Budget, reserved: &mut u64) -> R<()> {
        if self.slots.is_empty() {
            charge_bytes(b, reserved, LOSSY_START * Self::SLOT)?;
            self.grow_to(LOSSY_START)?;
        } else if self.entries.len() >= Self::grow_at(self.slots.len()) {
            let old_size = self.slots.len();
            let grown = old_size.checked_mul(2).ok_or(ResourceError::Counter)?;
            // SLOT is exactly one MemoSlot. Once the first part is
            // full, it stays in place and remains charged. Only the
            // directory and the later rows can need replacements.
            let keep = if old_size >= MEMO_DENSE {
                MemoRows::FIRST
            } else {
                0
            };
            let new_bytes = (grown - keep)
                .checked_mul(Self::SLOT)
                .ok_or(ResourceError::Counter)?;
            let old_bytes = (old_size - keep)
                .checked_mul(Self::SLOT)
                .ok_or(ResourceError::Counter)?;
            // Reserve before either allocation. On failure the attempt
            // owner retires every successful reservation.
            charge_bytes(b, reserved, new_bytes)?;
            self.grow_to(grown)?;
            let old_bytes = u64::try_from(old_bytes).map_err(|_| ResourceError::Counter)?;
            let remaining = reserved
                .checked_sub(old_bytes)
                .ok_or(ResourceError::Invariant)?;
            b.release(old_bytes)?;
            *reserved = remaining;
        }
        match self.locate(&k) {
            Probe::Found(id) => self.entries[id as usize].val = v,
            Probe::Vacant(at) => self.publish(at, k, v),
        }
        Ok(())
    }
    #[inline]
    fn publish(&mut self, at: usize, key: [u32; 4], val: u32) {
        let size = self.slots.len();
        let id = self.entries.len();
        debug_assert!(id < Self::grow_at(size) && id < self.entries.capacity());
        self.entries.push(MemoSlot { key, val });
        self.slots[at] = Self::word(key[0], id as u32, (size - 1) as u32, at);
        cache_event!(
            Evaluation,
            admit(self.entries.len(), size, (size * Self::SLOT) as u64)
        );
    }
    // Rebuild just the directory. Each key keeps its insertion index.
    fn split_groups(&mut self, split: u32, mask: u32) {
        // Each entry stored in its home group stays in the same lane
        // or moves to its twin in the upper half. The directory still
        // carries the distinguishing hash bit. Only displaced keys need
        // a fresh probe, after both halves have received all home keys.
        let (lo, hi) = self.slots.split_at_mut(split as usize);
        let n = self.entries.len();
        // One extra row per displaced key fits the newly reserved half.
        debug_assert!(self.entries.capacity() >= 2 * n);
        for (low, high) in lo
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(hi.as_chunks_mut::<8>().0)
        {
            let words = *low;
            if words.iter().copied().fold(u32::MAX, |a, b| a & b) & Self::HOME == 0 {
                for word in words {
                    if word & Self::HOME == 0 {
                        self.entries.push(MemoSlot {
                            key: [0; 4],
                            val: word & (split - 1),
                        });
                    }
                }
            }
            // Clear the split bit where it becomes part of the row index.
            // Test the empty sentinel separately since it has both bits set.
            for i in 0..8 {
                let word = words[i];
                low[i] = if word & (Self::HOME | split) == Self::HOME {
                    word
                } else {
                    NONE
                };
                high[i] = if (word & (Self::HOME | split) == Self::HOME | split) & (word != NONE) {
                    word & !split
                } else {
                    NONE
                };
            }
        }
        while self.entries.len() > n {
            let id = self.entries.pop().unwrap().val;
            self.migrate(id, mask);
        }
    }

    fn grow_to(&mut self, size: usize) -> R<()> {
        // Keep the high bit available for HOME even with a larger budget.
        // The 96 GiB profile would already decline the 120 GiB reservation.
        if size > Self::HOME as usize {
            return Err(ResourceError::Storage.into());
        }
        let mask = (size - 1) as u32;
        self.entries.ensure(Self::grow_at(size))?;
        self.slots
            .try_reserve_exact(size - self.slots.len())
            .map_err(|_| alloc_failed())?;
        let old = self.slots.len();
        self.slots.resize(size, NONE);
        if old != 0 {
            debug_assert_eq!(size, 2 * old);
            self.split_groups(old as u32, mask);
        }
        Ok(())
    }
}
pub(super) fn alloc_failed() -> KErr {
    KErr::Resource(ResourceError::Allocation)
}
/// Reserve `bytes` of storage before the allocator is entered.
pub(super) fn charge_bytes(b: &mut Budget, reserved: &mut u64, bytes: usize) -> R<()> {
    let bytes = u64::try_from(bytes).map_err(|_| KErr::Resource(ResourceError::Counter))?;
    b.reserve(bytes)?;
    *reserved += bytes;
    Ok(())
}
/// Logical capacity of a store holding `n` elements.
pub(super) fn logical(n: usize) -> usize {
    n.max(4).next_power_of_two()
}
/// Room for `extra` more elements of a long-lived store. Charges follow the
/// logical capacity, which depends only on this attempt's length: storage is
/// reserved whenever it doubles, before any fallible reallocation. Capacity
/// kept from earlier attempts is reused. Copying on growth is not charged as
/// work: it is bounded by twice the reserved storage.
#[inline]
pub(super) fn room<T: crate::resource::charged::Charged>(
    b: &mut Budget,
    reserved: &mut u64,
    v: &mut Vec<T>,
    extra: usize,
) -> R<()> {
    let n = v.len();
    // Only an empty store or a power-of-two length can cross a logical step.
    if extra == 1 && n != 0 && (n < 4 || !n.is_power_of_two()) && v.capacity() > n {
        return Ok(());
    }
    room_slow(b, reserved, v, extra)
}
#[cold]
fn room_slow<T: crate::resource::charged::Charged>(
    b: &mut Budget,
    reserved: &mut u64,
    v: &mut Vec<T>,
    extra: usize,
) -> R<()> {
    let (now, next) = (logical(v.len()), logical(v.len() + extra));
    if next > now || v.is_empty() {
        let from = if v.is_empty() { 0 } else { now };
        charge_bytes(
            b,
            reserved,
            (next - from) * crate::resource::charged::bytes::<T>(),
        )?;
    }
    if v.capacity() - v.len() < extra {
        v.try_reserve_exact(next - v.len())
            .map_err(|_| alloc_failed())?;
    }
    Ok(())
}
/// Fallible physical growth with no storage reservation of its own. The caller
/// must supply the owner's charge or an explicit fixed bound. In particular,
/// a bound on one spine does not bound nested buffers: all pooled u32 traversal
/// buffers use `scratch_room` instead of this helper.
pub(super) fn spare<T>(v: &mut Vec<T>, extra: usize) -> R<()> {
    if v.capacity() - v.len() >= extra {
        return Ok(());
    }
    let want = (v.len() + extra).max(v.capacity() * 2).max(8);
    v.try_reserve_exact(want - v.len())
        .map_err(|_| alloc_failed())
}
/// A fallible copy of a short slice (level instances, literal digits).
pub(super) fn copied<T: Copy>(s: &[T]) -> R<Vec<T>> {
    let mut v = Vec::new();
    spare(&mut v, s.len())?;
    v.extend_from_slice(s);
    Ok(v)
}
/// Bytes charged for a hash table able to hold `capacity` entries (at most
/// two buckets per entry, one control byte each, plus a group of slack).
pub(super) fn map_bytes<K, V>(capacity: usize) -> usize
where
    (K, V): crate::resource::charged::Charged,
{
    2 * capacity * (crate::resource::charged::bytes::<(K, V)>() + 1) + 16
}
/// Insert into an exact table, growing it fallibly with storage reserved first.
pub(super) fn map_put<K: std::hash::Hash + Eq, V>(
    b: &mut Budget,
    reserved: &mut u64,
    m: &mut Map<K, V>,
    k: K,
    v: V,
) -> R<()>
where
    (K, V): crate::resource::charged::Charged,
{
    let n = m.len();
    if n != 0 && (n < 4 || !n.is_power_of_two()) && n < m.capacity() {
        m.insert(k, v);
        return Ok(());
    }
    // Replacing an existing inline value creates no slot: neither logical
    // storage nor physical capacity grows, even at an admission checkpoint.
    if n != 0
        && let Some(old) = m.get_mut(&k)
    {
        *old = v;
        return Ok(());
    }
    // A nonempty physical rehash owns old and replacement buffers together,
    // even when logical capacity is unchanged (for example, at length seven).
    // Reuse the existing coarse replacement bound; failed admission/allocation
    // leaves every successful reservation with the attempt's cleanup owner.
    let overlap = if n != 0 && n == m.capacity() {
        map_bytes::<K, V>(logical(n + 1))
    } else {
        0
    };
    if overlap != 0 {
        charge_bytes(b, reserved, overlap)?;
    }
    // Charged by logical capacity, as `room` does.
    let (now, next) = (logical(m.len()), logical(m.len() + 1));
    if next > now || m.is_empty() {
        let from = if m.is_empty() {
            0
        } else {
            map_bytes::<K, V>(now)
        };
        charge_bytes(b, reserved, map_bytes::<K, V>(next) - from)?;
    }
    if m.len() == m.capacity() {
        m.try_reserve(next - m.len()).map_err(|_| alloc_failed())?;
    }
    m.insert(k, v);
    if overlap != 0 {
        let remaining = reserved
            .checked_sub(overlap as u64)
            .ok_or(ResourceError::Invariant)?;
        b.release(overlap as u64)?;
        *reserved = remaining;
    }
    Ok(())
}
#[cfg(test)]
mod evaluation_tests {
    use super::*;

    fn miss(memo: &Exact, e: u32) -> MemoVacancy {
        let MemoProbe::Miss(place) = memo.dag_source(e, 0, NONE) else {
            panic!("unexpected hit")
        };
        place
    }
    #[test]
    fn recursive_evaluation_may_claim_the_slot_or_grow_the_table() {
        let mut memo = Exact::default();
        let mut budget = Budget::new();
        let mut reserved = 0;

        // An outer miss can precede creation of the table or a later resize.
        // Each inner evaluation may even publish the same key first.
        for i in 0..(LOSSY_START as u32 * 2) {
            let outer = miss(&memo, i);
            let inner = miss(&memo, i);
            memo.insert_probed(i, inner, &mut budget, &mut reserved)
                .unwrap();
            memo.insert_probed(100 + i, outer, &mut budget, &mut reserved)
                .unwrap();
            assert_eq!(memo.entries.len(), i as usize + 1);
        }
        assert!(memo.slots.len() > LOSSY_START);
        for i in 0..memo.entries.len() as u32 {
            assert!(matches!(memo.dag_source(i, 0, NONE),MemoProbe::Hit(v) if v==100+i));
        }
        assert_eq!(reserved, (memo.slots.len() * Exact::SLOT) as u64);
    }

    #[test]
    fn dense_growth_keeps_the_first_rows_and_their_charge() {
        let mut memo = Exact::default();
        let mut budget = Budget::new();
        let mut reserved = 0;

        let edge = MemoRows::FIRST;
        for i in 0..edge {
            let slot = miss(&memo, i as u32);
            memo.insert_probed(i as u32, slot, &mut budget, &mut reserved)
                .unwrap();
        }
        assert_eq!(memo.slots.len(), MEMO_DENSE);
        let first = memo.entries.first.as_ptr();
        let retained = (edge * std::mem::size_of::<MemoSlot>()) as u64;
        let old = reserved;
        let slot = miss(&memo, edge as u32);
        memo.insert_probed(edge as u32, slot, &mut budget, &mut reserved)
            .unwrap();
        assert_eq!(memo.entries.first.as_ptr(), first);
        assert_eq!(
            memo.entries.overflow.len(),
            (edge + 1).saturating_sub(memo.entries.first.capacity())
        );
        assert_eq!(reserved, 2 * old);
        assert_eq!(
            budget.snapshot().peak_live_capacity_bytes,
            old + reserved - retained
        );
        for i in [0, edge - 1, edge] {
            assert!(
                matches!(memo.dag_source(i as u32, 0, NONE), MemoProbe::Hit(v) if v == i as u32)
            );
        }
    }

    #[test]
    fn equal_fingerprints_still_compare_the_full_key() {
        let mut memo = Exact::default();
        let mut b = Budget::new();
        let mut reserved = 0;
        for i in 0..100 {
            let k = [NONE, NONE - i, i, NONE];
            memo.insert(k, i, &mut b, &mut reserved).unwrap();
        }
        for i in 0..100 {
            let k = [NONE, NONE - i, i, NONE];
            assert!(
                matches!(memo.locate(&k), Probe::Found(id) if memo.entries[id as usize].val == i)
            );
        }
        assert!(matches!(
            memo.locate(&[NONE, NONE - 100, 100, NONE]),
            Probe::Vacant(_)
        ));
    }
    #[test]
    fn lookup_starts_at_the_home_group_and_stops_at_the_first_vacancy() {
        // Cover every position in an eight-word group and wrap at
        // every distance. The hash tag also matches the empty marker.
        for start in 0..32 {
            let mut memo = Exact::default();
            memo.grow_to(32).unwrap();
            for i in 0..15 {
                let key = [!31 | start, i, 0, 0];
                let next = (((start & !7) + i) & 31) as usize;
                assert!(matches!(memo.locate(&key), Probe::Vacant(at) if at == next));
                // A different tag skips whole groups of these entries.
                let other = [start, i, 0, 0];
                assert!(matches!(memo.locate(&other), Probe::Vacant(at) if at == next));
                memo.publish(next, key, i);
                assert!(matches!(memo.locate(&key), Probe::Found(id) if id == i));
            }
        }
    }

    #[test]
    fn directory_growth_never_overwrites_the_home_bit() {
        let mut memo = Exact::default();
        assert!(matches!(
            memo.grow_to(Exact::HOME as usize + 1),
            Err(KErr::Resource(ResourceError::Storage))
        ));
        assert!(memo.slots.is_empty());
    }

    #[test]
    fn split_rechecks_displaced_hits_beyond_the_end_and_across_vacancies() {
        // Pick a final group, alternating the hash bit that selects its
        // upper and lower twins. Fill the group and overflow through zero.
        let mut memo = Exact::default();
        memo.grow_to(64).unwrap();
        let mut rows = Vec::new();
        for round in 0..9u32 {
            let old = memo.slots.len();
            let n = Exact::grow_at(old);
            let mut i = 0u32;
            while rows.len() < n {
                let tag = match i % 5 {
                    0 => u32::MAX,
                    1 => (old as u32) - 1,
                    2 => 0,
                    3 => (old as u32) * 2,
                    _ => i.wrapping_mul(0x9e37_79b9),
                };
                let key = [tag, round, i, 0];
                let val = rows.len() as u32;
                let Probe::Vacant(index) = memo.locate(&key) else {
                    panic!("duplicate input")
                };
                memo.publish(index, key, val);
                rows.push(key);
                i += 1;
            }
            memo.grow_to(old * 2).unwrap();
            assert_eq!(memo.entries.len(), n);
            assert_eq!(memo.slots.iter().filter(|&&w| w != NONE).count(), n);
            for (id, key) in rows.iter().enumerate() {
                assert!(matches!(memo.locate(key), Probe::Found(v) if v as usize == id));
                let mut missing = *key;
                missing[3] = 1;
                assert!(matches!(memo.locate(&missing), Probe::Vacant(_)));
            }
        }
    }
}
