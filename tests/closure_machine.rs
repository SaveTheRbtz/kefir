#![cfg(all(unix, feature = "closure-machine-stats"))]

use serde_json::Value;
use std::fs::{File, remove_file};
use std::io::{Seek, Write};
use std::path::Path;
use std::process::Command;

const META: &str = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}"#;

fn check(input: &str, valid: bool) -> String {
    check_jobs(input, valid, 1)
}

fn check_jobs(input: &str, valid: bool, jobs: usize) -> String {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "kefir-closure-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let mut file = File::create_new(&path).unwrap();
    remove_file(path).unwrap();
    // Cross the regular-file worker threshold without adding a second proof.
    let padding = " ".repeat((8usize << 20).div_ceil(input.lines().count() + 1));
    for line in std::iter::once(META).chain(input.lines()) {
        writeln!(file, "{line}{padding}").unwrap();
    }
    let mut run = |threads| {
        file.rewind().unwrap();
        Command::new(env!("CARGO_BIN_EXE_kefir"))
            .stdin(file.try_clone().unwrap())
            .env("IN", "/dev/stdin")
            .env("KEFIR_MACHINE_STATS", "1")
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
    let stats = String::from_utf8(result.stderr).unwrap();
    if std::thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
        // A serial restart could otherwise hide a missing dispatch or a
        // machine that gives up on every valid theorem.
        let completed = format!("completed={}", jobs - usize::from(!valid));
        let attempts = format!("attempts={jobs}");
        assert_eq!(stats.lines().count(), 1, "{stats}");
        assert_eq!(
            stats.split_whitespace().take(3).collect::<Vec<_>>(),
            ["MACHINE", &attempts, &completed]
        );
    }
    if !valid {
        assert_eq!(report["code"], "checking.failed");
        assert_eq!(report["declaration_kind"], "thm");
        assert_eq!(result.stdout, run(1).stdout);
    }
    stats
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

#[test]
fn repeated_closed_let_finishes_in_the_machine() {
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
    // A closed result needs no re-inference on either application.
    let stats = check(&case("2", "0", "9"), true);
    if !stats.is_empty() {
        assert!(
            stats.split_whitespace().any(|s| s == "infer_fallback=0"),
            "{stats}"
        );
    }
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

        // Each nested idX application visits both the application and
        // its head. This puts the enclosing open check above OPEN_MIN_WORK.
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
        let stats = check_jobs(&input, valid, WARMUP + 2);
        if !stats.is_empty() {
            // No lambda or previously confirmed closed application can
            // trigger infer-only here. Only a matching open check can.
            let reused = stats
                .split_whitespace()
                .find_map(|s| s.strip_prefix("infer_fallback="))
                .unwrap()
                != "0";
            assert_eq!(reused, valid, "{stats}");
        }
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
        let stats = check_jobs(
            &input.replace("FIRST", first).replace("LAST", last),
            valid,
            2,
        );
        if valid && !stats.is_empty() {
            for key in ["type_heads=", "single_delta=", "definitions="] {
                let count = stats
                    .split_whitespace()
                    .find_map(|s| s.strip_prefix(key))
                    .unwrap();
                assert_ne!(count, "0", "{stats}");
            }
        }
    }
}
