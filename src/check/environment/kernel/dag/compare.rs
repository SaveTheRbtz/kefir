//! Positive conversion for independently well-typed terms in one immutable DAG.
//! No comparison writes a verified type. An interrupted comparison can
//! resume at its first outstanding argument in this graph.

use super::*;

impl<'w> Dag<'_, '_, 'w, '_> {
    // The larger ID owns the first successful comparison. Applications
    // have a spare word. Bare binders can share the reduction word.
    // Use the same owner limits here and in record_first. An eligible
    // empty slot rules out all spilled pairs for that owner.
    #[inline]
    fn confirmed(&self, key: (Id, Id), class: usize) -> bool {
        if key.1 < (1 << 30)
            && let Node::App(_, _, first) = self.node(key.1)
        {
            let hit = first == (key.0 << 2 | class as u32);
            cache_event!(DagInlinePair, lookup(hit));
            if first == NONE || hit {
                return hit;
            }
        }
        if binder_owner(key.1, self.node(key.1)) {
            let word = self.info(key.1).reduction;
            let hit = word == (TYPED_BIT | key.0 << 2 | class as u32);
            cache_event!(DagBinderPair, lookup(hit));
            if hit || word == NONE || word == key.1 {
                return hit;
            }
        }
        let hit = self.h.equal_pairs[class].contains_key(&key);
        cache_event!(DagSpilledPair, lookup(hit));
        hit
    }

    #[inline]
    fn confirm(&mut self, key: (Id, Id), class: usize) -> R<()> {
        if key.1 < (1 << 30) && self.record_first(key.1, key.0 << 2 | class as u32)? {
            return Ok(());
        }
        map_put(
            self.k.b,
            &mut self.reserved,
            &mut self.h.equal_pairs[class],
            key,
            (),
        )
    }

    #[inline]
    pub(super) fn equal(&mut self, a: Id, b: Id, mode: Compared) -> R<bool> {
        self.k.b.observe(crate::resource::Event::ConversionSteps, 1);
        if a == b {
            return Ok(true);
        }
        self.k.enter()?;
        // The owning Dag fixes the declaration frontier, universe instances
        // and immutable closures. Eigenvariables have fresh ranks and their
        // intrinsic types. A receipt proves exactly one symmetric equation
        // under the original comparison premise, never input checkedness.
        let class = match mode {
            Compared::Types => 0,
            Compared::NonProof => 1,
            Compared::Terms => 2,
        };
        let key = (a.min(b), a.max(b));
        if self.confirmed(key, class) {
            self.k.leave();
            return Ok(true);
        }
        // Failed search is a scheduling hint in precisely one declaration.
        // A completed positive receipt always wins. A saved failure
        // cannot witness a contradiction.
        let blocked = (
            a | ((class as u32 & 1) << 31),
            b | (((class as u32 >> 1) & 1) << 31),
        );
        if !self.misses.is_empty()
            && let Some(&kind) = self.misses.get(&blocked)
        {
            self.k.leave();
            self.k.step()?;
            cache_event!(DagFailureHint, lookup(true));
            return if kind == 1 { Ok(false) } else { no() };
        }
        let mark = self.next_local;
        let result = self.conv_inner(a, b, mode);
        self.next_local = mark;
        self.k.leave();
        // No in-progress or failed entry. A completed child equation remains
        // valid even when a later sibling exhausts its optional allowance.
        if matches!(result, Ok(true)) {
            self.confirm(key, class)?;
        }
        if matches!(result, Ok(false) | Err(KErr::Unsupported)) {
            cache_event!(DagFailureHint, lookup(false));
            let kind = if result.is_ok() { 1 } else { 2 };
            map_put(
                self.k.b,
                &mut self.scratch_bytes,
                &mut self.misses,
                blocked,
                kind,
            )?;
        }
        result
    }

    fn conv_inner(&mut self, mut a: Id, mut b: Id, mode: Compared) -> R<bool> {
        let mut proofs = mode == Compared::Terms;
        loop {
            if a == b {
                return Ok(true);
            }
            match (self.node(a), self.node(b)) {
                (Node::Sort(x), Node::Sort(y)) => return self.k.level_eq(x, y),
                (Node::Small(..), Node::Small(..)) => return Ok(false),
                (Node::Wide(_), Node::Wide(_) | Node::Lit(_)) | (Node::Lit(_), Node::Wide(_)) => {
                    return Ok(self.natural_order(a, b)?.is_eq());
                }
                (Node::Lit(x), Node::Lit(y)) => {
                    let (xs, ys) = match (self.literal(x)?, self.literal(y)?) {
                        (ExprKind::Natural(x), ExprKind::Natural(y))
                        | (ExprKind::String(x), ExprKind::String(y))
                        | (ExprKind::ByteArray(x), ExprKind::ByteArray(y)) => (x, y),
                        _ => return Ok(false),
                    };
                    if xs.len() != ys.len() {
                        return Ok(false);
                    }
                    self.k.steps_by(xs.len() as u64)?;
                    return Ok(xs == ys);
                }
                (Node::Lam(d, _), Node::Lam(e, _))
                | (Node::Pi(d, _) | Node::Fun(d, _), Node::Pi(e, _) | Node::Fun(e, _)) => {
                    if !self.equal(d, e, Compared::Types)? {
                        return Ok(false);
                    }
                    // A Fun body denotes typeof(body), a Pi body denotes body.
                    // inst preserves this distinction even for identical scopes.
                    let x = self.fresh(d)?;
                    let ax = self.inst(a, x)?;
                    let bx = self.inst(b, x)?;
                    let body_mode = if matches!(self.node(a), Node::Lam(..)) {
                        Compared::Terms
                    } else {
                        Compared::Types
                    };
                    return self.equal(ax, bx, body_mode);
                }
                _ => {}
            }

            if let Some((x, y)) = self.cancel_offsets(a, b)? {
                a = x;
                b = y;
                continue;
            }

            // Meet on the raw head before exposing either eliminator's major
            // or entering a definition. A failed probe is never inequality.
            if self.conv_aligned(a, b, proofs)? {
                return Ok(true);
            }
            if proofs {
                proofs = false;
                if !matches!(
                    self.node(a),
                    Node::Sort(_)
                        | Node::Lit(_)
                        | Node::Small(..)
                        | Node::Wide(_)
                        | Node::Pi(..)
                        | Node::Fun(..)
                ) && (self.info(a).known() != NONE || !self.nonproof_prefix(a)?)
                {
                    let ty = self.known(a)?;
                    if self.conv_prop(ty)? {
                        let other = self.known(b)?;
                        return self.equal(ty, other, Compared::Types);
                    }
                }
            }

            let x = self.core(a)?;
            if x == b {
                return Ok(true);
            }
            let y = self.core(b)?;
            if a != x || b != y {
                a = x;
                b = y;
            } else {
                let (mut p, mut q) = (self.conv_priority(a)?, self.conv_priority(b)?);
                // A definition on the opposite side can expose the very
                // same sum, before we demand either expensive argument.
                if p.is_some() && q.is_some() {
                    if p >= q && self.exposes_argument(b, a)?
                        || q >= p && self.exposes_argument(a, b)?
                    {
                        return Ok(true);
                    }
                    match (p, q) {
                        _ if p >= q && self.addition(a)? => p = None,
                        _ if q >= p && self.addition(b)? => q = None,
                        (Some((1, x)), Some((1, y))) if x > y && self.forwards_head(b)? => p = None,
                        (Some((1, x)), Some((1, y))) if y > x && self.forwards_head(a)? => q = None,
                        _ => {}
                    }
                }
                if p.is_none() && q.is_none() {
                    break;
                }
                // Prefer the higher-priority head. Even on a tie the first
                // reduct may be exactly the other, still unopened term.
                if p >= q {
                    let Some(next) = self.delta(a)? else {
                        return no();
                    };
                    a = next;
                    if a == b {
                        return Ok(true);
                    }
                }
                if q >= p {
                    let Some(next) = self.delta(b)? else {
                        return no();
                    };
                    b = next;
                }
            }
            self.k.step()?;
        }
        if mode == Compared::Types {
            return Ok(false);
        }
        match (self.node(a), self.node(b)) {
            (Node::Lam(d, _), _) => self.conv_eta(a, d, b),
            (_, Node::Lam(d, _)) => self.conv_eta(b, d, a),
            (Node::Small(x, y), _) => self.conv_small(x, y, b),
            (_, Node::Small(x, y)) => self.conv_small(x, y, a),
            (Node::Lit(_) | Node::Wide(_), _) => self.conv_wide(a, b),
            (_, Node::Lit(_) | Node::Wide(_)) => self.conv_wide(b, a),
            _ => self.conv_structure(a, b),
        }
    }

    // Unfold a wrapper like (fun f x => f x) before opening f, regardless
    // of their regular heights. Only leading lambdas bind supplied arguments.
    // This bounded hint selects a delta step and never establishes equality.
    fn forwards_head(&mut self, call: Id) -> R<bool> {
        let (h, args) = self.parts(call);
        if args.len == 0 {
            return Ok(false);
        }
        let Node::Const(ci, _) = self.node(h) else {
            return Ok(false);
        };
        let Some(mut body) = self.k.const_view(ci)?.value() else {
            return Ok(false);
        };
        let mut binders = 0;
        let mut spine = false;
        for _ in 0..16 {
            self.k.step()?;
            let row = self.k.exprs.get(body, self.k.b)?;
            if let Some((f, _)) = row.application_operands(self.k.b) {
                spine = true;
                body = f;
            } else if !spine
                && binders < args.len
                && let Some((_, next)) = row.lambda_operands(self.k.exprs, self.k.b)?
            {
                binders += 1;
                body = next;
            } else {
                return Ok(row.bound_index().is_some_and(|i| i < binders));
            }
        }
        Ok(false)
    }

    // A selector may return its operand unchanged. Before unfolding an
    // operand visible on the opposite side, try to reach that exact ID.
    // Discard an inconclusive search and resume ordinary delta order.
    fn exposes_argument(&mut self, call: Id, argument: Id) -> R<bool> {
        let (_, args) = self.parts(call);
        if args.len == 0 {
            return Ok(false);
        }
        self.k.steps_by(u64::from(args.len))?;
        if !self.slice(args).contains(&argument) {
            return Ok(false);
        }
        self.probe_arguments(|d| {
            let mut t = call;
            loop {
                t = d.core(t)?;
                if t == argument {
                    return Ok(true);
                }
                let Some(next) = d.delta(t)? else {
                    return Ok(false);
                };
                if next == argument {
                    return Ok(true);
                }
                t = next;
                d.k.step()?;
            }
        })
    }

    pub(super) fn addition(&mut self, t: Id) -> R<bool> {
        let (h, xs) = self.parts(t);
        Ok(xs.len == 2
            && matches!(self.node(h),Node::Const(c,0) if self.k.natop(c)?==Some(Operation::Add)))
    }

    // Nat.add x n and Nat.add y m share min(n, m) final successors.
    // Each successful cancellation removes at least one offset.
    #[inline]
    pub(super) fn cancel_offsets(&mut self, a: Id, b: Id) -> R<Option<(Id, Id)>> {
        let (f, xs) = self.parts(a);
        let (g, ys) = self.parts(b);
        // A constructor already exposes one successor. Treat it as an
        // offset of one here, before delta can force the base of the sum.
        let (f, n, m) = match (xs.len, ys.len) {
            (2, 2) if f == g && self.addition(a)? => (f, self.arg(xs, 1), self.arg(ys, 1)),
            (1, 2) if self.addition(b)? && self.successor(f)? => {
                (g, self.small(1)?, self.arg(ys, 1))
            }
            (2, 1) if self.addition(a)? && self.successor(g)? => {
                (f, self.arg(xs, 1), self.small(1)?)
            }
            _ => return Ok(None),
        };
        let (x, y) = (self.arg(xs, 0), self.arg(ys, 0));
        if n == m {
            return Ok(Some((x, y)));
        }
        if x == y {
            return Ok(Some((n, m)));
        }
        // Offsets can agree without computing either numeral. Probe just
        // these arguments so long chains of sums still peel iteratively.
        if self.probe_arguments(|d| d.equal(n, m, Compared::NonProof))? {
            return Ok(Some((x, y)));
        }
        let (Some(n), Some(m)) = (self.natural_operand(n)?, self.natural_operand(m)?) else {
            return Ok(None);
        };
        let result = match self.natural_order(n, m)? {
            std::cmp::Ordering::Equal => (x, y),
            std::cmp::Ordering::Less => {
                let rest = self.arithmetic(Operation::Sub, m, n)?;
                (x, self.apps(f, &[y, rest])?)
            }
            std::cmp::Ordering::Greater => {
                let rest = self.arithmetic(Operation::Sub, n, m)?;
                (self.apps(f, &[x, rest])?, y)
            }
        };
        Ok(Some(result))
    }

    pub(super) fn successor(&mut self, head: Id) -> R<bool> {
        Ok(matches!(self.node(head), Node::Const(c, 0)
            if self.k.nat_ctors()?.is_some_and(|(_, _, s)| c == s)))
    }

    // Inspect each visible signature only at an uncached proof query.
    #[inline]
    fn nonproof_prefix(&mut self, t: Id) -> R<bool> {
        let (head, args) = self.parts(t);
        let Node::Const(ci, _) = self.node(head) else {
            return Ok(false);
        };
        let view = self.k.const_view(ci)?;
        let mut limit = view.nonproof;
        if limit == u16::MAX {
            let ty = view.ty;
            limit = self.nonproof_result(ty)?;
            self.k.graph.consts[ci as usize].nonproof = limit;
        }
        Ok(args.len < u32::from(limit))
    }

    // Count the literal Pis in a visible declaration. If its result
    // lives above Prop under every universe assignment, so does each
    // partial application. imax(u,v) is positive whenever v is.
    #[inline(never)]
    fn nonproof_result(&mut self, ty: Option<ExprId>) -> R<u16> {
        let Some(signature) = ty else { return Ok(0) };
        let mut limit = 1u16;
        let mut result = signature;
        while let Some((_, rest)) = self.source_pi(result)? {
            limit += 1;
            if limit == u16::MAX {
                return Ok(0);
            }
            result = rest;
        }
        let mut args = 0u32;
        let mut row = self.k.exprs.get(result, self.k.b)?;
        while let Some((f, _)) = row.application_operands(self.k.b) {
            self.k.step()?;
            row = self.k.exprs.get(f, self.k.b)?;
            args += 1;
        }
        let mut family = match row.kind(self.k.exprs, self.k.levels, self.k.b)? {
            // Sort u itself has type Sort (u+1), even at u = 0.
            ExprKind::Sort(_) if args == 0 => return Ok(limit),
            ExprKind::Constant(name, _) => {
                let Some(sig) = self.k.env.lookup_visible(
                    name,
                    self.k.before,
                    self.k.formation,
                    self.k.names,
                    self.k.b,
                )?
                else {
                    return Ok(0);
                };
                let TypeSource::Original(ty) = sig.ty else {
                    return Ok(0);
                };
                ty
            }
            // The result family can itself be an argument. Locate its
            // domain by de Bruijn index, counting from the final binder.
            ExprKind::Bound(i) if i < u32::from(limit) - 1 => {
                let mut cursor = signature;
                for _ in 0..u32::from(limit) - 2 - i {
                    let Some((_, next)) = self.source_pi(cursor)? else {
                        return Ok(0);
                    };
                    cursor = next;
                }
                let Some((param, _)) = self.source_pi(cursor)? else {
                    return Ok(0);
                };
                param
            }
            _ => return Ok(0),
        };
        for _ in 0..args {
            let Some((_, rest)) = self.source_pi(family)? else {
                return Ok(0);
            };
            family = rest;
        }
        let sort = self.k.exprs.get(family, self.k.b)?;
        if let ExprKind::Sort(level) = sort.kind(self.k.exprs, self.k.levels, self.k.b)?
            && self.k.levels.get(level, self.k.b)?.positive()
                == crate::syntax::levels::LevelPositive::Proven
        {
            return Ok(limit);
        }
        Ok(0)
    }
    fn source_pi(&mut self, e: ExprId) -> R<Option<(ExprId, ExprId)>> {
        self.k.step()?;
        Ok(self
            .k
            .exprs
            .get(e, self.k.b)?
            .pi_operands(self.k.exprs, self.k.b)?)
    }

    #[inline]
    fn conv_priority(&mut self, t: Id) -> R<Option<(u8, u32)>> {
        let (f, _) = self.parts(t);
        match self.node(f) {
            Node::Const(ci, _) => Ok(self.k.const_view(ci)?.delta()),
            _ => Ok(None),
        }
    }

    /// A proposition has sort zero. A term whose *type* is Sort 0 is
    /// itself a proposition. Its proofs inhabit that term. Stuck sorts propagate.
    #[inline]
    pub(super) fn conv_prop(&mut self, ty: Id) -> R<bool> {
        if matches!(self.node(ty), Node::Sort(_)) {
            return Ok(false);
        }
        let tt = self.known(ty)?;
        let u = self.sort_of(tt)?;
        self.k.is_zero(u)
    }

    fn conv_aligned(&mut self, a: Id, b: Id, proofs: bool) -> R<bool> {
        let (f, xs) = self.parts(a);
        let (g, ys) = self.parts(b);
        if xs.len != ys.len {
            return Ok(false);
        }
        let mut projections = None;
        if f != g {
            match (self.node(f), self.node(g)) {
                (Node::Const(i, l), Node::Const(j, m)) if i == j && self.k.same_levels(l, m)? => {}
                (Node::Proj(i, u, x), Node::Proj(j, v, y)) if i == j && u == v => {
                    projections = Some((x, y));
                }
                _ => return Ok(false),
            }
        }
        if projections.is_none() && xs.len == 0 {
            return Ok(true);
        }
        let rigid = match self.node(f) {
            // Even a shared wrapper can expose an eliminator. Reduce
            // it before proof irrelevance can erase a computing major.
            Node::Lam(..) | Node::Let(..) | Node::InheritedLet(..) | Node::Ascribed(..) => {
                return Ok(false);
            }
            Node::Var(..) | Node::Inherited(..) => true,
            // A stuck projection must compare its receivers even when
            // the selected field has no further arguments.
            Node::Proj(..) if self.finishing => {
                if self.core(a)? != a || self.core(b)? != b {
                    return Ok(false);
                }
                true
            }
            Node::Const(ci, _) => {
                let view = self.k.const_view(ci)?;
                // On retry, unfold abbreviations (including field accessors)
                // before spending unbounded work comparing discarded fields.
                if self.finishing && view.delta() == Some((2, 0)) {
                    return Ok(false);
                }
                // A quotient in Prop can eliminate into Type. Erasing
                // the proof-valued major before reducing Quot.lift can
                // equate a stuck lift with one that must compute.
                if matches!(
                    view.quot(),
                    Some(QuotientRole::Lift | QuotientRole::Induction)
                ) {
                    if self.core(a)? != a || self.core(b)? != b {
                        return Ok(false);
                    }
                    // Both eliminators are stuck. Their operands can no
                    // longer be discarded by a head step in this equation.
                    self.finishing
                } else if let Some(rec) = view.rec() {
                    // A data recursor on a neutral major cannot discard
                    // arguments. Establish that fact on both sides first.
                    self.finishing && rec.data_major && self.core(a)? == a && self.core(b)? == b
                } else {
                    view.quot().is_none() && view.delta().is_none()
                }
            }
            _ => false,
        };
        let congruent = |d: &mut Self| {
            if let Some((x, y)) = projections
                && !d.equal(x, y, Compared::Terms)?
            {
                return Ok(false);
            }
            d.conv_span(xs, ys)
        };
        // At an irreducible head on the final attempt, proof irrelevance
        // is the last way to avoid comparing arguments.
        if rigid && (!proofs || self.finishing) {
            if proofs {
                let ty = self.known(a)?;
                if self.conv_prop(ty)? {
                    return Ok(false);
                }
            }
            return congruent(self);
        }

        // Reducing either head may discard the arguments. Limit the
        // initial probe, including any comparisons beneath it. On a
        // demanded retry only the enclosing limits apply.
        if self.finishing {
            return congruent(self);
        }
        self.probe_arguments(congruent)
    }

    fn probe_arguments(&mut self, congruent: impl FnOnce(&mut Self) -> R<bool>) -> R<bool> {
        let saved = self.k.limit;
        self.k.limit_total(self.k.steps.saturating_add(ARGS_BUDGET));
        let result = congruent(self);
        self.k.restore_limit(saved);
        match result {
            Err(e @ (KErr::Resource(_) | KErr::LiteralArithmetic)) => Err(e),
            Err(KErr::Abort) if self.k.steps > self.k.limit => Err(KErr::Abort),
            Err(KErr::Abort) => {
                self.uncertain = true;
                Ok(false)
            }
            Err(KErr::Unsupported) => Ok(false),
            r => r,
        }
    }

    /// The head equation and independent typing of both applications
    /// supply congruence in prefix order. Compare each differing pair
    /// directly, without rebuilding the head's dependent Pi telescope.
    /// Proof erasure here requires identical *verified* intrinsic types.
    /// General conversion checks the actual proposition types itself.
    fn conv_span(&mut self, xs: Args, ys: Args) -> R<bool> {
        if xs == ys {
            return Ok(true);
        }
        debug_assert_eq!(xs.len, ys.len);
        let mut next = match self.frame() {
            Some(&Frame::Compare { left, right, next }) if (xs, ys) == (left, right) => next,
            _ => 0,
        };
        self.k.steps_by(u64::from(xs.len - next))?;
        let result = (|| {
            let first = next;
            for i in first..xs.len {
                next = i;
                // Conversion can grow the edge array. Retain only immutable IDs.
                let (x, y) = (self.arg(xs, i), self.arg(ys, i));
                if x == y {
                    continue;
                }
                let tx = self.info(x).ty();
                let mode = if tx == NONE || self.info(y).ty() != tx {
                    Compared::Terms
                } else if matches!(self.node(tx), Node::Sort(_)) {
                    Compared::Types
                } else if self.conv_prop(tx)? {
                    continue;
                } else {
                    Compared::NonProof
                };
                if !self.equal(x, y, mode)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })();
        if matches!(result, Err(KErr::Abort)) && next != 0 {
            self.suspend(Frame::Compare {
                left: xs,
                right: ys,
                next,
            })?;
        }
        result
    }

    fn conv_eta(&mut self, lam: Id, domain: Id, other: Id) -> R<bool> {
        let ty = self.known(other)?;
        let pi = self.whnf(ty)?;
        let (Node::Pi(d, _) | Node::Fun(d, _)) = self.node(pi) else {
            return Ok(false);
        };
        if !self.equal(domain, d, Compared::Types)? {
            return Ok(false);
        }
        let x = self.fresh(domain)?;
        let body = self.inst(lam, x)?;
        let applied = self.apps(other, &[x])?;
        self.equal(body, applied, Compared::Terms)
    }

    pub(super) fn record_fields(&mut self, t: Id, family: u32, arity: u32) -> R<Option<Args>> {
        let (h, args) = self.parts(t);
        if args.len == arity
            && let Node::Const(c, _) = self.node(h)
            && matches!(self.k.const_view(c)?.ctor(), Some((parent,_)) if parent == family)
        {
            return Ok(Some(args));
        }
        Ok(None)
    }

    fn conv_structure(&mut self, a: Id, b: Id) -> R<bool> {
        let ta = self.known(a)?;
        let record = self.whnf(ta)?;
        let renovation = self.k.levels.profile() == crate::check::rules::RuleProfile::LeanExport320;
        // At a common function type, compare applications to the same
        // eigenvariable. This exposes partial recursors and functions
        // returning a unit-like value without synthesizing lambda syntax.
        if renovation && let Node::Pi(domain, _) | Node::Fun(domain, _) = self.node(record) {
            let tb = self.known(b)?;
            if !self.equal(record, tb, Compared::Types)? {
                return Ok(false);
            }
            let x = self.fresh(domain)?;
            let left = self.apps(a, &[x])?;
            let right = self.apps(b, &[x])?;
            return self.equal(left, right, Compared::Terms);
        }
        let (head, params) = self.parts(record);
        let Node::Const(ci, _) = self.node(head) else {
            return Ok(false);
        };
        let view = self.k.const_view(ci)?;
        let family = view.canon;
        let Some(ind) = view.ind() else {
            return Ok(false);
        };
        if !ind.permissions.has_eta() || ind.nidx != 0 || params.len != ind.nparams {
            return Ok(false);
        }
        let [rule] = ind.ctors.rule_slice(self.k.env)? else {
            return no();
        };
        let count = rule.num_fields;
        let tb = self.known(b)?;
        if !self.equal(record, tb, Compared::Types)? {
            return Ok(false);
        }
        if count == 0 {
            // Even two neutrals at this same field-free structure type.
            return Ok(true);
        }
        if !ind.permissions.has_projections() || self.conv_prop(record)? {
            return Ok(false);
        }
        let arity = ind
            .nparams
            .checked_add(count)
            .ok_or(ResourceError::Counter)?;
        // If both are constructors of this family then the aligned-head
        // comparison already tried the same field equations.
        let (fields, x) = match (
            self.record_fields(a, family, arity)?,
            self.record_fields(b, family, arity)?,
        ) {
            (Some(fields), None) => (fields, b),
            (None, Some(fields)) => (fields, a),
            (None, None) if renovation => {
                let mut memo = Map::default();
                let mut bytes = 0;
                let result = self.unit_type(record, &mut memo, &mut bytes);
                drop(memo);
                self.k.b.release(bytes)?;
                return result;
            }
            _ => return Ok(false),
        };
        self.k.steps_by(u64::from(count))?;
        for i in 0..count {
            let value = self.arg(fields, ind.nparams + i);
            let projected = self.mk(Node::Proj(ci, i, x))?;
            if !self.equal(value, projected, Compared::Terms)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // All inhabitants of this type convert if every field is a proof
    // or itself unit-like. Check dependent fields under fresh locals.
    // A shared subtree is reusable only after its entire telescope passes.
    fn unit_type(&mut self, ty: Id, memo: &mut Map<(Id, Id), ()>, bytes: &mut u64) -> R<bool> {
        self.k.enter()?;
        let mark = self.next_local;
        let outcome = (|| {
            let record = self.whnf(ty)?;
            if let Node::Pi(domain, _) | Node::Fun(domain, _) = self.node(record) {
                let x = self.fresh(domain)?;
                let body = self.inst(record, x)?;
                return self.unit_type(body, memo, bytes);
            }
            let (head, params) = self.parts(record);
            let Node::Const(ci, li) = self.node(head) else {
                return Ok(false);
            };
            let view = self.k.const_view(ci)?;
            let Some(ind) = view.ind() else {
                return Ok(false);
            };
            if !ind.permissions.has_eta() || ind.nidx != 0 || params.len != ind.nparams {
                return Ok(false);
            }
            let [rule] = ind.ctors.rule_slice(self.k.env)? else {
                return no();
            };
            let key = (head, record);
            self.k.step()?;
            if rule.num_fields == 0 || memo.contains_key(&key) {
                return Ok(true);
            }
            let constructor = self.k.const_info(rule.constructor)?;
            let instance = self.k.rebind_instance(constructor, li)?;
            let ctor = self.mk(Node::Const(constructor, instance))?;
            let applied = self.apps_from(ctor, params)?;
            let mut telescope = self.known(applied)?;
            for i in 0..rule.num_fields {
                let binder = self.whnf(telescope)?;
                let (Node::Pi(domain, _) | Node::Fun(domain, _)) = self.node(binder) else {
                    return no();
                };
                if !self.conv_prop(domain)? && !self.unit_type(domain, memo, bytes)? {
                    return Ok(false);
                }
                if i + 1 < rule.num_fields {
                    let x = self.fresh(domain)?;
                    telescope = self.inst(binder, x)?;
                }
            }
            map_put(self.k.b, bytes, memo, key, ())?;
            Ok(true)
        })();
        self.next_local = mark;
        self.k.leave();
        outcome
    }

    fn conv_wide(&mut self, wide: Id, other: Id) -> R<bool> {
        let Some(n) = self.natural_operand(other)? else {
            return Ok(false);
        };
        Ok(self.natural_order(wide, n)?.is_eq())
    }
    fn conv_small(&mut self, lo: u32, hi: u32, mut other: Id) -> R<bool> {
        let mut x = lo as u64 | ((hi as u64) << 32);
        let Some((_, zero, succ)) = self.k.nat_ctors()? else {
            return no();
        };
        loop {
            self.k.step()?;
            let (h, args) = self.parts(other);
            match self.node(h) {
                Node::Small(a, b) if args.len == 0 => {
                    return Ok((a as u64 | ((b as u64) << 32)) == x);
                }
                Node::Const(ci, 0) if ci == zero && args.len == 0 => return Ok(x == 0),
                Node::Const(ci, 0) if ci == succ && args.len == 1 && x > 0 => {
                    x -= 1;
                    other = self.whnf(self.arg(args, 0))?;
                }
                _ => return Ok(false),
            }
        }
    }
}

#[cfg(test)]
#[test]
fn dependent_congruence_transports_only_equal_prefixes() {
    use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let mut exprs = Expressions::default();
    let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
    let n = NameId::ANONYMOUS;
    let prop = push(Sort(LevelId::ZERO));
    let x = push(Bound(0));
    let f = push(Bound(1));
    let proof_domain = push(Pi(n, x, prop, Explicit));
    let family = push(Pi(n, prop, proof_domain, Explicit));
    let endo = push(Pi(n, prop, prop, Explicit));
    let binary = push(Pi(n, prop, endo, Explicit));
    let ident = push(Lambda(n, prop, x, Explicit));
    let constant = push(Lambda(n, prop, f, Explicit));
    let different = push(Pi(n, prop, x, Explicit));
    let applied = push(App(f, x));
    let expanded = push(Lambda(n, prop, applied, Explicit));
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

    let sort = d.eval(prop, 0, NONE).unwrap();
    let p = d.fresh(sort).unwrap();
    let q = d.fresh(sort).unwrap();
    let x = d.fresh(p).unwrap();
    let y = d.fresh(p).unwrap();
    let z = d.fresh(q).unwrap();
    assert!(d.equal(x, y, Compared::Terms).unwrap());
    assert!(!d.equal(x, z, Compared::Terms).unwrap());
    assert!(!d.equal(p, q, Compared::Terms).unwrap());
    assert_eq!(d.info(x).ty(), NONE);

    // F : (P : Prop) -> P -> Prop. The second operands are proofs,
    // but transporting them requires the first operands to agree.
    let ty = d.eval(family, 0, NONE).unwrap();
    d.infer(ty).unwrap();
    // Conversion can also be called under the independent premise that
    // both applications are well typed. The fresh variables give that
    // premise by construction. No child has a checked-type entry yet.
    let bare = d.fresh(ty).unwrap();
    let u = d.fresh(p).unwrap();
    let v = d.fresh(p).unwrap();
    let bu = d.apps(bare, &[p, u]).unwrap();
    let bv = d.apps(bare, &[p, v]).unwrap();
    let bz = d.apps(bare, &[q, z]).unwrap();
    assert!(d.equal(bu, bv, Compared::Types).unwrap());
    assert!(!d.equal(bu, bz, Compared::Types).unwrap());
    assert_eq!(d.info(bare).known(), NONE);
    assert_eq!(d.info(bu).ty(), NONE);
    assert_eq!(d.info(v).ty(), NONE);
    // An independently required argument check must still fail.
    let wrong = d.apps(bare, &[p, z]).unwrap();
    assert!(matches!(
        d.check(wrong, sort),
        Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
    ));
    assert_eq!(d.info(wrong).ty(), NONE);
    let f = d.fresh(ty).unwrap();
    let a = d.apps(f, &[p, x]).unwrap();
    let b = d.apps(f, &[p, y]).unwrap();
    let c = d.apps(f, &[q, z]).unwrap();
    for t in [a, b, c] {
        d.check(t, sort).unwrap();
    }
    let saved = d.k.limit;
    d.k.limit_total(d.k.steps + 1);
    assert!(matches!(d.equal(a, b, Compared::Terms), Err(KErr::Abort)));
    assert_eq!(d.k.depth, 0);
    d.k.restore_limit(saved);
    // A failed or aborted derivation cannot supply a hit in one step.
    d.k.limit_total(d.k.steps + 1);
    assert!(matches!(d.equal(b, a, Compared::Terms), Err(KErr::Abort)));
    d.k.restore_limit(saved);
    assert!(d.equal(a, b, Compared::Types).unwrap());
    assert!(!d.equal(a, c, Compared::Types).unwrap());
    for (lhs, rhs, mode, hit) in [
        (b, a, Compared::Types, true),
        (b, a, Compared::Terms, false),
        (a, b, Compared::NonProof, false),
        (a, c, Compared::Types, false),
    ] {
        d.k.limit_total(d.k.steps + 1);
        let outcome = d.equal(lhs, rhs, mode);
        d.k.restore_limit(saved);
        if hit {
            assert!(matches!(outcome, Ok(true)));
        } else {
            assert!(matches!(outcome, Err(KErr::Abort)));
        }
        assert_eq!(d.k.depth, 0);
    }

    // A second premise must coexist with the first, even after a graph
    // handoff. Neither annotation changes the application's identity.
    assert!(a < b);
    assert!(!d.h.equal_pairs[0].contains_key(&(a, b)));
    assert!(d.equal(a, b, Compared::NonProof).unwrap());
    assert!(d.h.equal_pairs[1].contains_key(&(a, b)));
    assert_eq!(d.whnf(b).unwrap(), b);
    assert!(d.finish(Ok(()), 0).unwrap());
    d.restore_graph().unwrap();
    assert_eq!(d.apps(f, &[p, y]).unwrap(), b);
    for mode in [Compared::Types, Compared::NonProof, Compared::Terms] {
        d.k.limit_total(d.k.steps + 1);
        let result = d.equal(b, a, mode);
        d.k.restore_limit(saved);
        if mode == Compared::Terms {
            assert!(matches!(result, Err(KErr::Abort)));
        } else {
            assert!(result.unwrap());
        }
    }

    // An equivalent diamond with 2^24 occurrences and a linear allowance.
    // Each branch repeats the preceding nonidentical equation. A different
    // fresh local of exactly the same type must stay distinguishable.
    let shape = d.eval(binary, 0, NONE).unwrap();
    d.infer(shape).unwrap();
    let join = d.fresh(shape).unwrap();
    let alt = d.fresh(shape).unwrap();
    let (mut lhs, mut rhs) = (a, b);
    const HEIGHT: u64 = 24;
    for _ in 0..HEIGHT {
        lhs = d.apps(join, &[lhs, lhs]).unwrap();
        rhs = d.apps(join, &[rhs, rhs]).unwrap();
    }
    d.check(lhs, sort).unwrap();
    d.check(rhs, sort).unwrap();
    d.k.limit_total(d.k.steps + 32 * HEIGHT);
    assert!(d.equal(lhs, rhs, Compared::Types).unwrap());
    d.k.restore_limit(saved);
    let (_, args) = d.parts(rhs);
    let different_local = d.apps_from(alt, args).unwrap();
    d.check(different_local, sort).unwrap();
    assert!(!d.equal(lhs, different_local, Compared::Types).unwrap());

    // The identical body under Fun and Pi has different meanings.
    let id = d.eval(ident, 0, NONE).unwrap();
    let fun = d.infer(id).unwrap();
    let pi = d.eval(endo, 0, NONE).unwrap();
    let other = d.eval(different, 0, NONE).unwrap();
    d.infer(pi).unwrap();
    d.infer(other).unwrap();
    let pair = (fun.min(pi), fun.max(pi));
    let owner = pair.1;
    assert_eq!(d.core(owner).unwrap(), owner);
    let prior_ty = d.info(owner).ty();
    assert!(d.equal(fun, pi, Compared::Types).unwrap());
    assert_eq!(d.info(owner).reduction, TYPED_BIT | (pair.0 << 2));
    assert!(!d.h.equal_pairs[0].contains_key(&pair));
    assert!(binder_owner((1 << 29) - 1, d.node(owner)));
    assert!(!binder_owner(1 << 29, d.node(owner)));
    assert!(!d.confirmed(pair, 2));
    assert_eq!(d.core(owner).unwrap(), owner);
    assert_eq!(d.delta(owner).unwrap(), None);
    assert_eq!(d.whnf(owner).unwrap(), owner);
    assert_eq!(d.info(owner).ty(), prior_ty);
    // A second comparison premise must go into the spill map.
    assert!(d.equal(pi, fun, Compared::Terms).unwrap());
    assert!(d.h.equal_pairs[2].contains_key(&pair));
    assert!(d.finish(Ok(()), 0).unwrap());
    d.restore_graph().unwrap();
    for mode in [Compared::Types, Compared::Terms] {
        d.k.limit_total(d.k.steps + 1);
        assert!(d.equal(pi, fun, mode).unwrap());
        d.k.restore_limit(saved);
    }
    assert!(!d.confirmed(pair, 1));
    assert!(!d.equal(fun, other, Compared::Types).unwrap());

    // Under p : Prop, (fun q : Prop => p) differs from the identity.
    // The common local must avoid p even after intervening domains.
    let captured = d.push(0, p).unwrap();
    let fixed = d.eval(constant, captured, NONE).unwrap();
    let mark = d.next_local;
    d.check(fixed, pi).unwrap();
    assert_eq!(d.next_local, mark);
    d.k.limit_total(d.k.steps + 1);
    assert!(matches!(
        d.equal(fixed, id, Compared::Terms),
        Err(KErr::Abort)
    ));
    d.k.restore_limit(saved);
    assert_eq!(d.next_local, mark);
    assert!(!d.equal(fixed, id, Compared::Terms).unwrap());
    assert_eq!(d.next_local, mark);

    let g = d.fresh(pi).unwrap();
    let h = d.fresh(pi).unwrap();
    let alias = d.mk(Node::Ascribed(pi, g)).unwrap();
    let e = d.push(0, g).unwrap();
    let lam = d.eval(expanded, e, NONE).unwrap();
    d.check(lam, pi).unwrap();
    assert!(d.equal(g, lam, Compared::Terms).unwrap());
    assert!(g < lam);
    assert_eq!(d.info(lam).reduction, TYPED_BIT | (g << 2) | 2);
    assert_eq!(d.delta(lam).unwrap(), None);
    assert_eq!(d.whnf(lam).unwrap(), lam);
    // A second smaller operand with the same premise must spill.
    assert!(alias < lam);
    assert!(d.equal(lam, alias, Compared::Terms).unwrap());
    assert!(d.h.equal_pairs[2].contains_key(&(alias, lam)));
    assert_eq!(d.info(lam).reduction, TYPED_BIT | (g << 2) | 2);
    assert!(d.finish(Ok(()), 0).unwrap());
    d.restore_graph().unwrap();
    for operand in [g, alias] {
        d.k.limit_total(d.k.steps + 1);
        assert!(d.equal(operand, lam, Compared::Terms).unwrap());
        d.k.restore_limit(saved);
    }
    assert!(!d.equal(h, lam, Compared::Terms).unwrap());

    // g (h p) and g (h slow) have the same non-proof local heads.
    // The operand needs more work than either speculative allowance.
    // Changing p to q must still invalidate the equation.
    let mut slow = p;
    for _ in 0..=8 * ARGS_BUDGET {
        slow = d.mk(Node::Ascribed(sort, slow)).unwrap();
    }
    let [left, right, wrong] = [p, slow, q].map(|arg| {
        let inner = d.apps(h, &[arg]).unwrap();
        d.apps(g, &[inner]).unwrap()
    });
    d.require_type_equal(left, right).unwrap();
    assert!(d.require_type_equal(left, wrong).is_err());
    assert_eq!(d.info(left).ty(), NONE);
    assert_eq!(d.k.depth, 0);
    let bytes = d.reserved;
    drop(d);
    k.b.release(bytes).unwrap();
}

#[cfg(test)]
#[test]
fn data_results_require_universal_positivity() {
    use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};
    use crate::syntax::names::Component;
    let mut b = Budget::new();
    let mut names = Names::new(&mut b).unwrap();
    let n = NameId::ANONYMOUS;
    let [u, f, g] =
        ["u", "F", "G"].map(|name| names.append(n, Component::String(name), &mut b).unwrap());
    let mut levels = Levels::new(&mut b).unwrap();
    let l = levels.append(LevelKind::Param(u), &names, &mut b).unwrap();
    let high = levels.append(LevelKind::Succ(l), &names, &mut b).unwrap();
    let mut exprs = Expressions::default();
    let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
    let p = push(Sort(LevelId::ZERO));
    let low = push(Sort(l));
    let upper = push(Sort(high));
    let x = push(Bound(0));
    let h = push(Bound(1));
    let hx = push(App(h, x));
    let us = [l];
    let named = [f, g].map(|sym| push(Constant(sym, &us)));
    let result = named.map(|family| {
        let fx = push(App(family, x));
        push(Pi(n, p, fx, Explicit))
    });
    let families = [low, upper].map(|sort| push(Pi(n, p, sort, Explicit)));
    let bound = families.map(|family| {
        let applied = push(Pi(n, p, hx, Explicit));
        push(Pi(n, family, applied, Explicit))
    });
    let mut env = Environment::default();
    for (name, ty) in [(f, families[0]), (g, families[1])] {
        env.publish_validated(
            &Request {
                kind: Kind::Axiom,
                name,
                parameters: &[u],
                ty,
                value: None,
                all: &[],
                safety: Safety::Safe,
                hint: None,
            },
            &names,
            &mut b,
        )
        .unwrap();
    }
    let scope = super::super::Scope {
        formation: None,
        parameters: &[u],
        before: env.len(),
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let stack = StackRange::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
    k.init().unwrap();
    let mut d = Dag::new(&mut k);
    // F.{0} x can be Prop. G.{u} x lives strictly above Prop for any u.
    assert_eq!(d.nonproof_result(Some(result[0])).unwrap(), 0);
    assert_eq!(d.nonproof_result(Some(result[1])).unwrap(), 2);
    assert_eq!(d.nonproof_result(Some(bound[0])).unwrap(), 0);
    assert_eq!(d.nonproof_result(Some(bound[1])).unwrap(), 3);
    assert_eq!(d.nonproof_result(Some(low)).unwrap(), 1);
    assert_eq!(d.nonproof_result(None).unwrap(), 0);
    assert!(d.finish(Ok(()), 0).unwrap());
}

#[cfg(test)]
#[test]
fn resume_only_the_exact_interrupted_argument_pair() {
    with_empty(|d| {
        let p = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let t = d.infer(p).unwrap();
        let proxy = d.mk(Node::Ascribed(t, p)).unwrap();
        let head = d.fresh(t).unwrap();
        let span = |d: &mut Dag<'_, '_, '_, '_>, first, last| {
            let mut args = [p; 64];
            args[0] = first;
            args[63] = last;
            let app = d.apps(head, &args).unwrap();
            d.parts(app).1
        };
        let x = span(d, p, p);
        let y = span(d, p, proxy);
        let other = span(d, t, proxy);
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 64);
        assert!(matches!(d.conv_span(x, y), Err(KErr::Abort)));
        d.k.restore_limit(saved);
        assert!(!d.conv_span(x, other).unwrap());
        d.k.limit_total(d.k.steps + 16);
        assert!(d.conv_span(x, y).unwrap());
        d.k.restore_limit(saved);
    })
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn a_lower_regular_wrapper_can_reveal_the_other_head() {
    let fixture = include_str!("../../../../../tests/recursor_fields.ndjson");
    let (prefix, _) = fixture.split_once(r#"{"in":43,"#).unwrap();
    // f := fun x => high, pass := fun g x => g x.
    let input = prefix.to_owned()
        + r#"{"in":43,"str":{"pre":0,"str":"f"}}
{"in":44,"str":{"pre":0,"str":"pass"}}
{"in":45,"str":{"pre":0,"str":"test"}}
{"ie":135,"lam":{"binderInfo":"default","name":0,"type":3,"body":5}}
{"def":{"all":[43],"hints":{"regular":9},"levelParams":[],"name":43,"safety":"safe","type":29,"value":135}}
{"ie":136,"const":{"name":43,"us":[]}}
{"ie":137,"forallE":{"binderInfo":"default","name":0,"type":29,"body":29}}
{"ie":138,"app":{"fn":4,"arg":8}}
{"ie":139,"lam":{"binderInfo":"default","name":0,"type":3,"body":138}}
{"ie":140,"lam":{"binderInfo":"default","name":0,"type":29,"body":139}}
{"def":{"all":[44],"hints":{"regular":1},"levelParams":[],"name":44,"safety":"safe","type":137,"value":140}}
{"ie":141,"const":{"name":44,"us":[]}}
{"ie":142,"app":{"fn":26,"arg":9}}
{"thm":{"all":[45],"levelParams":[],"name":45,"type":142,"value":133}}
"#;
    for reverse in [false, true] {
        reduce::with_projection_fixture(&input, [136, 141, 9], |d, [f, pass, low]| {
            let direct = d.apps(f, &[low]).unwrap();
            let partial = d.apps(pass, &[f]).unwrap();
            let wrapped = d.apps(partial, &[low]).unwrap();
            assert!(!d.forwards_head(partial).unwrap());
            assert!(!d.forwards_head(direct).unwrap());
            assert!(d.forwards_head(wrapped).unwrap());
            let (x, y) = if reverse {
                (wrapped, direct)
            } else {
                (direct, wrapped)
            };
            assert!(d.equal(x, y, Compared::NonProof).unwrap());
            assert_eq!(d.cached_delta(direct), NONE);
            assert_eq!(d.cached_delta(wrapped), direct);
        });
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn demanded_field_equality_skips_the_rest_of_the_record() {
    let fixture = include_str!("../../../../../tests/recursor_fields.ndjson");
    let (prefix, _) = fixture.split_once(r#"{"in":43,"#).unwrap();
    let input = prefix.to_owned()
        + r#"{"in":43,"str":{"pre":0,"str":"first"}}
{"in":44,"str":{"pre":0,"str":"test"}}
{"ie":135,"forallE":{"binderInfo":"default","name":0,"type":83,"body":3}}
{"ie":136,"proj":{"idx":0,"struct":8,"typeName":29}}
{"ie":137,"lam":{"binderInfo":"default","name":0,"type":83,"body":136}}
{"def":{"all":[43],"hints":"abbrev","levelParams":[],"name":43,"safety":"safe","type":135,"value":137}}
{"ie":138,"const":{"name":43,"us":[]}}
{"ie":139,"app":{"fn":26,"arg":9}}
{"thm":{"all":[44],"levelParams":[],"name":44,"type":139,"value":133}}
"#;
    reduce::with_projection_fixture(
        &input,
        [138, 90, 3, 5, 9],
        |d, [first, make, ty, hi, lo]| {
            let mut slow = lo;
            for _ in 0..4096 {
                slow = d.mk(Node::Ascribed(ty, slow)).unwrap();
            }
            let [a, b, c] = [[hi, hi], [hi, slow], [lo, hi]].map(|fields| {
                let pair = d.apps(make, &fields).unwrap();
                d.apps(first, &[pair]).unwrap()
            });
            d.finishing = true;
            d.k.limit_total(d.k.steps + 1024);
            assert!(d.equal(a, b, Compared::NonProof).unwrap());
            assert!(!d.equal(a, c, Compared::NonProof).unwrap());
        },
    );
}
