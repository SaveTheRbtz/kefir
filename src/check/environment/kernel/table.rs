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
// Keep every hash bit used to choose a bucket, even after the last
// doubling. A value ID identifies the original operands. Only a closure
// additionally needs its two binding words, since a projection of the
// captured environment need not be recoverable from the closure alone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Candidate<T>(u32, T);

const HASH_BITS: u32 = u32::BITS - u8::BITS;
const CLOSURE_BITS: u32 = HASH_BITS - 4;
const _: () = assert!(LOSSY_CAP <= 1 << CLOSURE_BITS);

impl Candidate<()> {
    #[inline]
    pub(super) fn value(k: ValueKey) -> Self {
        let h = Lossy::<ValueKey, u32>::key_hash(&k);
        Self(h as u32 & ((1 << HASH_BITS) - 1), ())
    }
}

impl Candidate<[u32; 2]> {
    #[inline]
    pub(super) fn closure(form: u32, c: Clo, (kind, x, y): (u32, u32, u32)) -> Self {
        // Both the constructor and the binding-key kind are exact.
        // They are independent of the shortened bucket fingerprint.
        debug_assert!(kind < 4 && form < 3);
        let tag = 4 * form + kind;
        let full = (tag, c.dom.slot(), c.body.slot(), c.li, x, y);
        let h = Lossy::<_, u32>::key_hash(&full) as u32;
        Self(
            (h & ((1 << CLOSURE_BITS) - 1)) | (tag << CLOSURE_BITS),
            [x, y],
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CandidateStamp<T>(NonZeroU32, T);

impl<T: Copy + Eq> Stamp<Candidate<T>> for CandidateStamp<T> {
    const MAX_EPOCH: u32 = u8::MAX as u32;
    #[inline]
    fn pack(epoch: NonZeroU32, k: Candidate<T>) -> Self {
        debug_assert!(epoch.get() <= Self::MAX_EPOCH && k.0 < (1 << HASH_BITS));
        Self(
            NonZeroU32::new(epoch.get().rotate_left(HASH_BITS) | k.0)
                .expect("a rotated nonzero epoch is nonzero"),
            k.1,
        )
    }
    #[inline]
    fn key(self) -> Candidate<T> {
        Candidate(self.0.get() & ((1 << HASH_BITS) - 1), self.1)
    }
    #[inline]
    fn epoch(self) -> u32 {
        self.0.get() >> HASH_BITS
    }
}

impl<T: Copy + Eq> LossyKey for Candidate<T> {
    type Stamp = CandidateStamp<T>;
    #[cfg(feature = "cache-stats")]
    const VERIFY_CANDIDATE: bool = true;
    #[cfg(feature = "cache-stats")]
    fn cache<V>() -> crate::cache_stats::Cache {
        if std::mem::size_of::<T>() == 0 {
            crate::cache_stats::Cache::Values
        } else {
            crate::cache_stats::Cache::Closures
        }
    }
    #[inline]
    fn mix(&self) -> u64 {
        self.0.into()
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
            size: 0,
            used: 0,
            lookups: 0,
            hits: 0,
            off: false,
            generation: NonZeroU32::MIN,
        }
    }
}
impl<K: LossyKey, V: Copy> Lossy<K, V> {
    /// Reuse the same folded full-key hash, never an old
    /// bucket index. A later growth still masks with the new logical size.
    /// Every hit still compares the complete key in the original cache scope.
    #[inline]
    pub(super) fn key_hash(k: &K) -> usize {
        let h = k.mix();
        (h ^ (h >> 31)) as usize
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
            if K::VERIFY_CANDIDATE || current.is_none_or(|(stamp, _)| stamp.key() != k) {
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
        self.slots.capacity() * Self::SLOT
    }
}

// Only evaluated sorts and constants are here. There is no binding
// context or suspension to encode. Constant decoding can intern levels
// and values but cannot change the expression memo.
impl LeafTable {
    pub(super) const BYTES: usize = crate::resource::charged::bytes::<((u32, u32), u32)>();
    #[inline(always)]
    pub(super) fn probe(&self, key: (u32, u32)) -> (usize, u32) {
        if self.rows.is_empty() {
            return (0, NONE);
        }
        let mask = self.rows.len() - 1;
        let mut at = hash_words([key.0, key.1]) as usize & mask;
        loop {
            let (other, v) = self.rows[at];
            if other == key || v == NONE {
                return (at, v);
            }
            at = (at + 1) & mask;
        }
    }
    #[inline]
    pub(super) fn insert(
        &mut self,
        mut at: usize,
        key: (u32, u32),
        v: u32,
        b: &mut Budget,
        reserved: &mut u64,
    ) -> R<()> {
        if v == NONE {
            return Err(ResourceError::Invariant.into());
        }
        if self.len >= self.rows.len() / 2 {
            self.grow(b, reserved)?;
            at = self.probe(key).0;
        }
        debug_assert_eq!(self.rows[at].1, NONE);
        self.rows[at] = (key, v);
        self.len += 1;
        cache_event!(
            LeafValues,
            admit(
                self.len,
                self.rows.len(),
                (self.rows.len() * Self::BYTES) as u64
            )
        );
        Ok(())
    }
    #[inline(never)]
    fn grow(&mut self, b: &mut Budget, reserved: &mut u64) -> R<()> {
        let old = self.rows.len();
        let size = old
            .checked_mul(2)
            .ok_or(ResourceError::Counter)?
            .max(LOSSY_START);
        charge_bytes(
            b,
            reserved,
            size.checked_mul(Self::BYTES)
                .ok_or(ResourceError::Counter)?,
        )?;
        let mut rows = if old == 0 {
            std::mem::take(&mut self.rows)
        } else {
            Vec::new()
        };
        rows.try_reserve_exact(size).map_err(|_| alloc_failed())?;
        rows.resize(size, ((NONE, NONE), NONE));
        for row in std::mem::replace(&mut self.rows, rows) {
            if row.1 != NONE {
                let at = self.probe(row.0).0;
                self.rows[at] = row;
            }
        }
        let charge = (old * Self::BYTES) as u64;
        b.release(charge)?;
        *reserved = reserved
            .checked_sub(charge)
            .ok_or(ResourceError::Invariant)?;
        Ok(())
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
    #[inline]
    fn clear(&mut self) {
        self.overflow.clear();
        self.first.clear();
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
    #[cfg(test)]
    fn iter(&self) -> impl Iterator<Item = &MemoSlot> {
        self.first.iter().chain(self.overflow.iter())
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

impl Resettable for Exact {
    /// Forget the previous attempt in constant time. Growth initializes
    /// each bucket before it can be probed again.
    fn reset_table(&mut self) {
        self.slots.clear();
        self.entries.clear();
        self.leaves.rows.clear();
        self.leaves.len = 0;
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
    #[inline]
    pub(super) fn pack(k: &MemoKey) -> Option<[u32; 4]> {
        let (e, li, tag, k1, k2) = *k;
        // Every expression now uses the same source word. Only the
        // universe instance shares its word with the binding tag.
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
        // reversible transform, including keys with this marker.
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

    // There can be holes in a group after a split. Compare all matching
    // fingerprints before taking the first available lane. A key in a
    // following group is possible only after every earlier group fills.
    #[inline(always)]
    fn locate_where(&self, key: &[u32; 4], same: &impl Fn(&[u32; 4], &[u32; 4]) -> bool) -> Probe {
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
                if same(&self.entries[id as usize].key, key) {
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
    fn locate(&self, key: &[u32; 4]) -> Probe {
        self.locate_where(key, &|a, b| a == b)
    }

    #[inline]
    pub(super) fn probe(&self, k: &MemoKey) -> MemoProbe {
        self.probe_where(k, &|a, b| a == b)
    }

    // Tag 3 denotes an ordinary environment. Its suffix field can hold
    // a skip below 2^31 or zero. The high marker keeps these source
    // recipes separate from exact and suffix environments.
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
        self.exact_encoded(k, same)
    }

    #[inline]
    #[cfg(feature = "value-dag")]
    pub(super) fn dag_source(&self, e: u32, env: u32, li: u32) -> MemoProbe {
        self.exact_encoded([NodeIndex::hash_three(e, env, li), e, env, li], &|a, b| {
            a == b
        })
    }

    #[inline(always)]
    fn exact_encoded(
        &self,
        k: [u32; 4],
        same: &impl Fn(&[u32; 4], &[u32; 4]) -> bool,
    ) -> MemoProbe {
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
    pub(super) fn held(&self) -> usize {
        self.slots.capacity() * size_of::<u32>()
            + self.entries.capacity() * size_of::<MemoSlot>()
            + self.leaves.rows.capacity() * LeafTable::BYTES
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
    fn dense_growth_keeps_the_first_rows_and_their_charge() {
        let mut memo = Exact::default();
        let mut budget = Budget::new();
        let mut reserved = 0;
        let key = |i: usize| (i as u32, 0, 0, 0, 0);
        let edge = MemoRows::FIRST;
        for i in 0..edge {
            let slot = miss(&memo, key(i));
            memo.insert_probed(i as u32, slot, &mut budget, &mut reserved)
                .unwrap();
        }
        assert_eq!(memo.slots.len(), MEMO_DENSE);
        let first = memo.entries.first.as_ptr();
        let retained = (edge * size_of::<MemoSlot>()) as u64;
        let old = reserved;
        let slot = miss(&memo, key(edge));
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
            assert!(matches!(memo.probe(&key(i)), MemoProbe::Hit(v) if v == i as u32));
        }
        memo.reset_table();
        assert_eq!(memo.entries.len(), 0);
        assert!(memo.entries.overflow.is_empty());
    }

    #[test]
    fn distinct_keys_with_one_hash_wrap_and_survive_resizing() {
        // Vary the binding and compensate in the source so even the full
        // 32-bit hash agrees. The cluster begins at the final slot and
        // wraps to zero. Exercise the full range of source IDs.
        let scope = 1 << 30;
        let seed = (0..=u32::MAX)
            .find(|&x| {
                let y = x.wrapping_mul(0x9e37_79b1);
                (y ^ (y >> 16)) & 255 == 255
            })
            .unwrap();
        let key = |i| {
            let e = seed ^ Exact::salt(scope, i, 0);
            (e, 0, 1, i, 0)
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
    fn unrepresentable_keys_stay_out_of_the_table() {
        let mut memo = Exact::default();
        let mut reserved = 0;
        let key = (1 << 31, MEMO_LEVEL_INSTANCES, 0, 0, 0);
        let place = miss(&memo, key);
        assert!(place.is_none());
        memo.insert_probed(0, place, &mut Budget::new(), &mut reserved)
            .unwrap();
        assert_eq!((memo.entries.len(), memo.slots.len(), reserved), (0, 0, 0));
    }

    #[test]
    fn source_recipes_verify_digest_collisions_and_high_source_bits() {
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
        let high = ((1 << 31) | 7, li, 3, 16, 0);
        let MemoProbe::Miss(place) = memo.probe(&high) else {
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
        assert!(matches!(memo.probe(&high), MemoProbe::Hit(65537)));
        assert!(matches!(memo.probe(&(7, li, 3, 16, 0)), MemoProbe::Miss(_)));
        assert!(matches!(
            choose(&memo, 7 | (1 << 31), 16),
            MemoProbe::Miss(_)
        ));
        memo.reset_table();
        assert!(matches!(choose(&memo, 7, 16), MemoProbe::Miss(_)));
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

    #[test]
    fn leaf_table_keeps_both_key_words_through_growth_and_reset() {
        let mut memo = Exact::default();
        let mut b = Budget::new();
        let mut reserved = 0;
        let key = |v: u32| (v >> 3, v & 7);
        for v in 0..513 {
            let (place, present) = memo.leaves.probe(key(v));
            assert_eq!(present, NONE);
            memo.leaves
                .insert(place, key(v), v, &mut b, &mut reserved)
                .unwrap();
            assert_eq!(reserved, (memo.leaves.rows.len() * LeafTable::BYTES) as u64);
        }
        for v in 0..513 {
            assert_eq!(memo.leaves.probe(key(v)).1, v);
        }
        let held = memo.held();
        memo.reset_table();
        assert_eq!(memo.held(), held);
        assert!(memo.leaves.rows.is_empty());
        assert_eq!(memo.leaves.len, 0);
        for v in 0..513 {
            assert_eq!(memo.leaves.probe(key(v)).1, NONE);
        }
        let mut b = Budget::new();
        let mut reserved = 0;
        let (place, _) = memo.leaves.probe(key(0));
        memo.leaves
            .insert(place, key(0), 9, &mut b, &mut reserved)
            .unwrap();
        assert_eq!(reserved, (LOSSY_START * LeafTable::BYTES) as u64);
        assert_eq!(memo.leaves.probe(key(0)).1, 9);
        assert_eq!(memo.leaves.probe(key(9)).1, NONE);
    }
}

#[cfg(test)]
mod candidate_tests {
    use super::*;

    #[test]
    fn value_index_relocates_rows_and_clears_on_wrap() {
        let mut table = Lossy::<Candidate<()>, u32>::default();
        let mut budget = Budget::new();
        let mut reserved = 0;
        // The first split moves these distinct buckets into the high half.
        for i in 0..LOSSY_START as u32 {
            let key = (9, i, u32::MAX, 0, 0);
            let hash = Lossy::<ValueKey, u32>::key_hash(&key);
            assert_eq!(
                table.index(&Candidate::value(key), LOSSY_CAP),
                hash & (LOSSY_CAP - 1)
            );
            let hint = Candidate(LOSSY_START as u32 + i, ());
            table
                .insert(hint, u32::MAX - i - 2, &mut budget, &mut reserved)
                .unwrap();
        }
        assert!(table.size > LOSSY_START);
        assert_eq!(reserved, (8 * table.size) as u64);
        for i in 0..LOSSY_START as u32 {
            let hint = Candidate(LOSSY_START as u32 + i, ());
            let hash = Lossy::<_, u32>::key_hash(&hint);
            assert_eq!(
                table.candidate_hashed(&hint, hash),
                Some(&(u32::MAX - i - 2))
            );
        }
        for _ in 0..u8::MAX {
            table.reset();
        }
        assert!(table.slots.iter().all(Option::is_none));
    }

    #[test]
    fn closure_index_preserves_bucket_and_binding_identity() {
        let c = Clo {
            dom: ExprId::from_stored_original(5),
            body: ExprId::from_stored_original(7),
            env: 2,
            li: u32::MAX,
        };
        let mut table = Lossy::<Candidate<[u32; 2]>, u32>::default();
        let mut budget = Budget::new();
        let mut reserved = 0;
        let mut seen = Vec::new();
        for form in 0..3 {
            for kind in 0..4 {
                let tag = 4 * form + kind;
                let k = Candidate::closure(form, c, (kind, u32::MAX, 8));
                let old = (tag, c.dom.slot(), c.body.slot(), c.li, u32::MAX, 8);
                assert_eq!(
                    table.index(&k, LOSSY_CAP),
                    Lossy::<_, u32>::key_hash(&old) & (LOSSY_CAP - 1)
                );
                assert!(!seen.contains(&k));
                seen.push(k);
                for g in 1..=u8::MAX {
                    let stamp = CandidateStamp::pack(NonZeroU32::new(g.into()).unwrap(), k);
                    assert_eq!(stamp.epoch(), u32::from(g));
                    assert!(stamp.key() == k);
                }
            }
        }
        for i in 0..300 {
            let k = Candidate::closure(2, c, (2, i, !i));
            table.insert(k, i, &mut budget, &mut reserved).unwrap();
            assert_eq!(table.get(&k), Some(&i));
        }
        assert!(table.size > LOSSY_START);
        assert_eq!(reserved, (16 * table.size) as u64);
        for _ in 0..u8::MAX {
            table.reset();
        }
        assert!(table.slots.iter().all(Option::is_none));
    }
}
