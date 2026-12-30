use super::super::typing::Call;
use super::*;
use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};
use crate::syntax::names::Component;

// Report whether verification left a reusable substitution. Conversion
// can only consume a previously installed program.
impl Dag<'_, '_, '_, '_> {
    fn verify_and_probe(&mut self, ty: Id, args: Args, expected: Id) -> R<Option<Id>> {
        let result = self.apply::<true>(ty, Call::Graph(args), expected)?;
        Ok(self.signature(ty, args.len).map(|_| result))
    }
    fn replay_result(&mut self, ty: Id, args: Args) -> R<Option<Id>> {
        self.signature(ty, args.len)
            .map(|_| self.apply::<false>(ty, Call::Graph(args), NONE))
            .transpose()
    }
}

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
    fn run(self, check: impl FnOnce(&mut Dag<'_, '_, '_, '_>)) {
        self.run_with(&[], check);
    }
    fn run_with(mut self, parameters: &[NameId], check: impl FnOnce(&mut Dag<'_, '_, '_, '_>)) {
        let scope = super::super::super::Scope {
            formation: None,
            parameters,
            before: self.env.len(),
            mode: Mode::Safe,
            expression_end: self.exprs.len(),
            level_end: self.levels.len(),
        };
        let stack = StackRange::default();
        let mut k = Kernel::new_in(
            &self.env,
            &self.names,
            &self.exprs,
            &mut self.levels,
            &mut self.budget,
            &scope,
            stack,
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
fn inherited_domains_resolve_in_their_own_checked_prefix() {
    let mut c = Example::new();
    let prop = c.push(Sort(LevelId::ZERO));
    let last = c.push(Bound(0));
    let prior = c.push(Bound(1));
    let first = c.push(Bound(2));
    c.run(|d| {
        let a = d.mk(Node::Inherited(prop, 0)).unwrap();
        let env = d.push(0, a).unwrap();
        let b = d.mk(Node::Inherited(prop, env)).unwrap();
        let env = d.push(env, b).unwrap();
        let x = d.mk(Node::Inherited(prior, env)).unwrap();
        let y = d.mk(Node::Inherited(last, env)).unwrap();
        assert_ne!(a, b);
        assert_eq!(d.infer(x).unwrap(), a);
        assert_eq!(d.known(y).unwrap(), b);
        assert_eq!(d.info(y).ty(), NONE);
        assert_eq!(d.infer(y).unwrap(), b);
        assert_eq!(d.info(a).known(), NONE);
        // let h : a := x. Asking for its type leaves the RHS unevaluated.
        let env = d.push(env, x).unwrap();
        let binding = d
            .mk(Node::InheritedLet(
                first,
                Scope {
                    body: last,
                    env,
                    li: NONE,
                },
            ))
            .unwrap();
        assert_eq!(d.infer(binding).unwrap(), a);
        assert_eq!(d.info(binding).reduction, NONE);
        assert_eq!(d.whnf(binding).unwrap(), x);
        let ty = d.infer(a).unwrap();
        assert_eq!(d.infer(b).unwrap(), ty);
        assert_ne!(d.fresh(ty).unwrap(), a);
    });
}

#[test]
fn a_weakened_statement_requires_the_same_outer_bindings_and_exact_cutoffs() {
    let mut c = Example::new();
    let [i, j, k] = [0, 1, 2].map(|n| c.push(Bound(n)));
    let n = NameId::ANONYMOUS;
    let base = c.push(Pi(n, i, j, Explicit));
    let shifted = c.push(Pi(n, j, k, Explicit));
    let wrong = c.push(Pi(n, i, k, Explicit));
    // The pair (#0,#1) is a valid shift in the domain and invalid under its binder.
    let local = c.push(Pi(n, i, i, Explicit));
    let captured = c.push(Pi(n, j, j, Explicit));
    c.run(|d| {
        let p = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let x = d.fresh(p).unwrap();
        let y = d.fresh(p).unwrap();
        let env = d.push(0, x).unwrap();
        let sibling = d.push(0, y).unwrap();
        let [ty, copy, wrong, local, captured] =
            [base, shifted, wrong, local, captured].map(|e| d.k.exprs.get(e, d.k.b).unwrap());
        let value = d.eval(base, env, NONE).unwrap();
        d.infer(value).unwrap();
        d.target = Some((ty, env, value));
        let prior = d.k.b.remaining_storage();
        assert!(d.weakened(ty, env, copy, env).unwrap());
        assert!(!d.weakened(ty, env, copy, sibling).unwrap());
        assert!(!d.weakened(ty, env, wrong, env).unwrap());
        assert!(!d.weakened(local, env, captured, env).unwrap());
        assert_eq!(d.k.b.remaining_storage(), prior);
        let scope = Scope {
            body: shifted,
            env,
            li: NONE,
        };
        assert_eq!(d.body(scope, y).unwrap(), value);
        let other = Scope {
            env: sibling,
            ..scope
        };
        let changed = Scope {
            body: wrong.id(),
            ..scope
        };
        assert_ne!(d.body(other, x).unwrap(), value);
        assert_ne!(d.body(changed, y).unwrap(), value);
    });
}

#[test]
fn a_repeated_motive_can_ignore_only_an_unused_scrutinee() {
    let mut c = Example::new();
    let [i, j, k] = [1, 2, 3].map(|n| c.push(Bound(n)));
    let [base, copy, reads, shifted] = [(i, j), (j, k), (i, i), (j, j)]
        .map(|(a, b)| c.push(Pi(NameId::ANONYMOUS, a, b, Explicit)));
    let deep = c.push(Bound(4));
    let spaced = c.push(Pi(NameId::ANONYMOUS, deep, k, Explicit));
    c.run(|d| {
        let p = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let x = d.fresh(p).unwrap();
        let y = d.fresh(p).unwrap();
        let z = d.fresh(p).unwrap();
        let env = d.push(0, x).unwrap();
        let original = d.push(env, y).unwrap();
        let other = d.push(env, z).unwrap();
        let different = d.push(0, y).unwrap();
        let different = d.push(different, z).unwrap();
        let [ty, next, reads, shifted] =
            [base, copy, reads, shifted].map(|e| d.k.exprs.get(e, d.k.b).unwrap());
        let value = d.eval(base, original, NONE).unwrap();
        d.infer(value).unwrap();
        d.target = Some((ty, original, value));
        assert!(d.weakened(ty, original, next, other).unwrap());
        assert!(!d.weakened(ty, original, next, different).unwrap());
        // The two captures move by different amounts under extra binders.
        let spaced = d.k.exprs.get(spaced, d.k.b).unwrap();
        let gap = d.push(env, z).unwrap();
        let gaps = d.push(gap, y).unwrap();
        let gaps = d.push(gaps, p).unwrap();
        assert!(d.weakened(reads, original, spaced, gaps).unwrap());
        let altered = d.push(gap, z).unwrap();
        let altered = d.push(altered, p).unwrap();
        assert!(!d.weakened(reads, original, spaced, altered).unwrap());
        // #1 inside the Pi reads the original scrutinee.
        assert!(!d.weakened(reads, original, shifted, other).unwrap());
        assert_eq!(
            d.body(
                Scope {
                    body: copy,
                    env: other,
                    li: NONE
                },
                y
            )
            .unwrap(),
            value
        );
    });
}

#[test]
fn sharing_parameters_checks_captures_and_even_erased_arguments() {
    let mut c = Example::new();
    let n = NameId::ANONYMOUS;
    let [i, j, k] = [0, 1, 2].map(|i| c.push(Bound(i)));
    let prop = c.push(Sort(LevelId::ZERO));
    let local = c.push(Lambda(n, prop, i, Explicit));
    // Exceed the short closure comparison so these retain distinct IDs.
    let [lam, copy] = [j, k].map(|mut body| {
        for _ in 0..36 {
            body = c.push(App(local, body));
        }
        c.push(Lambda(n, prop, body, Explicit))
    });
    let good = c.push(App(lam, i));
    let bad = c.push(App(lam, prop));
    c.run(|d| {
        let p = d.eval(prop, 0, NONE).unwrap();
        let x = d.fresh(p).unwrap();
        let y = d.fresh(p).unwrap();
        let env = d.push(0, x).unwrap();
        let nested = d.push(env, y).unwrap();
        let a = d.eval(lam, env, NONE).unwrap();
        let b = d.eval(copy, nested, NONE).unwrap();
        let changed = d.eval(lam, nested, NONE).unwrap();
        let identity = d.eval(local, env, NONE).unwrap();
        let mark = d.next_local;
        assert_ne!(a, b);
        assert!(d.same_value(a, b).unwrap());
        assert!(!d.same_value(a, changed).unwrap());
        assert!(!d.same_value(a, identity).unwrap());
        assert_eq!(d.next_local, mark);
        let good = d.eval(good, env, NONE).unwrap();
        let bad = d.eval(bad, env, NONE).unwrap();
        assert_eq!(d.whnf(good).unwrap(), d.whnf(bad).unwrap());
        assert!(!d.same_value(good, bad).unwrap());
        assert!(d.infer(good).is_ok());
        assert!(d.infer(bad).is_err());
    });
}

#[test]
fn an_inferred_constant_codomain_does_not_check_an_argument() {
    let mut c = Example::new();
    let level = c
        .levels
        .append(LevelKind::Succ(LevelId::ZERO), &c.names, &mut c.budget)
        .unwrap();
    let prop = c.push(Sort(LevelId::ZERO));
    let ty = c.push(Sort(level));
    let v = c.push(Bound(0));
    let id = c.push(Lambda(NameId::ANONYMOUS, ty, v, Explicit));
    c.run(|d| {
        let [id, prop, ty] = [id, prop, ty].map(|e| d.eval(e, 0, NONE).unwrap());
        let fun = d.infer(id).unwrap();
        // (fun (A : Type) => A) has constant result type Type. No
        // observation of the supplied argument is needed to open it.
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps);
        assert_eq!(d.inst(fun, prop).unwrap(), ty);
        d.k.restore_limit(saved);
        assert_eq!(d.info(prop).ty(), NONE);
        let valid = d.apps(id, &[prop]).unwrap();
        let invalid = d.apps(id, &[ty]).unwrap();
        assert_eq!(d.infer(valid).unwrap(), ty);
        assert!(d.infer(invalid).is_err());
        assert_eq!(d.info(invalid).ty(), NONE);
        assert_eq!(d.whnf(fun).unwrap(), fun);
        assert_eq!(d.inst(fun, prop).unwrap(), ty);
    });
}

#[test]
fn identical_payloads_need_the_same_literal_kind_and_a_visible_certificate() {
    let mut case = Example::new();
    case.levels
        .set_profile(crate::check::rules::RuleProfile::LeanExport320);
    let x = case.push(ByteArray(b"123"));
    let y = case.push(ByteArray(b"123"));
    let other = case.push(ByteArray(b"321"));
    let string = case.push(String(b"123"));
    case.run(|d| {
        let [x, y, other, string] = [x, y, other, string].map(|e| d.eval(e, 0, NONE).unwrap());
        assert!(d.equal(x, y, Compared::Terms).unwrap());
        assert!(!d.equal(x, other, Compared::Terms).unwrap());
        assert!(!d.equal(x, string, Compared::Terms).unwrap());
        assert!(matches!(d.infer(x), Err(KErr::Abort)));
        assert!(matches!(d.whnf(x), Err(KErr::Abort)));
        assert_eq!(d.info(x).ty(), NONE);
        assert_eq!(d.info(x).normal(), NONE);
    });
}

#[test]
fn word_overflow_continues_in_the_same_graph() {
    let mut case = Example::new();
    let boundary = case.push(Natural(b"18446744073709551616"));
    let next = case.push(Natural(b"18446744073709551617"));
    case.run(|d| {
        let boundary = d.eval(boundary, 0, NONE).unwrap();
        let next = d.eval(next, 0, NONE).unwrap();
        let [one, two, exp, max] = [1, 2, 64, u64::MAX].map(|n| d.small(n).unwrap());
        let pow = d.arithmetic(Operation::Pow, two, exp).unwrap();
        let sum = d.arithmetic(Operation::Add, max, one).unwrap();
        assert!(d.equal(sum, pow, Compared::Terms).unwrap());
        assert!(d.equal(boundary, pow, Compared::Terms).unwrap());
        assert!(!d.equal(pow, next, Compared::Terms).unwrap());
        assert!(d.natural_order(max, pow).unwrap().is_lt());
        assert_eq!(d.arithmetic(Operation::Sub, pow, one).unwrap(), max);
        for major in [boundary, pow] {
            assert_eq!(d.predecessor(major).unwrap(), max);
        }
        let pred = d.predecessor(next).unwrap();
        assert!(d.natural_order(pred, pow).unwrap().is_eq());
        assert_eq!(d.arithmetic(Operation::Mod, next, pow).unwrap(), one);
    });
}

#[test]
fn word_boundary_is_the_same_for_originals_and_templates() {
    let mut case = Example::new();
    let last = case.push(Natural(b"18446744073709551615"));
    let first = case.push(Natural(b"18446744073709551616"));
    let same = case.push(Natural(b"18446744073709551616"));
    let long = case.push(Natural(b"100000000000000000000"));
    let text = case.push(String(b"18446744073709551616"));
    case.run(|d| {
        for li in [NONE, 0] {
            let last = d.eval(last, 0, li).unwrap();
            assert!(matches!(d.node(last), Node::Small(u32::MAX, u32::MAX)));
            let [first, same, long, text] = [first, same, long, text].map(|e| {
                let id = d.eval(e, 0, li).unwrap();
                assert!(matches!(d.node(id), Node::Lit(x) if x == e));
                id
            });
            assert!(d.equal(first, same, Compared::Terms).unwrap());
            assert!(d.natural_order(last, first).unwrap().is_lt());
            assert!(d.natural_order(first, last).unwrap().is_gt());
            assert!(d.natural_order(last, text).is_err());
            assert!(!d.equal(first, long, Compared::Terms).unwrap());
            assert!(!d.equal(first, text, Compared::Terms).unwrap());
            // A neutral supplies no constructor evidence in either order.
            let sort = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let neutral = d.fresh(sort).unwrap();
            assert!(!d.equal(first, neutral, Compared::NonProof).unwrap());
            assert!(!d.equal(neutral, first, Compared::NonProof).unwrap());
        }
    });
}

#[test]
fn string_head_requires_a_visible_certificate_even_after_literal_comparison() {
    let mut case = Example::new();
    let a = case.push(String("é".as_bytes()));
    let b = case.push(String("é".as_bytes()));
    let c = case.push(String("e\u{301}".as_bytes()));
    let wide = case.push(Natural(b"18446744073709551616"));
    case.run(|d| {
        let [a, b, c, wide] = [a, b, c, wide].map(|e| d.eval(e, 0, NONE).unwrap());
        assert!(d.equal(a, b, Compared::Terms).unwrap());
        assert!(!d.equal(a, c, Compared::Terms).unwrap());
        assert_eq!(d.info(a).reduction, NONE);
        assert_eq!(d.core(wide).unwrap(), wide);
        let sort = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
        let neutral = d.fresh(sort).unwrap();
        for (x, y) in [(a, neutral), (neutral, a)] {
            assert!(matches!(
                d.equal(x, y, Compared::NonProof),
                Err(KErr::Unsupported)
            ));
        }
        assert!(matches!(d.whnf(a), Err(KErr::Unsupported)));
        assert!(matches!(d.known(a), Err(KErr::Unsupported)));
        assert_eq!(d.info(a).reduction, NONE);
        assert_eq!(d.info(a).normal(), NONE);
    });
}

#[test]
fn opening_a_body_can_find_its_capture_before_extending_the_environment() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let here = case.push(Bound(0));
    let parent = case.push(Bound(1));
    let ancestor = case.push(Bound(3));
    let local = case.push(Pi(n, here, prop, Explicit));
    let outer = case.push(Pi(n, parent, prop, Explicit));
    let pair = case.push(Pi(n, parent, ancestor, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let x = d.fresh(sort).unwrap();
        let y = d.fresh(sort).unwrap();
        let short = d.push(0, y).unwrap();
        let long = d.push(short, y).unwrap();
        for li in [NONE, 0] {
            // A single capture keys by value. The second call has an
            // unrelated tail, so its full extension would be a new row.
            for (body, first, second) in [(local, 0, short), (outer, short, long)] {
                let a = d
                    .body(
                        Scope {
                            body,
                            env: first,
                            li,
                        },
                        x,
                    )
                    .unwrap();
                let before = d.h.envs.len();
                let steps = d.k.steps;
                let b = d
                    .body(
                        Scope {
                            body,
                            env: second,
                            li,
                        },
                        x,
                    )
                    .unwrap();
                assert_eq!(a, b);
                assert_eq!(d.h.envs.len(), before);
                assert_eq!(d.k.steps - steps, if body == local { 1 } else { 2 });
            }
            // Captures #1 and #2 agree with an ordinary syntax read.
            let env = d.push(short, x).unwrap();
            let extended = d.push(env, 0).unwrap();
            let normal = d.eval(pair, extended, li).unwrap();
            let scope = Scope {
                body: pair,
                env,
                li,
            };
            assert_eq!(d.body(scope, y).unwrap(), normal);
            assert_ne!(d.body(Scope { env: long, ..scope }, y).unwrap(), normal);
        }
    });
}

