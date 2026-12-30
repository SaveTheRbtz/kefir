//! Head reduction of immutable, unreduced syntax. Memo fields are never used
//! for type authorization. Successful steps keep every application's raw form.
use super::*;

use super::descent::Descent;

mod powers;

impl Args {
    #[inline]
    pub(super) fn after(self, n: u32) -> Self {
        debug_assert!(n <= self.len);
        Self {
            start: self.start + n,
            len: self.len - n,
        }
    }
    #[inline]
    pub(super) fn take(self, n: u32) -> Self {
        debug_assert!(n <= self.len);
        Self {
            start: self.start,
            len: n,
        }
    }
}

impl<'w> Dag<'_, '_, 'w, '_> {
    #[inline]
    pub(super) fn reduced(&mut self) -> R<()> {
        self.k.b.observe(crate::resource::Event::Reductions, 1);
        if self.k.checked_context.is_some() {
            self.k.formation_path = self.k.formation_path.after_reduction()?;
        }
        Ok(())
    }

    #[inline]
    pub(super) fn whnf(&mut self, t: Id) -> R<Id> {
        use crate::resource::Event;
        self.k.b.observe(Event::NormalizationCacheProbes, 1);
        let v = self.info(t).normal();
        if v != NONE {
            self.k.b.observe(Event::NormalizationCacheHits, 1);
            return Ok(v);
        }
        self.k.enter()?;
        let start_steps = self.k.steps;
        let (mut cur, mut hops) = match self.frame() {
            Some(&Frame::Reduce {
                root,
                current,
                hops,
            }) if root == t => (current, hops),
            _ => (t, 0),
        };
        let r = (|| -> R<Id> {
            loop {
                let v = self.info(cur).normal();
                if v != NONE {
                    return Ok(v);
                }
                let h = self.core(cur)?;
                if matches!(self.descent, Descent::Found { .. })
                    && let Some(next) = self.descend(h)?
                {
                    cur = next;
                    continue;
                }
                let Some(next) = self.delta(h)? else {
                    return Ok(h);
                };
                self.k.step()?;
                if next == cur {
                    return no();
                }
                hops += 1;
                cur = next;
            }
        })();
        let checkpoint = if matches!(r, Err(KErr::Abort)) && cur != t {
            self.suspend(Frame::Reduce {
                root: t,
                current: cur,
                hops,
            })
        } else {
            Ok(())
        };
        self.k.leave();
        checkpoint?;
        let result = r?;
        if hops > 1 {
            self.remember_path(t, result, hops)?;
        }
        // Only a direct request replaces the program with its WHNF.
        self.info_mut(t).whnf = result;
        self.k.b.observe(Event::NormalizationCacheInsertions, 1);
        if matches!(self.descent, Descent::Seeking) && self.k.steps - start_steps > ARGS_BUDGET {
            self.try_descent(t)?;
        }
        Ok(result)
    }
    // The first walk already linked reduced heads to their unfoldings.
    // Follow only those completed links after success. A cascade of demands
    // for suffixes of the same alias chain can now share its final answer.
    // Never overwrite a substitution program or allocate a second worklist.
    #[inline(never)]
    fn remember_path(&mut self, mut t: Id, result: Id, hops: u64) -> R<()> {
        self.k.steps_by(hops - 1)?;
        for _ in 1..hops {
            let core = self.info(t).core(t);
            if core == NONE {
                break;
            }
            let next = self.cached_delta(core);
            if next == NONE {
                break;
            }
            let vacant = self.info(next).whnf == NONE;
            cache_event!(AliasPath, lookup(vacant));
            if vacant {
                self.info_mut(next).whnf = result;
            }
            t = next;
        }
        Ok(())
    }

    pub(super) fn delta(&mut self, t: Id) -> R<Option<Id>> {
        let old = self.cached_delta(t);
        if old != NONE {
            return Ok(Some(old));
        }
        let (h, args) = self.parts(t);
        let Node::Const(ci, li) = self.node(h) else {
            return Ok(None);
        };
        let info = self.k.const_view(ci)?;
        if info.delta().is_none() {
            return Ok(None);
        }
        let Some(body) = info.value() else {
            return Ok(None);
        };
        self.k.step()?;
        // Certified binary arithmetic is an alternative to unfolding a
        // definition. Keep its raw call visible until delta chooses this
        // side: the other head may expose the same call, in which case
        // congruence needs no recursive evaluation of the operands.
        let result = if li == 0
            && args.len == 2
            && let Some(x) = self.nat_binary(ci, args)?
        {
            x
        } else if args.len != 0
            && let Some((_, inner)) = self
                .k
                .exprs
                .get(body, self.k.b)?
                .lambda_operands(self.k.exprs, self.k.b)?
        {
            self.k.enter()?;
            let x = self.named_beta(
                h,
                Scope {
                    body: inner,
                    env: 0,
                    li,
                },
                args,
            );
            self.k.leave();
            x?
        } else {
            let value = self.eval(body, 0, li)?;
            self.apps_from(value, args)?
        };
        if result == t {
            return no();
        }
        self.reduced()?;
        if self.info(t).reduction == t {
            self.info_mut(t).reduction = TYPED_BIT | result;
        }
        Ok(Some(result))
    }
    #[inline]
    pub(super) fn core(&mut self, t: Id) -> R<Id> {
        let saved = self.info(t).core(t);
        if saved != NONE {
            return Ok(saved);
        }
        self.head_loop(t)
    }
    // A field can be read from an exposed constructor without normalizing
    // any of its arguments. Both projection paths use the same family,
    // parameter offset and bounds checks.
    #[inline]
    fn constructor_field(&mut self, sci: u32, i: u32, w: Id) -> R<Option<Id>> {
        let (ctor, fields) = self.parts(w);
        let Node::Const(c, _) = self.node(ctor) else {
            return Ok(None);
        };
        let Some((family, _)) = self.k.const_view(c)?.ctor() else {
            return Ok(None);
        };
        let ty = self.k.const_view(sci)?;
        if ty.canon != family {
            return Ok(None);
        }
        let Some(ind) = ty.ind() else { return no() };
        let field = ind.nparams.checked_add(i).ok_or(ResourceError::Counter)?;
        if field >= fields.len {
            return no();
        }
        Ok(Some(self.arg(fields, field)))
    }

    // Only a typed substitution can discard the projection. A source
    // occurrence still needs the subject, including its unselected fields,
    // for verification. Never force a subject just to try this shortcut.
    #[inline(never)]
    pub(super) fn template_projection(&mut self, sci: u32, i: u32, x: Id) -> R<Id> {
        let w = self.info(x).normal();
        let result = self.constructor_field(sci, i, if w == NONE { x } else { w })?;
        cache_event!(DagVisibleField, lookup(result.is_some()));
        if let Some(value) = result {
            self.k.step()?;
            return Ok(value);
        }
        self.mk(Node::Proj(sci, i, x))
    }

    // A definition returning a literal constructor can supply exactly
    // the demanded field. Leave the original subject, all its typing
    // obligations and its normal form untouched.
    #[inline(never)]
    fn demand_field(&mut self, sci: u32, field: u32, x: Id) -> R<Option<Id>> {
        let (head, args) = self.parts(x);
        let Node::Const(ci, li) = self.node(head) else {
            return Ok(None);
        };
        let info = self.k.const_view(ci)?;
        if args.len > u32::BITS || li == NONE || info.delta().is_none() {
            return Ok(None);
        }
        let Some(root) = info.value() else {
            return Ok(None);
        };
        self.k.step()?;
        let Some(body) = self.link_field(root, args.len, sci, field)? else {
            return Ok(None);
        };
        let row = self.k.exprs.get(body, self.k.b)?;
        let depth = row.loose_range();
        if depth > args.len || row.has_free() {
            return Ok(None);
        }
        self.k.step()?;
        if let Some(i) = row.bound_index() {
            if i >= args.len {
                return Ok(None);
            }
            return Ok(Some(self.arg(args, args.len - 1 - i)));
        }
        if depth == 0 {
            return self.eval(body, 0, li).map(Some);
        }
        let last = self.arg(args, args.len - 1);
        self.open_arguments(row, li, Tail::Span(args), last)
            .map(Some)
    }

    // The constructor must have exactly its parameters and fields.
    // Locate the argument while peeling the spine from right to left.
    // Check the head even after finding the requested operand.
    #[inline(never)]
    fn link_field(
        &mut self,
        mut body: ExprId,
        width: u32,
        sci: u32,
        field: u32,
    ) -> R<Option<ExprId>> {
        let info = self.k.const_view(sci)?;
        let canon = info.canon;
        let Some(ind) = info.ind() else {
            return Ok(None);
        };
        if !ind.permissions.has_projections() || ind.nidx != 0 {
            return Ok(None);
        }
        let [rule] = ind.ctors.rule_slice(self.k.env)? else {
            return Ok(None);
        };
        let Some(count) = ind.nparams.checked_add(rule.num_fields) else {
            return Ok(None);
        };
        if count > MAX_ARITY as u32 || field >= rule.num_fields {
            return Ok(None);
        }
        let index = ind.nparams + field;
        self.k.steps_by(u64::from(width + count) + 1)?;
        for _ in 0..width {
            let row = self.k.exprs.get(body, self.k.b)?;
            let Some((_, inner)) = row.lambda_operands(self.k.exprs, self.k.b)? else {
                return Ok(None);
            };
            body = inner;
        }
        let mut chosen = None;
        for i in (0..count).rev() {
            let row = self.k.exprs.get(body, self.k.b)?;
            let Some((f, a)) = row.application_operands(self.k.b) else {
                return Ok(None);
            };
            if i == index {
                chosen = Some(a);
            }
            body = f;
        }
        let row = self.k.exprs.get(body, self.k.b)?;
        let ExprKind::Constant(name, ls) = row.kind(self.k.exprs, self.k.levels, self.k.b)? else {
            return Ok(None);
        };
        let ctor = self.k.const_info(name)?;
        let info = self.k.const_view(ctor)?;
        if ls.len() != info.params.len()
            || !matches!(info.ctor(), Some((family, _)) if family == canon)
        {
            return Ok(None);
        }
        Ok(chosen)
    }

    // Distinct applications can share a projection head. Remember its
    // selected operand, before applying any suffix or reducing the field.
    // A direct request for the WHNF may replace this hint at any time.
    #[inline]
    fn select_operand(&mut self, h: Id, sci: u32, i: u32, x: Id, applied: bool) -> R<Option<Id>> {
        let old = self.info(h).whnf;
        if old >= TYPED_BIT && old != NONE {
            return Ok(Some(old ^ TYPED_BIT));
        }
        let value = if self.info(x).normal() == NONE
            && self.info(x).reduction == NONE
            && let Some(v) = self.demand_field(sci, i, x)?
        {
            v
        } else {
            let w = self.whnf(x)?;
            let Some(v) = self.constructor_field(sci, i, w)? else {
                return Ok(None);
            };
            v
        };
        if applied && self.info(h).whnf == NONE {
            self.info_mut(h).whnf = TYPED_BIT | value;
        }
        Ok(Some(value))
    }

    #[inline(never)]
    fn head_loop(&mut self, t: Id) -> R<Id> {
        self.k.enter()?;
        let mut cur = t;
        let r = (|| -> R<Id> {
            loop {
                let (h, args) = self.parts(cur);
                let next = match self.node(h) {
                    Node::Ascribed(_, x) => self.apps_from(x, args)?,
                    Node::Let(_, s, _) | Node::InheritedLet(_, s) => {
                        let b = self.eval(s.body, s.env, s.li)?;
                        self.apps_from(b, args)?
                    }
                    Node::Lam(_, s) if args.len != 0 => self.beta(s, args)?,
                    Node::Lit(e) if args.len == 0 => {
                        let Some(value) = self.literal_head(e)? else {
                            return Ok(cur);
                        };
                        value
                    }
                    Node::Proj(sci, i, x) => {
                        let Some(value) = self.select_operand(h, sci, i, x, args.len != 0)? else {
                            return Ok(cur);
                        };
                        self.apps_from(value, args)?
                    }
                    Node::Const(ci, li) if args.len != 0 => {
                        let Some(x) = self.eliminate(h, ci, li, args)? else {
                            return Ok(cur);
                        };
                        x
                    }
                    _ => return Ok(cur),
                };
                self.k.step()?;
                if next == cur {
                    return no();
                }
                self.reduced()?;
                let v = self.info(next).core(next);
                if v != NONE {
                    return Ok(v);
                }
                cur = next;
            }
        })();
        self.k.leave();
        let result = r?;
        // Only after success can we memoize the last uncached head.
        // Preserve any delta link installed by a completed nested call.
        if cur != t && self.info(cur).reduction == NONE {
            self.info_mut(cur).reduction = result;
        }
        self.info_mut(t).reduction = result;
        Ok(result)
    }

    // Direct literal comparisons never request a head. Mixed comparisons,
    // projections and recursors all share this reduction after it completes.
    #[inline(never)]
    fn literal_head(&mut self, e: ExprId) -> R<Option<Id>> {
        let value = match self.literal(e)? {
            ExprKind::Natural(_) => return Ok(None),
            ExprKind::ByteArray(bytes) => {
                let list = self.k.byte_expansion(bytes)?;
                self.list_value(list, bytes.iter().copied().map(u32::from))?
            }
            ExprKind::String(bytes) => {
                let (text, list) = self.k.string_expansion(bytes)?;
                self.list_value(list, text.chars().map(u32::from))?
            }
            _ => return no(),
        };
        Ok(Some(value))
    }

    pub(super) fn literal(&mut self, e: ExprId) -> R<ExprKind<'w>> {
        let exprs = self.k.exprs;
        Ok(exprs
            .get(e, self.k.b)?
            .kind(exprs, self.k.levels, self.k.b)?)
    }

    fn list_value(
        &mut self,
        list: super::super::constants::ListLiteral,
        values: impl DoubleEndedIterator<Item = u32>,
    ) -> R<Id> {
        let ty = self.mk(Node::Const(list.element, 0))?;
        let of_nat = self.mk(Node::Const(list.convert, 0))?;
        let nil = self.mk(Node::Const(list.nil.0, list.nil.1))?;
        let cons = self.mk(Node::Const(list.cons.0, list.cons.1))?;
        let mut tail = self.apps(nil, &[ty])?;
        for scalar in values.rev() {
            self.k.step()?;
            let n = self.small(u64::from(scalar))?;
            let elem = self.apps(of_nat, &[n])?;
            tail = self.apps(cons, &[ty, elem, tail])?;
        }
        if let Some((ci, li)) = list.array {
            let array = self.mk(Node::Const(ci, li))?;
            tail = self.apps(array, &[ty, tail])?;
        }
        let wrap = self.mk(Node::Const(list.wrap, 0))?;
        self.apps(wrap, &[tail])
    }

    // Applied lambdas already have well-typed inputs. Evaluate the
    // substituted body once at the end of a syntactic lambda sequence.
    pub(super) fn beta(&mut self, s: Scope, args: Args) -> R<Id> {
        debug_assert_ne!(args.len, 0);
        let (value, used) =
            self.apply_binders(s, args.len as usize, |d, i, _| Ok(d.arg(args, i as u32)))?;
        self.apps_from(value, args.after(used as u32))
    }
    // Only validated constructor matches or the two quotient eliminators
    // may reduce here. All other cases remain stuck, including a neutral
    // major of a K-like family (which may require a separate typed proof).
    fn rec_edge(&mut self, h: Id, common: Args, child: Id) -> R<Id> {
        if common.len <= 8 {
            let mut call = [0; 9];
            let n = common.len as usize;
            call[..n].copy_from_slice(self.slice(common));
            call[n] = child;
            self.apps(h, &call[..=n])
        } else {
            let prefix = self.apps_from(h, common)?;
            self.apps(prefix, &[child])
        }
    }
    // A recursor branch receives the constructor fields followed by
    // the induction hypothesis. Construct the recursive call only when
    // the branch needs it, including an unsaturated branch that forwards
    // the suffix. Major reduction obeys the enclosing work limits.
    fn recursive_branch(
        &mut self,
        m: Id,
        fields: &[Id],
        extra: Args,
        h: Id,
        common: Args,
        child: Id,
    ) -> R<Id> {
        let (result, used) = if let Node::Lam(_, s) = self.node(m) {
            self.k.enter()?;
            let res = self.apply_binders(s, fields.len() + 1, |d, i, row| {
                if i < fields.len() {
                    return Ok(fields[i]);
                }
                if row.ignores_innermost_binder() {
                    return Ok(0);
                }
                d.rec_edge(h, common, child)
            });
            self.k.leave();
            res?
        } else {
            (m, 0)
        };
        if used > fields.len() {
            return self.apps_from(result, extra);
        }
        let mut rest = [0; 9];
        let n = fields.len() - used;
        rest[..n].copy_from_slice(&fields[used..]);
        rest[n] = self.rec_edge(h, common, child)?;
        let value = self.apps(result, &rest[..=n])?;
        self.apps_from(value, extra)
    }
    fn branch(&mut self, m: Id, fields: &[Id], extra: Args) -> R<Id> {
        let result = if !fields.is_empty()
            && let Node::Lam(_, scope) = self.node(m)
        {
            self.k.enter()?;
            let call = self.template_call(scope, fields);
            self.k.leave();
            call?
        } else {
            self.apps(m, fields)?
        };
        self.apps_from(result, extra)
    }

    // A successor consumes the same charged recursor step whether its
    // major is a constructor or a literal. Only demand for the recursive
    // argument can cause another step. The enclosing probe and declaration
    // deadlines bound that work, including work between successive calls.
    pub(super) fn predecessor(&mut self, major: Id) -> R<Id> {
        match self.node(major) {
            Node::Small(0, 0) => no(),
            Node::Small(lo, hi) => self.small((u64::from(lo) | (u64::from(hi) << 32)) - 1),
            Node::Lit(_) | Node::Wide(_) => {
                let one = self.small(1)?;
                self.arithmetic(Operation::Sub, major, one)
            }
            _ => no(),
        }
    }

    fn eliminate(&mut self, h: Id, ci: u32, li: u32, args: Args) -> R<Option<Id>> {
        match self.k.const_view(ci)?.body {
            Body::Rec(rec) => {
                let at = rec
                    .common
                    .checked_add(rec.nidx)
                    .ok_or(ResourceError::Counter)?;
                if at >= args.len {
                    return Ok(None);
                }
                let renovation = matches!(
                    self.k.levels.profile(),
                    crate::check::rules::RuleProfile::LeanExport320
                );
                if renovation && rec.rules.is_empty() {
                    return Ok(None);
                }
                let original = self.arg(args, at);
                let major = if renovation && !rec.data_major {
                    // Never reduce a potential proof or reuse a cached head.
                    // From the original type, K checks every index and eta
                    // builds lazy projections of the permitted fields.
                    if !rec.k && !rec.eta {
                        return no();
                    }
                    let Some(ctor) = self.typed_major(original, rec)? else {
                        // A proof can leave a K application stuck. No rule
                        // fires without the index equation. Conversion can
                        // still expose this application on the other side.
                        if rec.k {
                            let ty = self.known(original)?;
                            if self.conv_prop(ty)? {
                                return Ok(None);
                            }
                        }
                        return no();
                    };
                    ctor
                } else {
                    self.recursor_major(original, rec, renovation)?
                };
                if matches!(
                    self.node(major),
                    Node::Small(..) | Node::Wide(_) | Node::Lit(_)
                ) {
                    let Some((nat, z, s)) = self.k.nat_ctors()? else {
                        return no();
                    };
                    if self.k.const_view(nat)?.canon != rec.family
                        || rec.nidx != 0
                        || rec.cparams != 0
                    {
                        return no();
                    }
                    let zero = matches!(self.node(major), Node::Small(0, 0));
                    let ctor = self.k.const_view(if zero { z } else { s })?.canon;
                    for &rule in rec.rules.rule_slice(self.k.env)? {
                        self.k.step()?;
                        if self.k.canon(rule.constructor)? != ctor {
                            continue;
                        }
                        let Some(input) = rule.inputs else {
                            return no();
                        };
                        if input.minor.get() >= rec.common {
                            return no();
                        }
                        let m = self.arg(args, input.minor.get());
                        let extra = args.after(at + 1);
                        if zero {
                            if rule.num_fields != 0 || input.self_field.is_some() {
                                return no();
                            }
                            return self.apps_from(m, extra).map(Some);
                        }
                        if rule.num_fields != 1 || input.self_field.map(|f| f.get()) != Some(1) {
                            return no();
                        }
                        let pred = self.predecessor(major)?;
                        return self
                            .recursive_branch(m, &[pred], extra, h, args.take(rec.common), pred)
                            .map(Some);
                    }
                    return no();
                }
                let (ctor, xs) = self.parts(major);
                let Node::Const(c, _) = self.node(ctor) else {
                    return Ok(None);
                };
                let c = self.k.const_view(c)?;
                if !matches!(c.ctor(),Some((family,_))if family==rec.family) {
                    return Ok(None);
                }
                let cc = c.canon;
                for &rule in rec.rules.rule_slice(self.k.env)? {
                    self.k.step()?;
                    if self.k.canon(rule.constructor)? != cc {
                        continue;
                    }
                    if !matches!(xs.len.checked_sub(rec.cparams),Some(f) if f==rule.num_fields) {
                        return Ok(None);
                    }
                    if let Some(input) = rule.inputs
                        && input.minor.get() < rec.common
                        && input
                            .self_field
                            .is_none_or(|f| rec.nidx == 0 && f.get() <= rule.num_fields)
                        && rule.num_fields <= 8
                    {
                        let m = self.arg(args, input.minor.get());
                        let extra = args.after(at + 1);
                        let mut values = [0; 8];
                        let n = rule.num_fields as usize;
                        values[..n].copy_from_slice(self.slice(xs.after(rec.cparams)));
                        if let Some(field) = input.self_field {
                            let child = values[field.get() as usize - 1];
                            return self
                                .recursive_branch(
                                    m,
                                    &values[..n],
                                    extra,
                                    h,
                                    args.take(rec.common),
                                    child,
                                )
                                .map(Some);
                        }
                        return self.branch(m, &values[..n], extra).map(Some);
                    }
                    let rhs = self.eval(rule.rhs, 0, li)?;
                    let minor = self.apps_from(rhs, args.take(rec.common))?;
                    let out = self.apps_from(minor, xs.after(rec.cparams))?;
                    return self.apps_from(out, args.after(at + 1)).map(Some);
                }
                Ok(None)
            }
            Body::Quot(role) => {
                let at = match role {
                    QuotientRole::Lift => 5,
                    QuotientRole::Induction => 4,
                    _ => return Ok(None),
                };
                if at >= args.len {
                    return Ok(None);
                }
                let w = self.whnf(self.arg(args, at))?;
                let (m, xs) = self.parts(w);
                let Node::Const(c, _) = self.node(m) else {
                    return Ok(None);
                };
                if xs.len != 3 || self.k.const_view(c)?.quot() != Some(QuotientRole::Constructor) {
                    return Ok(None);
                }
                let x = self.apps(self.arg(args, 3), &[self.arg(xs, 2)])?;
                self.apps_from(x, args.after(at + 1)).map(Some)
            }
            _ => Ok(None),
        }
    }
}

