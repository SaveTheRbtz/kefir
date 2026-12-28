use kefir::{Outcome, Run};
use std::io::Cursor;

// With D : Type, F : D → Type, elem : (x : D) → F x and P : Prop,
// combine : (x : D) → F x → P distinguishes two locals of the same type.
const INPUT: &str = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"D"}}
{"in":2,"str":{"pre":0,"str":"F"}}
{"in":3,"str":{"pre":0,"str":"elem"}}
{"in":4,"str":{"pre":0,"str":"combine"}}
{"in":5,"str":{"pre":0,"str":"P"}}
{"in":6,"str":{"pre":0,"str":"result"}}
{"il":1,"succ":0}
{"ie":0,"sort":1}
{"ie":1,"sort":0}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":5,"type":1}}
{"ie":2,"const":{"name":1,"us":[]}}
{"ie":3,"const":{"name":5,"us":[]}}
{"ie":4,"bvar":0}
{"ie":5,"bvar":1}
{"ie":6,"forallE":{"binderInfo":"default","name":0,"type":2,"body":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":6}}
{"ie":7,"const":{"name":2,"us":[]}}
{"ie":8,"app":{"fn":7,"arg":4}}
{"ie":9,"forallE":{"binderInfo":"default","name":0,"type":2,"body":8}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":9}}
{"ie":10,"const":{"name":3,"us":[]}}
{"ie":11,"forallE":{"binderInfo":"default","name":0,"type":8,"body":3}}
{"ie":12,"forallE":{"binderInfo":"default","name":0,"type":2,"body":11}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":4,"type":12}}
{"ie":13,"const":{"name":4,"us":[]}}
{"ie":14,"app":{"fn":13,"arg":5}}
{"ie":15,"app":{"fn":10,"arg":INDEX}}
{"ie":16,"app":{"fn":14,"arg":15}}
{"ie":17,"lam":{"binderInfo":"default","name":0,"type":2,"body":16}}
{"ie":18,"lam":{"binderInfo":"default","name":0,"type":2,"body":17}}
{"ie":19,"forallE":{"binderInfo":"default","name":0,"type":2,"body":3}}
{"ie":20,"forallE":{"binderInfo":"default","name":0,"type":2,"body":19}}
{"thm":{"all":[6],"levelParams":[],"name":6,"type":20,"value":18}}
"#;

#[test]
fn dependent_argument_uses_the_checked_bound_variable() {
    for (index, expected) in [("5", Outcome::Accept), ("4", Outcome::Reject)] {
        let input = INPUT.replace("INDEX", index);
        let mut report = Vec::new();
        let result = Run::new(false).check(&mut Cursor::new(input), &mut report);
        assert_eq!(result, expected, "{}", String::from_utf8_lossy(&report));
    }
}

#[test]
fn equation_theorems_check_shared_bodies_under_their_own_domains() {
    // result (x y : D) : P := combine x (elem x). Reuse the very same
    // open application under x : Type instead. The theorem's name and
    // the definition's checked proof cannot make x an element of D.
    let (declarations, _) = INPUT.split_once(r#"{"thm":"#).unwrap();
    let prefix = declarations.replace("INDEX", "5");
    let equation = r#"{"def":{"all":[6],"hints":"abbrev","levelParams":[],"name":6,"safety":"safe","type":20,"value":18}}
{"in":7,"str":{"pre":6,"str":"SUFFIX"}}
{"ie":21,"lam":{"binderInfo":"default","name":0,"type":DOMAIN,"body":17}}
{"ie":22,"forallE":{"binderInfo":"default","name":0,"type":DOMAIN,"body":19}}
{"thm":{"all":[7],"levelParams":[],"name":7,"type":22,"value":21}}
"#;
    for suffix in ["eq_1", "other"] {
        for (domain, expected) in [("2", Outcome::Accept), ("0", Outcome::Reject)] {
            let input =
                prefix.clone() + &equation.replace("SUFFIX", suffix).replace("DOMAIN", domain);
            let mut report = Vec::new();
            let outcome = Run::new(false).check(&mut Cursor::new(input), &mut report);
            assert_eq!(outcome, expected, "{}", String::from_utf8_lossy(&report));
        }
    }
}

#[test]
fn matching_indices_still_require_both_arguments_to_be_well_typed() {
    // Under x y : D, use (fun _ : D => x) y as either index of
    // combine x (elem x). Replacing y with D itself leaves the same
    // beta result but makes the original index ill-typed.
    let prefix = INPUT.split_once(r#"{"ie":14,"app""#).unwrap().0;
    let suffix = r#"{"ie":14,"bvar":2}
{"ie":15,"lam":{"binderInfo":"default","name":0,"type":2,"body":14}}
{"ie":16,"app":{"fn":15,"arg":DISCARDED}}
{"ie":17,"app":{"fn":13,"arg":FIRST}}
{"ie":18,"app":{"fn":10,"arg":SECOND}}
{"ie":19,"app":{"fn":17,"arg":18}}
{"ie":20,"lam":{"binderInfo":"default","name":0,"type":2,"body":19}}
{"ie":21,"lam":{"binderInfo":"default","name":0,"type":2,"body":20}}
{"ie":22,"forallE":{"binderInfo":"default","name":0,"type":2,"body":3}}
{"ie":23,"forallE":{"binderInfo":"default","name":0,"type":2,"body":22}}
{"thm":{"all":[6],"levelParams":[],"name":6,"type":23,"value":21}}
"#;
    for (first, second) in [("16", "5"), ("5", "16"), ("16", "16")] {
        let proof = suffix.replace("FIRST", first).replace("SECOND", second);
        for (operand, expected) in [("4", Outcome::Accept), ("2", Outcome::Reject)] {
            let input = format!("{prefix}{}", proof.replace("DISCARDED", operand));
            let mut report = Vec::new();
            let result = Run::new(false).check(&mut Cursor::new(input), &mut report);
            assert_eq!(
                result,
                expected,
                "indices ({first}, {second}), operand {operand}: {}",
                String::from_utf8_lossy(&report)
            );
        }
    }
}

#[test]
fn a_suspended_type_can_be_forced_and_then_used_again() {
    // For x : D, let T := (fun A : Type => A) D. Both y and z use
    // that same application as their type. Checking y := x forces
    // the suspension, then z := y must follow its indirection.
    // Replacing D in the application with a distinct type E fails at y.
    let prefix = INPUT.split_once(r#"{"ie":14,"app""#).unwrap().0;
    let suffix = r#"{"in":7,"str":{"pre":0,"str":"E"}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":7,"type":0}}
{"ie":14,"const":{"name":7,"us":[]}}
{"ie":15,"lam":{"binderInfo":"default","name":0,"type":0,"body":4}}
{"ie":16,"app":{"fn":15,"arg":CHOICE}}
{"ie":17,"app":{"fn":13,"arg":4}}
{"ie":18,"app":{"fn":10,"arg":4}}
{"ie":19,"app":{"fn":17,"arg":18}}
{"ie":20,"letE":{"body":19,"name":0,"nondep":false,"type":16,"value":4}}
{"ie":21,"letE":{"body":20,"name":0,"nondep":false,"type":16,"value":5}}
{"ie":22,"letE":{"body":21,"name":0,"nondep":false,"type":0,"value":16}}
{"ie":23,"lam":{"binderInfo":"default","name":0,"type":2,"body":22}}
{"ie":24,"forallE":{"binderInfo":"default","name":0,"type":2,"body":3}}
{"thm":{"all":[6],"levelParams":[],"name":6,"type":24,"value":23}}
"#;
    for (choice, expected) in [("2", Outcome::Accept), ("14", Outcome::Reject)] {
        let input = format!("{prefix}{}", suffix.replace("CHOICE", choice));
        let mut report = Vec::new();
        let result = Run::new(false).check(&mut Cursor::new(input), &mut report);
        assert_eq!(result, expected, "{}", String::from_utf8_lossy(&report));
    }
}

#[test]
fn weakening_preserves_distinct_dependent_arguments_at_the_rank_cutoff() {
    use std::fmt::Write;
    for outer in [3, 7, 8, 31, 32, 127, 128, 129] {
        for (swapped, expected) in [(false, Outcome::Accept), (true, Outcome::Reject)] {
            // First check the original proof, then reuse its source under
            // additional binders. The second proof still distinguishes x and y.
            let mut input = INPUT.replace("INDEX", "5");
            input.push_str(r#"{"in":7,"str":{"pre":0,"str":"weakened"}}"#);
            input.push('\n');
            let mut next = 21;
            let mut append = |tag: &str, data: serde_json::Value| {
                let id = next;
                next += 1;
                writeln!(input, "{}", serde_json::json!({"ie": id, (tag): data})).unwrap();
                id
            };
            let binder = |domain, body| serde_json::json!({"binderInfo":"default", "name":0, "type":domain, "body":body});
            let mut value = 18;
            let mut ty = 20;
            if swapped {
                let wrong = append("app", serde_json::json!({"fn":10, "arg":4}));
                let body = append("app", serde_json::json!({"fn":14, "arg":wrong}));
                let inner = append("lam", binder(2, body));
                value = append("lam", binder(2, inner));
            }
            for i in 0..outer {
                let domain = if i % 2 == 0 { 2 } else { 3 };
                value = append("lam", binder(domain, value));
                ty = append("forallE", binder(domain, ty));
            }
            writeln!(
                input,
                "{}",
                serde_json::json!({"thm": {
                    "all":[7], "levelParams":[], "name":7, "type":ty, "value":value
                }})
            )
            .unwrap();
            let mut report = Vec::new();
            let result = Run::new(false).check(&mut Cursor::new(input), &mut report);
            assert_eq!(
                result,
                expected,
                "outer={outer}, {swapped}: {}",
                String::from_utf8_lossy(&report)
            );
        }
    }
}

#[test]
fn bound_reads_distinguish_the_oldest_binder_from_its_neighbors() {
    use std::fmt::Write;

    // Give only the outermost argument type D. The inner arguments all
    // have type P. Going one step further overshoots the root.
    // Distances 4 and 8 start new groups and 1..=9 covers all tails.
    let prefix = INPUT.split_once(r#"{"ie":17,"lam""#).unwrap().0;
    for distance in 1..=9 {
        for offset in [distance - 1, distance, distance + 1] {
            let mut input = prefix
                .replace("INDEX", "5")
                .replace(r#""bvar":1"#, &format!(r#""bvar":{offset}"#));
            let (mut value, mut ty) = (16, 3);
            for i in 0..=distance {
                let domain = if i == distance { 2 } else { 3 };
                let id = 17 + i * 2;
                for (tag, ie, body) in [("lam", id, value), ("forallE", id + 1, ty)] {
                    writeln!(
                        input,
                        "{}",
                        serde_json::json!({"ie": ie, (tag): {
                            "binderInfo":"default", "name":0, "type":domain, "body":body
                        }})
                    )
                    .unwrap();
                }
                (value, ty) = (id, id + 1);
            }
            writeln!(
                input,
                "{}",
                serde_json::json!({"thm": {
                    "all":[6], "levelParams":[], "name":6, "type":ty, "value":value
                }})
            )
            .unwrap();
            let expected = if offset == distance {
                Outcome::Accept
            } else {
                Outcome::Reject
            };
            let mut report = Vec::new();
            let actual = Run::new(false).check(&mut Cursor::new(input), &mut report);
            assert_eq!(
                actual,
                expected,
                "distance={distance}, offset={offset}: {}",
                String::from_utf8_lossy(&report)
            );
        }
    }
}

#[test]
fn forwarding_aliases_do_not_repeat_a_failed_argument_probe_at_each_layer() {
    use serde_json::json;
    use std::fmt::Write;

    // first x = base x, alias x = first x. A mismatch used to cause
    // three comparisons of the same argument pair per layer, one under
    // each forwarding definition and one at the rigid head base.
    let check = |depth, mut y, discard, expected| {
        let mut input = INPUT.split_once(r#"{"ie":14,"app""#).unwrap().0.to_owned();
        input.push_str(
            r#"{"in":7,"str":{"pre":0,"str":"base"}}
{"in":8,"str":{"pre":0,"str":"first"}}
{"in":9,"str":{"pre":0,"str":"alias"}}
{"ie":14,"forallE":{"binderInfo":"default","name":0,"type":2,"body":2}}
"#,
        );
        if discard {
            // first x = (let _ := x; base). The wrapper forwards x but
            // its target can still identify two different arguments.
            input.push_str(
                r#"{"axiom":{"isUnsafe":false,"levelParams":[],"name":7,"type":2}}
{"ie":15,"const":{"name":7,"us":[]}}
{"ie":16,"letE":{"body":15,"name":0,"nondep":false,"type":2,"value":4}}
"#,
            );
        } else {
            input.push_str(
                r#"{"axiom":{"isUnsafe":false,"levelParams":[],"name":7,"type":14}}
{"ie":15,"const":{"name":7,"us":[]}}
{"ie":16,"app":{"fn":15,"arg":4}}
"#,
            );
        }
        input.push_str(r#"{"ie":17,"lam":{"binderInfo":"default","name":0,"type":2,"body":16}}
{"def":{"all":[8],"name":8,"levelParams":[],"safety":"safe","hints":{"regular":3},"type":14,"value":17}}
{"ie":18,"const":{"name":8,"us":[]}}
{"ie":19,"app":{"fn":18,"arg":4}}
{"ie":20,"lam":{"binderInfo":"default","name":0,"type":2,"body":19}}
{"def":{"all":[9],"name":9,"levelParams":[],"safety":"safe","hints":{"regular":3},"type":14,"value":20}}
{"ie":21,"const":{"name":9,"us":[]}}
"#);
        let mut next = 22;
        let mut append = |tag: &str, fields: serde_json::Value| {
            let id = next;
            next += 1;
            writeln!(input, "{}", json!({"ie":id, (tag):fields})).unwrap();
            id
        };
        // combine (alias^n x) (elem (alias^n y)) under x y : D.
        let mut x = 5;
        for _ in 0..depth {
            x = append("app", json!({"fn":21,"arg":x}));
            y = append("app", json!({"fn":21,"arg":y}));
        }
        let consume = append("app", json!({"fn":13,"arg":x}));
        let produce = append("app", json!({"fn":10,"arg":y}));
        let mut value = append("app", json!({"fn":consume,"arg":produce}));
        let mut ty = 3;
        let binder = |body| json!({"binderInfo":"default","name":0,"type":2,"body":body});
        for _ in 0..2 {
            value = append("lam", binder(value));
            ty = append("forallE", binder(ty));
        }
        writeln!(
            input,
            "{}",
            json!({"thm":{
                "all":[6], "name":6, "levelParams":[], "type":ty, "value":value
            }})
        )
        .unwrap();
        let mut report = Vec::new();
        let result = Run::new(false).check(&mut Cursor::new(input), &mut report);
        assert_eq!(result, expected, "{}", String::from_utf8_lossy(&report));
        let report: serde_json::Value = serde_json::from_slice(&report).unwrap();
        report["accounting"]["work_charged"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    check(4, 5, false, Outcome::Accept);
    check(4, 4, true, Outcome::Accept);
    let [a, b, c] = [0, 2, 4].map(|n| check(n, 4, false, Outcome::Reject));
    // Compare two equal depth increments without the fixed startup cost.
    // Even a two-way retry at every layer would quadruple marginal work.
    assert!(c.saturating_sub(b) < 4 * b.saturating_sub(a), "{a} {b} {c}");
}

#[test]
fn raw_imax_rebuild_depends_on_the_decoded_argument_slot() {
    // A.{u} : Sort (succ (imax u 1)). Slots 2 and 3 denote the same
    // parameter. Substituting slot 2 preserves the decoded imax, but
    // slot 3 changes a child and rebuilds it as max. The surrounding
    // succ makes that distinction observable in the 3.1 ordered check.
    let input = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"VERSION"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"u"}}
{"in":2,"str":{"pre":0,"str":"A"}}
{"in":3,"str":{"pre":0,"str":"B"}}
{"il":1,"succ":0}
{"il":2,"param":1}
{"il":3,"param":1}
{"il":4,"imax":[2,1]}
{"il":5,"succ":4}
{"il":6,"max":[3,1]}
{"il":7,"succ":6}
{"ie":0,"sort":5}
{"axiom":{"isUnsafe":false,"levelParams":[1],"name":2,"type":0}}
{"ie":1,"sort":EXPECT}
{"ie":2,"const":{"name":2,"us":[ACTUAL]}}
{"def":{"all":[3],"name":3,"hints":"abbrev","levelParams":[1],"safety":"safe","type":1,"value":2}}
"#;
    for version in ["3.1.0", "3.2.0"] {
        for (actual, ty) in [("2", "5"), ("2", "7"), ("3", "5"), ("3", "7")] {
            let source = input
                .replace("VERSION", version)
                .replace("ACTUAL", actual)
                .replace("EXPECT", ty);
            let expected = if version == "3.2.0" || (actual == "2") == (ty == "5") {
                Outcome::Accept
            } else {
                Outcome::Reject
            };
            let mut report = Vec::new();
            let result = Run::new(false).check(&mut source.as_bytes(), &mut report);
            assert_eq!(result, expected, "{version}, argument {actual}, type {ty}");
        }
    }
}

#[test]
fn a_chain_of_type_projections_checks_both_arguments() {
    use std::fmt::Write;
    // D E : Type, choose : Type → Type → Type, x : D.
    let prefix = INPUT
        .split_once(r#"{"axiom":{"isUnsafe":false,"levelParams":[],"name":5"#)
        .unwrap()
        .0;
    let choose = r#"{"il":2,"param":5}
{"il":3,"imax":[2,1]}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":0}}
{"ie":2,"const":{"name":1,"us":[]}}
{"ie":3,"const":{"name":2,"us":[]}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":2}}
{"ie":4,"const":{"name":3,"us":[]}}
{"ie":5,"bvar":INDEX}
{"ie":6,"forallE":{"binderInfo":"default","name":0,"type":0,"body":0}}
{"ie":7,"forallE":{"binderInfo":"default","name":0,"type":0,"body":6}}
{"ie":8,"lam":{"binderInfo":"default","name":0,"type":0,"body":5}}
{"ie":9,"lam":{"binderInfo":"default","name":0,"type":0,"body":8}}
{"def":{"all":[4],"name":4,"hints":"abbrev","levelParams":[],"safety":"safe","type":7,"value":9}}
{"ie":10,"const":{"name":4,"us":[]}}
"#;
    for index in [0, 1] {
        for (mut selected, other, expected) in [
            (2, 3, Outcome::Accept),
            (3, 2, Outcome::Reject),
            (2, 4, Outcome::Reject), // x cannot be used as the discarded type.
        ] {
            let mut input = prefix.to_owned() + &choose.replace("INDEX", &index.to_string());
            for i in (11..139).step_by(2) {
                let (a, b) = if index == 1 {
                    (selected, other)
                } else {
                    (other, selected)
                };
                for (id, f, x) in [(i, 10, a), (i + 1, i, b)] {
                    writeln!(input, r#"{{"ie":{id},"app":{{"fn":{f},"arg":{x}}}}}"#).unwrap();
                }
                selected = i + 1;
            }
            writeln!(input,r#"{{"def":{{"all":[6],"name":6,"hints":"abbrev","levelParams":[],"safety":"safe","type":{selected},"value":4}}}}"#).unwrap();
            let mut output = Vec::new();
            let result = Run::new(false).check(&mut input.as_bytes(), &mut output);
            assert_eq!(result, expected, "{}", String::from_utf8_lossy(&output));
        }
    }
}

#[test]
fn exposing_the_sort_of_a_lambda_type_keeps_its_parameter_live() {
    // Exported with Lean 4.37 from leanprover/lean-kernel-arena at a159e694,
    // tests/bugs/binder-local-reuse-value.lean (Apache-2.0), root constEqIdFalse.
    // Exposing the sort of the inferred type invokes K, which opens a
    // second Bool binder. Aliasing it with the first one would identify a
    // constant function and the identity, and eventually prove False.
    let input = include_str!("binder_value.ndjson");
    let (valid, _) = input.split_once(r#"{"thm":{"all":[131]"#).unwrap();
    let mut report = Vec::new();
    assert_eq!(
        Run::new(false).check(&mut Cursor::new(valid), &mut report),
        Outcome::Accept,
        "{}",
        String::from_utf8_lossy(&report)
    );
    report.clear();
    assert_eq!(
        Run::new(false).check(&mut Cursor::new(input), &mut report),
        Outcome::Reject,
        "{}",
        String::from_utf8_lossy(&report)
    );
    let report: serde_json::Value = serde_json::from_slice(&report).unwrap();
    assert_eq!(report["location"]["declaration"], "27");
    assert_eq!(report["code"], "checking.failed");
}

#[test]
fn raw_imax_survives_indirect_declarations() {
    // B instantiates the raw universe in A's type. The next axiom uses B.
    let input = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"u"}}
{"in":2,"str":{"pre":0,"str":"A"}}
{"in":3,"str":{"pre":0,"str":"B"}}
{"in":4,"str":{"pre":0,"str":"b"}}
{"in":5,"str":{"pre":0,"str":"P"}}
{"in":6,"str":{"pre":0,"str":"h"}}
{"in":7,"str":{"pre":0,"str":"t"}}
{"il":1,"succ":0}
{"il":2,"param":1}
{"il":3,"imax":[2,1]}
{"ie":0,"sort":3}
{"axiom":{"isUnsafe":false,"levelParams":[1],"name":2,"type":0}}
{"ie":1,"sort":1}
{"ie":2,"const":{"name":2,"us":[0]}}
{"def":{"all":[3],"name":3,"hints":"abbrev","levelParams":[],"safety":"safe","type":1,"value":2}}
{"ie":3,"const":{"name":3,"us":[]}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":4,"type":3}}
{"ie":4,"sort":0}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":5,"type":4}}
{"ie":5,"const":{"name":5,"us":[]}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":6,"type":5}}
{"ie":6,"const":{"name":6,"us":[]}}
{"app":{"arg":1,"fn":1},"ie":7}
{"app":{"arg":7,"fn":3},"ie":8}
{"forallE":{"binderInfo":"default","body":8,"name":0,"type":7},"ie":9}
{"thm":{"all":[7],"name":7,"levelParams":[],"type":5,"value":6}}
"#;
    let mut report = Vec::new();
    assert_eq!(
        Run::new(false).check(&mut input.as_bytes(), &mut report),
        Outcome::Accept
    );
}
