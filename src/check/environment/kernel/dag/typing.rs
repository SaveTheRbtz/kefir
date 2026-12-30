//! Bidirectional checking of immutable applications. A node's intrinsic type
//! can be discovered in two ways. Only a completed derivation of the original
//! term can fill `ty`. Conversion may synthesize a type under an independent
//! typing premise, but can fill only `known`.

use super::program::{CALL, Signature};
use super::*;
use std::sync::Mutex;

// One join owns the mandatory checks in one lexical environment. An entry
// assigns work. Only the enclosing join can establish that it succeeded.
struct Frontier<'a> {
    path: &'a Spine<'a>,
    claims: Option<&'a Mutex<Claims>>,
}

struct Claims {
    budget: Budget,
    bytes: u64,
    goals: Map<Goal, ()>,
}

impl Claims {
    // The checked prefix and argument position name a domain even on a
    // thief whose local IDs are unrelated. A claim never proves a type.
    fn claim(&mut self, goal: Goal) -> R<bool> {
        let n = self.goals.len();
        map_put(&mut self.budget, &mut self.bytes, &mut self.goals, goal, ())?;
        cache_event!(DagGoalReuse, lookup(self.goals.len() == n));
        Ok(self.goals.len() != n)
    }
}

// Only source identities cross a join. An unstolen premise also has a
// resolved domain in the caller's graph.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Goal {
    term: ExprId,
    prefix: ExprId,
    second: bool,
}
crate::resource::charged::charged! { (Goal, ()) => 12 }

// A dependent second domain stays unresolved until the first argument
// has been checked. Such pairs can never reach a join.
struct Pair {
    args: [(Goal, Id); 2],
    tail: Scope,
    needs_first: bool,
    needs_second: bool,
}

// A link for each live join, borrowing only the path of checked binders.
// Descending an application does not change its lexical environment.
struct Spine<'a> {
    parent: Option<&'a Spine<'a>>,
    start: ExprId,
    end: ExprId,
}

impl Dag<'_, '_, '_, '_> {
    // The parent checked the prefix. Only the second domain needs to
    // ignore the first argument. Never substitute a dummy in the result.
    fn domain(&mut self, goal: Goal, locals: u32) -> R<Id> {
        let f = self.eval(goal.prefix, locals, NONE)?;
        let ty = self.known(f)?;
        let Node::Pi(left, s) = self.node(ty) else {
            return no();
        };
        if !goal.second {
            return Ok(left);
        }
        let exprs = self.k.exprs;
        let Some((body, _)) = exprs.get(s.body, self.k.b)?.pi_operands(exprs, self.k.b)? else {
            return no();
        };
        self.independent_domain(left, s, body)?
            .ok_or(KErr::Unsupported)
    }

    fn independent_domain(&mut self, left: Id, tail: Scope, body: ExprId) -> R<Option<Id>> {
        let row = self.k.exprs.get(body, self.k.b)?;
        if !row.ignores_innermost_binder() {
            return Ok(None);
        }
        self.open_body(Scope { body, ..tail }, row, left).map(Some)
    }

    // The parent checked both the annotation and the value of each let.
    // A thief can demand their type and reduction independently.
    fn reopen(&mut self, path: &Spine<'_>) -> R<u32> {
        let mut root = path.start;
        let mut env = match path.parent {
            Some(p) => {
                self.k.enter()?;
                let result = self.reopen(p);
                self.k.leave();
                result?
            }
            None => 0,
        };
        let exprs = self.k.exprs;
        while root != path.end {
            self.k.step()?;
            match exprs
                .get(root, self.k.b)?
                .kind(exprs, self.k.levels, self.k.b)?
            {
                ExprKind::Lambda(_, d, body, _) => {
                    let x = self.mk(Node::Inherited(d, env))?;
                    env = self.push(env, x)?;
                    root = body;
                }
                ExprKind::Let(_, d, v, body, _) => {
                    let x = self.mk(Node::InheritedLet(
                        d,
                        Scope {
                            body: v,
                            env,
                            li: NONE,
                        },
                    ))?;
                    env = self.push(env, x)?;
                    root = body;
                }
                ExprKind::App(_, continuation) => root = continuation,
                _ => return Err(ResourceError::Invariant.into()),
            }
        }
        Ok(env)
    }