impl Dag<'_, '_, '_, '_> {
    /// The caller is reducing an independently typed recursor application.
    /// A synthesized constructor witnesses this iota step only. In particular,
    /// never install it as the major's head, which could make a projection
    /// of that same major reduce to itself.
    fn recursor_major(&mut self, original: Id, rec: Rec, renovation: bool) -> R<Id> {
        // Try to avoid forcing a possibly enormous proof or record. A
        // completed constructor on this very major is cheapest of all.
        if rec.k || rec.eta {
            let info = self.info(original);
            for t in [original, info.normal(), info.core(original)] {
                if t != NONE && self.major_constructor(t, rec.family)? {
                    return Ok(t);
                }
            }
            if let Some(c) = self.typed_major(original, rec)? {
                return Ok(c);
            }
        }
        let major = self.whnf(original)?;
        if (major == original && (rec.k || rec.eta)) || self.major_constructor(major, rec.family)? {
            return Ok(major);
        }
        // A restored helper can target an earlier family. Only that
        // exposed family can authorize eta after reduction.
        if !rec.k
            && !rec.eta
            && let Some(&ci) = cache_get!(ConstByCanon, self.k.graph.const_by_canon, &rec.family)
            && !self
                .k
                .const_view(ci)?
                .ind()
                .is_some_and(|ind| ind.permissions.has_eta())
        {
            return Ok(major);
        }
        let Some(ctor) = self.typed_major(major, rec)? else {
            return Ok(major);
        };
        // A 3.2 restored helper has no eta rule of its own. Only data
        // majors reach here. Prove the argument replacement by the target
        // family's eta, then let the caller apply the helper's checked iota.
        if renovation && !rec.k && !rec.eta && !self.equal(major, ctor, Compared::Terms)? {
            return Ok(major);
        }
        Ok(ctor)
    }

