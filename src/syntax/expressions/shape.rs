//! On-demand comparison by relative ranks of loose variables. Based on
//! Lojok's copies.mojo (87f448c). No source-wide representative table.
//! A shape hit still requires a comparison of the actual captured values.
use super::*;

#[inline(always)]
fn ranks(child: u32, positions: u32) -> u32 {
    debug_assert_eq!(child & !positions, 0);
    #[cfg(all(target_arch = "x86_64", target_feature = "bmi2"))]
    {
        // SAFETY: this binary already requires BMI2.
        unsafe { std::arch::x86_64::_pext_u32(child, positions) }
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "bmi2")))]
    {
        let (mut word, mut bit, mut positions) = (0, 1, positions);
        while positions != 0 {
            let lowest = positions & positions.wrapping_neg();
            if child & lowest != 0 {
                word |= bit;
            }
            bit <<= 1;
            positions &= positions - 1;
        }
        word
    }
}
impl Expressions {
    #[inline(always)]
    pub(crate) fn closure_hint(&self, body: ExprId) -> u32 {
        let Ok(n) = self.raw_get(body) else {
            return body.slot();
        };
        let Some(mask) = n.plain_binding_mask() else {
            return body.slot();
        };
        // The caller fixes the binder at position zero. The number of
        // occupied positions alone can conflate unrelated large expressions.
        let count = mask.count_ones();
        if count > 4 {
            return body.slot();
        }
        ((mask & 1) << 4) | u32::from(n.tag()) | (count << 5) | (n.depth() << 11)
    }

    /// Return the two outer supports only for a verified renaming.
    /// Position zero always denotes the binder, even when unused.
    pub(crate) fn matching_bodies(
        &self,
        a: ExprId,
        b: ExprId,
        fuel: &mut u32,
    ) -> Option<(u32, u32)> {
        let u = self.original_capture_mask(a)?;
        let v = self.original_capture_mask(b)?;
        if (u ^ v) & 1 != 0 || !self.same_shape(a.slot(), b.slot(), u | 1, v | 1, fuel) {
            return None;
        }
        Some((u >> 1, v >> 1))
    }