#[test]
fn two_captures_ignore_only_the_gap() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let f = case.push(Bound(2));
    let arg = case.push(Bound(0));
    let body = case.push(App(f, arg));
    let identity = case.push(Lambda(NameId::ANONYMOUS, prop, arg, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let x = d.eval(identity, 0, 0).unwrap();
        let y = d.fresh(sort).unwrap();
        let root = d.push(0, x).unwrap();
        let left = d.push(root, x).unwrap();
        let right = d.push(root, y).unwrap();
        let full = d.push(left, y).unwrap();
        for li in [NONE, 0] {
            let id = d.eval(body, full, li).unwrap();
            assert_eq!(id == y, li == 0); // Only the template may reduce.
            let bindings = d.h.envs.len();
            let scope = Scope {
                body,
                env: right,
                li,
            };
            assert_eq!(d.body(scope, y).unwrap(), id);
            assert_eq!(d.h.envs.len(), bindings);
            assert_ne!(d.body(scope, x).unwrap(), id);
            assert!(d.eval(body, right, li).is_err());
        }
    });
}

#[test]
fn streamed_operands_recompute_the_key_of_a_substituted_application_head() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let binary = case.push(Pi(n, prop, unary, Explicit));
    let x = case.push(Bound(0));
    let f = case.push(Bound(1));
    let call = case.push(App(f, x));
    let identity = case.push(Lambda(n, prop, x, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let ty = d.eval(binary, 0, NONE).unwrap();
        let g = d.fresh(ty).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        let gp = d.apps(g, &[p]).unwrap();
        let gq = d.apps(g, &[q]).unwrap();
        let gpq = d.apps(g, &[p, q]).unwrap();
        for (head, result) in [(g, gq), (gp, gpq)] {
            let frame = d.push(0, head).unwrap();
            let frame = d.push(frame, q).unwrap();
            for li in [0, NONE] {
                assert_eq!(d.eval(call, frame, li).unwrap(), result);
            }
        }
        let id = d.eval(identity, 0, NONE).unwrap();
        let frame = d.push(0, id).unwrap();
        let frame = d.push(frame, q).unwrap();
        // Evaluate the typed use before the original. It may reduce,
        // but its result cannot obscure the original's application.
        assert_eq!(d.eval(call, frame, 0).unwrap(), q);
        let raw = d.eval(call, frame, NONE).unwrap();
        assert_ne!(raw, q);
        assert_eq!(raw, d.apps(id, &[q]).unwrap());
    });
}

#[test]
fn graph_and_template_beta_consume_only_the_lambda_prefix() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let outer = case.push(Bound(1));
    let body = case.push(Lambda(n, prop, outer, Explicit));
    let value = case.push(Lambda(n, unary, body, Explicit));
    let actuals = [case.push(Bound(2)), outer, case.push(Bound(0))].map(|e| e.slot());
    case.run(|d| {
        // (fun f _ => f) g x y reduces to g y. Partial calls retain g.
        let head = d.eval(value, 0, 0).unwrap();
        let Node::Lam(_, scope) = d.node(head) else {
            panic!()
        };
        let domain = d.eval(unary, 0, 0).unwrap();
        let sort = d.eval(prop, 0, 0).unwrap();
        let g = d.fresh(domain).unwrap();
        let x = d.fresh(sort).unwrap();
        let y = d.fresh(sort).unwrap();
        let inputs = [g, x, y];
        let frame = inputs
            .into_iter()
            .fold(0, |env, arg| d.push(env, arg).unwrap());
        for n in 1..=inputs.len() {
            let call = d.apps(head, &inputs[..n]).unwrap();
            let (_, args) = d.parts(call);
            let graph = d.beta(scope, args).unwrap();
            assert_eq!(d.template_call(scope, &inputs[..n]).unwrap(), graph);
            // The first operand is needed under another lambda, the second
            // is absent, and the third must survive as a surplus argument.
            let mut syntax = actuals;
            assert_eq!(
                d.read_call::<false>(head, &mut syntax[..n], frame, 0)
                    .unwrap(),
                graph
            );
            let mut syntax = actuals;
            assert_eq!(
                d.read_call::<true>(head, &mut syntax[..n], frame, NONE)
                    .unwrap(),
                call
            );
            match n {
                1 => assert_eq!(d.inst(graph, x).unwrap(), g),
                2 => assert_eq!(graph, g),
                _ => assert_eq!(graph, d.apps(g, &[y]).unwrap()),
            }
        }
    });
}

#[test]
fn a_dropped_template_argument_still_needs_its_original_judgment() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let x = case.push(Bound(0));
    let outer = case.push(Bound(1));
    let drop_arg = case.push(Lambda(n, prop, outer, Explicit));
    let valid = case.push(Pi(n, prop, x, Explicit));
    let invalid = case.push(Lambda(n, prop, x, Explicit));
    let good = case.push(App(drop_arg, valid));
    let bad = case.push(App(drop_arg, invalid));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let captured = d.fresh(sort).unwrap();
        let env = d.push(0, captured).unwrap();
        d.eval(drop_arg, env, 0).unwrap();
        // The template needs the outer variable but neither closed
        // argument. A placeholder must never stand for that capture.
        assert_eq!(d.eval(good, env, 0).unwrap(), captured);
        assert_eq!(d.eval(bad, env, 0).unwrap(), captured);
        for arg in [valid, invalid] {
            assert!(!d.h.source.contains_key(&(arg, 0, 0)));
            assert!(!d.h.source.contains_key(&(arg, 0, NONE)));
        }

        // Both originals reduce to the same value. Even a provisional
        // type of the right sort cannot authorize the wrong operand.
        for (e, ok) in [(good, true), (bad, false)] {
            let raw = d.eval(e, env, NONE).unwrap();
            let Node::App(_, args) = d.node(raw) else {
                panic!()
            };
            assert_eq!(d.whnf(raw).unwrap(), captured);
            assert_eq!(d.known(raw).unwrap(), sort);
            assert_eq!(d.info(raw).ty(), NONE);
            let result = d.check(raw, sort);
            if ok {
                result.unwrap();
                assert_eq!(d.info(d.arg(args, 0)).ty(), sort);
            } else {
                assert!(matches!(
                    result,
                    Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
                ));
                assert_eq!(d.info(raw).ty(), NONE);
            }
        }
    });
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
        assert!(matches!(
            d.check(invalid, sort),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(invalid).ty(), NONE);
        let w = d.whnf(h).unwrap();
        assert!(matches!(d.node(w), Node::Lam(..)));
        assert_eq!(d.info(h).normal(), w);
    });
}

#[test]
fn level_reuse_keeps_the_raw_parent_and_the_exact_instance() {
    let mut case = Example::new();
    let u = case.name("u");
    let v = case.name("v");
    let mut level = |kind| {
        case.levels
            .append(kind, &case.names, &mut case.budget)
            .unwrap()
    };
    let zero = LevelId::ZERO;
    let x = level(LevelKind::Param(u));
    let y = level(LevelKind::Param(v));
    let next = level(LevelKind::Succ(x));
    let one = level(LevelKind::Succ(zero));
    let join = level(LevelKind::Max(next, zero));
    let same = level(LevelKind::IMax(x, x));
    let dependent = level(LevelKind::IMax(next, y));
    let a = case.push(Bound(0));
    let b = case.push(Bound(1));
    let pair = case.push(App(a, b));
    let sort = case.push(Sort(y));
    let call = case.push(App(pair, sort));
    case.run_with(&[u, v], |d| {
        let k = &mut d.k;
        let owner = super::super::super::InstanceOwner::Pair([u, v]);
        let mut instance = |a, b| k.intern_owned(owner, &[a, b]).unwrap();
        let unchanged = instance(x, y);
        let low = instance(zero, zero);
        let high = instance(zero, one);
        let swap = instance(y, x);
        // Apply the mapping simultaneously. Resolving a parameter
        // inside a fresh parent must not publish it independently.
        assert_eq!(k.subst_level(same, swap).unwrap(), y);
        assert!(!k.graph.level_subst.contains_key(&(x.slot(), swap)));
        // With no completed operands, a single iterative walk suffices.
        assert_eq!(k.subst_level(dependent, low).unwrap(), zero);
        assert_eq!(k.subst_level(x, unchanged).unwrap(), x);
        assert_eq!(k.subst_level(same, unchanged).unwrap(), same);
        assert_eq!(k.subst_level(next, unchanged).unwrap(), next);
        assert_eq!(k.subst_level(join, unchanged).unwrap(), join);
        assert_eq!(k.subst_level(x, high).unwrap(), zero);
        assert_eq!(k.subst_level(same, high).unwrap(), zero);
        let raw = k.subst_level(next, high).unwrap();
        assert_ne!(raw, one);
        assert_eq!(k.subst_level(join, high).unwrap(), raw);
        assert_eq!(k.subst_level(y, high).unwrap(), one);
        assert_eq!(k.subst_level(dependent, high).unwrap(), raw);
        assert_eq!(k.subst_level(dependent, low).unwrap(), zero);

        // Two captures cannot displace a real universe substitution.
        let t = d.eval(sort, 0, low).unwrap();
        let env = d.push(0, t).unwrap();
        let env = d.push(env, t).unwrap();
        assert_ne!(
            d.eval(call, env, low).unwrap(),
            d.eval(call, env, high).unwrap()
        );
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
    // A structurally equal level may have another source slot.
    let duplicate = case
        .levels
        .append(
            LevelKind::Succ(LevelId::ZERO),
            &case.names,
            &mut case.budget,
        )
        .unwrap();
    assert_ne!(one, duplicate);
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
        // Prime the representative before interning the duplicate. A bare
        // parameter copies that representative, while a composite level still
        // needs to find it after substitution. Exercise hits on both paths.
        let canonical = d.k.canon_level(one).unwrap();
        let (_, hi) = d.k.inference_instance(name, &[duplicate], 0, true).unwrap();
        let (_, lo) =
            d.k.inference_instance(name, &[LevelId::ZERO], 0, true)
                .unwrap();
        for _ in 0..2 {
            assert_eq!(d.k.canonical_substitution(l, hi).unwrap(), canonical);
            assert_eq!(d.k.canonical_substitution(succ, lo).unwrap(), canonical);
            assert_eq!(
                d.k.canonical_substitution(duplicate, hi).unwrap(),
                canonical
            );
            assert_eq!(d.k.canonical_substitution(l, lo).unwrap(), LevelId::ZERO);
        }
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
                assert_eq!(d.cached_delta(call), NONE);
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
            d.restore_graph().unwrap();
        }
        let wrong = d.fresh(high_ty).unwrap();
        let bad = d.apps(low, &[wrong]).unwrap();
        assert!(matches!(
            d.check(bad, sort),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(bad).ty(), NONE);
    });
}

#[test]
fn an_interrupted_closed_operand_releases_the_compiler_frame() {
    let mut c = Example::new();
    let prop = c.push(Sort(LevelId::ZERO));
    c.run(|d| {
        // Allow entry into the piece, then stop as its closed operand opens.
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 1);
        let mut p = Program::new(0, 0);
        let result = d.compile_piece(&mut p, prop, true);
        d.k.restore_limit(saved);
        assert!(matches!(result, Err(KErr::Abort)));
        assert_eq!(d.k.depth, 0);
        assert_eq!(p.len, 0);
        let mut retry = Program::new(0, 0);
        assert!(d.compile_piece(&mut retry, prop, true).unwrap());
    });
}

#[test]
fn interrupted_named_delta_never_publishes_partial_code() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let name = case.name("applyProp");
    // The body has only two inputs and a call. It cannot allocate any
    // closed operands before the code vector grows.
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
        // A Pi program may already be present. Force the next append to grow.
        d.h.code.resize(d.h.code.capacity(), 0);
        let before = d.h.code.clone();
        let owner = (d.reserved, d.k.reserved);
        let live = d.k.b.snapshot().live_capacity_bytes;
        // Reserve the remaining managed budget without physically allocating it.
        let hold = d.k.b.remaining_storage();
        d.k.b.reserve(hold).unwrap();
        let mut denied = false;
        // Stop at each step in turn, including partially emitted local code.
        // Once compilation can finish, its first reservation must be rejected.
        for allowance in 0..64 {
            let saved = d.k.limit;
            d.k.limit_total(d.k.steps + allowance);
            let result = d.delta(call);
            d.k.restore_limit(saved);
            assert_eq!(d.k.depth, 0);
            assert_eq!(d.h.code, before);
            assert_eq!(d.info(h).whnf, NONE);
            assert_eq!(d.cached_delta(call), NONE);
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
        d.restore_graph().unwrap();
        let result = d.delta(call).unwrap().unwrap();
        assert_eq!(result, d.apps(g, &[p]).unwrap());
        assert_eq!(d.cached_delta(call), result);
        let tag = d.info(h).whnf;
        assert!(address(tag).is_some());

        // Once the program is complete it may survive an interrupted execution,
        // but that interruption cannot certify a reduction of another call.
        let next = d.apps(h, &[g, q]).unwrap();
        d.check(next, sort).unwrap();
        assert_eq!(d.core(next).unwrap(), next);
        let words = d.h.code.len();
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 2);
        let stopped = d.delta(next);
        d.k.restore_limit(saved);
        assert!(matches!(stopped, Err(KErr::Abort)));
        assert_eq!(d.cached_delta(next), NONE);
        assert_eq!(d.info(h).whnf, tag);
        assert_eq!(d.k.depth, 0);
        assert!(d.finish(Ok(()), 0).unwrap());
        d.restore_graph().unwrap();
        let other = d.delta(next).unwrap().unwrap();
        assert_eq!(other, d.apps(g, &[q]).unwrap());
        assert_ne!(other, result);
        assert_eq!(d.cached_delta(next), other);
        assert_eq!(d.h.code.len(), words);
        assert_eq!(d.info(h).whnf, tag);
    });
}

