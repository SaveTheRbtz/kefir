use kefir::{Outcome, Run};
use std::io::Cursor;

// 3 and 4 are distinct input names for the same constant F.
const PREFIX: &str = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"P"}}
{"in":2,"str":{"pre":0,"str":"p"}}
{"in":3,"str":{"pre":0,"str":"F"}}
{"in":4,"str":{"pre":0,"str":"F"}}
{"in":5,"str":{"pre":0,"str":"G"}}
{"ie":0,"sort":0}
{"ie":1,"const":{"name":1,"us":[]}}
{"ie":2,"const":{"name":2,"us":[]}}
{"ie":3,"const":{"name":3,"us":[]}}
{"ie":4,"const":{"name":4,"us":[]}}
{"ie":5,"const":{"name":5,"us":[]}}
{"ie":6,"const":{"name":3,"us":[0]}}
{"ie":7,"bvar":0}
"#;

fn check(source: &str, expected: Outcome) {
    let input = format!("{PREFIX}{source}\n");
    let mut report = Vec::new();
    let outcome = Run::new(false).check(&mut Cursor::new(input), &mut report);
    assert_eq!(
        outcome,
        expected,
        "{source}\n{}",
        String::from_utf8_lossy(&report)
    );
}

#[test]
fn only_the_body_sees_the_unsafe_candidate() {
    let definition = r#"{"def":{"all":[3],"hints":"abbrev","levelParams":[],"name":3,"safety":"unsafe","type":0,"value":4}}"#;
    check(definition, Outcome::Accept);
    check(
        &definition.replace("\"type\":0", "\"type\":4"),
        Outcome::Reject,
    );
    // Wrong type, later constant, wrong universe arity, and open term.
    for value in [0, 5, 6, 7] {
        check(
            &definition.replace("\"value\":4", &format!("\"value\":{value}")),
            Outcome::Reject,
        );
    }
}

#[test]
fn unsafe_axioms_are_visible_only_in_unsafe_checks() {
    let source = r#"{"axiom":{"isUnsafe":true,"levelParams":[],"name":1,"type":0}}
{"axiom":{"isUnsafe":true,"levelParams":[],"name":2,"type":1}}
{"def":{"all":[3],"hints":"abbrev","levelParams":[],"name":3,"safety":"unsafe","type":1,"value":2}}"#;
    check(source, Outcome::Accept);
    check(
        &source.replace(
            "true,\"levelParams\":[],\"name\":2",
            "false,\"levelParams\":[],\"name\":2",
        ),
        Outcome::Reject,
    );
    // The same body, already checked in unsafe mode, cannot pass in safe mode.
    let safe = r#"{"def":{"all":[5],"hints":"abbrev","levelParams":[],"name":5,"safety":"safe","type":1,"value":2}}"#;
    let prefix = source.replacen("true", "false", 1);
    check(&prefix, Outcome::Accept);
    check(&format!("{prefix}\n{safe}"), Outcome::Reject);
    check(
        &format!("{prefix}\n{}", safe.replace("\"value\":2", "\"value\":4")),
        Outcome::Reject,
    );
}

#[test]
fn staged_self_reference_can_unfold_the_full_body() {
    // F : Prop := (fun (_ : F) => P) p. Checking p : P against F
    // requires unfolding the candidate. Its name and type alone do not suffice.
    let source = r#"{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":1}}
{"ie":8,"lam":{"binderInfo":"default","name":0,"type":4,"body":1}}
{"ie":9,"app":{"fn":8,"arg":2}}
{"def":{"all":[3],"hints":"abbrev","levelParams":[],"name":3,"safety":"unsafe","type":0,"value":9}}"#;
    check(source, Outcome::Accept);
    check(&source.replace("\"arg\":2", "\"arg\":1"), Outcome::Reject);
}
