use super::*;
use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};
use crate::syntax::names::Component;

// Build the minimal syntax and a fresh graph for each proof obligation.
struct Example {
    budget: Budget,
    names: Names<'static>,
    levels: Levels<'static>,
    exprs: Expressions,
    env: Environment<'static>,
}
impl Example {
    fn new() -> Self {
        let mut budget = Budget::new();
        Self {
            names: Names::new(&mut budget).unwrap(),
            levels: Levels::new(&mut budget).unwrap(),
            exprs: Expressions::default(),
            env: Environment::default(),
            budget,
        }
    }
    fn name(&mut self, text: &str) -> NameId {
        self.names
            .append(NameId::ANONYMOUS, Component::String(text), &mut self.budget)
            .unwrap()
    }
    fn push(&mut self, kind: ExprKind<'_>) -> ExprId {
        self.exprs
            .append(kind, &self.levels, &self.names, &mut self.budget)
            .unwrap()
    }
    fn define(&mut self, name: NameId, parameters: &[NameId], ty: ExprId, value: ExprId) {
        self.env
            .publish_validated(
                &Request {
                    kind: Kind::Definition,
                    name,
                    parameters,
                    ty,
                    value: Some(value),
                    all: &[name],
                    safety: Safety::Safe,
                    hint: Some(Hint::Abbrev),
                },
                &self.names,
                &mut self.budget,
            )
            .unwrap();
    }
    fn run(mut self, check: impl FnOnce(&mut Dag<'_, '_, '_, '_>)) {
        let scope = super::super::super::Scope {
            formation: None,
            parameters: &[],
            before: self.env.len(),
            mode: Mode::Safe,
            expression_end: self.exprs.len(),
            level_end: self.levels.len(),
        };
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(
            &self.env,
            &self.names,
            &self.exprs,
            &mut self.levels,
            &mut self.budget,
            &scope,
            &mut lane,
        );
        k.init().unwrap();
        let mut dag = Dag::new(&mut k);
        check(&mut dag);
        assert_eq!(dag.k.depth, 0);
        let bytes = dag.reserved + dag.scratch_bytes;
        drop(dag);
        k.b.release(bytes).unwrap();
    }
}

#[test]
fn named_beta_compiles_open_calls_without_authorizing_source_arguments() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let name = case.name("twice");
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let ty = case.push(Pi(n, unary, unary, Explicit));
    let x = case.push(Bound(0));
    let f = case.push(Bound(1));
    let inner = case.push(App(f, x));
    let outer = case.push(App(f, inner));
    let body = case.push(Lambda(n, prop, outer, Explicit));
    let twice = case.push(Lambda(n, unary, body, Explicit));
    let identity = case.push(Lambda(n, prop, x, Explicit));
    case.define(name, &[], ty, twice);
    case.run(|d| {
        let ci = d.k.const_info(name).unwrap();
        let h = d.mk(Node::Const(ci, 0)).unwrap();
        let sort = d.eval(prop, 0, NONE).unwrap();
        let domain = d.eval(unary, 0, NONE).unwrap();
        let g = d.fresh(domain).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        let partial = d.apps(h, &[g]).unwrap();
        d.infer(partial).unwrap();
        let lam = d.delta(partial).unwrap().unwrap();
        assert!(matches!(d.node(lam), Node::Lam(..)));
        assert!(d.h.code.is_empty());
        let id = d.eval(identity, 0, NONE).unwrap();
        for (fun, arg) in [(g, p), (g, q), (id, q)] {
            let call = d.apps(h, &[fun, arg]).unwrap();
            d.check(call, sort).unwrap();
            let v = d.delta(call).unwrap().unwrap();
            assert!(!d.h.code.is_empty());
            let expected = if fun == id {
                arg
            } else {
                let once = d.apps(fun, &[arg]).unwrap();
                d.apps(fun, &[once]).unwrap()
            };
            assert_eq!(v, expected);
            assert_eq!(d.info(h).normal(), NONE);
        }
        let invalid = d.apps(h, &[p, q]).unwrap();
        assert!(matches!(d.check(invalid, sort), Err(KErr::Unsupported)));
        assert_eq!(d.info(invalid).ty(), NONE);
        let w = d.whnf(h).unwrap();
        assert!(matches!(d.node(w), Node::Lam(..)));
        assert_eq!(d.info(h).normal(), w);
    });
}

