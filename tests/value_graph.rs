#![cfg(unix)]

use serde_json::Value;
use std::fs::{File, remove_file};
use std::io::{Seek, Write};
use std::path::Path;
use std::process::Command;

const META: &str = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}"#;

fn check(input: &str, valid: bool) {
    check_jobs(input, valid, 1);
}

fn check_jobs(input: &str, valid: bool, jobs: usize) -> (Value, Value) {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "kefir-graph-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let mut file = File::create_new(&path).unwrap();
    remove_file(path).unwrap();
    // Cross the regular-file worker threshold without changing the input records.
    let padding = " ".repeat((8usize << 20).div_ceil(input.lines().count() + 1));
    for line in std::iter::once(META).chain(input.lines()) {
        writeln!(file, "{line}{padding}").unwrap();
    }
    let mut run = |threads| {
        file.rewind().unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kefir"));
        #[cfg(feature = "cache-stats")]
        cmd.arg("--cache-stats");
        cmd.stdin(file.try_clone().unwrap())
            .env("IN", "/dev/stdin")
            .arg(format!("--proof-threads={threads}"))
            .output()
            .unwrap()
    };
    let result = run(2);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        result.status.code(),
        Some(if valid { 0 } else { 1 }),
        "{report}"
    );
    assert_eq!(report["outcome"], if valid { "accept" } else { "reject" });
    let worker = std::thread::available_parallelism().is_ok_and(|n| n.get() > 1);
    if !valid {
        assert_eq!(report["code"], "checking.failed");
        assert_eq!(report["declaration_kind"], "thm");
        assert_eq!(result.stdout, run(1).stdout);
    }
    // A failed batch restarts serially for diagnostics. The intermediate
    // reverse repair must never make a third attempt on the same graph.
    let mut stats = Value::Null;
    if cfg!(feature = "cache-stats") {
        stats = serde_json::from_slice(&result.stderr).unwrap();
        let attempts = &stats["caches"]["independent_attempt"];
        let runs = 1 + usize::from(worker && !valid);
        assert_eq!(
            attempts["hits"],
            runs * (jobs - usize::from(!valid)),
            "{attempts}"
        );
        assert_eq!(attempts["misses"], runs * usize::from(!valid), "{attempts}");
        if worker && jobs > 128 {
            assert!(
                stats["caches"]["proof_statement_donors"]["hits"]
                    .as_u64()
                    .unwrap()
                    > 0
            );
        }
    }
    (report, stats)
}

