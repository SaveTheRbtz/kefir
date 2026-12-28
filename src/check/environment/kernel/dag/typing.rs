//! Bidirectional checking of immutable applications. A node's intrinsic type
//! can be discovered in two ways. Only a completed derivation of the original
//! term can fill `ty`. Conversion may synthesize a type under an independent
//! typing premise, but can fill only `known`.

use super::*;

// The planning graph has checked the prefix f of f a b. Identify a
// domain by its position in that signature, never by a private graph ID.
// Even a function-valued or universe-instantiated domain can cross a fork.
#[derive(Clone, Copy, Eq, PartialEq)]
struct Goal {
    term: ExprId,
    prefix: ExprId,
    second: bool,
}
crate::resource::charged::charged! { Goal => 12 }

impl Dag<'_, '_, '_, '_> {
    fn independent_pair(&mut self, ty: Id) -> R<Option<(Id, Id, Scope)>> {
        let Node::Pi(left, s) = self.node(ty) else {
            return Ok(None);
        };
        if !self
            .k
            .exprs
            .get(s.body, self.k.b)?
            .ignores_innermost_binder()
        {
            return Ok(None);
        }
        // Substitution cannot read this placeholder. In particular the
        // second worker need never construct the first argument.
        let rest = self.body(s, left)?;
        let Node::Pi(right, t) = self.node(rest) else {
            return Ok(None);
        };
        Ok(Some((left, right, t)))
    }

    fn domain(&mut self, goal: Goal, locals: u32) -> R<Id> {
        // The planner verified this exact prefix under the same binders.
        // Recover its type without rechecking the prefix or certifying
        // either operand. An unavailable spelling is inconclusive.
        let f = self.eval(goal.prefix, locals, NONE)?;
        let ty = self.known(f)?;
        let Some((left, right, _)) = self.independent_pair(ty)? else {
            return no();
        };
        Ok(if goal.second { right } else { left })
    }

    // Reopen just the checked prefix. Original binder annotations, authority
    // and universe scope are the same for every obligation in this join.
    fn reopen(&mut self, (mut root, depth): (ExprId, u32)) -> R<u32> {
        let mut locals = 0;
        for _ in 0..depth {
            let Some((domain, body)) = self
                .k
                .exprs
                .get(root, self.k.b)?
                .pi_operands(self.k.exprs, self.k.b)?
            else {
                return Err(ResourceError::Invariant.into());
            };
            let domain = self.eval(domain, locals, NONE)?;
            let x = self.fresh(domain)?;
            locals = self.push(locals, x)?;
            root = body;
        }
        Ok(locals)
    }

    // For f a b, infer f once. Fork only when the remaining telescope
    // ignores both operands. Then neither value needs to escape its owner.
    fn children(&mut self, root: ExprId, locals: u32, expected: Id) -> R<Option<[Goal; 2]>> {
        let exprs = self.k.exprs;
        let Some((fun, b)) = exprs.get(root, self.k.b)?.application_operands(self.k.b) else {
            return Ok(None);
        };
        let Some((prefix, a)) = exprs.get(fun, self.k.b)?.application_operands(self.k.b) else {
            return Ok(None);
        };
        // Leave repeated arguments to the usual shared type memo.
        if a == b {
            return Ok(None);
        }
        let f = self.eval(prefix, locals, NONE)?;
        let ty = self.infer(f)?;
        let Some((_, right, t)) = self.independent_pair(ty)? else {
            return Ok(None);
        };
        if !exprs.get(t.body, self.k.b)?.ignores_innermost_binder() {
            return Ok(None);
        }
        let result = self.body(t, right)?;
        // The codomain is independent of both premises. This comparison
        // never fills a checked type for the application. Every leaf below
        // must still succeed before the enclosing judgment can be returned.
        // An inconclusive conversion leaves the obligation intact for
        // its usual check. In particular it cannot reject during planning.
        match self.require_type_equal(result, expected) {
            Err(KErr::Unsupported) => return Ok(None),
            outcome => outcome?,
        }
        Ok(Some([
            Goal {
                term: a,
                prefix,
                second: false,
            },
            Goal {
                term: b,
                prefix,
                second: true,
            },
        ]))
    }

