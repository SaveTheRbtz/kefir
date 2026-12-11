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