#[test]
fn named_delta_owns_closed_operands_per_universe_instance() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let [u, name] = ["u", "onSort"].map(|s| case.name(s));
    let l = case
        .levels
        .append(LevelKind::Param(u), &case.names, &mut case.budget)
        .unwrap();
    case.levels
        .observe_decoded_param(u, l, &case.names, &mut case.budget)
        .unwrap();
    let succ = case
        .levels
        .append(LevelKind::Succ(l), &case.names, &mut case.budget)
        .unwrap();
    let one = case
        .levels
        .append(
            LevelKind::Succ(LevelId::ZERO),
            &case.names,
            &mut case.budget,
        )
        .unwrap();
    // onSort.{u} (f : Sort (u+1) → Prop) : Prop := f (Sort u)
    // The operand is closed with respect to binders but depends on u.
    let prop = case.push(Sort(LevelId::ZERO));
    let actual = case.push(Sort(l));
    let domain = case.push(Sort(succ));
    let fty = case.push(Pi(n, domain, prop, Explicit));
    let ty = case.push(Pi(n, fty, prop, Explicit));
    let f = case.push(Bound(0));
    let body = case.push(App(f, actual));
    let value = case.push(Lambda(n, fty, body, Explicit));
    case.define(name, &[u], ty, value);
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let [(low, low_ty, prop_id), (high, high_ty, type_id)] =
            [LevelId::ZERO, one].map(|level| {
                let (ci, li) = d.k.inference_instance(name, &[level], 0, true).unwrap();
                assert_ne!(li, 0);
                let h = d.mk(Node::Const(ci, li)).unwrap();
                let fty = d.eval(fty, 0, li).unwrap();
                // Obtain the oracle directly from the concrete universe. Do not
                // instantiate the compiled operand to calculate the expected result.
                let canonical = d.k.canon_level(level).unwrap();
                let expected = d.mk(Node::Sort(canonical)).unwrap();
                (h, fty, expected)
            });
        assert_ne!(low, high);
        assert_ne!(low_ty, high_ty);
        assert_eq!(prop_id, sort);
        assert_ne!(prop_id, type_id);
        let calls = [(low, low_ty, prop_id), (high, high_ty, type_id)];
        for round in 0..2 {
            for (head, ty, operand) in calls {
                // Fresh arguments force actual executions after the handoff,
                // bypassing each earlier application's own delta memo.
                let g = d.fresh(ty).unwrap();
                let call = d.apps(head, &[g]).unwrap();
                d.check(call, sort).unwrap();
                assert_eq!(d.info(call).delta(), NONE);
                // Checking the argument can append an independent Pi program.
                // Measure only the following delta and verify its owner.
                let words = d.h.code.len();
                let before = d.info(head).whnf;
                let result = d.delta(call).unwrap().unwrap();
                assert_eq!(result, d.apps(g, &[operand]).unwrap());
                let tag = d.info(head).whnf;
                assert!(address(tag).is_some());
                assert_eq!(d.info(head).normal(), NONE);
                if round == 0 {
                    assert!(d.h.code.len() > words);
                    assert_eq!(before, NONE);
                } else {
                    assert_eq!(d.info(head).whnf, before);
                    assert_eq!(d.h.code.len(), words);
                }
            }
            assert_ne!(d.info(low).whnf, d.info(high).whnf);
            assert!(d.finish(Ok(()), 0).unwrap());
            d.resume().unwrap();
        }
        let wrong = d.fresh(high_ty).unwrap();
        let bad = d.apps(low, &[wrong]).unwrap();
        assert!(matches!(d.check(bad, sort), Err(KErr::Unsupported)));
        assert_eq!(d.info(bad).ty(), NONE);
    });
}

