//! Unpublished term rows and their side data.
use super::*;
use crate::syntax::compact::Marks;

impl Expressions {
    /// A suspended caller often keeps no new term, or just one variable or
    /// sort. These rows use no side storage and have no expression children.
    /// Keep the original level or local ID. Multiple aliases must follow the
    /// same row. The caller owns all roots and has prepaid two visits.
    pub(crate) fn retire_region(
        &mut self,
        mark: Watermark,
        root_bound: usize,
        mut roots: impl FnMut(&mut dyn FnMut(&mut ExprId)),
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        let start = mark.nodes;
        let mut first = None;
        let mut multiple = false;
        roots(&mut |id| {
            if id.0 as usize >= start {
                multiple |= *first.get_or_insert(*id) != *id;
            }
        });
        let Some(id) = first else {
            return self.discard_since(mark, b);
        };
        let row = self.raw_get(id)?;
        if !multiple && matches!(row.tag(), 0..=2) {
            let leaf = *row.stored;
            // Reuse the first slot. Its block base counts escapes strictly
            // before that block, so retaining the directory entry is valid.
            self.discard_since(
                Watermark {
                    nodes: start + 1,
                    ..mark
                },
                b,
            )?;
            self.nodes[start] = leaf;
            roots(&mut |root| {
                if *root == id {
                    *root = ExprId(start as u32);
                }
            });
            return Ok(());
        }
        b.charge_work(root_bound as u64 + 1)?;
        self.compact_suffix(start, roots, b)
    }

    /// Only while the caller owns ALL handles into this generated suffix.
    /// Visit exactly the same mutable root slots for marking and relocation.
    /// All budget checks precede relocation. An invariant failure is terminal.
    pub(crate) fn compact_suffix(
        &mut self,
        start: usize,
        mut roots: impl FnMut(&mut dyn FnMut(&mut ExprId)),
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        Marks::with_suffix(start, self.len(), b, |marks, b| {
            b.charge_work(OPERAND_BLOCK as u64)?;
            roots(&mut |id| marks.mark(id.0));
            marks.trace(b, |slot, marks| {
                let row = self.raw_get(ExprId(slot))?;
                // Level IDs have no outgoing term edges.
                match row.raw_kind(self, |_| Ok(LevelId::ZERO))? {
                    ExprKind::App(x, y)
                    | ExprKind::Lambda(_, x, y, _)
                    | ExprKind::Pi(_, x, y, _) => {
                        marks.mark(x.0);
                        marks.mark(y.0);
                    }
                    ExprKind::Let(_, x, y, z, _) => {
                        marks.mark(x.0);
                        marks.mark(y.0);
                        marks.mark(z.0);
                    }
                    ExprKind::Projection(_, _, x) | ExprKind::MData(_, x) => marks.mark(x.0),
                    ExprKind::Bound(_)
                    | ExprKind::Free(_)
                    | ExprKind::Sort(_)
                    | ExprKind::Constant(..)
                    | ExprKind::Natural(_)
                    | ExprKind::String(_)
                    | ExprKind::ByteArray(_) => {}
                }
                Ok(())
            })?;
            self.slide(marks)?;
            roots(&mut |id| id.0 = marks.forward(id.0));
            Ok(())
        })
    }

    pub(crate) fn list_growth(&self, mark: Watermark) -> usize {
        self.level_lists.len() - mark.level_lists
    }

    // Each constant owns one span, appended in term order. Keep surviving
    // spans in the same order, so neither pass can overwrite unread IDs.
    // Term compaction has already rewritten escaped operand ordinals.
    pub(crate) fn visit_levels(
        &mut self,
        mark: Watermark,
        map: &mut dyn FnMut(u32) -> u32,
    ) -> Result<(), ResourceError> {
        let mut dst = mark.level_lists;
        for i in mark.nodes..self.len() {
            let row = self.raw_get(ExprId(i as u32))?;
            match row.tag() {
                2 => self.nodes[i].fields[0] = map(row.stored.fields[0]),
                6 => {
                    let src = row.stored.fields[1] as usize;
                    let n = row.third(self)? as usize;
                    debug_assert!(dst <= src);
                    for j in 0..n {
                        let mut id = self.level_lists[src + j];
                        id.remap(map);
                        self.level_lists[dst + j] = id;
                    }
                    self.nodes[i].fields[1] = dst as u32;
                    dst += n;
                }
                _ => {}
            }
        }
        self.level_lists.truncate(dst);
        Ok(())
    }

