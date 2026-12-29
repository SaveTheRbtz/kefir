//! A failed conversion is inconclusive. A negative judgment requires a
//! witness in the normal forms of two independently well-typed operands.
use super::*;

impl Dag<'_, '_, '_, '_> {
    // Only a typing obligation may consume a negative. Congruence, including
    // optional comparisons of partially unfolded heads, stays positive-only.
    #[inline]
    pub(super) fn verify_equal(&mut self, a: Id, b: Id) -> R<()> {
        match self.require_type_equal(a, b) {
            Err(KErr::Unsupported | KErr::LiteralArithmetic) if self.apart(a, b, true)? => {
                Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
            }
            other => other,
        }
    }

    // A head is rigid only when no further computation can change it.
    // For a stuck eliminator follow its major to a neutral variable or
    // opaque constant. A failed K probe alone is never such evidence.
    pub(super) fn rigid(&mut self, term: Id) -> R<bool> {
        self.rigid_head(term, false)
    }

    // In 3.1 an opaque proof can compare equal to a constructor even
    // though only the latter computes. Follow the entire major chain.
    // Require an eigenvariable at its end, except when the two stuck
    // eliminators disagree in their mandatory prefix.
    fn rigid_head(&mut self, mut term: Id, paired: bool) -> R<bool> {
        let legacy = self.k.levels.profile() == crate::check::rules::RuleProfile::LeanExport310;
        let mut root = true;
        let mut proof = false;
        loop {
            let (h, args) = self.parts(term);
            let next = match self.node(h) {
                Node::Var(..) | Node::Inherited(..) => return Ok(true),
                Node::Sort(_) | Node::Pi(..) | Node::Fun(..) => return Ok(root),
                Node::Proj(_, _, x) => x,
                Node::Const(c, _) => match self.k.const_view(c)?.body {
                    Body::Plain { delta, .. } => return Ok(delta.is_none() && (!proof || paired)),
                    Body::Ind(_)
                    | Body::Ctor(_)
                    | Body::Quot(QuotientRole::Type | QuotientRole::Constructor) => {
                        return Ok(root);
                    }
                    Body::Quot(role) => {
                        let at = if role == QuotientRole::Lift { 5 } else { 4 };
                        if args.len <= at {
                            return Ok(root);
                        }
                        proof |= legacy;
                        self.arg(args, at)
                    }
                    Body::Rec(rec) => {
                        let at = rec
                            .common
                            .checked_add(rec.nidx)
                            .ok_or(ResourceError::Counter)?;
                        if args.len <= at {
                            return Ok(root);
                        }
                        if rec.eta {
                            return Ok(false);
                        }
                        let major = self.arg(args, at);
                        proof |= legacy && !rec.k && !rec.data_major;
                        // A restored helper may eliminate a neutral record
                        // by congruence even when its own eta flag is clear.
                        if !rec.k && rec.nidx == 0 && self.major_prefix(major, rec)?.is_some() {
                            return Ok(false);
                        }
                        if rec.k {
                            let Some((ty, _, ctor, _)) = self.major_prefix(major, rec)? else {
                                return Ok(false);
                            };
                            let candidate = self.known(ctor)?;
                            if !self.apart(ty, candidate, true)? {
                                return Ok(false);
                            }
                            if !rec.data_major {
                                return self.conv_prop(ty);
                            }
                        }
                        major
                    }
                },
                _ => return Ok(false),
            };
            self.k.step()?;
            term = self.whnf(next)?;
            root = false;
        }
    }

    fn apart(&mut self, a: Id, b: Id, types: bool) -> R<bool> {
        if a == b {
            return Ok(false);
        }
        self.k.enter()?;
        let mark = self.next_local;
        let result = self.apart_inner(a, b, types);
        self.next_local = mark;
        self.k.leave();
        result
    }