    // Check raw graph identity under binders. A conversion shortcut could
    // erase an invalid argument, so every supplied argument must agree.
    fn identical(
        &mut self,
        a: Id,
        b: Id,
        seen: &mut Map<(Id, Id), ()>,
        bytes: &mut u64,
    ) -> R<bool> {
        if a == b || seen.contains_key(&(a, b)) {
            return Ok(true);
        }
        self.k.enter()?;
        let mark = self.next_local;
        let result = (|| match (self.node(a), self.node(b)) {
            (Node::App(f, x), Node::App(g, y)) if f == g && x.len == y.len => {
                self.k.steps_by(u64::from(x.len))?;
                for i in 0..x.len {
                    if !self.identical(self.arg(x, i), self.arg(y, i), seen, bytes)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            (Node::Lam(d, s), Node::Lam(e, t)) | (Node::Pi(d, s), Node::Pi(e, t))
                if s.li == NONE && t.li == NONE =>
            {
                if !self.identical(d, e, seen, bytes)? {
                    return Ok(false);
                }
                let x = self.fresh(d)?;
                let a = self.body(s, x)?;
                let b = self.body(t, x)?;
                self.identical(a, b, seen, bytes)
            }
            (Node::Proj(c, i, x), Node::Proj(d, j, y)) if c == d && i == j => {
                self.identical(x, y, seen, bytes)
            }
            _ => Ok(false),
        })();
        self.next_local = mark;
        self.k.leave();
        if result? {
            map_put(self.k.b, bytes, seen, (a, b), ())?;
        }
        result
    }

    pub(super) fn same_value(&mut self, a: Id, b: Id) -> R<bool> {
        let mut bytes = 0;
        let result = self.identical(a, b, &mut Map::default(), &mut bytes);
        self.k.b.release(bytes)?;
        result
    }

    // For a constructor targeting I p₁ … pₙ, the expected type already
    // supplies checked arguments. Compare formed domains, then require raw
    // identity of the arguments. Only the field checks remain independent.
    fn shared_parameters(&mut self, f: Id, expected: Id) -> R<Option<Id>> {
        let (head, args) = self.parts(f);
        let Node::Const(c, _) = self.node(head) else {
            return Ok(None);
        };
        let Some((family, _)) = self.k.const_view(c)?.ctor() else {
            return Ok(None);
        };
        let out = self.core(expected)?;
        let (ind, params) = self.parts(out);
        let Node::Const(i, _) = self.node(ind) else {
            return Ok(None);
        };
        let info = self.k.const_view(i)?;
        if family != info.canon
            || args.len != params.len
            || info.ind().is_none_or(|m| m.nparams != args.len)
        {
            return Ok(None);
        }
        self.k.steps_by(u64::from(args.len))?;
        let mut ty = self.infer(head)?;
        let mut source = self.infer(ind)?;
        for n in 0..args.len {
            let (Node::Pi(d, s), Node::Pi(e, t)) = (self.node(ty), self.node(source)) else {
                return Ok(None);
            };
            if d != e && !self.equal(d, e, Compared::Types)? {
                return Ok(None);
            }
            let a = self.arg(args, n);
            let b = self.arg(params, n);
            if !self.same_value(a, b)? {
                return Ok(None);
            }
            ty = self.body(s, a)?;
            source = self.body(t, b)?;
        }
        Ok(Some(ty))
    }

    // The prefix of f a b can itself end in two independent premises.
    // Use the same domain check and join. Only after both succeed may
    // their values instantiate the rest of the dependent signature.
    fn infer_prefix(
        &mut self,
        f: Id,
        root: ExprId,
        env: u32,
        path: &Spine<'_>,
        fork: Fork<'_>,
    ) -> R<Option<Id>> {
        let (_, args) = self.parts(f);
        if args.len < 2 {
            return Ok(None);
        }
        // Original applications retain their ordered operands even if
        // a substituted head contributed more arguments on the left.
        let x = self.arg(args, args.len - 2);
        let y = self.arg(args, args.len - 1);
        if !self.k.exprs.get(root, self.k.b)?.may_branch()
            || [x, y]
                .into_iter()
                .any(|arg| self.info(arg).inferred <= CHECKED_LAMBDA)
        {
            return Ok(None);
        }
        let Some(pair) = self.pair(root, env, NONE, None)? else {
            return Ok(None);
        };
        let [(_, left), (_, right)] = pair.args;
        if right == NONE {
            return Ok(None);
        }
        self.check_pair(pair.args, env, path, fork, None)?;
        let (_, t) = self.advance_pi(pair.tail, x)?;
        let result = self.body(t, y)?;
        // Both premises succeeded. Record only identities from this graph.
        self.info_mut(x).remember_check(left);
        self.info_mut(y).remember_check(right);
        Ok(Some(result))
    }

    fn pair(
        &mut self,
        root: ExprId,
        locals: u32,
        expected: Id,
        context: Option<(&Spine<'_>, Fork<'_>)>,
    ) -> R<Option<Pair>> {
        let exprs = self.k.exprs;
        let Some((fun, b)) = exprs.get(root, self.k.b)?.application_operands(self.k.b) else {
            return Ok(None);
        };
        let Some((prefix, a)) = exprs.get(fun, self.k.b)?.application_operands(self.k.b) else {
            return Ok(None);
        };
        let f = self.eval(prefix, locals, NONE)?;
        let cached = self.info(f).ty();
        let ty = if cached != NONE {
            cached
        } else if expected != NONE
            && self.k.steps >= REUSE_WORK
            && let Some(ty) = self.shared_parameters(f, expected)?
        {
            self.info_mut(f).verify(ty);
            ty
        } else if let Some((path, fork)) = context
            && prefix.slot() >= fork.first
            && let Some(ty) = self.infer_prefix(f, prefix, locals, path, fork)?
        {
            self.info_mut(f).verify(ty);
            ty
        } else {
            self.infer(f)?
        };
        let Node::Pi(left, tail) = self.node(ty) else {
            return Ok(None);
        };
        let row = exprs.get(tail.body, self.k.b)?;
        let Some((domain, result)) = row.pi_operands(exprs, self.k.b)? else {
            return Ok(None);
        };
        let right = self.independent_domain(left, tail, domain)?.unwrap_or(NONE);
        // Identical domains in this graph can use the same portable goal.
        let goal = |term, second| Goal {
            term,
            prefix,
            second,
        };
        Ok(Some(Pair {
            args: [(goal(a, false), left), (goal(b, left != right), right)],
            tail,
            needs_first: !row.ignores_innermost_binder(),
            needs_second: !exprs.get(result, self.k.b)?.ignores_innermost_binder(),
        }))
    }

    fn check_pair(
        &mut self,
        mut pair: [(Goal, Id); 2],
        locals: u32,
        path: &Spine<'_>,
        fork: Fork<'_>,
        shared: Option<&Mutex<Claims>>,
    ) -> R<()> {
        let [(a, _), (b, right)] = pair;
        if right == NONE {
            return no();
        }
        if b.term < a.term {
            pair.swap(0, 1);
        }
        let mut values = [NONE; 2];
        let mut pending = [false; 2];
        let mut nested = false;
        for (i, (g, ty)) in pair.into_iter().enumerate() {
            if i == 1 && pair[0] == pair[1] {
                cache_event!(DagGoalReuse, lookup(true));
                continue;
            }
            let row = self.k.exprs.get(g.term, self.k.b)?;
            if !row.is_composite() {
                let term = self.source_term(g.term, locals, ty)?;
                self.check_term(term, ty)?;
                continue;
            }
            let (done, value) = self.cached_premise(row, locals, ty)?;
            if done {
                cache_event!(DagGoalReuse, lookup(true));
                continue;
            }
            values[i] = value;
            pending[i] = true;
            nested |= row.may_branch();
        }

        // Only two unfinished branches with further splits can rediscover
        // work across graphs. Keep their claims until the outer join.
        let owned = (shared.is_none() && nested && pending == [true; 2]).then(|| {
            Mutex::new(Claims {
                budget: fork.pool.child(),
                bytes: 0,
                goals: Map::default(),
            })
        });
        let frontier = Frontier {
            path,
            claims: shared.or(owned.as_ref()),
        };
        let result = (|| {
            if let Some(claims) = frontier.claims {
                let mut guard = claims.lock().map_err(|_| ResourceError::Invariant)?;
                for (needed, (g, _)) in pending.iter_mut().zip(pair) {
                    *needed = *needed && guard.claim(g)?;
                }
            }
            match pending {
                [false, false] => Ok(()),
                [true, false] => self.verify(pair[0], locals, &frontier, fork),
                [false, true] => self.verify(pair[1], locals, &frontier, fork),
                [true, true] => self.discharge(pair, locals, &frontier, fork),
            }
        })();
        if let Some(claims) = owned {
            let mut c = claims.into_inner().map_err(|_| ResourceError::Invariant)?;
            drop(c.goals);
            c.budget.release(c.bytes)?;
            self.k.b.merge(c.budget).ok_or(ResourceError::Invariant)?;
        }
        result?;
        if shared.is_none() {
            for ((_, ty), v) in pair.into_iter().zip(values) {
                if v != NONE {
                    self.info_mut(v).remember_check(ty);
                }
            }
        }
        Ok(())
    }

    fn verify(
        &mut self,
        (goal, ty): (Goal, Id),
        locals: u32,
        frontier: &Frontier<'_>,
        fork: Fork<'_>,
    ) -> R<()> {
        let mark = self.next_local;
        let result = self.check_application(Some(frontier), goal.term, goal.term, locals, ty, fork);
        self.next_local = mark;
        result
    }

    fn discharge(
        &mut self,
        [older @ (goal, _), newer]: [(Goal, Id); 2],
        locals: u32,
        frontier: &Frontier<'_>,
        fork: Fork<'_>,
    ) -> R<()> {
        let Fork { source, scope, .. } = fork;
        // Across binders and dependent joins the claims no longer apply.
        // Only the older sibling splits again in overlapping source.
        let newer_fork = Fork {
            first: fork.first.max(goal.term.slot() + 1),
            ..fork
        };
        if rayon_core::current_thread_has_pending_tasks() == Some(true) {
            self.verify(older, locals, frontier, fork)?;
            return self.verify(newer, locals, frontier, newer_fork);
        }
        // Keep expanding the newer application here. A stolen older
        // premise can retire its graph as soon as it finishes.
        let env = self.k.env;
        let names = self.k.names;
        let exprs = self.k.exprs;
        let universe = self.k.levels.original_scope();
        let types = self.k.quot_types;
        let mut child = None;
        let mut wants_quot = false;
        let check_older = || {
            #[cfg(feature = "cache-stats")]
            let _flush = crate::cache_stats::Worker;
            if env.stage.is_some() || env.entries.len() != env.len() {
                return Err(ResourceError::Invariant.into());
            }
            let anchor = 0u8;
            let stack = StackRange::at(&anchor);
            let mut levels = if types.is_some() {
                source.schema_view(scope.level_end)?
            } else {
                let mut levels = Levels::worker();
                levels.advance_original(scope.level_end, source, universe)?;
                levels
            };
            let child = child.insert(fork.pool.child());
            let mut k = Kernel::new_in(env, names, exprs, &mut levels, child, scope, stack);
            k.quot_types = types;
            k.levels.start_graph()?;
            let result = k.init().and_then(|()| {
                let mut d = Dag::new(&mut k);
                let attempt = d.reopen(frontier.path).and_then(|e| {
                    let ty = d.domain(goal, e)?;
                    d.verify((goal, ty), e, frontier, fork)
                });
                if d.finish(attempt, 0)? { Ok(()) } else { no() }
            });
            cache_event!(DagBranchSteps, score(true, k.steps));
            let operation = match result {
                Err(KErr::Resource(e)) => Err(e),
                _ => Ok(()),
            };
            wants_quot = k.graph.wants_quot;
            select_cleanup([operation, k.retire(), levels.end_graph(child)])?;
            result
        };
        // Only a thief needs a private graph. An unstolen premise
        // still has its resolved domain in this graph.
        let (first, stolen) = crate::run::parallelism::join(
            || self.verify(newer, locals, frontier, newer_fork),
            |stolen| stolen.then(check_older),
        );
        if let Some(child) = child {
            self.k.graph.wants_quot |= wants_quot;
            self.k.b.merge(child).ok_or(ResourceError::Invariant)?;
        }
        cache_event!(DagStolen, lookup(stolen.is_some()));
        let second = stolen.unwrap_or_else(|| {
            first?;
            #[cfg(feature = "cache-stats")]
            let start = self.k.steps;
            let result = self.verify(older, locals, frontier, fork);
            cache_event!(DagBranchSteps, score(false, self.k.steps - start));
            result
        });
        cache_event!(DagFork, lookup(first.is_ok() && second.is_ok()));
        if let Err(KErr::Resource(e)) = second {
            return Err(e.into());
        }
        first?;
        second
    }

    fn check_application(
        &mut self,
        frontier: Option<&Frontier<'_>>,
        start: ExprId,
        end: ExprId,
        env: u32,
        expected: Id,
        fork: Fork<'_>,
    ) -> R<()> {
        self.k.enter()?;
        // An application-only descent introduces no bindings to reopen.
        let parent = frontier.and_then(|f| {
            let p = f.path;
            if p.start == p.end { p.parent } else { Some(p) }
        });
        let mut path = Spine { parent, start, end };
        let result = self.check_spine(&mut path, env, expected, fork, frontier);
        self.k.leave();
        result
    }

    // Follow the demanded continuation through checked lets, lambdas and
    // eliminators. A local scrutinee is cheap. Check it here and keep
    // looking for independent work in the continuation.
    fn check_spine(
        &mut self,
        path: &mut Spine<'_>,
        mut env: u32,
        mut expected: Id,
        fork: Fork<'_>,
        frontier: Option<&Frontier<'_>>,
    ) -> R<()> {
        let exprs = self.k.exprs;
        let mut root = path.end;
        self.k.planned = true;
        loop {
            self.k.step()?;
            let row = exprs.get(root, self.k.b)?;
            let shared = frontier
                .and_then(|f| f.claims)
                .filter(|_| root == path.start && row.is_application());
            if root.slot() < fork.first && shared.is_none() {
                break;
            }
            if !row.is_application() {
                match row.kind(exprs, self.k.levels, self.k.b)? {
                    ExprKind::Lambda(_, d, body, _) => {
                        let domain = self.eval(d, env, NONE)?;
                        let (x, range) = self.enter_lambda(domain, expected)?;
                        expected = self.open_codomain(range, x)?;
                        env = self.push(env, x)?;
                        root = body;
                    }
                    ExprKind::Let(_, d, v, body, _) => {
                        let ty = self.eval(d, env, NONE)?;
                        let value = self.eval(v, env, NONE)?;
                        let slot = self.push(env, value)?;
                        env = self.let_env::<true>(ty, slot)?;
                        root = body;
                    }
                    _ => break,
                }
                continue;
            }
            if !row.may_branch() {
                break;
            }
            path.end = root;
            let Some(pair) = self.pair(root, env, expected, Some((path, fork)))? else {
                break;
            };
            let [(a, left), (b, right)] = pair.args;
            let needs_b = pair.needs_second;
            if right == NONE && needs_b {
                break;
            }
            // A dependent domain requires the first argument before we
            // can descend into the continuation. A local is cheap enough
            // to check inline the same way.
            let follow =
                !needs_b && (right == NONE || exprs.get(a.term, self.k.b)?.bound_index().is_some());
            let needs_a = follow || pair.needs_first;
            // A dependent result needs a completed pair before substitution.
            // Only an independent result can leave checks with an outer join.
            let claims = shared.filter(|_| !needs_a && !needs_b);
            if claims.is_none() && root.slot() < fork.first {
                break;
            }
            if !follow {
                self.check_pair(pair.args, env, path, fork, claims)?;
            }
            let x = if needs_a {
                self.eval(a.term, env, NONE)?
            } else {
                left
            };
            if follow {
                self.check(x, left)?;
            }
            let (domain, t) = self.advance_pi(pair.tail, x)?;
            let right = if right == NONE {
                self.eval(domain, t.env, t.li)?
            } else {
                right
            };
            let y = if needs_b {
                self.eval(b.term, env, NONE)?
            } else {
                right
            };
            let actual = self.body(t, y)?;
            self.require_type_equal(actual, expected)?;
            if !follow {
                if needs_a {
                    self.info_mut(x).remember_check(left);
                }
                if needs_b {
                    self.info_mut(y).remember_check(right);
                }
                return Ok(());
            }
            root = b.term;
            expected = right;
        }
        let term = self.source_term(root, env, expected)?;
        self.check_term(term, expected)
    }
}

// A type to expose, a literal binder whose Pi node was elided, or a
// substitution over the already checked prefix of this application.
#[derive(Clone, Copy)]
pub(super) enum Cursor {
    Type(Id),
    Pi(Id, Scope),
    Compiled(Signature),
}

pub(super) enum Call<'a> {
    Graph(Args),
    // The source spine doubles as registers. Only the checked prefix
    // contains graph IDs, with NONE in place of omitted operands.
    Source(&'a mut [u32], u32),
}

impl Call<'_> {
    fn len(&self) -> u32 {
        match self {
            Self::Graph(args) => args.len,
            Self::Source(ids, _) => ids.len() as u32,
        }
    }

    fn prefix(&self, len: u32) -> Tail<'_> {
        match self {
            Self::Graph(args) => Tail::Span(args.take(len)),
            Self::Source(ids, _) => Tail::Input(&ids[..len as usize]),
        }
    }
}