    fn slide(&mut self, marks: &Marks) -> Result<(), ResourceError> {
        let mut dst = marks.start;
        let mut base = self.extra_bases[dst / OPERAND_BLOCK];
        let mut extra = base as usize;
        for i in dst - dst % OPERAND_BLOCK..dst {
            let header = self.nodes[i].header;
            extra += usize::from(header & STORED_ESCAPE != 0 && header & TAG_MASK != 3);
        }
        for (i, block) in marks.blocks.iter().enumerate() {
            let mut bits = block.live;
            while bits != 0 {
                let src = marks.start + i * 32 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let row = self.raw_get(ExprId(src as u32))?;
                let mut node = *row.stored;
                let tag = row.tag();
                let [a, b] = &mut node.fields;
                let mut third = row.third(self)?;
                match tag {
                    3 => {
                        *a = marks.forward(*a);
                        *b = marks.forward(*b);
                    }
                    4 | 5 => {
                        *b = marks.forward(*b);
                        third = marks.forward(third);
                    }
                    7 => {
                        // Each let owns one side row. Other side payloads
                        // contain no term IDs and remain declaration-local.
                        for id in &mut self.lets[*a as usize][1..4] {
                            *id = marks.forward(*id);
                        }
                    }
                    8 => third = marks.forward(third),
                    11 => *a = marks.forward(*a),
                    0..=2 | 6 | 9 | 10 | 12 => {}
                    _ => return Err(ResourceError::Invariant),
                }
                // Keep every escape, even if its operand now fits inline.
                // Neither the row cursor nor the escape cursor can overtake
                // its source. Apps use the same bits for neutral-head facts.
                if tag != 3 && node.header & STORED_ESCAPE != 0 {
                    let ordinal = extra as u32 - base;
                    node.header =
                        (node.header & !STORED_ORDINAL_MASK) | (ordinal << STORED_ORDINAL_SHIFT);
                    self.extra_operands[extra] = third;
                    extra += 1;
                } else if matches!(tag, 4 | 5) {
                    // Removing intervening rows can only shorten the gap.
                    let gap = dst as u32 - third;
                    debug_assert!((1..=16).contains(&gap));
                    node.header =
                        (node.header & !STORED_ORDINAL_MASK) | ((gap - 1) << STORED_ORDINAL_SHIFT);
                } else if tag == 8 {
                    node.header =
                        (node.header & !STORED_ORDINAL_MASK) | (third << STORED_ORDINAL_SHIFT);
                }
                self.nodes[dst] = node;
                dst += 1;
                // Delay overwriting the directory until the source cursor
                // has passed every row that could still read the old base.
                if dst.is_multiple_of(OPERAND_BLOCK) {
                    if self.extra_bases[dst / OPERAND_BLOCK - 1] != base {
                        self.extra_bases[dst / OPERAND_BLOCK - 1] = base;
                    }
                    base = extra as u32;
                }
            }
        }
        // A partial block that began before the cut already has its
        // immutable base. Do not acquire a mutable reference to it.
        if !dst.is_multiple_of(OPERAND_BLOCK) && self.extra_bases[dst / OPERAND_BLOCK] != base {
            self.extra_bases[dst / OPERAND_BLOCK] = base;
        }
        self.nodes.truncate(dst);
        self.extra_bases.truncate(dst.div_ceil(OPERAND_BLOCK));
        self.extra_operands.truncate(extra);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::names::Names;

    #[test]
    fn region_reuses_the_first_slot_without_bitmap_space() {
        use crate::resource::profile::MANAGED_LIVE_BYTES;
        let mut b = Budget::new();
        let levels = Levels::new(&mut b).unwrap();
        let names = Names::new(&mut b).unwrap();
        let mut e = Expressions::default();
        let older = e
            .append(ExprKind::Bound(0), &levels, &names, &mut b)
            .unwrap();
        let escaped = ExprKind::Constant(NameId::ANONYMOUS, &[LevelId::ZERO; 19]);
        for _ in 0..=OPERAND_BLOCK {
            let mark = e.watermark();
            let first = e.append(escaped, &levels, &names, &mut b).unwrap();
            for kind in [
                ExprKind::Free(7),
                ExprKind::Bound(2),
                ExprKind::Sort(LevelId::ZERO),
            ] {
                let term = e.append(kind, &levels, &names, &mut b).unwrap();
                let mut roots = [term, older, term];
                let spare = MANAGED_LIVE_BYTES - b.snapshot().live_capacity_bytes;
                b.reserve(spare).unwrap();
                e.retire_region(
                    mark,
                    roots.len(),
                    |visit| roots.iter_mut().for_each(visit),
                    &mut b,
                )
                .unwrap();
                b.release(spare).unwrap();
                assert_eq!(roots, [first, older, first]);
                assert_eq!(e.len(), mark.nodes + 1);
                assert_eq!(e.level_lists.len(), mark.level_lists);
                assert_eq!(e.extra_operands.len(), mark.extra_operands);
                assert_eq!(
                    e.raw_get(first).unwrap().kind(&e, &levels, &mut b).unwrap(),
                    kind
                );
                let fresh = e.append(escaped, &levels, &names, &mut b).unwrap();
                assert_eq!(
                    e.raw_get(fresh).unwrap().kind(&e, &levels, &mut b).unwrap(),
                    escaped
                );
            }
            let mut retained = older;
            e.retire_region(mark, 1, |visit| visit(&mut retained), &mut b)
                .unwrap();
            assert_eq!(e.len(), mark.nodes);
            assert_eq!(e.append(escaped, &levels, &names, &mut b).unwrap(), first);
        }
    }

    #[test]
    fn region_preserves_distinct_roots_and_a_single_parent_with_children() {
        let mut b = Budget::new();
        let levels = Levels::new(&mut b).unwrap();
        let names = Names::new(&mut b).unwrap();
        for keep_app in [false, true] {
            let mut e = Expressions::default();
            let mark = e.watermark();
            let mut push = |kind| e.append(kind, &levels, &names, &mut b).unwrap();
            push(ExprKind::Bound(0));
            let x = push(ExprKind::Free(1));
            let y = push(ExprKind::Free(1));
            let app = push(ExprKind::App(x, y));
            let mut roots = if keep_app { [app, app] } else { [x, y] };
            e.retire_region(mark, 2, |visit| roots.iter_mut().for_each(visit), &mut b)
                .unwrap();
            if keep_app {
                assert_eq!(roots, [ExprId(2); 2]);
                assert_eq!(
                    e.raw_get(roots[0])
                        .unwrap()
                        .kind(&e, &levels, &mut b)
                        .unwrap(),
                    ExprKind::App(ExprId(0), ExprId(1))
                );
            } else {
                assert_eq!(roots, [ExprId(0), ExprId(1)]);
                assert_eq!(e.len(), 2);
            }
        }
    }

    #[test]
    fn level_relocation_preserves_identity_and_compacts_argument_lists() {
        use crate::syntax::levels::LevelKind::{IMax, Max, Succ};
        for graph in [false, true] {
            let mut b = Budget::new();
            let names = Names::new(&mut b).unwrap();
            let name = NameId::ANONYMOUS;
            let mut levels = Levels::new(&mut b).unwrap();
            let old = levels.append(Succ(LevelId::ZERO), &names, &mut b).unwrap();
            let mut e = Expressions::default();
            let prefix = e
                .append(ExprKind::Constant(name, &[old]), &levels, &names, &mut b)
                .unwrap();
            if graph {
                levels.start_graph().unwrap();
            }
            let floor = levels.len();
            let mark = e.watermark();
            let mut external = old;
            for round in 0..3 {
                for _ in 0..40 {
                    levels.append(Succ(old), &names, &mut b).unwrap();
                }
                let left = levels.append(Succ(external), &names, &mut b).unwrap();
                let right = levels.append(Succ(external), &names, &mut b).unwrap();
                let pair = levels.append(Max(left, right), &names, &mut b).unwrap();
                let next = levels.append(IMax(pair, old), &names, &mut b).unwrap();
                let hash = levels.get(next, &mut b).unwrap().structural_hash();
                e.append(
                    ExprKind::Constant(name, &[next; 47]),
                    &levels,
                    &names,
                    &mut b,
                )
                .unwrap();
                let mut c = e
                    .append(
                        ExprKind::Constant(name, &[right; 19]),
                        &levels,
                        &names,
                        &mut b,
                    )
                    .unwrap();
                let mut sort = e
                    .append(ExprKind::Sort(left), &levels, &names, &mut b)
                    .unwrap();
                external = next;
                e.compact_suffix(
                    mark.nodes,
                    |v| {
                        v(&mut c);
                        v(&mut sort)
                    },
                    &mut b,
                )
                .unwrap();
                let before = b.snapshot().live_capacity_bytes;
                levels
                    .compact_suffix(
                        floor,
                        |map| {
                            external.remap(map);
                            e.visit_levels(mark, map)
                        },
                        &mut b,
                    )
                    .unwrap();
                assert_eq!(b.snapshot().live_capacity_bytes, before);
                assert_eq!(levels.len(), floor + 4 * (round + 1));
                assert_eq!(
                    levels.get(external, &mut b).unwrap().structural_hash(),
                    hash
                );
                let IMax(pair, root) = levels.get(external, &mut b).unwrap().kind() else {
                    panic!()
                };
                assert_eq!(root, old);
                let Max(left, right) = levels.get(pair, &mut b).unwrap().kind() else {
                    panic!()
                };
                assert_ne!(left, right);
                assert_eq!(e.level_lists.len(), 20);
                for (id, kind) in [
                    (prefix, ExprKind::Constant(name, &[old])),
                    (sort, ExprKind::Sort(left)),
                    (c, ExprKind::Constant(name, &[right; 19])),
                ] {
                    assert_eq!(
                        e.get(id, &mut b)
                            .unwrap()
                            .kind(&e, &levels, &mut b)
                            .unwrap(),
                        kind
                    );
                }
            }
        }
    }
    #[test]
    fn no_space_skips_marking_and_exhausted_work_releases_the_bitmap() {
        use crate::resource::profile::{MANAGED_LIVE_BYTES, WORK_CHARGED};

        let mut b = Budget::new();
        let levels = Levels::new(&mut b).unwrap();
        let names = Names::new(&mut b).unwrap();
        let mut store = Expressions::default();
        let mut root = store
            .append(ExprKind::Bound(0), &levels, &names, &mut b)
            .unwrap();
        for _ in 0..64 {
            store
                .append(ExprKind::Bound(1), &levels, &names, &mut b)
                .unwrap();
            root = store
                .append(ExprKind::App(root, root), &levels, &names, &mut b)
                .unwrap();
        }
        let original = root;
        let before = b.snapshot();
        let spare = MANAGED_LIVE_BYTES - before.live_capacity_bytes;
        b.reserve(spare).unwrap();
        store
            .compact_suffix(0, |_| panic!("no scratch space"), &mut b)
            .unwrap();
        b.release(spare).unwrap();

        // Enough to allocate the mark table and begin tracing, too little
        // to trace the whole chain. Relocation must not have started.
        b.charge_work(WORK_CHARGED - b.snapshot().work_charged - 64)
            .unwrap();
        let mut visits = 0;
        let result = store.compact_suffix(
            0,
            |visit| {
                visits += 1;
                visit(&mut root);
            },
            &mut b,
        );
        assert_eq!(result, Err(ResourceError::Work));
        assert_eq!(visits, 1);
        assert_eq!(root, original);
        assert_eq!(store.len(), 129);
        assert_eq!(b.snapshot().live_capacity_bytes, before.live_capacity_bytes);
    }

    #[test]
    fn sliding_matches_building_only_survivors() {
        // Start and finish at every offset in an operand block. Include
        // sharing, duplicate roots and edges across the pinned boundary.
        for prefix in 1..=32 {
            let mut b = Budget::new();
            let levels = Levels::new(&mut b).unwrap();
            let names = Names::new(&mut b).unwrap();
            let name = NameId::ANONYMOUS;
            let mut build = |sparse: bool| {
                let mut e = Expressions::default();
                let mut push = |kind| e.append(kind, &levels, &names, &mut b).unwrap();
                let first = push(ExprKind::Bound(0));
                for _ in 1..prefix {
                    push(ExprKind::Constant(name, &[LevelId::ZERO; 19]));
                }
                let mut root = first;
                for i in 0..40 {
                    if sparse {
                        for _ in 0..i % 19 {
                            push(ExprKind::Projection(name, 42, root));
                        }
                    }
                    let atom = push(match i % 5 {
                        0 => ExprKind::Bound(39),
                        1 => ExprKind::Sort(LevelId::ZERO),
                        2 => ExprKind::String(b"xyz"),
                        3 => ExprKind::Natural(b"900"),
                        _ => ExprKind::Free(9),
                    });
                    root = push(match i % 6 {
                        0 => ExprKind::App(root, atom),
                        1 => ExprKind::Pi(name, atom, root, BinderInfo::Implicit),
                        2 => ExprKind::Lambda(name, atom, root, BinderInfo::InstanceImplicit),
                        3 => ExprKind::Let(name, first, root, atom, false),
                        4 => ExprKind::Projection(name, 2, root),
                        _ => ExprKind::MData(br#"{"field":"value"}"#, root),
                    });
                    if i % 6 >= 4 {
                        root = push(ExprKind::App(root, atom));
                    }
                }
                let app = push(ExprKind::App(first, first));
                (e, [root, app, first, root])
            };
            let (expected, ids) = build(false);
            let (mut e, mut roots) = build(true);
            let before = b.snapshot().live_capacity_bytes;
            e.compact_suffix(prefix, |f| roots.iter_mut().for_each(f), &mut b)
                .unwrap();
            assert_eq!(b.snapshot().live_capacity_bytes, before);
            assert_eq!(roots, ids);
            assert_eq!(e.len(), expected.len());
            for slot in 0..e.len() {
                let id = ExprId(slot as u32);
                let (a, z) = (e.raw_get(id).unwrap(), expected.raw_get(id).unwrap());
                assert_eq!(
                    a.kind(&e, &levels, &mut b).unwrap(),
                    z.kind(&expected, &levels, &mut b).unwrap()
                );
                assert_eq!(a.syntax_fingerprint(), z.syntax_fingerprint());
                assert_eq!(a.binding_mask(), z.binding_mask());
                assert_eq!(a.neutral_application_reads(), z.neutral_application_reads());
            }
            let next = ExprKind::Projection(name, 7, roots[0]);
            let id = e.append(next, &levels, &names, &mut b).unwrap();
            assert_eq!(
                e.raw_get(id).unwrap().kind(&e, &levels, &mut b).unwrap(),
                next
            );
            e.compact_suffix(prefix, |visit| visit(&mut roots[2]), &mut b)
                .unwrap();
            assert_eq!(e.len(), prefix);
            assert_eq!(e.extra_operands.len(), prefix - 1);
        }
    }
}
