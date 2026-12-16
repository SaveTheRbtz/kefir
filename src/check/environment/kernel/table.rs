//! Bounded cache operations and charged storage growth.

use super::*;

#[inline]
fn hash_words<const N: usize>(words: [u32; N]) -> u64 {
    #[cfg(all(
        feature = "short-graph-hash",
        target_arch = "x86_64",
        target_feature = "sse4.2"
    ))]
    {
        use std::arch::x86_64::{_mm_crc32_u32, _mm_crc32_u64};
        let mut hash = 0x243f_6a88u64;
        let (pairs, last) = words.as_chunks::<2>();
        // SAFETY: the native target enables SSE4.2.
        unsafe {
            for &[lo, hi] in pairs {
                hash = _mm_crc32_u64(hash, u64::from(lo) | (u64::from(hi) << 32));
            }
            if let &[word] = last {
                hash = u64::from(_mm_crc32_u32(hash as u32, word));
            }
        }
        hash
    }
    #[cfg(not(all(
        feature = "short-graph-hash",
        target_arch = "x86_64",
        target_feature = "sse4.2"
    )))]
    {
        words.into_iter().fold(0x243f_6a88u64, |h, x| {
            (h ^ u64::from(x))
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .rotate_left(29)
        })
    }
}
/// Stored keys include a nonzero epoch. Before an epoch repeats the
/// entire allocation is cleared, including any retained high buckets.
pub(super) trait Stamp<K>: Copy + Eq {
    const MAX_EPOCH: u32;
    fn pack(epoch: NonZeroU32, key: K) -> Self;
    fn epoch(self) -> u32;
    fn key(self) -> K;
}
impl<K: Copy + Eq> Stamp<K> for (NonZeroU32, K) {
    const MAX_EPOCH: u32 = u32::MAX;
    fn pack(epoch: NonZeroU32, key: K) -> Self {
        (epoch, key)
    }
    fn epoch(self) -> u32 {
        self.0.get()
    }
    fn key(self) -> K {
        self.1
    }
}
// The argument sequence is rechecked in the cell arena. Its lookup
// fingerprint leaves room for an eight-bit epoch in the same word.
impl Stamp<SequenceKey> for NonZeroU32 {
    const MAX_EPOCH: u32 = u8::MAX as u32;
    fn pack(epoch: NonZeroU32, key: SequenceKey) -> Self {
        debug_assert!(
            epoch.get() <= Self::MAX_EPOCH && key.0 & (Self::MAX_EPOCH << SEQUENCE_BITS) == 0
        );
        NonZeroU32::new(epoch.get().rotate_left(SEQUENCE_BITS) | key.0)
            .expect("rotating a nonzero epoch preserves a set bit")
    }
    fn epoch(self) -> u32 {
        self.get() >> SEQUENCE_BITS & Self::MAX_EPOCH
    }
    fn key(self) -> SequenceKey {
        SequenceKey(self.get() & !(Self::MAX_EPOCH << SEQUENCE_BITS))
    }
}
impl LossyKey for EnvKey {
    type Stamp = (NonZeroU32, Self);
    #[cfg(feature = "cache-stats")]
    fn cache<V>() -> crate::cache_stats::Cache {
        crate::cache_stats::Cache::Bindings
    }
    #[inline]
    fn mix(&self) -> u64 {
        hash_words([self.parent, self.val, NONE])
    }
}
impl LossyKey for SequenceKey {
    type Stamp = NonZeroU32;
    #[cfg(feature = "cache-stats")]
    fn cache<V>() -> crate::cache_stats::Cache {
        crate::cache_stats::Cache::Cells
    }
    #[inline]
    fn mix(&self) -> u64 {
        u64::from(self.0)
    }
}
impl LossyKey for (u32, u32) {
    type Stamp = (NonZeroU32, Self);
    #[cfg(feature = "cache-stats")]
    fn cache<V>() -> crate::cache_stats::Cache {
        crate::cache_stats::Cache::Equality
    }
    #[inline]
    fn mix(&self) -> u64 {
        hash_words([self.0, self.1])
    }
}
impl LossyKey for (u32, u32, u32) {
    type Stamp = (NonZeroU32, Self);
    #[cfg(feature = "cache-stats")]
    fn cache<V>() -> crate::cache_stats::Cache {
        crate::cache_stats::Cache::Cells
    }
    #[inline]
    fn mix(&self) -> u64 {
        hash_words([self.0, self.1, self.2])
    }
}
impl LossyKey for (u32, u32, u32, u32, u32, u32) {
    type Stamp = (NonZeroU32, Self);
    #[cfg(feature = "cache-stats")]
    fn cache<V>() -> crate::cache_stats::Cache {
        if std::mem::size_of::<V>() == 0 {
            crate::cache_stats::Cache::Syntax
        } else {
            crate::cache_stats::Cache::Closures
        }
    }
    #[inline]
    fn mix(&self) -> u64 {
        hash_words([self.0, self.1, self.2, self.3, self.4, self.5])
    }
}
impl LossyKey for (u32, u32, u32, u32, u32) {
    type Stamp = (NonZeroU32, Self);
    #[cfg(feature = "cache-stats")]
    fn cache<V>() -> crate::cache_stats::Cache {
        crate::cache_stats::Cache::Values
    }
    #[inline]
    fn mix(&self) -> u64 {
        hash_words([self.0, self.1, self.2, self.3, self.4])
    }
}
impl<K: LossyKey, V: Copy> Default for Lossy<K, V> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            spare: Vec::new(),
            size: 0,
            used: 0,
            lookups: 0,
            hits: 0,
            off: false,
            generation: NonZeroU32::MIN,
        }
    }
}
impl<K: LossyKey, V: Copy> Lossy<K, V>
where
    Option<(K::Stamp, V)>: crate::resource::charged::Charged,
{
    // Charge the adopted packed bucket representation. Logical live slots,
    // rather than allocator slack kept across attempts, decide reservations.
    pub(super) const SLOT: usize = crate::resource::charged::bytes::<Option<(K::Stamp, V)>>();
    #[inline]
    pub(super) fn index(&self, k: &K, size: usize) -> usize {
        Self::key_hash(k) & (size - 1)
    }
    #[inline]
    pub(super) fn get(&self, k: &K) -> Option<&V> {
        if self.size == 0 {
            #[cfg(feature = "cache-stats")]
            K::cache::<V>().lookup(false);
            return None;
        }
        self.get_hashed(k, Self::key_hash(k))
    }
    /// The supplied hash is exactly key_hash(k), never a masked bucket index.
    /// Complete-key comparison and the existing generation/scope guard remain
    /// mandatory; a hash alone authorizes no reuse.
    #[inline]
    pub(super) fn get_hashed(&self, k: &K, hash: usize) -> Option<&V> {
        let result = self.candidate_hashed(k, hash);
        #[cfg(feature = "cache-stats")]
        K::cache::<V>().lookup(result.is_some());
        result
    }

    #[inline]
    pub(super) fn candidate_hashed(&self, k: &K, hash: usize) -> Option<&V> {
        debug_assert_eq!(hash, Self::key_hash(k));
        if self.size == 0 {
            return None;
        }
        match &self.slots[hash & (self.size - 1)] {
            Some((stamp, v)) if *stamp == K::Stamp::pack(self.generation, *k) => Some(v),
            _ => None,
        }
    }
    /// Reuse the same folded full-key hash, never an old
    /// bucket index. A later growth still masks with the new logical size.
    /// Every hit still compares the complete key in the original cache scope.
    #[inline]
    pub(super) fn key_hash(k: &K) -> usize {
        let h = k.mix();
        (h ^ (h >> 31)) as usize
    }
    #[inline]
    pub(super) fn probe_hashed(&mut self, k: &K, hash: usize) -> Option<V> {
        self.lookups += 1;
        let r = self.get_hashed(k, hash).copied();
        if r.is_some() {
            self.hits += 1;
        }
        r
    }
    /// Forget every entry and return to logical size zero, keeping capacity.
    pub(super) fn reset(&mut self) {
        self.next_generation();
        self.size = 0;
        self.used = 0;
        self.lookups = 0;
        self.hits = 0;
        self.off = false;
    }
    pub(super) fn next_generation(&mut self) {
        if let Some(next) = self
            .generation
            .checked_add(1)
            .filter(|n| n.get() <= K::Stamp::MAX_EPOCH)
        {
            self.generation = next;
        } else {
            // Before reusing epoch one, clear every physically held bucket.
            // This is also the old generation-wrap rule; zero is never live.
            self.slots.iter_mut().for_each(|s| *s = None);
            self.spare.iter_mut().for_each(|s| *s = None);
            self.generation = NonZeroU32::MIN;
        }
    }
    /// Off after enough lookups with a hit rate below 1/50 (sticky).
    pub(super) fn review(&mut self) {
        if !self.off && self.lookups > LOSSY_REVIEW && self.hits * 50 < self.lookups {
            self.off = true;
            self.used = 0;
        }
    }
    #[inline]
    pub(super) fn contains(&self, k: &K) -> bool {
        self.get(k).is_some()
    }
    /// Optional publishers may use only vacant current-generation buckets.
    /// Placement depends on logical size, even when physical slots are reused.
    #[inline]
    pub(super) fn bucket_vacant(&self, k: &K) -> bool {
        !self.off
            && (self.size == 0
                || !matches!(self.slots[self.index(k, self.size)], Some((s, _)) if s.epoch() == self.generation.get()))
    }
    /// Insert, growing the logical table with its storage reserved first.
    #[inline(always)]
    pub(super) fn insert(&mut self, k: K, v: V, b: &mut Budget, reserved: &mut u64) -> R<()> {
        if self.off {
            return Ok(());
        }
        let hash = Self::key_hash(&k);
        self.insert_hashed(k, v, hash, b, reserved)
    }
    /// Caller hash is for exactly k; remask after any fallible logical growth.
    #[inline(always)]
    pub(super) fn insert_hashed(
        &mut self,
        k: K,
        v: V,
        hash: usize,
        b: &mut Budget,
        reserved: &mut u64,
    ) -> R<()> {
        if self.off {
            return Ok(());
        }
        if self.size == 0 || (self.used * 4 > self.size && self.size < LOSSY_CAP) {
            self.grow_for_insert(b, reserved)?;
        }
        let g = self.generation;
        debug_assert_eq!(hash, Self::key_hash(&k));
        let i = hash & (self.size - 1);
        // Once the table stops growing, only instrumentation needs
        // the occupancy count. Avoid a demand read on a blind insertion.
        if (cfg!(feature = "cache-stats") || self.size < LOSSY_CAP)
            && !matches!(self.slots[i], Some((x, _)) if x.epoch() == g.get())
        {
            self.used += 1;
        }
        #[cfg(feature = "cache-stats")]
        {
            let current = self.slots[i]
                .as_ref()
                .filter(|(old, _)| old.epoch() == g.get());
            if current.is_none_or(|(stamp, _)| stamp.key() != k) {
                if current.is_some() {
                    K::cache::<V>().evict();
                }
                K::cache::<V>().admit(self.used, self.size, (self.size * Self::SLOT) as u64);
            }
        }
        self.slots[i] = Some((K::Stamp::pack(g, k), v));
        Ok(())
    }
    #[cold]
    #[inline(never)]
    fn grow_for_insert(&mut self, b: &mut Budget, reserved: &mut u64) -> R<()> {
        if self.size == 0 {
            charge_bytes(b, reserved, LOSSY_START * Self::SLOT)?;
            physical(&mut self.slots, LOSSY_START)?;
            self.size = LOSSY_START;
        } else if self.used * 4 > self.size && self.size < LOSSY_CAP {
            let grown = self.size * 2;
            charge_bytes(b, reserved, (grown - self.size) * Self::SLOT)?;
            physical(&mut self.slots, grown)?;
            // Doubling the mask splits old bucket i into i or i+size. Only
            // reset changes the generation, and size never shrinks within one,
            // so no upper-half bucket holds a current row: a row whose new
            // bit is set moves up and leaves its bucket vacant, every other
            // row stays. Migration preserves exactly `used` live rows and the
            // placement a fresh insertion at the grown size would choose.
            let g = self.generation;
            let (low, high) = self.slots[..grown].split_at_mut(self.size);
            for (row, up) in low.iter_mut().zip(high.iter_mut()) {
                if let Some((entry, _)) = row
                    && entry.epoch() == g.get()
                    && Self::key_hash(&entry.key()) & self.size != 0
                {
                    debug_assert!(!matches!(up, Some((e, _)) if e.epoch() == g.get()));
                    *up = row.take();
                }
            }
            self.size = grown;
        }
        Ok(())
    }
    /// Physical capacity held for reuse.
    pub(super) fn held(&self) -> usize {
        (self.slots.capacity() + self.spare.capacity()) * Self::SLOT
    }
}