#[test]
fn interrupted_named_delta_never_publishes_partial_code() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let name = case.name("applyProp");
    // The body has only two inputs and a call. It cannot allocate any
    // closed operands before the code vector's first growth.
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let ty = case.push(Pi(n, unary, unary, Explicit));
    let f = case.push(Bound(1));
    let x = case.push(Bound(0));
    let app = case.push(App(f, x));
    let inner = case.push(Lambda(n, prop, app, Explicit));
    let value = case.push(Lambda(n, unary, inner, Explicit));
    case.define(name, &[], ty, value);
    case.run(|d| {
        let ci = d.k.const_info(name).unwrap();
        let h = d.mk(Node::Const(ci, 0)).unwrap();
        let sort = d.eval(prop, 0, NONE).unwrap();
        let domain = d.eval(unary, 0, NONE).unwrap();
        let g = d.fresh(domain).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        let call = d.apps(h, &[g, p]).unwrap();
        d.check(call, sort).unwrap();
        assert_eq!(d.core(call).unwrap(), call);
        assert_eq!(d.info(h).whnf, NONE);
        assert!(d.h.code.is_empty());
        let owner = (d.reserved, d.k.reserved);
        let live = d.k.b.snapshot().live_capacity_bytes;
        // Reserve the remaining managed budget without physically allocating it.
        let hold = crate::resource::profile::MANAGED_LIVE_BYTES - live;
        d.k.b.reserve(hold).unwrap();
        let mut denied = false;
        // Stop at each step in turn, including partially emitted local code.
        // Once compilation can finish, its first reservation must be rejected.
        for allowance in 0..64 {
            let saved = d.k.bounds;
            d.k.limit_total(d.k.steps + allowance);
            let result = d.delta(call);
            d.k.restore_bounds(saved);
            assert_eq!(d.k.depth, 0);
            assert!(d.h.code.is_empty());
            assert_eq!(d.info(h).whnf, NONE);
            assert_eq!(d.info(call).delta(), NONE);
            assert_eq!((d.reserved, d.k.reserved), owner);
            match result {
                Err(KErr::Abort) => continue,
                Err(KErr::Resource(ResourceError::Storage)) => {
                    assert!(allowance > 0);
                    denied = true;
                    break;
                }
                _ => panic!("unexpected outcome before code allocation"),
            }
        }
        assert!(denied);
        d.k.b.release(hold).unwrap();
        assert_eq!(d.k.b.snapshot().live_capacity_bytes, live);
        assert!(d.finish(Ok(()), 0).unwrap());
        d.resume().unwrap();
        let result = d.delta(call).unwrap().unwrap();
        assert_eq!(result, d.apps(g, &[p]).unwrap());
        assert_eq!(d.info(call).delta(), result);
        let tag = d.info(h).whnf;
        assert!(address(tag).is_some());

        // Once the program is complete it may survive an interrupted execution,
        // but that interruption cannot certify a reduction of another call.
        let next = d.apps(h, &[g, q]).unwrap();
        d.check(next, sort).unwrap();
        assert_eq!(d.core(next).unwrap(), next);
        let words = d.h.code.len();
        let saved = d.k.bounds;
        d.k.limit_total(d.k.steps + 2);
        let stopped = d.delta(next);
        d.k.restore_bounds(saved);
        assert!(matches!(stopped, Err(KErr::Abort)));
        assert_eq!(d.info(next).delta(), NONE);
        assert_eq!(d.info(h).whnf, tag);
        assert_eq!(d.k.depth, 0);
        assert!(d.finish(Ok(()), 0).unwrap());
        d.resume().unwrap();
        let other = d.delta(next).unwrap().unwrap();
        assert_eq!(other, d.apps(g, &[q]).unwrap());
        assert_ne!(other, result);
        assert_eq!(d.info(next).delta(), other);
        assert_eq!(d.h.code.len(), words);
        assert_eq!(d.info(h).whnf, tag);
    });
}

