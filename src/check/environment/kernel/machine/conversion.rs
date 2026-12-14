//! Positive conversion on two independently well-typed closures. A probe
//! compares only by congruence, beta and zeta. A miss leaves the original
//! pair intact for ordinary typed conversion, including proof irrelevance.

use super::*;

// Source levels still need their enclosing substitution. Native constant
// arguments are already instantiated, even when the instance ID is nonzero.
#[derive(Clone, Copy)]
enum Arguments<'a> {
    Source(&'a [LevelId], u32),
    Native(u32),
}

enum Head<'a> {
    Constant(NameId, Arguments<'a>),
    Local(u32),
    Sort(LevelId, u32),
    Other(Term),
}

impl<'w> Machine<'_, '_, 'w, '_> {
    pub(super) fn equal(&mut self, a: Term, b: Term) -> R<bool> {
        self.event(Event::Compare);
        if a == b {
            return Ok(true);
        }
        // One allowance for the whole tree, including substitution walks.
        // A reducible constant can discard an arbitrarily expensive index.
        let saved = self.k.bounds;
        self.k.limit_total(self.k.steps.saturating_add(SYN_BUDGET));
        // Temporary beta/zeta frames are confined to this boolean probe.
        // It cannot publish into the typing table or materialize a value.
        let top = self.top;
        let result = self.congruent(a, b, &mut [Term::Value(0); 2 * SMALL_SPINE]);
        self.top = top;
        self.k.restore_bounds(saved);
        match result {
            Ok(true) => return Ok(true),
            Ok(false) => {}
            Err(KErr::Abort) if self.k.steps <= self.k.limit => {}
            Err(e) => return Err(e),
        }
        self.event(Event::ConvertFallback);
        let a = self.eval(a)?;
        let b = self.eval(b)?;
        self.k.defeq_types(a, b)
    }

    // Subterms need not be types. Never call typed conversion on them.
    fn congruent(&mut self, a: Term, b: Term, stack: &mut [Term]) -> R<bool> {
        if a == b {
            return Ok(true);
        }
        self.k.enter()?;
        let result = self.congruent_inner(a, b, stack);
        self.k.leave();
        result
    }

    fn congruent_inner(&mut self, a: Term, b: Term, stack: &mut [Term]) -> R<bool> {
        let a = self.resolve(a)?;
        let b = self.resolve(b)?;
        if a == b {
            return Ok(true);
        }
        if let (Term::Source(x, ex, lx), Term::Source(y, ey, ly)) = (a, b)
            && x == y
        {
            let row = self.k.exprs.get(x, self.k.b)?;
            if (ex == ey || row.loose_range() == 0)
                && (lx == ly || (!row.has_param() && !row.has_free()))
            {
                return Ok(true);
            }
        }

        let Some((ha, n)) = self.probe_head(a, stack)? else {
            return Ok(false);
        };
        let (left, stack) = stack.split_at_mut(n);
        let Some((hb, m)) = self.probe_head(b, stack)? else {
            return Ok(false);
        };
        if n != m {
            return Ok(false);
        }
        let same = match (ha, hb) {
            (Head::Sort(x, lx), Head::Sort(y, ly)) => self.probe_level(x, lx, y, ly)?,
            (Head::Constant(x, xs), Head::Constant(y, ys)) => {
                (x == y || self.k.canon(x)? == self.k.canon(y)?) && self.probe_arguments(xs, ys)?
            }
            (Head::Local(x), Head::Local(y)) => x == y,
            (Head::Other(x), Head::Other(y)) => x == y,
            _ => false,
        };
        if !same {
            return Ok(false);
        }
        // Both stacks are outermost first. Check left to right. Reuse the
        // space beyond the two prefixes for every recursive pair.
        let (right, rest) = stack.split_at_mut(m);
        for i in (0..n).rev() {
            if !self.congruent(left[i], right[i], rest)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // Krivine head walk. Every argument keeps the environment and universe
    // instance of its application site. The binder extends the callee's
    // environment, consuming only the innermost pending argument.
    fn probe_head(&mut self, mut t: Term, args: &mut [Term]) -> R<Option<(Head<'w>, usize)>> {
        let mut n = 0;
        let (head, mut spine) = loop {
            self.k.step()?;
            match t {
                Term::Source(e, env, li) => {
                    let row = self.k.exprs.get(e, self.k.b)?;
                    match row.kind(self.k.exprs, self.k.levels, self.k.b)? {
                        ExprKind::Bound(_) => t = self.resolve(t)?,
                        ExprKind::App(f, a) => {
                            let Some(slot) = args.get_mut(n) else {
                                return Ok(None);
                            };
                            *slot = Term::Source(a, env, li);
                            n += 1;
                            t = Term::Source(f, env, li);
                        }
                        ExprKind::Let(_, _, v, body, _) => {
                            let inner = self.bind(env, Term::Source(v, env, li))?;
                            t = Term::Source(body, inner, li);
                        }
                        ExprKind::Lambda(_, _, body, _) if n != 0 => {
                            n -= 1;
                            t = Term::Source(body, self.bind(env, args[n])?, li);
                        }
                        ExprKind::Sort(l) => break (Head::Sort(l, li), 0),
                        ExprKind::Constant(name, ls) => {
                            break (Head::Constant(name, Arguments::Source(ls, li)), 0);
                        }
                        _ => break (Head::Other(t), 0),
                    }
                }
                Term::Value(v) => match self.k.vals[v as usize] {
                    Val::Ind(_) => t = self.resolve(t)?,
                    Val::Delayed { e, env, li } => t = Term::Source(e, Env::Native(env), li),
                    Val::Lam(c) if n != 0 => {
                        n -= 1;
                        let inner = self.bind(Env::Native(c.env), args[n])?;
                        t = Term::Source(c.body, inner, c.li);
                    }
                    Val::Sort(l) => break (Head::Sort(l, 0), 0),
                    Val::Const { ci, li, spine, .. } => {
                        let name = self.k.constant_slots[ci as usize].name;
                        break (Head::Constant(name, Arguments::Native(li)), spine);
                    }
                    Val::Local { id, spine } => break (Head::Local(id), spine),
                    _ => break (Head::Other(t), 0),
                },
            }
        };
        while spine != 0 {
            self.k.step()?;
            let Some(slot) = args.get_mut(n) else {
                return Ok(None);
            };
            let cell = self.k.cells.get(spine);
            if cell.tag != 0 {
                return Ok(None);
            }
            *slot = Term::Value(cell.item);
            n += 1;
            spine = cell.prev;
        }
        Ok(Some((head, n)))
    }

    fn probe_arguments(&mut self, a: Arguments<'_>, b: Arguments<'_>) -> R<bool> {
        let arity = |arg| match arg {
            Arguments::Source(ls, _) => ls.len(),
            Arguments::Native(li) => self.k.li_levels(li).len(),
        };
        let n = arity(a);
        if n != arity(b) || n > LEVEL_ARGS {
            return Ok(false);
        }
        self.k.steps_by(n as u64)?;
        for i in 0..n {
            let level = |arg| match arg {
                Arguments::Source(ls, li) => (ls[i], li),
                Arguments::Native(li) => (self.k.li_levels(li)[i], 0),
            };
            let (x, lx) = level(a);
            let (y, ly) = level(b);
            if !self.probe_level(x, lx, y, ly)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // Do not start a recursive universe substitution or normalization in
    // a possibly discarded argument. The kernel's short parameter rule
    // substitutes one leaf directly. All other nontrivial cases require a
    // completed result in this very graph or the ordinary root fallback.
    fn probe_subst(&mut self, l: LevelId, li: u32) -> R<Option<LevelId>> {
        if li == 0 || l == LevelId::ZERO {
            return Ok(Some(l));
        }
        let node = self.k.levels.get(l, self.k.b)?;
        if !node.has_param() {
            return Ok(Some(l));
        }
        if matches!(node.kind(), LevelKind::Param(_)) && self.k.li_levels(li).len() <= 4 {
            return self.k.subst_level(l, li).map(Some);
        }
        Ok(cache_get!(LevelSubst, self.k.level_subst, &(l.slot(), li)).copied())
    }

    fn probe_level(&mut self, x: LevelId, lx: u32, y: LevelId, ly: u32) -> R<bool> {
        if x == y && lx == ly {
            return Ok(true);
        }
        let Some(a) = self.probe_subst(x, lx)? else {
            return Ok(false);
        };
        let Some(b) = self.probe_subst(y, ly)? else {
            return Ok(false);
        };
        if a == b {
            return Ok(true);
        }
        let key = (a.slot().min(b.slot()), a.slot().max(b.slot()));
        Ok(cache_get!(LevelEq, self.k.level_eq, &key) == Some(&true))
    }
}
