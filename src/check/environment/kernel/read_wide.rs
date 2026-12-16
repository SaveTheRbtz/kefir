//! Wide dependency-sensitive ordinary evaluation keys.
use super::*;

pub(super) type RepresentativeKey = ([u64; 4], [u32; 16]);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Map<RepresentativeKey, u32>>() <= 64);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<(RepresentativeKey, u32)>() <= 104);

impl eval::Bindings<{ 4 * u64::BITS as usize }> {
    fn gather(
        &mut self,
        envs: &[EnvNode],
        env: u32,
        mask: [u64; 4],
        highest: u32,
    ) -> Option<[u32; 16]> {
        let prefix = self.read(envs, env, highest);
        // Only the root has a missing value and it is its own parent.
        // The highest requested position therefore checks the whole walk.
        if prefix[highest as usize - 1] == NONE {
            return None;
        }
        let mut values = [0; 16];
        let mut used = 0;
        for (i, mut word) in mask.into_iter().enumerate() {
            while word != 0 {
                let position = i * u64::BITS as usize + word.trailing_zeros() as usize;
                values[used] = prefix[position];
                used += 1;
                word &= word - 1;
            }
        }
        Some(values)
    }
}

impl Kernel<'_, '_, '_> {
    /// Called after an exact miss, for ordinary sources with loose range 64–256,
    /// no Free variables/checked context, and the existing activation work.
    /// Equal exact source and universes fix the referenced positions. Raw value
    /// IDs preserve denotation when forced. Later LamTy inference additionally
    /// relies on the checked-entry valid-annotation/NONE premise;
    /// this key does not certify an arbitrary internal environment's types.
    pub(super) fn wide_evaluation_read_key(&mut self, e: ExprId, env: u32) -> R<(u32, u32, u32)> {
        let original = (3, env, 0);
        // None is incomplete eligibility, never equality. Every error, including
        // an inherited Abort, propagates; there is no new local allowance.
        let plan = if let Some(&plan) = cache_get!(ReadPlans, self.read_plans, &e.slot()) {
            plan
        } else {
            // A direct beta step can expose a much smaller source. Avoid
            // recursively preparing a new plan for its lambda body first.
            // This is only a sharing refusal, never a failed equality fact.
            let kind = self
                .exprs
                .get(e, self.b)?
                .kind(self.exprs, self.levels, self.b)?;
            if let ExprKind::App(f, _) = kind
                && matches!(
                    self.exprs
                        .get(f, self.b)?
                        .kind(self.exprs, self.levels, self.b)?,
                    ExprKind::Lambda(..)
                )
            {
                return Ok(original);
            }
            self.read_plan(e)?
        };
        let Some(mask) = plan else {
            return Ok(original);
        };
        let reads = mask.iter().map(|word| word.count_ones()).sum::<u32>();
        if !(1..=16).contains(&reads) {
            return Ok(original);
        }
        let highest = mask
            .iter()
            .enumerate()
            .rev()
            .find(|(_, word)| **word != 0)
            .map_or(0, |(i, word)| i as u32 * 64 + 64 - word.leading_zeros());
        // One upfront charge covers a single streaming parent walk and value
        // collection, even on a miss or failed capture. No per-hop Budget calls.
        self.steps_by(u64::from(highest + reads))?;
        let bindings = self.wide_bindings.get_or_insert_default();
        let Some(values) = bindings.gather(&self.envs, env, mask, highest) else {
            return Ok(original);
        };
        // Full memo-key equality checks both values, exact source and universes;
        // a hash collision never supplies an equality or checkedness fact.
        if reads <= 2 {
            return Ok((reads, values[0], values[1]));
        }
        let key = (mask, values);
        // Full Eq compares all four mask words and all sixteen value slots;
        // unused slots are zero-filled. Look up before testing the shared cap,
        // so saturation loses only new opportunities, never existing facts.
        if let Some(&representative) =
            cache_get!(WideReadEnvironments, self.wide_read_environments, &key)
        {
            return Ok((3, representative, 0));
        }
        if self.read_environments.len() + self.wide_read_environments.len() < 131_072 {
            self.insert_wide_read_environment(key, env)?;
        }
        Ok(original)
    }

    /// Generic exact-table admission includes physical rehash overlap. Failed
    /// operations keep all successful reservations with normal cleanup.
    fn insert_wide_read_environment(&mut self, key: RepresentativeKey, env: u32) -> R<()> {
        cache_map_put!(
            WideReadEnvironments,
            self.b,
            &mut self.reserved,
            &mut self.wide_read_environments,
            key,
            env,
        )
    }
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    (([u64; 4], [u32; 16]), u32) => 104,
}

#[test]
fn wide_keys_use_only_requested_positions_in_the_current_scope() {
    let mut envs = vec![EnvNode {
        parent: 0,
        val: NONE,
        annotation: NONE,
    }];
    for id in 1..=300 {
        envs.push(EnvNode {
            parent: id - 1,
            val: id + 2,
            annotation: NONE,
        });
    }
    // A sibling with a different top value but an identical tail.
    envs.push(EnvNode {
        parent: 299,
        val: 0,
        annotation: NONE,
    });
    let mut bindings = eval::Bindings::default();
    for env in [300, 301, 300, 88, 89, 0, 256, 255, 1, 300] {
        for end in [64, 128, 256, 64, 65, 89, 127, 129, 191, 192, 193, 255, 256] {
            let mut mask = [0u64; 4];
            let mut expected = Some([0u32; 16]);
            let mut used = 0;
            let mut cur = env;
            for i in 0..end {
                if i % 64 == 0 || i % 64 == 63 || i == end - 1 {
                    mask[i / 64] |= 1 << (i % 64);
                    if cur == 0 {
                        expected = None;
                    }
                    if let Some(v) = &mut expected {
                        v[used] = envs[cur as usize].val;
                    }
                    used += 1;
                }
                cur = envs[cur as usize].parent;
            }
            assert_eq!(bindings.gather(&envs, env, mask, end as u32), expected);
        }
    }
}
