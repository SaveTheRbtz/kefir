//! Completed inference with exact typed references. The existing long-context
//! entry admits larger sets and bounded small sets described. Keys fix source, levels, checking phase and ordered
//! referenced (value, stored context type) identities in the existing State-owned graph.
//! Untyped bindings bypass reuse; no evaluation or small-type cache is added.
use super::*;
type Mask = [u64; 4];
fn union(a: Option<Mask>, b: Option<Mask>) -> Option<Mask> {
    let (a, b) = (a?, b?);
    Some(std::array::from_fn(|i| a[i] | b[i]))
}
fn under_binder(m: Option<Mask>) -> Option<Mask> {
    let m = m?;
    Some(std::array::from_fn(|i| {
        (m[i] >> 1) | if i < 3 { m[i + 1] << 63 } else { 0 }
    }))
}
impl Kernel<'_, '_, '_> {
    pub(super) fn read_plan(&mut self, e: ExprId) -> R<Option<Mask>> {
        self.make_plan::<true>(e, &mut 0, &mut [])
    }

    // Never spend more decoding another plan than the length of this
    // binding chain. Only remember completed single-word results locally.
    pub(super) fn binder_mask(
        &mut self,
        e: ExprId,
        mut limit: u32,
        slots: &mut [[u32; 3]],
    ) -> R<Option<u64>> {
        debug_assert!(slots.len().is_power_of_two());
        Ok(match self.make_plan::<false>(e, &mut limit, slots)? {
            Some([bits, 0, 0, 0]) => Some(bits),
            _ => None,
        })
    }

    // Both paths use the same four-word algebra. A shift through an inner
    // binder can turn bit 64 into bit 63. Only cache a whole answer, never
    // a truncated one. An exhausted walk cannot populate the retained map.
    fn make_plan<const RETAIN: bool>(
        &mut self,
        e: ExprId,
        credit: &mut u32,
        slots: &mut [[u32; 3]],
    ) -> R<Option<Mask>> {
        let n = self.exprs.get(e, self.b)?;
        // Published plain masks and the recursive calculation have the same
        // binder shifts and unions. Range-only rows cannot take this shortcut.
        if let Some(bits) = n.plain_binding_mask() {
            return Ok(Some([u64::from(bits), 0, 0, 0]));
        }
        if n.loose_range() == 0 {
            return Ok(Some([0; 4]));
        }
        if RETAIN {
            if let Some(&m) = cache_get!(ReadPlans, self.read_plans, &e.slot()) {
                return Ok(m);
            }
        } else {
            let [tag, lo, hi] = slots[e.slot() as usize & (slots.len() - 1)];
            if tag != NONE && tag == e.slot() {
                return Ok(Some([u64::from(lo) | (u64::from(hi) << 32), 0, 0, 0]));
            }
            if *credit == 0 {
                return Ok(None);
            }
            *credit -= 1;
        }
        self.enter()?;
        let result: R<Option<Mask>> = (|| {
            let kind = self
                .exprs
                .get(e, self.b)?
                .kind(self.exprs, self.levels, self.b)?;
            let m = match kind {
                ExprKind::Bound(i) if i < 256 => {
                    let mut m = [0; 4];
                    m[(i / 64) as usize] = 1u64 << (i % 64);
                    Some(m)
                }
                ExprKind::App(a, b) => union(
                    self.make_plan::<RETAIN>(a, credit, slots)?,
                    self.make_plan::<RETAIN>(b, credit, slots)?,
                ),
                ExprKind::Lambda(_, d, b, _) | ExprKind::Pi(_, d, b, _) => union(
                    self.make_plan::<RETAIN>(d, credit, slots)?,
                    under_binder(self.make_plan::<RETAIN>(b, credit, slots)?),
                ),
                ExprKind::Let(_, t, v, b, _) => union(
                    union(
                        self.make_plan::<RETAIN>(t, credit, slots)?,
                        self.make_plan::<RETAIN>(v, credit, slots)?,
                    ),
                    under_binder(self.make_plan::<RETAIN>(b, credit, slots)?),
                ),
                ExprKind::Projection(_, _, x) => self.make_plan::<RETAIN>(x, credit, slots)?,
                _ => None,
            };
            Ok(m)
        })();
        self.leave();
        let m = result?;
        if RETAIN {
            cache_map_put!(
                ReadPlans,
                self.b,
                &mut self.reserved,
                &mut self.read_plans,
                e.slot(),
                m,
            )?;
        } else if let Some([bits, 0, 0, 0]) = m {
            slots[e.slot() as usize & (slots.len() - 1)] =
                [e.slot(), bits as u32, (bits >> 32) as u32];
        }
        Ok(m)
    }
}
/// Exact source, universe instance, checking phase, and an interned sequence
/// of all referenced (value,type) pairs. A token describes only a list, not a
/// type judgment; the separate result table stores only completed inference.
pub(super) type LargeReadKey = (u32, u32, u32, u32);
impl Kernel<'_, '_, '_> {
    pub(super) fn large_type_key(
        &mut self,
        e: ExprId,
        mut env: u32,
        li: u32,
        checking: bool,
    ) -> R<Option<LargeReadKey>> {
        let Some(mask) = self.read_plan(e)? else {
            return Ok(None);
        };
        let n = mask.iter().map(|w| w.count_ones()).sum::<u32>();
        // Small sets share the same typed-context receipt. Restrict their
        // new eligibility to the priced range: sparse deep keys can cost
        // more to build than they save. Larger sets retain their old range.
        if n <= 2 || (n <= 8 && ((mask[0] >> 63) != 0 || mask[1..].iter().any(|&w| w != 0))) {
            return Ok(None);
        }
        let highest = mask
            .iter()
            .enumerate()
            .rev()
            .find(|(_, w)| **w != 0)
            .map_or(0, |(i, w)| {
                i as u64 * 64 + 64 - u64::from(w.leading_zeros())
            });
        // One known-size admission covers parent reads and prefix interning.
        self.steps_by(highest + u64::from(n))?;
        let original_env = env;
        let short_mask = highest <= 64;
        if short_mask && let Some(token) = self.completed_type_keys.get(env, mask[0]) {
            return Ok(Some((e.slot(), li, u32::from(checking), token)));
        }
        let (mut pos, mut token) = (0, 0);
        for (word, mut bits) in mask.into_iter().enumerate() {
            while bits != 0 {
                let index = word as u32 * 64 + bits.trailing_zeros();
                bits &= bits - 1;
                while pos < index {
                    if env == 0 {
                        return Ok(None);
                    }
                    env = self.envs[env as usize].parent;
                    pos += 1;
                }
                if env == 0 {
                    return Ok(None);
                }
                let node = self.envs[env as usize];
                if node.ty() == NONE {
                    return Ok(None);
                }
                let key = (token, node.val, node.ty());
                token = match cache_get!(LargeReadNodes, self.large_read_nodes, &key) {
                    Some(&id) => id,
                    None => {
                        let id = u32::try_from(self.large_read_nodes.len())
                            .ok()
                            .and_then(|x| x.checked_add(1))
                            .ok_or(ResourceError::Counter)?;
                        cache_map_put!(
                            LargeReadNodes,
                            self.b,
                            &mut self.reserved,
                            &mut self.large_read_nodes,
                            key,
                            id,
                        )?;
                        id
                    }
                };
            }
        }
        if short_mask {
            self.completed_type_keys.put(original_env, mask[0], token);
        }
        Ok(Some((e.slot(), li, u32::from(checking), token)))
    }
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    (u32, Option<[u64; 4]>) => 48,
}
