use kefir::{Outcome, Run};
use serde_json::Value;
use std::io::Cursor;

const INPUT: &str = include_str!("recursor_fields.ndjson");

fn outcome(input: &str) -> Outcome {
    Run::new(false).check(&mut Cursor::new(input), &mut Vec::new())
}

fn replace(source: &str, change: impl Fn(&mut Value) -> bool) -> String {
    let mut found = 0;
    let mut input = String::new();
    for line in source.lines() {
        let mut row: Value = serde_json::from_str(line).unwrap();
        if change(&mut row) {
            input.push_str(&row.to_string());
            found += 1;
        } else {
            input.push_str(line);
        }
        input.push('\n');
    }
    assert_eq!(found, 1);
    input
}

#[test]
fn generated_rules_preserve_the_minor_fields_and_extra_arguments() {
    assert_eq!(outcome(INPUT), Outcome::Accept);
    // A nullary constructor, the second motive of a mutual group, two fields,
    // an overapplied branch, and a recursive minor that demands its IH.
    let changes: [(u64, u32); 5] = [(43, 133), (44, 133), (45, 134), (48, 133), (50, 134)];
    for (name, wrong_proof) in changes {
        let bad = replace(INPUT, |row| {
            if row["thm"]["name"].as_u64() != Some(name) {
                return false;
            }
            row["thm"]["value"] = Value::from(wrong_proof);
            true
        });
        assert_eq!(outcome(&bad), Outcome::Reject);
    }
}

#[test]
fn a_later_nullary_rule_must_still_select_its_own_minor() {
    // Switch.high takes the motive and both minors. In its final
    // lambda, #0 is high and #1 is low. Alter only this second rule.
    for (field, wrong) in [("body", 4u32), ("type", 1)] {
        let bad = replace(INPUT, |row| {
            if row["ie"] != 14 {
                return false;
            }
            row["lam"][field] = wrong.into();
            true
        });
        assert_eq!(outcome(&bad), Outcome::Reject);
    }
}

#[test]
fn exported_rule_still_has_to_match_the_generated_field_order() {
    let bad = replace(INPUT, |row| {
        if row["ie"].as_u64() != Some(87) {
            return false;
        }
        row["app"]["arg"] = Value::from(4u32);
        true
    });
    assert_eq!(outcome(&bad), Outcome::Reject);
}