#[derive(Clone, Copy)]
enum Codomain {
    Source(Scope),
    // A synthetic Pi over a lambda body. Instantiation returns the body's
    // type under substitution, never the body itself.
    Inferred(Id),
}

impl<'w> Dag<'_, '_, 'w, '_> {
    pub(super) fn declaration(
        &mut self,
        scoped: ScopedRequest<'_, '_>,
        formed: &mut bool,
    ) -> R<()> {
        let request = scoped.request();
        self.k.steps_by(3 + request.parameters.len() as u64)?;
        // ScopedRequest proves both roots closed. The worker still has
        // to see those roots and the exact same universe parameters.
        if self.k.params != request.parameters
            || request.ty.slot() as usize >= self.k.expression_end
            || request
                .value
                .is_some_and(|v| v.slot() as usize >= self.k.expression_end)
        {
            return no();
        }
        if let Some(value) = request.value {
            if self.k.mode != Mode::Unsafe || request.kind != Kind::Definition {
                return self.check_roots(request.ty, value, request.kind, formed);
            }
            // Only the private body phase can see the recursive candidate.
            // Staging required this exact type to pass in the prior prefix.
            if self.k.formation.is_some() {
                return self.check_roots(request.ty, value, request.kind, &mut true);
            }
        } else if request.kind != Kind::Axiom {
            return no();
        }
        let t = self.eval(request.ty, 0, NONE)?;
        let ty = self.infer(t)?;
        self.require_sort::<true>(ty).map(drop)
    }

    // A matched Pi and lambda share one local. The statement is a
    // proposition exactly when the last codomain has sort zero, since
    // imax(u, v) is identically zero iff v is. Never cache that terminal
    // sort as the type of the whole telescope.
    pub(super) fn check_roots(
        &mut self,
        mut t: ExprId,
        mut v: ExprId,
        kind: Kind,
        formed: &mut bool,
    ) -> R<()> {
        let mut env = 0;
        let mark = self.next_local;
        let start = v;
        let mut entered = 0;
        let result = (|| {
            while let Some((dom, cod)) = self
                .k
                .exprs
                .get(t, self.k.b)?
                .pi_operands(self.k.exprs, self.k.b)?
            {
                let value = self.k.exprs.get(v, self.k.b)?;
                let Some((other, body)) = value.lambda_operands(self.k.exprs, self.k.b)? else {
                    break;
                };
                cache_event!(DagSharedPrefix, lookup(dom == other));
                if dom != other {
                    break;
                }
                // Retain one logical frame per binder, including during
                // the final comparison. An interrupted enter owns no frame.
                self.k.enter()?;
                entered += 1;
                let d = self.eval(dom, env, NONE)?;
                if !*formed {
                    let dt = self.infer(d)?;
                    self.require_sort::<true>(dt)?;
                }
                let x = self.fresh(d)?;
                env = self.push(env, x)?;
                t = cod;
                v = body;
            }
            let expected = self.eval(t, env, NONE)?;
            if !*formed {
                let ty = self.infer(expected)?;
                let sort = self.require_sort::<true>(ty)?;
                if kind == Kind::Theorem && !self.k.is_zero(sort)? {
                    // Only a completed direct sort judgment refutes formation.
                    // A failed conversion supplies no negative evidence.
                    if !self.uncertain && matches!(self.node(ty), Node::Sort(_)) {
                        return Err(KErr::Rejected(Negative::ExpectedProposition));
                    }
                    return no();
                }
                // No graph IDs escape. This premise belongs to these exact
                // roots for the rest of this attempt, even if the body stalls.
                *formed = true;
            }
            // Only walk copies of a statement that was expensive to form.
            if self.k.steps >= REUSE_WORK {
                let target = self.k.exprs.get(t, self.k.b)?;
                if target.has_loose_bvars() {
                    self.target = Some((target, env, expected));
                }
            }
            if let Some(fork) = self.fork
                && self.k.exprs.get(v, self.k.b)?.can_plan()
            {
                return self.check_application(None, start, v, env, expected, fork);
            }
            let term = self.source_term(v, env, expected)?;
            let Term::Value(value) = term else {
                return self.check_term(term, expected);
            };
            // In this telescope the locals are eigenvariables, never let
            // definitions. A sort and a rigid local cannot convert. Two
            // sorts require a completed universe decision. Check the body
            // independently so neither a failed search nor a known-only
            // type can refute the declaration.
            if matches!(self.node(value), Node::Var(..) | Node::Sort(_)) {
                let actual = self.infer(value)?;
                if !self.uncertain {
                    match (self.node(actual), self.node(expected)) {
                        (Node::Sort(a), Node::Sort(b)) => {
                            return if self.k.level_eq(a, b)? {
                                Ok(())
                            } else {
                                Err(KErr::Rejected(Negative::RenovationSortMismatch))
                            };
                        }
                        (Node::Var(..), Node::Sort(_)) | (Node::Sort(_), Node::Var(..)) => {
                            return Err(KErr::Rejected(Negative::RenovationRigidTypeMismatch));
                        }
                        _ => {}
                    }
                }
                return if self.uncertain {
                    self.require_type_equal(actual, expected)
                } else {
                    self.verify_equal(actual, expected)
                };
            }
            self.check(value, expected)
        })();
        self.target = None;
        self.next_local = mark;
        for _ in 0..entered {
            self.k.leave();
        }
        result
    }

    #[inline]
    pub(super) fn sort_of(&mut self, ty: Id) -> R<LevelId> {
        self.require_sort::<false>(ty)
    }

    // A failed probe cannot refute a declaration. Only demanded formation
    // premises can consume evidence that a head cannot reduce to a sort.
    #[inline]
    pub(super) fn require_sort<const VERIFY: bool>(&mut self, ty: Id) -> R<LevelId> {
        if let Node::Sort(level) = self.node(ty) {
            return Ok(level);
        }
        let w = self.whnf(ty)?;
        match self.node(w) {
            Node::Sort(level) => Ok(level),
            _ if VERIFY && self.rigid(w)? => Err(KErr::Rejected(Negative::RenovationRigidNonSort)),
            _ => no(),
        }
    }

    #[inline]
    pub(super) fn infer(&mut self, t: Id) -> R<Id> {
        self.derive::<true>(t, NONE)
    }

    #[inline]
    pub(super) fn known(&mut self, t: Id) -> R<Id> {
        self.derive::<false>(t, NONE)
    }

    pub(super) fn check_term(&mut self, term: Term, expected: Id) -> R<()> {
        match term {
            Term::Value(v) => self.check(v, expected),
            Term::Verified(_) if expected == NONE => no(),
            Term::Verified(ty) => self.verify_equal(ty, expected),
        }
    }

    /// The expected type must already be formed, either independently or
    /// as the domain of a well-typed function applied to a checked prefix.
    #[inline]
    pub(super) fn check(&mut self, t: Id, expected: Id) -> R<()> {
        if expected == NONE {
            return no();
        }
        let info = self.info(t);
        if info.ty() == NONE && info.checked_against(expected) {
            return Ok(());
        }
        self.derive::<true>(t, expected).map(|_| ())
    }

    // Only a successful check against an expectation can return
    // CHECKED_LAMBDA. check discards the result and Let resolves it
    // before recording its own type. Neither the expectation nor the
    // marker may serve as an intrinsic type.
    #[inline]
    fn checked_lambda_type(&mut self, t: Id) -> R<Id> {
        let Node::Lam(domain, scope) = self.node(t) else {
            return no();
        };
        let ty = self.mk(Node::Fun(domain, scope))?;
        self.info_mut(t).verify(ty);
        Ok(ty)
    }

    /// A verified lambda can postpone its intrinsic type until the
    /// next query. No expected type ever populates the type memo.
    /// The verified path ignores every known-only hit.
    #[inline(always)]
    fn derive<const VERIFY: bool>(&mut self, t: Id, expected: Id) -> R<Id> {
        debug_assert!(VERIFY || expected == NONE);
        let info = self.info(t);
        let ty = if VERIFY { info.ty() } else { info.known() };
        if ty == NONE {
            return self.derive_uncached::<VERIFY>(t, expected, info.inferred);
        }
        if VERIFY && expected != NONE && ty != expected {
            self.verify_equal(ty, expected)?;
        }
        Ok(ty)
    }

    // Set up the recursive checker and save the local frontier only on a miss.
    #[inline(never)]
    fn derive_uncached<const VERIFY: bool>(&mut self, t: Id, expected: Id, prior: Id) -> R<Id> {
        if prior == CHECKED_LAMBDA {
            let ty = self.checked_lambda_type(t)?;
            if VERIFY && expected != NONE && ty != expected {
                self.verify_equal(ty, expected)?;
            }
            return Ok(ty);
        }
        self.k.enter()?;
        let mark = self.next_local;
        let result = self.derive_miss::<VERIFY>(t, expected);
        self.next_local = mark;
        self.k.leave();
        let ty = result?;
        if VERIFY {
            self.info_mut(t).verify(ty);
        } else {
            self.info_mut(t).remember(ty);
        }
        Ok(ty)
    }

    #[inline]
    pub(super) fn require_type_equal(&mut self, actual: Id, expected: Id) -> R<()> {
        if actual == expected || self.equal(actual, expected, Compared::Types)? {
            return Ok(());
        }
        // A bounded congruence probe may have interrupted the only way
        // to prove this equation. Resume it once under the caller's limit.
        if self.uncertain && !self.finishing {
            self.finishing = true;
            // Only failures depend on the probe limit. Keep completed
            // field judgments and any suspended frames until finish.
            self.misses.clear();
            let r = self.equal(actual, expected, Compared::Types);
            self.finishing = false;
            if r? {
                return Ok(());
            }
        }
        no()
    }

    fn enter_lambda(&mut self, domain: Id, expected: Id) -> R<(Id, Codomain)> {
        let dt = self.infer(domain)?;
        self.require_sort::<true>(dt)?;
        let (other, range) = self.function_type::<true>(expected)?;
        self.verify_equal(domain, other)?;
        Ok((self.fresh(domain)?, range))
    }

    fn let_env<const VERIFY: bool>(&mut self, annotation: Id, env: u32) -> R<u32> {
        let value = self.slot(env, 0)?;
        if VERIFY {
            let dt = self.infer(annotation)?;
            self.require_sort::<true>(dt)?;
            self.check(value, annotation)?;
        }
        // Keep the declared type even if the RHS has a distinct convertible type.
        if self.info(value).known() == annotation {
            Ok(env)
        } else {
            let x = self.mk(Node::Ascribed(annotation, value))?;
            self.push(self.outer(env), x)
        }
    }

    fn derive_miss<const VERIFY: bool>(&mut self, t: Id, expected: Id) -> R<Id> {
        self.k.b.observe(crate::resource::Event::Inferences, 1);
        let ty = match self.node(t) {
            Node::Var(_, domain) => domain,
            Node::Inherited(d, env) | Node::InheritedLet(d, Scope { env, .. }) => {
                self.eval(d, env, NONE)?
            }
            Node::Sort(level) => {
                let succ = self.k.succ(level)?;
                self.inferred_sort(succ)?
            }
            Node::Const(ci, li) => self.signature_type(ci, li)?,
            Node::Small(..) | Node::Wide(_) => {
                let Some((nat, _, _)) = self.k.nat_ctors()? else {
                    return self.missing_literal("Nat");
                };
                self.mk(Node::Const(nat, 0))?
            }
            Node::Lit(e) => self.literal_type(e)?,
            Node::App(f, args) => {
                self.k.steps_by(1 + u64::from(args.len))?;
                let ty = self.derive::<VERIFY>(f, NONE)?;
                self.apply::<VERIFY>(ty, Call::Graph(args), expected)?
            }
            Node::Pi(domain, scope) => {
                let dt = self.derive::<VERIFY>(domain, NONE)?;
                let u = self.require_sort::<VERIFY>(dt)?;
                let x = self.fresh(domain)?;
                let body = self.body(scope, x)?;
                let bt = self.derive::<VERIFY>(body, NONE)?;
                let v = self.require_sort::<VERIFY>(bt)?;
                let level = self.k.imax(u, v)?;
                self.inferred_sort(level)?
            }
            Node::Lam(domain, scope) => {
                let mut result = NONE;
                if VERIFY {
                    if expected != NONE {
                        let (x, range) = self.enter_lambda(domain, expected)?;
                        self.check_lambda_pair(scope, range, x)?;
                        // A comparison can be the last use. Preserve
                        // any previously established intrinsic identity.
                        return if self.info(t).inferred == NONE {
                            self.info_mut(t).remember_check(expected);
                            Ok(CHECKED_LAMBDA)
                        } else {
                            self.mk(Node::Fun(domain, scope))
                        };
                    }
                    let dt = self.infer(domain)?;
                    self.require_sort::<true>(dt)?;
                    let x = self.fresh(domain)?;
                    let body = self.body(scope, x)?;
                    result = self.infer(body)?;
                }
                let ty = self.mk(Node::Fun(domain, scope))?;
                // A sort or a bare constant contains no term variables.
                // Substitution leaves this inferred type unchanged, so
                // opening the synthetic Pi need not retype the body.
                if VERIFY
                    && matches!(self.node(result), Node::Const(..) | Node::Sort(_))
                    && self.info(ty).whnf == NONE
                {
                    self.info_mut(ty).whnf = TYPED_BIT | result;
                }
                ty
            }
            Node::Fun(domain, _) if !VERIFY => {
                // Sort of Π x : domain, typeof(body[x]).
                let dt = self.known(domain)?;
                let u = self.sort_of(dt)?;
                let x = self.fresh(domain)?;
                let codomain = self.inst(t, x)?;
                let ct = self.known(codomain)?;
                let v = self.sort_of(ct)?;
                let level = self.k.imax(u, v)?;
                self.inferred_sort(level)?
            }
            // A synthetic function type is never an original proof term.
            Node::Fun(..) => return no(),
            Node::Ascribed(annotation, x) => {
                // No value constructed under a known-only premise may
                // authorize an unchecked argument in a source occurrence.
                if VERIFY {
                    let dt = self.infer(annotation)?;
                    self.require_sort::<true>(dt)?;
                    self.check(x, annotation)?;
                }
                annotation
            }
            Node::Let(annotation, scope, _) => {
                let env = self.let_env::<VERIFY>(annotation, scope.env)?;
                let body = self.eval(scope.body, env, scope.li)?;
                let ty = self.derive::<VERIFY>(body, expected)?;
                return if ty == CHECKED_LAMBDA {
                    self.checked_lambda_type(body)
                } else {
                    Ok(ty)
                };
            }
            Node::Proj(sci, index, x) => self.projected_type::<VERIFY>(sci, index, x)?,
        };
        if VERIFY && expected != NONE && expected != ty {
            self.verify_equal(ty, expected)?;
        }
        Ok(ty)
    }

    // A literal lambda checked against a literal Pi can consume the
    // next binder without allocating intermediate nodes or context entries.
    // Keep a normal checked node after each pair. Even alternating shared
    // tails then replay at most one binder before reaching its memo.
    // derive_uncached owns the enclosing local watermark.
    fn check_lambda_pair(&mut self, term: Scope, range: Codomain, x: Id) -> R<()> {
        let Codomain::Source(ty) = range else {
            let expected = self.open_codomain(range, x)?;
            let value = self.body(term, x)?;
            return self.check(value, expected);
        };
        if (term.li == NONE && term.body.slot() as usize >= self.source_end)
            || (ty.li == NONE && ty.body.slot() as usize >= self.source_end)
        {
            return no();
        }
        let lambda = self.k.exprs.get(term.body, self.k.b)?;
        let pi = self.k.exprs.get(ty.body, self.k.b)?;
        if let Some((d, body)) = lambda.lambda_operands(self.k.exprs, self.k.b)?
            && let Some((other, cod)) = pi.pi_operands(self.k.exprs, self.k.b)?
        {
            self.k.steps_by(2)?;
            let t = self.extend_for_body(ty.env, x, pi)?;
            let target = self.eval(other, t, ty.li)?;
            let v = self.extend_for_body(term.env, x, lambda)?;
            let domain = self.eval(d, v, term.li)?;
            self.k.enter()?;
            let result = (|| {
                self.k.b.observe(crate::resource::Event::Inferences, 1);
                let dt = self.infer(domain)?;
                self.sort_of(dt)?;
                self.verify_equal(domain, target)?;
                let y = self.fresh(domain)?;
                let expected = self.body(
                    Scope {
                        body: cod,
                        env: t,
                        ..ty
                    },
                    y,
                )?;
                let value = self.body(
                    Scope {
                        body,
                        env: v,
                        ..term
                    },
                    y,
                )?;
                self.check(value, expected)
            })();
            self.k.leave();
            result
        } else {
            let expected = self.open_body(ty, pi, x)?;
            // A stolen branch may have no statement of its own. Remember
            // the outermost costly motive as we unwind. Once present, a
            // checked statement must survive later, unrelated lambdas.
            let remember = self.target.is_none() && term.li == NONE && self.k.planned;
            let start = self.k.steps;
            let value = self.open_body(term, lambda, x)?;
            self.check(value, expected)?;
            if remember && self.k.steps - start >= REUSE_WORK && lambda.has_loose_bvars() {
                self.target = Some((lambda, self.push(term.env, x)?, value));
            }
            Ok(())
        }
    }
    fn inferred_sort(&mut self, level: LevelId) -> R<Id> {
        let level = self.k.canon_level(level)?;
        self.mk(Node::Sort(level))
    }

    fn signature_type(&mut self, ci: u32, li: u32) -> R<Id> {
        // Caller carries the same approved constant and instance as eval.
        // Rebinding constructor universes must preserve their full arity.
        if li == NONE || li as usize >= self.k.graph.linsts.len() {
            return no();
        }
        let arity = self.k.li_levels(li).len();
        let info = self.k.const_view(ci)?;
        if info.params.len() != arity {
            return no();
        }
        let Some(ty) = info.ty else { return no() };
        let substitution = self.signature_substitution(li)?;
        self.eval(ty, 0, substitution)
    }

    // Only a formed signature can skip an identity substitution. Its
    // parameters are covered, and an exact name match implies the same
    // canonical name. Keep the actual levels on the constant for arity,
    // equality, unfolding and recursor checks. Zero here is the typed
    // identity, never the original-syntax marker.
    #[inline]
    fn signature_substitution(&mut self, li: u32) -> R<u32> {
        // A matching formal name does not imply an unchanged decoded
        // parameter slot. Let exact substitution decide whether to rebuild.
        if li == 0 || self.k.preserve_level_slots() {
            return Ok(li);
        }
        let inst = self.k.graph.linsts[li as usize];
        let formals: &[NameId] = match &inst.owner {
            InstanceOwner::Singleton(name) => std::slice::from_ref(name),
            InstanceOwner::Pair(names) => names,
            InstanceOwner::Committed(span) => super::super::super::view(&self.k.env.names, *span)?,
            InstanceOwner::Declared { .. } => return Ok(li),
        };
        for (offset, &formal) in formals.iter().enumerate() {
            let level = self.k.graph.linst_levels[inst.start as usize + offset];
            let actual = self.k.levels.get(level, self.k.b)?;
            if !matches!(actual.kind(), LevelKind::Param(name) if name == formal) {
                return Ok(li);
            }
        }
        Ok(0)
    }

    #[cold]
    fn missing_literal(&mut self, name: &str) -> R<Id> {
        let k = &mut self.k;
        if k.mode == Mode::Safe
            && k.checked_context.is_none()
            && let Some(reason) = k
                .env
                .literal_mismatch(name, k.before, k.names, k.exprs, k.levels, k.b)?
        {
            return Err(KErr::Rejected(reason));
        }
        no()
    }

    fn literal_type(&mut self, e: ExprId) -> R<Id> {
        match self.literal(e)? {
            ExprKind::ByteArray(_) => {
                let [family, ..] = self.k.byte_symbols()?;
                let ci = self.k.const_info(family)?;
                self.mk(Node::Const(ci, 0))
            }
            ExprKind::Natural(_) => {
                let Some((nat, _, _)) = self.k.nat_ctors()? else {
                    return self.missing_literal("Nat");
                };
                self.mk(Node::Const(nat, 0))
            }
            ExprKind::String(_) => {
                let Some(ty) = self.k.env.string_type(
                    self.k.before,
                    self.k.formation,
                    self.k.expression_end,
                    self.k.exprs,
                    self.k.levels,
                    self.k.b,
                )?
                else {
                    return self.missing_literal("String");
                };
                self.eval(ty, 0, 0)
            }
            _ => no(),
        }
    }

    #[inline]
    fn function_type<const VERIFY: bool>(&mut self, ty: Id) -> R<(Id, Codomain)> {
        let binder = match self.node(ty) {
            Node::Pi(..) | Node::Fun(..) => ty,
            _ => self.whnf(ty)?,
        };
        match self.node(binder) {
            Node::Pi(d, scope) => Ok((d, Codomain::Source(scope))),
            Node::Fun(d, _) => Ok((d, Codomain::Inferred(binder))),
            _ if VERIFY && self.rigid(binder)? => {
                Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
            }
            _ => no(),
        }
    }

    #[inline]
    fn open_codomain(&mut self, range: Codomain, arg: Id) -> R<Id> {
        match range {
            Codomain::Source(scope) => self.body(scope, arg),
            Codomain::Inferred(binder) => self.inst(binder, arg),
        }
    }

    pub(super) fn source_application(
        &mut self,
        f: Id,
        ids: &mut [u32],
        env: u32,
        expected: Id,
    ) -> R<Option<Id>> {
        // Only a verified head can authorize a direct application.
        let ty = self.info(f).ty();
        if ty == NONE {
            return Ok(None);
        }
        self.k.b.observe(crate::resource::Event::Inferences, 1);
        self.k.steps_by(2 + ids.len() as u64)?;
        self.apply::<true>(ty, Call::Source(ids, env), expected)
            .map(Some)
    }

    // The parallel checker already exposed both binders.
    fn advance_pi(&mut self, s: Scope, arg: Id) -> R<(ExprId, Scope)> {
        if s.li == NONE && s.body.slot() as usize >= self.source_end {
            return no();
        }
        let row = self.k.exprs.get(s.body, self.k.b)?;
        let Some((domain, body)) = row.pi_operands(self.k.exprs, self.k.b)? else {
            return no();
        };
        Ok((domain, self.pi_scope(s, arg, row, body)?))
    }

    fn pi_scope(&mut self, s: Scope, arg: Id, row: Expression<'w>, body: ExprId) -> R<Scope> {
        let env = if row.has_loose_bvars() {
            self.extend_for_body(s.env, arg, row)?
        } else {
            0
        };
        Ok(Scope {
            body,
            env,
            li: s.li,
        })
    }

    // A signature supplies substitutions for a prefix. The result can
    // itself expose a function. Keep the same call and argument index.
    pub(super) fn apply<const VERIFY: bool>(
        &mut self,
        root: Id,
        mut call: Call<'_>,
        expected: Id,
    ) -> R<Id> {
        use Cursor::*;
        let len = call.len();
        let sig = self.signature(root, len);
        if VERIFY {
            cache_event!(SignatureDone, lookup(sig.is_some()));
        } else {
            cache_event!(SignatureResult, lookup(sig.is_some()));
        }
        let mut next = 0;
        let mut cursor = Type(root);
        if let Call::Graph(args) = call
            && let Some(&Frame::Apply {
                root: r,
                args: a,
                verify,
                next: i,
                cursor: s,
            }) = self.frame()
            && (r, a, verify) == (root, args, VERIFY)
        {
            (next, cursor) = (i, s);
        } else if let Some(mut s) = sig {
            let arity = s.arity();
            let end = s.end();
            let mut prior = None;
            if VERIFY {
                cache_event!(SignatureLength, score(true, u64::from(arity)));
                cache_event!(SignatureTail, lookup(arity != len));
                self.k
                    .steps_by((end - s.start()) as u64 + 2 * u64::from(arity))?;
                // Installation always includes a fully verified graph span.
                let span = Args {
                    start: self.h.code[end],
                    len: arity,
                };
                match call {
                    Call::Source(..) => prior = Some(span),
                    Call::Graph(args) => {
                        next = self
                            .slice(args)
                            .iter()
                            .zip(self.slice(span))
                            .take_while(|(x, y)| x == y)
                            .count() as u32
                    }
                }
                for _ in 1..next {
                    s.advance();
                }
                let mut program = Compiled(s);
                self.binders::<true>(&mut call, &mut program, &mut next, arity, prior)?;
                let Compiled(result) = program else {
                    return no();
                };
                s = result;
            } else {
                // Conversion has an independent premise. Only substitute.
                s.skip_domains();
                self.k.steps_by((end - s.start()) as u64)?;
                next = arity;
            }
            let hint = if arity == len { expected } else { NONE };
            if VERIFY {
                cache_event!(SignatureFlat, lookup(self.h.code[s.start()] >= CALL));
                if self.h.code[s.start()] >= CALL {
                    cache_event!(SignatureHint, lookup(hint != NONE));
                }
            }
            cursor = Type(self.run_piece(s.start(), end, call.prefix(arity), hint)?);
            if VERIFY && let Call::Graph(args) = call {
                self.h.code[end] = args.start;
            }
        }
        if next < len {
            let result = self.binders::<VERIFY>(&mut call, &mut cursor, &mut next, len, None);
            if matches!(result, Err(KErr::Abort))
                && next != 0
                && let Call::Graph(args) = call
            {
                self.suspend(Frame::Apply {
                    root,
                    args,
                    verify: VERIFY,
                    next,
                    cursor,
                })?;
            }
            result?;
        }
        match cursor {
            Type(ty) => Ok(ty),
            _ => no(),
        }
    }

    // Specialize once per run of binders. Verification, demand, and the
    // order of arguments are identical for every substitution method.
    #[inline(always)]
    fn binders<const VERIFY: bool>(
        &mut self,
        call: &mut Call<'_>,
        cursor: &mut Cursor,
        next: &mut u32,
        stop: u32,
        mut prior: Option<Args>,
    ) -> R<()> {
        use Cursor::*;
        let root = *cursor;
        let mut memo = None;
        for i in *next..stop {
            let mut piece = None;
            let (domain, range) = match *cursor {
                Type(ty) => {
                    let (d, r) = self.function_type::<VERIFY>(ty)?;
                    (d, Some(r))
                }
                Pi(d, s) => (d, Some(Codomain::Source(s))),
                Compiled(s) if i == 0 => (s.first, None),
                Compiled(mut s) => {
                    let pc = s.start();
                    s.advance();
                    *cursor = Compiled(s);
                    cache_event!(SignatureFlat, lookup(self.h.code[pc] >= CALL));
                    let d = if s.start() == pc + 1 {
                        self.operand(self.h.code[pc], call.prefix(i))?
                    } else {
                        piece = Some((pc, s.start()));
                        NONE
                    };
                    (d, None)
                }
            };
            let term = match call {
                Call::Graph(args) => Term::Value(self.arg(*args, i)),
                Call::Source(ids, env) => {
                    let omit = match (*cursor, range) {
                        (Compiled(s), _) => self.h.code[s.end() + 1] & (1 << i) != 0,
                        (_, Some(Codomain::Source(s))) => self
                            .k
                            .exprs
                            .get(s.body, self.k.b)?
                            .ignores_innermost_binder(),
                        _ => false,
                    };
                    let slot = &mut ids[i as usize];
                    let e = ExprId::from_stored_original(*slot);
                    if omit {
                        *slot = NONE;
                        self.source_term(e, *env, domain)?
                    } else {
                        *slot = self.read::<true>(e, *env, NONE)?;
                        Term::Value(*slot)
                    }
                }
            };
            if VERIFY
                && !matches!((prior, term), (Some(span), Term::Value(v)) if self.arg(span, i) == v)
            {
                prior = None;
                if let Some((pc, end)) = piece {
                    self.check_piece(term, pc, end, call.prefix(i))?;
                } else {
                    self.check_term(term, domain)?;
                }
            }
            if let Some(range) = range {
                // Only a provably unused position can lack a value.
                let arg = match term {
                    Term::Value(v) => v,
                    Term::Verified(_) => 0,
                };
                *cursor = match range {
                    Codomain::Inferred(b) => Type(self.inst(b, arg)?),
                    Codomain::Source(s) => {
                        if s.li == NONE && s.body.slot() as usize >= self.source_end {
                            return no();
                        }
                        let row = self.k.exprs.get(s.body, self.k.b)?;
                        let pi = if i + 1 < stop {
                            row.pi_operands(self.k.exprs, self.k.b)?
                        } else {
                            None
                        };
                        if VERIFY
                            && i == 0
                            && let (Type(ty), Call::Graph(_)) = (root, &*call)
                        {
                            memo = self.substitutions(ty, s, row, stop)?;
                        }
                        if *next == 0
                            && let Some(p) = &mut memo
                        {
                            let args = call.prefix(i + 1);
                            let value = self.instantiate_piece(p, row, pi.map(|(d, _)| d), args)?;
                            match (value, pi) {
                                (Some(d), Some((_, body))) => {
                                    // This cursor uses the call's registers. Only checkpoint
                                    // after reaching a self-contained type again.
                                    *cursor = Pi(d, Scope { body, ..s });
                                    continue;
                                }
                                (Some(result), None) => Type(result),
                                (None, _) => Type(self.open_arguments(row, s.li, args, arg)?),
                            }
                        } else if let Some((d, body)) = pi {
                            let t = self.pi_scope(s, arg, row, body)?;
                            let domain = if VERIFY {
                                self.eval(d, t.env, t.li)?
                            } else {
                                NONE
                            };
                            Pi(domain, t)
                        } else {
                            Type(self.open_body(s, row, arg)?)
                        }
                    }
                };
            }
            *next = i + 1;
        }
        if let Some(p) = &memo
            && let (Type(ty), Call::Graph(args)) = (root, call)
        {
            self.save_signature(ty, *args, p)?;
        }
        Ok(())
    }

    // A complex domain can consume an argument's intrinsic type as a
    // construction hint. A lambda still needs its domain first.
    #[inline(always)]
    fn check_piece(&mut self, term: Term, pc: usize, end: usize, prefix: Tail<'_>) -> R<()> {
        let flat = self.h.code[pc] >= CALL;
        let hint = match term {
            Term::Verified(ty) => ty,
            Term::Value(v) if flat => {
                let ty = self.info(v).ty();
                if ty == NONE && !matches!(self.node(v), Node::Lam(..)) {
                    self.infer(v)?
                } else {
                    ty
                }
            }
            _ => NONE,
        };
        if flat {
            cache_event!(SignatureHint, lookup(hint != NONE));
        }
        let domain = self.run_piece(pc, end, prefix, hint)?;
        if hint == NONE {
            self.check_term(term, domain)
        } else if hint == domain {
            Ok(())
        } else {
            self.verify_equal(hint, domain)
        }
    }

    fn projected_type<const VERIFY: bool>(&mut self, sci: u32, index: u32, x: Id) -> R<Id> {
        let xt = self.derive::<VERIFY>(x, NONE)?;
        let record = self.whnf(xt)?;
        let (head, args) = self.parts(record);
        let Node::Const(ci, li) = self.node(head) else {
            return no();
        };
        let Some(ind) = self.k.const_view(ci)?.ind() else {
            return no();
        };
        if ci != sci {
            return if VERIFY {
                Err(KErr::Rejected(Negative::RenovationProjectionFamily))
            } else {
                no()
            };
        }
        if !ind.permissions.has_projections() || ind.nidx != 0 || args.len != ind.nparams {
            return if VERIFY {
                Err(KErr::Rejected(Negative::RenovationProjectionForbidden))
            } else {
                no()
            };
        }
        let [rule] = ind.ctors.rule_slice(self.k.env)? else {
            return no();
        };
        if index >= rule.num_fields {
            return if VERIFY {
                Err(KErr::Rejected(Negative::RenovationProjectionField))
            } else {
                no()
            };
        }
        // A resume point proves the prefix *before* the stored field.
        // Only earlier fields mentioned by the raw remaining telescope
        // need a projection. Eliminating from Prop requires each such
        // field and the selected field to be proofs.
        // Never resume a verified elimination from a known-only one.
        let from_prop = VERIFY && self.known_prop_sort::<true>(record)?;
        let key = (x, record | if VERIFY { TYPED_BIT } else { 0 });
        let previous = if index > 0 {
            self.projection_prefix
                .get(&key)
                .copied()
                .filter(|(j, _)| *j < index)
        } else {
            None
        };
        cache_event!(DagFieldRange, lookup(previous.is_some()));
        let (start, mut ty) = match previous {
            Some((j, ty)) => {
                // Lower ordinals already have their own field judgments.
                debug_assert!(j < index);
                self.k.steps_by(1 + u64::from(index - j))?;
                (j, ty)
            }
            None => {
                self.k
                    .steps_by(1 + u64::from(args.len) + u64::from(index))?;
                let cci = self.k.const_info(rule.constructor)?;
                let cli = self.k.rebind_instance(cci, li)?;
                let mut ty = self.signature_type(cci, cli)?;
                for i in 0..args.len {
                    let (_, range) = self.function_type::<false>(ty)?;
                    ty = self.open_codomain(range, self.arg(args, i))?;
                }
                (0, ty)
            }
        };
        for j in start..=index {
            let (domain, range) = self.function_type::<false>(ty)?;
            if from_prop {
                let mut required = j == index;
                if !required && let Codomain::Source(s) = range {
                    let body = self.k.exprs.get(s.body, self.k.b)?;
                    if body.ignores_innermost_binder() {
                        // Open with the same unused slot as extend_for_body.
                        // Never issue a judgment for this skipped projection.
                        ty = self.open_body(s, body, 0)?;
                        continue;
                    }
                    // A range alone cannot witness a forbidden dependency.
                    required = body.plain_binding_mask().is_some();
                }
                if !self.known_prop_sort::<false>(domain)? {
                    return if required {
                        Err(KErr::Rejected(Negative::RenovationProjectionForbidden))
                    } else {
                        no()
                    };
                }
            }
            if j == index {
                if index < rule.num_fields - 1 {
                    map_put(
                        self.k.b,
                        &mut self.scratch_bytes,
                        &mut self.projection_prefix,
                        key,
                        (index, ty),
                    )?;
                }
                return Ok(domain);
            }
            let field = self.mk(Node::Proj(sci, j, x))?;
            // This earlier domain is already a completed projection judgment.
            // Keep known-only premises separate from checked originals.
            if VERIFY {
                if self.info(field).ty() == NONE {
                    self.info_mut(field).verify(domain);
                }
            } else {
                self.info_mut(field).remember(domain);
            }
            ty = self.open_codomain(range, field)?;
        }
        no()
    }

    fn known_prop_sort<const VERIFY: bool>(&mut self, ty: Id) -> R<bool> {
        let tt = self.known(ty)?;
        let level = self.require_sort::<VERIFY>(tt)?;
        self.k.is_zero(level)
    }
}

