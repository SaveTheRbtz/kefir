//! Graph binders use exact ranks and checked lexical capture masks.

use super::*;

#[inline]
pub(super) fn binder_rank(active: &[u32], ty: u32) -> u32 {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    let (count, rest) = {
        use std::arch::x86_64::{
            _mm256_castsi256_ps, _mm256_cmpeq_epi32, _mm256_loadu_si256, _mm256_movemask_ps,
            _mm256_set1_epi32,
        };
        let mut count = 0u32;
        let (blocks, tail) = active.as_chunks::<8>();
        // SAFETY: each complete block holds eight u32s; AVX2 is enabled
        // on this build target. The unaligned load has no alignment premise.
        unsafe {
            let needle = _mm256_set1_epi32(ty as i32);
            for block in blocks {
                let lanes = _mm256_loadu_si256(block.as_ptr().cast());
                let equal = _mm256_cmpeq_epi32(lanes, needle);
                count += (_mm256_movemask_ps(_mm256_castsi256_ps(equal)) as u32).count_ones();
            }
        }
        (count, tail)
    };
    #[cfg(not(all(target_arch = "x86_64", target_feature = "avx2")))]
    let (count, rest) = (0u32, active);
    count + rest.iter().filter(|&&v| v == ty).count() as u32
}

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
    // Never spend more decoding another plan than the length of this
    // binding chain. Only remember completed single-word results locally.
    pub(super) fn binder_mask(
        &mut self,
        e: ExprId,
        mut limit: u32,
        slots: &mut [[u32; 3]],
    ) -> R<Option<u64>> {
        debug_assert!(slots.len().is_power_of_two());
        Ok(match self.make_plan(e, &mut limit, slots)? {
            Some([bits, 0, 0, 0]) => Some(bits),
            _ => None,
        })
    }

    // A shift through an inner binder can turn bit 64 into bit 63.
    // Cache only complete, untruncated answers.
    fn make_plan(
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
        let [tag, lo, hi] = slots[e.slot() as usize & (slots.len() - 1)];
        if tag != NONE && tag == e.slot() {
            return Ok(Some([u64::from(lo) | (u64::from(hi) << 32), 0, 0, 0]));
        }
        if *credit == 0 {
            return Ok(None);
        }
        *credit -= 1;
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
                    self.make_plan(a, credit, slots)?,
                    self.make_plan(b, credit, slots)?,
                ),
                ExprKind::Lambda(_, d, b, _) | ExprKind::Pi(_, d, b, _) => union(
                    self.make_plan(d, credit, slots)?,
                    under_binder(self.make_plan(b, credit, slots)?),
                ),
                ExprKind::Let(_, t, v, b, _) => union(
                    union(
                        self.make_plan(t, credit, slots)?,
                        self.make_plan(v, credit, slots)?,
                    ),
                    under_binder(self.make_plan(b, credit, slots)?),
                ),
                ExprKind::Projection(_, _, x) => self.make_plan(x, credit, slots)?,
                _ => None,
            };
            Ok(m)
        })();
        self.leave();
        let m = result?;
        if let Some([bits, 0, 0, 0]) = m {
            slots[e.slot() as usize & (slots.len() - 1)] =
                [e.slot(), bits as u32, (bits >> 32) as u32];
        }
        Ok(m)
    }
}

#[cfg(test)]
#[test]
fn binder_rank_counts_each_lane_and_tail() {
    let active: [u32; 128] = std::array::from_fn(|i| [0, 17, u32::MAX][i % 3]);
    for length in 0..=active.len() {
        for key in [0, 17, u32::MAX, 9] {
            let expected = active[..length].iter().filter(|&&ty| ty == key).count();
            assert_eq!(binder_rank(&active[..length], key), expected as u32);
        }
    }
}
