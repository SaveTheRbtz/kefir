//! Raw universe reconstruction, scoped to the declarations that can
//! observe it.
//!
//! Official Lean keeps a decoded parameter-bearing `imax` whose right argument
//! is provably positive, or a raw `max`, in its original shape until a
//! substitution rebuilds it; the value kernel rebuilds such levels eagerly and
//! can therefore accept where Lean rejects. Declarations that can observe such
//! a level stay on the ordinary route. A declaration can observe one only
//! through its own original roots (a `Sort` or constant instance containing a
//! marked level) or through a constant whose installation was marked, so a
//! declaration that reaches neither behaves exactly as in an input without
//! such a level.
//!
//! Invariant (by construction, to be proven): every installed entry whose
//! original roots reach a marked level, or a marked entry, is itself marked.
//! Ordinary declarations are marked from their own roots at publication;
//! inductive stages are marked as a whole from the original types of every
//! staged member, so constructors and generated recursors share the group's
//! mark; quotient packages are fixed shapes and are never marked; unsafe
//! candidates are marked whenever a marked level exists, because safe
//! declarations cannot use them and the mark only withholds the value kernel.

use super::Environment;
use crate::resource::{Budget, ResourceError};
use crate::syntax::expressions::{ExprId, ExprKind, Expressions};
use crate::syntax::levels::{LevelId, Levels};
use crate::syntax::names::Names;

impl Environment<'_> {
    /// Whether the committed or staged entry at `slot` was marked.
    pub(crate) fn raw_universe(&self, slot: u32) -> bool {
        self.entries
            .get(slot as usize)
            .is_some_and(super::Template::raw_universe)
    }

    /// Mark every member of the current inductive stage when any staged
    /// original signature reaches a marked level or a marked entry. Called
    /// after the last member is staged and before the stage is prepared for
    /// commit; an abandoned stage discards its entries with their marks.
    pub(super) fn mark_stage_raw_universe(
        &mut self,
        raw_walk: &mut Reachability,
        names: &Names,
        exprs: &Expressions,
        levels: &Levels,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        if !levels.has_raw_imax_rebuild() {
            return Ok(());
        }
        let stage = self.stage.ok_or(ResourceError::Invariant)?;
        let committed = self.len();
        // Generated auxiliary templates are not original roots: mark the
        // whole stage rather than trust them.
        let mut mark = stage.auxiliary.is_some();
        let mut index = committed;
        while !mark && index < self.entries.len() {
            let entry = self.entries[index];
            index += 1;
            if !matches!(entry.kind, super::StoredKind::Signature(_)) {
                return Err(ResourceError::Invariant);
            }
            let root = ExprId::from_stored_original(entry.type_slot);
            mark = raw_walk.reaches(self, committed, &[root], names, exprs, levels, b)?;
        }
        if mark {
            for entry in &mut self.entries.owned()?[committed..] {
                entry.marks |= super::RAW_UNIVERSE;
            }
        }
        Ok(())
    }

    /// Mark every entry from `from` once a marked level exists. Used where no
    /// original roots are walked: unsafe candidates, before their commit, and
    /// nested inductive groups, whose staged signatures are generated, right
    /// after theirs. A failure here is an internal failure of the declaration.
    pub(super) fn mark_all_raw_universe(
        &mut self,
        from: usize,
        levels: &Levels,
    ) -> Result<(), ResourceError> {
        if levels.has_raw_imax_rebuild() {
            for entry in self
                .entries
                .owned()?
                .get_mut(from..)
                .ok_or(ResourceError::Invariant)?
            {
                entry.marks |= super::RAW_UNIVERSE;
            }
        }
        Ok(())
    }
}

