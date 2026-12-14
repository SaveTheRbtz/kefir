#![cfg(all(unix, feature = "closure-machine-stats"))]

use serde_json::Value;
use std::fs::{File, remove_file};
use std::io::{Seek, Write};
use std::path::Path;
use std::process::Command;

const META: &str = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}"#;

fn check(input: &str, valid: bool) {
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
    if std::thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
        // A serial restart could otherwise hide a missing dispatch or a
        // machine that gives up on every valid theorem.
        let stats = String::from_utf8(result.stderr).unwrap();
        let completed = if valid { "completed=1" } else { "completed=0" };
        assert_eq!(stats.lines().count(), 1, "{stats}");
        assert_eq!(
            stats.split_whitespace().take(3).collect::<Vec<_>>(),
            ["MACHINE", "attempts=1", completed]
        );
    }
    if !valid {
        assert_eq!(report["code"], "checking.failed");
        assert_eq!(report["declaration_kind"], "thm");
        assert_eq!(result.stdout, run(1).stdout);
    }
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
