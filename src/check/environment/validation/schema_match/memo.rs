//! Exact ordered obligations discovered in one schema traversal.
//! No entry is an equality judgment or visible outside this traversal.
use super::Pair;
use crate::resource::{Budget, ResourceError};
use std::hash::Hasher;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) struct Key {
    kind: u32,
    left: u32,
    right: u32,
}
impl From<Pair> for Key {
    fn from(pair: Pair) -> Self {
        match pair {
            Pair::Expression(a, b) => Self {
                kind: 1,
                left: a.slot(),
                right: b.slot(),
            },
            Pair::Level(a, b) => Self {
                kind: 2,
                left: a.slot(),
                right: b.slot(),
            },
        }
    }
}
impl Key {
    fn hash(self) -> usize {
        let mut h = crate::syntax::hash::FastHasher::new();
        h.write_u32(self.kind);
        h.write_u32(self.left);
        h.write_u32(self.right);
        h.finish() as usize
    }
}
#[derive(Default)]
pub(super) struct Memo {
    inline: [Key; 8],
    used: usize,
    slots: Vec<Key>,
}
fn position(slots: &[Key], key: Key, budget: &mut Budget) -> Result<usize, ResourceError> {
    let mask = slots.len().checked_sub(1).ok_or(ResourceError::Invariant)?;
    let mut i = key.hash() & mask;
    for _ in 0..slots.len() {
        budget.charge_work(1)?;
        if slots[i].kind == 0 || slots[i] == key {
            return Ok(i);
        }
        i = (i + 1) & mask;
    }
    Err(ResourceError::Invariant)
}
impl Memo {
    /// Claim an obligation on its first visit. Reuse the vacant slot
    /// unless growth changes the table. A hit never triggers growth.
    pub(super) fn discover(
        &mut self,
        key: Key,
        budget: &mut Budget,
    ) -> Result<bool, ResourceError> {
        if self.slots.is_empty() {
            budget.charge_work(self.used as u64 + 1)?;
            if self.inline[..self.used].contains(&key) {
                return Ok(false);
            }
            if self.used < self.inline.len() {
                self.inline[self.used] = key;
                self.used += 1;
                return Ok(true);
            }
        } else {
            let i = position(&self.slots, key, budget)?;
            if self.slots[i] == key {
                return Ok(false);
            }
            if self.used < self.slots.len() / 2 {
                self.slots[i] = key;
                self.used += 1;
                return Ok(true);
            }
        }
        self.grow(budget)?;
        let i = position(&self.slots, key, budget)?;
        self.slots[i] = key;
        self.used += 1;
        Ok(true)
    }
    fn grow(&mut self, budget: &mut Budget) -> Result<(), ResourceError> {
        let cap = self
            .slots
            .len()
            .checked_mul(2)
            .ok_or(ResourceError::Counter)?
            .max(32);
        let mut next = Vec::new();
        budget.grow_vec(&mut next, cap)?;
        let result = (|| {
            budget.charge_work(cap as u64 + 1)?;
            next.resize(cap, Key::default());
            let entries = if self.slots.is_empty() {
                &self.inline[..self.used]
            } else {
                &self.slots[..]
            };
            for key in entries.iter().copied().filter(|key| key.kind != 0) {
                let i = position(&next, key, budget)?;
                next[i] = key;
            }
            Ok(())
        })();
        if let Err(e) = result {
            release(next, budget)?;
            return Err(e);
        }
        release(std::mem::replace(&mut self.slots, next), budget)
    }
    pub(super) fn retire(self, budget: &mut Budget) -> Result<(), ResourceError> {
        release(self.slots, budget)
    }
}
fn release(slots: Vec<Key>, budget: &mut Budget) -> Result<(), ResourceError> {
    let bytes = slots.capacity() * crate::resource::charged::bytes::<Key>();
    drop(slots);
    budget.release(bytes as u64)
}

#[cfg(test)]
#[test]
fn growth_refusals_leave_the_last_complete_table_charged() {
    let key = |left| Key {
        kind: 1,
        left,
        right: 1,
    };
    for count in [8, 16] {
        let mut b = Budget::new();
        let available = b.remaining_storage();
        let mut memo = Memo::default();
        for i in 0..count {
            assert!(memo.discover(key(i), &mut b).unwrap());
        }
        let spare = b.remaining_storage();
        b.reserve(spare).unwrap();
        // Even at the growth threshold, a repeated obligation needs no space.
        for i in 0..count {
            assert!(!memo.discover(key(i), &mut b).unwrap());
        }
        assert!(matches!(
            memo.discover(key(count), &mut b),
            Err(ResourceError::Storage)
        ));
        b.release(spare).unwrap();
        assert!(memo.discover(key(count), &mut b).unwrap());
        for i in 0..=count {
            assert!(!memo.discover(key(i), &mut b).unwrap());
        }
        memo.retire(&mut b).unwrap();
        assert_eq!(b.remaining_storage(), available);
    }
}

#[cfg(test)]
#[test]
fn interrupted_rehash_releases_the_replacement() {
    let mut memo = Memo::default();
    let mut b = Budget::new();
    let available = b.remaining_storage();
    for left in 0..8 {
        assert!(
            memo.discover(
                Key {
                    kind: 2,
                    left,
                    right: 0
                },
                &mut b
            )
            .unwrap()
        );
    }
    // Enough for allocation, clearing 32 slots and two probes. The eight
    // pending insertions cannot finish, even without hash collisions.
    b.charge_work(b.remaining_work() - (1 + 33 + 2)).unwrap();
    assert!(matches!(memo.grow(&mut b), Err(ResourceError::Work)));
    assert!(memo.slots.is_empty());
    assert_eq!(memo.used, 8);
    memo.retire(&mut b).unwrap();
    assert_eq!(b.remaining_storage(), available);
}
