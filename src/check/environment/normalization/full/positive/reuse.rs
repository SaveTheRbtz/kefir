//! Bounded pair reuse within one immutable structural conjunction.
use super::{Budget, Pair, ResourceError, release};
use crate::syntax::hash::FastHasher;
use std::hash::Hasher;

const ACTIVATE: usize = 4096;
pub(super) const C1_SLOTS: usize = 131_072;
pub(super) const NORMAL_FORM_SLOTS: usize = 1_024;
const PROBES: usize = 16;

// Four stamps pack without padding beside four pairs of full-width IDs.
// An even stamp denotes an expression pair, the next odd stamp a level pair.
// Zero is empty. Retaining the buffer never retains a comparison fact.
#[derive(Clone, Copy, Default)]
struct Group {
    stamps: [u8; 4],
    ids: [[u32; 2]; 4],
}
crate::resource::charged::charged! { Group => 36 }

#[derive(Default)]
pub(crate) struct Reuse<const SLOTS: usize> {
    groups: Vec<Group>,
    generation: u8,
    visits: usize,
    #[cfg(feature = "cache-stats")]
    occupied: usize,
}

impl<const SLOTS: usize> Reuse<SLOTS> {
    /// Even a failed or abandoned conjunction must start cold next time.
    pub(super) fn begin(&mut self) {
        self.visits = 0;
        #[cfg(feature = "cache-stats")]
        {
            self.occupied = 0;
        }
    }

    pub(super) fn seen(
        &mut self,
        pair: Pair,
        budget: &mut Budget,
        eligible: impl FnOnce() -> bool,
    ) -> Result<bool, ResourceError> {
        if self.visits < ACTIVATE {
            self.visits += 1;
            return Ok(false);
        }
        // Constant-time leaves retain their exact comparison, without crowding
        // out obligations whose reuse avoids child traversal. Warmup stays cheap.
        if !eligible() {
            return Ok(false);
        }

        if self.visits == ACTIVATE {
            self.activate(budget)?;
            self.visits += 1;
        }
        budget.charge_work(PROBES as u64)?;
        let (kind, left, right) = match pair {
            Pair::Expression(a, b) => (0, a.slot(), b.slot()),
            Pair::Level(a, b) => (1, a.slot(), b.slot()),
        };
        let mut hash = FastHasher::new();
        hash.write_u32(kind);
        hash.write_u32(left);
        hash.write_u32(right);
        let hit = self.search(hash.finish() as usize, kind as u8, [left, right]);
        cache_event!(StructuralPairs, lookup(hit));
        Ok(hit)
    }

    #[cold]
    #[inline(never)]
    fn activate(&mut self, budget: &mut Budget) -> Result<(), ResourceError> {
        const { assert!(SLOTS.is_power_of_two() && SLOTS >= PROBES) }
        if self.groups.is_empty() {
            // Prepay initialization and one flat retirement by the owner.
            budget.charge_work(SLOTS as u64 + 1)?;
            budget.grow_vec(&mut self.groups, SLOTS / 4)?;
            self.groups.resize(SLOTS / 4, Group::default());
        } else if self.generation == u8::MAX - 1 {
            // No old stamp can become current again, even on wrap.
            budget.charge_work(SLOTS as u64)?;
            self.groups.fill(Group::default());
            self.generation = 0;
        } else {
            budget.charge_work(1)?;
        }
        self.generation += 2;
        Ok(())
    }

    fn search(&mut self, start: usize, kind: u8, ids: [u32; 2]) -> bool {
        for offset in 0..PROBES {
            let slot = start.wrapping_add(offset) & (SLOTS - 1);
            let group = &mut self.groups[slot / 4];
            let index = slot % 4;
            let stamp = group.stamps[index];
            if stamp & !1 != self.generation {
                // The children of a recorded pair remain obligations of this
                // same conjunction. A mismatch abandons the entire walk.
                group.stamps[index] = self.generation | kind;
                group.ids[index] = ids;
                #[cfg(feature = "cache-stats")]
                {
                    self.occupied += 1;
                    cache_event!(
                        StructuralPairs,
                        admit(self.occupied, SLOTS, SLOTS as u64 * 9)
                    );
                }
                return false;
            }
            if stamp == (self.generation | kind) && group.ids[index] == ids {
                return true;
            }
        }
        // A saturated neighborhood can only lose reuse.
        cache_event!(StructuralPairs, capacity_rejection());
        false
    }

    pub(crate) fn retire(self, budget: &mut Budget) -> Result<(), ResourceError> {
        release(self.groups, budget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::expressions::ExprId;

    #[test]
    fn isolate_conjunctions_and_pair_kinds_through_wrap() {
        let mut b = Budget::new();
        let mut cache = Reuse::<64>::default();
        let pair = Pair::Expression(
            ExprId::from_stored_original(7),
            ExprId::from_stored_original(u32::MAX),
        );
        for i in 0..=254 {
            cache.begin();
            for _ in 0..ACTIVATE {
                assert!(!cache.seen(pair, &mut b, || true).unwrap());
            }
            assert!(!cache.seen(pair, &mut b, || false).unwrap());
            assert!(!cache.seen(pair, &mut b, || true).unwrap());
            assert!(cache.seen(pair, &mut b, || true).unwrap());
            if i % 127 == 0 {
                // Leave these keys untouched until their stamps would recur.
                for kind in [0, 1] {
                    assert!(!cache.search(63, kind, [0, u32::MAX]));
                    assert!(cache.search(63, kind, [0, u32::MAX]));
                }
            }
        }
        cache.retire(&mut b).unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, 0);
    }

    #[test]
    fn bounded_probes_do_not_evict_earlier_obligations() {
        let mut b = Budget::new();
        let mut cache = Reuse::<32>::default();
        cache.activate(&mut b).unwrap();
        for i in 0..=PROBES as u32 {
            assert!(!cache.search(usize::MAX, 0, [i, i + 1]));
        }
        for i in 0..=PROBES as u32 {
            assert_eq!(cache.search(usize::MAX, 0, [i, i + 1]), i < PROBES as u32);
        }
        cache.retire(&mut b).unwrap();
    }
}
