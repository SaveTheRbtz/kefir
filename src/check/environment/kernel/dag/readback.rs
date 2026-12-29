//! The inductive validator opens a telescope in generated syntax. Only when
//! reduction changes its head do we need to close graph values back to syntax.
//! Build in child order, then append after releasing the graph's source borrow.
use super::*;
use crate::syntax::expressions::BinderInfo;

#[derive(Clone, Copy)]
enum Row {
    Existing(ExprId),
    Free(u32),
    Bound(u32),
    Sort(LevelId),
    Constant(NameId, u32, u32),
    App(u32, u32),
    Binder(bool, u32, u32),
    Let(u32, u32, u32, bool),
    Projection(NameId, u32, u32),
    Natural(u32, u32),
}
crate::resource::charged::charged! { Row => 16 }

#[derive(Default)]
pub(crate) struct Readback {
    rows: Vec<Row>,
    levels: Vec<LevelId>,
    digits: Vec<u8>,
    bound: Vec<Id>,
    // A graph local can denote a different de Bruijn index under a
    // different prefix, including a sibling prefix of the same length.
    scope: u32,
    next_scope: u32,
    quoted: Map<(Id, u32), u32>,
    reserved: u64,
}
impl Readback {
    fn add(&mut self, d: &mut Dag<'_, '_, '_, '_>, row: Row) -> R<u32> {
        let index = u32::try_from(self.rows.len()).map_err(|_| ResourceError::Counter)?;
        room(d.k.b, &mut self.reserved, &mut self.rows, 1)?;
        self.rows.push(row);
        Ok(index)
    }
    fn natural(&mut self, b: &mut Budget, n: &NatLit) -> R<Row> {
        if !matches!(n, NatLit::Small(_) | NatLit::Big(_)) {
            return no();
        }
        let start = u32::try_from(self.digits.len()).map_err(|_| ResourceError::Counter)?;
        let digits = nat_digits(n)?;
        let bytes = digits.as_bytes();
        room(b, &mut self.reserved, &mut self.digits, bytes.len())?;
        self.digits.extend_from_slice(bytes);
        Ok(Row::Natural(
            start,
            u32::try_from(self.digits.len()).map_err(|_| ResourceError::Counter)?,
        ))
    }
    fn quote(&mut self, d: &mut Dag<'_, '_, '_, '_>, value: Id) -> R<u32> {
        d.k.step()?;
        let key = (value, self.scope);
        if let Some(&index) = self.quoted.get(&key) {
            return Ok(index);
        }
        d.k.enter()?;
        let depth = d.next_local;
        let result = self.node(d, value);
        d.next_local = depth;
        self.scope = key.1;
        d.k.leave();
        let index = result?;
        map_put(d.k.b, &mut self.reserved, &mut self.quoted, key, index)?;
        Ok(index)
    }
    fn node(&mut self, d: &mut Dag<'_, '_, '_, '_>, v: Id) -> R<u32> {
        let row = match d.node(v) {
            Node::Sort(l) => Row::Sort(l),
            Node::Var(i, _) if (Dag::FIRST_FREE..Dag::DEPTH_KEY).contains(&i) => {
                Row::Free(i - Dag::FIRST_FREE)
            }
            Node::Var(..) | Node::Inherited(..) => {
                d.k.steps_by(self.bound.len() as u64)?;
                let Some(i) = self.bound.iter().rev().position(|&x| x == v) else {
                    return no();
                };
                Row::Bound(i as u32)
            }
            Node::Const(c, li) => {
                let name = d.k.const_view(c)?.name;
                let at = u32::try_from(self.levels.len()).map_err(|_| ResourceError::Counter)?;
                let n = d.k.li_levels(li).len();
                room(d.k.b, &mut self.reserved, &mut self.levels, n)?;
                self.levels.extend_from_slice(d.k.li_levels(li));
                Row::Constant(
                    name,
                    at,
                    u32::try_from(self.levels.len()).map_err(|_| ResourceError::Counter)?,
                )
            }
            Node::App(f, xs, _) => {
                let mut f = self.quote(d, f)?;
                for i in 0..xs.len {
                    let x = self.quote(d, d.arg(xs, i))?;
                    f = self.add(d, Row::App(f, x))?;
                }
                return Ok(f);
            }
            Node::Lam(a, _) | Node::Pi(a, _) | Node::Let(a, ..) => {
                let dom = self.quote(d, a)?;
                let rhs = if let Node::Let(_, scope, nondep) = d.node(v) {
                    let value = d.slot(scope.env, 0)?;
                    Some((self.quote(d, value)?, nondep))
                } else {
                    None
                };
                let x = d.fresh(a)?;
                self.next_scope = self
                    .next_scope
                    .checked_add(1)
                    .ok_or(ResourceError::Counter)?;
                self.scope = self.next_scope;
                room(d.k.b, &mut self.reserved, &mut self.bound, 1)?;
                self.bound.push(x);
                let t = d.inst(v, x)?;
                let body = self.quote(d, t)?;
                self.bound.pop();
                if let Some((value, nondep)) = rhs {
                    Row::Let(dom, value, body, nondep)
                } else {
                    Row::Binder(matches!(d.node(v), Node::Pi(..)), dom, body)
                }
            }
            Node::Proj(c, i, x) => Row::Projection(d.k.const_view(c)?.name, i, self.quote(d, x)?),
            Node::Ascribed(_, x) => return self.quote(d, x),
            Node::Lit(e) => Row::Existing(e),
            Node::Small(a, b) => {
                self.natural(d.k.b, &NatLit::Small(u64::from(a) | (u64::from(b) << 32)))?
            }
            Node::Wide(i) => self.natural(d.k.b, nat_literal(&d.k.graph.nats, i))?,
            Node::Fun(..) => return no(),
        };
        self.add(d, row)
    }
    pub(super) fn expose(&mut self, d: &mut Dag<'_, '_, '_, '_>, e: ExprId) -> R<()> {
        self.quoted.clear();
        self.rows.clear();
        self.levels.clear();
        self.digits.clear();
        self.bound.clear();
        d.preserve_syntax = true;
        let v = d.eval(e, 0, NONE)?;
        let w = d.whnf(v)?;
        if v != w
            || matches!(
                d.k.exprs
                    .get(e, d.k.b)?
                    .kind(d.k.exprs, d.k.levels, d.k.b)?,
                ExprKind::MData(..)
            )
        {
            self.quote(d, w)?;
        }
        Ok(())
    }
    pub(crate) fn finish(
        mut self,
        checked: Result<(), Stop>,
        root: ExprId,
        work: &mut crate::decode::primitive_decode::ordinary_session::Working<'_>,
    ) -> Result<ExprId, Stop> {
        let result = checked.and_then(|_| {
            let mut result = root;
            for i in 0..self.rows.len() {
                let child = |j: u32| match self.rows[j as usize] {
                    Row::Existing(e) => e,
                    _ => unreachable!("child precedes parent"),
                };
                use ExprKind::*;
                let kind = match self.rows[i] {
                    Row::Existing(e) => {
                        result = e;
                        continue;
                    }
                    Row::Free(i) => Free(i),
                    Row::Bound(i) => Bound(i),
                    Row::Sort(l) => Sort(l),
                    Row::Constant(n, a, b) => Constant(n, &self.levels[a as usize..b as usize]),
                    Row::App(f, x) => App(child(f), child(x)),
                    Row::Projection(c, i, x) => Projection(c, i, child(x)),
                    Row::Let(a, x, b, nondep) => {
                        Let(NameId::ANONYMOUS, child(a), child(x), child(b), nondep)
                    }
                    Row::Binder(pi, a, b) => {
                        let make = if pi { Pi } else { Lambda };
                        make(NameId::ANONYMOUS, child(a), child(b), BinderInfo::Default)
                    }
                    Row::Natural(a, b) => Natural(&self.digits[a as usize..b as usize]),
                };
                result = work
                    .expressions
                    .append(kind, work.levels, work.names, work.budget)?;
                self.rows[i] = Row::Existing(result);
            }
            Ok(result)
        });
        let reserved = self.reserved;
        drop(self);
        work.budget.release(reserved)?;
        result
    }
}

#[test]
fn quote_preserves_sharing_without_reusing_a_bound_index_across_scopes() {
    with_empty(|d| {
        let mut out = Readback::default();
        let prop = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let a = d.fresh(prop).unwrap();
        let b = d.fresh(prop).unwrap();
        out.bound.push(a);
        let mut t = a;
        for _ in 0..32 {
            t = d.apps(b, &[t, t]).unwrap();
        }
        out.bound.push(b);
        out.quote(d, t).unwrap();
        assert_eq!(out.rows.len(), 2 + 2 * 32);
        let i = out.quote(d, a).unwrap();
        assert!(matches!(out.rows[i as usize], Row::Bound(1)));
        out.bound.reverse();
        out.scope += 1;
        let j = out.quote(d, a).unwrap();
        assert!(matches!(out.rows[j as usize], Row::Bound(0)));
        let reserved = out.reserved;
        drop(out);
        d.k.b.release(reserved).unwrap();
    })
}