impl Resettable for Exact {
    /// Forget the previous attempt in constant time. Growth initializes
    /// each bucket before it can be probed again.
    fn reset_table(&mut self) {
        self.slots.clear();
        self.entries.clear();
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
    fn grow_at(size: usize) -> usize {
        if size >= MEMO_DENSE {
            size / 4 * 3
        } else {
            size / 2
        }
    }
    #[inline]
    pub(super) fn pack(k: &MemoKey) -> Option<[u32; 4]> {
        let (e, li, tag, k1, k2) = *k;
        // The top source bit separates ordinary and packed binding keys. A
        // source that cannot be represented simply bypasses this optional memo.
        if e >= 1 << 31 {
            return None;
        }
        if tag == 4 {
            return Some([e | (1 << 31), li, k1, k2]);
        }
        (li < MEMO_LEVEL_INSTANCES && tag < 4).then_some([e, li | tag << 30, k1, k2])
    }
    /// For fixed tail words every step on the expression word is reversible:
    /// a fixed xor, odd multiplication, or xor with a right shift. Equality
    /// of all four stored words is therefore exactly equality of packed keys.
    /// The first word alone is only a bucket hash, including after doubling.
    #[inline]
    pub(super) fn encode([expression, instance, first, second]: [u32; 4]) -> [u32; 4] {
        // Source recipes put their raw environment in the third word,
        // and a digest of the bindings they read in the fourth. Ignore
        // the raw scope for placement. For a fixed tail this remains a
        // reversible transform, including packed keys with this marker.
        let place = if second >= 1 << 31 { 0 } else { first };
        let salt = Self::salt(instance, place, second);
        let x = (expression ^ salt).wrapping_mul(0x9e37_79b1);
        [x ^ (x >> 16), instance, first, second]
    }

    #[cfg(all(
        feature = "short-graph-hash",
        target_arch = "x86_64",
        target_feature = "sse4.2"
    ))]
    #[inline]
    fn salt(instance: u32, first: u32, second: u32) -> u32 {
        // Instance seeds the CRC and both binding words form one operand.
        // The reversible expression permutation still retains the complete key.
        let bindings = u64::from(first) | (u64::from(second) << 32);
        // SAFETY: this native target requires SSE4.2.
        unsafe { std::arch::x86_64::_mm_crc32_u64(u64::from(instance), bindings) as u32 }
    }
    #[cfg(not(all(
        feature = "short-graph-hash",
        target_arch = "x86_64",
        target_feature = "sse4.2"
    )))]
    #[inline]
    fn salt(instance: u32, first: u32, second: u32) -> u32 {
        let bindings = (u64::from(second) << 32) | u64::from(first);
        let scope = u64::from(instance).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let h = (bindings ^ scope).wrapping_mul(0xd6e8_feb8_6659_fd93);
        (h ^ (h >> 32)) as u32
    }

    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    #[inline(always)]
    fn locate_where(&self, key: &[u32; 4], same: &impl Fn(&[u32; 4], &[u32; 4]) -> bool) -> Probe {
        use std::arch::x86_64::*;
        let (groups, tail) = self.slots.as_chunks::<8>();
        debug_assert!(tail.is_empty());
        let mask = self.slots.len() - 1;
        let hash = key[0] as usize;
        let mut at = hash & mask & !7;
        let mut active = u32::MAX << (hash & 7);
        loop {
            let lanes = &groups[at >> 3];
            // SAFETY: eight initialized 32-bit directory entries, unaligned
            // load, and AVX2 is required by this binary. Hash agreement only
            // authorizes the complete key comparison below.
            let mut bits = unsafe {
                let block = _mm256_loadu_si256(lanes.as_ptr().cast());
                let different = _mm256_xor_si256(block, _mm256_set1_epi32(hash as i32));
                let tags = _mm256_andnot_si256(_mm256_set1_epi32(mask as i32), different);
                let hits = _mm256_cmpeq_epi32(tags, _mm256_setzero_si256());
                let empty = _mm256_cmpeq_epi32(block, _mm256_set1_epi32(-1));
                _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_or_si256(hits, empty))) as u32
            };
            bits &= active;
            active = u32::MAX;
            while bits != 0 {
                let index = at + bits.trailing_zeros() as usize;
                let word = self.slots[index];
                if word == NONE {
                    return Probe::Vacant(index);
                }
                let id = word & mask as u32;
                if same(&self.entries[id as usize].key, key) {
                    return Probe::Found(id);
                }
                bits &= bits - 1;
            }
            at = (at + 8) & mask;
        }
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
    #[inline]
    fn locate_where(&self, key: &[u32; 4], same: &impl Fn(&[u32; 4], &[u32; 4]) -> bool) -> Probe {
        let size = self.slots.len();
        let mask = size - 1;
        let hash = key[0];
        let mut at = hash as usize & mask;
        loop {
            let word = self.slots[at];
            if word == NONE {
                return Probe::Vacant(at);
            }
            // For a power-of-two size the index consumes just the mask
            // bits. Compare all remaining hash bits before loading a row.
            if ((word ^ hash) as usize) < size {
                let id = word & mask as u32;
                if same(&self.entries[id as usize].key, key) {
                    return Probe::Found(id);
                }
            }
            at = (at + 1) & mask;
        }
    }

    #[inline]
    fn locate(&self, key: &[u32; 4]) -> Probe {
        self.locate_where(key, &|a, b| a == b)
    }

    #[inline]
    pub(super) fn probe(&self, k: &MemoKey) -> MemoProbe {
        self.probe_where(k, &|a, b| a == b)
    }

    // Tag 3 denotes an ordinary environment. Its suffix field can hold
    // only a skip through 31 or zero. The high marker keeps these source
    // recipes separate. Packed keys have the opposite source high bit.
    #[inline]
    pub(super) fn source_recipe(
        &self,
        e: u32,
        li: u32,
        env: u32,
        digest: u32,
        same: impl Fn(u32) -> bool,
    ) -> MemoProbe {
        let key = (e, li, 3, env, digest | (1 << 31));
        self.probe_where(&key, &|old, new| {
            old[0] == new[0] && old[1] == new[1] && old[3] == new[3] && same(old[2])
        })
    }

    #[inline]
    fn probe_where(&self, k: &MemoKey, same: &impl Fn(&[u32; 4], &[u32; 4]) -> bool) -> MemoProbe {
        let result = self.probe_key(k, same);
        cache_event!(Evaluation, lookup(matches!(result, MemoProbe::Hit(_))));
        result
    }
    #[inline]
    fn probe_key(&self, k: &MemoKey, same: &impl Fn(&[u32; 4], &[u32; 4]) -> bool) -> MemoProbe {
        let Some(k) = Self::pack(k) else {
            return MemoProbe::Miss(None);
        };
        let k = Self::encode(k);
        // A zero-sized table has no slot. Keep the encoded key for the
        // ordinary insert. The zero growth threshold rules out direct use.
        if self.slots.is_empty() {
            return MemoProbe::Miss(Some(MemoVacancy {
                size: 0,
                index: 0,
                key: k,
            }));
        }
        match self.locate_where(&k, same) {
            Probe::Found(id) => MemoProbe::Hit(self.entries[id as usize].val),
            Probe::Vacant(index) => MemoProbe::Miss(Some(MemoVacancy {
                size: self.slots.len(),
                index,
                key: k,
            })),
        }
    }
    /// Reuse the vacant slot from this key's probe in the current attempt.
    /// Entries are never removed or moved without a resize during an attempt.
    /// A filled vacancy or a resize therefore needs the ordinary insertion.
    #[inline]
    pub(super) fn insert_probed(
        &mut self,
        v: u32,
        vacancy: Option<MemoVacancy>,
        b: &mut Budget,
        reserved: &mut u64,
    ) -> R<()> {
        if v == NONE {
            return Err(KErr::Resource(ResourceError::Invariant));
        }
        let Some(vacancy) = vacancy else {
            return Ok(());
        };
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
            let new_bytes = grown
                .checked_mul(Self::SLOT)
                .ok_or(ResourceError::Counter)?;
            let old_bytes = old_size
                .checked_mul(Self::SLOT)
                .ok_or(ResourceError::Counter)?;
            // The old logical buffer stays charged while physical backing
            // grows and entries migrate. A failed allocation leaves the
            // successful reservation with the attempt owner for retirement.
            charge_bytes(b, reserved, new_bytes)?;
            // Physical growth only. Logical admission reserves both
            // buffers above and retires the old logical charge below,
            // independent of allocator reuse.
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
        self.slots[at] = (key[0] & !((size - 1) as u32)) | id as u32;
        cache_event!(
            Evaluation,
            admit(self.entries.len(), size, (size * Self::SLOT) as u64)
        );
    }
    // Rebuild just the directory. Every entry keeps its insertion-order
    // index, but the next hash bit now selects a bucket instead of tagging
    // the index. Reserve both vectors before publishing any new index.
    fn grow_to(&mut self, size: usize) -> R<()> {
        // Even the 96 GiB profile cannot grow from 2^31 to 2^32 buckets:
        // the old and replacement reservations together require 120 GiB.
        let mask = u32::try_from(size - 1).map_err(|_| ResourceError::Counter)?;
        self.entries
            .try_reserve_exact(Self::grow_at(size) - self.entries.len())
            .map_err(|_| alloc_failed())?;
        self.slots
            .try_reserve_exact(size - self.slots.len())
            .map_err(|_| alloc_failed())?;
        self.slots.clear();
        self.slots.resize(size, NONE);
        for (id, row) in self.entries.iter().enumerate() {
            let hash = row.key[0];
            let mut at = hash as usize & (size - 1);
            while self.slots[at] != NONE {
                at = (at + 1) & (size - 1);
            }
            self.slots[at] = (hash & !mask) | id as u32;
        }
        Ok(())
    }
    pub(super) fn held(&self) -> usize {
        self.slots.capacity() * size_of::<u32>() + self.entries.capacity() * size_of::<MemoSlot>()
    }
}
/// At least `n` physical slots (fallible); new slots are vacant.
pub(super) fn physical<T: Copy>(v: &mut Vec<Option<T>>, n: usize) -> R<()> {
    if v.len() < n {
        v.try_reserve_exact(n - v.len())
            .map_err(|_| alloc_failed())?;
        v.resize(n, None);
    }
    Ok(())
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

    fn miss(memo: &Exact, k: MemoKey) -> Option<MemoVacancy> {
        let MemoProbe::Miss(slot) = memo.probe(&k) else {
            panic!("unexpected hit")
        };
        slot
    }

    #[test]
    fn recursive_evaluation_may_claim_the_slot_or_grow_the_table() {
        let mut memo = Exact::default();
        let mut budget = Budget::new();
        let mut reserved = 0;
        let key = |e| (e, 0, 0, 0, 0);

        // An outer miss can precede creation of the table or a later resize.
        // Each inner evaluation may even publish the same key first.
        for i in 0..(LOSSY_START as u32 * 2) {
            let outer = miss(&memo, key(i));
            let inner = miss(&memo, key(i));
            memo.insert_probed(i, inner, &mut budget, &mut reserved)
                .unwrap();
            memo.insert_probed(100 + i, outer, &mut budget, &mut reserved)
                .unwrap();
            assert_eq!(memo.entries.len(), i as usize + 1);
        }
        assert!(memo.slots.len() > LOSSY_START);
        for i in 0..memo.entries.len() as u32 {
            assert!(matches!(memo.probe(&key(i)),MemoProbe::Hit(v) if v==100+i));
        }
        assert_eq!(reserved, (memo.slots.len() * Exact::SLOT) as u64);
    }

    #[test]
    fn reset_forgets_entries_even_after_regrowing_into_retained_capacity() {
        let mut memo = Exact::default();
        let mut b = Budget::new();
        let mut reserved = 0;
        let count = LOSSY_START as u32 * 4;
        let key = |e| (e, 0, 0, 0, 0);
        for i in 0..count {
            let slot = miss(&memo, key(i));
            memo.insert_probed(i, slot, &mut b, &mut reserved).unwrap();
        }
        let size = memo.slots.len();
        let held = memo.held();
        b.release(reserved).unwrap();
        reserved = 0;
        memo.reset_table();
        assert!(memo.slots.is_empty());
        assert_eq!(memo.entries.len(), 0);
        assert_eq!(memo.held(), held);

        for i in count..2 * count {
            let slot = miss(&memo, key(i));
            memo.insert_probed(i, slot, &mut b, &mut reserved).unwrap();
            if i == count {
                assert_eq!(reserved, (LOSSY_START * Exact::SLOT) as u64);
            }
        }
        assert_eq!(memo.slots.len(), size);
        assert_eq!(memo.held(), held);
        assert_eq!(reserved, (size * Exact::SLOT) as u64);
        for i in 0..count {
            assert!(miss(&memo, key(i)).is_some());
            assert!(matches!(memo.probe(&key(i + count)), MemoProbe::Hit(v) if v == i + count));
        }
    }

    #[test]
    fn distinct_keys_with_one_hash_wrap_and_survive_resizing() {
        // Vary the binding and compensate in the source so even the full
        // 32-bit hash agrees. The cluster begins at the final slot and
        // wraps to zero. The highest bit picks the corresponding key form.
        let scope = 1 << 30;
        let seed = (0..=u32::MAX)
            .find(|&x| {
                let y = x.wrapping_mul(0x9e37_79b1);
                (y ^ (y >> 16)) & 255 == 255
            })
            .unwrap();
        let key = |i| {
            let e = seed ^ Exact::salt(scope, i, 0);
            if e < 1 << 31 {
                (e, 0, 1, i, 0)
            } else {
                (e & !(1 << 31), scope, 4, i, 0)
            }
        };
        let mut memo = Exact::default();
        let mut budget = Budget::new();
        let mut reserved = 0;
        for i in 0..100 {
            let slot = miss(&memo, key(i));
            memo.insert_probed(NONE - 1 - i, slot, &mut budget, &mut reserved)
                .unwrap();
        }
        assert_eq!(memo.entries.len(), 100);
        assert_eq!(memo.entries[0].key[0] & 255, 255);
        for (i, row) in memo.entries.iter().enumerate() {
            assert_eq!(row.key[0], memo.entries[0].key[0]);
            assert!(
                matches!(memo.probe(&key(i as u32)), MemoProbe::Hit(v) if v == NONE - 1 - i as u32)
            );
        }
        assert!(miss(&memo, key(100)).is_some());
    }

    #[test]
    fn lookup_starts_at_the_home_slot_and_stops_at_the_first_vacancy() {
        // Cover every position in an eight-word group and wrap at
        // every distance. The hash tag also matches the empty marker.
        for start in 0..32 {
            let mut memo = Exact::default();
            memo.grow_to(32).unwrap();
            for i in 0..15 {
                let key = [!31 | start, i, 0, 0];
                let next = ((start + i) & 31) as usize;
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
    fn unrepresentable_keys_stay_out_of_the_table() {
        let mut memo = Exact::default();
        let mut reserved = 0;
        let key = (1 << 31, 0, 0, 0, 0);
        let place = miss(&memo, key);
        assert!(place.is_none());
        memo.insert_probed(0, place, &mut Budget::new(), &mut reserved)
            .unwrap();
        assert_eq!((memo.entries.len(), memo.slots.len(), reserved), (0, 0, 0));
    }

    #[test]
    fn source_recipes_verify_digest_collisions_and_packed_keys() {
        let mut budget = Budget::new();
        let mut reserved = 0;
        let mut memo = Exact::default();
        let li = (1 << 30) - 1;
        let choose = |m: &Exact, e, env| m.source_recipe(e, li, env, NONE, |old| old == env);
        for env in 1..128 {
            let MemoProbe::Miss(place) = choose(&memo, 7, env) else {
                panic!()
            };
            memo.insert_probed(env, place, &mut budget, &mut reserved)
                .unwrap();
        }
        let packed = (7, NONE, 4, 16, NONE);
        let MemoProbe::Miss(place) = memo.probe(&packed) else {
            panic!()
        };
        memo.insert_probed(65537, place, &mut budget, &mut reserved)
            .unwrap();
        for i in 8..4104 {
            let MemoProbe::Miss(place) = choose(&memo, i, 16) else {
                panic!()
            };
            memo.insert_probed(i, place, &mut budget, &mut reserved)
                .unwrap();
        }
        for env in 1..128 {
            assert!(matches!(choose(&memo,7,env),MemoProbe::Hit(x) if x==env));
        }
        assert!(matches!(
            memo.source_recipe(7, li, 333, NONE, |old| old == 57),
            MemoProbe::Hit(57)
        ));
        assert!(matches!(memo.probe(&packed), MemoProbe::Hit(65537)));
        memo.reset_table();
        assert!(matches!(choose(&memo, 7, 16), MemoProbe::Miss(_)));
    }
}