    #[inline]
    fn major_constructor(&mut self, major: Id, family: u32) -> R<bool> {
        let (h, _) = self.parts(major);
        let Node::Const(ci, _) = self.node(h) else {
            return Ok(false);
        };
        Ok(matches!(self.k.const_view(ci)?.ctor(), Some((parent, _)) if parent == family))
    }

    fn typed_major(&mut self, major: Id, rec: Rec) -> R<Option<Id>> {
        let (h, args) = self.parts(major);
        if !rec.k {
            match self.node(h) {
                // A restored helper may receive a projection of another
                // restored record. The target family must justify eta.
                Node::Var(..) | Node::Inherited(..) | Node::Const(..) | Node::Proj(..) => {}
                // Substitution may expose an applied closure or a let.
                // Derive its type without forcing the major. The result
                // family must independently permit eta below.
                Node::Ascribed(..) | Node::Let(..) | Node::InheritedLet(..) if rec.eta => {}
                Node::Lam(..) if rec.eta && args.len != 0 => {}
                _ => return Ok(None),
            }
        }
        self.k.enter()?;
        let result = (|| {
            let Some((ty, ci, prefix, fields)) = self.major_prefix(major, rec)? else {
                return Ok(None);
            };
            let telescope = self.known(prefix)?;
            if rec.k {
                // A field-free constructor may land at different indices.
                // For Eq a b, refl a works only after proving b convertible to a.
                return Ok(self
                    .equal(telescope, ty, Compared::Types)?
                    .then_some(prefix));
            }

            let sort = self.known(ty)?;
            // A stuck eliminator in a 3.1 family sort can block eta.
            // This optional probe does not refute the application. Reduce
            // the original major and let demanded premises decide it.
            let w = if matches!(self.node(sort), Node::Sort(_)) {
                sort
            } else {
                self.whnf(sort)?
            };
            let Node::Sort(level) = self.node(w) else {
                return if self.k.levels.profile() == crate::check::rules::RuleProfile::LeanExport310
                    && self.rigid(w)?
                {
                    Ok(None)
                } else {
                    no()
                };
            };
            let prop = self.k.is_zero(level)?;
            if fields == 0 {
                return Ok(Some(prefix));
            }
            self.eta_major(major, ci, prefix, telescope, fields, prop)
        })();
        self.k.leave();
        result
    }

    // Both K reduction and a proof of stuckness need the same constructor
    // at the exact universe and parameter instance of the major's type.
    pub(super) fn major_prefix(&mut self, major: Id, rec: Rec) -> R<Option<(Id, u32, Id, u32)>> {
        let mt = self.known(major)?;
        let ty = self.whnf(mt)?;
        let (head, args) = self.parts(ty);
        let Node::Const(ci, li) = self.node(head) else {
            return Ok(None);
        };
        let view = self.k.const_view(ci)?;
        if view.canon != rec.family {
            return Ok(None);
        }
        let Some(ind) = view.ind() else {
            return Ok(None);
        };
        if ind.nparams.checked_add(ind.nidx) != Some(args.len) || rec.cparams != ind.nparams {
            return Ok(None);
        }
        let rule = if rec.k {
            let [rule] = rec.rules.rule_slice(self.k.env)? else {
                return Ok(None);
            };
            if rule.num_fields != 0 {
                return Ok(None);
            }
            *rule
        } else {
            if !ind.permissions.has_eta() || !ind.permissions.has_projections() || ind.nidx != 0 {
                return Ok(None);
            }
            let [rule] = ind.ctors.rule_slice(self.k.env)? else {
                return Ok(None);
            };
            *rule
        };

        // Rebind the actual family universes to the constructor. Only
        // the family parameters, never its indices, are constructor inputs.
        let cci = self.k.const_info(rule.constructor)?;
        if !matches!(self.k.const_view(cci)?.ctor(), Some((parent,_)) if parent == rec.family) {
            return Ok(None);
        }
        let cli = self.k.rebind_instance(cci, li)?;
        let ctor = self.mk(Node::Const(cci, cli))?;
        let prefix = self.apps_from(ctor, args.take(ind.nparams))?;
        Ok(Some((ty, ci, prefix, rule.num_fields)))
    }

    fn eta_major(
        &mut self,
        major: Id,
        family: u32,
        prefix: Id,
        mut ty: Id,
        count: u32,
        prop: bool,
    ) -> R<Option<Id>> {
        self.k.steps_by(u64::from(count))?;
        let mut fields = Vec::new();
        let result = (|| {
            self.k.b.grow_vec(&mut fields, count as usize)?;
            for i in 0..count {
                let pi = match self.node(ty) {
                    Node::Pi(..) | Node::Fun(..) => ty,
                    _ => self.whnf(ty)?,
                };
                let (Node::Pi(domain, _) | Node::Fun(domain, _)) = self.node(pi) else {
                    return Ok(None);
                };
                // Every preceding field has already passed this premise.
                // Check before projecting anything from a proposition.
                if prop {
                    let sort = self.known(domain)?;
                    let level = self.sort_of(sort)?;
                    if !self.k.is_zero(level)? {
                        return Ok(None);
                    }
                }
                let p = self.mk(Node::Proj(family, i, major))?;
                // The instantiated field telescope justifies known-only
                // inference. Original projections must still pass verification.
                let info = self.info_mut(p);
                info.remember(domain);
                fields.push(p);
                if i + 1 < count {
                    ty = self.inst(pi, p)?;
                }
            }
            self.apps(prefix, &fields).map(Some)
        })();
        release_vec(fields, self.k.b)?;
        result
    }
}

impl Dag<'_, '_, '_, '_> {
    pub(super) fn small(&mut self, x: u64) -> R<Id> {
        self.mk(Node::Small(x as u32, (x >> 32) as u32))
    }

    // Wide results live with the graph. Borrow them across operations and
    // release temporary conversions of source digits before returning.
    fn with_naturals<T>(
        &mut self,
        x: Id,
        y: Id,
        f: impl FnOnce(&BinaryNat, &BinaryNat, &mut Budget, &mut u64) -> R<T>,
    ) -> R<T> {
        use std::borrow::Cow;
        let (a, b) = (self.node(x), self.node(y));
        let k = &mut self.k;
        let nats = &k.graph.nats;
        let mut scratch = 0;
        let result = (|| {
            let mut operand = |node| -> R<Cow<'_, BinaryNat>> {
                Ok(match node {
                    Node::Wide(i) => Cow::Borrowed(&nats[i as usize]),
                    Node::Small(a, b) => {
                        Cow::Owned(BinaryNat::small(u64::from(a) | (u64::from(b) << 32)))
                    }
                    Node::Lit(e) => {
                        let row = k.exprs.get(e, k.b)?;
                        let ExprKind::Natural(bytes) = row.kind(k.exprs, k.levels, k.b)? else {
                            return no();
                        };
                        Cow::Owned(
                            crate::check::natural::parse_binary(bytes, k.b, &mut scratch)
                                .map_err(binary_error)?,
                        )
                    }
                    _ => return no(),
                })
            };
            let lhs = operand(a)?;
            let rhs = if x == y {
                Cow::Borrowed(lhs.as_ref())
            } else {
                operand(b)?
            };
            f(&lhs, &rhs, k.b, &mut k.reserved)
        })();
        k.b.release(scratch)?;
        result
    }

    pub(super) fn natural_order(&mut self, x: Id, y: Id) -> R<std::cmp::Ordering> {
        use std::cmp::Ordering;
        match (self.node(x), self.node(y)) {
            (Node::Small(a, b), Node::Small(c, d)) => Ok((b, a).cmp(&(d, c))),
            // Evaluation represents every natural that fits in u64 as Small.
            (Node::Small(..), Node::Lit(e)) if matches!(self.literal(e)?, ExprKind::Natural(_)) => {
                Ok(Ordering::Less)
            }
            (Node::Lit(e), Node::Small(..)) if matches!(self.literal(e)?, ExprKind::Natural(_)) => {
                Ok(Ordering::Greater)
            }
            (Node::Lit(a), Node::Lit(b)) => {
                let (ExprKind::Natural(a), ExprKind::Natural(b)) =
                    (self.literal(a)?, self.literal(b)?)
                else {
                    return no();
                };
                self.k.b.charge_work((a.len() + b.len() + 4) as u64)?;
                Ok(a.len().cmp(&b.len()).then_with(|| a.cmp(b)))
            }
            _ => self.with_naturals(x, y, |a, b, budget, _| Ok(a.compare(b, budget)?)),
        }
    }

    pub(super) fn arithmetic(&mut self, op: Operation, x: Id, y: Id) -> R<Id> {
        if let (Node::Small(a, b), Node::Small(c, d)) = (self.node(x), self.node(y))
            && let Some(n) = nat_small(
                op,
                a as u64 | ((b as u64) << 32),
                c as u64 | ((d as u64) << 32),
                self.k,
            )?
        {
            return self.small(n);
        }
        let probe = self.k.limit != u64::MAX;
        let value = self.with_naturals(x, y, |a, b, budget, reserved| {
            crate::check::natural::binary_arithmetic(op, a, b, budget, reserved, probe)
                .map_err(binary_error)
        })?;
        if let Some(n) = value.as_small() {
            return self.small(n);
        }
        let nats = &mut self.k.graph.nats;
        let id = u32::try_from(nats.len()).map_err(|_| ResourceError::Counter)?;
        room(self.k.b, &mut self.k.reserved, nats, 1)?;
        nats.push(value);
        self.mk(Node::Wide(id))
    }

    pub(super) fn natural_operand(&mut self, x: Id) -> R<Option<Id>> {
        let Some((_, z, s)) = self.k.nat_ctors()? else {
            return Ok(None);
        };
        let mut v = x;
        let mut n = 0u64;
        loop {
            self.k.step()?;
            let w = self.whnf(v)?;
            let (h, args) = self.parts(w);
            match self.node(h) {
                Node::Small(..) | Node::Wide(_) | Node::Lit(_) if args.len == 0 => {
                    if n == 0 {
                        return Ok(Some(h));
                    }
                    let count = self.small(n)?;
                    let sum = self.arithmetic(Operation::Add, h, count)?;
                    // The first WHNF stopped at succ. Keep the completed
                    // numeral so later demands share its digits.
                    self.info_mut(x).whnf = sum;
                    return Ok(Some(sum));
                }
                Node::Const(ci, 0) if ci == z && args.len == 0 => return self.small(n).map(Some),
                Node::Const(ci, 0) if ci == s && args.len == 1 => {
                    v = self.arg(args, 0);
                    n = n.checked_add(1).ok_or(ResourceError::Counter)?;
                }
                _ => return Ok(None),
            }
        }
    }
    fn nat_binary(&mut self, ci: u32, args: Args) -> R<Option<Id>> {
        let op = self.k.natop(ci)?;
        let pred = if op.is_none() {
            self.k.natpred(ci)?
        } else {
            None
        };
        if op.is_none() && pred.is_none() {
            return Ok(None);
        }
        let b = self.arg(args, 1);
        // Even applied to arguments, a local head cannot reveal a numeral.
        if matches!(
            self.node(self.parts(b).0),
            Node::Var(..) | Node::Inherited(..)
        ) {
            return Ok(None);
        }
        let a = self.arg(args, 0);
        let answer = if let Some(equality) = pred
            && let Some(answer) = self.compare_powers(a, b, equality)?
        {
            answer
        } else {
            // For a + 0 and a + 1 expose the result without demanding a.
            let right_first = op == Some(Operation::Add)
                && !matches!(self.node(a), Node::Small(..) | Node::Wide(_) | Node::Lit(_));
            let (first, second) = if right_first { (b, a) } else { (a, b) };
            let Some(x) = self.natural_operand(first)? else {
                return Ok(None);
            };
            if right_first {
                match self.node(x) {
                    Node::Small(0, 0) => return Ok(Some(a)),
                    Node::Small(1, 0) => {
                        let Some((_, _, s)) = self.k.nat_ctors()? else {
                            return no();
                        };
                        let f = self.mk(Node::Const(s, 0))?;
                        return self.apps(f, &[a]).map(Some);
                    }
                    _ => {}
                }
            }
            let y = if a == b {
                x
            } else if let Some(y) = self.natural_operand(second)? {
                y
            } else {
                return Ok(None);
            };
            if let Some(op) = op {
                return self.arithmetic(op, x, y).map(Some);
            }
            let order = self.natural_order(x, y)?;
            if pred == Some(true) {
                order.is_eq()
            } else {
                order.is_le()
            }
        };
        let Some(name) = self.k.env.natural_predicate_constructor(answer) else {
            return no();
        };
        let ci = self.k.const_info(name)?;
        self.mk(Node::Const(ci, 0)).map(Some)
    }
}