#[test]
fn named_binders_keep_exact_sparse_captures_and_verify_unused_operands() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let name = case.name("nested");
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));

    // nested F A B C = (F (fun _ : Prop => A → C)) → C.
    // B is needed only for the original application judgment.
    let sink_ty = case.push(Pi(n, unary, prop, Explicit));
    let two = case.push(Pi(n, prop, unary, Explicit));
    let three = case.push(Pi(n, prop, two, Explicit));
    let ty = case.push(Pi(n, sink_ty, three, Explicit));
    let b1 = case.push(Bound(1));
    let b2 = case.push(Bound(2));
    let b3 = case.push(Bound(3));
    let ac = case.push(Pi(n, b3, b2, Explicit));
    let lam = case.push(Lambda(n, prop, ac, Explicit));
    let app = case.push(App(b3, lam));
    let result = case.push(Pi(n, app, b1, Explicit));
    let c = case.push(Lambda(n, prop, result, Explicit));
    let b2 = case.push(Lambda(n, prop, c, Explicit));
    let a = case.push(Lambda(n, prop, b2, Explicit));
    let nested = case.push(Lambda(n, sink_ty, a, Explicit));
    case.define(name, &[], ty, nested);
    case.run(|d| {
        let ci = d.k.const_info(name).unwrap();
        let h = d.mk(Node::Const(ci, 0)).unwrap();
        let sort = d.eval(prop, 0, NONE).unwrap();
        let domain = d.eval(unary, 0, NONE).unwrap();

        let ft = d.eval(sink_ty, 0, NONE).unwrap();
        let sink = d.fresh(ft).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        let g = d.fresh(domain).unwrap();
        for (x, y, z) in [(p, p, q), (p, q, q), (q, p, p)] {
            let call = d.apps(h, &[sink, x, y, z]).unwrap();
            d.check(call, sort).unwrap();
            let v = d.delta(call).unwrap().unwrap();
            assert!(address(d.info(h).whnf).is_some());
            let (_, args) = d.parts(call);
            let ordinary = d
                .beta(
                    Scope {
                        body: a,
                        env: 0,
                        li: 0,
                    },
                    args,
                )
                .unwrap();
            assert_eq!(v, ordinary);
            let Node::Pi(domain, s) = d.node(v) else {
                panic!()
            };
            assert_eq!(d.slot(s.env, 0).unwrap(), z);
            let (fun, xs) = d.parts(domain);
            assert_eq!((fun, xs.len), (sink, 1));
            let Node::Lam(_, l) = d.node(d.arg(xs, 0)) else {
                panic!()
            };
            assert_eq!(d.slot(l.env, 0).unwrap(), z);
            assert_eq!(d.slot(l.env, 1).unwrap(), 0);
            assert_eq!(d.slot(l.env, 2).unwrap(), x);
            assert!(d.finish(Ok(()), 0).unwrap());
            d.restore_graph().unwrap();
        }
        let invalid = d.apps(h, &[sink, p, g, q]).unwrap();
        assert!(matches!(
            d.check(invalid, sort),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(invalid).ty(), NONE);
    });
}

#[test]
fn retained_sparse_lambda_matches_a_compiled_domain_without_rebuilding_its_scope() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    // f (G : (Prop → Prop) → Prop) (A B C : Prop)
    //   (h : G (fun _ : Prop => A → C)) : Prop
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let sink = case.push(Pi(n, unary, prop, Explicit));
    let b2 = case.push(Bound(2));
    let b3 = case.push(Bound(3));
    let ac = case.push(Pi(n, b3, b2, Explicit));
    let lam = case.push(Lambda(n, prop, ac, Explicit));
    let domain = case.push(App(b3, lam));
    let mut ty = case.push(Pi(n, domain, prop, Explicit));
    for _ in 0..3 {
        ty = case.push(Pi(n, prop, ty, Explicit));
    }
    let signature = case.push(Pi(n, sink, ty, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, 0).unwrap();
        let ty = d.eval(signature, 0, 0).unwrap();
        let ft = d.eval(sink, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let g = d.fresh(ft).unwrap();
        let [a, b, c] = [(); 3].map(|_| d.fresh(sort).unwrap());
        let once = d.apps(f, &[g]).unwrap();
        d.infer(once).unwrap();

        // Keep the unused outer G and a nonzero hole for B in the witness.
        let mut env = 0;
        for x in [g, a, b, c] {
            env = d.push(env, x).unwrap();
        }
        let typed = d.eval(lam, env, 0).unwrap();
        let Node::Lam(_, s) = d.node(typed) else {
            panic!()
        };
        assert_eq!(s.env, env);
        assert_ne!(d.slot(s.env, 1).unwrap(), 0);
        let required = d.apps(g, &[typed]).unwrap();
        let h = d.fresh(required).unwrap();
        assert!(d.finish(Ok(()), 0).unwrap());
        d.restore_graph().unwrap();

        // Change B. The program must read A and C from the checked prefix,
        // excluding h, and reuse the original environment without copying.
        let before = d.h.envs.len();
        let call = d.apps(f, &[g, a, a, c, h]).unwrap();
        assert_eq!(d.infer(call).unwrap(), sort);
        assert!(address(d.info(ty).whnf).is_some());
        assert_eq!(d.h.envs.len(), before);
        let arrow = d.inst(typed, b).unwrap();
        assert!(matches!(d.node(arrow), Node::Pi(x, _) if x == a));
        let proof = d.fresh(a).unwrap();
        assert_eq!(d.inst(arrow, proof).unwrap(), c);

        // A typed template cannot discharge an original syntax obligation.
        let original = d.eval(lam, env, NONE).unwrap();
        assert_ne!(original, typed);
        assert_eq!(d.info(original).ty(), NONE);
        let wrong = d.apps(f, &[g, c, b, a, h]).unwrap();
        assert!(matches!(
            d.infer(wrong),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(wrong).ty(), NONE);
    });
}

#[test]
fn signature_binder_captures_only_the_checked_prefix() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    // F (A B C : Prop) (h : ∀ _ : Prop, A → C) (z : C) : A
    let prop = case.push(Sort(LevelId::ZERO));
    let [b1, b2, b3, b4] = [1, 2, 3, 4].map(|i| case.push(Bound(i)));
    let ac = case.push(Pi(n, b3, b2, Explicit));
    let h_ty = case.push(Pi(n, prop, ac, Explicit));
    let z = case.push(Pi(n, b1, b4, Explicit));
    let mut signature = case.push(Pi(n, h_ty, z, Explicit));
    for _ in 0..3 {
        signature = case.push(Pi(n, prop, signature, Explicit));
    }
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let ty = d.eval(signature, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let [p, r, q] = [(); 3].map(|_| d.fresh(sort).unwrap());

        // A partial application must reopen the residual Pi with the same
        // sparse scope, then check the rest of a longer application.
        let once = d.apps(f, &[p]).unwrap();
        d.infer(once).unwrap();
        let partial = d.apps(f, &[p, r, q]).unwrap();
        let residual = d.infer(partial).unwrap();
        let prefix = d.signature(ty, 3).unwrap();
        assert_eq!(prefix.arity(), 3);
        assert_eq!(d.h.code[prefix.end() - 4], BIND_PI);
        let Node::Pi(expected, _) = d.node(residual) else {
            panic!()
        };
        let Node::Pi(_, s) = d.node(expected) else {
            panic!()
        };
        assert_eq!([0, 1, 2].map(|i| d.slot(s.env, i).unwrap()), [q, 0, p]);
        let h = d.fresh(expected).unwrap();
        let zq = d.fresh(q).unwrap();
        let full = d.apps(f, &[p, r, q, h, zq]).unwrap();
        assert_eq!(d.infer(full).unwrap(), p);
        assert!(address(d.info(ty).whnf).is_some());

        // Changing only B preserves the domain. Using total arity instead of
        // the checked prefix would capture C and z in place of A and C.
        let changed = d.apps(f, &[p, p, q, h, zq]).unwrap();
        let (_, args) = d.parts(changed);
        assert_eq!(d.verify_and_probe(ty, args, NONE).unwrap(), Some(p));
        // Swapping A and C invalidates h. Reject before checking the new z.
        let zp = d.fresh(p).unwrap();
        let wrong = d.apps(f, &[q, r, p, h, zp]).unwrap();
        assert!(matches!(
            d.infer(wrong),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(wrong).ty(), NONE);
        assert_eq!(d.info(zp).ty(), NONE);
        assert!(!d.finish(Err(KErr::Unsupported), 0).unwrap());
    });
}

#[test]
fn flat_calls_match_the_entire_application_and_recheck_the_argument() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    // f (G : Prop → Prop → Prop) (p q : Prop) (_ : G p q) : G q p
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let binary = case.push(Pi(n, prop, unary, Explicit));
    let [x, y, z, w] = [0, 1, 2, 3].map(|i| case.push(Bound(i)));
    let head = case.push(App(z, y));
    let proof = case.push(App(head, x));
    let head = case.push(App(w, y));
    let result = case.push(App(head, z));
    let last = case.push(Pi(n, proof, result, Explicit));
    let q = case.push(Pi(n, prop, last, Explicit));
    let p = case.push(Pi(n, prop, q, Explicit));
    let sig = case.push(Pi(n, binary, p, Explicit));
    let inner = case.push(Lambda(n, prop, y, Explicit));
    let left = case.push(Lambda(n, prop, inner, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, 0).unwrap();
        let binary = d.eval(binary, 0, 0).unwrap();
        let ty = d.eval(sig, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let g = d.fresh(binary).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        let pq = d.apps(g, &[p, q]).unwrap();
        let qp = d.apps(g, &[q, p]).unwrap();
        let h = d.fresh(pq).unwrap();
        d.infer(h).unwrap();
        let call = d.apps(f, &[g, p, q, h]).unwrap();
        let (_, args) = d.parts(call);
        assert_eq!(d.info(ty).whnf, NONE);
        d.check(call, qp).unwrap();
        let start = address(d.info(ty).whnf).unwrap() + 1;
        assert_eq!(d.h.code[start + 2], CALL | 2);
        assert_eq!(d.h.code[start + 6], CALL | 2);
        assert_eq!(d.info(call).ty(), qp);

        // A convertible expectation must not replace the intrinsic result.
        let alias = d.mk(Node::Ascribed(sort, q)).unwrap();
        let other = d.apps(g, &[alias, p]).unwrap();
        d.infer(other).unwrap();
        let h2 = d.fresh(pq).unwrap();
        let next = d.apps(f, &[g, p, q, h2]).unwrap();
        d.check(next, other).unwrap();
        assert_eq!(d.info(next).ty(), qp);

        // Neither the same head with swapped arguments nor a different
        // head with the same arguments suffices to establish identity.
        let j = d.fresh(binary).unwrap();
        let jp = d.apps(j, &[q, p]).unwrap();
        for expected in [pq, jp] {
            let h = d.fresh(pq).unwrap();
            let wrong = d.apps(f, &[g, p, q, h]).unwrap();
            assert!(matches!(
                d.check(wrong, expected),
                Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
            ));
            assert_eq!(d.info(wrong).ty(), NONE);
        }
        // A conversion-only type cannot certify the original proof.
        let bad = d.fresh(qp).unwrap();
        d.info_mut(bad).remember(pq);
        let wrong = d.apps(f, &[g, p, q, bad]).unwrap();
        // Even a successful conversion-only replay cannot certify an
        // application whose last argument has the wrong intrinsic type.
        assert_eq!(d.known(wrong).unwrap(), qp);
        assert_eq!(d.info(wrong).ty(), NONE);
        assert!(matches!(
            d.check(wrong, qp),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(wrong).ty(), NONE);

        // An original can retain a beta redex. The identity candidate
        // cannot suppress the reduction of the typed template.
        let left = d.eval(left, 0, NONE).unwrap();
        let raw = d.apps(left, &[p, q]).unwrap();
        assert_ne!(raw, p);
        let redex = d.apps(f, &[left, p, q, h]).unwrap();
        let (_, redex_args) = d.parts(redex);
        assert_eq!(
            d.run_piece(start + 2, start + 6, Tail::Span(redex_args), raw)
                .unwrap(),
            p
        );
        assert_eq!(d.replay_result(ty, redex_args).unwrap(), Some(q));

        // Even an exact match must charge for reading all edges.
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 2);
        let stopped = d.run_piece(start + 6, start + 10, Tail::Span(args), qp);
        d.k.restore_limit(saved);
        assert!(matches!(stopped, Err(KErr::Abort)));
    });
}

#[test]
fn matching_an_application_rechecks_the_prefix_and_every_nested_operand() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    // f (G : Prop → Prop → Prop → Prop) (p q ignored : Prop)
    //   (h : G p q p) : G p q p
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let binary = case.push(Pi(n, prop, unary, Explicit));
    let ternary = case.push(Pi(n, prop, binary, Explicit));
    let [x, y, z, a, b] = [0, 1, 2, 3, 4].map(|i| case.push(Bound(i)));
    let mut triple = |g, p, q| {
        let gp = case.push(App(g, p));
        let gpq = case.push(App(gp, q));
        case.push(App(gpq, p))
    };
    let domain = triple(a, z, y);
    let result = triple(b, a, z);
    let mut tail = case.push(Pi(n, domain, result, Explicit));
    for _ in 0..3 {
        tail = case.push(Pi(n, prop, tail, Explicit));
    }
    let sig = case.push(Pi(n, ternary, tail, Explicit));
    let identity = case.push(Lambda(n, prop, x, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let ty = d.eval(sig, 0, 0).unwrap();
        let unary = d.eval(unary, 0, 0).unwrap();
        let ternary = d.eval(ternary, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let g = d.fresh(ternary).unwrap();
        let k = d.fresh(unary).unwrap();
        let [p, r] = [(); 2].map(|_| d.fresh(sort).unwrap());
        let q = d.apps(k, &[p]).unwrap();
        let other = d.apps(k, &[r]).unwrap();
        let exact = d.apps(g, &[p, q, p]).unwrap();
        let changed = d.apps(g, &[p, other, p]).unwrap();
        let h = d.fresh(exact).unwrap();
        d.infer(h).unwrap();
        let call = d.apps(f, &[g, p, q, p, h]).unwrap();
        assert_eq!(d.info(ty).whnf, NONE);
        d.check(call, exact).unwrap();
        assert!(address(d.info(ty).whnf).is_some());

        let another = d.fresh(exact).unwrap();
        assert_eq!(d.known(another).unwrap(), exact);
        assert_eq!(d.info(another).ty(), NONE);
        let valid = d.apps(f, &[g, p, q, p, another]).unwrap();
        d.check(valid, exact).unwrap();
        assert_eq!(d.info(another).ty(), exact);

        // The head, arity and both outer operands match. A difference
        // inside q must block reuse in both a domain and a result.
        let bad_domain = d.apps(f, &[g, p, other, p, h]).unwrap();
        let bad_result = d.apps(f, &[g, p, q, r, h]).unwrap();
        let wrong = d.fresh(changed).unwrap();
        let forged = d.mk(Node::Ascribed(exact, wrong)).unwrap();
        d.info_mut(forged).remember(exact);
        let bad_proof = d.apps(f, &[g, p, q, p, forged]).unwrap();
        let id = d.eval(identity, 0, NONE).unwrap();
        let invalid = d.apps(id, &[sort]).unwrap();
        d.info_mut(invalid).remember(sort);
        let bad_prefix = d.apps(f, &[g, p, q, invalid, h]).unwrap();
        for (bad, expected) in [
            (bad_domain, changed),
            (bad_result, changed),
            (bad_proof, exact),
            (bad_prefix, exact),
        ] {
            assert!(matches!(
                d.check(bad, expected),
                Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
            ));
            assert_eq!(d.info(bad).ty(), NONE);
        }
        assert_eq!(d.info(forged).ty(), NONE);
        assert_eq!(d.info(invalid).ty(), NONE);
    });
}