#[test]
fn typed_plan_rechecks_dependent_arguments_on_every_call() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let x0 = case.push(Bound(0));
    let x1 = case.push(Bound(1));
    let proof_field = case.push(Pi(n, x0, prop, Explicit));
    let family = case.push(Pi(n, prop, proof_field, Explicit));
    let output = case.push(Pi(n, prop, x0, Explicit));
    let returning = case.push(Pi(n, prop, output, Explicit));
    let discard = case.push(Lambda(n, prop, x1, Explicit));
    let invalid = case.push(App(discard, prop));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        let x = d.fresh(p).unwrap();
        let y = d.fresh(p).unwrap();
        let z = d.fresh(q).unwrap();

        let ty = d.eval(family, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let g = d.fresh(ty).unwrap();
        let a = d.apps(f, &[p, x]).unwrap();
        let b1 = d.apps(g, &[p, y]).unwrap();
        let c = d.apps(f, &[q, z]).unwrap();
        assert_eq!(d.infer(a).unwrap(), sort);
        assert_eq!(d.infer(b1).unwrap(), sort);
        assert!(address(d.info(ty).whnf).is_some());
        assert_eq!(d.known(c).unwrap(), sort);
        assert_eq!(d.info(c).ty(), NONE);
        assert_eq!(d.infer(c).unwrap(), sort);
        let bad = d.apps(g, &[q, y]).unwrap();
        d.info_mut(bad).remember(sort);
        assert!(d.check(bad, sort).is_err());
        assert_eq!(d.info(bad).ty(), NONE);
        let ty2 = d.eval(returning, 0, 0).unwrap();
        let h = d.fresh(ty2).unwrap();
        let a = d.apps(h, &[p, p]).unwrap();
        let b1 = d.apps(h, &[p, q]).unwrap();
        assert_eq!(d.infer(a).unwrap(), p);
        assert_eq!(d.infer(b1).unwrap(), q);
        let captured = d.push(0, x).unwrap();
        let raw = d.eval(invalid, captured, NONE).unwrap();
        let wrong = d.apps(g, &[p, raw]).unwrap();
        d.info_mut(raw).remember(p);
        assert!(d.infer(wrong).is_err());
        assert_eq!(d.info(wrong).ty(), NONE);
        assert_eq!(d.whnf(ty).unwrap(), ty);
        assert_eq!(d.whnf(ty2).unwrap(), ty2);
        d.finish(Ok(()), 0).unwrap();
    });
}

#[test]
fn first_argument_survives_the_program_arity_limit() {
    for arity in [u32::BITS, u32::BITS + 1] {
        let mut case = Example::new();
        let n = NameId::ANONYMOUS;
        let name = case.name("first");
        let prop = case.push(Sort(LevelId::ZERO));
        let mut ty = prop;
        let mut value = case.push(Bound(arity - 1));
        for _ in 0..arity {
            ty = case.push(Pi(n, prop, ty, Explicit));
            value = case.push(Lambda(n, prop, value, Explicit));
        }
        case.define(name, &[], ty, value);
        case.run(|d| {
            let ci = d.k.const_info(name).unwrap();
            let h = d.mk(Node::Const(ci, 0)).unwrap();
            let sort = d.eval(prop, 0, NONE).unwrap();
            let p = d.fresh(sort).unwrap();
            let q = d.fresh(sort).unwrap();
            let mut args = vec![q; arity as usize];
            args[0] = p;
            let call = d.apps(h, &args).unwrap();
            d.check(call, sort).unwrap();
            assert_eq!(d.delta(call).unwrap(), Some(p));
            assert_eq!(address(d.info(h).whnf).is_some(), arity == u32::BITS);
            // Neither path may ignore a bad operand discarded by reduction.
            args[1] = sort;
            let bad = d.apps(h, &args).unwrap();
            assert!(matches!(d.check(bad, sort), Err(KErr::Unsupported)));
            assert_eq!(d.info(bad).ty(), NONE);
        });
    }
}