#[test]
fn probes_only_run_bounded_arithmetic() {
    with_empty(|d| {
        let [x, y] = [48, 18].map(|n| d.small(n).unwrap());
        let start = d.k.steps;
        let gcd = d.arithmetic(Operation::Gcd, x, y).unwrap();
        assert_eq!(d.k.steps - start, 3); // 48 % 18, 18 % 12, 12 % 6
        assert_eq!(gcd, d.small(6).unwrap());

        let [base, exp] = [3, 10_000].map(|n| d.small(n).unwrap());
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + ARGS_BUDGET);
        let [two, width] = [2, 64].map(|n| d.small(n).unwrap());
        let wide = d.arithmetic(Operation::Pow, two, width).unwrap();
        assert!(matches!(d.node(wide), Node::Wide(_)));
        let doubled = d.arithmetic(Operation::Add, wide, wide).unwrap();
        assert_eq!(
            d.natural_order(doubled, wide).unwrap(),
            std::cmp::Ordering::Greater
        );
        let value = d.arithmetic(Operation::Pow, base, exp).unwrap();
        assert!(matches!(d.node(value), Node::Wide(_)));
        // The result is not compact, but its construction fit in the probe.
        // A refused probe must leave the shared pool usable by other work.
        d.k.b.share().unwrap();
        let mut other = d.k.b.child();
        other.charge_work(d.k.b.remaining_work() - 100_000).unwrap();
        let before = d.k.b.snapshot();
        assert!(matches!(
            d.arithmetic(Operation::Pow, base, exp),
            Err(KErr::Abort)
        ));
        assert_eq!(d.k.b.snapshot().work_charged, before.work_charged);
        assert!(d.k.b.conflict().is_none());
        d.k.b.merge(other).unwrap();
        d.k.b.close().unwrap();
        d.k.restore_limit(saved);
    });
}

