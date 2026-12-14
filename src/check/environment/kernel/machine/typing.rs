//! A judgment always returns the intrinsic type. A checked bound variable
//! also supplies its already available value. Other arguments keep their
//! exact source context until a consumer needs an operand ID.

use super::*;

#[derive(Clone, Copy)]
pub(super) enum Argument {
    Known(u32),
    Original(ExprId, u32),
}

impl Machine<'_, '_, '_, '_> {
    pub(super) fn judge(
        &mut self,
        expr: ExprId,
        env: u32,
        expected: Option<u32>,
    ) -> R<(u32, Argument)> {
        self.event(if expected.is_some() {
            Event::Check
        } else {
            Event::Infer
        });
        self.k.enter()?;
        let result = self.judge_inner(expr, env, expected);
        self.k.leave();
        result
    }

    fn judge_inner(&mut self, expr: ExprId, env: u32, expected: Option<u32>) -> R<(u32, Argument)> {
        let node = self.k.exprs.get(expr, self.k.b)?;
        if let Some(i) = node.bound_index() {
            let binding = self.k.env_at(env, i)?;
            let ty = binding.ty();
            // Only original typed environments can reach this judgment.
            // Substitutions inside a Pi have no such authority.
            if ty == NONE {
                return no();
            }
            self.require_type(ty, expected)?;
            return Ok((ty, Argument::Known(binding.val)));
        }
        let env = if node.loose_range() == 0 { 0 } else { env };
        let original = Argument::Original(expr, env);
        let key = (expr.slot(), self.k.inference_scope(node, env)?, 0);
        if let Some(&(ty, true)) = self.k.infer_cache.get(&key) {
            cache_event!(InferCache, lookup(true));
            self.require_type(ty, expected)?;
            return Ok((ty, original));
        }
        cache_event!(InferCache, lookup(false));
        self.k.b.observe(crate::resource::Event::Inferences, 1);
        let mut compare = expected;
        let ty = match node.kind(self.k.exprs, self.k.levels, self.k.b)? {
            ExprKind::App(f, a) => self.application(expr, node, env, f, a)?,
            ExprKind::Constant(name, levels) => {
                let (ci, li) = self.k.inference_instance(name, levels, 0, true)?;
                let Some(t) = self.k.const_view(ci)?.ty else {
                    return no();
                };
                if t.slot() as usize >= self.k.expression_end {
                    return no();
                }
                self.k.thunk(t, 0, li)?
            }
            ExprKind::Pi(_, dom, body, _) => {
                let u = self.formation_sort(dom, env)?;
                let dv = self.k.thunk(dom, env, 0)?;
                let x = self.k.open_local(dv)?;
                let cod = self.k.env_push(env, x, dv).and_then(|inner| {
                    let saved = self
                        .k
                        .enter_lexical(env, inner, dom, None, (expr, node), true);
                    let result = self.formation_sort(body, inner);
                    self.k.lexical.cursor = saved;
                    result
                });
                self.k.close_local();
                let level = self.k.imax(u, cod?)?;
                self.k.push(Val::Sort(level))?
            }
            ExprKind::Lambda(_, dom, body, _) => {
                self.formation_sort(dom, env)?;
                let dv = self.k.thunk(dom, env, 0)?;
                let function = if let Some(t) = compare.take() {
                    let f = self.function(t)?;
                    let domain = self.domain(f)?;
                    self.require_type(dv, Some(domain))?;
                    Some((f, domain))
                } else {
                    None
                };
                let x = self.k.open_local(dv)?;
                let result = (|| {
                    let cod = match function {
                        None => None,
                        Some((f, d)) => Some(self.apply(f, d, Argument::Known(x))?),
                    };
                    let inner = self.k.env_push(env, x, dv)?;
                    let saved = self
                        .k
                        .enter_lexical(env, inner, dom, None, (expr, node), true);
                    let result = self.judge(body, inner, cod);
                    self.k.lexical.cursor = saved;
                    result
                })();
                self.k.close_local();
                let (body_ty, _) = result?;
                // Only synthesis can choose this arrow. Its codomain is
                // the body's own checked type, never a supplied expectation.
                if expected.is_none() && !self.k.mentions(body_ty, x)? {
                    self.k.push(Val::Arrow {
                        dom: dv,
                        cod: body_ty,
                    })?
                } else {
                    self.k.push(Val::LamTy(Clo {
                        dom,
                        body,
                        env,
                        li: 0,
                    }))?
                }
            }
            ExprKind::Let(_, dom, rhs, body, _) => {
                self.formation_sort(dom, env)?;
                let tv = self.k.thunk(dom, env, 0)?;
                let (_, arg) = self.judge(rhs, env, Some(tv))?;
                let vv = self.argument(arg)?;
                self.k.mark_let(vv)?;
                let inner = self.k.env_push(env, vv, tv)?;
                let saved = self
                    .k
                    .enter_lexical(env, inner, dom, Some(rhs), (expr, node), true);
                let result = self.judge(body, inner, compare.take());
                self.k.lexical.cursor = saved;
                result?.0
            }
            ExprKind::Projection(name, index, subject) => {
                let ci = self.k.const_info(name)?;
                let (xt, arg) = self.judge(subject, env, None)?;
                let xv = self.argument(arg)?;
                self.k.proj_type(xv, xt, index, ci, true)?
            }
            ExprKind::Sort(l) => {
                // Original terms are checked at the identity substitution.
                let s = self.k.succ(l)?;
                self.k.push(Val::Sort(s))?
            }
            ExprKind::Natural(_) => self.k.nat_type()?,
            ExprKind::String(_) => self.k.str_type()?,
            // Frozen ordinary checks never have a checked free-local context.
            ExprKind::Free(_) | ExprKind::MData(..) | ExprKind::Bound(_) => return no(),
        };
        // Only a checked intrinsic type is published, never the expected
        // type supplied to an introduction rule.
        cache_map_put!(
            InferCache,
            self.k.b,
            &mut self.k.reserved,
            &mut self.k.infer_cache,
            key,
            (ty, true)
        )?;
        self.require_type(ty, compare)?;
        Ok((ty, original))
    }