    // Expand parents before children. An identical leaf can serve more
    // than one parent, but only in this exact checked binder context,
    // at the same expected type. No arrival order can change the plan.
    fn plan(&mut self, pair: [Goal; 2], locals: u32, width: usize) -> R<Vec<Goal>> {
        let mut jobs = Vec::new();
        room(self.k.b, &mut self.scratch_bytes, &mut jobs, width)?;
        jobs.extend(pair);
        let mut ready = 0;
        for _ in 2..width {
            if ready == jobs.len() {
                break;
            }
            self.k.steps_by(jobs.len() as u64)?;
            let i = (ready..jobs.len())
                .max_by_key(|&i| jobs[i].term.slot())
                .unwrap();
            let item = jobs[i];
            let ty = self.domain(item, locals)?;
            if let Some(children) = self.children(item.term, locals, ty)? {
                jobs.swap_remove(i);
                for child in children {
                    self.k.steps_by(jobs.len() as u64)?;
                    let mut shared = false;
                    for &other in &jobs {
                        if other.term == child.term
                            && (other == child
                                || self.domain(other, locals)? == self.domain(child, locals)?)
                        {
                            shared = true;
                            break;
                        }
                    }
                    cache_event!(DagGoalReuse, lookup(shared));
                    if !shared {
                        jobs.push(child);
                    }
                }
            } else {
                jobs.swap(i, ready);
                ready += 1;
            }
        }
        Ok(jobs)
    }

    // The calling worker takes the left subtree. Each right subtree can
    // migrate without transporting a graph-local value. A stolen sibling
    // is joined cooperatively, so its parent can execute other ready work.
    fn discharge(
        &mut self,
        jobs: &[Goal],
        locals: u32,
        context: (ExprId, u32),
        source: &Levels,
        scope: &super::super::Scope,
    ) -> R<()> {
        if let [goal] = jobs {
            let ty = self.domain(*goal, locals)?;
            let value = self.eval(goal.term, locals, NONE)?;
            return self.check(value, ty);
        }
        let (left, right) = jobs.split_at(jobs.len().div_ceil(2));
        let env = self.k.env;
        let names = self.k.names;
        let exprs = self.k.exprs;
        let universe = self.k.levels.original_scope();
        let pinned = self.k.b.snapshot().live_capacity_bytes;
        let mut child = self.k.b.child();
        #[cfg(feature = "cache-stats")]
        let owner = std::thread::current().id();
        let mut check_right = || {
            #[cfg(feature = "cache-stats")]
            let stolen = owner != std::thread::current().id();
            cache_event!(DagStolen, lookup(stolen));
            #[cfg(feature = "cache-stats")]
            let _flush = crate::cache_stats::Worker;
            if env.stage.is_some() || env.entries.len() != env.len() {
                return Err(ResourceError::Invariant.into());
            }
            let anchor = 0u8;
            let mut lane = Lane::default();
            lane.set_stack_base(&anchor);
            let mut levels = Levels::worker();
            levels.advance_original(scope.level_end, source, universe)?;
            levels.start_graph()?;
            let mut k =
                Kernel::new_in(env, names, exprs, &mut levels, &mut child, scope, &mut lane);
            let result = k.init().and_then(|()| {
                let mut d = Dag::new(&mut k);
                let attempt = d
                    .reopen(context)
                    .and_then(|e| d.discharge(right, e, context, source, scope));
                if d.finish(attempt, 0)? { Ok(()) } else { no() }
            });
            // Each private graph reports only its own steps. A nested
            // right branch accounts for itself, even when run inline.
            cache_event!(DagBranchSteps, score(stolen, k.steps));
            let operation = match result {
                Err(KErr::Resource(e)) => Err(e),
                _ => Ok(()),
            };
            select_cleanup([operation, k.retire(), levels.end_graph(&mut child)])?;
            result
        };
        let parallel = self.k.b.tentative();
        let mut check_left = || self.discharge(left, locals, context, source, scope);
        let (first, second) = if parallel {
            crate::run::parallelism::join(check_left, check_right)
        } else {
            // Match the logical peak. Release the child before the parent grows.
            let second = check_right();
            (check_left(), second)
        };
        self.k
            .b
            .merge(child, pinned)
            .ok_or(ResourceError::Invariant)?;
        cache_event!(DagFork, lookup(first.is_ok() && second.is_ok()));
        if let Err(KErr::Resource(e)) = second {
            return Err(e.into());
        }
        first?;
        second
    }