#[cfg(test)]
#[test]
fn original_judgments_require_every_operand_even_with_cached_results() {
    use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let l = levels
        .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
        .unwrap();
    let mut exprs = Expressions::default();
    let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
    let n = NameId::ANONYMOUS;
    let prop = push(Sort(LevelId::ZERO));
    let ty = push(Sort(l));
    let var = push(Bound(0));
    let prev = push(Bound(1));
    let bad_domain = push(App(var, prop));
    let wrong_value = push(Lambda(n, ty, ty, Explicit));
    let prop_family = push(Pi(n, ty, ty, Explicit));
    let ok_lambda = push(Lambda(n, ty, prop, Explicit));
    let unchecked = push(Lambda(n, bad_domain, prop, Explicit));
    let broken = push(Pi(n, bad_domain, ty, Explicit));
    let arrow = push(Pi(n, var, prev, Explicit));
    let family = push(Pi(n, ty, arrow, Explicit));
    let id = push(Lambda(n, var, var, Explicit));
    let term = push(Lambda(n, ty, id, Explicit));
    let ignore = push(Lambda(n, ty, prop, Explicit));
    let bad_app = push(App(ignore, ty));
    let bad_let = push(Let(n, ty, ty, prop, false));
    let bad_lam = push(Lambda(n, ty, bad_let, Explicit));
    let under_lambda = push(App(bad_lam, prop));
    let spilled = push(App(ignore, ty));
    let good_let = push(Let(n, ty, prop, var, false));
    // In a context with h : Prop, let p : ((fun _ : Type => Prop) Prop)
    // := h; p. The annotation reduces to Prop but is a distinct term.
    let alias = push(App(ok_lambda, prop));
    let annotated = push(Let(n, alias, var, var, false));
    let original = push(Lambda(n, alias, var, Explicit));
    let invocation = push(App(original, var));
    let prop_id = push(Lambda(n, prop, var, Explicit));
    let const_prop = push(Lambda(n, prop, prop, Explicit));
    let prop_arrow = push(Pi(n, prop, prop, Explicit));
    let dependent = push(Pi(n, prop, var, Explicit));
    let returning_type = push(Pi(n, prop, ty, Explicit));
    let return_outer = push(Lambda(n, var, prev, Explicit));
    let let_lambda = push(Let(n, ty, prop, return_outer, false));
    let scope = super::super::Scope {
        formation: None,
        parameters: &[],
        before: 0,
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let env = Environment::default();
    let stack = StackRange::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
    k.init().unwrap();
    let mut d = Dag::new(&mut k);
    let p = d.eval(prop, 0, NONE).unwrap();
    let t = d.eval(ty, 0, NONE).unwrap();
    let mark = d.next_local;
    {
        let h = d.fresh(p).unwrap();
        let env = d.push(0, h).unwrap();
        let exact = d.eval(alias, 0, NONE).unwrap();
        // A template reduces even when the unreduced original is cached.
        assert_eq!(d.eval(alias, 0, 0).unwrap(), p);
        assert_eq!(d.whnf(exact).unwrap(), p);
        let first = d.eval(annotated, env, NONE).unwrap();
        assert_eq!(d.eval(annotated, env, 0).unwrap(), h);
        let other = d.fresh(p).unwrap();
        let outer = d.push(0, other).unwrap();
        let changed = d.eval(annotated, outer, 0).unwrap();
        assert_eq!(d.whnf(changed).unwrap(), other);
        let t = d.eval(annotated, env, NONE).unwrap();
        assert_eq!(t, first);
        assert_ne!(exact, p);
        assert_eq!(d.known(t).unwrap(), exact);
        assert_eq!(d.info(t).ty(), NONE);
        assert_eq!(d.infer(t).unwrap(), exact);
        assert_eq!(d.whnf(t).unwrap(), h);
        assert_eq!(d.infer(h).unwrap(), p);
        let app = d.eval(invocation, env, NONE).unwrap();
        assert_eq!(d.infer(app).unwrap(), exact);
        assert_eq!(d.whnf(app).unwrap(), h);
        d.next_local = mark;
    }
    d.check_roots(prop_family, ok_lambda, Kind::Definition, &mut false)
        .unwrap();
    let mut formed = false;
    assert!(
        d.check_roots(prop_family, wrong_value, Kind::Definition, &mut formed)
            .is_err()
    );
    assert!(formed);
    assert!(
        d.check_roots(prop_family, wrong_value, Kind::Definition, &mut formed)
            .is_err()
    );
    let mut broken_formed = false;
    assert!(
        d.check_roots(broken, unchecked, Kind::Definition, &mut broken_formed)
            .is_err()
    );
    assert!(!broken_formed);
    assert_eq!(mark, d.next_local);
    assert_eq!(d.k.depth, 0);
    let pi = d.eval(family, 0, NONE).unwrap();
    let template = d.eval(family, 0, 0).unwrap();
    d.verify_equal(pi, template).unwrap();
    let lam = d.eval(term, 0, NONE).unwrap();
    d.infer(pi).unwrap();
    let intrinsic = d.known(lam).unwrap();
    assert_eq!(d.info(lam).ty(), NONE);
    d.check(lam, pi).unwrap();
    assert_eq!(d.info(lam).ty(), intrinsic);
    assert_ne!(intrinsic, pi);
    assert!(matches!(d.node(intrinsic), Node::Fun(..)));

    // Check before asking for the intrinsic type. The previous judgment
    // (p : Prop) → Prop cannot also certify (p : Prop) → p.
    let identity = d.eval(prop_id, 0, NONE).unwrap();
    let plain = d.eval(prop_arrow, 0, NONE).unwrap();
    let different = d.eval(dependent, 0, NONE).unwrap();
    d.infer(plain).unwrap();
    d.infer(different).unwrap();
    d.check(identity, plain).unwrap();
    assert_eq!(d.info(identity).inferred, CHECKED_LAMBDA);
    assert_eq!(d.info(identity).ty(), NONE);
    assert_eq!(d.info(identity).known(), NONE);
    assert!(d.finish(Ok(()), 0).unwrap());
    d.restore_graph().unwrap();
    // Rechecking this exact judgment must not build the synthetic Pi
    // or expose the expectation as an intrinsic type or normal form.
    d.check(identity, plain).unwrap();
    assert_eq!(d.info(identity).inferred, CHECKED_LAMBDA);
    assert_eq!(d.info(identity).known(), NONE);
    assert_eq!(d.info(identity).normal(), NONE);
    assert!(matches!(
        d.check(identity, different),
        Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
    ));
    let own = d.known(identity).unwrap();
    assert!(matches!(d.node(own), Node::Fun(..)));
    assert_eq!(d.infer(identity).unwrap(), own);
    d.check(identity, plain).unwrap();

    // let A : Type := Prop; fun _ : A => A. Inference through the let
    // must recover a usable function type with the outer A still captured.
    let value = d.eval(let_lambda, 0, NONE).unwrap();
    let expected = d.eval(returning_type, 0, NONE).unwrap();
    d.infer(expected).unwrap();
    // Creating the delayed type of an already checked lambda should
    // need no more inference depth than reading an ordinary memo.
    let constant = d.eval(const_prop, 0, NONE).unwrap();
    d.check(constant, expected).unwrap();
    assert_eq!(d.info(constant).inferred, CHECKED_LAMBDA);
    // The exact check and the WHNF are independent. Neither can grant
    // the expected type to a later inference.
    assert_eq!(d.whnf(constant).unwrap(), constant);
    d.k.depth = MAX_DEPTH;
    let forced = d.infer(constant).unwrap();
    assert_eq!(d.k.depth, MAX_DEPTH);
    d.k.depth = 0;
    assert!(matches!(d.node(forced), Node::Fun(..)));
    assert_eq!(d.info(constant).ty(), forced);
    d.check(value, expected).unwrap();
    let own = d.infer(value).unwrap();
    assert!(matches!(d.node(own), Node::Fun(..)));
    assert!(matches!(
        d.check(value, plain),
        Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
    ));
    let arg = d.fresh(p).unwrap();
    let app = d.apps(value, &[arg]).unwrap();
    assert_eq!(d.infer(app).unwrap(), d.infer(p).unwrap());
    d.next_local = mark;

    // The same dependent telescope is consumed either from two literal
    // Pis or from a synthetic function type, including the second domain.
    let f = d.fresh(pi).unwrap();
    let a = d.fresh(p).unwrap();
    for head in [f, lam] {
        let call = d.apps(head, &[p, a]).unwrap();
        let wrong = d.apps(head, &[p, p]).unwrap();
        assert_eq!(d.known(call).unwrap(), p);
        assert_eq!(d.info(call).ty(), NONE);
        assert_eq!(d.infer(call).unwrap(), p);
        assert!(matches!(
            d.infer(wrong),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(wrong).ty(), NONE);
    }
    let good = d.eval(good_let, 0, NONE).unwrap();
    d.check(good, t).unwrap();
    assert_eq!(d.info(good).ty(), d.infer(p).unwrap());
    // Prime both templates with the identity universe substitution. They
    // discard the bad operands, but each original still has to check them.
    for e in [bad_app, bad_let] {
        assert_eq!(d.eval(e, 0, 0).unwrap(), p);
        assert_ne!(d.eval(e, 0, NONE).unwrap(), p);
    }
    let original = d.eval(bad_lam, 0, NONE).unwrap();
    // Only the template can drop the invalid let inside the lambda.
    assert_eq!(d.eval(under_lambda, 0, 0).unwrap(), p);
    let body = d.inst(original, p).unwrap();
    assert!(matches!(d.node(body), Node::Let(..)));
    let bad = d.eval(under_lambda, 0, NONE).unwrap();
    for _ in 0..2 {
        assert!(matches!(
            d.infer(bad),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(bad).ty(), NONE);
    }
    assert_eq!(d.eval(spilled, 0, 0).unwrap(), p);
    let unverified = d.eval(spilled, 0, NONE).unwrap();
    assert_ne!(unverified, p);
    assert!(matches!(
        d.infer(unverified),
        Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
    ));
    let mark = d.next_local;
    for e in [bad_app, bad_let, bad_lam] {
        let bad = d.eval(e, 0, NONE).unwrap();
        // Simulate misleading conversion facts without performing conversion
        // on an ill-typed source. Both bad operands would be discarded.
        d.info_mut(bad).remember(t);
        d.info_mut(bad).whnf = p;
        d.info_mut(bad).reduction = p;
        assert!(matches!(
            d.check(bad, t),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(bad).ty(), NONE);
        assert!(matches!(
            d.infer(bad),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.next_local, mark);
        assert_eq!(d.k.depth, 0);
    }

    let mut request = Request {
        kind: Kind::Definition,
        name: n,
        parameters: &[],
        ty,
        value: Some(prop),
        all: &[],
        safety: Safety::Safe,
        hint: None,
    };
    fn check(d: &mut Dag<'_, '_, '_, '_>, request: &Request<'_>, formed: bool) -> R<()> {
        let k = &mut d.k;
        let scoped = ScopedRequest::for_test(request, k.names, k.levels, k.exprs, k.b);
        d.declaration(scoped, &mut { formed })
    }
    check(&mut d, &request, false).unwrap();
    request.value = Some(bad_let);
    assert!(matches!(
        check(&mut d, &request, true),
        Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
    ));
    request.value = Some(prop);
    request.kind = Kind::Theorem;
    assert!(matches!(
        check(&mut d, &request, false),
        Err(KErr::Rejected(Negative::ExpectedProposition))
    ));
    let guarded = d.fresh(p).unwrap();
    assert_eq!(d.info(guarded).ty(), NONE);
    d.k.depth = MAX_DEPTH;
    assert!(matches!(d.infer(guarded), Err(KErr::Unsupported)));
    assert_eq!(d.k.depth, MAX_DEPTH);
    assert_eq!(d.info(guarded).ty(), NONE);
    d.k.depth = 0;

    // h : (A : Type) → A → A. A previous check of h Prop x can
    // establish that x's type converts to Prop. When checking h Prop y,
    // comparing y's type to x's would bypass the blocked comparison
    // with the actual domain. Require the full comparison in that case.
    let h = d.fresh(pi).unwrap();
    let x_type = d.mk(Node::Ascribed(t, p)).unwrap();
    let y_type = d.mk(Node::Ascribed(t, x_type)).unwrap();
    let x = d.fresh(x_type).unwrap();
    let y = d.fresh(y_type).unwrap();
    let previous = d.apps(h, &[p, x]).unwrap();
    let next = d.apps(h, &[p, y]).unwrap();
    assert_eq!(d.infer(previous).unwrap(), p);
    map_put(d.k.b, &mut d.scratch_bytes, &mut d.misses, (y_type, p), 2).unwrap();
    assert!(matches!(d.check(y, p), Err(KErr::Unsupported)));
    assert!(matches!(d.infer(next), Err(KErr::Unsupported)));
    assert_eq!(d.info(next).ty(), NONE);

    let bytes = d.reserved;
    drop(d);
    k.b.release(bytes).unwrap();
}

#[cfg(test)]
#[test]
fn refilling_interrupted_comparison_scratch_reuses_its_reservation() {
    with_empty(|d| {
        d.suspend(Frame::Empty).unwrap();
        let mut path = Vec::new();
        let fill = |d: &mut Dag<'_, '_, '_, '_>, path: &mut Vec<u32>| {
            for i in 0..56 {
                room(d.k.b, &mut d.scratch_bytes, path, 1).unwrap();
                path.push(i);
                map_put(d.k.b, &mut d.scratch_bytes, &mut d.misses, (i, 0), 1).unwrap();
            }
        };
        fill(d, &mut path);
        let live = d.k.b.snapshot().live_capacity_bytes;
        for _ in 0..8 {
            map_put(d.k.b, &mut d.scratch_bytes, &mut d.misses, (0, 0), 2).unwrap();
            path.clear();
            d.misses.clear();
            fill(d, &mut path);
            assert_eq!(d.k.b.snapshot().live_capacity_bytes, live);
        }
    });
}

#[cfg(test)]
#[test]
fn a_joined_check_only_answers_its_exact_goal() {
    with_empty(|d| {
        let p = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let ty = d.infer(p).unwrap();
        let u = d.infer(ty).unwrap();
        let expected = d.mk(Node::Ascribed(u, ty)).unwrap();
        let term = d.mk(Node::Ascribed(ty, p)).unwrap();
        let blank = d.info(term);
        // A child checked term against a convertible but distinct type.
        d.info_mut(term).remember_check(expected);
        d.check(term, expected).unwrap();
        assert_eq!(d.info(term).known(), NONE);
        assert!(d.check(term, p).is_err());
        assert_eq!(d.infer(term).unwrap(), ty);

        // An unencodable domain must never alias a smaller ID or NONE.
        for domain in [NONE >> 2, 1 << 30, NONE] {
            let mut info = blank;
            info.remember_check(domain);
            assert_eq!(info.first, NONE);
            assert!(!info.checked_against(domain));
        }
    });
}

#[cfg(test)]
#[test]
fn only_incomplete_search_can_retry_a_missed_type_equation() {
    with_empty(|d| {
        let prop = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let ty = d.infer(prop).unwrap();
        let proxy = d.mk(Node::Ascribed(ty, prop)).unwrap();
        let seed = |d: &mut Dag<'_, '_, '_, '_>| {
            map_put(d.k.b, &mut d.scratch_bytes, &mut d.misses, (prop, proxy), 1).unwrap();
        };
        let depth = (d.k.depth, d.next_local);
        // A recursive lookup can still need this entry after an equation
        // retry. Clearing misses must leave its storage charged.
        let key = (ExprId::from_stored_original(1), 0, NONE);
        map_put(d.k.b, &mut d.reserved, &mut d.h.source, key, prop).unwrap();
        let live = d.k.b.snapshot().live_capacity_bytes;
        let graph = d.reserved;
        seed(d);
        let scratch = d.scratch_bytes;
        let start = d.k.steps;
        assert!(matches!(
            d.require_type_equal(prop, proxy),
            Err(KErr::Unsupported)
        ));
        assert!(d.scratch_bytes > 0);
        assert_eq!(d.info(proxy).first, NONE);

        // Pay for the previous lookup. A retry cannot extend the
        // enclosing allowance or publish the interrupted comparison.
        d.uncertain = true;
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + (d.k.steps - start));
        assert!(matches!(
            d.require_type_equal(prop, proxy),
            Err(KErr::Abort)
        ));
        d.k.restore_limit(saved);
        assert!(!d.finishing);
        assert_eq!(d.info(proxy).first, NONE);
        assert_eq!(d.scratch_bytes, scratch);
        assert_eq!(d.k.b.snapshot().live_capacity_bytes, live + scratch);
        assert_eq!(d.h.source[&key], prop);

        seed(d);
        d.require_type_equal(prop, proxy).unwrap();
        assert_eq!(d.scratch_bytes, scratch);
        assert!(d.misses.is_empty());
        assert_eq!(d.info(proxy).first, prop << 2);
        assert_eq!(
            d.k.b.snapshot().live_capacity_bytes,
            live + scratch + (d.reserved - graph)
        );
        assert_eq!(d.h.source[&key], prop);
        assert_eq!(d.info(proxy).ty(), NONE);
        assert!(matches!(
            d.require_type_equal(prop, ty),
            Err(KErr::Unsupported)
        ));
        assert_eq!((d.k.depth, d.next_local), depth);
        assert!(!d.finishing);
        drop(std::mem::take(&mut d.misses));
        d.k.b.release(std::mem::take(&mut d.scratch_bytes)).unwrap();
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn a_constructor_cannot_borrow_parameters_at_another_universe() {
    let fixture = include_str!("../../../../../tests/recursor_universes.ndjson").replace(
        r#"{"thm":{"all":[28]"#,
        r#"{"const":{"name":17,"us":[1]},"ie":118}
{"app":{"arg":93,"fn":118},"ie":119}
{"thm":{"all":[28]"#,
    );
    super::reduce::with_projection_fixture(&fixture, [99, 110, 119], |d, [target, f, bad]| {
        d.infer(target).unwrap();
        d.k.steps_by(REUSE_WORK).unwrap();
        let root = d.k.exprs.resolve_slot(113, d.k.b).unwrap();
        assert!(d.pair(root, 0, target, None).unwrap().is_some());
        assert_ne!(d.info(f).ty(), NONE);
        assert_eq!(d.shared_parameters(bad, target).unwrap(), None);
        assert_eq!(d.info(bad).ty(), NONE);
        assert!(d.infer(bad).is_err());
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn projection_prefixes_respect_subject_and_verification() {
    let fixture = include_str!("../../../../../tests/recursor_fields.ndjson");
    super::reduce::with_projection_fixture(fixture, [83], |d, [ty]| {
        let Node::Const(ci, _) = d.node(ty) else {
            panic!()
        };
        let [x, y] = [(); 2].map(|_| d.fresh(ty).unwrap());
        let [[x0, x1], [y0, y1]] =
            [x, y].map(|t| [0, 1].map(|i| d.mk(Node::Proj(ci, i, t)).unwrap()));
        let switch = d.known(x0).unwrap();
        assert_eq!(d.info(x0).ty(), NONE);
        assert_eq!(d.infer(y0).unwrap(), switch);
        // Retrying a different equation must keep verified fields.
        d.uncertain = true;
        let prop = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        assert!(matches!(
            d.require_type_equal(ty, prop),
            Err(KErr::Unsupported)
        ));
        assert!(d.projection_prefix.contains_key(&(y, ty | TYPED_BIT)));
        assert!(!d.projection_prefix.contains_key(&(x, ty | TYPED_BIT)));
        assert_eq!(d.known(x1).unwrap(), switch);
        assert_eq!(d.info(x0).ty(), NONE);
        assert_eq!(d.infer(x1).unwrap(), switch);
        assert_eq!(d.info(x0).ty(), switch);
        assert_eq!(d.infer(y1).unwrap(), switch);
        assert_eq!(d.k.depth, 0);
    });
}

#[cfg(test)]
#[test]
fn nested_argument_checks_domains_body_and_original_scope() {
    use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let mut exprs = Expressions::default();
    let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
    let n = NameId::ANONYMOUS;
    let prop = push(Sort(LevelId::ZERO));
    let [a, b1, c] = [0, 1, 2].map(|i| push(Bound(i)));
    // A : Prop, x : A, y : A ⊢ x : A
    let last = push(Pi(n, b1, c, Explicit));
    let tail = push(Pi(n, a, last, Explicit));
    let ty = push(Pi(n, prop, tail, Explicit));
    let identity = push(Lambda(n, ty, a, Explicit));
    let bad_annotation = push(App(a, a));
    let mut example = |domain, value| {
        let y = push(Lambda(n, b1, value, Explicit));
        let x = push(Lambda(n, domain, y, Explicit));
        let f = push(Lambda(n, prop, x, Explicit));
        (f, push(App(identity, f)))
    };
    let (f, valid) = example(a, b1);
    let (_, bad_last) = example(a, c);
    let (_, wrong) = example(prop, b1);
    let (_, ill_formed) = example(bad_annotation, b1);
    let scope = super::super::Scope {
        formation: None,
        parameters: &[],
        before: 0,
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let env = Environment::default();
    let stack = StackRange::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
    k.init().unwrap();
    let mut d = Dag::new(&mut k);
    let expected = d.eval(ty, 0, NONE).unwrap();
    d.infer(expected).unwrap();
    let before = (d.k.depth, d.next_local);
    for (source, ok) in [
        (valid, true),
        (bad_last, false),
        (wrong, false),
        (ill_formed, false),
        (valid, true),
    ] {
        let app = d.eval(source, 0, NONE).unwrap();
        assert_eq!(d.check(app, expected).is_ok(), ok);
        assert_eq!((d.k.depth, d.next_local), before);
        if !ok {
            assert_eq!(d.info(app).ty(), NONE);
        }
    }
    let argument = d.eval(f, 0, NONE).unwrap();
    let intrinsic = d.infer(argument).unwrap();
    assert!(matches!(d.node(intrinsic), Node::Fun(..)));
    assert_eq!((d.k.depth, d.next_local), before);
    assert!(d.finish(Ok(()), 0).unwrap());
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn nested_shared_arguments_do_not_repeat_the_whole_telescope() {
    use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};
    // Distinct outer domains alternate between two closed tails.
    fn steps(n: usize) -> u64 {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let mut exprs = Expressions::default();
        let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
        let name = NameId::ANONYMOUS;
        let prop = push(Sort(LevelId::ZERO));
        let mut tails = [push(Bound(0)), push(Bound(1))];
        let mut expected = prop;
        for _ in 0..n {
            for term in &mut tails {
                *term = push(Lambda(name, prop, *term, Explicit));
            }
            expected = push(Pi(name, prop, expected, Explicit));
        }
        let scope = super::super::Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let env = Environment::default();
        let stack = StackRange::default();
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
        k.init().unwrap();
        let mut d = Dag::new(&mut k);
        let p = d.eval(prop, 0, NONE).unwrap();
        let domains = (0..n).map(|_| d.fresh(p).unwrap()).collect::<Vec<_>>();
        let mut spent = 0;
        for (i, a) in domains.into_iter().enumerate() {
            let term = tails[i % 2];
            let goal = d.binder(false, a, expected, 0, NONE).unwrap();
            d.infer(goal).unwrap();
            let f = d.binder(true, a, term, 0, NONE).unwrap();
            let before = d.k.steps;
            d.check(f, goal).unwrap();
            spent += d.k.steps - before;
            assert_eq!(d.next_local, n as u32);
            assert_eq!(d.k.depth, 0);
        }
        d.next_local = 0;
        assert!(d.finish(Ok(()), 0).unwrap());
        spent
    }
    // Include cold openings and every subsequent use.
    // The test harness thread has less native stack than a kernel worker.
    std::thread::Builder::new()
        .stack_size(CHECK_STACK)
        .spawn(|| {
            let small = steps(32);
            let big = steps(128);

            assert!(big < 8 * small);
        })
        .unwrap()
        .join()
        .unwrap();
}