#[test]
fn a_matching_raw_lambda_application_does_not_replace_the_intrinsic_result() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    // f (G : Prop → Prop) (p : Prop) (_ : G p) : G p
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let [x, y, z] = [0, 1, 2].map(|i| case.push(Bound(i)));
    let domain = case.push(App(y, x));
    let result = case.push(App(z, y));
    let proof = case.push(Pi(n, domain, result, Explicit));
    let arg = case.push(Pi(n, prop, proof, Explicit));
    let sig = case.push(Pi(n, unary, arg, Explicit));
    let identity = case.push(Lambda(n, prop, x, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let ty = d.eval(sig, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let g = d.eval(identity, 0, NONE).unwrap();
        let p = d.fresh(sort).unwrap();
        let redex = d.apps(g, &[p]).unwrap();
        let h = d.fresh(redex).unwrap();
        d.infer(h).unwrap();
        let call = d.apps(f, &[g, p, h]).unwrap();
        assert_eq!(d.info(ty).whnf, NONE);
        d.check(call, redex).unwrap();
        assert!(address(d.info(ty).whnf).is_some());
        assert_eq!(d.infer(call).unwrap(), p);
        assert_ne!(redex, p);
    });
}

#[test]
fn closed_signature_operands_distinguish_instances_of_one_constant() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let u = case.name("u");
    let name = case.name("P");
    let l = case
        .levels
        .append(LevelKind::Param(u), &case.names, &mut case.budget)
        .unwrap();
    let one = case
        .levels
        .append(
            LevelKind::Succ(LevelId::ZERO),
            &case.names,
            &mut case.budget,
        )
        .unwrap();
    // P.{u} : Prop := ∀ _ : Sort u, ∀ p : Prop, p
    // f.{u} (G : Prop → Prop) (_ : G P.{u}) : Prop
    let prop = case.push(Sort(LevelId::ZERO));
    let sort_u = case.push(Sort(l));
    let x = case.push(Bound(0));
    let bottom = case.push(Pi(n, prop, x, Explicit));
    let value = case.push(Pi(n, sort_u, bottom, Explicit));
    case.define(name, &[u], prop, value);
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let operand = case.push(Constant(name, &[l]));
    let required = case.push(App(x, operand));
    let tail = case.push(Pi(n, required, prop, Explicit));
    let sig = case.push(Pi(n, unary, tail, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let unary = d.eval(unary, 0, 0).unwrap();
        let g = d.fresh(unary).unwrap();
        let instances = [LevelId::ZERO, one].map(|level| {
            let (ci, li) = d.k.inference_instance(name, &[level], 0, true).unwrap();
            let ty = d.eval(sig, 0, li).unwrap();
            let f = d.fresh(ty).unwrap();
            let p = d.mk(Node::Const(ci, li)).unwrap();
            let gp = d.apps(g, &[p]).unwrap();
            let h = d.fresh(gp).unwrap();
            d.infer(h).unwrap();
            (ty, f, h)
        });
        for (i, (ty, f, h)) in instances.into_iter().enumerate() {
            let good = d.apps(f, &[g, h]).unwrap();
            assert_eq!(d.info(ty).whnf, NONE);
            d.check(good, sort).unwrap();
            assert!(address(d.info(ty).whnf).is_some());
            let bad = d.apps(f, &[g, instances[1 - i].2]).unwrap();
            assert!(matches!(
                d.check(bad, sort),
                Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
            ));
            assert_eq!(d.info(bad).ty(), NONE);
        }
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
fn signature_prefix_checks_the_exposed_dependent_tail() {
    // f : (A : Prop) → A. The additional Pi in f (P → Q) x is
    // visible only after substituting the actual first argument.
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let x0 = case.push(Bound(0));
    let x2 = case.push(Bound(2));
    let arrow = case.push(Pi(n, x0, x2, Explicit));
    let sig = case.push(Pi(n, prop, x0, Explicit));
    case.run(|d| {
        let ty = d.eval(sig, 0, 0).unwrap();
        let sort = d.eval(prop, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        let x = d.fresh(p).unwrap();
        let y = d.fresh(q).unwrap();
        let [pq, qp] = [(q, p), (p, q)].map(|(b, a)| {
            let env = d.push(0, b).unwrap();
            let env = d.push(env, a).unwrap();
            d.eval(arrow, env, 0).unwrap()
        });
        let one = d.apps(f, &[pq, x]).unwrap();
        let two = d.apps(f, &[qp, y]).unwrap();
        assert_eq!(d.infer(one).unwrap(), q);
        d.check(two, p).unwrap();
        assert_eq!(d.infer(two).unwrap(), p);
        let at = address(d.info(ty).whnf).unwrap();
        assert_eq!(d.h.code[at].count_ones(), 1);
        assert!(d.finish(Ok(()), 0).unwrap());
        d.restore_graph().unwrap();
        let partial = d.apps(f, &[pq]).unwrap();
        assert_eq!(d.infer(partial).unwrap(), pq);
        let bad = d.apps(f, &[pq, y]).unwrap();
        let (_, args) = d.parts(bad);
        assert_eq!(d.replay_result(ty, args).unwrap(), Some(q));
        assert!(d.check(bad, q).is_err());
        assert_eq!(d.info(bad).ty(), NONE);
        for args in [[p, x], [x, y]] {
            let bad = d.apps(f, &args).unwrap();
            assert!(d.infer(bad).is_err());
            assert_eq!(d.info(bad).ty(), NONE);
        }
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
            assert!(matches!(
                d.check(bad, sort),
                Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
            ));
            assert_eq!(d.info(bad).ty(), NONE);
        });
    }
}

#[test]
fn joint_check_needs_only_the_terminal_sort() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let one = case
        .levels
        .append(
            LevelKind::Succ(LevelId::ZERO),
            &case.names,
            &mut case.budget,
        )
        .unwrap();
    let two = case
        .levels
        .append(LevelKind::Succ(one), &case.names, &mut case.budget)
        .unwrap();
    let prop = case.push(Sort(LevelId::ZERO));
    let data = case.push(Sort(one));
    let x = case.push(Bound(0));
    let y = case.push(Bound(1));
    let statement = case.push(Pi(n, prop, x, Explicit));
    let high = case.push(Pi(n, data, prop, Explicit));
    let high_value = case.push(Lambda(n, data, statement, Explicit));
    let tail = case.push(Pi(n, x, y, Explicit));
    let theorem = case.push(Pi(n, prop, tail, Explicit));
    let body = case.push(Lambda(n, x, x, Explicit));
    let proof = case.push(Lambda(n, prop, body, Explicit));
    case.run(|d| {
        d.check_roots(high, high_value, Kind::Definition, &mut false)
            .unwrap();
        let mut formed = false;
        assert!(matches!(
            d.check_roots(high, high_value, Kind::Theorem, &mut formed),
            Err(KErr::Rejected(Negative::ExpectedProposition))
        ));
        assert!(!formed);
        let ty = d.eval(high, 0, NONE).unwrap();
        let exact = d.infer(ty).unwrap();
        let level = d.sort_of(exact).unwrap();
        assert!(d.k.level_eq(level, two).unwrap());
        d.check_roots(theorem, proof, Kind::Theorem, &mut formed)
            .unwrap();
        assert!(formed);
    });
}

#[test]
fn only_completed_rigid_root_equations_can_reject() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let one = case
        .levels
        .append(
            LevelKind::Succ(LevelId::ZERO),
            &case.names,
            &mut case.budget,
        )
        .unwrap();
    let prop = case.push(Sort(LevelId::ZERO));
    let data = case.push(Sort(one));
    let x = case.push(Bound(0));
    let id = case.push(Lambda(n, prop, x, Explicit));
    let local = case.push(Pi(n, prop, x, Explicit));
    let other = case.push(Pi(n, prop, data, Explicit));
    let same = case.push(Pi(n, prop, prop, Explicit));
    case.run(|d| {
        d.k.depth = MAX_DEPTH;
        assert!(matches!(
            d.check_roots(local, id, Kind::Theorem, &mut false),
            Err(KErr::Unsupported)
        ));
        d.k.depth = 0;
        d.uncertain = true;
        assert!(matches!(
            d.check_roots(local, id, Kind::Theorem, &mut false),
            Err(KErr::Unsupported)
        ));
        d.uncertain = false;
        assert!(matches!(
            d.check_roots(local, id, Kind::Theorem, &mut false),
            Err(KErr::Rejected(Negative::RenovationRigidTypeMismatch))
        ));
        assert!(matches!(
            d.check_roots(other, id, Kind::Definition, &mut false),
            Err(KErr::Rejected(Negative::RenovationSortMismatch))
        ));
        d.check_roots(same, id, Kind::Definition, &mut false)
            .unwrap();
        assert_eq!((d.k.depth, d.next_local), (0, 0));
    });
}

#[test]
fn paired_binders_preserve_the_depth_limit_and_require_prop() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let u = case.name("u");
    let level = case
        .levels
        .append(LevelKind::Param(u), &case.names, &mut case.budget)
        .unwrap();
    let sort = case.push(Sort(level));
    let x = case.push(Bound(0));
    let y = case.push(Bound(1));
    let rest = case.push(Pi(n, x, y, Explicit));
    let ty = case.push(Pi(n, sort, rest, Explicit));
    let id = case.push(Lambda(n, x, x, Explicit));
    let value = case.push(Lambda(n, sort, id, Explicit));
    case.run(|d| {
        // A : Sort u, x : A ⊢ x : A. Without a constraint on u this
        // is a valid definition but cannot be classified as a theorem.
        assert!(matches!(
            d.check_roots(ty, value, Kind::Theorem, &mut false),
            Err(KErr::Rejected(Negative::ExpectedProposition))
        ));
        d.check_roots(ty, value, Kind::Definition, &mut false)
            .unwrap();
        d.k.depth = MAX_DEPTH - 1;
        assert!(matches!(
            d.check_roots(ty, value, Kind::Definition, &mut true),
            Err(KErr::Unsupported)
        ));
        assert_eq!(d.k.depth, MAX_DEPTH - 1);
        assert_eq!(d.next_local, 0);
        d.k.depth = 0;
        d.check_roots(ty, value, Kind::Definition, &mut true)
            .unwrap();
    });
}

#[test]
fn signature_open_cannot_capture_a_generated_local() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let p = case.push(Free(0));
    let body = case.push(Pi(n, prop, p, Explicit));
    let sig = case.push(Pi(n, prop, body, Explicit));
    case.run(|d| {
        let ty = d.eval(sig, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let sort = d.eval(prop, 0, 0).unwrap();
        let arg = d.fresh(sort).unwrap();
        let call = d.apps(f, &[arg, arg]).unwrap();
        let (_, args) = d.parts(call);
        // A generated free outside the checked prefix can never be
        // smuggled through an OPEN continuation.
        assert!(d.apply::<true>(ty, Call::Graph(args), NONE).is_err());
        assert!(d.apply::<true>(ty, Call::Graph(args), NONE).is_err());
        assert_eq!(d.info(ty).whnf, UNSUPPORTED);
        assert_eq!(d.replay_result(ty, args).unwrap(), None);
    });
}

