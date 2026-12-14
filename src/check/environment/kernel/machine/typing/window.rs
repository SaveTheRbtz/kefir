//! One batch of arguments in source order. A Pi telescope and a beta
//! redex use the same environment. A variable selects a register. A
//! constructor with a compound operand can publish a prefix to the graph.
//! Only fully checked arguments enter the typing version of this buffer.

use super::*;

struct Window {
    base: u32,
    li: u32,
    values: [u32; SMALL_SPINE],
    len: usize,
    exported: usize,
    env: u32,
}

impl Window {
    fn new(base: u32, li: u32) -> Self {
        Self {
            base,
            li,
            values: [0; SMALL_SPINE],
            len: 0,
            exported: 0,
            env: base,
        }
    }

    fn push(&mut self, value: u32) {
        self.values[self.len] = value;
        self.len += 1;
    }

    fn export(&mut self, k: &mut Kernel<'_, '_, '_>) -> R<u32> {
        while self.exported < self.len {
            self.env = k.env_push(self.env, self.values[self.exported], NONE)?;
            self.exported += 1;
            #[cfg(feature = "closure-machine-stats")]
            stats::record(Event::Materialize);
        }
        Ok(self.env)
    }

    #[inline]
    fn get(&self, k: &mut Kernel<'_, '_, '_>, i: u32) -> R<u32> {
        if i < self.len as u32 {
            k.step()?;
            Ok(self.values[self.len - 1 - i as usize])
        } else {
            Ok(k.env_at(self.base, i - self.len as u32)?.val)
        }
    }

    // Only enter applications composed of simple references. Never
    // force a delayed head speculatively. Each value inserted into a
    // neutral spine is an existing graph handle.
    fn neutral<'w>(&self, k: &mut Kernel<'_, 'w, '_>, mut row: Expression<'w>) -> R<Option<u32>> {
        let mut args = [0; SMALL_SPINE];
        let mut start = SMALL_SPINE;
        let h = loop {
            let Some((f, a)) = row.application_operands(k.b) else {
                return Ok(None);
            };
            k.step()?;
            let Some(i) = k.exprs.get(a, k.b)?.bound_index() else {
                return Ok(None);
            };
            start -= 1;
            args[start] = self.get(k, i)?;
            row = k.exprs.get(f, k.b)?;
            if let Some(index) = row.bound_index() {
                break self.get(k, index)?;
            }
            if row.leaf_lookups().is_some() {
                break k.eval_node(f, 0, self.li, row)?;
            }
            if start == 0 {
                return Ok(None);
            }
        };
        if matches!(k.vals[h as usize], Val::Local { .. } | Val::Const { .. }) {
            return k.apply_many(h, &args[start..]).map(Some);
        }
        Ok(None)
    }

    fn read<'w>(&mut self, k: &mut Kernel<'_, 'w, '_>, e: ExprId, row: Expression<'w>) -> R<u32> {
        if let Some(i) = row.bound_index() {
            return self.get(k, i);
        }
        if row.loose_range() == 0 {
            return k.eval_node(e, 0, self.li, row);
        }
        if self.len > self.exported
            && row.is_application()
            && let Some(v) = self.neutral(k, row)?
        {
            return Ok(v);
        }
        let env = self.export(k)?;
        k.eval_node(e, env, self.li, row)
    }
}

