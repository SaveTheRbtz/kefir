//! Constant lookup and recognition of checked natural operations.

use super::*;

// These are kernel constant and universe-instance IDs, never value IDs.
pub(super) struct ListLiteral {
    pub(super) element: u32,
    pub(super) convert: u32,
    pub(super) nil: (u32, u32),
    pub(super) cons: (u32, u32),
    pub(super) array: Option<(u32, u32)>,
    pub(super) wrap: u32,
}
impl<'e, 'w> Kernel<'e, 'w, '_> {
    #[inline]
    pub(super) fn inference_instance(
        &mut self,
        n: NameId,
        ls: &[LevelId],
        li: u32,
        check: bool,
    ) -> R<(u32, u32)> {
        let ci = self.const_info(n)?;
        if check {
            let env = self.env;
            env.check_use(
                &ConstantUse {
                    name: n,
                    arguments: ls,
                    parameters: self.params,
                    before: self.before,
                    formation: self.formation,
                    mode: self.mode,
                    expression_end: self.expression_end,
                    level_end: self.level_end,
                },
                self.levels,
                self.names,
                self.b,
            )
            .or_else(|e| match e {
                UseError::Resource(e) => Err(e.into()),
                _ => no(),
            })?;
        }
        // Common universe lists stay on the stack. Rare longer lists
        // use a charged temporary buffer without a fixed arity cap.
        if ls.len() != self.const_view(ci)?.params.len() {
            return no();
        }
        if ls.len() > LEVEL_ARGS {
            let cli = self.wide_instance(ci, ls, li)?;
            return Ok((ci, cli));
        }
        let mut buf = [LevelId::ZERO; LEVEL_ARGS];
        for (slot, &l) in buf.iter_mut().zip(ls) {
            *slot = self.canonical_substitution(l, li)?;
        }
        let levels = &buf[..ls.len()];
        let cli = self.intern_li(ci, levels)?;
        Ok((ci, cli))
    }

    pub(super) fn byte_symbols(&mut self) -> R<[NameId; 7]> {
        self.env
            .byte_symbols(self.before, self.formation, self.names, self.b)?
            .ok_or(KErr::Abort)
    }

    // Both certificates specify List.{0}. The optional Array constructor
    // distinguishes ByteArray.mk (Array.mk ..) from String.ofList.
    fn list_literal(
        &mut self,
        [element, convert, nil, cons, wrap]: [NameId; 5],
        array: Option<NameId>,
    ) -> R<ListLiteral> {
        let zero = self.canon_level(LevelId::ZERO)?;
        let mut at_zero = |name| -> R<_> {
            let ci = self.const_info(name)?;
            Ok((ci, self.intern_li(ci, &[zero])?))
        };
        Ok(ListLiteral {
            nil: at_zero(nil)?,
            cons: at_zero(cons)?,
            array: array.map(at_zero).transpose()?,
            element: self.const_info(element)?,
            convert: self.const_info(convert)?,
            wrap: self.const_info(wrap)?,
        })
    }

    pub(super) fn byte_expansion(&mut self, bytes: &[u8]) -> R<ListLiteral> {
        let [_, uint, convert, nil, cons, array, wrap] = self.byte_symbols()?;
        self.b.charge_work(bytes.len() as u64)?;
        self.list_literal([uint, convert, nil, cons, wrap], Some(array))
    }

    pub(super) fn string_expansion(&mut self, bytes: &'w [u8]) -> R<(&'w str, ListLiteral)> {
        let env = self.env;
        let Some(symbols) = env.string_symbols(
            self.before,
            self.formation,
            self.expression_end,
            self.exprs,
            self.levels,
            self.b,
        )?
        else {
            return no();
        };
        self.b.charge_work(2 * bytes.len() as u64 + 32)?;
        let Ok(text) = std::str::from_utf8(bytes) else {
            return no();
        };

        Ok((text, self.list_literal(symbols, None)?))
    }

    pub(super) fn canon(&mut self, n: NameId) -> R<u32> {
        Ok(self.names.summary(n, self.b)?.canonical)
    }
    // A constant owns indices into the same append-only prefix as its graph.
    pub(super) fn const_info(&mut self, n: NameId) -> R<u32> {
        let canon = self.canon(n)?;
        if let Some(&ci) = cache_get!(ConstByCanon, self.graph.const_by_canon, &canon) {
            return Ok(ci);
        }
        let info = self.read_const_info(n, canon)?;
        let ci = u32::try_from(self.graph.consts.len()).map_err(|_| ResourceError::Counter)?;
        room(self.b, &mut self.reserved, &mut self.graph.consts, 1)?;
        self.graph.consts.push(info);
        cache_map_put!(
            ConstByCanon,
            self.b,
            &mut self.reserved,
            &mut self.graph.const_by_canon,
            canon,
            ci,
        )?;
        Ok(ci)
    }
    #[inline(always)]
    pub(super) fn const_view(&mut self, ci: u32) -> R<&CInfo> {
        let info = self
            .graph
            .consts
            .get(ci as usize)
            .ok_or(ResourceError::Invariant)?;
        #[cfg(feature = "cache-stats")]
        if self.graph.constant_epoch != 1 {
            cache_event!(Views, lookup(info.epoch == self.graph.constant_epoch));
        }
        if info.epoch != self.graph.constant_epoch {
            return self.refresh_view(ci);
        }
        Ok(&self.graph.consts[ci as usize])
    }
    // An increasing declaration frontier preserves a committed signature.
    // Natural recognizers belong to the current attempt.
    // Quotient descriptors can additionally depend on its private schema.
    #[cold]
    fn refresh_view(&mut self, ci: u32) -> R<&CInfo> {
        if self.graph.consts[ci as usize].quot().is_some() {
            let info = &self.graph.consts[ci as usize];
            self.graph.consts[ci as usize] = self.read_const_info(info.name, info.canon)?;
        } else {
            let row = &mut self.graph.consts[ci as usize];
            row.natop = 0;
            row.natpred = 0;
            row.epoch = self.graph.constant_epoch;
        }
        Ok(&self.graph.consts[ci as usize])
    }
    #[inline(always)]
    pub(super) fn const_view_mut(&mut self, ci: u32) -> R<&mut CInfo> {
        self.const_view(ci)?;
        Ok(&mut self.graph.consts[ci as usize])
    }
    fn read_const_info(&mut self, n: NameId, canon: u32) -> R<CInfo> {
        let env = self.env;
        let Some(sig) = env.lookup_visible(n, self.before, self.formation, self.names, self.b)?
        else {
            return no();
        };
        // Match check_use even on the short-instance path. Unsafe graphs
        // are private, so these entries cannot be restored in a safe graph.
        if self.mode == Mode::Safe && sig.safety != Safety::Safe {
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
                    self.graph.wants_quot = true;
                    None
                }
            },
            TypeSource::Auxiliary(slot) => {
                // Only this live phase's checked signature supplies a type.
                // Its template and level pools are immutable until this
                // query retires. The graph instantiates it at the use's levels.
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
                    // Lean hint heights must fit in u32.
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
            epoch: self.graph.constant_epoch,
            natop: 0,
            natpred: 0,
            nonproof: u16::MAX,
            body: Body::Plain {
                value: sig.value,
                delta,
            },
        };
        match sig.kind {
            // While the quartet is being checked, earlier roles are
            // signatures only. No eliminator computes until commit.
            StoredKind::Quotient(role)
                if sig.slot.is_some_and(|slot| (slot as usize) < env.len()) =>
            {
                info.body = Body::Quot(role);
            }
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
                        permissions: i.permissions,
                        ctors: i.rule_span,
                    });
                }
            }
            _ => {}
        }
        Ok(info)
    }
    pub(super) fn nat_ctors(&mut self) -> R<Option<(u32, u32, u32)>> {
        if let Some(c) = self.graph.nat_ctors {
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
        self.graph.nat_ctors = Some(c);
        Ok(Some(c))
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
    keep.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();

    publish(&mut env, g, &mut b);
    scope.before = env.len();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    assert!(keep.restore(&mut k).unwrap());
    assert_eq!(k.const_info(f).unwrap(), ci);
    assert_ne!(k.const_info(g).unwrap(), ci);
    assert_ne!(k.graph.consts[ci as usize].epoch, k.graph.constant_epoch);
    let row = k.const_view(ci).unwrap();
    assert_eq!((row.natop, row.natpred), (0, 0));
    assert_eq!((row.ty, row.value()), (Some(ty), Some(body)));
    assert_eq!(k.graph.consts[ci as usize].epoch, k.graph.constant_epoch);
    keep.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();

    scope.expression_end -= 1;
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    assert!(!keep.restore(&mut k).unwrap());
    assert!(k.graph.consts.is_empty());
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
        if role == later {
            // Even with all four templates, only the current prefix is
            // visible. Its staged lift can be typed but cannot compute.
            let scope = Scope {
                formation: Some(stage),
                parameters: &[],
                before: stage.before(),
                mode: Mode::Safe,
                expression_end: exprs.len(),
                level_end: levels.len(),
            };
            let mut lane = Lane::default();
            let mut k =
                Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
            k.quot_types = Some([ty; 4]);
            k.init().unwrap();
            let lift = k.const_info(ids[later.index() + 1]).unwrap();
            assert_eq!(k.const_view(lift).unwrap().ty, Some(ty));
            assert_eq!(k.const_view(lift).unwrap().quot(), None);
            let hidden = ids[QuotientRole::Induction.index() + 1];
            assert!(matches!(k.const_info(hidden), Err(KErr::Unsupported)));
            let reserved = k.reserved;
            drop(k);
            b.release(reserved).unwrap();
        }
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
    assert_eq!(k.const_view(ci).unwrap().quot(), Some(later));
    assert!(k.graph.wants_quot);
    keep.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();

    // Confirmation changes authority even without a new declaration.
    env.quotient.as_mut().unwrap().seen = NonZeroU8::new(first.mask() | later.mask()).unwrap();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    assert!(keep.restore(&mut k).unwrap());
    k.before = 0;
    assert!(matches!(k.const_view(ci), Err(KErr::Unsupported)));
    assert_ne!(k.graph.consts[ci as usize].epoch, k.graph.constant_epoch);
    k.before = scope.before;
    assert_eq!(k.const_view(ci).unwrap().ty, Some(ty));
    // A previous lookup may still need an explicit schema on retry.
    assert!(k.graph.wants_quot);

    // No graph created with private schema IDs may be published.
    k.quot_types = Some([ty; 4]);
    keep.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();
    assert!(!keep.has_published_graph());
}