    // A positive literal to a natural power cannot be zero, even
    // when storing all digits would exceed the literal backend's range.
    fn power_not_zero(&mut self, a: Id, b: Id) -> R<bool> {
        let (h, xs) = self.parts(a);
        let Node::Const(c, 0) = self.node(h) else {
            return Ok(false);
        };
        if xs.len != 2
            || self.k.natop(c)? != Some(Operation::Pow)
            || !matches!(self.node(b), Node::Small(0, 0))
        {
            return Ok(false);
        }
        let Some(base) = self.natural_operand(self.arg(xs, 0))? else {
            return Ok(false);
        };
        Ok(
            self.natural_order(base, b)?.is_gt()
                && self.natural_operand(self.arg(xs, 1))?.is_some(),
        )
    }

    // Stop at the first addition on the path already exposed in conversion.
    // Cancellation is injective for a fixed left operand and numeric offsets.
    fn sum(&mut self, mut t: Id) -> R<Option<Args>> {
        loop {
            let w = self.core(t)?;
            if self.addition(w)? {
                return Ok(Some(self.parts(w).1));
            }
            t = self.cached_delta(w);
            if t == NONE {
                return Ok(None);
            }
            self.k.step()?;
        }
    }

    fn apart_inner(&mut self, a: Id, b: Id, types: bool) -> R<bool> {
        if !types {
            let ta = self.known(a)?;
            let tb = self.known(b)?;
            if !self.equal(ta, tb, Compared::Types)? || self.conv_prop(ta)? {
                return Ok(false);
            }
            // Compare functions extensionally. A constructor and a neutral
            // record can be equal by eta, including two field-free records.
            let legacy = self.k.levels.profile() == crate::check::rules::RuleProfile::LeanExport310;
            let ty = self.whnf(ta)?;
            let (h, args) = self.parts(ty);
            match self.node(h) {
                Node::Pi(d, _) | Node::Fun(d, _) => {
                    // Mirror conv_eta and conv_structure. In 3.1 a lambda
                    // must be present to compare functions by application.
                    if legacy {
                        let (x, y) = (self.whnf(a)?, self.whnf(b)?);
                        if !matches!(self.node(x), Node::Lam(..))
                            && !matches!(self.node(y), Node::Lam(..))
                        {
                            return self.rigid_difference(x, y);
                        }
                    }
                    let x = self.fresh(d)?;
                    let u = self.apps(a, &[x])?;
                    let v = self.apps(b, &[x])?;
                    return self.apart(u, v, false);
                }
                Node::Const(c, _) => {
                    if let Some((nat, _, succ)) = self.k.nat_ctors()?
                        && c == nat
                    {
                        if let Some(xs) = self.sum(a)?
                            && let Some(ys) = self.sum(b)?
                            && self.arg(xs, 0) == self.arg(ys, 0)
                            && let Some(x) = self.natural_operand(self.arg(xs, 1))?
                            && let Some(y) = self.natural_operand(self.arg(ys, 1))?
                        {
                            return Ok(!self.natural_order(x, y)?.is_eq());
                        }
                        if self.power_not_zero(a, b)? || self.power_not_zero(b, a)? {
                            return Ok(true);
                        }
                        match (self.natural_operand(a)?, self.natural_operand(b)?) {
                            (Some(x), Some(y)) => return Ok(!self.natural_order(x, y)?.is_eq()),
                            (x, y) if x.is_some() || y.is_some() => {
                                let blocked = self.whnf(if x.is_none() { a } else { b })?;
                                let (head, _) = self.parts(blocked);
                                if matches!(self.node(head),Node::Const(i,_) if i==succ) {
                                    return Ok(false);
                                }
                                return self.rigid(blocked);
                            }
                            _ => {}
                        }
                    }
                    if let Some(ind) = self.k.const_view(c)?.ind()
                        && ind.permissions.has_eta()
                        && ind.nidx == 0
                        && args.len == ind.nparams
                    {
                        if !ind.permissions.has_projections() {
                            return Ok(false);
                        }
                        let [rule] = ind.ctors.rule_slice(self.k.env)? else {
                            return Ok(false);
                        };
                        let count = rule.num_fields;
                        // Likewise 3.1 projects a nonempty record only
                        // against a fully applied constructor.
                        if legacy && count != 0 {
                            let (x, y) = (self.whnf(a)?, self.whnf(b)?);
                            let family = self.k.const_view(c)?.canon;
                            let arity = ind
                                .nparams
                                .checked_add(count)
                                .ok_or(ResourceError::Counter)?;
                            if self.record_fields(x, family, arity)?.is_none()
                                && self.record_fields(y, family, arity)?.is_none()
                            {
                                return self.rigid_difference(x, y);
                            }
                        }
                        for i in 0..count {
                            let x = self.mk(Node::Proj(c, i, a))?;
                            let y = self.mk(Node::Proj(c, i, b))?;
                            if self.apart(x, y, false)? {
                                return Ok(true);
                            }
                        }
                        return Ok(false);
                    }
                }
                Node::Sort(_) | Node::Var(..) | Node::Inherited(..) => {}
                _ => return Ok(false),
            }
        }
        let a = self.whnf(a)?;
        let b = self.whnf(b)?;
        self.rigid_difference(a, b)
    }

