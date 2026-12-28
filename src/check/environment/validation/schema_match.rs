//! Exact generated/export schema relation; not conversion or a type judgment.
use crate::decode::primitive_decode::ordinary_session::{Stop, Working};
use crate::resource::{Budget, Event, ResourceError};
use crate::syntax::expressions::{ExprId, ExprKind};
use crate::syntax::levels::{LevelId, LevelKind, LevelNames, NameId};
use crate::syntax::names::Names;
mod memo;
use memo::{Key, Memo};
fn same(names: &Names, a: NameId, b: NameId, bgt: &mut Budget) -> Result<bool, ResourceError> {
    Ok(names.summary(a, bgt)?.canonical == names.summary(b, bgt)?.canonical)
}
// General exact generated/export relation, including raw universe structure.
#[derive(Clone, Copy)]
enum Pair {
    Expression(ExprId, ExprId),
    Level(LevelId, LevelId),
}
pub(super) fn matches(work: &mut Working<'_>, a: ExprId, b: ExprId) -> Result<bool, Stop> {
    compare::<false>(work, a, b)
}

/// Raw identity for specialization keys includes the exact metadata payload.
/// Schema matching retains its own eligibility rule for metadata.
pub(super) fn nested_key(work: &mut Working<'_>, a: ExprId, b: ExprId) -> Result<bool, Stop> {
    compare::<true>(work, a, b)
}