#[cfg(test)]
#[test]
fn list_literals_keep_source_order_and_obey_the_step_limit() {
    with_empty(|d| {
        // Exercise construction in isolation. These stand-in heads have no
        // declarations, so the test never unfolds them or grants authority.
        let list = || super::super::constants::ListLiteral {
            element: 11,
            convert: 12,
            nil: (13, 0),
            cons: (14, 0),
            array: None,
            wrap: 15,
        };
        let symbols = [(11, 0), (12, 0), (13, 0), (14, 0), (15, 0)];
        let [ty, of_nat, nil, cons, of_list] =
            symbols.map(|(ci, li)| d.mk(Node::Const(ci, li)).unwrap());
        let empty = d.apps(nil, &[ty]).unwrap();
        let wrapped = d.apps(of_list, &[empty]).unwrap();
        assert_eq!(d.list_value(list(), std::iter::empty()).unwrap(), wrapped);

        let text = "\0é🦀";
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 9);
        assert!(matches!(
            d.list_value(list(), text.chars().map(u32::from)),
            Err(KErr::Abort)
        ));
        d.k.restore_limit(saved);
        let result = d.list_value(list(), text.chars().map(u32::from)).unwrap();
        let (head, args) = d.parts(result);
        assert_eq!((head, args.len), (of_list, 1));
        let mut tail = d.arg(args, 0);
        for scalar in [0, 0xe9, 0x1f980] {
            let (head, args) = d.parts(tail);
            assert_eq!((head, args.len, d.arg(args, 0)), (cons, 3, ty));
            let (f, xs) = d.parts(d.arg(args, 1));
            assert_eq!((f, xs.len), (of_nat, 1));
            assert_eq!(d.arg(xs, 0), d.small(scalar).unwrap());
            tail = d.arg(args, 2);
        }
        assert_eq!(tail, empty);
        // ByteArray.mk takes Array.mk UInt8 xs, even for an empty xs.
        let array = d.mk(Node::Const(16, 0)).unwrap();
        let bytes = || super::super::constants::ListLiteral {
            array: Some((16, 0)),
            ..list()
        };
        let view = d.apps(array, &[ty, empty]).unwrap();
        let wrapped = d.apps(of_list, &[view]).unwrap();
        assert_eq!(d.list_value(bytes(), std::iter::empty()).unwrap(), wrapped);
        let vs = [255, 0, 255];
        let result = d.list_value(bytes(), vs.into_iter()).unwrap();
        let (head, args) = d.parts(result);
        assert_eq!((head, args.len), (of_list, 1));
        let (head, args) = d.parts(d.arg(args, 0));
        assert_eq!((head, args.len, d.arg(args, 0)), (array, 2, ty));
        let mut tail = d.arg(args, 1);
        for x in vs {
            let (head, args) = d.parts(tail);
            assert_eq!((head, args.len, d.arg(args, 0)), (cons, 3, ty));
            let n = d.small(u64::from(x)).unwrap();
            assert_eq!(d.arg(args, 1), d.apps(of_nat, &[n]).unwrap());
            tail = d.arg(args, 2);
        }
        assert_eq!(tail, empty);
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
fn graph_checks_theorem(input: &str) -> bool {
    crate::check::environment::validation::stream::with_theorem_fixture(
        input,
        |env, req, scope, decoder, b| {
            let (names, source, exprs) = decoder.syntax();
            let universes = source.original_scope();
            let mut levels = Levels::worker();
            levels
                .advance_original(scope.level_end, source, universes)
                .unwrap();
            assert!(levels.profile() == source.profile());
            levels.start_graph().unwrap();
            let stack = StackRange::default();
            let mut k = Kernel::new_in(env, names, exprs, &mut levels, b, scope, stack);
            k.init().unwrap();
            let checked = crate::check::environment::frozen::ScopedRequest::for_test(
                req, k.names, k.levels, k.exprs, k.b,
            );
            let result = match super::run(&mut k, checked, &mut false, None) {
                Ok(completed) => completed,
                Err(KErr::Rejected(_)) => false,
                Err(error) => panic!("unexpected interruption {error:?}"),
            };
            assert_eq!(k.depth, 0);
            result
        },
    )
}

#[cfg(all(test, not(target_family = "wasm")))]
fn nat_fixture_prefix() -> String {
    // The fixture's Chain group is precisely Nat, including the checked
    // recursive equation. Rename it to admit literal majors as well.
    let fixture = include_str!("../../../../../tests/recursor_fields.ndjson");
    let (prefix, _) = fixture.split_once(r#"{"in":43,"#).unwrap();
    prefix
        .replace(r#""Chain""#, r#""Nat""#)
        .replace(r#""end""#, r#""zero""#)
        .replace(r#""add""#, r#""succ""#)
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn matching_the_zero_case_is_insufficient_for_structural_indexing() {
    // first : Parcel → Nat → Switch always returns the left field.
    // This satisfies the zero equation, but a Switch cannot be a tail.
    let input = nat_fixture_prefix().replace("3.1.0", "3.2.0")
        .replace(
            r#""ctors":[30],"isRec":false,"isReflexive":false"#,
            r#""ctors":[30],"isRec":false,"isImpredicative":false,"isK":false,"hasProjections":true,"hasEta":true,"hasLargeElim":true"#,
        ).replace(
            r#""isReflexive":false"#,
            r#""isImpredicative":false,"isK":false,"hasProjections":false,"hasEta":false,"hasLargeElim":true"#,
        )
        + r#"{"in":43,"str":{"pre":0,"str":"first"}}
{"in":44,"str":{"pre":0,"str":"test"}}
{"ie":135,"forallE":{"binderInfo":"default","name":0,"type":104,"body":3}}
{"ie":136,"forallE":{"binderInfo":"default","name":0,"type":83,"body":135}}
{"ie":137,"proj":{"idx":0,"struct":4,"typeName":29}}
{"ie":138,"lam":{"binderInfo":"default","name":0,"type":104,"body":137}}
{"ie":139,"lam":{"binderInfo":"default","name":0,"type":83,"body":138}}
{"def":{"all":[43],"hints":"abbrev","levelParams":[],"name":43,"safety":"safe","type":136,"value":139}}
{"ie":140,"const":{"name":43,"us":[]}}
{"ie":141,"app":{"fn":26,"arg":9}}
{"thm":{"all":[44],"levelParams":[],"name":44,"type":141,"value":133}}
"#;
    with_projection_fixture(&input, [140, 90, 5, 9], |d, [first, ctor, x, y]| {
        let pair = d.apps(ctor, &[x, y]).unwrap();
        let zero = d.small(0).unwrap();
        let term = d.apps(first, &[pair, zero]).unwrap();
        d.infer(term).unwrap();
        d.whnf(pair).unwrap();
        d.whnf(zero).unwrap();
        assert_eq!(d.whnf(term).unwrap(), x);
        let mark = d.next_local;
        d.try_descent(term).unwrap();
        assert!(matches!(d.descent, Descent::Tried));
        assert_eq!(d.next_local, mark);
        let one = d.small(1).unwrap();
        let other = d.apps(first, &[pair, one]).unwrap();
        assert_eq!(d.whnf(other).unwrap(), x);
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
fn binary_fixture() -> String {
    nat_fixture_prefix()
        + r#"{"in":43,"str":{"pre":0,"str":"plus"}}
{"in":44,"str":{"pre":0,"str":"alias"}}
{"in":45,"str":{"pre":0,"str":"test"}}
{"ie":135,"forallE":{"binderInfo":"default","name":0,"type":104,"body":105}}
{"ie":136,"lam":{"binderInfo":"default","name":0,"type":104,"body":104}}
{"ie":137,"app":{"fn":106,"arg":8}}
{"ie":138,"lam":{"binderInfo":"default","name":0,"type":104,"body":137}}
{"ie":139,"lam":{"binderInfo":"default","name":0,"type":104,"body":138}}
{"ie":140,"app":{"fn":132,"arg":136}}
{"ie":141,"app":{"fn":140,"arg":4}}
{"ie":142,"app":{"fn":141,"arg":139}}
{"ie":143,"app":{"fn":142,"arg":8}}
{"ie":144,"lam":{"binderInfo":"default","name":0,"type":104,"body":143}}
{"ie":145,"lam":{"binderInfo":"default","name":0,"type":104,"body":144}}
{"def":{"all":[43],"hints":{"regular":1},"levelParams":[],"name":43,"safety":"safe","type":135,"value":145}}
{"ie":146,"const":{"name":43,"us":[]}}
{"def":{"all":[44],"hints":"abbrev","levelParams":[],"name":44,"safety":"safe","type":135,"value":146}}
{"ie":147,"const":{"name":44,"us":[]}}
{"ie":148,"app":{"fn":26,"arg":9}}
{"thm":{"all":[45],"levelParams":[],"name":45,"type":148,"value":133}}
"#
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn binary_call_meets_its_alias_before_arithmetic_or_descent() {
    // Both definitions are checked. This local addition has no certificate:
    // a demand must still use the ordinary recursive equation.
    let input = binary_fixture();
    with_projection_fixture(&input, [146, 147, 104, 5], |d, [plus, alias, nat, flag]| {
        let Node::Const(ci, 0) = d.node(plus) else {
            panic!()
        };
        let [zero, one, huge] = [0, 1, 1_000_000].map(|n| d.small(n).unwrap());
        let costly = d.apps(plus, &[one, huge]).unwrap();
        let direct = d.apps(plus, &[costly, one]).unwrap();
        let indirect = d.apps(alias, &[costly, one]).unwrap();
        d.check(direct, nat).unwrap();
        d.check(indirect, nat).unwrap();
        assert!(d.equal(direct, indirect, Compared::NonProof).unwrap());
        assert_eq!(d.info(costly).normal(), NONE);
        assert_eq!(d.k.const_view(ci).unwrap().natop, 0); // still unqueried

        let cheap = d.apps(plus, &[one, zero]).unwrap();
        assert_eq!(d.whnf(cheap).unwrap(), one);
        assert!(d.k.natop(ci).unwrap().is_none());
        let bad = d.apps(plus, &[flag, zero]).unwrap();
        assert!(d.check(bad, nat).is_err());

        // Model a certified outer sum. Matching its distinct offsets
        // only requires reducing one + zero, never the inner recursion.
        let Node::Const(add, 0) = d.node(alias) else {
            panic!()
        };
        d.k.const_view_mut(add).unwrap().natop = 2;
        assert_eq!(d.k.natop(add).unwrap(), Some(Operation::Add));
        let other = d.apps(plus, &[cheap, huge]).unwrap();
        let left = d.apps(alias, &[direct, costly]).unwrap();
        let right = d.apps(alias, &[indirect, other]).unwrap();
        d.check(left, nat).unwrap();
        d.check(right, nat).unwrap();
        let (_, _, s) = d.k.nat_ctors().unwrap().unwrap();
        let succ = d.mk(Node::Const(s, 0)).unwrap();
        let two = d.small(2).unwrap();
        let inc = d.apps(alias, &[costly, one]).unwrap();
        let next = d.apps(succ, &[inc]).unwrap();
        let sum = d.apps(alias, &[costly, two]).unwrap();
        let different = d.apps(succ, &[costly]).unwrap();
        let untrusted = d.apps(plus, &[costly, two]).unwrap();
        d.k.limit_total(d.k.steps + ARGS_BUDGET);
        assert!(d.equal(left, right, Compared::NonProof).unwrap());
        assert_eq!(d.cancel_offsets(untrusted, next).unwrap(), None);
        assert_eq!(d.cancel_offsets(sum, different).unwrap(), Some((two, one)));
        assert_eq!(d.cancel_offsets(next, sum).unwrap(), Some((inc, inc)));
        assert!(d.equal(sum, next, Compared::NonProof).unwrap());
        assert_eq!(d.info(costly).normal(), NONE);
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn nat_rec_preserves_function_valued_ih_and_extra_argument() {
    use crate::{Outcome, Run};
    use std::io::Cursor;

    let prefix = nat_fixture_prefix();
    // Nat.rec (fun _ => Switch -> Switch) (fun x => x)
    //   (fun _ ih x => flipSwitch (ih x)) major flag
    // 132 is Nat.rec.{1}, 104 Nat, 29 Switch -> Switch and 26 switchProperty.
    const SUFFIX: &str = r#"{"in":43,"str":{"pre":0,"str":"literalRecursion"}}
{"ie":135,"const":{"name":13,"us":[]}}
{"ie":136,"lam":{"binderInfo":"default","name":0,"type":104,"body":29}}
{"ie":137,"lam":{"binderInfo":"default","name":0,"type":3,"body":8}}
{"ie":138,"app":{"fn":4,"arg":8}}
{"ie":139,"app":{"fn":135,"arg":138}}
{"ie":140,"lam":{"binderInfo":"default","name":0,"type":3,"body":139}}
{"ie":141,"lam":{"binderInfo":"default","name":0,"type":29,"body":140}}
{"ie":142,"lam":{"binderInfo":"default","name":0,"type":104,"body":141}}
{"ie":143,"app":{"fn":132,"arg":136}}
{"ie":144,"app":{"fn":143,"arg":137}}
{"ie":145,"app":{"fn":144,"arg":142}}
{"ie":146,"natVal":"MAJOR"}
{"ie":147,"app":{"fn":145,"arg":146}}
{"ie":148,"app":{"fn":147,"arg":FLAG}}
{"ie":149,"app":{"fn":26,"arg":148}}
{"thm":{"all":[43],"levelParams":[],"name":43,"type":149,"value":PROOF}}
"#;
    // A constant successor branch ignores ih and returns the identity on
    // Switch (137). Even maximal fuel needs only one successor step.
    // Test the graph directly so an ordinary replay cannot hide a miss.
    // The other branch really recurses. 9 is low and 5 is high, and proofs
    // 133 and 134 establish the property at low and high respectively.
    // Demanded recursion can cross a machine word's worth of large
    // successors. The same computation must stop under a small work limit.
    for major in [127, 128] {
        let rows = SUFFIX
            .replace("MAJOR", &major.to_string())
            .replace("FLAG", "5")
            .replace("PROOF", if major % 2 == 1 { "133" } else { "134" });
        let input = format!("{prefix}{rows}");
        assert!(graph_checks_theorem(&input), "{major}");
        with_projection_fixture(&input, [148], |d, [call]| {
            d.infer(call).unwrap();
            let saved = d.k.limit;
            d.k.limit_total(d.k.steps + 128);
            assert!(matches!(d.whnf(call), Err(KErr::Abort)));
            d.k.restore_limit(saved);
            assert_eq!(d.info(call).normal(), NONE);
        });
    }
    // Both recursive applications stay stuck on n. Their differing
    // final argument needs more work than either speculative allowance.
    let rows = SUFFIX
        .replace("MAJOR", "0")
        .replace("FLAG", "5")
        .replace("PROOF", "134");
    let input = format!("{prefix}{rows}").replace("3.1.0","3.2.0").replace(
        r#""isReflexive":false"#,
        r#""isImpredicative":false,"isK":false,"hasProjections":false,"hasEta":false,"hasLargeElim":true"#,
    );
    with_projection_fixture(
        &input,
        [3, 5, 9, 26, 104, 145],
        |d, [switch, hi, lo, p, nat, rec]| {
            let n = d.fresh(nat).unwrap();
            let mut slow = hi;
            for _ in 0..=8 * ARGS_BUDGET {
                slow = d.mk(Node::Ascribed(switch, slow)).unwrap();
            }
            let [left, right, wrong] = [hi, slow, lo].map(|flag| {
                let r = d.apps(rec, &[n, flag]).unwrap();
                d.apps(p, &[r]).unwrap()
            });
            d.require_type_equal(left, right).unwrap();
            assert!(d.require_type_equal(left, wrong).is_err());
            assert_eq!(d.info(slow).ty(), NONE);
        },
    );
    let ignores_ih = SUFFIX.replace(r#""body":140"#, r#""body":137"#);
    // Hide the IH binder behind a let. The visible lambda prefix ends
    // after the predecessor, so both the recursive argument and flag
    // must be forwarded. With flipSwitch as base and an identity minor
    // the answer is always the opposite of the input flag.
    let forwarded = SUFFIX
        .replace(r#""type":3,"body":139"#, r#""type":29,"body":8"#)
        .replace(
            r#""lam":{"binderInfo":"default","name":0,"type":29,"body":140}"#,
            r#""letE":{"name":0,"type":3,"value":9,"body":140,"nondep":true}"#,
        )
        .replace(r#""fn":143,"arg":137"#, r#""fn":143,"arg":135"#);
    for (major, flag, answer, branch) in [
        (3, 9, 134, forwarded.as_str()),
        (4, 5, 133, &forwarded),
        (0, 9, 133, SUFFIX),
        (1, 9, 134, SUFFIX),
        (2, 5, 134, SUFFIX),
        (3, 5, 133, SUFFIX),
        (63, 5, 134, &ignores_ih),
        (64, 5, 134, &ignores_ih),
        (u64::MAX as u128, 9, 133, &ignores_ih),
        (1u128 << 64, 9, 133, &ignores_ih),
        (u128::MAX, 5, 134, &ignores_ih),
    ] {
        for proof in [133, 134] {
            let rows = branch
                .replace("MAJOR", &major.to_string())
                .replace("FLAG", &flag.to_string())
                .replace("PROOF", &proof.to_string());
            let input = format!("{prefix}{rows}");
            let expected = proof == answer;
            let serial = Run::new(false).check(&mut Cursor::new(&input), &mut Vec::new());
            assert_eq!(
                serial,
                if expected {
                    Outcome::Accept
                } else {
                    Outcome::Reject
                },
                "serial, major {major}, flag {flag}, proof {proof}"
            );
            let completed = graph_checks_theorem(&input);
            assert_eq!(
                completed, expected,
                "DAG, major {major}, flag {flag}, proof {proof}"
            );
        }
    }
}

#[cfg(test)]
#[test]
fn aliases_share_a_completed_whnf_without_overwriting_code() {
    with_empty(|d| {
        let ty = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        d.info_mut(ty).reduction = ty;
        // Only applications and constants can own a delta link.
        let aliases = (0..64)
            .map(|_| {
                let head = d.fresh(ty).unwrap();
                d.apps(head, &[ty]).unwrap()
            })
            .collect::<Vec<_>>();
        let mut next = ty;
        for &id in aliases.iter().rev() {
            d.info_mut(id).reduction = TYPED_BIT | next;
            next = id;
        }
        let code = TYPED_BIT | 21;
        d.info_mut(aliases[20]).whnf = code;
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 10);
        assert!(matches!(d.whnf(aliases[0]), Err(KErr::Abort)));
        d.k.restore_limit(saved);
        for &x in &aliases {
            assert_eq!(d.info(x).normal(), NONE);
        }
        // The first probe completed nine links. A fresh traversal needs
        // 128 steps including backfill. The resumed walk fits in 119.
        d.k.limit_total(d.k.steps + 119);
        assert_eq!(d.whnf(aliases[0]).unwrap(), ty);
        d.k.restore_limit(saved);
        assert_eq!(d.info(aliases[20]).whnf, code);
        let start = d.k.steps;
        for &x in &aliases {
            assert_eq!(d.whnf(x).unwrap(), ty);
        }
        assert_eq!(d.info(aliases[20]).whnf, ty);
        assert!(d.k.steps - start <= 3);
    })
}

#[cfg(test)]
#[test]
fn intermediate_cores_are_published_only_after_success() {
    with_empty(|d| {
        let ty = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let value = d.fresh(ty).unwrap();
        let inner = d.mk(Node::Ascribed(ty, value)).unwrap();
        let outer = d.mk(Node::Ascribed(ty, inner)).unwrap();
        let code = TYPED_BIT | 31;
        d.info_mut(value).whnf = code;
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 1);
        assert!(matches!(d.core(outer), Err(KErr::Abort)));
        d.k.restore_limit(saved);
        for x in [outer, inner, value] {
            assert_eq!(d.info(x).core(x), NONE);
        }
        assert_eq!(d.core(outer).unwrap(), value);
        assert_eq!(d.info(value).core(value), value);
        assert_eq!(d.info(value).whnf, code);
        let cached = d.k.steps;
        assert_eq!(d.core(value).unwrap(), value);
        assert_eq!(d.k.steps, cached);

        // When a saved suffix ends the walk, the last new head is
        // one edge earlier. Its answer is the suffix's core, not itself.
        let end = d.fresh(ty).unwrap();
        assert_eq!(d.core(end).unwrap(), end);
        let pending = d.mk(Node::Ascribed(ty, end)).unwrap();
        let start = d.mk(Node::Ascribed(ty, pending)).unwrap();
        assert_eq!(d.core(start).unwrap(), end);
        assert_eq!(d.info(pending).core(pending), end);
        let cached = d.k.steps;
        assert_eq!(d.core(pending).unwrap(), end);
        assert_eq!(d.k.steps, cached);

        // A preexisting delta has a different interpretation than a core.
        // Visiting it through another wrapper must not replace that link.
        let head = d.fresh(ty).unwrap();
        let old = d.apps(head, &[ty]).unwrap();
        d.info_mut(old).reduction = TYPED_BIT | value;
        let wrapper = d.mk(Node::Ascribed(ty, old)).unwrap();
        assert_eq!(d.core(wrapper).unwrap(), old);
        assert_eq!(d.cached_delta(old), value);
    })
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn stuck_quotient_lifts_finish_after_an_interrupted_argument() {
    let input = include_str!("../../../../../tests/quotient_major.ndjson");
    with_projection_fixture(
        input,
        [3, 87, 109, 121, 122],
        |d, [prop, p, b, stuck, computes]| {
            // The quotient lives in Prop. Distinct opaque proof majors are
            // interchangeable here, but mk x would let the lift compute.
            let (head, args) = d.parts(stuck);
            let mut args = d.slice(args).to_vec();
            let mut slow = p;
            for _ in 0..=8 * ARGS_BUDGET {
                slow = d.mk(Node::Ascribed(prop, slow)).unwrap();
            }
            args[0] = slow;
            args[5] = b;
            let other = d.apps(head, &args).unwrap();
            d.require_type_equal(stuck, other).unwrap();
            assert!(d.require_type_equal(stuck, computes).is_err());
            assert_eq!(d.info(slow).ty(), NONE);
        },
    );
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn k_reduction_requires_convertible_indices_even_for_a_proof_variable() {
    use crate::{Outcome, Run};
    use std::io::Cursor;

    let (prefix, _) = include_str!("../../../../../tests/quotient_major.ndjson")
        .split_once(r#"{"in":6,"#)
        .unwrap();
    let prefix = prefix.replace("3.1.0", "3.2.0").replace(
        r#""isReflexive":false"#,
        r#""isK":true,"hasEta":false,"hasLargeElim":true,"hasProjections":false,"isImpredicative":false"#,
    );

    // P, Q : Prop. Try fun p e => p at the following type.
    // ∀ (p : P) (e : P = Y), @Eq.rec Prop P (fun Z (_ : P = Z) => Prop) P Y e
    // The major e is a local proof. Only Y = P allows the K step.
    const SUFFIX: &str = r#"{"in":6,"str":{"pre":0,"str":"P"}}
{"in":7,"str":{"pre":0,"str":"Q"}}
{"in":8,"str":{"pre":0,"str":"claim"}}
{"axiom":{"name":6,"levelParams":[],"type":3,"isUnsafe":false}}
{"axiom":{"name":7,"levelParams":[],"type":3,"isUnsafe":false}}
{"il":3,"succ":0}
{"ie":42,"const":{"name":6,"us":[]}}
{"ie":43,"const":{"name":7,"us":[]}}
{"ie":44,"const":{"name":1,"us":[3]}}
{"ie":45,"app":{"fn":44,"arg":3}}
{"ie":46,"app":{"fn":45,"arg":42}}
{"ie":47,"app":{"fn":46,"arg":INDEX}}
{"ie":48,"app":{"fn":46,"arg":1}}
{"ie":49,"lam":{"binderInfo":"default","name":0,"type":48,"body":3}}
{"ie":50,"lam":{"binderInfo":"default","name":0,"type":3,"body":49}}
{"ie":51,"const":{"name":4,"us":[3,3]}}
{"ie":52,"app":{"fn":51,"arg":3}}
{"ie":53,"app":{"fn":52,"arg":42}}
{"ie":54,"app":{"fn":53,"arg":50}}
{"ie":55,"app":{"fn":54,"arg":42}}
{"ie":56,"app":{"fn":55,"arg":INDEX}}
{"ie":57,"app":{"fn":56,"arg":1}}
{"ie":58,"forallE":{"binderInfo":"default","name":0,"type":47,"body":57}}
{"ie":59,"forallE":{"binderInfo":"default","name":0,"type":42,"body":58}}
{"ie":60,"lam":{"binderInfo":"default","name":0,"type":47,"body":2}}
{"ie":61,"lam":{"binderInfo":"default","name":0,"type":42,"body":60}}
{"thm":{"name":8,"levelParams":[],"all":[8],"type":59,"value":61}}
"#;
    for (index, expected) in [("42", true), ("43", false)] {
        let rows = SUFFIX.replace("INDEX", index);
        let input = format!("{prefix}{rows}");
        let serial = Run::new(false).check(&mut Cursor::new(&input), &mut Vec::new());
        // A stuck recursor can make the public checker decline.
        // A fallback must never turn distinct indices into acceptance.
        assert_eq!(serial == Outcome::Accept, expected, "public, index {index}");
        let completed = graph_checks_theorem(&input);
        assert_eq!(completed, expected, "index {index}");
    }

    // With e : P = Q, let R e be the stuck recursor above.
    // Check fun e (r : R e) => r against (fun S : Prop => S) (R e).
    // Reducing the right side closes this comparison. Replacing R e
    // with P there would require the forbidden K step on the left.
    let (start, _) = SUFFIX.split_once(r#"{"ie":58,"#).unwrap();
    let start = start.replace("INDEX", "43");
    const STUCK: &str = r#"{"ie":58,"app":{"fn":56,"arg":2}}
{"ie":59,"lam":{"binderInfo":"default","name":0,"type":3,"body":1}}
{"ie":60,"app":{"fn":59,"arg":TARGET}}
{"ie":61,"forallE":{"binderInfo":"default","name":0,"type":57,"body":60}}
{"ie":62,"forallE":{"binderInfo":"default","name":0,"type":47,"body":61}}
{"ie":63,"lam":{"binderInfo":"default","name":0,"type":57,"body":1}}
{"ie":64,"lam":{"binderInfo":"default","name":0,"type":47,"body":63}}
{"thm":{"name":8,"levelParams":[],"all":[8],"type":62,"value":64}}
"#;
    for (target, expected) in [("58", true), ("42", false)] {
        let input = format!("{prefix}{start}{}", STUCK.replace("TARGET", target));
        let outcome = Run::new(false).check(&mut Cursor::new(&input), &mut Vec::new());
        assert_eq!(outcome == Outcome::Accept, expected);
        assert_eq!(graph_checks_theorem(&input), expected);
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn eta_reduction_of_a_proof_uses_the_checked_minor() {
    // A : Prop. Wrap : Prop has one constructor make : A → Wrap.
    // Try fun (w : Wrap) (a : A) => a with result type
    // Wrap.rec (fun _ => Prop) (fun _ => RESULT) w.
    // Eta can expose the constructor without inspecting w. Only the
    // minor returning A justifies the body, even though both are Prop.
    const INPUT: &str = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.2.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"A"}}
{"in":2,"str":{"pre":0,"str":"Wrap"}}
{"in":3,"str":{"pre":2,"str":"make"}}
{"in":4,"str":{"pre":2,"str":"rec"}}
{"in":5,"str":{"pre":0,"str":"u"}}
{"in":6,"str":{"pre":0,"str":"unwrap"}}
{"il":1,"param":5}
{"il":2,"succ":0}
{"ie":0,"sort":0}
{"axiom":{"name":1,"levelParams":[],"type":0,"isUnsafe":false}}
{"ie":1,"const":{"name":1,"us":[]}}
{"ie":2,"const":{"name":2,"us":[]}}
{"ie":3,"const":{"name":3,"us":[]}}
{"ie":4,"forallE":{"binderInfo":"default","body":2,"name":0,"type":1}}
{"ie":5,"bvar":0}
{"ie":6,"bvar":1}
{"ie":7,"bvar":2}
{"ie":8,"sort":1}
{"ie":9,"forallE":{"binderInfo":"default","body":8,"name":0,"type":2}}
{"ie":10,"app":{"fn":3,"arg":5}}
{"ie":11,"app":{"fn":6,"arg":10}}
{"ie":12,"forallE":{"binderInfo":"default","body":11,"name":0,"type":1}}
{"ie":13,"app":{"fn":7,"arg":5}}
{"ie":14,"forallE":{"binderInfo":"default","body":13,"name":0,"type":2}}
{"ie":15,"forallE":{"binderInfo":"default","body":14,"name":0,"type":12}}
{"ie":16,"forallE":{"binderInfo":"default","body":15,"name":0,"type":9}}
{"ie":17,"app":{"fn":6,"arg":5}}
{"ie":18,"lam":{"binderInfo":"default","body":17,"name":0,"type":1}}
{"ie":19,"lam":{"binderInfo":"default","body":18,"name":0,"type":12}}
{"ie":20,"lam":{"binderInfo":"default","body":19,"name":0,"type":9}}
{"inductive":{"ctors":[{"isUnsafe":false,"levelParams":[],"numParams":0,"cidx":0,"induct":2,"name":3,"numFields":1,"type":4}],"recs":[{"isUnsafe":false,"levelParams":[5],"numParams":0,"all":[2],"k":false,"name":4,"numIndices":0,"numMinors":1,"numMotives":1,"rules":[{"ctor":3,"nfields":1,"rhs":20}],"type":16}],"types":[{"isUnsafe":false,"levelParams":[],"numParams":0,"hasEta":true,"hasLargeElim":true,"hasProjections":true,"isImpredicative":false,"isK":false,"all":[2],"ctors":[3],"name":2,"type":0,"numIndices":0,"numNested":0,"isRec":false}]}}
{"ie":21,"const":{"name":4,"us":[2]}}
{"ie":22,"lam":{"binderInfo":"default","body":0,"name":0,"type":2}}
{"ie":23,"app":{"fn":21,"arg":22}}
{"ie":24,"lam":{"binderInfo":"default","body":RESULT,"name":0,"type":1}}
{"ie":25,"app":{"fn":23,"arg":24}}
{"ie":26,"lam":{"binderInfo":"default","body":5,"name":0,"type":2}}
{"ie":27,"app":{"fn":26,"arg":6}}
{"ie":28,"letE":{"name":0,"type":2,"value":6,"body":5,"nondep":false}}
{"ie":29,"app":{"fn":25,"arg":MAJOR}}
{"ie":30,"forallE":{"binderInfo":"default","body":29,"name":0,"type":1}}
{"ie":31,"forallE":{"binderInfo":"default","body":30,"name":0,"type":2}}
{"ie":32,"lam":{"binderInfo":"default","body":5,"name":0,"type":1}}
{"ie":33,"lam":{"binderInfo":"default","body":32,"name":0,"type":2}}
{"thm":{"all":[6],"levelParams":[],"name":6,"type":31,"value":33}}
"#;
    // The same major as a local, a beta redex and a let binding.
    for major in ["6", "27", "28"] {
        let input = INPUT.replace("MAJOR", major);
        assert!(graph_checks_theorem(&input.replace("RESULT", "1")));
        assert!(!graph_checks_theorem(&input.replace("RESULT", "2")));
    }

    // Lift Wrap to Type. Two distinct neutrals of type Wrap (or
    // A → Wrap) coincide exactly when the field is a proof. Changing
    // A : Prop to A : Type must invalidate both equations.
    let (prefix, _) = INPUT.split_once(r#"{"ie":21,"#).unwrap();
    let (family, group) = prefix.rsplit_once(r#"{"inductive":"#).unwrap();
    let group = group.replace(r#""name":2,"type":0"#, r#""name":2,"type":21"#);
    let theorem = r#"{"thm":{"all":[6],"levelParams":[],"name":6,"type":1,"value":1}}"#;
    let input = format!("{family}{{\"ie\":21,\"sort\":2}}\n{{\"inductive\":{group}{theorem}\n");
    let data = input.replace(r#""ie":0,"sort":0"#, r#""ie":0,"sort":2"#);
    for (input, proof) in [(&input, true), (&data, false)] {
        with_projection_fixture(input, [1, 2, 4], |d, [a, wrap, arrow]| {
            let other = d.fresh(a).unwrap();
            for ty in [wrap, arrow] {
                let x = d.fresh(ty).unwrap();
                let y = d.fresh(ty).unwrap();
                let mark = d.next_local;
                let saved = d.k.limit;
                d.k.limit_total(d.k.steps);
                assert!(matches!(d.equal(x, y, Compared::Terms), Err(KErr::Abort)));
                d.k.restore_limit(saved);
                assert_eq!(d.next_local, mark);
                assert_eq!(d.equal(x, y, Compared::Terms).unwrap(), proof);
                assert!(!d.equal(x, other, Compared::Terms).unwrap());
                assert_eq!(d.next_local, mark);
            }
        });
    }

    // Box.make : Wrap → Box. Use the partial Wrap.rec at row 25
    // as the minor of Box.rec. On a local b : Box, the inner recursor
    // receives b.1, whose type comes from the outer constructor.
    let (prefix, _) = INPUT.split_once(r#"{"ie":26,"#).unwrap();
    const NESTED: &str = r#"{"in":7,"str":{"pre":0,"str":"Box"}}
{"in":8,"str":{"pre":7,"str":"make"}}
{"in":9,"str":{"pre":7,"str":"rec"}}
{"ie":26,"const":{"name":7,"us":[]}}
{"ie":27,"const":{"name":8,"us":[]}}
{"ie":28,"forallE":{"binderInfo":"default","body":26,"name":0,"type":2}}
{"ie":29,"forallE":{"binderInfo":"default","body":8,"name":0,"type":26}}
{"ie":30,"app":{"fn":27,"arg":5}}
{"ie":31,"app":{"fn":6,"arg":30}}
{"ie":32,"forallE":{"binderInfo":"default","body":31,"name":0,"type":2}}
{"ie":33,"forallE":{"binderInfo":"default","body":13,"name":0,"type":26}}
{"ie":34,"forallE":{"binderInfo":"default","body":33,"name":0,"type":32}}
{"ie":35,"forallE":{"binderInfo":"default","body":34,"name":0,"type":29}}
{"ie":36,"lam":{"binderInfo":"default","body":17,"name":0,"type":2}}
{"ie":37,"lam":{"binderInfo":"default","body":36,"name":0,"type":32}}
{"ie":38,"lam":{"binderInfo":"default","body":37,"name":0,"type":29}}
{"inductive":{"ctors":[{"isUnsafe":false,"levelParams":[],"numParams":0,"cidx":0,"induct":7,"name":8,"numFields":1,"type":28}],"recs":[{"isUnsafe":false,"levelParams":[5],"numParams":0,"all":[7],"k":false,"name":9,"numIndices":0,"numMinors":1,"numMotives":1,"rules":[{"ctor":8,"nfields":1,"rhs":38}],"type":35}],"types":[{"isUnsafe":false,"levelParams":[],"numParams":0,"hasEta":true,"hasLargeElim":true,"hasProjections":true,"isImpredicative":false,"isK":false,"all":[7],"ctors":[8],"name":7,"type":0,"numIndices":0,"numNested":0,"isRec":false}]}}
{"ie":39,"const":{"name":9,"us":[2]}}
{"ie":40,"lam":{"binderInfo":"default","body":0,"name":0,"type":26}}
{"ie":41,"app":{"fn":39,"arg":40}}
{"ie":42,"app":{"fn":41,"arg":25}}
{"ie":43,"app":{"fn":42,"arg":6}}
{"ie":44,"forallE":{"binderInfo":"default","body":43,"name":0,"type":1}}
{"ie":45,"forallE":{"binderInfo":"default","body":44,"name":0,"type":26}}
{"ie":46,"lam":{"binderInfo":"default","body":5,"name":0,"type":1}}
{"ie":47,"lam":{"binderInfo":"default","body":46,"name":0,"type":26}}
{"thm":{"all":[6],"levelParams":[],"name":6,"type":45,"value":47}}
"#;
    for (result, expected) in [("1", true), ("2", false)] {
        let input = prefix.replace("RESULT", result) + NESTED;
        // 3.1 derives both families' eta permissions from their constructors.
        let legacy = input.replace("3.2.0", "3.1.0").replace(
            r#""hasEta":true,"hasLargeElim":true,"hasProjections":true,"isImpredicative":false,"isK":false"#,
            r#""isReflexive":false"#,
        );
        for fixture in [input, legacy] {
            let outcome =
                crate::Run::new(false).check(&mut std::io::Cursor::new(&fixture), &mut Vec::new());
            assert_eq!(outcome == crate::Outcome::Accept, expected);
            assert_eq!(graph_checks_theorem(&fixture), expected);
        }
    }

    // Lift the families and motives one universe for data elimination.
    // A restored helper's own eta flag is clear. The target must permit
    // eta on both a local w : Wrap and the projected b.1 : Wrap.
    let target = (prefix.replace("RESULT", "1") + NESTED)
        .replace(
            r#"{"ie":0,"sort":0}"#,
            r#"{"il":3,"succ":2}
{"ie":0,"sort":2}"#,
        )
        .replace(r#""us":[2]"#, r#""us":[3]"#);
    let disabled = target.replacen(r#""hasEta":true"#, r#""hasEta":false"#, 1);
    for (input, allowed) in [(&target, true), (&disabled, false)] {
        with_projection_fixture(input, [2, 21, 26], |d, [wrap, rec, bx]| {
            let (Node::Const(ci, _), Node::Const(bi, _)) = (d.node(rec), d.node(bx)) else {
                panic!()
            };
            let mut helper = d.k.const_view(ci).unwrap().rec().unwrap();
            assert!(helper.data_major && !helper.k);
            helper.eta = false;
            let b = d.fresh(bx).unwrap();
            let field = d.mk(Node::Proj(bi, 0, b)).unwrap();
            for x in [d.fresh(wrap).unwrap(), field] {
                let major = d.recursor_major(x, helper, true).unwrap();
                assert_eq!(major != x, allowed);
                assert_eq!(d.whnf(x).unwrap(), x);
            }
        });
    }

    // A derived major can be a cold projection or a projected function
    // applied to an argument. Change Box's field from Wrap to A → Wrap
    // in the constructor, minor and computation rule together.
    for applied in [false, true] {
        let field = if applied { 4 } else { 2 };
        let input = prefix.replace("RESULT", "1")
            + &NESTED.replacen(
                r#""name":0,"type":2}"#,
                &format!(r#""name":0,"type":{field}}}"#),
                3,
            );
        with_projection_fixture(&input, [1, 2, 25, 26], |d, [a, wrap, rec, bx]| {
            let Node::Const(ci, _) = d.node(bx) else {
                panic!()
            };
            let x = d.fresh(bx).unwrap();
            let projection = d.mk(Node::Proj(ci, 0, x)).unwrap();
            let major = if applied {
                let arg = d.fresh(a).unwrap();
                d.apps(projection, &[arg]).unwrap()
            } else {
                projection
            };
            let annotated = d.mk(Node::Ascribed(wrap, major)).unwrap();
            for value in [major, annotated] {
                let call = d.apps(rec, &[value]).unwrap();
                assert_eq!(d.info(value).known(), NONE);
                assert_eq!(d.whnf(call).unwrap(), a);
                assert_eq!(d.info(value).ty(), NONE);
                assert_eq!(d.infer(value).unwrap(), wrap);
            }
        });
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn repeated_successor_demands_share_a_wide_numeral() {
    with_projection_fixture(&binary_fixture(), [104, 5], |d, [nat, flag]| {
        let (_, _, s) = d.k.nat_ctors().unwrap().unwrap();
        let succ = d.mk(Node::Const(s, 0)).unwrap();
        let base = d.small(u64::MAX).unwrap();
        let inner = d.apps(succ, &[base]).unwrap();
        let term = d.apps(succ, &[inner]).unwrap();
        let value = d.natural_operand(term).unwrap().unwrap();
        assert!(matches!(d.node(value), Node::Wide(_)));
        assert_eq!(d.natural_operand(term).unwrap(), Some(value));
        assert_eq!(d.whnf(term).unwrap(), value);
        assert_eq!(d.info(term).ty(), NONE);
        let two = d.small(2).unwrap();
        let expected = d.arithmetic(Operation::Add, base, two).unwrap();
        assert!(d.natural_order(value, expected).unwrap().is_eq());
        d.check(term, nat).unwrap();
        let bad = d.apps(succ, &[flag]).unwrap();
        assert_eq!(d.natural_operand(bad).unwrap(), None);
        assert!(d.check(bad, nat).is_err());
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn earlier_wide_results_survive_a_long_chain() {
    with_projection_fixture(&binary_fixture(), [], |d, []| {
        let one = d.small(1).unwrap();
        let width = d.small(1 << 20).unwrap();
        let mut n = d.arithmetic(Operation::ShiftLeft, one, width).unwrap();
        let mut saved = n;
        for i in 0..128 {
            n = d.arithmetic(Operation::Add, n, one).unwrap();
            if i == 39 {
                saved = n;
            }
        }
        // Reading an earlier result used to exhaust the 32-level replay stack.
        let delta = d.arithmetic(Operation::Sub, n, saved).unwrap();
        let expected = d.small(88).unwrap();
        assert!(d.natural_order(delta, expected).unwrap().is_eq());
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
pub(super) fn with_projection_fixture<const N: usize, T>(
    input: &str,
    slots: [u32; N],
    check: impl Fn(&mut Dag<'_, '_, '_, '_>, [Id; N]) -> T,
) -> T {
    use crate::check::environment::validation::stream::with_theorem_fixture;
    with_theorem_fixture(input, |env, _, scope, decoder, b| {
        let (names, source, exprs) = decoder.syntax();
        let universes = source.original_scope();
        let mut levels = Levels::worker();
        levels
            .advance_original(scope.level_end, source, universes)
            .unwrap();
        levels.start_graph().unwrap();
        let stack = StackRange::default();
        let mut k = Kernel::new_in(env, names, exprs, &mut levels, b, scope, stack);
        k.init().unwrap();
        let mut d = Dag::new(&mut k);
        let values = slots.map(|slot| {
            let id = exprs.resolve_slot(slot, d.k.b).unwrap();
            d.eval(id, 0, NONE).unwrap()
        });
        let result = check(&mut d, values);
        assert_eq!(d.k.depth, 0);
        result
    })
}

#[cfg(all(test, not(target_family = "wasm")))]
pub(super) fn literal_field_fixture(middle: u32, index: u32, proof: u32) -> String {
    // pack.{u} x y z := Parcel.make (combine.{u} x z) z
    // reverse x y z := Parcel.make z x
    // half := Parcel.make low has function type.
    // Check switchProperty ((pack.{0} low middle high).field) at the end.
    let fixture = include_str!("../../../../../tests/recursor_fields.ndjson");
    let (prefix, _) = fixture.split_once(r#"{"in":43,"#).unwrap();
    let suffix = r#"{"in":43,"str":{"pre":0,"str":"combine"}}
{"in":44,"str":{"pre":0,"str":"pack"}}
{"in":45,"str":{"pre":0,"str":"reverse"}}
{"in":46,"str":{"pre":0,"str":"half"}}
{"in":47,"str":{"pre":0,"str":"projected"}}
{"ie":135,"forallE":{"binderInfo":"default","type":3,"name":0,"body":29}}
{"axiom":{"isUnsafe":false,"levelParams":[1],"name":43,"type":135}}
{"ie":136,"forallE":{"binderInfo":"default","type":3,"name":0,"body":85}}
{"ie":137,"const":{"name":43,"us":[2]}}
{"ie":138,"app":{"fn":137,"arg":39}}
{"ie":139,"app":{"fn":138,"arg":8}}
{"ie":140,"app":{"fn":90,"arg":139}}
{"ie":141,"app":{"fn":140,"arg":8}}
{"ie":142,"lam":{"binderInfo":"default","type":3,"name":0,"body":141}}
{"ie":143,"lam":{"binderInfo":"default","type":3,"name":0,"body":142}}
{"ie":144,"lam":{"binderInfo":"default","type":3,"name":0,"body":143}}
{"def":{"all":[44],"hints":"abbrev","levelParams":[1],"name":44,"safety":"safe","type":136,"value":144}}
{"ie":145,"const":{"name":44,"us":[0]}}
{"ie":146,"const":{"name":44,"us":[1]}}
{"ie":147,"const":{"name":43,"us":[0]}}
{"ie":148,"const":{"name":43,"us":[1]}}
{"ie":149,"app":{"fn":90,"arg":8}}
{"ie":150,"app":{"fn":149,"arg":39}}
{"ie":151,"lam":{"binderInfo":"default","type":3,"name":0,"body":150}}
{"ie":152,"lam":{"binderInfo":"default","type":3,"name":0,"body":151}}
{"ie":153,"lam":{"binderInfo":"default","type":3,"name":0,"body":152}}
{"def":{"all":[45],"hints":"abbrev","levelParams":[],"name":45,"safety":"safe","type":136,"value":153}}
{"ie":154,"const":{"name":45,"us":[]}}
{"ie":155,"app":{"fn":90,"arg":9}}
{"def":{"all":[46],"hints":"abbrev","levelParams":[],"name":46,"safety":"safe","type":84,"value":155}}
{"ie":156,"const":{"name":46,"us":[]}}
{"ie":157,"app":{"fn":9,"arg":5}}
{"ie":158,"app":{"fn":145,"arg":9}}
{"ie":159,"app":{"fn":158,"arg":MIDDLE}}
{"ie":160,"app":{"fn":159,"arg":5}}
{"ie":161,"proj":{"idx":INDEX,"struct":160,"typeName":29}}
{"ie":162,"app":{"fn":26,"arg":161}}
{"thm":{"all":[47],"levelParams":[],"name":47,"type":162,"value":PROOF}}
"#;
    prefix.to_owned()
        + &suffix
            .replace("MIDDLE", &middle.to_string())
            .replace("INDEX", &index.to_string())
            .replace("PROOF", &proof.to_string())
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn literal_field_does_not_authorize_the_subject() {
    use crate::{Outcome, Run};
    // 9 = low, 3 = Switch, 157 = low high (ill-typed), 133/134 prove
    // the property of low/high respectively. The middle argument is unused.
    for (middle, index, proof, expected) in [
        (9, 1, 134, Outcome::Accept),
        (9, 1, 133, Outcome::Reject),
        (9, 0, 134, Outcome::Reject),
        (9, 2, 134, Outcome::Reject),
        (3, 1, 134, Outcome::Reject),
        (157, 1, 134, Outcome::Reject),
    ] {
        let input = literal_field_fixture(middle, index, proof);
        let public = Run::new(false).check(&mut std::io::Cursor::new(&input), &mut Vec::new());
        assert_eq!(public, expected, "public {middle} {index} {proof}");
        assert_eq!(
            graph_checks_theorem(&input),
            expected == Outcome::Accept,
            "graph {middle} {index} {proof}"
        );
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn literal_field_reopens_syntax_and_keeps_original_obligations() {
    let input = literal_field_fixture(9, 1, 134);
    with_projection_fixture(
        &input,
        [3, 5, 9, 83, 145, 146, 147, 148, 154, 156, 157, 160, 161],
        |d, slots| {
            let [
                switch,
                hi,
                lo,
                parcel,
                pack0,
                pack1,
                combine0,
                combine1,
                reverse,
                half,
                invalid,
                subject,
                original,
            ] = slots;
            let Node::Const(sci, _) = d.node(parcel) else {
                panic!()
            };
            let Node::Const(other, _) = d.node(switch) else {
                panic!()
            };
            // Core reduction can precede source inference. It must leave both
            // the original application and its unselected operands available.
            assert!(d.node(original) == Node::Proj(sci, 1, subject));
            assert_eq!(d.whnf(original).unwrap(), hi);
            assert_eq!(d.info(subject).normal(), NONE);
            assert_eq!(d.info(subject).ty(), NONE);
            assert_eq!(d.infer(original).unwrap(), switch);

            // Same syntax, a new universe instance, then a changed scope.
            // Compare against an independently assembled application and the
            // ordinary whole-subject reduction, including the skipped middle slot.
            let local = d.fresh(switch).unwrap();
            for (f, g, x, z) in [
                (pack0, combine0, lo, hi),
                (pack1, combine1, lo, hi),
                (pack0, combine0, local, lo),
                (pack0, combine0, hi, local),
            ] {
                let call = d.apps(f, &[x, hi, z]).unwrap();
                let expected = d.apps(g, &[x, z]).unwrap();
                assert_eq!(d.demand_field(sci, 0, call).unwrap(), Some(expected));
                assert_eq!(d.info(call).normal(), NONE);
                let w = d.whnf(call).unwrap();
                assert_eq!(d.constructor_field(sci, 0, w).unwrap(), Some(expected));
                assert_eq!(d.constructor_field(sci, 1, w).unwrap(), Some(z));
            }

            // A field cannot be selected at another arity,
            // for another family or on an incomplete constructor.
            let partial = d.apps(pack0, &[lo, hi]).unwrap();
            let reverse_call = d.apps(reverse, &[lo, lo, hi]).unwrap();
            assert_eq!(d.demand_field(sci, 1, subject).unwrap(), Some(hi));
            assert_eq!(d.demand_field(other, 1, subject).unwrap(), None);
            assert_eq!(d.demand_field(sci, 2, subject).unwrap(), None);
            assert_eq!(d.demand_field(sci, 1, partial).unwrap(), None);
            assert_eq!(d.demand_field(sci, 0, half).unwrap(), None);
            assert_eq!(d.demand_field(sci, 1, reverse_call).unwrap(), Some(lo));

            // A failed probe is never a completed reduction.
            assert_eq!(d.demand_field(sci, 1, subject).unwrap(), Some(hi));
            let saved = d.k.limit;
            d.k.limit_total(d.k.steps);
            assert!(matches!(d.demand_field(sci, 1, subject), Err(KErr::Abort)));
            d.k.restore_limit(saved);

            // An error outside the selected field still blocks verification.
            let bad = d.apps(pack0, &[lo, invalid, hi]).unwrap();
            let projection = d.mk(Node::Proj(sci, 1, bad)).unwrap();
            assert_eq!(d.whnf(projection).unwrap(), hi);
            assert!(matches!(
                d.infer(projection),
                Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
            ));
            assert_eq!(d.info(projection).ty(), NONE);
            assert_eq!(d.info(bad).ty(), NONE);
            for x in [partial, half] {
                let p = d.mk(Node::Proj(sci, 0, x)).unwrap();
                assert!(matches!(d.whnf(p), Ok(_) | Err(KErr::Unsupported)));
                assert!(matches!(d.infer(p), Err(KErr::Unsupported)));
                assert_eq!(d.info(p).ty(), NONE);
            }
        },
    );
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn stuck_projection_compares_the_complete_neutral_subject() {
    let fixture = include_str!("../../../../../tests/recursor_fields.ndjson");
    with_projection_fixture(
        fixture,
        [3, 5, 9, 26, 83, 84],
        |d, [switch, hi, lo, at, parcel, make]| {
            let Node::Const(ci, _) = d.node(parcel) else {
                panic!()
            };
            // With f : Switch → Parcel, (f x).snd is stuck even when
            // comparing x would exceed both speculative allowances.
            let f = d.fresh(make).unwrap();
            let mut slow = hi;
            for _ in 0..=8 * ARGS_BUDGET {
                slow = d.mk(Node::Ascribed(switch, slow)).unwrap();
            }
            let [left, right, wrong] = [hi, slow, lo].map(|arg| {
                let receiver = d.apps(f, &[arg]).unwrap();
                let field = d.mk(Node::Proj(ci, 1, receiver)).unwrap();
                d.apps(at, &[field]).unwrap()
            });
            d.require_type_equal(left, right).unwrap();
            assert!(d.require_type_equal(left, wrong).is_err());
        },
    );
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn applied_projections_share_only_the_selected_operand() {
    // Give Parcel a function as its first field. Change the type of a
    // in the constructor, recursor minor and computation rule together.
    let fixture = include_str!("../../../../../tests/recursor_fields.ndjson");
    let (prefix, _) = fixture.split_once(r#"{"in":43,"#).unwrap();
    let prefix = prefix.replace(r#""name":32,"type":3"#, r#""name":32,"type":29"#);
    // wrap x := Parcel.make (fun y => y) x
    let input = prefix
        + r#"{"in":43,"str":{"pre":0,"str":"wrap"}}
{"in":44,"str":{"pre":0,"str":"use"}}
{"ie":135,"lam":{"binderInfo":"default","type":3,"name":0,"body":8}}
{"ie":136,"app":{"fn":90,"arg":135}}
{"ie":137,"app":{"fn":136,"arg":8}}
{"ie":138,"lam":{"binderInfo":"default","type":3,"name":0,"body":137}}
{"def":{"all":[43],"hints":"abbrev","levelParams":[],"name":43,"safety":"safe","type":84,"value":138}}
{"ie":139,"const":{"name":43,"us":[]}}
{"ie":140,"app":{"fn":139,"arg":5}}
{"ie":141,"proj":{"idx":0,"struct":140,"typeName":29}}
{"ie":142,"app":{"fn":141,"arg":9}}
{"ie":143,"app":{"fn":26,"arg":142}}
{"thm":{"all":[44],"levelParams":[],"name":44,"type":143,"value":133}}
"#;
    assert!(graph_checks_theorem(&input));
    with_projection_fixture(&input, [5, 9, 140, 141, 142], |d, [hi, lo, x, p, first]| {
        let second = d.apps(p, &[hi]).unwrap();
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps);
        assert!(matches!(d.whnf(first), Err(KErr::Abort)));
        d.k.restore_limit(saved);
        assert_eq!(d.info(p).whnf, NONE);
        assert_eq!(d.whnf(first).unwrap(), lo);
        // Selection records the unapplied lambda without publishing its WHNF.
        let tag = d.info(p).whnf;
        assert!(tag >= TYPED_BIT && tag != NONE);
        assert!(matches!(d.node(tag ^ TYPED_BIT), Node::Lam(..)));
        assert_eq!(d.info(p).normal(), NONE);
        assert_eq!(d.info(p).ty(), NONE);
        assert_eq!(d.info(x).normal(), NONE);
        assert_eq!(d.whnf(second).unwrap(), hi);
        assert_eq!(d.whnf(p).unwrap(), tag ^ TYPED_BIT);
        assert_eq!(d.info(p).normal(), tag ^ TYPED_BIT);
    });

    // On a neutral Parcel, the projected function cannot discard its
    // argument. The chain outlasts both speculative allowances.
    with_projection_fixture(
        &input,
        [3, 5, 9, 26, 83],
        |d, [switch, hi, lo, at, parcel]| {
            let Node::Const(ci, _) = d.node(parcel) else {
                panic!()
            };
            let x = d.fresh(parcel).unwrap();
            let p = d.mk(Node::Proj(ci, 0, x)).unwrap();
            let mut slow = hi;
            for _ in 0..=8 * ARGS_BUDGET {
                slow = d.mk(Node::Ascribed(switch, slow)).unwrap();
            }
            let [left, right, wrong] = [hi, slow, lo].map(|arg| {
                let value = d.apps(p, &[arg]).unwrap();
                d.apps(at, &[value]).unwrap()
            });
            d.require_type_equal(left, right).unwrap();
            assert!(d.require_type_equal(left, wrong).is_err());
            assert_eq!(d.info(p).ty(), NONE);
        },
    );
}