    // Most applications finish inline. For a small source, start exactly
    // the usual check. A long conversion or inference can make a tiny
    // application worth splitting. Keep its graph and exact resume frames.
    fn check_application(
        &mut self,
        root: ExprId,
        locals: u32,
        expected: Id,
        context: (ExprId, u32),
        (source, scope, width): (&Levels, &super::super::Scope, usize),
    ) -> R<()> {
        let value = if width == 1 {
            let value = self.eval(root, locals, NONE)?;
            let Node::App(_, args, _) = self.node(value) else {
                return self.check(value, expected);
            };
            if args.len < 2 {
                return self.check(value, expected);
            }
            let a = self.arg(args, args.len - 2);
            let b = self.arg(args, args.len - 1);
            if a == b
                || !matches!(self.node(a), Node::App(..) | Node::Lam(..))
                || !matches!(self.node(b), Node::App(..) | Node::Lam(..))
            {
                return self.check(value, expected);
            }
            let saved = self.k.limit;
            self.k
                .limit_total(self.k.steps.saturating_add(ARGUMENT_WORK));
            let trial = self.check(value, expected);
            self.k.restore_limit(saved);
            if !matches!(trial, Err(KErr::Abort)) {
                return trial;
            }
            // If a premise already finished there is no pair to steal.
            if [a, b]
                .into_iter()
                .any(|t| self.info(t).ty() != NONE || self.info(t).inferred == CHECKED_LAMBDA)
            {
                return self.check(value, expected);
            }
            Some(value)
        } else {
            None
        };
        self.k.planned = true;
        if let Some(pair) = self.children(root, locals, expected)? {
            if width <= 2 {
                return self.discharge(&pair, locals, context, source, scope);
            }
            let plan = self.plan(pair, locals, width)?;
            return self.discharge(&plan, locals, context, source, scope);
        }
        let value = match value {
            Some(v) => v,
            None => self.eval(root, locals, NONE)?,
        };
        self.check(value, expected)
    }
}

#[derive(Clone, Copy)]
enum Codomain {
    Source(Scope),
    // A synthetic Pi over a lambda body. Instantiation returns the body's
    // type under substitution, never the body itself.
    Inferred(Id),
}

impl Dag<'_, '_, '_, '_> {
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
        let statement = t;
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
            if let Some(fork) = self.fork
                && self.k.exprs.get(v, self.k.b)?.is_application()
            {
                return self.check_application(v, env, expected, (statement, entered), fork);
            }
            let value = self.eval(v, env, NONE)?;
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

    /// The expected type must already be formed, either independently or
    /// as the domain of a well-typed function applied to a checked prefix.
    #[inline]
    pub(super) fn check(&mut self, t: Id, expected: Id) -> R<()> {
        if expected == NONE {
            return no();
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
            // This checked lambda has no intrinsic type yet. A second
            // check against its exact expectation needs no synthetic Pi.
            // Neither known() nor infer() may consume this receipt.
            if VERIFY && expected != NONE && self.info(t).whnf == (TYPED_BIT | expected) {
                return Ok(CHECKED_LAMBDA);
            }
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
            // The interrupted probe may have left frames for this equation.
            if self.suspended.is_empty() {
                drop(std::mem::take(&mut self.misses));
                drop(std::mem::take(&mut self.projection_prefix));
                self.k.b.release(std::mem::take(&mut self.scratch_bytes))?;
            } else {
                self.misses.clear();
            }
            let r = self.equal(actual, expected, Compared::Types);
            self.finishing = false;
            if r? {
                return Ok(());
            }
        }
        no()
    }

