//! Completed graph facts relative to a checked application. The receiver
//! already needs the prefix to find its domain. Slot zero denotes that
//! prefix, followed by its operands, then results in dependency order.
//! A slot is meaningful only at this join, in its exact lexical scope.

use super::super::program::WORDS;
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Frontier {
    pub(super) prefix: ExprId,
    inputs: u32,
    end: usize,
    code: [Link; WORDS],
}

#[derive(Clone, Copy)]
enum Link {
    Input,
    Sort(LevelId),
    Const(NameId),
    Lit(ExprId),
    Small(u32, u32),
    App(usize, usize),
    Bind(usize, usize),
    Binder(bool, usize, ExprId, usize, bool),
    Type(usize, usize),
    Normal(usize, usize),
    Core(usize, usize),
}
crate::resource::charged::charged! { Frontier => 16 + 24 * WORDS }

const EMPTY: usize = usize::MAX;

// Only the publisher sees these private identities. The bounded walk can
// omit a result, but never publish part of it.
struct Capture {
    out: Frontier,
    ids: [Id; WORDS],
    left: usize,
}
impl Capture {
    fn emit(&mut self, op: Link, x: Id) -> R<usize> {
        let i = self.out.end;
        if i == WORDS {
            return no();
        }
        self.out.code[i] = op;
        self.ids[i] = x;
        self.out.end += 1;
        Ok(i)
    }
    fn value(&mut self, d: &mut Dag<'_, '_, '_, '_>, x: Id) -> R<usize> {
        if self.left == 0 {
            return no();
        }
        self.left -= 1;
        d.k.step()?;
        if let Some(i) = self.ids[..self.out.end].iter().position(|&old| old == x) {
            return Ok(i);
        }
        let op = match d.node(x) {
            Node::Sort(l) if (l.slot() as usize) < d.source_levels => Link::Sort(l),
            Node::Small(a, b) => Link::Small(a, b),
            Node::Lit(e) => Link::Lit(e),
            Node::Const(c, 0) => Link::Const(d.k.const_view(c)?.name),
            Node::App(h, args, _) if args.len as usize <= MAX_ARITY => {
                let mut f = self.value(d, h)?;
                for i in 0..args.len {
                    let arg = self.value(d, d.arg(args, i))?;
                    f = self.emit(Link::App(f, arg), NONE)?;
                }
                self.ids[f] = x;
                return Ok(f);
            }
            n @ (Node::Lam(t, s) | Node::Pi(t, s)) if s.li == NONE || s.li == 0 => {
                let domain = self.value(d, t)?;
                let Some(mask) = d.k.exprs.get(s.body, d.k.b)?.plain_binding_mask() else {
                    return no();
                };
                let mask = mask >> 1;
                let mut env = EMPTY;
                for i in (0..u32::BITS - mask.leading_zeros()).rev() {
                    let arg = if mask & (1 << i) == 0 {
                        EMPTY
                    } else {
                        let outer = d.slot(s.env, i)?;
                        self.value(d, outer)?
                    };
                    env = self.emit(Link::Bind(env, arg), NONE)?;
                }
                Link::Binder(
                    matches!(n, Node::Lam(..)),
                    domain,
                    s.body,
                    env,
                    s.li == NONE,
                )
            }
            _ => return no(),
        };
        self.emit(op, x)
    }
    fn fact(
        &mut self,
        d: &mut Dag<'_, '_, '_, '_>,
        i: usize,
        x: Id,
        op: fn(usize, usize) -> Link,
    ) -> R<()> {
        if x == NONE || self.ids[i] == x {
            return Ok(());
        }
        let mark = self.out.end;
        self.left = WORDS;
        match self.value(d, x).and_then(|j| self.emit(op(i, j), NONE)) {
            Ok(_) => (),
            Err(KErr::Unsupported) => self.out.end = mark,
            Err(e) => return Err(e),
        }
        Ok(())
    }
}

impl Frontier {
    pub(super) fn capture(
        d: &mut Dag<'_, '_, '_, '_>,
        locals: u32,
        prefix: ExprId,
    ) -> R<Option<Self>> {
        let f = d.eval(prefix, locals, NONE)?;
        let (_, args) = d.parts(f);
        if args.len as usize > MAX_ARITY {
            return Ok(None);
        }
        let end = 1 + args.len as usize;
        let mut c = Capture {
            out: Self {
                prefix,
                inputs: args.len,
                end,
                code: [Link::Input; WORDS],
            },
            ids: [NONE; WORDS],
            left: 0,
        };
        c.ids[0] = f;
        c.ids[1..end].copy_from_slice(d.slice(args));
        for i in 0..end {
            let x = c.ids[i];
            let info = d.info(x);
            c.fact(d, i, info.ty(), Link::Type)?;
            c.fact(d, i, info.normal(), Link::Normal)?;
            c.fact(d, i, info.core(x), Link::Core)?;
        }
        Ok((c.out.end > end).then_some(c.out))
    }

    pub(super) fn link(&self, d: &mut Dag<'_, '_, '_, '_>, f: Id) -> R<()> {
        let (_, args) = d.parts(f);
        if args.len != self.inputs {
            return Err(ResourceError::Invariant.into());
        }
        let base = 1 + args.len as usize;
        let mut ids = [NONE; WORDS];
        ids[0] = f;
        ids[1..base].copy_from_slice(d.slice(args));
        d.k.steps_by((self.end - base) as u64)?;
        for i in base..self.end {
            let bound = |j: usize| if j == EMPTY { 0 } else { ids[j] };
            ids[i] = match self.code[i] {
                Link::Input => return Err(ResourceError::Invariant.into()),
                Link::Sort(l) => d.mk(Node::Sort(l))?,
                Link::Lit(e) => d.mk(Node::Lit(e))?,
                Link::Small(a, b) => d.mk(Node::Small(a, b))?,
                Link::Const(name) => {
                    let ci = d.k.const_info(name)?;
                    d.mk(Node::Const(ci, 0))?
                }
                Link::App(h, a) => d.apps(ids[h], &[ids[a]])?,
                Link::Bind(e, a) => d.push(bound(e), bound(a))?,
                Link::Binder(lam, t, body, e, src) => {
                    d.binder(lam, ids[t], body, bound(e), if src { NONE } else { 0 })?
                }
                Link::Type(x, t) => {
                    d.info_mut(ids[x])?.verify(ids[t]);
                    continue;
                }
                Link::Normal(x, w) => {
                    d.info_mut(ids[x])?.whnf = ids[w];
                    continue;
                }
                Link::Core(x, v) => {
                    d.record_core(ids[x], ids[v]);
                    continue;
                }
            };
        }
        Ok(())
    }
}