#[test]
fn constructor_indices_check_even_discarded_arguments() {
    // Q : Prop → Prop, P : Prop, p : P. Change the index in both
    // the constructor result and its recursor minor to (λ _ : P, P) p.
    // Replacing p with P preserves the normal form and the rule shape,
    // but violates the premise of the application.
    let input = include_str!("conversion_order.ndjson");
    let start = input.find(r#"{"inductive":"#).unwrap();
    let mut row: Value = serde_json::from_str(input[start..].lines().next().unwrap()).unwrap();
    let block = &mut row["inductive"];
    block["ctors"][0]["type"] = 32.into();
    block["recs"][0]["type"] = 39.into();
    block["recs"][0]["rules"][0]["rhs"] = 37.into();
    let mut prefix = input[..start].to_owned();
    prefix.push_str(
        r#"{"ie":29,"lam":{"binderInfo":"default","body":1,"name":0,"type":1}}
{"ie":30,"app":{"fn":29,"arg":2}}
{"ie":31,"app":{"fn":4,"arg":30}}
{"ie":32,"forallE":{"binderInfo":"default","body":31,"name":0,"type":1}}
{"ie":33,"app":{"fn":12,"arg":30}}
{"ie":34,"app":{"fn":33,"arg":14}}
{"ie":35,"forallE":{"binderInfo":"default","body":34,"name":0,"type":1}}
{"ie":36,"lam":{"binderInfo":"default","body":19,"name":0,"type":35}}
{"ie":37,"lam":{"binderInfo":"default","body":36,"name":0,"type":11}}
{"ie":38,"forallE":{"binderInfo":"default","body":26,"name":0,"type":35}}
{"ie":39,"forallE":{"binderInfo":"default","body":38,"name":0,"type":11}}
"#,
    );
    prefix.push_str(&row.to_string());
    prefix.push('\n');
    assert_eq!(outcome(&prefix), Outcome::Accept);
    let bad = replace(&prefix, |row| {
        if row["ie"] != 30 {
            return false;
        }
        row["app"]["arg"] = 1.into();
        true
    });
    assert_eq!(outcome(&bad), Outcome::Reject);
}

#[test]
fn constructor_domains_may_need_universe_conversion_at_zero_height() {
    // PolyFrame takes A : Sort (v+1). Give its stop constructor a
    // syntactically different level with the same meaning. Comparing those
    // domains needs full conversion even though neither expression reduces.
    let mut input = String::new();
    for line in include_str!("recursor_universes.ndjson").lines() {
        let mut row: Value = serde_json::from_str(line).unwrap();
        if row["inductive"]["ctors"][0]["name"] == 16 {
            input.push_str(
                r#"{"il":6,"max":[5,0]}
{"ie":93,"sort":6}
{"ie":94,"forallE":{"binderInfo":"default","body":41,"name":18,"type":93}}
"#,
            );
            row["inductive"]["ctors"][0]["type"] = 94.into();
            input.push_str(&row.to_string());
            input.push('\n');
            assert_eq!(outcome(&input), Outcome::Accept);
            let unequal = input.replace(r#""max":[5,0]"#, r#""succ":5"#);
            assert_eq!(outcome(&unequal), Outcome::Reject);
            return;
        }
        input.push_str(line);
        input.push('\n');
    }
    panic!("missing PolyFrame in fixture");
}

#[test]
fn exposing_a_family_preserves_lets_inside_the_recursor_schema() {
    // PolyFrame's family reduces to a Pi. Its parameter type is
    // (let _ : Switch := Switch.high; Sort (v+1)). The recursor and
    // both rules must keep the inner let, including its nondep bit.
    let mut input = String::new();
    for line in include_str!("recursor_universes.ndjson").lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        if row["inductive"]["types"][0]["name"] != 15 {
            input.push_str(line);
            input.push('\n');
            continue;
        }
        input.push_str(
            r#"{"ie":93,"letE":{"type":3,"value":5,"body":36,"name":0,"nondep":true}}
{"ie":94,"forallE":{"type":93,"body":36,"name":18,"binderInfo":"default"}}
{"ie":95,"letE":{"type":3,"value":5,"body":94,"name":0,"nondep":false}}
{"in":28,"str":{"pre":0,"str":"Family"}}
{"il":6,"succ":5}
{"ie":96,"sort":6}
{"def":{"name":28,"levelParams":[14],"type":96,"value":94,"hints":"abbrev","safety":"safe","all":[28]}}
{"ie":97,"const":{"name":28,"us":[4]}}
{"ie":98,"forallE":{"type":93,"body":91,"name":18,"binderInfo":"default"}}
{"ie":99,"lam":{"type":93,"body":69,"name":18,"binderInfo":"default"}}
{"ie":100,"lam":{"type":93,"body":86,"name":18,"binderInfo":"default"}}
{"ie":101,"letE":{"type":3,"value":5,"body":36,"name":0,"nondep":false}}
{"ie":102,"lam":{"type":101,"body":69,"name":18,"binderInfo":"default"}}
"#,
        );
        // Exercise source zeta reduction and typed delta unfolding.
        for family in [95, 97] {
            let mut block = row.clone();
            block["inductive"]["types"][0]["type"] = family.into();
            let check = |block: &Value| outcome(&format!("{input}{block}\n"));
            assert_eq!(check(&block), Outcome::Reject);
            let rec = &mut block["inductive"]["recs"][0];
            rec["type"] = 98.into();
            rec["rules"][0]["rhs"] = 99.into();
            rec["rules"][1]["rhs"] = 100.into();
            assert_eq!(check(&block), Outcome::Accept);
            block["inductive"]["recs"][0]["rules"][0]["rhs"] = 102.into();
            assert_eq!(check(&block), Outcome::Reject);
        }
        return;
    }
    panic!("missing PolyFrame in fixture");
}

#[test]
fn a_recursive_field_keeps_its_original_universes_and_parameter() {
    const POLY: &str = include_str!("recursor_universes.ndjson");
    assert_eq!(outcome(POLY), Outcome::Accept);
    // The recursive field is between two fields of the parameter type. The
    // six applications demand the IH at unequal result and family universes.
    let wrong_branch = replace(POLY, |row| {
        if row["thm"]["name"].as_u64() != Some(33) {
            return false;
        }
        row["thm"]["value"] = Value::from(117u32);
        true
    });
    assert_eq!(outcome(&wrong_branch), Outcome::Reject);
    // Keep the recursor head and universe arity, swap only its formal level
    // parameters inside the exported RHS. Admission must still reject it.
    let wrong_universes = replace(POLY, |row| {
        if row["const"]["name"].as_u64() != Some(22)
            || row["const"]["us"] != serde_json::json!([2, 4])
        {
            return false;
        }
        row["const"]["us"] = serde_json::json!([4, 2]);
        true
    });
    assert_eq!(outcome(&wrong_universes), Outcome::Reject);
}

#[test]
fn field_selector_substitutes_the_right_binder_and_field() {
    // pick p q := p.1 (or p.2, q.1, q.2). Parcel.make low high is 158.
    // The two parcels and the two fields give opposite answers in each row.
    const PICK: &str = r#"{"in":52,"str":{"pre":0,"str":"pick"}}
{"in":53,"str":{"pre":0,"str":"picked"}}
{"ie":182,"forallE":{"binderInfo":"default","name":0,"type":83,"body":3}}
{"ie":183,"forallE":{"binderInfo":"default","name":0,"type":83,"body":182}}
{"ie":184,"proj":{"idx":FIELD,"struct":SUBJECT,"typeName":29}}
{"ie":185,"lam":{"binderInfo":"default","name":0,"type":83,"body":184}}
{"ie":186,"lam":{"binderInfo":"default","name":0,"type":83,"body":185}}
{"def":{"all":[52],"hints":"abbrev","levelParams":[],"name":52,"safety":"safe","type":183,"value":186}}
{"ie":187,"const":{"name":52,"us":[]}}
{"ie":188,"app":{"fn":90,"arg":5}}
{"ie":189,"app":{"fn":188,"arg":9}}
{"ie":190,"app":{"fn":187,"arg":158}}
{"ie":191,"app":{"fn":190,"arg":189}}
{"ie":192,"app":{"fn":26,"arg":191}}
{"thm":{"all":[53],"levelParams":[],"name":53,"type":192,"value":PROOF}}
"#;
    // 4 and 8 refer to the outer and inner binder. Proofs 133 and 134
    // establish switchProperty at low and high respectively.
    for (subject, field, answer) in [
        ("4", "0", "133"),
        ("4", "1", "134"),
        ("8", "0", "134"),
        ("8", "1", "133"),
    ] {
        for proof in ["133", "134"] {
            let suffix = PICK
                .replace("SUBJECT", subject)
                .replace("FIELD", field)
                .replace("PROOF", proof);
            let expected = if proof == answer {
                Outcome::Accept
            } else {
                Outcome::Reject
            };
            assert_eq!(
                outcome(&format!("{INPUT}{suffix}")),
                expected,
                "subject {subject}, field {field}, proof {proof}"
            );
        }
    }
}

#[test]
fn quotient_lift_reduces_before_comparing_proof_arguments() {
    // P : Prop, f : P → Prop respects r, and a b : Quot r.
    // Refl cannot prove lift f a = lift f (mk x) by erasing the two
    // majors. The right side computes to f x. With b instead of mk x,
    // both lifts are stuck and proof irrelevance applies to a and b.
    const INPUT: &str = include_str!("quotient_major.ndjson");
    assert_eq!(outcome(INPUT), Outcome::Decline);
    let both_stuck = replace(INPUT, |row| {
        if row["ie"] != 122 {
            return false;
        }
        row["app"]["arg"] = 109.into();
        true
    });
    assert_eq!(outcome(&both_stuck), Outcome::Accept);
    // The first descriptor installs the whole independently checked
    // quartet. Later confirmations supply original type slots only.
    for (input, expected) in [(INPUT, Outcome::Decline), (&both_stuck, Outcome::Accept)] {
        let mut sparse = String::new();
        for line in input.lines() {
            if !line.starts_with(r#"{"quot":"#) || line.contains(r#""kind":"type""#) {
                sparse.push_str(line);
                sparse.push('\n');
            }
        }
        assert_eq!(outcome(&sparse), expected);
    }
}

#[test]
fn wrappers_cannot_erase_a_computing_quotient_major() {
    use serde_json::json;
    // As above, 120 is the partial lift, 108 and 109 are opaque majors,
    // and 114 is mk x. Apply the lift through a beta or zeta redex.
    let (setup, _) = include_str!("quotient_major.ndjson")
        .split_once(r#"{"ie":121,"#)
        .unwrap();
    for lambda in [true, false] {
        let wrapper = |n| {
            if lambda {
                [
                    json!({"ie":n, "app":{"fn":120, "arg":1}}),
                    json!({"ie":n+1, "lam":{"binderInfo":"default", "body":n, "name":0, "type":107}}),
                ]
            } else {
                [
                    json!({"ie":n, "forallE":{"binderInfo":"default", "body":3, "name":0, "type":107}}),
                    json!({"ie":n+1, "letE":{"body":1, "name":0, "nondep":false, "type":n, "value":120}}),
                ]
            }
        };
        // Use the same head twice, then two separately written heads.
        for head in [122, 124] {
            for (major, expected) in [(114, Outcome::Decline), (109, Outcome::Accept)] {
                let mut input = setup.to_owned();
                for record in wrapper(121).into_iter().chain(wrapper(123)).chain([
                    json!({"ie":125,"app":{"fn":122,"arg":108}}),
                    json!({"ie":126,"app":{"fn":head,"arg":major}}),
                    json!({"ie":127,"app":{"fn":94,"arg":125}}),
                    json!({"ie":128,"app":{"fn":127,"arg":126}}),
                    json!({"ie":129,"const":{"name":3,"us":[4]}}),
                    json!({"ie":130,"app":{"fn":129,"arg":3}}),
                    json!({"ie":131,"app":{"fn":130,"arg":125}}),
                    json!({"in":18,"str":{"pre":0,"str":"claim"}}),
                    json!({"thm":{"name":18,"levelParams":[],"all":[18],"type":128,"value":131}}),
                ]) {
                    input.push_str(&record.to_string());
                    input.push('\n');
                }
                assert_eq!(
                    outcome(&input),
                    expected,
                    "lambda={lambda} head={head} major={major}"
                );
            }
        }
    }
}

#[test]
fn independent_conversions_do_not_complete_a_stuck_recursor() {
    // Q is an indexed proposition, with constructor mk : P → Q P.
    // f : Q P → Prop eliminates its argument, returning P in the mk case.
    // Let A = f h for opaque h : Q P, B = f (mk p) and C = P.
    // Proof irrelevance gives A ~ B and iota gives B ~ C. The direct
    // comparison of A with C gets stuck on h. Two unused lets must not
    // let a cache answer that third comparison by transitivity.
    const INPUT: &str = include_str!("conversion_order.ndjson");
    let check = |ty: u32, value: u32| {
        let input = replace(INPUT, |row| {
            let Some(thm) = row.get_mut("thm") else {
                return false;
            };
            thm["type"] = ty.into();
            thm["value"] = value.into();
            true
        });
        outcome(&input)
    };
    let (b_ty, c_ty, a, b) = (43, 1, 44, 45);
    assert_eq!(check(b_ty, a), Outcome::Accept);
    assert_eq!(check(c_ty, b), Outcome::Accept);
    // Direct, after B ~ C, after A ~ B, and after both in either order.
    for value in [a, 46, 48, 47, 49] {
        assert_eq!(check(c_ty, value), Outcome::Decline, "expression {value}");
    }
}

#[test]
fn unfolding_cases_preserves_the_first_comparable_head() {
    // Continue the indexed Q example above, just before defining f.
    // Here A (row 37) eliminates h and B (row 39) eliminates mk p.
    // Two regular definitions of equal priority expose either
    //   (1) a recursor returning A on mk p, compared with B, or
    //   (2) B compared with A.
    // In (1) the different minors force reduction, leaving A vs P
    // stuck. In (2) the recursors match by proof irrelevance. Selecting
    // the branch of f while unfolding reverses both outcomes.
    let (prefix, _) = include_str!("conversion_order.ndjson")
        .split_once(r#"{"ie":37,"#)
        .unwrap();
    const WRAPPERS: &str = r#"{"ie":37,"app":{"fn":36,"arg":29}}
{"ie":38,"app":{"fn":13,"arg":2}}
{"ie":39,"app":{"fn":36,"arg":38}}
{"ie":40,"lam":{"binderInfo":"default","body":37,"name":0,"type":1}}
{"ie":41,"app":{"fn":34,"arg":40}}
{"ie":42,"app":{"fn":41,"arg":1}}
{"ie":43,"app":{"fn":HEAD,"arg":7}}
{"ie":44,"lam":{"binderInfo":"default","body":43,"name":0,"type":5}}
{"ie":45,"forallE":{"binderInfo":"default","body":0,"name":0,"type":5}}
{"def":{"all":[8],"hints":{"regular":1},"levelParams":[],"name":8,"safety":"safe","type":45,"value":44}}
{"ie":46,"const":{"name":8,"us":[]}}
{"ie":47,"app":{"fn":46,"arg":38}}
{"def":{"all":[9],"hints":{"regular":1},"levelParams":[],"name":9,"safety":"safe","type":0,"value":RHS}}
{"ie":48,"const":{"name":9,"us":[]}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":10,"type":47}}
{"ie":49,"const":{"name":10,"us":[]}}
{"thm":{"all":[11],"levelParams":[],"name":11,"type":48,"value":49}}
"#;
    for (head, rhs, expected) in [
        ("42", "39", Outcome::Decline),
        ("36", "37", Outcome::Accept),
    ] {
        let body = WRAPPERS.replace("HEAD", head).replace("RHS", rhs);
        assert_eq!(outcome(&format!("{prefix}{body}")), expected, "head {head}");
    }
}

#[test]
fn matching_projected_fields_can_share_their_computation() {
    use std::fmt::Write as _;
    use std::io::{Seek, Write as _};

    // Hide Parcel.make under a regular definition. Both projections stay
    // stuck in whnf_core, and different indices rule out field congruence.
    const PACK: &str = r#"{"in":52,"str":{"pre":0,"str":"pack"}}
{"def":{"name":52,"type":85,"value":90,"levelParams":[],"all":[52],"safety":"safe","hints":{"regular":1}}}
{"ie":182,"const":{"name":52,"us":[]}}
"#;
    // h : P (pack x high).1 must inhabit P (pack low y).2.
    const CAST: &str = r#"{"ie":215,"app":{"fn":182,"arg":214}}
{"ie":216,"app":{"fn":215,"arg":5}}
{"ie":217,"proj":{"typeName":29,"idx":0,"struct":216}}
{"ie":218,"app":{"fn":182,"arg":9}}
{"ie":219,"app":{"fn":218,"arg":Y}}
{"ie":220,"proj":{"typeName":29,"idx":1,"struct":219}}
{"ie":221,"app":{"fn":26,"arg":217}}
{"ie":222,"app":{"fn":26,"arg":220}}
{"ie":223,"forallE":{"binderInfo":"default","body":222,"name":0,"type":221}}
{"ie":224,"lam":{"binderInfo":"default","body":8,"name":0,"type":221}}
{"in":53,"str":{"pre":0,"str":"projected"}}
{"thm":{"name":53,"type":223,"value":224,"levelParams":[],"all":[53]}}
"#;
    let mut prefix = format!("{INPUT}{PACK}");
    // 147 is flipSwitch. Rows 212, 213 and 214 apply it 30, 31 and 32 times to low.
    let mut arg = 9;
    for ie in 183..=214 {
        writeln!(prefix, r#"{{"ie":{ie},"app":{{"fn":147,"arg":{arg}}}}}"#).unwrap();
        arg = ie;
    }
    // Compare work on one graph. Different worker placements can change
    // the cost of the common prefix by more than the saving under test.
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("projected-{}", std::process::id()));
    let check = |y: &str, expected| {
        let input = format!("{prefix}{}", CAST.replace('Y', y));
        let mut file = std::fs::File::create_new(&path).unwrap();
        file.write_all(input.as_bytes()).unwrap();
        file.rewind().unwrap();
        let mut report = Vec::new();
        let result = Run::new(false).check_file_parallel(&mut file, &mut report, 1);
        drop(file);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(result, expected);
        let doc: Value = serde_json::from_slice(&report).unwrap();
        doc["accounting"]["work_charged"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let shared = check("214", Outcome::Accept);
    let reduced = check("212", Outcome::Accept);
    check("213", Outcome::Reject);
    assert!(shared < reduced);
}

#[test]
fn discarded_arguments_of_the_family_type_are_checked_before_staging() {
    use std::fmt::Write;

    let start = INPUT.find(r#"{"inductive":"#).unwrap();
    let mut row: Value = serde_json::from_str(INPUT[start..].lines().next().unwrap()).unwrap();
    row["inductive"]["types"][0]["type"] = 30.into();
    // (fun _ : Type => Type) argument reduces to the same type in
    // each case. Neither Switch nor the recursor universe is in scope.
    let check = |arg: u32| {
        let mut source = INPUT[..start].to_owned();
        source.push_str(
            r#"{"in":10,"str":{"pre":0,"str":"Switch"}}
{"ie":23,"const":{"name":10,"us":[]}}
{"ie":24,"lam":{"binderInfo":"default","body":0,"name":0,"type":0}}
{"il":3,"succ":2}
{"ie":25,"sort":3}
{"ie":26,"lam":{"binderInfo":"default","body":1,"name":0,"type":25}}
{"ie":27,"app":{"fn":26,"arg":2}}
{"ie":28,"lam":{"binderInfo":"default","body":1,"name":0,"type":0}}
{"ie":29,"app":{"fn":28,"arg":1}}
"#,
        );
        writeln!(source, r#"{{"ie":30,"app":{{"fn":24,"arg":{arg}}}}}"#).unwrap();
        writeln!(source, "{row}").unwrap();
        outcome(&source)
    };
    assert_eq!(check(1), Outcome::Accept); // Prop
    // Both inner applications return Prop : Type. Only the second
    // mentions the recursor's universe in its domain and argument.
    assert_eq!(check(29), Outcome::Accept); // (fun _ : Type => Prop) Prop
    assert_eq!(check(27), Outcome::Reject); // (fun _ : Sort (u+1) => Prop) (Sort u)
    assert_eq!(check(3), Outcome::Reject); // Switch
    assert_eq!(check(23), Outcome::Reject); // Switch via another name slot
}

#[test]
fn projection_from_prop_follows_raw_field_dependencies() {
    // R : Prop, R.mk : (A : Prop) → P → R. Selecting the proof is
    // allowed even though an earlier, unused field is not a proof.
    let input = include_str!("prop_fields.ndjson");
    assert_eq!(outcome(input), Outcome::Accept);
    // Selecting A itself remains forbidden, even with the right result type.
    let selected = input.replace(r#""idx":1"#, r#""idx":0"#).replace(
        r#""body":1,"name":0,"type":2"#,
        r#""body":0,"name":0,"type":2"#,
    );
    assert_eq!(outcome(&selected), Outcome::Reject);

    // Replace P in all three telescopes with (λ _ : Prop, P) A. It
    // reduces to P, but its syntax now requires the forbidden projection.
    let dependent = input.replace(r#""type":1}"#, r#""type":7}"#);
    let (prefix, _) = dependent.split_once(r#"{"ie":27,"#).unwrap();
    assert_eq!(outcome(prefix), Outcome::Accept);
    assert_eq!(outcome(&dependent), Outcome::Reject);
}