impl Machine<'_, '_, '_, '_> {
    // The Pi domain determines a fresh obligation. Checking it and
    // applying the binder share the same register file.
    pub(super) fn infer_call(&mut self, mut head: ExprId, arg: ExprId, env: u32) -> R<u32> {
        let mut args = [arg; SMALL_SPINE];
        let mut len = 1;
        while len < args.len() {
            let row = self.k.exprs.get(head, self.k.b)?;
            if env != 0 && row.loose_range() == 0 {
                break;
            }
            let Some((f, a)) = row.application_operands(self.k.b) else {
                break;
            };
            self.k.step()?;
            args[len] = a;
            len += 1;
            head = f;
        }
        let (mut ty, _) = self.judge(head, env, None)?;
        while len > 0 {
            let function = self.function(ty)?;
            if let Val::Pi(c) = function {
                let mut reg = Window::new(c.env, c.li);
                let mut d = c.dom;
                let mut b = c.body;
                loop {
                    len -= 1;
                    let domain = self.k.exprs.get(d, self.k.b)?;
                    let dom = reg.read(self.k, d, domain)?;
                    let (_, checked) = self.judge(args[len], env, Some(dom))?;
                    self.event(Event::Apply);
                    let row = self.k.exprs.get(b, self.k.b)?;
                    let v = match row.plain_binding_mask() {
                        Some(m) if m & 1 == 0 => 0,
                        _ => self.argument(checked)?,
                    };
                    self.event(Event::Bind);
                    reg.push(v);
                    if len > 0
                        && let Some((nd, nb)) = row.pi_operands(self.k.exprs, self.k.b)?
                    {
                        (d, b) = (nd, nb);
                    } else {
                        ty = reg.read(self.k, b, row)?;
                        break;
                    }
                }
            } else {
                len -= 1;
                let dom = self.domain(function)?;
                let (_, a) = self.judge(args[len], env, Some(dom))?;
                ty = self.apply(function, dom, a)?;
            }
        }
        Ok(ty)
    }
}

impl Kernel<'_, '_, '_> {
    // The ordinary source evaluator has already decoded a full short
    // spine and its head. Lambda arguments are suspended at the call
    // site. Discarded slots consume a position without a thunk. The
    // same routine is used by conversion and reduction.
    pub(in super::super::super) fn execute_call(
        &mut self,
        mut f: u32,
        mut args: &mut [u32],
        env: u32,
        li: u32,
    ) -> R<u32> {
        while !args.is_empty() {
            let Val::Lam(c) = self.vals[f as usize] else {
                for slot in &mut *args {
                    *slot = self.thunk(ExprId::from_stored_original(*slot), env, li)?;
                }
                return self.apply_many(f, args);
            };
            let mut reg = Window::new(c.env, c.li);
            let mut b = c.body;
            let mut next = args[0];
            args = &mut args[1..];
            loop {
                self.application_span(1)?;
                let row = self.exprs.get(b, self.b)?;
                let v = match row.plain_binding_mask() {
                    Some(m) if m & 1 == 0 => 0,
                    _ => self.thunk(ExprId::from_stored_original(next), env, li)?,
                };
                #[cfg(feature = "closure-machine-stats")]
                stats::record(Event::Bind);
                reg.push(v);
                if !args.is_empty()
                    && let Some((_, body)) = row.lambda_operands(self.exprs, self.b)?
                {
                    next = args[0];
                    args = &mut args[1..];
                    b = body;
                } else {
                    let res = reg.read(self, b, row)?;
                    f = self.force(res)?;
                    break;
                }
            }
        }
        Ok(f)
    }

    /// A committed definition with a syntactic lambda prefix. Read the
    /// already checked spine directly as the body's environment, without
    /// allocating a lambda closure or visiting the prefix again.
    pub(in super::super::super) fn execute_definition(
        &mut self,
        body: ExprId,
        li: u32,
        arity: usize,
        args: &[u32],
    ) -> R<u32> {
        self.application_span(args.len() as u64 + 1)?;
        #[cfg(feature = "closure-machine-stats")]
        {
            stats::record(Event::Definition);
            for _ in 0..arity {
                stats::record(Event::Bind);
            }
        }
        let mut reg = Window::new(0, li);
        reg.values[..arity].copy_from_slice(&args[..arity]);
        reg.len = arity;
        let node = self.exprs.get(body, self.b)?;
        let answer = reg.read(self, body, node)?;
        if arity == args.len() {
            self.force(answer)
        } else {
            self.apply_admitted(answer, &args[arity..])
        }
    }
}
