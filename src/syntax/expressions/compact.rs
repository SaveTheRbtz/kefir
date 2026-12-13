//! Reuse unpublished head-reduction rows. A mark word covers 32 consecutive
//! rows. All incoming edges are known by the time a row is scanned in reverse
//! slot order, including edges within a word. No worklist or recursion.
//! In forward order the rank of a set bit gives the row's new slot.
use super::*;

#[derive(Default, Clone, Copy)]
struct Block {
    live: u32,
    before: u32,
}
crate::resource::charged::charged! { Block => 8 }

struct Marks {
    start: usize,
    blocks: Vec<Block>,
}

impl Marks {
    fn mark(&mut self, id: ExprId) {
        if let Some(i) = (id.0 as usize).checked_sub(self.start) {
            self.blocks[i / 32].live |= 1 << (i % 32);
        }
    }

    fn forward(&self, slot: u32) -> u32 {
        let Some(i) = (slot as usize).checked_sub(self.start) else {
            return slot;
        };
        let Block { live, before } = self.blocks[i / 32];
        let bit = 1 << (i % 32);
        debug_assert_ne!(live & bit, 0);
        before + (live & (bit - 1)).count_ones()
    }

    fn trace(&mut self, store: &Expressions, b: &mut Budget) -> Result<(), ResourceError> {
        for block in (0..self.blocks.len()).rev() {
            let mut bits = self.blocks[block].live;
            while bits != 0 {
                b.charge_work(1)?;
                let bit = 31 - bits.leading_zeros();
                let slot = self.start + block * 32 + bit as usize;
                let row = store.raw_get(ExprId(slot as u32))?;
                // Level IDs have no outgoing term edges.
                match row.raw_kind(store, |_| Ok(LevelId::ZERO))? {
                    ExprKind::App(x, y)
                    | ExprKind::Lambda(_, x, y, _)
                    | ExprKind::Pi(_, x, y, _) => {
                        self.mark(x);
                        self.mark(y);
                    }
                    ExprKind::Let(_, x, y, z, _) => {
                        self.mark(x);
                        self.mark(y);
                        self.mark(z);
                    }
                    ExprKind::Projection(_, _, x) | ExprKind::MData(_, x) => self.mark(x),
                    ExprKind::Bound(_)
                    | ExprKind::Free(_)
                    | ExprKind::Sort(_)
                    | ExprKind::Constant(..)
                    | ExprKind::Natural(_)
                    | ExprKind::String(_) => {}
                }
                // A child may have just been marked in this same block.
                bits = self.blocks[block].live & ((1 << bit) - 1);
            }
        }
        let mut count = 0usize;
        for block in &mut self.blocks {
            block.before = (self.start + count) as u32;
            count += block.live.count_ones() as usize;
        }
        b.charge_work(count as u64)
    }
}

impl Expressions {
    /// Only while one machine owns ALL handles into this generated suffix.
    /// Visit exactly the same mutable root slots for marking and relocation.
    /// All budget checks precede relocation. An invariant failure is terminal.
    pub(crate) fn compact_head(
        &mut self,
        start: usize,
        mut roots: impl FnMut(&mut dyn FnMut(&mut ExprId)),
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        let rows = self
            .len()
            .checked_sub(start)
            .ok_or(ResourceError::Invariant)?;
        let n = rows.div_ceil(32);
        if n == 0 || !b.has_storage_headroom(n.max(8) as u64 * 8) {
            return Ok(());
        }
        b.charge_work(n as u64 * 4 + OPERAND_BLOCK as u64)?;
        let mut marks = Marks {
            start,
            blocks: Vec::new(),
        };
        b.grow_vec(&mut marks.blocks, n)?;
        marks.blocks.resize(n, Block::default());
        roots(&mut |id| marks.mark(*id));
        let result = (|| {
            marks.trace(self, b)?;
            self.slide(&marks)?;
            roots(&mut |id| id.0 = marks.forward(id.0));
            Ok(())
        })();
        let bytes = marks.blocks.capacity() as u64 * 8;
        drop(marks);
        b.release(bytes)?;
        result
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
                    0..=2 | 6 | 9 | 10 => {}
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
                    self.extra_bases[dst / OPERAND_BLOCK - 1] = base;
                    base = extra as u32;
                }
            }
        }
        if !dst.is_multiple_of(OPERAND_BLOCK) {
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
            e.compact_head(prefix, |f| roots.iter_mut().for_each(f), &mut b)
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
            e.compact_head(prefix, |visit| visit(&mut roots[2]), &mut b)
                .unwrap();
            assert_eq!(e.len(), prefix);
            assert_eq!(e.extra_operands.len(), prefix - 1);
        }
    }
}