#[test]
fn signature_bitmap_covers_the_last_domain_at_full_arity() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let mut body = case.push(Bound(31));
    for i in (0..31).rev() {
        let d = case.push(Bound(i));
        body = case.push(Pi(n, d, body, Explicit));
    }
    let sig = case.push(Pi(n, prop, body, Explicit));
    case.run(|d| {
        let ty = d.eval(sig, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let sort = d.eval(prop, 0, 0).unwrap();
        let p = d.fresh(sort).unwrap();
        let x = d.fresh(p).unwrap();
        let mut a = [x; 32];
        a[0] = p;
        let call = d.apps(f, &a).unwrap();
        let (_, args) = d.parts(call);
        assert_eq!(d.info(ty).whnf, NONE);
        assert_eq!(d.verify_and_probe(ty, args, NONE).unwrap(), Some(p));
        let pc = address(d.info(ty).whnf).unwrap();
        assert_eq!(d.h.code[pc], u32::MAX);
        assert_eq!(d.replay_result(ty, args).unwrap(), Some(p));
        let partial = Args { len: 31, ..args };
        assert_eq!(d.replay_result(ty, partial).unwrap(), None);
        a[31] = p;
        let wrong = d.apps(f, &a).unwrap();
        let (_, bad) = d.parts(wrong);
        assert!(matches!(
            d.verify_and_probe(ty, bad, NONE),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(wrong).ty(), NONE);
    });
}

#[test]
fn unary_signature_checks_its_only_argument_before_returning_it() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let body = case.push(Bound(0));
    let sig = case.push(Pi(n, prop, body, Explicit));
    case.run(|d| {
        let ty = d.eval(sig, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let sort = d.eval(prop, 0, 0).unwrap();
        let p = d.fresh(sort).unwrap();
        let x = d.fresh(p).unwrap();
        let call = d.apps(f, &[p]).unwrap();
        let (_, args) = d.parts(call);
        assert_eq!(d.apply::<true>(ty, Call::Graph(args), NONE).unwrap(), p);
        assert!(d.signature(ty, 1).is_none());
        d.infer(f).unwrap();
        let env = d.push(0, p).unwrap();
        assert_eq!(
            d.source_application(f, &mut [body.slot()], env, p).unwrap(),
            Some(p)
        );
        let env = d.push(0, x).unwrap();
        assert!(d.source_application(f, &mut [body.slot()], env, p).is_err());
        let bad = d.apps(f, &[x]).unwrap();
        let (_, args) = d.parts(bad);
        assert!(matches!(
            d.verify_and_probe(ty, args, NONE),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(bad).ty(), NONE);
    });
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn template_field_selection_preserves_original_constructor_premises() {
    use crate::check::environment::validation::stream::with_theorem_fixture;
    let fixture = include_str!("../../../../../../tests/recursor_fields.ndjson");
    let (prefix, _) = fixture.split_once(r#"{"in":43,"#).unwrap();
    // second (p : Parcel) := p.2. The theorem uses Parcel.make low high.
    let input = format!(
        "{prefix}{}",
        r#"{"in":43,"str":{"pre":0,"str":"second"}}
{"in":44,"str":{"pre":0,"str":"picked"}}
{"ie":135,"forallE":{"binderInfo":"default","name":0,"type":83,"body":3}}
{"ie":136,"proj":{"idx":1,"struct":8,"typeName":29}}
{"ie":137,"lam":{"binderInfo":"default","name":0,"type":83,"body":136}}
{"def":{"all":[43],"hints":"abbrev","levelParams":[],"name":43,"safety":"safe","type":135,"value":137}}
{"ie":138,"const":{"name":43,"us":[]}}
{"ie":139,"app":{"fn":90,"arg":9}}
{"ie":140,"app":{"fn":139,"arg":5}}
{"ie":141,"app":{"fn":138,"arg":140}}
{"ie":142,"app":{"fn":26,"arg":141}}
{"ie":143,"app":{"fn":26,"arg":136}}
{"ie":144,"forallE":{"binderInfo":"default","name":0,"type":143,"body":3}}
{"ie":145,"forallE":{"binderInfo":"default","name":0,"type":83,"body":144}}
{"thm":{"all":[44],"levelParams":[],"name":44,"type":142,"value":134}}
"#
    );
    with_theorem_fixture(&input, |env, _, scope, decoder, b| {
        let (names, source, exprs) = decoder.syntax();
        let [hi, parcel, make, proj, call, subject] =
            [5, 83, 90, 136, 141, 140].map(|i| exprs.resolve_slot(i, b).unwrap());
        let [signature, at_high, low_prop, switch] =
            [145, 134, 27, 3].map(|i| exprs.resolve_slot(i, b).unwrap());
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
        let high = d.eval(hi, 0, NONE).unwrap();
        let ty = d.eval(parcel, 0, NONE).unwrap();
        let record = d.eval(subject, 0, NONE).unwrap();
        let app = d.eval(call, 0, NONE).unwrap();
        d.infer(app).unwrap();
        assert_eq!(d.delta(app).unwrap(), Some(high));
        assert!(address(d.info(d.parts(app).0).whnf).is_some());
        let scope = Scope {
            body: proj,
            env: 0,
            li: 0,
        };
        assert_eq!(d.body(scope, record).unwrap(), high);
        let raw = Scope { li: NONE, ..scope };
        let original = d.body(raw, record).unwrap();
        let Node::Proj(sci, 1, x) = d.node(original) else {
            panic!()
        };
        assert_eq!(x, record);
        assert_eq!(d.whnf(original).unwrap(), high);

        // A neutral stays projected. An ascription neither forces the
        // subject nor blocks a previously established normal form.
        let neutral = d.fresh(ty).unwrap();
        let stuck = d.template_projection(sci, 1, neutral).unwrap();
        assert!(matches!(d.node(stuck), Node::Proj(_, 1, x) if x == neutral));
        let alias = d.mk(Node::Ascribed(ty, record)).unwrap();
        let delayed = d.template_projection(sci, 1, alias).unwrap();
        assert!(matches!(d.node(delayed), Node::Proj(_, 1, x) if x == alias));
        assert_eq!(d.info(alias).normal(), NONE);
        assert_eq!(d.whnf(alias).unwrap(), record);
        assert_eq!(d.template_projection(sci, 1, alias).unwrap(), high);
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps);
        assert!(matches!(
            d.template_projection(sci, 1, alias),
            Err(KErr::Abort)
        ));
        d.k.restore_limit(saved);
        assert!(matches!(
            d.template_projection(sci, 2, record),
            Err(KErr::Unsupported)
        ));

        // The first field has type Type instead of Switch. Original
        // inference must reject even though the second field is valid.
        let ctor = d.eval(make, 0, NONE).unwrap();
        let invalid = d.apps(ctor, &[ty, high]).unwrap();
        // f (p : Parcel) (_ : switchProperty p.2) : Switch.
        // Matching the selected field cannot authorize the first field.
        let sig = d.eval(signature, 0, 0).unwrap();
        let f = d.fresh(sig).unwrap();
        let expected = d.eval(switch, 0, NONE).unwrap();
        let good_h = d.eval(at_high, 0, NONE).unwrap();
        let low_ty = d.eval(low_prop, 0, NONE).unwrap();
        let wrong_h = d.fresh(low_ty).unwrap();
        d.infer(good_h).unwrap();
        d.infer(wrong_h).unwrap();
        let valid = d.apps(f, &[record, good_h]).unwrap();
        assert_eq!(d.info(sig).whnf, NONE);
        d.check(valid, expected).unwrap();
        assert!(address(d.info(sig).whnf).is_some());
        for args in [[record, wrong_h], [invalid, good_h]] {
            let invalid_call = d.apps(f, &args).unwrap();
            assert!(matches!(
                d.check(invalid_call, expected),
                Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
            ));
            assert_eq!(d.info(invalid_call).ty(), NONE);
        }
        let bad = d.body(raw, invalid).unwrap();
        assert!(matches!(
            d.infer(bad),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
        assert_eq!(d.info(bad).ty(), NONE);
        assert_eq!(d.k.depth, 0);
    });
}

#[test]
fn wide_capture_keys_ignore_only_the_unused_prefix() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let x = case.push(Bound(32));
    let y = case.push(Bound(40));
    let one = case.push(App(x, x));
    let two = case.push(App(x, y));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let a = d.fresh(sort).unwrap();
        let b = d.fresh(sort).unwrap();
        let mut make = |inner, middle, outer| {
            let mut env = 0;
            for i in (0..=40).rev() {
                env = d
                    .push(
                        env,
                        match i {
                            0..32 => inner,
                            32 => middle,
                            40 => outer,
                            _ => a,
                        },
                    )
                    .unwrap();
            }
            env
        };
        let first = make(a, a, b);
        let second = make(b, a, b);
        let third = make(a, b, b);
        let fourth = make(a, a, a);
        for li in [NONE, 0] {
            for body in [one, two] {
                let expected = d.eval(body, first, li).unwrap();
                let before = d.k.steps;
                assert_eq!(d.eval(body, second, li).unwrap(), expected);
                assert_eq!(d.k.steps - before, if body == one { 33 } else { 32 });
                // A pending argument is part of the skipped prefix. A warm
                // read must not materialize it or shift the outer captures.
                let scope = Scope {
                    body,
                    env: d.outer(first),
                    li,
                };
                let rows = d.h.envs.len();
                assert_eq!(d.body(scope, sort).unwrap(), expected);
                assert_eq!(d.h.envs.len(), rows);
                assert_ne!(d.eval(body, third, li).unwrap(), expected);
                assert_eq!(d.eval(body, fourth, li).unwrap() == expected, body == one);
            }
        }
    });
}

#[test]
fn a_warm_wide_application_never_walks_past_the_display() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let calls = [WINDOW - 1, WINDOW, 4096].map(|depth| {
        let f = case.push(Bound(depth as u32));
        (depth, case.push(App(f, prop)))
    });
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let universe = d.infer(sort).unwrap();
        let ty = d.binder(false, universe, prop, 0, NONE).unwrap();
        let f = d.fresh(ty).unwrap();
        let answer = d.apps(f, &[sort]).unwrap();
        for (depth, body) in calls {
            let mut env = d.push(0, f).unwrap();
            for _ in 0..depth {
                env = d.push(env, sort).unwrap();
            }
            assert_eq!(d.eval(body, env, NONE).unwrap(), answer);
            let before = d.k.steps;
            assert_eq!(d.eval(body, env, NONE).unwrap(), answer);
            let charge = if depth < WINDOW {
                (depth + 1) as u64
            } else {
                0
            };
            assert_eq!(d.k.steps - before, charge);
        }
    });
}

#[test]
fn short_and_wide_walks_keep_the_last_original_operand() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let f = case.push(Bound(0));
    let missing = case.push(Bound(1));
    let mut prefix = f;
    for _ in 1..MAX_ARITY {
        prefix = case.push(App(prefix, prop));
    }
    let short = case.push(App(prefix, prop));
    let wide = case.push(App(short, prop));
    let bad_short = case.push(App(prefix, missing));
    let bad_wide = case.push(App(short, missing));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let g = d.fresh(sort).unwrap();
        let env = d.push(0, g).unwrap();
        for (a, b, n) in [
            (short, bad_short, MAX_ARITY),
            (wide, bad_wide, MAX_ARITY + 1),
        ] {
            assert!(d.eval(b, env, NONE).is_err());
            let id = d.eval(a, env, NONE).unwrap();
            assert_eq!(id, d.apps(g, &[sort; MAX_ARITY + 1][..n]).unwrap());
            assert!(d.eval(b, env, NONE).is_err());
        }
    });
}

#[test]
fn signature_identity_preserves_the_universe_arguments_on_the_constant() {
    let mut case = Example::new();
    let [u, v, c] = ["u", "v", "C"].map(|x| case.name(x));
    let [a, b] = [u, v].map(|name| {
        case.levels
            .append(LevelKind::Param(name), &case.names, &mut case.budget)
            .unwrap()
    });
    let n = NameId::ANONYMOUS;
    let x = case.push(Bound(0));
    let first = case.push(Sort(a));
    let second = case.push(Sort(b));
    let end = case.push(Pi(n, second, first, Explicit));
    let sig = case.push(Pi(n, first, end, Explicit));
    let one = case.push(Bound(1));
    let inner = case.push(Lambda(n, second, one, Explicit));
    let term = case.push(Lambda(n, first, inner, Explicit));
    case.define(c, &[u, v], sig, term);
    let f = case.name("f");
    let unary = case.push(Pi(n, first, first, Explicit));
    let value = case.push(Lambda(n, first, x, Explicit));
    case.define(f, &[u], unary, value);
    case.run_with(&[u, v], |d| {
        let identity = d.eval(sig, 0, 0).unwrap();
        let (ci, li) = d.k.inference_instance(c, &[a, b], 0, true).unwrap();
        assert_ne!(li, 0);
        let id = d.mk(Node::Const(ci, li)).unwrap();
        assert_eq!(d.infer(id).unwrap(), identity);
        assert!(matches!(d.node(id), Node::Const(_, actual) if actual == li));
        assert_eq!(d.k.li_levels(li), &[a, b]);
        for swapped in [[b, a], [a, a], [a, LevelId::ZERO]] {
            let (_, other) = d.k.inference_instance(c, &swapped, 0, true).unwrap();
            let value = d.mk(Node::Const(ci, other)).unwrap();
            assert_ne!(d.infer(value).unwrap(), identity);
        }
        let identity = d.eval(unary, 0, 0).unwrap();
        for (actual, expected) in [(a, true), (b, false)] {
            let (ci, li) = d.k.inference_instance(f, &[actual], 0, true).unwrap();
            let value = d.mk(Node::Const(ci, li)).unwrap();
            assert_eq!(d.infer(value).unwrap() == identity, expected);
        }
    });
}

#[test]
fn the_source_index_can_be_rebuilt_without_losing_checked_types() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let reserved = d.reserved;
        assert_eq!(d.eval(prop, 0, NONE).unwrap(), sort);
        assert_eq!(d.eval(prop, 0, 0).unwrap(), sort);
        assert_eq!(d.h.source[&(prop, 0, NONE)], sort);
        assert_eq!(d.h.source[&(prop, 0, 0)], sort);
        assert_eq!(d.reserved, reserved);

        let ty = d.infer(sort).unwrap();
        assert!(d.finish(Ok(()), 0).unwrap());
        let live = d.k.b.snapshot().live_capacity_bytes;
        let (index, bytes) = d.k.graph.dag.take_source(&mut d.k.reserved).unwrap();
        drop(index);
        d.k.b.release(bytes).unwrap();
        assert!(d.k.b.snapshot().live_capacity_bytes < live);
        d.restore_graph().unwrap();
        assert!(d.h.source.is_empty());
        assert_eq!(d.eval(prop, 0, NONE).unwrap(), sort);
        assert_eq!(d.info(sort).ty(), ty);
        assert_eq!(d.k.b.snapshot().live_capacity_bytes, live);
    });
}

#[test]
fn template_beta_never_discharges_a_discarded_source_argument() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let outer = case.push(Bound(1));
    let keep = case.push(Lambda(NameId::ANONYMOUS, prop, outer, Explicit));
    // The argument Prop has type Type, even if beta discards it.
    let bad = case.push(App(keep, prop));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let [p, q] = [(); 2].map(|_| d.fresh(sort).unwrap());
        for x in [p, q] {
            let env = d.push(0, x).unwrap();
            if x == q {
                // An earlier original must not prevent template beta either.
                assert_ne!(d.eval(bad, env, NONE).unwrap(), x);
            }
            assert_eq!(d.eval(bad, env, 0).unwrap(), x);
            assert!(d.finish(Ok(()), 0).unwrap());
            d.restore_graph().unwrap();
            for _ in 0..2 {
                let original = d.eval(bad, env, NONE).unwrap();
                let (head, args) = d.parts(original);
                assert!(matches!(d.node(head), Node::Lam(..)));
                assert_eq!(d.slice(args), &[sort]);
                assert!(matches!(
                    d.check(original, sort),
                    Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
                ));
                assert_eq!(d.info(original).ty(), NONE);
                let end = d.source_end;
                d.source_end = bad.slot() as usize;
                assert!(matches!(d.eval(bad, env, NONE), Err(KErr::Unsupported)));
                d.source_end = end;
            }
        }
    });
}

#[test]
fn shared_calls_stay_bounded_after_interruption() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let x = case.push(Bound(0));
    let f = case.push(Bound(1));
    // The expanded tree has over 2^24 leaves. Each level references
    // the same shared child twice, with an unrelated argument between.
    let middle = case.push(App(f, x));
    let mut root = x;
    for _ in 0..24 {
        let first = case.push(App(f, root));
        let second = case.push(App(first, middle));
        root = case.push(App(second, root));
    }
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let g = d.fresh(sort).unwrap();
        let env = d.push(0, g).unwrap();
        let env = d.push(env, sort).unwrap();
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 40);
        let stopped = d.eval(root, env, NONE);
        d.k.restore_limit(saved);
        assert!(matches!(stopped, Err(KErr::Abort)));
        assert_eq!(d.k.depth, 0);
        d.k.limit_total(d.k.steps + 4096);
        let mut value = d.eval(root, env, NONE).unwrap();
        d.k.restore_limit(saved);
        let child = d.apps(g, &[sort]).unwrap();
        for _ in 0..24 {
            let (head, args) = d.parts(value);
            let &[left, filler, right] = d.slice(args) else {
                panic!()
            };
            assert_eq!((head, filler, left), (g, child, right));
            value = left;
        }
        assert_eq!(value, sort);
    });
}

