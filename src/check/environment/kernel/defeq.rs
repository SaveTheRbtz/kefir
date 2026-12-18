//! Positive definitional comparison of evaluated terms.

use super::*;

mod arguments;
mod congruence;
mod delta;
mod eta;
mod nat;
mod syntax;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Compared {
    Terms,
    NonProof,
    Types,
}

/// The weak core of this forced value is itself, and no natural-number
/// rewrite applies in this mode. The remaining head action is delta.
#[derive(Clone, Copy)]
struct CoreHead {
    priority: Option<(u8, u32)>,
}

impl<'e, 'w> Kernel<'e, 'w, '_> {
    /// Attempt-local scheduling only. Full ordered value IDs name the same
    /// operands in this graph. A hit skips an optional argument probe and
    /// continues ordinary comparison. No entry establishes inequality.
    fn remember_failed_argument_probe(&mut self, a: u32, c: u32) -> R<()> {
        if self.args_fail.len() < MAX_FAILED_ARGUMENT_PROBES {
            cache_map_put!(
                ArgsFail,
                self.b,
                &mut self.reserved,
                &mut self.args_fail,
                (a, c),
                ()
            )?;
        }
        Ok(())
    }

    // Only a pair of forced values can own a direct receipt. A forced
    // value never becomes a suspension again. Its ordinary identity and
    // the completed yes answer survive the same graph transitions.
    #[inline(always)]
    fn pair_state(&self, a: u32, c: u32) -> PairState {
        let state = self.vals.rows[a.max(c) as usize].meta.pair(a.min(c));
        cache_event!(DirectEqual, lookup(state == PairState::Confirmed));
        state
    }

    #[inline(always)]
    fn remember_forced(&mut self, key: (u32, u32)) -> R<()> {
        debug_assert!(key.0 < key.1);
        if self.vals.rows[key.1 as usize].meta.record_pair(key.0) {
            cache_event!(DirectEqual, admit(0, self.vals.len(), 0));
            return Ok(());
        }
        self.eq_ok.insert(key, (), self.b, &mut self.reserved)
    }

    pub(super) fn defeq(&mut self, a: u32, c: u32) -> R<bool> {
        self.defeq_with(a, c, Compared::Terms)
    }
    /// Each operand is a type, so its own type reduces to a sort.
    /// Sorts inhabit successor universes and cannot be propositions.
    pub(super) fn defeq_types(&mut self, a: u32, c: u32) -> R<bool> {
        self.defeq_with(a, c, Compared::Types)
    }
    /// Reduction preserves the typing information supplied by the caller.
    /// Only general term comparisons need to test for proof irrelevance.
    pub(super) fn defeq_with(&mut self, a: u32, c: u32, mode: Compared) -> R<bool> {
        if a == c {
            return Ok(true);
        }
        self.enter()?;
        let r = self.defeq_inner(a, c, mode);
        self.leave();
        r
    }
    fn defeq_inner(&mut self, a: u32, c: u32, mode: Compared) -> R<bool> {
        if let (
            Val::Delayed {
                e: e1,
                env: v1,
                li: l1,
            },
            Val::Delayed {
                e: e2,
                env: v2,
                li: l2,
            },
        ) = (self.vals[a as usize], self.vals[c as usize])
            && e1 == e2
            && l1 == l2
        {
            // These original delayed values keep their denotation when forced.
            // Reuse only completed equality in this exact scoped graph:
            // congruence's early return must not bypass positive pair reuse.
            let key = (a.min(c), a.max(c));
            if self.eq_ok.contains(&key) {
                return Ok(true);
            }
            let r = self.exprs.get(e1, self.b)?.loose_range();
            let mask = self.source_support(e1)?;
            if self.env_congruent(v1, v2, r, mask)? {
                // Keep useful forced-pair entries: early congruence may fill
                // a vacant bucket, but must not displace an existing fact.
                if self.eq_ok.bucket_vacant(&key) {
                    self.vals.rows[key.1 as usize].meta.delayed_spill(key.0);
                    self.eq_ok.insert(key, (), self.b, &mut self.reserved)?;
                }
                return Ok(true);
            }
        }
        if let (
            Val::Delayed {
                e: e1,
                env: v1,
                li: l1,
            },
            Val::Delayed {
                e: e2,
                env: v2,
                li: l2,
            },
        ) = (self.vals[a as usize], self.vals[c as usize])
            && e1 != e2
            && self.syn_bounded(e1, v1, l1, e2, v2, l2)?
        {
            return Ok(true);
        }
        let a = self.force(a)?;
        let c = self.force(c)?;
        if a == c {
            return Ok(true);
        }
        let key = if a < c { (a, c) } else { (c, a) };
        // If neither argument forwarded, neither force could have
        // changed this owner's state. A fresh representable forced
        // pair has never overflowed. Delayed pairs were checked above.
        let state = self.pair_state(a, c);
        cache_event!(FreshEqual, lookup(state == PairState::Fresh));
        if state == PairState::Confirmed || (state == PairState::Spill && self.eq_ok.contains(&key))
        {
            return Ok(true);
        }
        if let Some(r) = self.quick(a, c)? {
            if r {
                self.remember_forced(key)?;
            }
            return Ok(r);
        }
        let r = self.defeq_slow(a, c, mode)?;
        if r {
            self.remember_forced(key)?;
        }
        Ok(r)
    }
    /// Read an already available view. A retained graph may only have a
    /// stable slot. Let the ordinary route reload it when actually demanded.
    #[inline(always)]
    fn core_head(&self, v: u32, mode: Compared) -> Option<CoreHead> {
        match self.vals[v as usize] {
            Val::Const { ci, spine, .. } => {
                let view = if self.constant_epoch == 1 {
                    ci
                } else {
                    let slot = self.constant_slots.get(ci as usize)?;
                    cache_event!(Views, lookup(slot.epoch == self.constant_epoch));
                    if slot.epoch != self.constant_epoch {
                        return None;
                    }
                    slot.view
                };
                let info = self.consts.get(view as usize)?;
                if info.rec.is_some() || info.quot.is_some() {
                    return None;
                }
                if mode != Compared::Types {
                    // Never classify an unknown natural operator by probing it
                    // before proof irrelevance. Only prior negative facts suffice.
                    match self.cells.get(spine).len {
                        1 if self.nat_ctors.is_none_or(|(_, _, succ)| ci == succ) => return None,
                        2 if info.params.is_empty() && (info.natop != 1 || info.natpred != 1) => {
                            return None;
                        }
                        _ => {}
                    }
                }
                Some(CoreHead {
                    priority: info.delta,
                })
            }
            Val::Local { .. }
            | Val::Sort(_)
            | Val::Nat(_)
            | Val::Arrow { .. }
            | Val::Lam(_)
            | Val::Pi(_)
            | Val::LamTy(_) => Some(CoreHead { priority: None }),
            _ => None,
        }
    }

    /// Keep both the charge and publication order of whnf_core. They affect
    /// graph retention even when neither value takes a reduction step.
    #[inline(always)]
    fn visit_core_head(&mut self, v: u32) -> R<()> {
        let known = self.core_result(v);
        cache_event!(CoreHeads, lookup(known != NONE));
        if known == NONE {
            self.enter()?;
            self.leave();
            self.publish_core(v, v)?;
        } else {
            debug_assert_eq!(known, v);
        }
        Ok(())
    }

    // The caller has already forced both IDs, ruled out identity and
    // obtained no decision from quick on these exact values.
    fn defeq_slow(&mut self, a: u32, c: u32, mode: Compared) -> R<bool> {
        #[cfg(feature = "closure-machine")]
        if self.using_registers {
            return self.compare_heads(a, c, mode);
        }
        // A fully applied, committed inductive family has no head reduction.
        // Its parameters and indices are checked by the usual typed spine comparison.
        if mode == Compared::Types
            && let (
                Val::Const {
                    ci: x,
                    li: lx,
                    spine: sx,
                    ..
                },
                Val::Const {
                    ci: y,
                    li: ly,
                    spine: sy,
                    ..
                },
            ) = (self.vals[a as usize], self.vals[c as usize])
            && let Some(ind) = self.const_view(x)?.ind
            && Some(self.cells.get(sx).len) == ind.nparams.checked_add(ind.nidx)
            && self.cells.get(sy).len == self.cells.get(sx).len
            && x == y
            && self.same_levels(lx, ly)?
        {
            return self.same_spines(a, c);
        }
        // We already forced and tried quick comparison on these exact IDs.
        // If neither side could have changed, go directly to the first delta
        // decision after the usual check for proof irrelevance.
        let heads = self
            .core_head(a, mode)
            .and_then(|left| self.core_head(c, mode).map(|right| (left, right)));
        cache_event!(CorePairs, lookup(heads.is_some()));
        let (a, c) = if heads.is_some() {
            self.visit_core_head(a)?;
            self.visit_core_head(c)?;
            (a, c)
        } else {
            if self.try_recursor_congruence(a, c)? {
                return Ok(true);
            }
            let a = self.whnf_core(a)?;
            let c = self.whnf_core(c)?;
            if a == c {
                return Ok(true);
            }
            if let Some(r) = self.quick(a, c)? {
                return Ok(r);
            }
            if self.proj_structs(a, c)? {
                return Ok(true);
            }
            (a, c)
        };
        // Proof irrelevance before any unfolding.
        if mode == Compared::Terms
            && let Some(ta) = self.is_proof(a)?
            && let Some(tc) = self.infer_value(c)?
        {
            return self.defeq_types(ta, tc);
        }
        let offered = (a, c);
        let (a, c) = match self.lazy_delta_from(a, c, true, mode == Compared::Types, heads)? {
            Lazy::Decided(r) => return Ok(r),
            Lazy::Stuck(a, c) => (a, c),
        };
        self.finish_conversion(a, c, offered, mode)
    }

    /// Both operands have reached stuck heads. Projection, eta and
    /// proof-aware argument comparison have the same premises in both loops.
    pub(super) fn finish_conversion(
        &mut self,
        a: u32,
        c: u32,
        offered: (u32, u32),
        mode: Compared,
    ) -> R<bool> {
        if self.try_projection_congruence(a, c, offered)? {
            return Ok(true);
        }
        // Compare the selected fields (or neutral projections) before either
        // field unfolds on its own. If both normal forms are already cached,
        // reuse them below without an extra level of conversion.
        if matches!(self.vals[a as usize], Val::Proj { .. })
            && matches!(self.vals[c as usize], Val::Proj { .. })
            && (self.vals.rows[a as usize].meta.head() == NONE
                || self.vals.rows[c as usize].meta.head() == NONE)
            && let Some(wa) = self.expose_stuck_projection(a)?
            && let Some(wc) = self.expose_stuck_projection(c)?
        {
            return self.defeq_with(wa, wc, mode);
        }
        // Stuck projections reduce their structures fully before the
        // structural rules.
        if matches!(self.vals[a as usize], Val::Proj { .. })
            || matches!(self.vals[c as usize], Val::Proj { .. })
        {
            let (wa, wc) = (self.whnf(a)?, self.whnf(c)?);
            if wa != a || wc != c {
                return self.defeq_with(wa, wc, mode);
            }
        }
        // A string literal against anything else: compare its expansion.
        if let Val::Str(e) = self.vals[a as usize]
            && !matches!(self.vals[c as usize], Val::Str(_))
        {
            let x = self.expand_str(e)?;
            return self.defeq(x, c);
        }
        if let Val::Str(e) = self.vals[c as usize]
            && !matches!(self.vals[a as usize], Val::Str(_))
        {
            let x = self.expand_str(e)?;
            return self.defeq(a, x);
        }
        // Structural rules on weak head normal forms.
        let mut same_constructor_failed = false;
        match (self.vals[a as usize], self.vals[c as usize]) {
            #[allow(
                clippy::collapsible_match,
                reason = "a fallible guard would fall through to the later structural arms"
            )]
            (Val::Local { id: x, .. }, Val::Local { id: y, .. }) if x == y => {
                if self.same_spines(a, c)? {
                    return Ok(true);
                }
            }
            (Val::Const { ci: x, li: lx, .. }, Val::Const { ci: y, li: ly, .. })
                if x == y && self.same_levels(lx, ly)? =>
            {
                match self.spines(a, c, 0)? {
                    Some(true) => return Ok(true),
                    // One constructor with a visibly distinct non-proof
                    // field: structure eta would compare the same fields
                    // and unit-like equality needs none, so no later rule
                    // can succeed.
                    None if self.const_view(x)?.ctor.is_some() => return Ok(false),
                    // Arguments of one constructor compared without success
                    // structure eta in either direction would
                    // project back to these same field arguments and compare
                    // them again, with the same parameter pairs in its type
                    // premise, so skip it. This only removes an optional
                    // positive route; nothing negative is concluded.
                    Some(false) if self.const_view(x)?.ctor.is_some() => {
                        same_constructor_failed = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if mode == Compared::Types {
            // An inhabitant of a sort cannot have a function, Nat or structure type.
            return Ok(false);
        }
        if matches!(self.vals[a as usize], Val::Lam(_)) {
            return self.eta(a, c);
        }
        if matches!(self.vals[c as usize], Val::Lam(_)) {
            return self.eta(c, a);
        }
        if self.nat_succ(a, c)? || self.nat_succ(c, a)? {
            return Ok(true);
        }
        if !same_constructor_failed && (self.struct_eta(a, c)? || self.struct_eta(c, a)?) {
            return Ok(true);
        }
        self.unit_like(a, c)
    }
}

#[cfg(test)]
#[test]
fn rigid_type_heads_still_compare_arguments_with_their_own_proof_status() {
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let exprs = Expressions::default();
    let scope = Scope {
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
    k.levels.start_graph().unwrap();
    k.init().unwrap();
    let prop = k.push(Val::Sort(LevelId::ZERO)).unwrap();
    let p = k.fresh_local(prop).unwrap();
    let q = k.fresh_local(prop).unwrap();
    let x = k.fresh_local(p).unwrap();
    let y = k.fresh_local(p).unwrap();

    // P and Q are different propositions. An opaque family can distinguish
    // them. Proofs x and y of P are themselves interchangeable arguments.
    let pred = k
        .push(Val::Arrow {
            dom: prop,
            cod: prop,
        })
        .unwrap();
    let f = k.fresh_local(pred).unwrap();
    let fp = k.apply(f, p).unwrap();
    let fq = k.apply(f, q).unwrap();
    assert_eq!(k.core_result(fp), NONE);
    assert_eq!(k.core_result(fq), NONE);
    // Abort on the second header. The first visit must remain visible,
    // but a failed comparison cannot justify a future equality.
    let saved = k.bounds;
    let start = k.steps;
    k.limit_total(start + 2);
    assert!(matches!(k.defeq_types(fp, fq), Err(KErr::Abort)));
    assert_eq!(k.steps, start + 3);
    assert_eq!(k.depth, 0);
    assert_eq!(k.core_result(fp), fp);
    assert_eq!(k.core_result(fq), NONE);
    assert!(k.pair_state(fp, fq) != PairState::Confirmed);
    k.restore_bounds(saved);
    assert!(!k.defeq_types(fp, fq).unwrap());
    // Negative conversion still publishes the two visited core heads.
    assert_eq!(k.core_result(fp), fp);
    assert_eq!(k.core_result(fq), fq);
    let family = k.push(Val::Arrow { dom: p, cod: prop }).unwrap();
    let g = k.fresh_local(family).unwrap();
    let h = k.fresh_local(family).unwrap();
    let gx = k.apply(g, x).unwrap();
    let gy = k.apply(g, y).unwrap();
    let hx = k.apply(h, x).unwrap();
    assert!(k.defeq_types(gx, gy).unwrap());
    assert!(k.pair_state(gx, gy) == PairState::Confirmed);

    // The comparison belongs to the graph, even across kernel instances.
    let mut keep = Retention::default();
    keep.stores_for_attempt().0.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.levels.start_graph().unwrap();
    assert!(keep.stores_for_attempt().0.restore(&mut k).unwrap());
    assert!(k.pair_state(gy, gx) == PairState::Confirmed);
    assert!(k.defeq(gy, gx).unwrap());
    assert!(!k.defeq_types(gy, hx).unwrap());

    // A genuine weak head can replace the comparison stored beside gy.
    // Only the same two values can recover the equality on the next check.
    assert!(k.defeq_types(gy, gx).unwrap());
    assert_eq!(k.whnf(gy).unwrap(), gy);
    assert!(k.pair_state(gx, gy) == PairState::Spill);
    assert!(k.defeq_types(gy, gx).unwrap());
    assert!(!k.defeq_types(gy, hx).unwrap());
    assert!(!k.defeq_types(gx, hx).unwrap());
    // Distinct local heads in term mode still need proof irrelevance.
    assert!(k.defeq(x, y).unwrap());
    assert_eq!(k.depth, 0);
}

#[test]
fn conversion_requires_a_current_view_and_known_natural_behavior() {
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let exprs = Expressions::default();
    let scope = Scope {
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
    let head = k.push(Val::constant(0, 0, 0)).unwrap();
    let x = k.fresh_local(head).unwrap();
    let first = k.apply(head, x).unwrap();
    let second = k.apply(first, x).unwrap();
    k.consts.push(CInfo {
        name: NameId::ANONYMOUS,
        canon: 0,
        ty: None,
        value: None,
        params: &[],
        delta: Some((1, 2)),
        rec: None,
        ctor: None,
        ind: None,
        natop: 0,
        natpred: 0,
        selector: Selector::Other,
        quot: None,
    });
    // The old slot still indexes a valid but unrelated view.
    k.constant_slots.push(ConstantSlot {
        name: NameId::ANONYMOUS,
        epoch: 1,
        view: 0,
    });
    k.constant_epoch = 2;
    assert!(k.core_head(head, Compared::Types).is_none());
    k.constant_slots[0].epoch = 2;
    assert_eq!(
        k.core_head(head, Compared::Types).unwrap().priority,
        Some((1, 2))
    );
    // Unknown successor, binary operation or predicate must take the
    // ordinary path. Types never reduce natural operators.
    assert!(k.core_head(first, Compared::Terms).is_none());
    assert!(k.core_head(second, Compared::Types).is_some());
    assert!(k.core_head(second, Compared::NonProof).is_none());
    k.consts[0].natop = 1;
    assert!(k.core_head(second, Compared::Terms).is_none());
    k.consts[0].natpred = 1;
    assert!(k.core_head(second, Compared::Terms).is_some());
    k.consts[0].natop = 2;
    assert!(k.core_head(second, Compared::Terms).is_none());
}