    pub(super) fn formation_sort(&mut self, expr: ExprId, env: u32) -> R<LevelId> {
        let (ty, _) = self.judge(expr, env, None)?;
        self.k.sort_of(ty)
    }

    fn argument(&mut self, arg: Argument) -> R<u32> {
        match arg {
            Argument::Known(v) => Ok(v),
            Argument::Original(e, env) => self.k.thunk(e, env, 0),
        }
    }

    fn function(&mut self, ty: u32) -> R<Val> {
        let w = self.k.pi_like(ty)?;
        Ok(self.k.vals[w as usize])
    }

    fn domain(&mut self, f: Val) -> R<u32> {
        match f {
            Val::Pi(c) | Val::LamTy(c) => self.k.thunk(c.dom, c.env, c.li),
            Val::Arrow { dom, .. } => Ok(dom),
            _ => no(),
        }
    }

    fn bind_pi(&mut self, c: Clo, arg: Argument, row: Expression<'_>) -> R<u32> {
        if row.loose_range() == 0 {
            return Ok(0);
        }
        let v = match row.plain_binding_mask() {
            Some(mask) if mask & 1 == 0 => 0,
            _ => self.argument(arg)?,
        };
        self.event(Event::Bind);
        let before = self.k.envs.len();
        let id = self.k.env_push(c.env, v, NONE)?;
        if id as usize == before {
            self.event(Event::Materialize);
        }
        Ok(id)
    }

    // dom is this very function's domain, already used to check arg.
    fn apply(&mut self, f: Val, dom: u32, arg: Argument) -> R<u32> {
        self.event(Event::Apply);
        match f {
            Val::Pi(c) => {
                let row = self.k.exprs.get(c.body, self.k.b)?;
                let env = self.bind_pi(c, arg, row)?;
                self.k.thunk(c.body, env, c.li)
            }
            Val::Arrow { cod, .. } => Ok(cod),
            Val::LamTy(c) => {
                let v = self.argument(arg)?;
                let env = self.k.env_push(c.env, v, dom)?;
                self.event(Event::InferFallback);
                self.k.infer(c.body, env, c.li, false)
            }
            _ => no(),
        }
    }

    // A published judgment certifies well-typedness, not a result type.
    // Recover the intrinsic type in this graph. The enclosing judge still
    // compares it to its own expectation and caches only that actual type.
    fn application(
        &mut self,
        expr: ExprId,
        node: Expression<'_>,
        env: u32,
        f: ExprId,
        a: ExprId,
    ) -> R<u32> {
        if self.k.markers != 0 || node.has_free() || expr.slot() as usize >= self.k.expression_end {
            return self.infer_call(f, a, env);
        }
        let closed = node.loose_range() == 0;
        let params = if closed && !node.has_param() {
            &[][..]
        } else {
            self.k.params
        };
        let Some(rows) = self.k.source_judgments.as_deref() else {
            return self.infer_call(f, a, env);
        };
        let hit = if closed {
            rows.contains(expr.slot(), params)
        } else {
            let Some(frames) = self.k.lexical.active(env, self.k.binders.len()) else {
                return self.infer_call(f, a, env);
            };
            if node.loose_range() as usize > frames.len() {
                return self.infer_call(f, a, env);
            }
            let hit = rows.open.might_match(expr.slot())
                && rows.open.contains(expr.slot(), frames, params, self.k.b)?;
            cache_event!(OpenChecks, lookup(hit));
            hit
        };
        if hit {
            self.event(Event::InferFallback);
            return self.k.infer(expr, env, 0, false);
        }
        let start = self.k.steps;
        let own = self.infer_call(f, a, env)?;
        let work = self.k.steps - start;
        if let Some(rows) = self.k.source_judgments.as_deref_mut() {
            if closed && work >= source_judgments::MIN_WORK {
                rows.stage(expr.slot(), params, self.k.b)?;
            } else if !closed
                && work >= source_judgments::OPEN_MIN_WORK
                && let Some(frames) = self.k.lexical.active(env, self.k.binders.len())
            {
                rows.open.stage(expr.slot(), frames, params, self.k.b)?;
            }
        }
        Ok(own)
    }

    // A syntactic Pi between consecutive arguments stays in this loop
    // only. Every escaping result is a native graph ID.
    fn infer_call(&mut self, mut head: ExprId, arg: ExprId, env: u32) -> R<u32> {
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
        let mut pending = None;
        for i in (0..len).rev() {
            let f = match pending.take() {
                Some(c) => Val::Pi(c),
                None => self.function(ty)?,
            };
            let dom = self.domain(f)?;
            let (_, arg) = self.judge(args[i], env, Some(dom))?;
            if i != 0
                && let Val::Pi(c) = f
            {
                self.event(Event::Apply);
                let row = self.k.exprs.get(c.body, self.k.b)?;
                let inner = self.bind_pi(c, arg, row)?;
                if let Some((dom, body)) = row.pi_operands(self.k.exprs, self.k.b)? {
                    pending = Some(Clo {
                        dom,
                        body,
                        env: inner,
                        li: c.li,
                    });
                } else {
                    ty = self.k.thunk(c.body, inner, c.li)?;
                }
            } else {
                ty = self.apply(f, dom, arg)?;
            }
        }
        Ok(ty)
    }
}