#[test]
fn open_result_preserves_binding_order_and_ignores_the_unchecked_tail() {
    // f : (A : Prop) → A → (B : Prop) → let C : Prop := A; C → B
    // The result has a hole at position one. The let and arrow binders
    // move B by two positions, so an unshifted argument index is wrong.
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let x0 = case.push(Bound(0));
    let x2 = case.push(Bound(2));
    let arrow = case.push(Pi(n, x0, x2, Explicit));
    let result = case.push(Let(n, prop, x2, arrow, false));
    let b = case.push(Pi(n, prop, result, Explicit));
    let h = case.push(Pi(n, x0, b, Explicit));
    let sig = case.push(Pi(n, prop, h, Explicit));
    case.run(|d| {
        let ty = d.eval(sig, 0, 0).unwrap();
        let sort = d.eval(prop, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        let x = d.fresh(p).unwrap();
        let y = d.fresh(q).unwrap();
        let first = d.apps(f, &[p, x, q]).unwrap();
        let expected = d.infer(first).unwrap();
        assert!(matches!(d.node(expected), Node::Pi(t, _) if t == p));
        assert_eq!(d.inst(expected, x).unwrap(), q);
        let second = d.apps(f, &[q, y, p]).unwrap();
        let other = d.infer(second).unwrap();
        assert!(matches!(d.node(other), Node::Pi(t, _) if t == q));
        assert_eq!(d.inst(other, y).unwrap(), p);
        let at = address(d.info(ty).whnf).unwrap();
        let end = at + 1 + (u32::BITS - d.h.code[at].leading_zeros()) as usize;
        assert_eq!(d.h.code[end - 3], OPEN);
        assert!(d.finish(Ok(()), 0).unwrap());
        d.restore_graph().unwrap();

        let suffix = d.fresh(p).unwrap();
        let bad = d.apps(f, &[p, y, q, suffix]).unwrap();
        let (_, args) = d.parts(bad);
        assert_eq!(d.replay_result(ty, args).unwrap(), Some(q));
        assert!(d.check(bad, q).is_err());
        assert_eq!(d.info(bad).ty(), NONE);
        assert_eq!(d.info(suffix).ty(), NONE);
        let wrong_tail = d.apps(f, &[p, x, q, y]).unwrap();
        assert!(d.infer(wrong_tail).is_err());
        assert_eq!(d.info(wrong_tail).ty(), NONE);
        let full = d.apps(f, &[p, x, q, suffix]).unwrap();
        assert_eq!(d.infer(full).unwrap(), q);
    });
}

#[test]
fn open_result_replaces_incomplete_code_and_charges_the_environment() {
    // Iterate a function too many times for a single substitution program.
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let fvar = case.push(Bound(1));
    let mut result = case.push(Bound(0));
    let last = result;
    for _ in 0..WORDS {
        result = case.push(App(fvar, result));
    }
    let arg = case.push(Pi(n, prop, result, Explicit));
    let sig = case.push(Pi(n, unary, arg, Explicit));
    case.run(|d| {
        let ty = d.eval(sig, 0, 0).unwrap();
        let sort = d.eval(prop, 0, 0).unwrap();
        let unary = d.eval(unary, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let g = d.fresh(unary).unwrap();
        let p = d.fresh(sort).unwrap();
        let call = d.apps(f, &[g, p]).unwrap();
        let (_, args) = d.parts(call);
        let interpreted = d.infer(call).unwrap();
        assert_eq!(
            d.verify_and_probe(ty, args, NONE).unwrap(),
            Some(interpreted)
        );
        let e = d.push(0, g).unwrap();
        let env = d.push(e, p).unwrap();
        assert_eq!(
            d.source_application(f, &mut [fvar.slot(), last.slot()], env, interpreted)
                .unwrap(),
            Some(interpreted)
        );
        let bad = d.push(e, g).unwrap();
        assert!(
            d.source_application(f, &mut [fvar.slot(), last.slot()], bad, interpreted)
                .is_err()
        );
        let tag = d.info(ty).whnf;
        let at = address(tag).unwrap();
        // One domain word and four result words. No part of the failed
        // nested application compilation may survive.
        assert_eq!(d.h.code[at], 0b1_0001);
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 4);
        let stopped = d.replay_result(ty, args);
        d.k.restore_limit(saved);
        assert!(matches!(stopped, Err(KErr::Abort)));
        assert_eq!(d.info(ty).whnf, tag);
        assert_eq!(d.replay_result(ty, args).unwrap(), Some(interpreted));
    });
}

#[test]
fn interrupted_signature_compilation_cannot_publish_a_partial_result() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let unary = case.push(Pi(n, prop, prop, Explicit));
    let fvar = case.push(Bound(1));
    let mut result = case.push(Bound(0));
    for _ in 0..WORDS {
        result = case.push(App(fvar, result));
    }
    let inner = case.push(Pi(n, prop, result, Explicit));
    let sig = case.push(Pi(n, unary, inner, Explicit));
    case.run(|d| {
        let ty = d.eval(sig, 0, 0).unwrap();
        let sort = d.eval(prop, 0, 0).unwrap();
        let unary = d.eval(unary, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let g = d.fresh(unary).unwrap();
        let p = d.fresh(sort).unwrap();
        let call = d.apps(f, &[g, p]).unwrap();
        let (_, args) = d.parts(call);
        let interpreted = d.known(call).unwrap();
        assert_eq!(d.info(ty).whnf, NONE);
        let before = d.h.code.len();
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 8);
        let stopped = d.verify_and_probe(ty, args, NONE);
        d.k.restore_limit(saved);
        assert!(matches!(stopped, Err(KErr::Abort)));
        assert_eq!(d.k.depth, 0);
        assert_eq!(d.h.code.len(), before);
        assert_eq!(d.info(ty).whnf, NONE);
        assert_eq!(d.replay_result(ty, args).unwrap(), None);
        assert_eq!(
            d.verify_and_probe(ty, args, NONE).unwrap(),
            Some(interpreted)
        );
    });
}

#[test]
fn open_result_must_fit_the_complete_piece_in_the_bitmap() {
    // A 29-argument program fits 28 one-word domains plus OPEN. One
    // further domain leaves a partial four-word result that must not run.
    for arity in [29u32, 30] {
        let mut case = Example::new();
        let n = NameId::ANONYMOUS;
        let prop = case.push(Sort(LevelId::ZERO));
        let oldest = case.push(Bound(arity - 1));
        let newest = case.push(Bound(0));
        let mut sig = case.push(Let(n, prop, oldest, newest, false));
        for _ in 0..arity {
            sig = case.push(Pi(n, prop, sig, Explicit));
        }
        case.run(|d| {
            let ty = d.eval(sig, 0, 0).unwrap();
            let sort = d.eval(prop, 0, 0).unwrap();
            let f = d.fresh(ty).unwrap();
            let p = d.fresh(sort).unwrap();
            let q = d.fresh(sort).unwrap();
            let mut actual = vec![q; arity as usize];
            actual[0] = p;
            let call = d.apps(f, &actual).unwrap();
            let before = d.h.code.len();
            assert_eq!(d.infer(call).unwrap(), p);
            let (_, args) = d.parts(call);
            let compiled = d.verify_and_probe(ty, args, NONE).unwrap();
            if arity == 29 {
                assert_eq!(compiled, Some(p));
                let at = address(d.info(ty).whnf).unwrap();
                assert_eq!(d.h.code[at], 0x8fff_ffff);
                assert_eq!(d.h.code.len(), before + 1 + WORDS + 2);
            } else {
                assert_eq!(compiled, None);
                assert_eq!(d.info(ty).whnf, UNSUPPORTED);
                assert_eq!(d.h.code.len(), before);
                assert_eq!(d.replay_result(ty, args).unwrap(), None);
            }
            // Recover through the selected route without publishing any
            // judgment for an unchecked suffix.
            actual[0] = q;
            let second = d.apps(f, &actual).unwrap();
            assert_eq!(d.infer(second).unwrap(), q);
        });
    }
}

#[test]
fn signature_identity_checks_the_entire_committed_universe_list() {
    for arity in 3..=5 {
        let mut case = Example::new();
        let names = ["u", "v", "w", "r", "s"].map(|x| case.name(x));
        let formals = &names[..arity];
        let levels: Vec<_> = formals
            .iter()
            .map(|&name| {
                case.levels
                    .append(LevelKind::Param(name), &case.names, &mut case.budget)
                    .unwrap()
            })
            .collect();
        // f (A : Sort last) : Sort last := A
        let f = case.name("f");
        let n = NameId::ANONYMOUS;
        let t = case.push(Sort(levels[arity - 1]));
        let x = case.push(Bound(0));
        let sig = case.push(Pi(n, t, t, Explicit));
        let value = case.push(Lambda(n, t, x, Explicit));
        case.define(f, formals, sig, value);
        case.run_with(formals, |d| {
            let identity = d.eval(sig, 0, 0).unwrap();
            let mut exchanged = levels.clone();
            exchanged.swap(arity - 1, arity - 2);
            let mut repeated = levels.clone();
            repeated[arity - 1] = levels[0];
            let mut changed_first = levels.clone();
            changed_first[0] = LevelId::ZERO;
            for actual in [&levels, &exchanged, &repeated, &changed_first] {
                let (ci, li) = d.k.inference_instance(f, actual, 0, true).unwrap();
                assert_ne!(li, 0);
                let h = d.mk(Node::Const(ci, li)).unwrap();
                let ty = d.infer(h).unwrap();
                // Only the three- and four-name committed owners qualify.
                // Even changing an unused formal must fail the exact match.
                let skip = arity <= 4 && actual == &levels;
                assert_eq!(ty == identity, skip);
                let Node::Pi(domain, scope) = d.node(ty) else {
                    panic!()
                };
                assert_eq!(scope.li, if skip { 0 } else { li });
                assert!(matches!(d.node(h), Node::Const(_, id) if id == li));
                assert_eq!(d.k.li_levels(li), actual.as_slice());
                let expected = d.mk(Node::Sort(actual[arity - 1])).unwrap();
                assert_eq!(domain, expected);
                let a = d.fresh(domain).unwrap();
                assert_eq!(d.inst(ty, a).unwrap(), expected);
            }
        });
    }
}
#[test]
fn interrupted_evaluation_publishes_no_result() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let x = case.push(Bound(0));
    let f = case.push(Bound(1));
    let app = case.push(App(f, x));
    case.run(|d| {
        let ty = d.eval(prop, 0, NONE).unwrap();
        let g = d.fresh(ty).unwrap();
        let parent = d.push(0, g).unwrap();
        let env = d.push(parent, ty).unwrap();
        let before = d.reserved;
        let entries = d.h.source.len();
        let bounds = d.k.limit;
        d.k.limit_total(d.k.steps);
        assert!(matches!(d.eval(app, env, NONE), Err(KErr::Abort)));
        d.k.restore_limit(bounds);
        assert_eq!(d.k.depth, 0);
        assert_eq!(d.reserved, before);
        assert_eq!(d.h.source.len(), entries);
        // A failed first visit cannot authorize a cache hit. Retry
        // the original evaluation within this graph.
        let id = d.eval(app, env, NONE).unwrap();
        assert_eq!(d.h.source.len(), entries + 1);
        assert_eq!(id, d.apps(g, &[ty]).unwrap());
        let parked = d.reserved;
        let live = d.k.b.snapshot().live_capacity_bytes;
        assert!(!d.finish(Err(KErr::Unsupported), 0).unwrap());
        assert_eq!(d.k.b.snapshot().live_capacity_bytes, live - parked);
        assert_eq!(d.k.graph.dag.reserved, 0);
    });
}

#[test]
fn wide_masks_cross_a_binder_and_compare_both_captures() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let one = case.push(Bound(1));
    // Under the nested Pi, index 64 must shift into the first word.
    let last = case.push(Bound(64));
    let body = case.push(Pi(n, one, last, Explicit));
    let too_far = case.push(Bound(65));
    let beyond = case.push(Pi(n, one, too_far, Explicit));
    case.run(|d| {
        // Every lookup collides in this one-row table. An incomplete walk
        // must not certify any mask, even on a subsequent request.
        let mut cache = [[NONE, 0, 0]];
        assert_eq!(d.k.binder_mask(body, 0, &mut cache).unwrap(), None);
        assert_eq!(
            d.k.binder_mask(body, 64, &mut cache).unwrap(),
            Some((1 << 63) | 2)
        );
        assert_eq!(
            d.k.binder_mask(body, 0, &mut cache).unwrap(),
            Some((1 << 63) | 2)
        );
        assert_eq!(d.k.binder_mask(beyond, 64, &mut cache).unwrap(), None);
        let t = d.eval(prop, 0, 0).unwrap();
        let [x, y, z] = [(); 3].map(|_| d.fresh(t).unwrap());
        let mut build = |a, b, c| {
            let mut env = d.push(0, a).unwrap();
            for _ in 0..61 {
                env = d.push(env, b).unwrap();
            }
            d.push(env, c).unwrap()
        };
        let left = build(x, z, y);
        let middle = build(x, x, y);
        let changed = build(z, z, y);
        let latest = build(x, z, z);
        for li in [NONE, 0] {
            let first = d.binder(true, t, body, left, li).unwrap();
            assert_eq!(first, d.binder(true, t, body, middle, li).unwrap());
            for bad in [changed, latest] {
                assert_ne!(first, d.binder(true, t, body, bad, li).unwrap());
            }
            let other = d.push(left, x).unwrap();
            let newer = d.push(left, y).unwrap();
            assert_ne!(
                d.binder(false, t, beyond, other, li).unwrap(),
                d.binder(false, t, beyond, newer, li).unwrap()
            );
        }
    })
}

#[test]
fn constant_identity_depends_on_the_ordered_actual_levels() {
    let mut case = Example::new();
    let [u, v, pair, mirror, single] = ["u", "v", "pair", "mirror", "single"].map(|s| case.name(s));
    let mut level = |kind| {
        case.levels
            .append(kind, &case.names, &mut case.budget)
            .unwrap()
    };
    let zero = LevelId::ZERO;
    let one = level(LevelKind::Succ(zero));
    let duplicate = level(LevelKind::Succ(zero));
    let [a, b] = [u, v].map(|name| level(LevelKind::Param(name)));
    let prop = case.push(Sort(zero));
    let ty = case.push(Sort(one));
    case.define(pair, &[u, v], ty, prop);
    case.define(mirror, &[u, v], ty, prop);
    case.define(single, &[u], ty, prop);
    let forward = case.push(Constant(pair, &[a, b]));
    let reverse = case.push(Constant(pair, &[b, a]));
    let fixed = case.push(Constant(pair, &[duplicate, zero]));
    let other = case.push(Constant(mirror, &[b, a]));
    let first = case.push(Constant(single, &[a]));
    let last = case.push(Constant(single, &[b]));
    let wrong = case.push(Constant(pair, &[a]));
    case.run(|d| {
        let ci = d.k.const_info(pair).unwrap();
        let high = d.k.canon_level(one).unwrap();
        let low = d.k.canon_level(zero).unwrap();
        let xy = d.k.intern_li(ci, &[high, low]).unwrap();
        let yx = d.k.intern_li(ci, &[low, high]).unwrap();
        // Exercise both insertion orders. A closed source constant must
        // agree even when the same universe has a different source slot.
        let x = d.mk(Node::Const(ci, xy)).unwrap();
        assert_eq!(x, d.eval(forward, 0, xy).unwrap());
        assert_eq!(x, d.eval(reverse, 0, yx).unwrap());
        assert_eq!(x, d.eval(fixed, 0, NONE).unwrap());
        let y = d.eval(reverse, 0, xy).unwrap();
        assert_eq!(y, d.mk(Node::Const(ci, yx)).unwrap());
        assert_ne!(x, y);
        assert_ne!(y, d.eval(other, 0, xy).unwrap());
        let z = d.eval(first, 0, xy).unwrap();
        assert_eq!(z, d.eval(last, 0, yx).unwrap());
        assert_ne!(z, d.eval(first, 0, yx).unwrap());
        assert!(d.eval(wrong, 0, xy).is_err());
    });
}