    fn derive_miss<const VERIFY: bool>(&mut self, t: Id, expected: Id) -> R<Id> {
        self.k.b.observe(crate::resource::Event::Inferences, 1);
        let ty = match self.node(t) {
            Node::Var(_, domain) => domain,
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
            Node::App(f, args, _) => self.applied_type::<VERIFY>(f, args, expected)?,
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
                    let dt = self.infer(domain)?;
                    self.require_sort::<true>(dt)?;
                    if expected != NONE {
                        let (other, range) = self.function_type::<true>(expected)?;
                        self.verify_equal(domain, other)?;
                        let x = self.fresh(domain)?;
                        self.check_lambda_pair(scope, range, x)?;
                        // A comparison can be the last use. Preserve
                        // any previously established intrinsic identity.
                        return if self.info(t).inferred == NONE {
                            // Lambda rows cannot hold programs. Normalization
                            // can overwrite this optional receipt at any time.
                            if self.info(t).whnf == NONE {
                                self.info_mut(t).whnf = TYPED_BIT | expected;
                            }
                            Ok(CHECKED_LAMBDA)
                        } else {
                            self.mk(Node::Fun(domain, scope))
                        };
                    }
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
                if VERIFY {
                    let value = self.slot(scope.env, 0)?;
                    let dt = self.infer(annotation)?;
                    self.require_sort::<true>(dt)?;
                    self.check(value, annotation)?;
                }
                // The annotation and RHS remain mandatory even if the body
                // does not read the binding. Use the substituted term only
                // after they pass, or under known's independent premise.
                // The declared type can be convertible but distinct from
                // the RHS type. Keep it for inference. Reduction can
                // expose the original value without changing that fact.
                let value = self.slot(scope.env, 0)?;
                let env = if self.info(value).known() == annotation {
                    scope.env
                } else {
                    let x = self.mk(Node::Ascribed(annotation, value))?;
                    self.push(self.outer(scope.env), x)?
                };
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
            let value = self.open_body(term, lambda, x)?;
            self.check(value, expected)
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

    fn applied_type<const VERIFY: bool>(&mut self, head: Id, args: Args, expected: Id) -> R<Id> {
        self.k.steps_by(1 + u64::from(args.len))?;
        let ty = self.derive::<VERIFY>(head, NONE)?;
        if VERIFY {
            let out = self.signature_plan(ty, args, expected)?;
            cache_event!(SignatureDone, lookup(out.is_some()));
            if let Some(result) = out {
                return Ok(result);
            }
        } else {
            let out = self.signature_result(ty, args)?;
            cache_event!(SignatureResult, lookup(out.is_some()));
            if let Some(result) = out {
                return Ok(result);
            }
        }
        self.applied_tail::<VERIFY>(ty, args)
    }

    // The whole call, including this suffix, was charged by applied_type.
    pub(super) fn applied_tail<const VERIFY: bool>(&mut self, root: Id, args: Args) -> R<Id> {
        let (mut next, mut ty, mut pending) = match self.frame() {
            Some(&Frame::Apply {
                root: r,
                args: a,
                verify,
                next,
                ty,
                pending,
            }) if (r, a, verify) == (root, args, VERIFY) => (next, ty, pending),
            _ => (0, root, None),
        };
        let result = (|| {
            let first = next;
            for i in first..args.len {
                next = i;
                let (domain, range) = match pending {
                    Some(s) => (ty, Codomain::Source(s)),
                    None => self.function_type::<VERIFY>(ty)?,
                };
                let arg = self.arg(args, i);
                if VERIFY {
                    self.check(arg, domain)?;
                }
                // Carry the next literal Pi through the loop without allocating
                // its intermediate node. A synthetic Fun instead computes the
                // intrinsic type of the body and cannot take this shortcut.
                if i + 1 < args.len
                    && let Codomain::Source(s) = range
                {
                    let row = self.k.exprs.get(s.body, self.k.b)?;
                    if let Some((dom, body)) = row.pi_operands(self.k.exprs, self.k.b)? {
                        let env = if !row.has_loose_bvars() {
                            0
                        } else {
                            self.extend_for_body(s.env, arg, row)?
                        };
                        let domain = if VERIFY {
                            self.eval(dom, env, s.li)?
                        } else {
                            NONE
                        };
                        ty = domain;
                        pending = Some(Scope {
                            body,
                            env,
                            li: s.li,
                        });
                        continue;
                    }
                }
                ty = self.open_codomain(range, arg)?;
                pending = None;
            }
            debug_assert!(pending.is_none());
            Ok(ty)
        })();
        if matches!(result, Err(KErr::Abort)) && next != 0 {
            self.suspend(Frame::Apply {
                root,
                args,
                verify: VERIFY,
                next,
                ty,
                pending,
            })?;
        }
        result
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
    let mut lane = Lane::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.init().unwrap();
    let mut d = Dag::new(&mut k);
    let p = d.eval(prop, 0, NONE).unwrap();
    let t = d.eval(ty, 0, NONE).unwrap();
    let mark = d.next_local;
    {
        let h = d.fresh(p).unwrap();
        let env = d.push(0, h).unwrap();
        let exact = d.eval(alias, 0, NONE).unwrap();
        // The identity instance may receive an unreduced original.
        assert_eq!(d.eval(alias, 0, 0).unwrap(), exact);
        assert_eq!(d.whnf(exact).unwrap(), p);
        let first = d.eval(annotated, env, NONE).unwrap();
        assert_eq!(d.eval(annotated, env, 0).unwrap(), first);
        let other = d.fresh(p).unwrap();
        let outer = d.push(0, other).unwrap();
        let changed = d.eval(annotated, outer, 0).unwrap();
        assert_eq!(d.whnf(changed).unwrap(), other);
        let t = d.eval(annotated, env, NONE).unwrap();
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
    assert_eq!(d.eval(family, 0, 0).unwrap(), pi);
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
    // Overwriting an optional receipt with a real WHNF cannot grant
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
    assert_eq!(d.eval(bad_lam, 0, 0).unwrap(), original);
    let through_template = d.eval(under_lambda, 0, 0).unwrap();
    assert!(matches!(d.node(through_template), Node::Let(..)));
    let bad = d.eval(under_lambda, 0, NONE).unwrap();
    for _ in 0..2 {
        assert!(matches!(
            d.infer(bad),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(bad).ty(), NONE);
    }
    let conflicts = d.conflict_work;
    d.conflict_work = CONTEXTS as u64;
    assert_eq!(d.eval(spilled, 0, 0).unwrap(), p);
    let unverified = d.eval(spilled, 0, NONE).unwrap();
    assert_ne!(unverified, p);
    assert!(matches!(
        d.infer(unverified),
        Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
    ));
    d.conflict_work = conflicts;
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
        let key = ExprId::from_stored_original(1);
        d.save(key, 0, NONE, prop).unwrap();
        let live = d.k.b.snapshot().live_capacity_bytes;
        let graph = d.reserved;
        seed(d);
        let start = d.k.steps;
        assert!(matches!(
            d.require_type_equal(prop, proxy),
            Err(KErr::Unsupported)
        ));
        assert!(d.scratch_bytes > 0);
        assert!(d.h.equal_pairs[0].is_empty());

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
        assert!(d.h.equal_pairs[0].is_empty());
        assert_eq!(d.scratch_bytes, 0);
        assert_eq!(d.k.b.snapshot().live_capacity_bytes, live);
        assert_eq!(d.cached(key, 0, NONE), Some(prop));

        seed(d);
        d.require_type_equal(prop, proxy).unwrap();
        assert_eq!(d.scratch_bytes, 0);
        assert!(d.misses.is_empty());
        assert!(d.h.equal_pairs[0].contains_key(&(prop, proxy)));
        assert_eq!(
            d.k.b.snapshot().live_capacity_bytes,
            live + (d.reserved - graph)
        );
        assert_eq!(d.cached(key, 0, NONE), Some(prop));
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
fn projection_prefixes_respect_subject_and_verification() {
    use crate::check::environment::validation::stream::with_theorem_fixture;
    let fixture = include_str!("../../../../../tests/recursor_fields.ndjson");
    with_theorem_fixture(fixture, |env, _, scope, decoder, b| {
        let (names, source, exprs) = decoder.syntax();
        let parcel = exprs.resolve_slot(83, b).unwrap();
        let universes = source.original_scope();
        let mut levels = Levels::worker();
        levels
            .advance_original(scope.level_end, source, universes)
            .unwrap();
        levels.start_graph().unwrap();
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(env, names, exprs, &mut levels, b, scope, &mut lane);
        k.init().unwrap();
        let mut d = Dag::new(&mut k);
        let ty = d.eval(parcel, 0, NONE).unwrap();
        let Node::Const(ci, _) = d.node(ty) else {
            panic!()
        };
        let [x, y] = [(); 2].map(|_| d.fresh(ty).unwrap());
        let [[x0, x1], [y0, y1]] =
            [x, y].map(|t| [0, 1].map(|i| d.mk(Node::Proj(ci, i, t)).unwrap()));
        let switch = d.known(x0).unwrap();
        assert_eq!(d.info(x0).ty(), NONE);
        assert_eq!(d.infer(y0).unwrap(), switch);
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
    let mut lane = Lane::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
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
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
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
