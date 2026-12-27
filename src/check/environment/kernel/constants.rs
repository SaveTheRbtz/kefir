//! Constant lookup and recognition of checked natural operations.

use super::*;

impl<'e, 'w> Kernel<'e, 'w, '_> {
    /// The name selects a supplier. Only its committed issuer bit, original
    /// source, matching parameters and full lexical comparison authorize reuse.
    pub(super) fn checked_equation_body(&mut self, theorem: NameId) -> R<Option<(ExprId, ExprId)>> {
        let Some(parent) = self.names.prefix_with_string(theorem, "eq_1", self.b)? else {
            return Ok(None);
        };
        let Some(sig) = self.env.lookup(parent, self.before, self.names, self.b)? else {
            return Ok(None);
        };
        let (Some(slot), Some(root)) = (sig.slot, sig.value) else {
            return Ok(None);
        };
        if sig.kind != StoredKind::Ordinary(Kind::Definition)
            || !self.env.entries[slot as usize].checked_original_judgment()
            || sig.parameters.len() != self.params.len()
        {
            return Ok(None);
        }
        self.b.charge_work(self.params.len() as u64)?;
        if sig.parameters != self.params {
            return Ok(None);
        }
        let mut id = root;
        for depth in 0..=source_judgments::DEPTH {
            let node = self.exprs.get(id, self.b)?;
            if node.is_application() {
                if sig.safety == Safety::Safe
                    && !self.levels.has_raw_imax_rebuild()
                    && let TypeSource::Original(ty) = sig.ty
                {
                    self.equation_carrier = self.original_pi_carrier(ty, depth)?;
                }
                return Ok(Some((root, id)));
            }
            let ExprKind::Lambda(_, _, body, _) = node.kind(self.exprs, self.levels, self.b)?
            else {
                break;
            };
            id = body;
        }
        Ok(None)
    }

    // Inversion of the producer's completed original Pi formation establishes
    // a type at the terminal expression under these exact syntactic domains.
    // The consumer still has to reconstruct that full context on a hit.
    fn original_pi_carrier(&mut self, ty: ExprId, depth: usize) -> R<Option<(ExprId, ExprId)>> {
        let mut id = ty;
        self.b.charge_work(1 + depth as u64)?;
        for _ in 0..depth {
            let n = self.exprs.get(id, self.b)?;
            let ExprKind::Pi(_, _, body, _) = n.kind(self.exprs, self.levels, self.b)? else {
                return Ok(None);
            };
            id = body;
        }
        let n = self.exprs.get(id, self.b)?;
        Ok((n.is_application() && n.loose_range() != 0 && !n.has_free()).then_some((ty, id)))
    }

    /// Some means the direct constant has this exact original type and ordered
    /// identity arguments. The payload says whether its checked source can
    /// discharge formation. Every theorem still checks its current proof body.
    pub(super) fn checked_alias_source(&mut self, request: &Request<'_>) -> R<Option<bool>> {
        let Some(body) = request.value else {
            return Ok(None);
        };
        if !matches!(request.kind, Kind::Definition | Kind::Theorem)
            || body.slot() as usize >= self.expression_end
            || request.ty.slot() as usize >= self.expression_end
        {
            return Ok(None);
        }
        let node = self.exprs.get(body, self.b)?;
        let ExprKind::Constant(name, arguments) = node.kind(self.exprs, self.levels, self.b)?
        else {
            return Ok(None);
        };
        let site = ConstantUse {
            name,
            arguments,
            parameters: self.params,
            before: self.before,
            formation: None,
            mode: self.mode,
            expression_end: self.expression_end,
            level_end: self.level_end,
        };
        let signature = match self.env.check_use(&site, self.levels, self.names, self.b) {
            Ok(s) => s,
            Err(UseError::Resource(e)) => return Err(e.into()),
            Err(_) => return Ok(None),
        };
        let Some(slot) = signature.slot else {
            return Ok(None);
        };
        if signature.kind != StoredKind::Ordinary(request.kind)
            || signature.ty != TypeSource::Original(request.ty)
            || signature.parameters.len() != self.params.len()
        {
            return Ok(None);
        }
        // check_use proved arity. Prepay the extra identity comparisons once.
        self.b.charge_work(arguments.len() as u64)?;
        for ((&level, &formal), &caller) in
            arguments.iter().zip(signature.parameters).zip(self.params)
        {
            if formal != caller
                || level.slot() as usize >= self.level_end
                || !matches!(self.levels.get(level, self.b)?.kind(), LevelKind::Param(n) if n == formal)
            {
                return Ok(None);
            }
        }
        Ok(Some(
            request.kind == Kind::Definition
                || self.env.entries[slot as usize].checked_original_judgment(),
        ))
    }

    /// The matcher proved that the alias and its supplier share the original
    /// statement and ordered formals. Every effective formal must preserve its
    /// sole decoded handle, so substitution preserves even compound levels in
    /// this statement. The memo key remains the real constant and instance.
    pub(super) fn seed_alias_type(&mut self, body: ExprId, expected: u32) -> R<()> {
        if self.params.is_empty() || self.levels.has_raw_imax_rebuild() {
            return Ok(());
        }
        let value = self.eval(body, 0, 0)?;
        let Val::Const {
            ci, li, spine: 0, ..
        } = self.vals[value as usize]
        else {
            return Ok(());
        };
        if li == 0 || cache_get!(ConstType, self.const_type, &(ci, li)).is_some() {
            return Ok(());
        }
        let span = self.const_view(ci)?.params;
        let params = super::super::view(&self.env.names, span)?;
        if params.len() != self.li_levels(li).len() {
            return Err(ResourceError::Invariant.into());
        }
        if !self.identity_arguments(params, li)? {
            return Ok(());
        }
        cache_map_put!(
            ConstType,
            self.b,
            &mut self.reserved,
            &mut self.const_type,
            (ci, li),
            expected,
        )?;
        Ok(())
    }

    // Validated signatures have distinct formal names. Both callers have
    // checked arity before comparing the ordered actuals.
    fn identity_arguments(&mut self, params: &[NameId], li: u32) -> R<bool> {
        debug_assert_eq!(params.len(), self.li_levels(li).len());
        self.b.charge_work(
            (params.len() as u64)
                .checked_mul(Levels::DECODED_PARAM_SEARCH_WORK)
                .ok_or(ResourceError::Counter)?,
        )?;
        for (i, &formal) in params.iter().enumerate() {
            let canonical = self.names.summary(formal, self.b)?.canonical;
            if !self
                .levels
                .unique_decoded_param(canonical, self.li_levels(li)[i])
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // Only change the substitution used to evaluate an original template.
    // The constant value and its type/body memo keep their full level list.
    // A matching parameter name alone would allow a second decoded handle.
    // Reuse requires each actual to be the unique original handle for that
    // formal, and no raw imax that active substitution could rebuild.
    fn eval_template(&mut self, e: ExprId, li: u32, declared: &[NameId]) -> R<u32> {
        if li != 0
            && self.formation.is_none()
            && self.checked_context.is_none()
            && self.quot_types.is_none()
            && (e.slot() as usize) < self.expression_end
            && !self.levels.has_raw_imax_rebuild()
        {
            let inst = self.linsts[li as usize];
            let params = match &inst.owner {
                InstanceOwner::Singleton(n) => std::slice::from_ref(n),
                InstanceOwner::Pair(pair) => pair.as_slice(),
                InstanceOwner::Committed(span) => super::super::view(&self.env.names, *span)?,
                InstanceOwner::Declared { .. } => return self.eval(e, 0, li),
            };
            if params == declared && self.identity_arguments(params, li)? {
                return self.eval(e, 0, 0);
            }
        }
        self.eval(e, 0, li)
    }

    pub(super) fn canon(&mut self, n: NameId) -> R<u32> {
        Ok(self.names.summary(n, self.b)?.canonical)
    }
    // A constant owns indices into the same append-only prefix as its graph.
    pub(super) fn const_info(&mut self, n: NameId) -> R<u32> {
        let canon = self.canon(n)?;
        if let Some(&ci) = cache_get!(ConstByCanon, self.const_by_canon, &canon) {
            return Ok(ci);
        }
        let info = self.read_const_info(n, canon)?;
        let ci = u32::try_from(self.consts.len()).map_err(|_| ResourceError::Counter)?;
        room(self.b, &mut self.reserved, &mut self.consts, 1)?;
        self.consts.push(info);
        cache_map_put!(
            ConstByCanon,
            self.b,
            &mut self.reserved,
            &mut self.const_by_canon,
            canon,
            ci,
        )?;
        Ok(ci)
    }
    #[inline(always)]
    pub(super) fn const_view(&mut self, ci: u32) -> R<&CInfo> {
        let info = self
            .consts
            .get(ci as usize)
            .ok_or(ResourceError::Invariant)?;
        #[cfg(feature = "cache-stats")]
        if self.constant_epoch != 1 {
            cache_event!(Views, lookup(info.epoch == self.constant_epoch));
        }
        if info.epoch != self.constant_epoch {
            return self.refresh_view(ci);
        }
        Ok(&self.consts[ci as usize])
    }
    // An increasing declaration frontier preserves a committed signature.
    // Natural recognizers and selector probes belong to the current attempt.
    // Quotient descriptors can additionally depend on its private schema.
    #[cold]
    fn refresh_view(&mut self, ci: u32) -> R<&CInfo> {
        if self.consts[ci as usize].quot().is_some() {
            let info = &self.consts[ci as usize];
            self.consts[ci as usize] = self.read_const_info(info.name, info.canon)?;
        } else {
            let initial = self.initial_selector(self.consts[ci as usize].delta());
            let row = &mut self.consts[ci as usize];
            row.natop = 0;
            row.natpred = 0;
            if let Body::Plain { selector, .. } = &mut row.body {
                *selector = initial;
            }
            row.epoch = self.constant_epoch;
        }
        Ok(&self.consts[ci as usize])
    }
    #[inline(always)]
    pub(super) fn const_view_mut(&mut self, ci: u32) -> R<&mut CInfo> {
        self.const_view(ci)?;
        Ok(&mut self.consts[ci as usize])
    }
    fn initial_selector(&self, delta: Option<(u8, u32)>) -> Selector {
        match delta {
            Some((2, _)) => Selector::Unknown,
            _ => Selector::Other,
        }
    }

    fn read_const_info(&mut self, n: NameId, canon: u32) -> R<CInfo> {
        let env = self.env;
        let Some(sig) = env.lookup_visible(n, self.before, self.formation, self.names, self.b)?
        else {
            return no();
        };
        if sig.safety != Safety::Safe {
            return no();
        }
        let ty = match sig.ty {
            TypeSource::Original(t) => Some(t),
            // Explicit schemas belong to the current private checking session.
            // Ordinary checks can also read a structurally confirmed original.
            TypeSource::Quotient(role) => match self.quot_types {
                Some(q) => Some(q[role.index()]),
                // A staged consumer can use an older committed quotient. Its
                // closed descriptor was compared with the independently built
                // schema. Those types use only parameters, zero and (in 3.2)
                // max(1, u). Structural comparison distinguishes max from
                // imax, so an unrelated raw imax cannot affect a confirmed
                // descriptor. A staged role has no such slot.
                None if sig.slot.is_some_and(|slot| (slot as usize) < env.len())
                    && self.mode == Mode::Safe
                    && !self.exprs.is_renumbered()
                    && let Some(ty) =
                        self.env.quotient.as_ref().and_then(|package| {
                            package.original_type(role, self.expression_end)
                        }) =>
                {
                    Some(ty)
                }
                None => {
                    self.wants_quot = true;
                    None
                }
            },
            TypeSource::Auxiliary(slot) => {
                // Only this live phase's checked signature supplies a type.
                // Its template and level pools are immutable until this
                // query retires. const_type evaluates it at the use's levels.
                if self.checked_context.is_none() || self.formation.is_none() {
                    return no();
                }
                let pool = env
                    .stage
                    .and_then(|stage| stage.auxiliary)
                    .ok_or(ResourceError::Invariant)?;
                if slot >= pool.expression_end
                    || pool.expression_end as usize > self.exprs.len()
                    || pool.level_end.get() as usize > self.levels.len()
                {
                    return Err(ResourceError::Invariant.into());
                }
                Some(self.exprs.resolve_slot(slot, self.b)?)
            }
        };
        let delta = match (sig.kind, sig.value) {
            (StoredKind::Ordinary(Kind::Definition), Some(_)) => Some(match sig.hint {
                Some(Hint::Abbrev) => (2, 0),
                Some(Hint::Opaque) | None => (0, 0),
                Some(Hint::Regular(bytes)) => {
                    let mut h = 0u32;
                    // A height outside u32 is not a Lean hint: decline, as
                    // the ordinary route does.
                    for &d in bytes {
                        if !d.is_ascii_digit() {
                            return no();
                        }
                        h = match h
                            .checked_mul(10)
                            .and_then(|h| h.checked_add((d - b'0') as u32))
                        {
                            Some(h) => h,
                            None => return no(),
                        };
                    }
                    (1, h)
                }
            }),
            (StoredKind::Ordinary(Kind::Theorem), Some(_))
                if self.levels.profile().theorems_unfold() =>
            {
                Some((0, 0))
            }
            _ => None,
        };
        let entry = env
            .entries
            .get(sig.slot.ok_or(ResourceError::Invariant)? as usize)
            .ok_or(ResourceError::Invariant)?;
        let mut info = CInfo {
            name: sig.name,
            canon,
            ty,
            params: entry.parameters,
            epoch: self.constant_epoch,
            natop: 0,
            natpred: 0,
            nonproof: u16::MAX,
            body: Body::Plain {
                value: sig.value,
                delta,
                selector: self.initial_selector(delta),
            },
        };
        match sig.kind {
            StoredKind::Quotient(role) => info.body = Body::Quot(role),
            StoredKind::Signature(SignatureKind::Recursor) => {
                if let Some(r) = env.recursor(n, self.before.min(env.len()), self.names, self.b)? {
                    info.body = Body::Rec(Rec {
                        family: self.canon(r.family)?,
                        k: r.k,
                        eta: r.num_indices == 0
                            && r.rules.len() == 1
                            && if matches!(
                                self.levels.profile(),
                                crate::check::rules::RuleProfile::LeanExport320
                            ) {
                                // For a restored helper this is the auxiliary
                                // permission, not the prior target family's eta.
                                r.eta
                            } else {
                                env.inductive(
                                    r.family,
                                    self.before.min(env.len()),
                                    self.names,
                                    self.b,
                                )?
                                .is_some_and(|i| i.permissions.has_eta())
                            },
                        common: r.common_prefix,
                        cparams: r.constructor_params,
                        nidx: r.num_indices,
                        data_major: r.data_major,
                        rules: r.rule_span,
                    });
                }
            }
            StoredKind::Signature(SignatureKind::Constructor) => {
                if let Some(c) =
                    env.constructor(n, self.before.min(env.len()), self.names, self.b)?
                {
                    info.body = Body::Ctor((self.canon(c.family)?, c.index));
                }
            }
            StoredKind::Signature(SignatureKind::Inductive) => {
                if let Some(i) = env.inductive(n, self.before.min(env.len()), self.names, self.b)? {
                    info.body = Body::Ind(Ind {
                        nparams: i.num_params,
                        nidx: i.num_indices,
                        nonrecursive: i.nonrecursive,
                        permissions: i.permissions,
                        ctors: i.rule_span,
                    });
                }
            }
            _ => {}
        }
        Ok(info)
    }
    pub(super) fn const_type(&mut self, ci: u32, li: u32) -> R<u32> {
        if let Some(&v) = cache_get!(ConstType, self.const_type, &(ci, li)) {
            return Ok(v);
        }
        let env = self.env;
        let info = self.const_view(ci)?;
        let params = super::super::view(&env.names, info.params)?;
        let Some(ty) = info.ty else {
            return no();
        };
        let v = self.eval_template(ty, li, params)?;
        cache_map_put!(
            ConstType,
            self.b,
            &mut self.reserved,
            &mut self.const_type,
            (ci, li),
            v,
        )?;
        Ok(v)
    }
    /// Only inspect binders that this application can consume. A shorter
    /// prefix leaves the answer unknown for later applications.
    pub(super) fn selector(&mut self, ci: u32, supplied: u32) -> R<Selector> {
        let info = self.const_view(ci)?;
        if !matches!(info.selector(), Selector::Unknown) {
            return Ok(info.selector());
        }
        let Some(mut body) = info.value() else {
            return Ok(Selector::Other);
        };
        // Only abbreviations start with an unknown selector.
        debug_assert!(matches!(info.delta(), Some((2, _))));
        let mut arity = 0;
        let shape = loop {
            self.step()?;
            match self
                .exprs
                .get(body, self.b)?
                .kind(self.exprs, self.levels, self.b)?
            {
                ExprKind::Lambda(_, _, next, _) => {
                    if arity == supplied {
                        return Ok(Selector::Unknown);
                    }
                    arity += 1;
                    body = next;
                }
                ExprKind::Projection(..) => {
                    break Selector::Projection { arity, body };
                }
                _ => break Selector::Other,
            }
        };
        if let Body::Plain { selector, .. } = &mut self.const_view_mut(ci)?.body {
            *selector = shape;
        }
        Ok(shape)
    }

    pub(super) fn const_body(&mut self, ci: u32, li: u32) -> R<u32> {
        if let Some(&v) = cache_get!(ConstBody, self.const_body, &(ci, li)) {
            return Ok(v);
        }
        let env = self.env;
        let info = self.const_view(ci)?;
        let params = super::super::view(&env.names, info.params)?;
        let Some(body) = info.value() else {
            return no();
        };
        let v = self.eval_template(body, li, params)?;
        cache_map_put!(
            ConstBody,
            self.b,
            &mut self.reserved,
            &mut self.const_body,
            (ci, li),
            v,
        )?;
        Ok(v)
    }
    pub(super) fn nat_ctors(&mut self) -> R<Option<(u32, u32, u32)>> {
        if let Some(c) = self.nat_ctors {
            return Ok(Some(c));
        }
        let env = self.env;
        let Some((nat, zero, succ)) = env.natural_constructors(
            self.before,
            self.formation,
            self.expression_end,
            self.exprs,
            self.b,
        )?
        else {
            return Ok(None);
        };
        let c = (
            self.const_info(nat)?,
            self.const_info(zero)?,
            self.const_info(succ)?,
        );
        self.nat_ctors = Some(c);
        Ok(Some(c))
    }
    pub(super) fn nat_type(&mut self) -> R<u32> {
        if self.nat_type != NONE {
            return Ok(self.nat_type);
        }
        let Some((nat, _, _)) = self.nat_ctors()? else {
            return no();
        };
        let v = self.push(Val::constant(nat, 0, 0))?;
        self.nat_type = v;
        Ok(v)
    }
    pub(super) fn natop(&mut self, ci: u32) -> R<Option<crate::check::natural::Operation>> {
        use crate::check::natural::Operation;
        const OPS: [Operation; 12] = [
            Operation::Add,
            Operation::Mul,
            Operation::Pow,
            Operation::Sub,
            Operation::Div,
            Operation::Mod,
            Operation::Gcd,
            Operation::Land,
            Operation::Lor,
            Operation::Xor,
            Operation::ShiftLeft,
            Operation::ShiftRight,
        ];
        let info = *self.const_view(ci)?;
        if info.natop == 0 {
            let env = self.env;
            let site = ConstantUse {
                name: info.name,
                arguments: &[],
                parameters: self.params,
                before: self.before,
                formation: self.formation,
                mode: self.mode,
                expression_end: self.expression_end,
                level_end: self.level_end,
            };
            let op = if info.params.is_empty() {
                match env.natural_arithmetic_kind(&site, self.levels, self.names, self.b) {
                    Ok(op) => op,
                    Err(UseError::Resource(e)) => return Err(e.into()),
                    Err(_) => None,
                }
            } else {
                None
            };
            self.const_view_mut(ci)?.natop = match op {
                None => 1,
                Some(op) => {
                    2 + OPS
                        .iter()
                        .position(|o| *o == op)
                        .ok_or(ResourceError::Invariant)? as u8
                }
            };
        }
        let code = self.const_view(ci)?.natop;
        Ok((code >= 2).then(|| OPS[(code - 2) as usize]))
    }

    /// Certified Nat predicate (same committed authority as the existing route).
    pub(super) fn natpred(&mut self, ci: u32) -> R<Option<bool>> {
        let info = *self.const_view(ci)?;
        if info.natpred == 0 {
            let env = self.env;
            let site = ConstantUse {
                name: info.name,
                arguments: &[],
                parameters: self.params,
                before: self.before,
                formation: self.formation,
                mode: self.mode,
                expression_end: self.expression_end,
                level_end: self.level_end,
            };
            let kind = if info.params.is_empty() {
                match env.natural_predicate_kind(&site, self.levels, self.names, self.b) {
                    Ok(k) => k,
                    Err(UseError::Resource(e)) => return Err(e.into()),
                    Err(_) => None,
                }
            } else {
                None
            };
            self.const_view_mut(ci)?.natpred = match kind {
                None => 1,
                Some(true) => 2,
                Some(false) => 3,
            };
        }
        Ok(match self.const_view(ci)?.natpred {
            2 => Some(true),
            3 => Some(false),
            _ => None,
        })
    }

    // ---------- evaluation ----------
}

#[test]
fn only_exact_universe_identities_skip_template_substitution() {
    use crate::syntax::expressions::{BinderInfo, ExprKind::*};
    use crate::syntax::names::Component;

    let mut b = Budget::new();
    let mut names = Names::new(&mut b).unwrap();
    let [u, v, alias, f] = ["u", "v", "u", "f"].map(|s| {
        names
            .append(NameId::ANONYMOUS, Component::String(s), &mut b)
            .unwrap()
    });
    let mut levels = Levels::new(&mut b).unwrap();
    let [a, c] = [u, v].map(|n| {
        let l = levels.append(LevelKind::Param(n), &names, &mut b).unwrap();
        levels.observe_decoded_param(n, l, &names, &mut b).unwrap();
        l
    });
    let mut exprs = Expressions::default();
    let mut push = |k| exprs.append(k, &levels, &names, &mut b).unwrap();
    let dom = push(Sort(a));
    let cod = push(Sort(c));
    // def f.{u,v} (A : Sort u) (_ : Sort v) : Sort u := A
    let tail = push(Pi(NameId::ANONYMOUS, cod, dom, BinderInfo::Default));
    let ty = push(Pi(NameId::ANONYMOUS, dom, tail, BinderInfo::Default));
    let a_ref = push(Bound(1));
    let inner = push(Lambda(NameId::ANONYMOUS, cod, a_ref, BinderInfo::Default));
    let body = push(Lambda(NameId::ANONYMOUS, dom, inner, BinderInfo::Default));
    let mut env = Environment::default();
    env.publish_validated(
        &Request {
            kind: Kind::Definition,
            name: f,
            parameters: &[u, v],
            ty,
            value: Some(body),
            all: &[f],
            safety: Safety::Safe,
            hint: Some(Hint::Abbrev),
        },
        &names,
        &mut b,
    )
    .unwrap();

    let scope = Scope {
        formation: None,
        parameters: &[u, v],
        before: env.len(),
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let mut lane = Lane::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.init().unwrap();
    let (ci, id) = k.inference_instance(f, &[a, c], 0, true).unwrap();
    let (_, swap) = k.inference_instance(f, &[c, a], 0, true).unwrap();
    assert_ne!(id, 0);
    assert_eq!(k.li_levels(id), &[a, c]);
    let identity = k.const_type(ci, id).unwrap();
    let reversed = k.const_type(ci, swap).unwrap();
    let subst = |k: &Kernel<'_, '_, '_>, t: u32| match k.vals[t as usize] {
        Val::Pi(cl) | Val::Lam(cl) => cl.li,
        _ => panic!("expected binder"),
    };
    assert_eq!(subst(&k, identity), 0);
    assert_eq!(subst(&k, reversed), swap);
    let domain = k.binder_dom(reversed).unwrap();
    assert!(matches!(k.vals[domain as usize], Val::Sort(l) if l == c));
    assert_eq!(k.const_type(ci, id).unwrap(), identity);
    let wrong_formals = k.eval_template(ty, id, &[v, u]).unwrap();
    assert_eq!(subst(&k, wrong_formals), id);

    let value = k.const_body(ci, id).unwrap();
    let exchanged = k.const_body(ci, swap).unwrap();
    assert_eq!(subst(&k, value), 0);
    assert_eq!(subst(&k, exchanged), swap);
    let domain = k.binder_dom(exchanged).unwrap();
    assert!(matches!(k.vals[domain as usize], Val::Sort(l) if l == c));

    // A decoded imax can force a rebuild. Query the template directly
    // so that an earlier constant-type hit cannot skip the guard.
    let pos = k.levels.append(LevelKind::Succ(c), k.names, k.b).unwrap();
    let raw = k
        .levels
        .append(LevelKind::IMax(a, pos), k.names, k.b)
        .unwrap();
    k.levels.observe_input_imax(raw).unwrap();
    let rebuild = k.eval_template(ty, id, &[u, v]).unwrap();
    assert_eq!(subst(&k, rebuild), id);

    // A second handle with a structurally equal name invalidates uniqueness.
    let duplicate = k
        .levels
        .append(LevelKind::Param(alias), k.names, k.b)
        .unwrap();
    k.levels
        .observe_decoded_param(alias, duplicate, k.names, k.b)
        .unwrap();
    assert!(!k.identity_arguments(&[u, v], id).unwrap());
}

#[test]
fn retained_constants_follow_the_committed_prefix_but_forget_local_probes() {
    use crate::syntax::names::Component;

    let mut b = Budget::new();
    let mut names = Names::new(&mut b).unwrap();
    let [f, g] = ["f", "g"].map(|s| {
        names
            .append(NameId::ANONYMOUS, Component::String(s), &mut b)
            .unwrap()
    });
    let mut levels = Levels::new(&mut b).unwrap();
    let mut exprs = Expressions::default();
    let body = exprs
        .append(ExprKind::Sort(LevelId::ZERO), &levels, &names, &mut b)
        .unwrap();
    let successor = levels
        .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
        .unwrap();
    let ty = exprs
        .append(ExprKind::Sort(successor), &levels, &names, &mut b)
        .unwrap();
    let mut env = Environment::default();
    let publish = |env: &mut Environment<'_>, name, b: &mut Budget| {
        env.publish_validated(
            &Request {
                kind: Kind::Definition,
                name,
                parameters: &[],
                ty,
                value: Some(body),
                all: &[name],
                safety: Safety::Safe,
                hint: Some(Hint::Abbrev),
            },
            &names,
            b,
        )
        .unwrap();
    };
    publish(&mut env, f, &mut b);
    let mut scope = Scope {
        formation: None,
        parameters: &[],
        before: env.len(),
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let mut lane = Lane::default();
    let mut keep = Retention::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    k.init().unwrap();
    let ci = k.const_info(f).unwrap();
    let row = k.const_view_mut(ci).unwrap();
    row.natop = 1;
    row.natpred = 1;
    let Body::Plain { selector, .. } = &mut row.body else {
        panic!()
    };
    *selector = Selector::Other;
    keep.stores_for_attempt().0.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();

    publish(&mut env, g, &mut b);
    scope.before = env.len();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    assert!(keep.stores_for_attempt().0.restore(&mut k).unwrap());
    assert_eq!(k.const_info(f).unwrap(), ci);
    assert_ne!(k.const_info(g).unwrap(), ci);
    assert_ne!(k.consts[ci as usize].epoch, k.constant_epoch);
    let row = k.const_view(ci).unwrap();
    assert_eq!((row.natop, row.natpred), (0, 0));
    assert!(matches!(row.selector(), Selector::Unknown));
    assert_eq!((row.ty, row.value()), (Some(ty), Some(body)));
    assert_eq!(k.consts[ci as usize].epoch, k.constant_epoch);
    keep.stores_for_attempt().0.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();

    scope.expression_end -= 1;
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    assert!(!keep.stores_for_attempt().0.restore(&mut k).unwrap());
    assert!(k.consts.is_empty());
}

#[test]
fn retained_quotient_uses_the_current_descriptor() {
    use crate::syntax::names::Component;
    use std::num::NonZeroU8;

    let mut b = Budget::new();
    let mut names = Names::new(&mut b).unwrap();
    let ids = ["Q", "type", "make", "lift", "induction", "u", "v"].map(|s| {
        names
            .append(NameId::ANONYMOUS, Component::String(s), &mut b)
            .unwrap()
    });
    let mut levels = Levels::new(&mut b).unwrap();
    // An unrelated raw imax is present before either descriptor is
    // queried. Only confirmation of this particular role may unlock it.
    let u = levels
        .append(LevelKind::Param(ids[5]), &names, &mut b)
        .unwrap();
    let one = levels
        .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
        .unwrap();
    let raw = levels
        .append(LevelKind::IMax(u, one), &names, &mut b)
        .unwrap();
    levels.observe_input_imax(raw).unwrap();
    assert!(levels.has_raw_imax_rebuild());
    let mut exprs = Expressions::default();
    let ty = exprs
        .append(ExprKind::Sort(LevelId::ZERO), &levels, &names, &mut b)
        .unwrap();
    let mut env = Environment::default();
    let first = QuotientRole::Type;
    let later = QuotientRole::Lift;
    env.quotient = Some(super::super::quotient::Package {
        names: ids,
        seen: NonZeroU8::new(first.mask()).unwrap(),
        descriptors: [ty.slot(); 4],
    });
    let mut stage = env.begin_stage(exprs.len(), levels.len(), &mut b).unwrap();
    for role in [
        first,
        QuotientRole::Constructor,
        later,
        QuotientRole::Induction,
    ] {
        stage = env.stage_quotient(stage, role, &names, &mut b).unwrap();
    }
    env.prepare_quotient_commit(stage, &mut b).unwrap().commit();

    let scope = Scope {
        formation: None,
        parameters: &[],
        before: env.len(),
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let mut keep = Retention::default();
    let mut lane = Lane::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    k.init().unwrap();
    let ci = k.const_info(ids[later.index() + 1]).unwrap();
    assert!(k.const_view(ci).unwrap().ty.is_none());
    assert!(k.wants_quot);
    keep.stores_for_attempt().0.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();

    // Confirmation changes authority even without a new declaration.
    env.quotient.as_mut().unwrap().seen = NonZeroU8::new(first.mask() | later.mask()).unwrap();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    assert!(keep.stores_for_attempt().0.restore(&mut k).unwrap());
    k.before = 0;
    assert!(matches!(k.const_view(ci), Err(KErr::Unsupported)));
    assert_ne!(k.consts[ci as usize].epoch, k.constant_epoch);
    k.before = scope.before;
    assert_eq!(k.const_view(ci).unwrap().ty, Some(ty));
    // A previous lookup may still need an explicit schema on retry.
    assert!(k.wants_quot);

    // No graph created with private schema IDs may be published.
    k.quot_types = Some([ty; 4]);
    keep.stores_for_attempt().0.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();
    assert!(!keep.has_published_graph());
}