    // Two incoming supports are in rank correspondence. Validate that
    // both children read the same subset, then apply that correspondence
    // recursively. A shared closed subtree is a single comparison.
    fn same_shape(&self, a: u32, b: u32, left: u32, right: u32, fuel: &mut u32) -> bool {
        if *fuel == 0 {
            return false;
        }
        *fuel -= 1;
        if a == b && left == right {
            return true;
        }
        let x = Expression {
            id: ExprId(a),
            stored: &self.nodes[a as usize],
        };
        let y = Expression {
            id: ExprId(b),
            stored: &self.nodes[b as usize],
        };
        let (Some(u), Some(v)) = (x.plain_binding_mask(), y.plain_binding_mask()) else {
            return false;
        };
        if ranks(u, left) != ranks(v, right) {
            return false;
        }
        if a == b {
            return true;
        }
        if u == 0 || x.tag() != y.tag() {
            return false;
        }
        let [f, g] = x.stored.fields;
        let [h, k] = y.stored.fields;
        match x.tag() {
            0 => true,
            3 => self.same_shape(f, h, u, v, fuel) && self.same_shape(g, k, u, v, fuel),
            4 | 5 => {
                let (Ok(s), Ok(t)) = (x.body(self), y.body(self)) else {
                    return false;
                };
                self.same_shape(g, k, u, v, fuel)
                    && self.same_shape(s, t, (u << 1) | 1, (v << 1) | 1, fuel)
            }
            8 => {
                let (Ok(s), Ok(t)) = (x.third(self), y.third(self)) else {
                    return false;
                };
                (f, g) == (h, k) && self.same_shape(s, t, u, v, fuel)
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;
    use crate::syntax::names::{Component, Names};
    use ExprKind::*;

    fn compare(store: &Expressions, a: ExprId, b: ExprId, fuel: &mut u32) -> bool {
        let support = |id| store.original_capture_mask(id).unwrap() | 1;
        store.same_shape(a.slot(), b.slot(), support(a), support(b), fuel)
    }

    #[test]
    fn rank_correspondence_pins_each_binder_and_every_occurrence() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let levels = Levels::new(&mut b).unwrap();
        let mut e = Expressions::default();
        let mut put = |k| e.append(k, &levels, &names, &mut b).unwrap();
        let [z, a, c, d, last] = [0, 1, 2, 5, 31].map(|i| put(Bound(i)));
        let near = put(App(c, a));
        let far = put(App(last, d));
        let swapped = put(App(d, last));
        let shifted = put(App(c, d));
        // Only the shared leaf disagrees. Both right subtrees contain
        // all the occupied outer positions in descending rank order.
        let wider = put(App(d, c));
        let high = put(App(c, near));
        let low = put(App(c, wider));
        let pinned = put(App(c, z));
        let repeated = put(App(near, c));
        let correct = put(App(far, last));
        let wrong = put(App(far, d));
        // The nested binder binds its body only. Domain #31 disappears
        // when entering the body, which still distinguishes #0 and #1.
        let xy = put(App(z, a));
        let yx = put(App(a, z));
        let n = NameId::ANONYMOUS;
        let info = BinderInfo::Default;
        let left = put(Lambda(n, c, xy, info));
        let right = put(Lambda(n, last, xy, info));
        let crossed = put(Lambda(n, last, yx, info));
        let pi = put(Pi(n, last, xy, info));
        let same = |x, y| compare(&e, x, y, &mut 32);
        assert!(same(near, far) && same(repeated, correct));
        assert!(!same(repeated, wrong));
        assert!(!same(near, swapped));
        // The exact same child #2 occurs at different ranks.
        assert!(!same(near, shifted));
        assert!(!same(high, low));
        assert!(!same(pinned, far));
        assert!(same(left, right));
        assert!(!same(left, crossed) && !same(left, pi));
    }

    #[test]
    fn hint_collisions_and_budget_exhaustion_fail_closed() {
        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let [r, s] = ["R", "S"].map(|name| {
            names
                .append(NameId::ANONYMOUS, Component::String(name), &mut b)
                .unwrap()
        });
        let levels = Levels::new(&mut b).unwrap();
        let mut e = Expressions::default();
        let mut put = |k| e.append(k, &levels, &names, &mut b).unwrap();
        let [a, c, d, g, h, wide] = [1, 2, 7, 13, 31, 32].map(|i| put(Bound(i)));
        let one = put(Natural(b"1"));
        let two = put(Natural(b"2"));
        let literals = [put(App(one, a)), put(App(two, c))];
        let field = put(Projection(r, 0, a));
        let good = put(Projection(r, 0, c));
        let index = put(Projection(r, 1, c));
        let family = put(Projection(s, 0, c));
        let four = [c, d, g].into_iter().fold(a, |x, y| put(App(x, y)));
        let five = put(App(four, h));
        let meta = put(MData(b"{}", a));
        let free = put(Free(0));
        let suspect = [wide, meta, free].map(|v| put(App(v, a)));
        // Two compact DAGs each unfold into 31 comparisons. Fuel is shared
        // between children, including both edges of each repeated subtree.
        let [x, y] = [a, c].map(|v| (0..4).fold(v, |t, _| put(App(t, t))));
        let [xx, yy] = [x, y].map(|t| put(App(t, t)));
        assert_eq!(e.closure_hint(field), e.closure_hint(index));
        assert!(compare(&e, field, good, &mut 32));
        assert!(!compare(&e, field, index, &mut 32));
        assert!(!compare(&e, field, family, &mut 32));
        assert!(!compare(&e, literals[0], literals[1], &mut 32));
        assert_eq!(e.original_capture_mask(five).unwrap().count_ones(), 5);
        assert_eq!(e.closure_hint(five), five.slot());
        for v in suspect {
            assert_eq!(e.original_capture_mask(v), None);
            assert_eq!(e.closure_hint(v), v.slot());
        }
        let mut fuel = 31;
        assert!(compare(&e, x, y, &mut fuel));
        assert_eq!(fuel, 0);
        assert!(!compare(&e, a, a, &mut fuel));
        let mut fuel = 32;
        assert!(!compare(&e, xx, yy, &mut fuel));
        assert_eq!(fuel, 0);
    }
}