fn compare<const KEY: bool>(work: &mut Working<'_>, a: ExprId, b: ExprId) -> Result<bool, Stop> {
    let mut pairs = Vec::new();
    let mut memo = Memo::default();
    work.budget.reserve(96)?;
    fn pair(work: &mut Working<'_>, v: &mut Vec<Pair>, p: Pair) -> Result<(), Stop> {
        let n = v.len().checked_add(1).ok_or(ResourceError::Counter)?;
        work.budget.reserve_frames(1)?;
        if let Err(e) = work.budget.grow_vec(v, n) {
            work.budget.release_frames(1)?;
            return Err(e.into());
        }
        v.push(p);
        Ok(())
    }
    let result = (|| {
        pair(work, &mut pairs, Pair::Expression(a, b))?;
        while let Some(p) = pairs.pop() {
            work.budget.release_frames(1)?;
            work.budget.charge_work(1)?;
            work.budget.observe(Event::MachineSteps, 1);
            // Only compare rows from these immutable stores. Ordinary schema
            // matching excludes MData even if hidden under an identical parent.
            // Nested key comparison accepts the exact same metadata bytes.
            match p {
                Pair::Level(a, b) if a == b => {
                    work.levels.get(a, work.budget)?;
                    continue;
                }
                Pair::Expression(a, b) if a == b => {
                    let row = work.expressions.get(a, work.budget)?;
                    if KEY || !row.has_metadata() {
                        continue;
                    }
                }
                _ => {}
            }
            // This relation is a conjunction over ordered pairs. The first
            // visit checks the outer constructor and enqueues every child.
            // Repeats add no obligations. A mismatch or resource failure
            // abandons the whole set, and only an empty worklist can succeed.
            let fresh = memo.discover(Key::from(p), work.budget)?;
            cache_event!(Schema, lookup(!fresh));
            if !fresh {
                continue;
            }
            match p {
                Pair::Level(a, b) => match (
                    work.levels.get(a, work.budget)?.kind(),
                    work.levels.get(b, work.budget)?.kind(),
                ) {
                    (LevelKind::Zero, LevelKind::Zero) => (),
                    (LevelKind::Param(a), LevelKind::Param(b)) => {
                        if !same(work.names, a, b, work.budget)? {
                            return Ok(false);
                        }
                    }
                    (LevelKind::Succ(a), LevelKind::Succ(b)) => {
                        pair(work, &mut pairs, Pair::Level(a, b))?
                    }
                    (LevelKind::Max(a, c), LevelKind::Max(b, d))
                    | (LevelKind::IMax(a, c), LevelKind::IMax(b, d)) => {
                        pair(work, &mut pairs, Pair::Level(c, d))?;
                        pair(work, &mut pairs, Pair::Level(a, b))?;
                    }
                    _ => return Ok(false),
                },
                Pair::Expression(a, b) => {
                    let a = work.expressions.get(a, work.budget)?.kind(
                        work.expressions,
                        work.levels,
                        work.budget,
                    )?;
                    let b = work.expressions.get(b, work.budget)?.kind(
                        work.expressions,
                        work.levels,
                        work.budget,
                    )?;
                    match (a, b) {
                        (ExprKind::Pi(_, a, c, _), ExprKind::Pi(_, b, d, _))
                        | (ExprKind::Lambda(_, a, c, _), ExprKind::Lambda(_, b, d, _))
                        | (ExprKind::App(a, c), ExprKind::App(b, d)) => {
                            pair(work, &mut pairs, Pair::Expression(c, d))?;
                            pair(work, &mut pairs, Pair::Expression(a, b))?;
                        }
                        (ExprKind::Let(_, a, c, e, x), ExprKind::Let(_, b, d, f, y)) if x == y => {
                            pair(work, &mut pairs, Pair::Expression(e, f))?;
                            pair(work, &mut pairs, Pair::Expression(c, d))?;
                            pair(work, &mut pairs, Pair::Expression(a, b))?;
                        }
                        (ExprKind::Bound(a), ExprKind::Bound(b))
                        | (ExprKind::Free(a), ExprKind::Free(b))
                            if a == b => {}
                        (ExprKind::Sort(a), ExprKind::Sort(b)) => {
                            pair(work, &mut pairs, Pair::Level(a, b))?
                        }
                        (ExprKind::Constant(a, av), ExprKind::Constant(b, bv)) => {
                            if av.len() != bv.len() || !same(work.names, a, b, work.budget)? {
                                return Ok(false);
                            };
                            // Copy one pair at a time without borrowing the whole Working.
                            for i in 0..av.len() {
                                work.budget.reserve_frames(1)?;
                                let needed =
                                    pairs.len().checked_add(1).ok_or(ResourceError::Counter)?;
                                if let Err(e) = work.budget.grow_vec(&mut pairs, needed) {
                                    work.budget.release_frames(1)?;
                                    return Err(e.into());
                                }
                                pairs.push(Pair::Level(av[i], bv[i]));
                            }
                        }
                        (ExprKind::Natural(a), ExprKind::Natural(b))
                        | (ExprKind::String(a), ExprKind::String(b)) => {
                            work.budget.charge_work(a.len() as u64 + 1)?;
                            if a != b {
                                return Ok(false);
                            }
                        }
                        (ExprKind::MData(a, c), ExprKind::MData(b, d)) if KEY => {
                            work.budget.charge_work(a.len() as u64 + 1)?;
                            if a != b {
                                return Ok(false);
                            }
                            pair(work, &mut pairs, Pair::Expression(c, d))?;
                        }
                        (ExprKind::Projection(a, i, c), ExprKind::Projection(b, j, d))
                            if i == j =>
                        {
                            if !same(work.names, a, b, work.budget)? {
                                return Ok(false);
                            };
                            pair(work, &mut pairs, Pair::Expression(c, d))?;
                        }
                        _ => return Ok(false),
                    }
                }
            }
        }
        Ok(true)
    })();
    let n = pairs.len();
    let bytes = pairs.capacity() * crate::resource::charged::bytes::<Pair>();
    drop(pairs);
    let frames = work.budget.release_frames(n);
    let storage = work.budget.release(bytes as u64);
    let memo_storage = memo.retire(work.budget);
    let inline_storage = work.budget.release(96);
    frames?;
    storage?;
    memo_storage?;
    inline_storage?;
    result
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    Pair => 12,
    Key => 12,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::primitive_decode::Decoder;

    #[test]
    fn shared_obligations_do_not_authorize_a_different_sibling() {
        let mut budget = Budget::new();
        let mut decoder = Decoder::new(&mut budget).unwrap();
        let result = decoder.declaration_session(&mut budget, |w| {
            let append =
                |w: &mut Working<'_>, kind| w.expressions.append(kind, w.levels, w.names, w.budget);
            let mut a = append(w, ExprKind::Bound(0))?;
            let mut b = append(w, ExprKind::Bound(0))?;
            let other = append(w, ExprKind::Bound(1))?;
            for _ in 0..40 {
                a = append(w, ExprKind::App(a, a))?;
                b = append(w, ExprKind::App(b, b))?;
            }
            assert!(matches(w, a, b)?);
            let left = append(w, ExprKind::App(a, a))?;
            let right = append(w, ExprKind::App(b, other))?;
            assert!(!matches(w, left, right)?);
            assert!(matches(w, a, b)?);

            let m = append(w, ExprKind::MData(b"{}", a))?;
            let n = append(w, ExprKind::MData(b"{ }", b))?;
            let parent = append(w, ExprKind::App(m, a))?;
            assert!(!matches(w, parent, parent)?);
            assert!(nested_key(w, parent, parent)?);
            assert!(!nested_key(w, m, n)?);
            let anon = NameId::ANONYMOUS;
            let binder = crate::syntax::expressions::BinderInfo::Default;
            let l = append(w, ExprKind::Let(anon, b, m, a, false))?;
            let inner = append(w, ExprKind::Pi(anon, a, l, binder))?;
            let outer = append(w, ExprKind::Lambda(anon, inner, a, binder))?;
            assert!(!matches(w, outer, outer)?);
            assert!(nested_key(w, outer, outer)?);
            Ok(())
        });
        assert!(matches!(result, Ok(None)));
    }
}
