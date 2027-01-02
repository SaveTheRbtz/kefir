use kefir::{Outcome, Run};
use serde_json::{Value, json};
use std::io::Write;

// The fixtures predate the 3.2 permission fields. Each of these
// nonrecursive families permits large elimination.
fn upgrade(line: &str, permissions: impl Fn(u64) -> (bool, bool)) -> Value {
    let mut row: Value = serde_json::from_str(line).unwrap();
    if row.get("meta").is_some() {
        row["meta"]["format"]["version"] = json!("3.2.0");
    }
    if let Some(group) = row.get_mut("inductive") {
        for family in group["types"].as_array_mut().unwrap() {
            let fields = family.as_object_mut().unwrap();
            assert_eq!(fields.remove("isReflexive"), Some(json!(false)));
            let (k, record) = permissions(fields["name"].as_u64().unwrap());
            fields.insert("isImpredicative".to_owned(), json!(false));
            fields.insert("isK".to_owned(), json!(k));
            fields.insert("hasProjections".to_owned(), json!(record));
            fields.insert("hasEta".to_owned(), json!(record));
            fields.insert("hasLargeElim".to_owned(), json!(true));
        }
    }
    row
}

fn blocks(mut count: usize) -> Vec<Value> {
    let mut rows = Vec::new();
    for line in include_str!("recursor_fields.ndjson").lines() {
        let row = upgrade(line, |_| (false, false));
        if row.get("inductive").is_some() {
            count -= 1;
        }
        rows.push(row);
        if count == 0 {
            return rows;
        }
    }
    panic!("missing inductive block")
}

fn last(rows: &mut [Value]) -> &mut Value {
    &mut rows.last_mut().unwrap()["inductive"]
}

fn check(rows: &[Value], expected: Outcome) -> Value {
    let mut input = Vec::new();
    for row in rows {
        writeln!(input, "{row}").unwrap();
    }
    let mut report = Vec::new();
    let outcome = Run::new(false).check(&mut input.as_slice(), &mut report);
    assert_eq!(outcome, expected, "{}", String::from_utf8_lossy(&report));
    serde_json::from_slice(&report).unwrap()
}

#[test]
fn permissions_and_equations_must_match_the_checked_family() {
    let rows = blocks(1);
    check(&rows, Outcome::Accept);
    // Switch has two constructors, is not a proposition and has no eta.
    for flag in ["isImpredicative", "isK", "hasProjections", "hasEta"] {
        let mut bad = rows.clone();
        last(&mut bad)["types"][0][flag] = json!(true);
        check(&bad, Outcome::Reject);
    }

    // A well-scoped but wrong RHS for high, after a correct low rule.
    let mut bad = rows.clone();
    let rules = &mut last(&mut bad)["recs"][0]["rules"];
    rules[1]["rhs"] = rules[0]["rhs"].clone();
    check(&bad, Outcome::Reject);

    // Missing flags are malformed transport, not an all-off permission set.
    let mut bad = rows;
    last(&mut bad)["types"][0]
        .as_object_mut()
        .unwrap()
        .remove("isK");
    check(&bad, Outcome::InputError);
}

#[test]
fn a_small_recursor_still_has_a_checked_type_and_constructor_layout() {
    let mut rows = blocks(1);
    // Switch.rec now eliminates into Prop (expression 1) with no motive
    // universe. Its two minors are still present, but equations are forbidden.
    let motive = rows.iter_mut().find(|r| r["ie"] == 12).unwrap();
    assert_eq!(motive["forallE"]["body"], 2);
    motive["forallE"]["body"] = json!(1);
    let group = last(&mut rows);
    group["types"][0]["hasLargeElim"] = json!(false);
    group["recs"][0]["levelParams"] = json!([]);
    check(&rows, Outcome::Reject);
    last(&mut rows)["recs"][0]["rules"] = json!([]);
    let mut bad = rows.clone();
    last(&mut bad)["ctors"][1]["numFields"] = json!(1);
    check(&bad, Outcome::Reject);

    // Use the published small recursor itself at the checked signature.
    rows.extend([
        json!({"in":10,"str":{"pre":0,"str":"alias"}}),
        json!({"ie":23,"const":{"name":9,"us":[]}}),
        json!({"def":{"all":[10],"hints":"abbrev","levelParams":[],"name":10,"safety":"safe","type":22,"value":23}}),
    ]);
    check(&rows, Outcome::Accept);
}

#[test]
fn mutual_members_agree_on_elimination() {
    let mut rows = blocks(2);
    check(&rows, Outcome::Accept);
    last(&mut rows)["types"][1]["hasLargeElim"] = json!(false);
    check(&rows, Outcome::Reject);
}

#[test]
fn mutual_recursors_take_one_minor_per_constructor_in_the_whole_block() {
    let rows = blocks(2);
    check(&rows, Outcome::Accept);
    for (member, count) in [(0, 0), (0, 2), (1, 1), (1, 4)] {
        let mut bad = rows.clone();
        last(&mut bad)["recs"][member]["numMinors"] = json!(count);
        check(&bad, Outcome::Reject);
    }
}

#[test]
fn a_repair_still_checks_for_a_concrete_contradiction() {
    let rows: Vec<_> = include_str!("binder_value.ndjson")
        .lines()
        // Eq and True have K. True and Prod have projections and eta.
        .map(|line| {
            upgrade(line, |name| {
                (matches!(name, 12 | 66), matches!(name, 66 | 79))
            })
        })
        .collect();
    let report = check(&rows, Outcome::Reject);
    assert_eq!(report["location"]["declaration"], "27");
    assert_eq!(report["code"], "checking.failed");
}

#[test]
fn a_sort_and_a_closed_inductive_type_are_distinct_in_either_order() {
    // Switch : Type and Switch.high : Switch. A discarded binding still
    // needs its own typing judgment, even in a declaration with no body.
    for (annotation, value, expected) in [
        (3, 5, Outcome::Accept),
        (3, 3, Outcome::Reject),
        (0, 3, Outcome::Accept),
        (0, 5, Outcome::Reject),
    ] {
        let mut rows = blocks(1);
        rows.extend([
            json!({"in":10,"str":{"pre":0,"str":"claim"}}),
            json!({"ie":23,"letE":{"name":0,"type":annotation,"value":value,"body":1,"nondep":true}}),
            json!({"axiom":{"name":10,"type":23,"levelParams":[],"isUnsafe":false}}),
        ]);
        check(&rows, expected);
    }
}
