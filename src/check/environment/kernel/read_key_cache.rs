//! Exact components of previously constructed keys, local to one Kernel attempt.
//! Callers keep evaluation representatives and typed tokens in separate tables.
//! Both the original environment and all its links persist for the entire
//! attempt. Retention never transfers these tables to a later attempt.

#[derive(Clone, Copy, Default)]
struct Row {
    mask: u64,
    env: u32,
    result: u32,
}

#[derive(Default)]
pub(super) struct ReadKeyCache<const TYPED: bool = false>([Row; 16]);

impl<const TYPED: bool> ReadKeyCache<TYPED> {
    #[cfg(feature = "cache-stats")]
    fn stats() -> crate::cache_stats::Cache {
        if TYPED {
            crate::cache_stats::Cache::TypeReadKeys
        } else {
            crate::cache_stats::Cache::EvalReadKeys
        }
    }
    fn index(env: u32, mask: u64) -> usize {
        let mixed =
            (mask ^ mask.rotate_right(23) ^ u64::from(env)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (mixed >> 60) as usize
    }

    /// Callers have already established a nonempty exact read mask.
    pub(super) fn get(&self, env: u32, mask: u64) -> Option<u32> {
        let row = self.0[Self::index(env, mask)];
        let hit = mask != 0 && row.mask == mask && row.env == env;
        #[cfg(feature = "cache-stats")]
        Self::stats().lookup(hit);
        hit.then_some(row.result)
    }

    pub(super) fn put(&mut self, env: u32, mask: u64, result: u32) {
        let index = Self::index(env, mask);
        #[cfg(feature = "cache-stats")]
        {
            let old = self.0[index];
            if old.mask != mask || old.env != env {
                if old.mask != 0 {
                    Self::stats().evict();
                }
                let entries =
                    self.0.iter().filter(|r| r.mask != 0).count() + usize::from(old.mask == 0);
                Self::stats().admit(entries, self.0.len(), std::mem::size_of_val(self) as u64);
            }
        }
        self.0[index] = Row { mask, env, result };
    }
}

const _: () = assert!(size_of::<ReadKeyCache<false>>() == 256);