#[test]
fn substitution_preserves_the_capture_and_checks_the_discarded_argument() {
    // D : Type, R : D → Prop, prove : (x : D) → R x.
    // For x y : D the goal is R x. Check
    //   let z : D := x in prove ((fun _ : D => z) y)
    // Slot 6 refers to x, z or y depending on its enclosing binders.
    let input = r#"{"in":1,"str":{"pre":0,"str":"D"}}
{"in":2,"str":{"pre":0,"str":"R"}}
{"in":3,"str":{"pre":0,"str":"prove"}}
{"in":4,"str":{"pre":0,"str":"result"}}
{"il":1,"succ":0}
{"ie":0,"sort":1}
{"ie":1,"sort":0}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}
{"ie":2,"const":{"name":1,"us":[]}}
{"ie":3,"forallE":{"binderInfo":"default","name":0,"type":2,"body":1}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":3}}
{"ie":4,"const":{"name":2,"us":[]}}
{"ie":5,"bvar":0}
{"ie":6,"bvar":1}
{"ie":7,"app":{"fn":4,"arg":5}}
{"ie":8,"forallE":{"binderInfo":"default","name":0,"type":2,"body":7}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":8}}
{"ie":9,"const":{"name":3,"us":[]}}
{"ie":10,"app":{"fn":4,"arg":6}}
{"ie":11,"forallE":{"binderInfo":"default","name":0,"type":2,"body":10}}
{"ie":12,"forallE":{"binderInfo":"default","name":0,"type":2,"body":11}}
{"ie":13,"lam":{"binderInfo":"default","name":0,"type":2,"body":6}}
{"ie":14,"app":{"fn":13,"arg":DISCARDED}}
{"ie":15,"app":{"fn":9,"arg":14}}
{"ie":16,"letE":{"name":0,"nondep":false,"type":2,"value":CAPTURE,"body":15}}
{"ie":17,"lam":{"binderInfo":"default","name":0,"type":2,"body":16}}
{"ie":18,"lam":{"binderInfo":"default","name":0,"type":2,"body":17}}
{"thm":{"all":[4],"levelParams":[],"name":4,"type":12,"value":18}}"#;
    for (capture, discarded, valid) in [("6", "6", true), ("5", "6", false), ("6", "2", false)] {
        let case = input
            .replace("CAPTURE", capture)
            .replace("DISCARDED", discarded);
        check(&case, valid);
    }
}

#[cfg(feature = "cache-stats")]
#[test]
fn shared_pi_inference_scales_with_distinct_binders() {
    use std::fmt::Write;
    // P₀ = Prop, Pᵢ₊₁ = ∀ _ : Pᵢ, Pᵢ. The very same row is reached
    // through both the domain and the body. An identity function over
    // Pₙ forces the checker to form it before checking the bound variable.
    fn steps(depth: usize) -> u64 {
        let mut input = String::from("{\"ie\":0,\"sort\":0}\n");
        for i in 0..=depth {
            writeln!(
                input,
                r#"{{"ie":{},"forallE":{{"binderInfo":"default","name":0,"type":{i},"body":{i}}}}}"#,
                i + 1
            )
            .unwrap();
        }
        let statement = depth + 1;
        let var = depth + 2;
        let value = depth + 3;
        writeln!(
            input,
            r#"{{"ie":{var},"bvar":0}}
{{"ie":{value},"lam":{{"binderInfo":"default","name":0,"type":{depth},"body":{var}}}}}
{{"in":1,"str":{{"pre":0,"str":"copy"}}}}
{{"def":{{"all":[1],"hints":"abbrev","levelParams":[],"name":1,"safety":"safe","type":{statement},"value":{value}}}}}"#
        )
        .unwrap();
        let (_, stats) = check_jobs(&input, true, 1);
        stats["caches"]["independent_steps"]["hits"]
            .as_u64()
            .unwrap()
    }

    // Quadrupling the depth costs 4× for a single visit per row and
    // 16× for repeated scans of the tail. Split the two on a log scale.
    let small = steps(32);
    let large = steps(128);
    assert!(
        large <= 8 * small,
        "graph steps grew from {small} to {large}"
    );
}

#[test]
fn repeated_closed_let_checks_shared_proof() {
    use std::fmt::Write;
    let mut input = String::from(
        r#"{"in":1,"str":{"pre":0,"str":"P"}}
{"in":2,"str":{"pre":0,"str":"p"}}
{"in":3,"str":{"pre":0,"str":"result"}}
{"ie":0,"sort":0}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}
{"ie":1,"const":{"name":1,"us":[]}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":1}}
{"ie":2,"const":{"name":2,"us":[]}}
"#,
    );
    // Each let uses the very same closed proof as both value and body.
    let mut proof = 2;
    for _ in 0..26 {
        let next = proof + 1;
        writeln!(
            input,
            r#"{{"ie":{next},"letE":{{"name":0,"nondep":false,"type":1,"value":{proof},"body":{proof}}}}}"#
        )
        .unwrap();
        proof = next;
    }
    writeln!(
        input,
        r#"{{"thm":{{"all":[3],"levelParams":[],"name":3,"type":1,"value":{proof}}}}}"#
    )
    .unwrap();
    check(&input, true);
}

#[test]
fn shared_lambda_retains_exactly_its_result_dependencies() {
    // D : Type, R : Type → Prop, prove : (X : Type) → R X.
    // Both calls share f = fun X : Type => prove INDEX. The first proves
    // R D. The second applies f to the sort literal Prop. Its type is
    // R D if INDEX is D, and R Prop if INDEX is X.
    let input = r#"{"in":1,"str":{"pre":0,"str":"D"}}
{"in":2,"str":{"pre":0,"str":"R"}}
{"in":3,"str":{"pre":0,"str":"prove"}}
{"in":4,"str":{"pre":0,"str":"both"}}
{"in":5,"str":{"pre":0,"str":"result"}}
{"il":1,"succ":0}
{"ie":0,"sort":0}
{"ie":1,"sort":1}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":1}}
{"ie":2,"const":{"name":1,"us":[]}}
{"ie":3,"forallE":{"binderInfo":"default","name":0,"type":1,"body":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":3}}
{"ie":4,"const":{"name":2,"us":[]}}
{"ie":5,"bvar":0}
{"ie":6,"app":{"fn":4,"arg":5}}
{"ie":7,"forallE":{"binderInfo":"default","name":0,"type":1,"body":6}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":7}}
{"ie":8,"const":{"name":3,"us":[]}}
{"ie":9,"app":{"fn":4,"arg":2}}
{"ie":10,"app":{"fn":4,"arg":0}}
{"ie":11,"forallE":{"binderInfo":"default","name":0,"type":SECOND,"body":9}}
{"ie":12,"forallE":{"binderInfo":"default","name":0,"type":9,"body":11}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":4,"type":12}}
{"ie":13,"const":{"name":4,"us":[]}}
{"ie":14,"app":{"fn":8,"arg":INDEX}}
{"ie":15,"lam":{"binderInfo":"default","name":0,"type":1,"body":14}}
{"ie":16,"app":{"fn":15,"arg":2}}
{"ie":17,"app":{"fn":15,"arg":LITERAL}}
{"ie":18,"app":{"fn":13,"arg":16}}
{"ie":19,"app":{"fn":18,"arg":17}}
{"thm":{"all":[5],"levelParams":[],"name":5,"type":9,"value":19}}"#;
    let case = |index: &str, literal: &str, second: &str| {
        input
            .replace("INDEX", index)
            .replace("LITERAL", literal)
            .replace("SECOND", second)
    };
    // Both applications have the same closed result.
    check(&case("2", "0", "9"), true);
    // Type itself is too large for this binder even if f discards it.
    check(&case("2", "1", "9"), false);
    // A dependent result must specialize again at the second call.
    check(&case("5", "0", "10"), true);
    check(&case("5", "0", "9"), false);
}

#[test]
fn a_formation_donor_does_not_justify_a_different_let_value() {
    use serde_json::json;
    use std::fmt::Write;

    // X Y P : Prop, p : X, use : (z : Prop) → z → P, idX : X → X.
    // Only the let value changes. Both proofs refer to the same open
    // application of use, whose second argument always has type X.
    const WARMUP: usize = 128;
    for (rhs, valid) in [(1, true), (2, false)] {
        let mut input = String::from(
            r#"{"in":1,"str":{"pre":0,"str":"X"}}
{"in":2,"str":{"pre":0,"str":"Y"}}
{"in":3,"str":{"pre":0,"str":"P"}}
{"in":4,"str":{"pre":0,"str":"p"}}
{"in":5,"str":{"pre":0,"str":"use"}}
{"in":6,"str":{"pre":0,"str":"idX"}}
{"ie":0,"sort":0}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":0}}
{"ie":1,"const":{"name":1,"us":[]}}
{"ie":2,"const":{"name":2,"us":[]}}
{"ie":3,"const":{"name":3,"us":[]}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":4,"type":1}}
{"ie":4,"const":{"name":4,"us":[]}}
{"ie":5,"bvar":0}
{"ie":6,"forallE":{"binderInfo":"default","name":0,"type":5,"body":3}}
{"ie":7,"forallE":{"binderInfo":"default","name":0,"type":0,"body":6}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":5,"type":7}}
{"ie":8,"const":{"name":5,"us":[]}}
{"ie":9,"app":{"fn":8,"arg":5}}
{"ie":10,"forallE":{"binderInfo":"default","name":0,"type":1,"body":1}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":6,"type":10}}
{"ie":11,"const":{"name":6,"us":[]}}
"#,
        );
        let mut emit = |row: Value| writeln!(input, "{row}").unwrap();
        // Distinct proof roots activate the statement table before the
        // first theorem of type P. The entire batch runs on one worker.
        let mut next = 12;
        let mut previous = 4;
        for name in 7..7 + WARMUP {
            emit(json!({"in":name,"str":{"pre":0,"str":format!("t{name}")}}));
            emit(
                json!({"thm":{"all":[name],"levelParams":[],"name":name,"type":1,"value":previous}}),
            );
            emit(json!({"ie":next,"const":{"name":name,"us":[]}}));
            previous = next;
            next += 1;
        }

        // Stress sharing of a deep application under different let bindings.
        let mut proof = 4;
        for _ in 0..520 {
            emit(json!({"ie":next,"app":{"fn":11,"arg":proof}}));
            proof = next;
            next += 1;
        }
        let open = next;
        emit(json!({"ie":open,"app":{"fn":9,"arg":proof}}));
        for (i, value) in [1, rhs].into_iter().enumerate() {
            let name = 7 + WARMUP + i;
            next += 1;
            emit(json!({"in":name,"str":{"pre":0,"str":format!("result{i}")}}));
            emit(
                json!({"ie":next,"letE":{"name":0,"nondep":false,"type":0,"value":value,"body":open}}),
            );
            emit(json!({"thm":{"all":[name],"levelParams":[],"name":name,"type":3,"value":next}}));
        }
        check_jobs(&input, valid, WARMUP + 2);
    }
}

#[test]
fn application_preserves_argument_order_across_the_inline_limit() {
    use serde_json::json;
    use std::fmt::Write;

    // R : Prop → Prop and prove : ∀ A : Prop, R A. Apply a projection
    // to X Y ... Y. Only the outermost variable selects X. Check the
    // result through both a dependent Pi and a beta reduction.
    let prelude = r#"{"in":1,"str":{"pre":0,"str":"X"}}
{"in":2,"str":{"pre":0,"str":"Y"}}
{"in":3,"str":{"pre":0,"str":"R"}}
{"in":4,"str":{"pre":0,"str":"prove"}}
{"in":5,"str":{"pre":0,"str":"pick"}}
{"in":6,"str":{"pre":0,"str":"result"}}
{"ie":0,"sort":0}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":0}}
{"ie":1,"const":{"name":1,"us":[]}}
{"ie":2,"const":{"name":2,"us":[]}}
{"ie":3,"forallE":{"binderInfo":"default","name":0,"type":0,"body":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":3}}
{"ie":4,"const":{"name":3,"us":[]}}
{"ie":5,"bvar":0}
{"ie":6,"app":{"fn":4,"arg":5}}
{"ie":7,"forallE":{"binderInfo":"default","name":0,"type":0,"body":6}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":4,"type":7}}
{"ie":8,"const":{"name":4,"us":[]}}
{"ie":9,"app":{"fn":4,"arg":1}}
"#;
    for (arity, beta) in [(8, true), (9, false)] {
        for (position, valid) in [(arity - 1, true), (0, false)] {
            let mut input = prelude.to_owned();
            let mut emit = |row: Value| writeln!(input, "{row}").unwrap();
            let mut n = 10;
            emit(json!({"ie":n,"bvar":position}));
            let binder = if beta {
                "lam"
            } else {
                n += 1;
                emit(json!({"ie":n,"app":{"fn":4,"arg":n-1}}));
                "forallE"
            };
            for _ in 0..arity {
                n += 1;
                emit(
                    json!({"ie":n,(binder):{"name":0,"binderInfo":"default","type":0,"body":n-1}}),
                );
            }
            if !beta {
                emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":5,"type":n}}));
                n += 1;
                emit(json!({"ie":n,"const":{"name":5,"us":[]}}));
            }
            for i in 0..arity {
                n += 1;
                emit(json!({"ie":n,"app":{"fn":n-1,"arg":if i==0 {1} else {2}}}));
            }
            if beta {
                n += 1;
                emit(json!({"ie":n,"app":{"fn":8,"arg":n-1}}));
            }
            emit(json!({"thm":{"all":[6],"levelParams":[],"name":6,"type":9,"value":n}}));
            check(&input, valid);
        }
    }
}

#[test]
fn unfolding_a_short_definition_keeps_the_remaining_arguments() {
    // A : D → D → Prop := fun _ => R. With known : R a, only the
    // second argument of A b _ determines whether known fits. The
    // discarded argument must still be checked against D.
    let input = r#"{"il":1,"succ":0}
{"ie":0,"sort":0}
{"ie":1,"sort":1}
{"in":1,"str":{"pre":0,"str":"D"}}
{"in":2,"str":{"pre":0,"str":"a"}}
{"in":3,"str":{"pre":0,"str":"b"}}
{"in":4,"str":{"pre":0,"str":"R"}}
{"in":5,"str":{"pre":0,"str":"A"}}
{"in":6,"str":{"pre":0,"str":"known"}}
{"in":7,"str":{"pre":0,"str":"result"}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":1}}
{"ie":2,"const":{"name":1,"us":[]}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":2}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":2}}
{"ie":3,"forallE":{"binderInfo":"default","body":0,"name":0,"type":2}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":4,"type":3}}
{"ie":4,"forallE":{"binderInfo":"default","body":3,"name":0,"type":2}}
{"ie":5,"const":{"name":4,"us":[]}}
{"ie":6,"lam":{"binderInfo":"default","body":5,"name":0,"type":2}}
{"def":{"all":[5],"hints":"abbrev","levelParams":[],"name":5,"safety":"safe","type":4,"value":6}}
{"ie":7,"const":{"name":2,"us":[]}}
{"ie":8,"app":{"arg":7,"fn":5}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":6,"type":8}}
{"ie":9,"const":{"name":5,"us":[]}}
{"ie":10,"const":{"name":3,"us":[]}}
{"ie":11,"app":{"arg":FIRST,"fn":9}}
{"ie":12,"app":{"arg":LAST,"fn":11}}
{"ie":13,"const":{"name":6,"us":[]}}
{"thm":{"all":[7],"levelParams":[],"name":7,"type":12,"value":13}}"#;
    for (first, last, valid) in [("10", "7", true), ("10", "10", false), ("0", "7", false)] {
        check_jobs(
            &input.replace("FIRST", first).replace("LAST", last),
            valid,
            2,
        );
    }
}

#[test]
fn a_formed_statement_still_requires_every_argument_of_the_new_proof() {
    use serde_json::json;
    use std::fmt::Write;

    fn fixture(case: &str, valid: bool) -> String {
        let mut data = String::new();
        let mut emit = |row: Value| writeln!(data, "{row}").unwrap();
        for n in 1..=133 {
            emit(json!({"in":n,"str":{"pre":0,"str":format!("c{n}")}}));
        }
        emit(json!({"ie":0,"sort":0}));
        for n in 1..=2 {
            emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":n,"type":n-1}}));
            emit(json!({"ie":n,"const":{"name":n,"us":[]}}));
        }
        // P : Prop and p : P. Submit 128 distinct proofs to activate
        // statement sharing while all jobs still use one worker graph.
        let (prop, goal, proof) = (0, 1, 2);
        for n in 3..=130 {
            emit(json!({"thm":{"all":[n],"levelParams":[],"name":n,"type":goal,"value":n-1}}));
            emit(json!({"ie":n,"const":{"name":n,"us":[]}}));
        }
        let mut next = 131;
        let mut term = |mut row: Value| {
            let id = next;
            next += 1;
            row["ie"] = json!(id);
            emit(row);
            id
        };
        let binder = |tag: &str, ty, body| json!({tag:{"name":1,"type":ty,"body":body,"binderInfo":"default"}});
        let app = |f, x| json!({"app":{"fn":f,"arg":x}});
        let [x0, x1, x2, x3] = [0, 1, 2, 3].map(|i| term(json!({"bvar":i})));

        // K (A : Prop) (_ : A) : P := p.
        let inner = term(binder("forallE", x0, goal));
        let signature = term(binder("forallE", prop, inner));
        let inner = term(binder("lam", x0, proof));
        let constant = term(binder("lam", prop, inner));
        let k = term(json!({"const":{"name":131,"us":[]}}));

        // Inside (A B : Prop) (a : A) (b : B), the donor returns K A a.
        // Each negative control substitutes b for a, or binds b at A.
        let (b, a, ty_b, ty_a) = (x0, x1, x2, x3);
        let ka = term(app(k, ty_a));
        let known = term(app(ka, a));
        let arg = if valid { a } else { b };
        let body = match case {
            "dependent" => {
                let head = if valid { term(app(k, ty_b)) } else { ka };
                term(app(head, b))
            }
            "beta" => {
                let discard = term(binder("lam", ty_a, proof));
                term(app(discard, arg))
            }
            "zeta" => {
                term(json!({"letE":{"name":1,"type":ty_a,"value":arg,"body":proof,"nondep":false}}))
            }
            "domain" => proof,
            _ => unreachable!(),
        };
        let mut close = |tag, body, last| {
            [last, x1, prop, prop]
                .into_iter()
                .fold(body, |tail, ty| term(binder(tag, ty, tail)))
        };
        let statement = close("forallE", goal, x1);
        let donor = close("lam", known, x1);
        let last = if case == "domain" && !valid { x2 } else { x1 };
        let value = close("lam", body, last);
        emit(
            json!({"def":{"all":[131],"levelParams":[],"name":131,"type":signature,"value":constant,"hints":"abbrev","safety":"safe"}}),
        );
        for (n, rhs) in [(132, donor), (133, value)] {
            emit(json!({"thm":{"all":[n],"levelParams":[],"name":n,"type":statement,"value":rhs}}));
        }
        data
    }

    for case in ["dependent", "beta", "zeta", "domain"] {
        for valid in [true, false] {
            let (report, _) = check_jobs(&fixture(case, valid), valid, 131);
            if !valid {
                assert_eq!(report["location"]["declaration"], "133", "{case}");
            }
        }
    }
}

#[test]
fn wide_universe_substitution_preserves_order_and_repeated_successors() {
    use serde_json::json;
    use std::fmt::Write;

    // P.{u₁, …, u₁₇} : Prop and f.{u₁, …, u₁₇} : P.{u₁₇+1, u₁₆, …, u₁}.
    // Seventeen arguments cross both the inline instance buffer and
    // the direct parameter lookup limit.
    let mut input = String::new();
    let mut emit = |row: Value| writeln!(input, "{row}").unwrap();
    let params: Vec<_> = (1..=17).collect();
    for i in &params {
        emit(json!({"in":i, "str":{"pre":0,"str":format!("u{i}")}}));
        emit(json!({"il":i, "param":i}));
    }
    for (id, name) in [(18, "P"), (19, "f"), (20, "result")] {
        emit(json!({"in":id, "str":{"pre":0,"str":name}}));
    }
    // Distinct slots 18 and 19 denote the same universe.
    for i in [18, 19] {
        emit(json!({"il":i,"succ":0}));
    }
    emit(json!({"il":20,"succ":17}));
    emit(json!({"ie":0,"sort":0}));
    emit(json!({"axiom":{"name":18, "type":0, "levelParams":params, "isUnsafe":false}}));
    let mut reversed: Vec<_> = (1..=17).rev().collect();
    reversed[0] = 20;
    emit(json!({"ie":1,"const":{"name":18,"us":reversed}}));
    emit(json!({"axiom":{"name":19, "type":1, "levelParams":params, "isUnsafe":false}}));
    let mut expected = [0; 17];
    expected[..2].fill(18);
    emit(json!({"ie":2,"const":{"name":18,"us":expected}}));
    for (level, valid) in [(19, true), (0, false)] {
        let mut actual = [0; 17];
        actual[15] = level;
        let term = json!({"ie":3,"const":{"name":19,"us":actual}});
        let claim = json!({"thm":{"name":20,"type":2,"value":3,"all":[20],"levelParams":[]}});
        check(&format!("{input}{term}\n{claim}\n"), valid);
    }
}