#[test]
fn short_constant_misses_keep_formals_and_recheck_arity() {
    let mut case = Example::new();
    let [u, v, plain, one, ab, ba] = ["u", "v", "plain", "one", "ab", "ba"].map(|s| case.name(s));
    let zero = LevelId::ZERO;
    let high = case
        .levels
        .append(LevelKind::Succ(zero), &case.names, &mut case.budget)
        .unwrap();
    let prop = case.push(Sort(zero));
    let ty = case.push(Sort(high));
    case.define(plain, &[], ty, prop);
    case.define(one, &[u], ty, prop);
    case.define(ab, &[u, v], ty, prop);
    case.define(ba, &[v, u], ty, prop);
    let terms = [plain, one, ab, ba].map(|name| {
        [
            case.push(Constant(name, &[])),
            case.push(Constant(name, &[high])),
            case.push(Constant(name, &[high, zero])),
        ]
    });
    case.run(|d| {
        let mut owners = Vec::new();
        for ((name, arity), choices) in [(plain, 0), (one, 1), (ab, 2), (ba, 2)]
            .into_iter()
            .zip(terms)
        {
            let ci = d.k.const_info(name).unwrap();
            // Simulate a retained signature requiring a fresh view.
            d.k.graph.consts[ci as usize].epoch = d.k.graph.constant_epoch.wrapping_sub(1);
            let x = d.eval(choices[arity], 0, NONE).unwrap();
            assert_eq!(
                d.k.graph.consts[ci as usize].epoch,
                d.k.graph.constant_epoch
            );
            let expected = d.k.intern_li(ci, &[high, zero][..arity]).unwrap();
            assert_eq!(d.mk(Node::Const(ci, expected)).unwrap(), x);
            owners.push(expected);
            for (i, e) in choices.into_iter().enumerate() {
                if i != arity {
                    assert!(d.eval(e, 0, NONE).is_err());
                }
            }
        }
        assert_eq!(owners[0], 0);
        assert_ne!(owners[2], owners[3]);
    });
}

#[test]
fn partial_source_calls_walk_each_binder_once() {
    let mut c = Example::new();
    let prop = c.push(Sort(LevelId::ZERO));
    let var = c.push(Bound(0));
    let name = c.name("last");
    let mut ty = prop;
    let mut body = var;
    for _ in 0..=MAX_ARITY {
        ty = c.push(Pi(NameId::ANONYMOUS, prop, ty, Explicit));
        body = c.push(Lambda(NameId::ANONYMOUS, prop, body, Explicit));
    }
    c.define(name, &[], ty, body);
    let head = c.push(Constant(name, &[]));
    c.run(|d| {
        let f = d.eval(head, 0, NONE).unwrap();
        let sort = d.eval(prop, 0, NONE).unwrap();
        let a = d.fresh(sort).unwrap();
        let env = d.push(0, a).unwrap();
        let mut ids = [var.slot(); MAX_ARITY];
        assert_eq!(d.source_application(f, &mut ids, env, NONE).unwrap(), None);
        assert_eq!(d.info(f).ty(), NONE);
        let ty = d.infer(f).unwrap();
        let call = d.apps(f, &[a]).unwrap();
        d.infer(call).unwrap();
        assert_eq!(d.info(ty).whnf, NONE);

        // A partial call can use a saved prefix and finish in the same traversal.
        for len in 1..=MAX_ARITY {
            // Warm the residual Pi before comparing substitution work.
            let call = d.apps(f, &[a; MAX_ARITY][..len]).unwrap();
            let expected = d.infer(call).unwrap();
            ids.fill(var.slot());
            let start = d.k.steps;
            let result = d
                .source_application(f, &mut ids[..len], env, NONE)
                .unwrap()
                .unwrap();
            let work = d.k.steps - start;
            assert!(matches!(d.node(result), Node::Pi(..)));
            assert_eq!(result, expected);
            let args = d.parts(call).1;
            let start = d.k.steps;
            assert_eq!(
                d.apply::<true>(ty, Call::Graph(args), NONE).unwrap(),
                result
            );
            // The source call also pays for admission and one slot lookup per argument.
            assert_eq!(work, d.k.steps - start + 2 + 2 * len as u64, "len {len}");
        }
        assert_eq!(d.signature(ty, MAX_ARITY as u32).unwrap().arity(), 2);
    });
}

#[test]
fn substitutions_use_formal_positions_and_keep_the_checked_prefix() {
    // The formal type is (A B : Prop) -> A -> B. Match A and B while
    // building the program, then separate them on replay. A let forces an OPEN
    // continuation just before the third argument.
    for opaque in [false, true] {
        let mut case = Example::new();
        let n = NameId::ANONYMOUS;
        let prop = case.push(Sort(LevelId::ZERO));
        let z = case.push(Bound(0));
        let one = case.push(Bound(1));
        let two = case.push(Bound(2));
        let domain = if opaque {
            case.push(Let(n, prop, one, z, false))
        } else {
            one
        };
        let last = case.push(Pi(n, domain, one, Explicit));
        let mid = case.push(Pi(n, prop, last, Explicit));
        let sig = case.push(Pi(n, prop, mid, Explicit));
        case.run(|d| {
            let ty = d.eval(sig, 0, 0).unwrap();
            let sort = d.eval(prop, 0, 0).unwrap();
            let f = d.fresh(ty).unwrap();
            let a = d.fresh(sort).unwrap();
            let b = d.fresh(sort).unwrap();
            let x = d.fresh(a).unwrap();
            let y = d.fresh(b).unwrap();
            let first = d.apps(f, &[a, a, x]).unwrap();
            assert_eq!(d.known(first).unwrap(), a);
            let bad = d.apps(f, &[a, a, y]).unwrap();
            let before = d.h.code.len();
            assert!(d.infer(bad).is_err());
            assert_eq!(d.info(ty).whnf, NONE);
            assert_eq!(d.h.code.len(), before);
            let args = d.parts(first).1;
            assert_eq!(d.apply::<true>(ty, Call::Graph(args), NONE).unwrap(), a);
            let s = d.signature(ty, 3).unwrap();
            assert_eq!(s.arity(), if opaque { 2 } else { 3 });
            assert_eq!(d.h.code[s.end()], args.start);
            let e = d.push(0, a).unwrap();
            let e = d.push(e, b).unwrap();
            for (arg, ok) in [(x, true), (y, false)] {
                let span = d.h.code[s.end()];
                let env = d.push(e, arg).unwrap();
                let mut ids = [two.slot(), one.slot(), z.slot()];
                let got = d.source_application(f, &mut ids, env, b);
                if ok {
                    assert_eq!(got.unwrap(), Some(b));
                    assert_eq!(ids[2], NONE);
                } else {
                    assert!(got.is_err());
                }
                assert_eq!(d.h.code[s.end()], span);
                let call = d.apps(f, &[a, b, arg]).unwrap();
                assert_eq!(d.known(call).unwrap(), b);
                assert_eq!(d.info(call).ty(), NONE);
                if ok {
                    assert_eq!(d.infer(call).unwrap(), b);
                } else {
                    assert!(d.infer(call).is_err());
                }
            }
        });
    }
}

fn warm_signature(d: &mut Dag<'_, '_, '_, '_>, head: ExprId, values: &[Id]) {
    let f = d.eval(head, 0, NONE).unwrap();
    let ty = d.infer(f).unwrap();
    let app = d.apps(f, values).unwrap();
    let args = d.parts(app).1;
    assert_eq!(d.info(ty).whnf, NONE);
    assert!(d.verify_and_probe(ty, args, NONE).unwrap().is_some());
}

#[test]
fn shared_source_proofs_need_one_judgment_per_node_until_a_value_is_requested() {
    let mut c = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = c.push(Sort(LevelId::ZERO));
    let x = c.push(Bound(0));
    let y = c.push(Bound(1));
    let z = c.push(Bound(2));
    // combine : ∀ P : Prop, P → P → P, returning its first proof.
    let name = c.name("combine");
    let mut ty = z;
    let mut body = y;
    for domain in [y, x, prop] {
        ty = c.push(Pi(n, domain, ty, Explicit));
        body = c.push(Lambda(n, domain, body, Explicit));
    }
    c.define(name, &[], ty, body);
    let combine = c.push(Constant(name, &[]));
    let other = c.name("other");
    c.define(other, &[], ty, body);
    let other = c.push(Constant(other, &[]));
    let identity = c.push(Pi(n, x, y, Explicit));
    let goal = c.push(Pi(n, prop, identity, Explicit));
    let head = c.push(App(combine, goal));
    let proof = c.push(Lambda(n, x, x, Explicit));
    let leaf = c.push(Lambda(n, prop, proof, Explicit));
    let mut root = leaf;
    let mut nodes = Vec::new();
    for _ in 0..32 {
        let left = c.push(App(head, root));
        root = c.push(App(left, root));
        nodes.push(root);
    }
    let left = c.push(App(head, root));
    let bad = c.push(App(left, prop));
    c.run(|d| {
        let expected = d.eval(goal, 0, NONE).unwrap();
        let proof = d.eval(leaf, 0, NONE).unwrap();
        warm_signature(d, combine, &[expected, proof, proof]);
        // Two heads can share a program. A provisional type on the
        // second head still cannot authorize a direct check.
        let f = d.eval(other, 0, NONE).unwrap();
        let ty = d.known(f).unwrap();
        assert!(address(d.info(ty).whnf).is_some());
        let mut ids = [goal.slot(), leaf.slot(), leaf.slot()];
        assert_eq!(
            d.source_application(f, &mut ids, 0, expected).unwrap(),
            None
        );
        assert_eq!(d.info(f).ty(), NONE);

        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 100);
        assert!(matches!(d.source_term(root, 0, expected), Err(KErr::Abort)));
        d.k.restore_limit(saved);
        assert_eq!(d.k.depth, 0);
        assert!(!d.h.source.contains_key(&(root, 0, NONE)));

        // Exponential traversal would exhaust this allowance.
        d.k.limit_total(d.k.steps + 100 * nodes.len() as u64);
        let term = d.source_term(root, 0, expected).unwrap();
        d.check_term(term, expected).unwrap();
        d.k.restore_limit(saved);
        for e in nodes {
            assert_eq!(d.h.source[&(e, 0, NONE)], TYPED_BIT | expected);
        }
        // A cached type still requires conversion. An unused proof still
        // requires verification, even with the very same checked prefix.
        let other = d.eval(prop, 0, NONE).unwrap();
        let row = d.k.exprs.get(root, d.k.b).unwrap();
        assert_eq!(d.cached_premise(row, 0, expected).unwrap(), (true, NONE));
        assert_eq!(d.cached_premise(row, 0, other).unwrap(), (false, NONE));
        let reused = d.source_term(root, 0, other).unwrap();
        assert!(d.check_term(reused, other).is_err());
        // A conversion-only template result cannot authorize the original.
        let template = d.eval(bad, 0, 0).unwrap();
        d.known(template).unwrap();
        assert_eq!(d.info(template).ty(), NONE);
        assert_eq!(d.h.source[&(root, 0, NONE)], TYPED_BIT | expected);
        assert!(d.source_term(bad, 0, expected).is_err());
        assert!(!d.h.source.contains_key(&(bad, 0, NONE)));

        let value = d.eval(root, 0, NONE).unwrap();
        assert!(matches!(d.node(value), Node::App(..)));
        assert_eq!(d.h.source[&(root, 0, NONE)], value);
        assert_eq!(d.info(value).ty(), expected);
        assert_eq!(d.cached_premise(row, 0, other).unwrap(), (false, value));
    });
}

#[test]
fn direct_domains_capture_across_omitted_slots_and_require_the_right_context() {
    let mut c = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = c.push(Sort(LevelId::ZERO));
    let x = c.push(Bound(0));
    let y = c.push(Bound(1));
    let z = c.push(Bound(2));
    // apply : ∀ P : Prop, Prop → (P → P) → P → P
    let name = c.name("apply");
    let arrow = c.push(Pi(n, y, z, Explicit));
    let mut ty = c.push(Bound(3));
    let mut body = c.push(App(y, x));
    for domain in [z, arrow, prop, prop] {
        ty = c.push(Pi(n, domain, ty, Explicit));
        body = c.push(Lambda(n, domain, body, Explicit));
    }
    c.define(name, &[], ty, body);
    let head = c.push(Constant(name, &[]));
    let mut call = head;
    let id = c.push(Lambda(n, y, x, Explicit));
    for arg in [y, y, id, x] {
        call = c.push(App(call, arg));
    }
    let ident = c.push(Lambda(n, prop, x, Explicit));
    let expected = c.push(App(ident, y));
    c.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        let proof = d.fresh(p).unwrap();
        let env = d.push(0, p).unwrap();
        let env = d.push(env, proof).unwrap();
        let id = d.eval(id, env, NONE).unwrap();
        warm_signature(d, head, &[p, q, id, proof]);
        let other = d.eval(expected, env, NONE).unwrap();
        assert_ne!(other, p);
        let term = d.source_term(call, env, other).unwrap();
        assert!(matches!(term, Term::Verified(t) if t == p));
        d.check_term(term, other).unwrap();
        let wrong = d.push(0, q).unwrap();
        let wrong = d.push(wrong, proof).unwrap();
        assert!(d.source_term(call, wrong, q).is_err());
        // Even a malformed demand mask cannot turn a hole into an ID.
        assert!(d.operand(TYPED_BIT, Tail::Input(&[NONE])).is_err());
        assert!(d.operand(TYPED_BIT | 1, Tail::Input(&[p])).is_err());
    });
}

#[test]
fn only_verified_arguments_with_the_same_prefix_can_skip_domain_checks() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    // ∀ A B : Prop, A → B → A.  x and y each refer to the second
    // most recent argument. Neither term occurs in the result.
    let second = case.push(Bound(1));
    let result = case.push(Bound(3));
    let y = case.push(Pi(n, second, result, Explicit));
    let x = case.push(Pi(n, second, y, Explicit));
    let b = case.push(Pi(n, prop, x, Explicit));
    let sig = case.push(Pi(n, prop, b, Explicit));
    case.run(|d| {
        let ty = d.eval(sig, 0, 0).unwrap();
        let sort = d.eval(prop, 0, 0).unwrap();
        let f = d.fresh(ty).unwrap();
        let a = d.fresh(sort).unwrap();
        let b = d.fresh(sort).unwrap();
        let x = d.fresh(a).unwrap();
        let y = d.fresh(b).unwrap();
        let first = d.apps(f, &[a, b, x, y]).unwrap();
        let args = d.parts(first).1;
        assert_eq!(d.info(ty).whnf, NONE);
        assert_eq!(d.verify_and_probe(ty, args, NONE).unwrap(), Some(a));

        // Rechecking a changed B cannot depend on whether A is equal.
        let stale = d.apps(f, &[a, a, x, y]).unwrap();
        assert!(d.verify_and_probe(ty, d.parts(stale).1, NONE).is_err());
        // A failed call must not lend arguments to its own retry.
        assert!(d.verify_and_probe(ty, d.parts(stale).1, NONE).is_err());
        let stale = d.apps(f, &[b, b, x, y]).unwrap();
        assert!(d.verify_and_probe(ty, d.parts(stale).1, NONE).is_err());
        let stale = d.apps(f, &[a, b, x, x]).unwrap();
        assert!(d.verify_and_probe(ty, d.parts(stale).1, NONE).is_err());

        // Conversion can read a result without checking its premises.
        // Two heads with the same Pi still require verified arguments.
        let g = d.fresh(ty).unwrap();
        let bad = d.apps(g, &[a, b, x, x]).unwrap();
        assert_eq!(d.known(bad).unwrap(), a);
        assert_eq!(d.info(bad).ty(), NONE);
        assert!(d.infer(bad).is_err());
        assert!(d.infer(stale).is_err());
        assert!(d.infer(bad).is_err());
        let good = d.apps(g, &[a, b, x, y]).unwrap();
        assert_eq!(d.infer(good).unwrap(), a);

        // A nested invocation on a changed argument overwrites the same
        // span. The outer result must still use the original A.
        let inner = d.apps(f, &[b, a, y, x]).unwrap();
        let outer = d.apps(f, &[a, b, x, inner]).unwrap();
        assert_eq!(d.infer(outer).unwrap(), a);
        assert_eq!(d.info(inner).ty(), b);
        let shift = d.apps(f, &[a, a, x, x]).unwrap();
        assert_eq!(d.infer(shift).unwrap(), a);
        let flip = d.apps(f, &[b, b, y, y]).unwrap();
        assert_eq!(d.infer(flip).unwrap(), b);
    });
}

