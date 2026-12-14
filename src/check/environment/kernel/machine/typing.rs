//! Bidirectional checking of the current declaration's original syntax.
//! Only substitution inside a type can use a virtual environment.

use super::*;

impl Machine<'_, '_, '_, '_> {
    pub(super) fn infer(&mut self, expr: ExprId, env: u32) -> R<Term> {
        self.judge(expr, env, None)
    }

    pub(super) fn check(&mut self, expr: ExprId, env: u32, ty: Term) -> R<()> {
        self.judge(expr, env, Some(ty)).map(|_| ())
    }

    // Return the intrinsic type even in checking mode. In particular a DAG
    // of lets may use a checked RHS again as its body under a different
    // expectation. Cache the actual result, never the caller's expectation.
    fn judge(&mut self, expr: ExprId, env: u32, expected: Option<Term>) -> R<Term> {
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

    fn judge_inner(&mut self, expr: ExprId, env: u32, expected: Option<Term>) -> R<Term> {
        let node = self.k.exprs.get(expr, self.k.b)?;
        if let Some(i) = node.bound_index() {
            let actual = self.bound_type(env, i)?;
            return self.require_type(actual, expected);
        }
        let env = if node.loose_range() == 0 { 0 } else { env };
        if let Some(ty) = self.lookup(expr, env) {
            return self.require_type(ty, expected);
        }
        let ty = match node.kind(self.k.exprs, self.k.levels, self.k.b)? {
            ExprKind::Constant(name, arguments) => {
                let (ci, li) = self.k.inference_instance(name, arguments, 0, true)?;
                let Some(ty) = self.k.const_view(ci)?.ty else {
                    return no();
                };
                if ty.slot() as usize >= self.k.expression_end {
                    return no();
                }
                Term::Source(ty, Env::Native(0), li)
            }
            ExprKind::App(f, a) => self.infer_call(f, a, env)?,
            ExprKind::Pi(_, dom, body, _) => {
                let u = self.formation_sort(dom, env)?;
                let dv = self.k.eval(dom, env, 0)?;
                let x = self.k.open_local(dv)?;
                let cod = self
                    .k
                    .env_push(env, x, dv)
                    .and_then(|inner| self.formation_sort(body, inner));
                self.k.close_local();
                let level = self.k.imax(u, cod?)?;
                Term::Value(self.k.push(Val::Sort(level))?)
            }
            ExprKind::Let(_, dom, rhs, body, _) => {
                let inner = self.let_scope(dom, rhs, env)?;
                let own = self.judge(body, inner, expected)?;
                self.remember(expr, env, own)?;
                return Ok(own);
            }
            ExprKind::Lambda(_, dom, body, _) if expected.is_some() => {
                let ty = expected.ok_or(ResourceError::Invariant)?;
                let f = self.function(ty)?;
                self.formation_sort(dom, env)?;
                let dv = self.k.eval(dom, env, 0)?;
                let expected = self.domain(f)?;
                self.require_type(Term::Value(dv), Some(expected))?;
                let x = self.k.open_local(dv)?;
                let result = (|| {
                    let cod = self.apply(f, Term::Value(x))?;
                    let inner = self.k.env_push(env, x, dv)?;
                    self.check(body, inner, cod)
                })();
                self.k.close_local();
                result?;
                // The checked body licenses its intrinsic type under this
                // binder. The caller's expected type is never a cache value.
                let own = self.k.push(Val::LamTy(Clo {
                    dom,
                    body,
                    env,
                    li: 0,
                }))?;
                let ty = Term::Value(own);
                self.remember(expr, env, ty)?;
                return Ok(ty);
            }
            ExprKind::Lambda(..) | ExprKind::Projection(..) | ExprKind::MData(..) => {
                self.event(Event::InferFallback);
                Term::Value(self.k.infer(expr, env, 0, true)?)
            }
            // Native leaf rules check sorts, literals and
            // free-variable scope. Their graph already caches these results.
            _ => {
                let actual = Term::Value(self.k.infer(expr, env, 0, true)?);
                return self.require_type(actual, expected);
            }
        };
        self.remember(expr, env, ty)?;
        self.require_type(ty, expected)
    }

    // Peel one inline batch to bound stack use on left-associated calls.
    // Each step consumes just one dependent binder in source order.
    fn infer_call(&mut self, mut head: ExprId, arg: ExprId, env: u32) -> R<Term> {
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
        let mut ty = self.infer(head, env)?;
        for &arg in args[..len].iter().rev() {
            let f = self.function(ty)?;
            let dom = self.domain(f)?;
            // Even a constant codomain can discard an ill-typed argument.
            self.check(arg, env, dom)?;
            ty = self.apply(f, Term::source(arg, env))?;
        }
        Ok(ty)
    }

    fn formation_sort(&mut self, expr: ExprId, env: u32) -> R<LevelId> {
        let ty = self.infer(expr, env)?;
        let value = self.eval(ty)?;
        self.k.sort_of(value)
    }

    fn let_scope(&mut self, dom: ExprId, rhs: ExprId, env: u32) -> R<u32> {
        self.formation_sort(dom, env)?;
        let ty = self.k.eval(dom, env, 0)?;
        self.check(rhs, env, Term::Value(ty))?;
        let v = self.k.thunk(rhs, env, 0)?;
        self.k.mark_let(v)?;
        self.k.env_push(env, v, ty)
    }

    fn bound_type(&mut self, env: u32, index: u32) -> R<Term> {
        let binding = self.k.env_at(env, index)?;
        if binding.ty() != NONE {
            return Ok(Term::Value(binding.ty()));
        }
        self.k
            .infer_value(binding.val)?
            .map(Term::Value)
            .map_or_else(no, Ok)
    }

    fn require_type(&mut self, actual: Term, expected: Option<Term>) -> R<Term> {
        if let Some(ty) = expected
            && actual != ty
            && !self.equal(actual, ty)?
        {
            return no();
        }
        Ok(actual)
    }
}