    fn rigid_difference(&mut self, a: Id, b: Id) -> R<bool> {
        if a == b {
            return Ok(false);
        }
        let (f, xs) = self.parts(a);
        let (g, ys) = self.parts(b);
        let mut end = xs.len;
        if f == g
            && xs.len == ys.len
            && let Node::Const(c, _) = self.node(f)
            && self.k.levels.profile() == crate::check::rules::RuleProfile::LeanExport310
        {
            end = end.min(match self.k.const_view(c)?.body {
                Body::Rec(rec) if !rec.k && !rec.data_major => rec
                    .common
                    .checked_add(rec.nidx)
                    .ok_or(ResourceError::Counter)?,
                Body::Quot(QuotientRole::Lift) => 5,
                Body::Quot(QuotientRole::Induction) => 4,
                _ => end,
            });
        }
        let paired = end < xs.len;
        // The major itself can witness a difference only if it is
        // data. The recursive terms judgment first excludes proofs.
        if paired {
            end += 1;
        }
        if !self.rigid_head(a, paired)? || !self.rigid_head(b, paired)? {
            return Ok(false);
        }
        match (self.node(f), self.node(g)) {
            // The local's type can have distinct graph representations.
            // Its slot alone still denotes the same active assumption.
            (Node::Var(i, _), Node::Var(j, _)) if i == j && i >= Self::FIRST_FREE => {
                return Ok(false);
            }
            (Node::Sort(l), Node::Sort(m)) => return Ok(!self.k.level_eq(l, m)?),
            (Node::Pi(x, _) | Node::Fun(x, _), Node::Pi(y, _) | Node::Fun(y, _)) => {
                if !self.equal(x, y, Compared::Types)? {
                    return self.apart(x, y, true);
                }
                let v = self.fresh(x)?;
                let l = self.inst(a, v)?;
                let r = self.inst(b, v)?;
                return self.apart(l, r, true);
            }
            (Node::Const(i, l), Node::Const(j, m)) if i == j && !self.k.same_levels(l, m)? => {
                return Ok(true);
            }
            (Node::Const(i, _), Node::Const(j, _)) if i == j => {}
            (Node::Proj(c, i, x), Node::Proj(d, j, y)) if f != g => {
                // An eta field of a record can itself be a proof or a
                // singleton. Both cases were discharged above. Require
                // distinct, uninstantiated local subjects for this witness.
                let (x, y) = (self.whnf(x)?, self.whnf(y)?);
                if c != d
                    || i != j
                    || (x != y
                        && matches!((self.node(x), self.node(y)), (Node::Var(a,_), Node::Var(b,_)) if a != b))
                {
                    return Ok(true);
                }
                // Otherwise the subjects may coincide. A distinct
                // argument to the stuck projections still suffices.
            }
            _ if f != g => return Ok(true),
            _ => {}
        }
        // Type equality of two applications of the same rigid symbol
        // requires equality of every relevant operand at its own domain.
        if xs.len != ys.len {
            return Ok(false);
        }
        self.k.steps_by(u64::from(end))?;
        for i in 0..end {
            if self.apart(self.arg(xs, i), self.arg(ys, i), false)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