#[test]
fn every_reopened_body_starts_at_its_own_source_frontier() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let var = case.push(Bound(0));
    let body = case.push(App(var, prop));
    let lam = case.push(Lambda(NameId::ANONYMOUS, prop, body, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let fun = d.eval(lam, 0, NONE).unwrap();
        let Node::Lam(_, scope) = d.node(fun) else {
            panic!()
        };
        let call = d.body(scope, sort).unwrap();
        let saved = d.source_end;
        // The children are still in range. Neither a warm context
        // nor a visible head may stand in for this root check.
        d.source_end = body.slot() as usize;
        assert!(matches!(d.body(scope, sort), Err(KErr::Unsupported)));
        assert!(matches!(d.eval(body, 0, NONE), Err(KErr::Unsupported)));
        d.source_end += 1;
        assert_eq!(d.body(scope, sort).unwrap(), call);
        assert!(matches!(d.eval(lam, 0, NONE), Err(KErr::Unsupported)));
        d.source_end = saved;
        assert_eq!(d.eval(lam, 0, NONE).unwrap(), fun);
    });
}

#[test]
fn canonical_closure_checks_its_own_positions_even_under_a_fold_collision() {
    let mut case = Example::new();
    let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(|i| case.push(Bound(i)));
    let prop = case.push(Sort(LevelId::ZERO));
    let left = case.push(App(e, d));
    let right = case.push(App(c, b));
    let with_inner = case.push(App(c, a));
    let end = case.exprs.len();
    let scope = super::super::super::Scope {
        formation: None,
        parameters: &[],
        before: 0,
        mode: Mode::Safe,
        expression_end: end,
        level_end: case.levels.len(),
    };
    let stack = StackRange::default();
    let mut k = Kernel::new_in(
        &case.env,
        &case.names,
        &case.exprs,
        &mut case.levels,
        &mut case.budget,
        &scope,
        stack,
    );
    k.init().unwrap();
    let mut dag = Dag::new(&mut k);
    let sort = dag.eval(prop, 0, NONE).unwrap();

    let fold = |a: u32, b: u32| a.rotate_left(7).wrapping_mul(0x9e37_79b1) ^ b;
    assert_eq!(fold(1, 2), fold(2456, 119938));
    // Synthetic IDs are opaque words for the directory probe only.
    let mut env = 0;
    for x in [2, 1, 119938, 2456] {
        env = dag.push(env, x).unwrap();
    }
    let first = dag.binder(true, sort, left, env, NONE).unwrap();
    let second = dag.binder(true, sort, right, env, NONE).unwrap();
    assert_ne!(first, second);
    // A collision spills to the original key. Both keys remain usable.
    assert_eq!(dag.binder(true, sort, right, env, NONE).unwrap(), second);
    let same = dag.binder(true, sort, right, 2, NONE).unwrap();
    assert_eq!(same, first);
    assert_ne!(dag.binder(false, sort, right, 2, NONE).unwrap(), first);
    assert_ne!(dag.binder(true, sort, with_inner, 2, NONE).unwrap(), first);
    let bytes = dag.reserved + dag.scratch_bytes;
    drop(dag);
    k.b.release(bytes).unwrap();
    drop(k);
}

#[test]
fn canonical_closures_keep_the_inner_slot_and_the_winning_witness() {
    let mut case = Example::new();
    let n = NameId::ANONYMOUS;
    let u = case.name("u");
    let param = case
        .levels
        .append(LevelKind::Param(u), &case.names, &mut case.budget)
        .unwrap();
    let one = case
        .levels
        .append(
            LevelKind::Succ(LevelId::ZERO),
            &case.names,
            &mut case.budget,
        )
        .unwrap();
    let prop = case.push(Sort(LevelId::ZERO));
    let ty = case.push(Sort(one));
    let [x, y, z, w, v] = [0, 1, 2, 4, 9].map(|i| case.push(Bound(i)));
    let unary = case.push(Pi(n, ty, ty, Explicit));
    let inner = case.push(App(z, x));
    let outer = case.push(App(z, y));

    // F : (A : Type) → Prop → Type → A
    // Q.{u} := ∀ _ : Sort u, ∀ P : Prop, P
    let tail = case.push(Pi(n, ty, z, Explicit));
    let tail = case.push(Pi(n, prop, tail, Explicit));
    let family = case.push(Pi(n, ty, tail, Explicit));
    let sort_u = case.push(Sort(param));
    let bottom = case.push(Pi(n, prop, x, Explicit));
    let q = case.push(Pi(n, sort_u, bottom, Explicit));
    // Two spellings of the body F A Q.{u} x with unequal gaps.
    let pair = [case.push(App(w, z)), case.push(App(v, y))];
    let pair = pair.map(|f| case.push(App(f, q)));
    let [near, far] = pair.map(|f| case.push(App(f, x)));

    // A real signature program creates the far spelling in its result:
    // g (S : ∀ A : Type, (Type → A) → Prop) (F : family)
    //   (_ ... _ : Type) (A : Type) : S A (fun x : Type => F A Q.{u} x).
    let arrow = case.push(Pi(n, ty, y, Explicit));
    let tail = case.push(Pi(n, arrow, prop, Explicit));
    let sink_ty = case.push(Pi(n, ty, tail, Explicit));
    let lam = case.push(Lambda(n, ty, far, Explicit));
    let head = case.push(App(v, x));
    let mut signature = case.push(App(head, lam));
    for _ in 0..8 {
        signature = case.push(Pi(n, ty, signature, Explicit));
    }
    signature = case.push(Pi(n, family, signature, Explicit));
    signature = case.push(Pi(n, sink_ty, signature, Explicit));

    let end = case.exprs.len();
    let scope = super::super::super::Scope {
        formation: None,
        parameters: &[],
        before: 0,
        mode: Mode::Safe,
        expression_end: end,
        level_end: case.levels.len(),
    };
    let stack = StackRange::default();
    let mut k = Kernel::new_in(
        &case.env,
        &case.names,
        &case.exprs,
        &mut case.levels,
        &mut case.budget,
        &scope,
        stack,
    );
    k.init().unwrap();
    let mut d = Dag::new(&mut k);

    // In [f, Prop], the fold for [Prop, f] equals the fold for [f]
    // because Prop has ID zero. The binder cannot rename #0 into #1.
    let s = d.eval(prop, 0, NONE).unwrap();
    assert_eq!(s, 0);
    let t = d.eval(ty, 0, NONE).unwrap();
    let unary = d.eval(unary, 0, NONE).unwrap();
    let f = d.fresh(unary).unwrap();
    let arg = d.fresh(t).unwrap();
    let env = d.push(0, f).unwrap();
    let env = d.push(env, s).unwrap();
    let uses_x = d.binder(true, t, inner, env, NONE).unwrap();
    let uses_s = d.binder(true, t, outer, env, NONE).unwrap();
    assert_ne!(uses_x, uses_s);
    assert_eq!(d.inst(uses_x, arg).unwrap(), d.apps(f, &[arg]).unwrap());
    assert_eq!(d.inst(uses_s, arg).unwrap(), d.apps(f, &[s]).unwrap());

    let ft = d.eval(family, 0, 0).unwrap();
    let st = d.eval(sink_ty, 0, 0).unwrap();
    let f = d.fresh(ft).unwrap();
    let sink = d.fresh(st).unwrap();
    let [a, b] = [(); 2].map(|_| d.fresh(t).unwrap());
    let mut env = 0;
    for val in [f, b, a, b] {
        env = d.push(env, val).unwrap();
    }
    let mut previous = NONE;
    for level in [LevelId::ZERO, one] {
        let owner = super::super::super::InstanceOwner::Singleton(u);
        let li = d.k.intern_owned(owner, &[level]).unwrap();
        let sig = d.eval(signature, 0, li).unwrap();
        let g = d.fresh(sig).unwrap();
        // Let the ordinary closure win once, then reverse the order.
        let ordinary_first = level == LevelId::ZERO;
        if ordinary_first {
            d.binder(true, t, near, env, li).unwrap();
        }
        let mut first = NONE;
        for actual in [a, b] {
            let call = d
                .apps(g, &[sink, f, arg, arg, arg, arg, arg, arg, arg, actual])
                .unwrap();
            if actual == a {
                assert_eq!(d.info(sig).whnf, NONE);
            }
            let result = d.infer(call).unwrap();
            let at = address(d.info(sig).whnf).unwrap();
            let len = (u32::BITS - d.h.code[at].leading_zeros()) as usize;
            assert!(d.h.code[at + 1..at + 1 + len].contains(&BIND_LAMBDA));
            let (head, args) = d.parts(result);
            assert_eq!((head, args.len, d.arg(args, 0)), (sink, 2, actual));
            let closure = d.arg(args, 1);
            if actual == a {
                assert_eq!(d.binder(true, t, near, env, li).unwrap(), closure);
                let Node::Lam(_, winner) = d.node(closure) else {
                    panic!()
                };
                assert_eq!(winner.body, if ordinary_first { near } else { far });
                assert_eq!(winner.li, li);
                assert_ne!(closure, previous);
                previous = closure;
                first = closure;
            } else {
                assert_ne!(closure, first);
            }
            let instantiated = d.inst(closure, arg).unwrap();
            let proposition = d.eval(q, 0, li).unwrap();
            assert_eq!(
                instantiated,
                d.apps(f, &[actual, proposition, arg]).unwrap()
            );
            assert_eq!(d.infer(instantiated).unwrap(), actual);
        }
    }
    assert_eq!(d.k.depth, 0);
    let bytes = d.reserved + d.scratch_bytes;
    drop(d);
    k.b.release(bytes).unwrap();
    drop(k);
}

#[test]
fn final_probes_respect_outer_limits_and_other_equations() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let endo = case.push(Pi(NameId::ANONYMOUS, prop, prop, Explicit));
    let binary = case.push(Pi(NameId::ANONYMOUS, prop, endo, Explicit));
    case.run(|d| {
        let sort = d.eval(prop, 0, NONE).unwrap();
        let unary = d.eval(endo, 0, NONE).unwrap();
        let binary = d.eval(binary, 0, NONE).unwrap();
        let f = d.fresh(binary).unwrap();
        let g = d.fresh(unary).unwrap();
        let p = d.fresh(sort).unwrap();
        let q = d.fresh(sort).unwrap();
        // Looking through either chain costs more than a normal final
        // probe, but less than the work already spent on the declaration.
        let mut left = p;
        let mut right = q;
        for _ in 0..8 * ARGS_BUDGET + 1 {
            left = d.mk(Node::Ascribed(sort, left)).unwrap();
            right = d.mk(Node::Ascribed(sort, right)).unwrap();
        }
        let [x, y, u, v] = [p, q, left, right].map(|arg| d.apps(g, &[arg]).unwrap());
        let a = d.apps(f, &[x, y]).unwrap();
        let b = d.apps(f, &[u, v]).unwrap();
        let c = d.apps(f, &[x, x]).unwrap();
        d.k.steps_by(12 * ARGS_BUDGET).unwrap();
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 2 * ARGS_BUDGET);
        assert!(matches!(d.require_type_equal(a, b), Err(KErr::Abort)));
        assert!(!d.finishing);
        assert_eq!(d.k.depth, 0);
        d.k.restore_limit(saved);

        // The heads are rigid non-proofs. With no outer limit,
        // both arguments are required and complete in this attempt.
        // The comparison grants neither application a checked type.
        d.require_type_equal(a, b).unwrap();
        assert_eq!(d.info(b).ty(), NONE);
        assert!(matches!(d.require_type_equal(a, c), Err(KErr::Unsupported)));
        assert!(!d.finishing);
        assert_eq!(d.k.depth, 0);
    });
}

#[test]
fn a_typed_let_can_read_a_previous_binder_without_forcing_its_value() {
    let mut case = Example::new();
    let name = NameId::ANONYMOUS;
    let prop = case.push(Sort(LevelId::ZERO));
    let last = case.push(Bound(0));
    let previous = case.push(Bound(1));
    let skip = case.push(Let(name, prop, prop, previous, false));
    let take = case.push(Let(name, prop, last, last, false));
    case.run(|d| {
        let ty = d.eval(prop, 0, NONE).unwrap();
        let x = d.fresh(ty).unwrap();
        let env = d.push(0, x).unwrap();
        let before = d.h.envs.len();
        assert_eq!(d.eval(skip, env, 0).unwrap(), x);
        assert_eq!(d.eval(take, env, 0).unwrap(), x);
        assert_eq!(d.h.envs.len(), before);
        // The original ill-typed value still has to check against Prop.
        let raw = d.eval(skip, env, NONE).unwrap();
        assert!(matches!(
            d.infer(raw),
            Err(KErr::Rejected(Negative::RenovationConcreteMismatch))
        ));
    });
}

#[test]
fn a_suspended_application_needs_the_same_verified_prefix() {
    let mut case = Example::new();
    let prop = case.push(Sort(LevelId::ZERO));
    let mut ty = prop;
    for _ in 0..16 {
        ty = case.push(Pi(NameId::ANONYMOUS, prop, ty, Explicit));
    }
    case.run(|d| {
        let p = d.eval(prop, 0, NONE).unwrap();
        let root = d.eval(ty, 0, NONE).unwrap();
        let head = d.fresh(root).unwrap();
        let mut values = [p; 16];
        for v in &mut values {
            *v = d.fresh(p).unwrap();
        }
        let call = d.apps(head, &values).unwrap();
        let args = d.parts(call).1;
        let saved = d.k.limit;
        d.k.limit_total(d.k.steps + 7);
        assert!(matches!(
            d.apply::<true>(root, Call::Graph(args), NONE),
            Err(KErr::Abort)
        ));
        d.k.restore_limit(saved);
        assert!(matches!(
            d.frame(),
            Some(Frame::Apply {
                verify: true,
                next: 1..,
                ..
            })
        ));
        assert_eq!(d.info(call).ty(), NONE);
        assert_eq!(d.apply::<true>(root, Call::Graph(args), NONE).unwrap(), p);
        values[0] = p;
        let bad = d.apps(head, &values).unwrap();
        let args = d.parts(bad).1;
        assert!(d.apply::<true>(root, Call::Graph(args), NONE).is_err());
        // Even an exact argument span reached under a prior typing
        // assumption supplies no evidence about the omitted prefix.
        d.suspend(Frame::Apply {
            root,
            args,
            verify: false,
            next: 15,
            cursor: typing::Cursor::Pi(
                p,
                Scope {
                    body: prop,
                    li: NONE,
                    env: 0,
                },
            ),
        })
        .unwrap();
        assert!(d.apply::<true>(root, Call::Graph(args), NONE).is_err());
    });
}