fn marked(levels: &Levels, ids: &[LevelId], b: &mut Budget) -> Result<bool, ResourceError> {
    for &id in ids {
        if levels.get(id, b)?.has_raw_imax() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// One traversal per declaration frontier. A bit means either already
/// enqueued in this walk, or fully traversed with no marked levels and
/// every referenced name resolved in an earlier committed prefix. Only
/// original expression rows can be queued. Installation never replaces a
/// committed name, and all clients advance through a single stream.
#[derive(Default)]
pub(super) struct Reachability {
    seen: Vec<u64>,
    queue: Vec<u32>,
}
impl Reachability {
    pub(super) fn retire(&mut self, b: &mut Budget) -> Result<(), ResourceError> {
        let bytes = self.seen.capacity() as u64 * 8 + self.queue.capacity() as u64 * 4;
        *self = Self::default();
        b.release(bytes)
    }

    #[inline]
    fn push(&mut self, slot: u32, b: &mut Budget) -> Result<(), ResourceError> {
        let index = slot as usize / 64;
        let mask = 1u64 << (slot % 64);
        let word = &mut self.seen[index];
        if *word & mask == 0 {
            let need = self.queue.len() + 1;
            if self.queue.len() == self.queue.capacity() {
                b.grow_vec(&mut self.queue, need)?;
            }
            self.queue.push(slot);
            *word |= mask;
        }
        Ok(())
    }

    /// Whether any original root reaches a marked level or a marked
    /// constant below `before`. References to later names contribute no
    /// marks here, but their status can change at the next frontier.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn reaches(
        &mut self,
        env: &Environment,
        before: usize,
        roots: &[ExprId],
        names: &Names,
        exprs: &Expressions,
        levels: &Levels,
        b: &mut Budget,
    ) -> Result<bool, ResourceError> {
        if !levels.has_raw_imax_rebuild() {
            return Ok(false);
        }
        let Some(last) = roots.iter().map(|r| r.slot()).max() else {
            return Ok(false);
        };
        // The ordering check below bounds every slot by the largest root.
        let words = last as usize / 64 + 1;
        if words > self.seen.len() {
            b.charge_work((words - self.seen.len()) as u64)?;
            b.grow_vec(&mut self.seen, words)?;
            self.seen.resize(words, 0);
        }
        let mut closed = true;
        let result = self.walk(env, before, roots, names, exprs, levels, b, &mut closed);
        // Roll back this walk alone on a partial visit or an unresolved
        // reference. Never reuse a negative answer for an open frontier.
        if !closed || result != Ok(false) {
            for &slot in &self.queue {
                self.seen[slot as usize / 64] &= !(1u64 << (slot % 64));
            }
        }
        self.queue.clear();
        result
    }

    // Visit consecutive applications and binders with two inline children.
    // Each such row costs one work unit, grows the queue by at most two
    // entries, and can neither find a marked level nor resolve a name.
    // Preserve queue order for rollback. If space, work or an ordering
    // check runs out, the scalar walk still sees the first untouched row.
    #[inline(never)]
    fn expand_pairs(
        &mut self,
        mut next: usize,
        exprs: &Expressions,
        b: &mut Budget,
    ) -> Result<usize, ResourceError> {
        use crate::syntax::expressions::UniverseOperands;
        let first = next;
        let spare = self.queue.capacity() - self.queue.len();
        let rows = b.remaining_work().min((spare / 2) as u64) as usize;
        let end = next + rows;
        while next < end {
            let Some(&slot) = self.queue.get(next) else {
                break;
            };
            let UniverseOperands::Pair(left, right) = exprs.raw_universe_operands(slot as usize)
            else {
                break;
            };
            if left >= slot || right >= slot {
                break;
            }
            for child in [left, right] {
                let word = &mut self.seen[child as usize / 64];
                let bit = 1u64 << (child % 64);
                if *word & bit == 0 {
                    self.queue.push(child);
                    *word |= bit;
                }
            }
            next += 1;
        }
        let count = (next - first) as u64;
        b.charge_work(count)?;
        b.observe(crate::resource::Event::TableLookups, count * 2);
        Ok(next)
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        &mut self,
        env: &Environment,
        before: usize,
        roots: &[ExprId],
        names: &Names,
        exprs: &Expressions,
        levels: &Levels,
        b: &mut Budget,
        closed: &mut bool,
    ) -> Result<bool, ResourceError> {
        for root in roots {
            self.push(root.slot(), b)?;
        }
        let mut next = 0;
        while next < self.queue.len() {
            next = self.expand_pairs(next, exprs, b)?;
            let Some(&slot) = self.queue.get(next) else {
                break;
            };
            next += 1;
            b.charge_work(1)?;
            let id = ExprId::from_stored_original(slot);
            let mut child = |c: ExprId, b: &mut Budget| {
                if c.slot() >= slot {
                    return Ok(false);
                }
                self.push(c.slot(), b).map(|()| true)
            };
            let mut visible = |name, b: &mut Budget| {
                let slot = env.lookup(name, before, names, b)?.and_then(|sig| sig.slot);
                *closed &= slot.is_some();
                Ok::<_, ResourceError>(slot.is_some_and(|s| env.raw_universe(s)))
            };
            let ordered = match exprs.get(id, b)?.kind(exprs, levels, b)? {
                ExprKind::Bound(_)
                | ExprKind::Free(_)
                | ExprKind::Natural(_)
                | ExprKind::String(_)
                | ExprKind::ByteArray(_) => true,
                ExprKind::Sort(level) => {
                    if marked(levels, &[level], b)? {
                        return Ok(true);
                    }
                    true
                }
                ExprKind::Constant(name, args) => {
                    if marked(levels, args, b)? {
                        return Ok(true);
                    }
                    if visible(name, b)? {
                        return Ok(true);
                    }
                    true
                }
                ExprKind::App(f, a) => child(f, b)? && child(a, b)?,
                ExprKind::Lambda(_, d, body, _) | ExprKind::Pi(_, d, body, _) => {
                    child(d, b)? && child(body, b)?
                }
                ExprKind::Let(_, t, v, body, _) => child(t, b)? && child(v, b)? && child(body, b)?,
                ExprKind::Projection(name, _, target) => {
                    if visible(name, b)? {
                        return Ok(true);
                    }
                    child(target, b)?
                }
                ExprKind::MData(_, inner) => child(inner, b)?,
            };
            if !ordered {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn raw_marks_follow_original_dependencies_at_each_frontier() {
    use super::validation::stream::with_theorem_fixture;
    // A reads the marked universe in its type. B only reads it through its
    // body, and b through B. The separate P and h cannot observe that chain.
    let input = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"u"}}
{"in":2,"str":{"pre":0,"str":"A"}}
{"in":3,"str":{"pre":0,"str":"B"}}
{"in":4,"str":{"pre":0,"str":"b"}}
{"in":5,"str":{"pre":0,"str":"P"}}
{"in":6,"str":{"pre":0,"str":"h"}}
{"in":7,"str":{"pre":0,"str":"t"}}
{"il":1,"succ":0}
{"il":2,"param":1}
{"il":3,"imax":[2,1]}
{"ie":0,"sort":3}
{"axiom":{"isUnsafe":false,"levelParams":[1],"name":2,"type":0}}
{"ie":1,"sort":1}
{"ie":2,"const":{"name":2,"us":[0]}}
{"def":{"all":[3],"name":3,"hints":"abbrev","levelParams":[],"safety":"safe","type":1,"value":2}}
{"ie":3,"const":{"name":3,"us":[]}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":4,"type":3}}
{"ie":4,"sort":0}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":5,"type":4}}
{"ie":5,"const":{"name":5,"us":[]}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":6,"type":5}}
{"ie":6,"const":{"name":6,"us":[]}}
{"app":{"arg":1,"fn":1},"ie":7}
{"app":{"arg":7,"fn":3},"ie":8}
{"forallE":{"binderInfo":"default","body":8,"name":0,"type":7},"ie":9}
{"thm":{"all":[7],"name":7,"levelParams":[],"type":5,"value":6}}
"#;
    with_theorem_fixture(input, |env, req, scope, decoder, b| {
        let (names, levels, exprs) = decoder.syntax();
        assert_eq!(scope.before, 5);
        assert_eq!(
            [0, 1, 2, 3, 4].map(|i| env.raw_universe(i)),
            [true, true, true, false, false],
        );
        // The first three queued rows are a Pi and two applications.
        // Row 7 has the same child twice. Slot 3 refers to B, hidden
        // at the first frontier and transitively marked at the next.
        let root = ExprId::from_stored_original(9);
        let mut limited = Budget::new();
        let mut pending = Reachability::default();
        limited.grow_vec(&mut pending.seen, 1).unwrap();
        pending.seen.push(0);
        pending.push(root.slot(), &mut limited).unwrap();
        limited.charge_work(limited.remaining_work() - 2).unwrap();
        let next = pending.expand_pairs(0, exprs, &mut limited).unwrap();
        assert_eq!(next, 2);
        assert_eq!(pending.queue, [9, 7, 8, 1]);
        assert_eq!(limited.remaining_work(), 0);
        assert_eq!(
            pending.expand_pairs(next, exprs, &mut limited).unwrap(),
            next
        );
        assert_eq!(pending.queue, [9, 7, 8, 1]);
        pending.retire(&mut limited).unwrap();
        assert_eq!(limited.snapshot().live_capacity_bytes, 0);
        let initial = b.snapshot().live_capacity_bytes;
        let mut walk = Reachability::default();
        assert!(
            !walk
                .reaches(env, 1, &[root], names, exprs, levels, b)
                .unwrap()
        );
        assert!(
            walk.reaches(env, 2, &[root], names, exprs, levels, b)
                .unwrap()
        );
        assert!(
            !walk
                .reaches(
                    env,
                    scope.before,
                    &[req.ty, req.value.unwrap()],
                    names,
                    exprs,
                    levels,
                    b
                )
                .unwrap()
        );
        // Only fully resolved, unmarked roots can avoid a second visit.
        let work = b.snapshot().work_charged;
        assert!(
            !walk
                .reaches(
                    env,
                    scope.before,
                    &[req.ty, req.value.unwrap()],
                    names,
                    exprs,
                    levels,
                    b
                )
                .unwrap()
        );
        assert_eq!(work, b.snapshot().work_charged);
        // An early positive leaves queued siblings. A new walk must still
        // visit those slots, including the root that caused the early exit.
        assert!(
            walk.reaches(
                env,
                scope.before,
                &[root, ExprId::from_stored_original(0)],
                names,
                exprs,
                levels,
                b
            )
            .unwrap()
        );
        assert!(
            walk.reaches(
                env,
                scope.before,
                &[ExprId::from_stored_original(0)],
                names,
                exprs,
                levels,
                b
            )
            .unwrap()
        );
        walk.retire(b).unwrap();
        assert_eq!(initial, b.snapshot().live_capacity_bytes);
        let reader = Environment {
            entries: env.entries.prefix(2).unwrap(),
            by_name: env.by_name.prefix(env.by_name.len()).unwrap(),
            names: env.names.prefix(env.names.len()).unwrap(),
            hints: env.hints.prefix(env.hints.len()).unwrap(),
            committed: 2,
            ..Environment::default()
        };
        assert!(
            walk.reaches(&reader, 2, &[root], names, exprs, levels, b)
                .unwrap()
        );
        walk.retire(b).unwrap();
        assert_eq!(initial, b.snapshot().live_capacity_bytes);
        assert!(!reader.raw_universe(2));
    });
}
