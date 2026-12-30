#![cfg(unix)]

pub mod common;
use common::judgment;

use kefir::{Outcome, Run};
use serde_json::{Value, json};
use std::fs::{File, remove_file};
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::path::Path;

// Keep the seekable fixture in Cargo's test directory. Unlink before writing
// so that even an interrupted test releases its data when the last fd closes.
fn fixture_file(name: &str) -> File {
    let path =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("kefir-{name}-{}", std::process::id()));
    let file = File::create_new(&path).unwrap();
    remove_file(path).unwrap();
    file
}

// Every theorem has a different proof. Padding changes the read boundaries.
fn theorem_chain(forward_reference: bool, padding: usize) -> Vec<u8> {
    chain_from(3, forward_reference, padding)
}

fn proposition_and_proof() -> Vec<u8> {
    let mut data = Vec::new();
    let mut emit = |row: Value| writeln!(data, "{row}").unwrap();
    emit(
        json!({"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0".repeat(40)}}}),
    );
    emit(json!({"ie":0,"sort":0}));
    emit(json!({"in":1,"str":{"pre":0,"str":"P"}}));
    emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}));
    emit(json!({"in":2,"str":{"pre":0,"str":"p"}}));
    emit(json!({"ie":1,"const":{"name":1,"us":[]}}));
    emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":1}}));
    data
}

fn chain_from(first_name: u32, forward_reference: bool, padding: usize) -> Vec<u8> {
    let mut data = proposition_and_proof();
    let mut emit = |row: Value| writeln!(data, "{row}").unwrap();
    let padding = "x".repeat(padding);
    for name in 3..=2054 {
        emit(json!({"in":name,"str":{"pre":0,"str":format!("t{name}{padding}")}}));
    }
    // With the largest name installed first, a forward reference is
    // inside the reader's name index. Only its binding came later.
    let mut previous = 2;
    let order = (first_name..=2054).chain(3..first_name);
    for (slot, name) in (2..).zip(order) {
        let proof = if forward_reference && name == 1030 {
            name + 1
        } else {
            previous
        };
        emit(json!({"ie":slot,"const":{"name":proof,"us":[]}}));
        emit(json!({"thm":{"all":[name],"levelParams":[],"name":name,"type":1,"value":slot}}));
        previous = name;
    }
    data
}

#[test]
fn parallel_proofs_respect_source_order_and_input_offset() {
    let mut file = fixture_file("proof-workers");
    let prefix = b"skip these bytes before checking\n";
    for (first_name, forward_reference, padding) in [
        (3, false, 0),
        (3, true, 0),
        (3, false, 4096),
        (3, true, 4096),
        (2054, false, 4096),
        (2054, true, 4096),
    ] {
        let data = chain_from(first_name, forward_reference, padding);
        let mut output = Vec::new();
        let reference = Run::new(false).check(&mut Cursor::new(&data), &mut output);
        let expected = judgment(&output);
        assert_eq!(reference == Outcome::Accept, !forward_reference);
        assert!(matches!(
            reference,
            Outcome::Accept | Outcome::Reject | Outcome::Decline
        ));
        file.set_len(0).unwrap();
        // A large offset cannot change the logical layout of the export.
        let base = if padding == 0 { 1 << 24 } else { 0 };
        file.seek(SeekFrom::Start(base)).unwrap();
        file.write_all(prefix).unwrap();
        file.write_all(&data).unwrap();
        for workers in [1, 2, 4] {
            file.seek(SeekFrom::Start(base + prefix.len() as u64))
                .unwrap();
            output.clear();
            assert_eq!(
                Run::new(false).check_file_parallel(&mut file, &mut output, workers),
                reference
            );
            assert_eq!(judgment(&output), expected);
        }
    }
}

#[test]
fn automatic_file_workers_preserve_the_reader_position_contracts() {
    let data = theorem_chain(false, 4096);
    let mut file = fixture_file("auto-workers");
    file.write_all(&data).unwrap();
    // An ordinary file check always reads from the start of the export.
    file.seek(SeekFrom::Start(1)).unwrap();
    let mut default = Vec::new();
    assert_eq!(
        Run::new(false).check_file(&mut file, &mut default),
        Outcome::Accept
    );
    file.rewind().unwrap();
    let mut explicit = Vec::new();
    let available = std::thread::available_parallelism().map_or(1, |n| n.get());
    assert_eq!(
        Run::new(false).check_file_parallel(&mut file, &mut explicit, available),
        Outcome::Accept
    );
    assert_eq!(judgment(&default), judgment(&explicit));
    file.rewind().unwrap();
    let prefix = b"skip before checking\n";
    file.write_all(prefix).unwrap();
    file.write_all(&data).unwrap();
    file.seek(SeekFrom::Start(prefix.len() as u64)).unwrap();
    let mut streaming = Vec::new();
    assert_eq!(
        Run::new(false).check(&mut file, &mut streaming),
        Outcome::Accept
    );
    assert_eq!(judgment(&streaming), judgment(&explicit));
}

#[cfg(feature = "introspection")]
#[test]
fn detailed_reports_match_for_files_and_streams() {
    let mut file = fixture_file("detailed");
    for (proof, outcome) in [
        (42, Outcome::Accept),
        (0, Outcome::Reject),
        (41, Outcome::InputError),
    ] {
        // The proof has a sparse export ID. Its slot follows the two axiom types.
        let mut data = proposition_and_proof();
        writeln!(data, "{}", json!({"ie":42,"const":{"name":2,"us":[]}})).unwrap();
        writeln!(data, "{}", json!({"in":3,"str":{"pre":0,"str":"t"}})).unwrap();
        writeln!(
            data,
            "{}",
            json!({"thm":{"all":[3],"levelParams":[],"name":3,"type":1,"value":proof}})
        )
        .unwrap();
        let mut expected = Vec::new();
        let result = Run::new(true).check(&mut data.as_slice(), &mut expected);
        let report: Value = serde_json::from_slice(&expected).unwrap();
        assert_eq!(result, outcome, "{report}");
        if outcome == Outcome::Accept {
            assert_eq!(report["detail"], "complete");
            assert_eq!(
                report["declarations"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|row| row["bucket"] == "declaration")
                    .count(),
                3
            );
        }
        file.rewind().unwrap();
        file.set_len(0).unwrap();
        file.write_all(&data).unwrap();
        let mut actual = Vec::new();
        assert_eq!(Run::new(true).check_file(&mut file, &mut actual), outcome);
        assert_eq!(actual, expected);
    }
}

#[test]
fn serial_and_parallel_universe_coverage_handles_aliases_and_overflow() {
    let mut data = theorem_chain(false, 4096);
    let mut emit = |row: Value| writeln!(data, "{row}").unwrap();
    // The first fifteen distinct parameters fit in the coordinator's mask.
    // Later parameters still need the ordinary universe-scope traversal.
    for i in 0..18 {
        let name = 2055 + 2 * i;
        emit(json!({"in":name,"str":{"pre":0,"str":format!("u{i}")}}));
        emit(json!({"in":name+1,"str":{"pre":0,"str":format!("A{i}")}}));
        emit(json!({"il":i+1,"param":name}));
        emit(json!({"ie":2054+i,"sort":i+1}));
        emit(json!({"axiom":{"isUnsafe":false,"levelParams":[name],"name":name+1,"type":2054+i}}));
    }
    emit(json!({"in":2091,"str":{"pre":0,"str":"u0"}}));
    emit(json!({"in":2092,"str":{"pre":0,"str":"last"}}));
    emit(json!({"il":19,"max":[1,18]}));
    // The high-memory serial checker starts its summary at 65,536 original
    // rows. Reuse high slots with both covered and out-of-table parameters.
    for slot in 2072..65_534 {
        writeln!(data, r#"{{"ie":{slot},"sort":0}}"#).unwrap();
    }
    writeln!(data, r#"{{"ie":65534,"sort":1}}"#).unwrap();
    writeln!(data, r#"{{"ie":65535,"sort":19}}"#).unwrap();
    writeln!(
        data,
        "{}",
        json!({"axiom":{"isUnsafe":false,"levelParams":[2055],"name":2092,"type":65534}})
    )
    .unwrap();
    writeln!(
        data,
        "{}",
        json!({"in":2093,"str":{"pre":0,"str":"lastCheck"}})
    )
    .unwrap();
    let end = data.len();
    let mut file = fixture_file("proof-universes");
    for (root, params, valid) in [
        (65534, vec![2091], true),
        (65534, vec![2089], false),
        (65535, vec![2091, 2089], true),
        (65535, vec![2091], false),
        (65535, vec![2055, 2091, 2089], false),
    ] {
        data.truncate(end);
        writeln!(
            data,
            "{}",
            json!({"axiom":{"isUnsafe":false,"levelParams":params,"name":2093,"type":root}})
        )
        .unwrap();
        let mut output = Vec::new();
        let outcome = Run::new(false).check(&mut Cursor::new(&data), &mut output);
        assert_eq!(outcome == Outcome::Accept, valid);
        file.rewind().unwrap();
        file.set_len(0).unwrap();
        file.write_all(&data).unwrap();
        file.rewind().unwrap();
        let expected: Value = serde_json::from_slice(&output).unwrap();
        output.clear();
        assert_eq!(
            Run::new(false).check_file_parallel(&mut file, &mut output, 4),
            outcome
        );
        let actual: Value = serde_json::from_slice(&output).unwrap();
        for field in ["code", "location", "checked_declarations", "assumed_axioms"] {
            assert_eq!(actual[field], expected[field]);
        }
    }
}

#[cfg(feature = "cache-stats")]
#[test]
fn cache_statistics_follow_joined_workers_and_preserve_the_verdict() {
    use std::process::Command;
    let mut file = fixture_file("cache-stats");
    file.write_all(&theorem_chain(false, 4096)).unwrap();
    let mut run = |threads: usize, stats: bool| {
        file.rewind().unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kefir"));
        cmd.stdin(file.try_clone().unwrap())
            .env("IN", "/dev/stdin")
            .arg(format!("--proof-threads={threads}"));
        if stats {
            cmd.arg("--cache-stats");
        }
        cmd.output().unwrap()
    };
    for threads in [1, 2, 4] {
        let normal = run(threads, false);
        let observed = run(threads, true);
        assert!(normal.status.success() && observed.status.success());
        assert_eq!(judgment(&normal.stdout), judgment(&observed.stdout));
        assert!(normal.stderr.is_empty());
        let report: Value = serde_json::from_slice(&observed.stderr).unwrap();
        assert_eq!(report["cache_stats_version"], 1);
        let scheduler = &report["scheduler"];
        let n = |field: &str| scheduler[field].as_u64().unwrap();
        assert!(scheduler["refusals"].as_array().unwrap().is_empty());
        assert!(n("consumed") > 0 && n("consumed") <= n("snapshots"));
        assert!(n("reused") < n("snapshots"));
        assert!(scheduler["tail_ns"].is_u64());
        if threads == 1 {
            assert_eq!(n("consumed"), n("snapshots"));
            assert_eq!(n("tasks"), n("snapshots"));
            assert!(n("tasks") < n("judgments"));
            assert_eq!(n("reader_pool_ns"), 0);
        }
        assert!(n("tasks") > 0);
        assert_eq!(n("judgments"), 2052);
        let rows = report["caches"].as_object().unwrap();
        // All publications in this chain fit in each worker's graph.
        let cold = rows["retained_graph"]["misses"].as_u64().unwrap();
        assert!((1..=threads as u64).contains(&cold));
        assert!(rows["managed_storage"]["peak_bytes"].as_u64().unwrap() > 0);
        assert_eq!(n("storage_retries"), 0);
        assert_eq!(n("storage_isolated"), 0);
        for key in ["managed_storage", "work_charges"] {
            assert!(rows[key]["hits"].as_u64().unwrap() > 0);
            assert!(rows[key]["misses"].as_u64().unwrap() > 0);
        }
        for required in [
            "committed_producers",
            "retained_graph",
            "independent_sources",
            "interned_graph_nodes",
            "const_by_canon",
            "binding_substitutions",
        ] {
            assert!(rows[required]["hits"].is_u64() && rows[required]["misses"].is_u64());
        }
        assert!(rows["retained_graph"]["capacity_rejections"].is_u64());
        assert!(rows["independent_sources"].get("admissions").is_none());
        assert!(rows["const_by_canon"]["peak_entries"].is_u64());
        assert!(rows["const_by_canon"].get("peak_bytes").is_none());
        assert!(rows["interned_graph_nodes"]["peak_bytes"].is_u64());
        for row in rows.values() {
            assert!(row["hits"].is_u64() && row["misses"].is_u64());
        }
        let probes =
            |k: &str| rows[k]["hits"].as_u64().unwrap() + rows[k]["misses"].as_u64().unwrap();
        assert!(probes("committed_producers") + probes("proof_statement_donors") > 0);
        if threads == 1 {
            // Scope has been established even when there are no workers.
            assert!(rows["independent_attempt"]["hits"].as_u64().unwrap() > 0);
        }
        if threads == 2 && std::thread::available_parallelism().is_ok_and(|n| n.get() >= 2) {
            assert!(probes("proof_statement_donors") > 2000);
            // A matching verdict alone cannot tell whether the worker
            // actually completed any proofs in the value graph.
            assert!(rows["independent_attempt"]["hits"].as_u64().unwrap() > 0);
        }
    }
}

#[cfg(feature = "cache-stats")]
#[test]
fn a_cached_definition_cannot_certify_a_theorem_with_the_same_roots() {
    use std::process::Command;

    let mut data = proposition_and_proof();
    let mut emit = |row: Value| writeln!(data, "{row}").unwrap();
    for name in 3..=6 {
        emit(json!({"in":name,"str":{"pre":0,"str":format!("t{name}")}}));
    }
    // Check enough nested identities on p : P to activate the index.
    emit(json!({"ie":2,"const":{"name":2,"us":[]}}));
    emit(json!({"ie":3,"bvar":0}));
    emit(json!({"ie":4,"lam":{"binderInfo":"default","body":3,"name":0,"type":1}}));
    let mut proof = 2;
    for i in 5..5 + 1024 {
        emit(json!({"ie":i,"app":{"fn":4,"arg":proof}}));
        proof = i;
    }
    emit(json!({"thm":{"all":[3],"levelParams":[],"name":3,"type":1,"value":proof}}));
    // P : Prop is a valid definition. The second copy must hit the index.
    for name in [4, 5] {
        emit(
            json!({"def":{"all":[name],"hints":"abbrev","levelParams":[],"name":name,
                            "safety":"safe","type":0,"value":1}}),
        );
    }
    // A theorem may repeat the proof of P. It cannot assert Prop itself.
    for (ty, value, outcome, hits) in [(1, proof, "accept", 2), (0, 1, "reject", 1)] {
        let mut file = fixture_file("producer-kind");
        file.write_all(&data).unwrap();
        let last = json!({"thm":{"all":[6],"levelParams":[],"name":6,"type":ty,"value":value}});
        writeln!(file, "{last}").unwrap();
        file.rewind().unwrap();
        #[cfg(feature = "introspection")]
        {
            let diagnostic = Command::new(env!("CARGO_BIN_EXE_kefir"))
                .stdin(file.try_clone().unwrap())
                .env("IN", "/dev/stdin")
                .args(["--declarations", "--cache-stats"])
                .output()
                .unwrap();
            let stats: Value = serde_json::from_slice(&diagnostic.stderr).unwrap();
            assert_eq!(stats["caches"]["committed_producers"]["hits"], hits);
            let report: Value = serde_json::from_slice(&diagnostic.stdout).unwrap();
            assert_eq!(report["outcome"], outcome);
            file.rewind().unwrap();
        }
        let result = Command::new(env!("CARGO_BIN_EXE_kefir"))
            .stdin(file)
            .env("IN", "/dev/stdin")
            .args(["--proof-threads=1", "--cache-stats"])
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["outcome"], outcome, "{report}");
        let stats: Value = serde_json::from_slice(&result.stderr).unwrap();
        let source_hits = stats["caches"]["original_proof_frontiers"]["hits"]
            .as_u64()
            .unwrap();
        let lookup_hits = stats["caches"]["committed_producers"]["hits"]
            .as_u64()
            .unwrap();
        // Both definitions reuse rows that were already visible to the
        // first theorem. Only the matching theorem has that earliest owner.
        if cfg!(any(
            target_os = "linux",
            all(windows, target_pointer_width = "64")
        )) {
            assert_eq!(source_hits, u64::from(ty == 1));
            assert_eq!(lookup_hits, 0);
        } else {
            assert_eq!(lookup_hits, hits);
        }
    }
}

#[cfg(feature = "cache-stats")]
#[test]
fn repeated_original_proofs_keep_their_earliest_obligation() {
    use std::process::Command;

    let mut file = fixture_file("proof-frontiers");
    for invalid_first_proof in [false, true] {
        let mut data = theorem_chain(invalid_first_proof, 4096);
        for index in 0..32 {
            let name = 2055 + index;
            // Each earlier proof became visible immediately before its theorem.
            // The statement bucket now points at a later, different proof.
            let proof = 1029 + index;
            writeln!(
                data,
                "{}",
                json!({"in": name, "str": {"pre": 0, "str": format!("copy{index}")}})
            )
            .unwrap();
            writeln!(data, "{}", json!({"thm": {"all":[name], "levelParams":[], "name":name, "type":1, "value":proof}})).unwrap();
        }
        file.rewind().unwrap();
        file.set_len(0).unwrap();
        file.write_all(&data).unwrap();
        let mut run = |threads| {
            file.rewind().unwrap();
            Command::new(env!("CARGO_BIN_EXE_kefir"))
                .stdin(file.try_clone().unwrap())
                .env("IN", "/dev/stdin")
                .args(["--cache-stats", &format!("--proof-threads={threads}")])
                .output()
                .unwrap()
        };
        let serial = run(1);
        let workers = run(4);
        assert_eq!(serial.status.success(), !invalid_first_proof);
        assert_eq!(workers.status, serial.status);
        let actual: Value = serde_json::from_slice(&workers.stdout).unwrap();
        let expected: Value = serde_json::from_slice(&serial.stdout).unwrap();
        for key in [
            "outcome",
            "code",
            "location",
            "checked_declarations",
            "assumed_axioms",
        ] {
            assert_eq!(actual[key], expected[key]);
        }
        if !invalid_first_proof {
            let stats: Value = serde_json::from_slice(&workers.stderr).unwrap();
            assert_eq!(stats["caches"]["original_proof_frontiers"]["hits"], 32);
        }
    }
}

#[test]
fn a_decision_lemma_name_only_schedules_the_proof() {
    // A user can declare an unrelated axiom with this spelling. Its third
    // argument must still be checked at the admitting declaration's frontier.
    let mut data = theorem_chain(false, 4096);
    let mut emit = |row: Value| writeln!(data, "{row}").unwrap();
    emit(json!({"in":2055,"str":{"pre":0,"str":"of_decide_eq_true"}}));
    emit(json!({"in":2056,"str":{"pre":0,"str":"test"}}));
    for id in 2054..=2056 {
        let body = if id == 2054 { 1 } else { id - 1 };
        emit(json!({"ie":id,"forallE":{"binderInfo":"default","body":body,"name":0,"type":1}}));
    }
    emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":2055,"type":2056}}));
    emit(json!({"ie":2057,"const":{"name":2055,"us":[]}}));
    for id in 2058..=2059 {
        emit(json!({"ie":id,"app":{"fn":id-1,"arg":2}}));
    }
    let mut file = fixture_file("decision-lemma");
    for (arg, verdict) in [(2, Outcome::Accept), (1, Outcome::Reject)] {
        file.rewind().unwrap();
        file.set_len(0).unwrap();
        file.write_all(&data).unwrap();
        writeln!(file, "{}", json!({"ie":2060,"app":{"fn":2059,"arg":arg}})).unwrap();
        writeln!(
            file,
            "{}",
            json!({"thm":{"all":[2056],"levelParams":[],"name":2056,"type":1,"value":2060}})
        )
        .unwrap();
        for n in [1, 3, 8] {
            file.rewind().unwrap();
            let mut output = Vec::new();
            let result = Run::new(false).check_file_parallel(&mut file, &mut output, n);
            assert_eq!(result, verdict, "{}", String::from_utf8_lossy(&output));
        }
    }
}

#[test]
fn a_later_proof_still_needs_the_universes_of_its_discarded_let() {
    let mut data = theorem_chain(false, 4096);
    let mut file = fixture_file("proof-covered-let");
    // P is slot 1, and slot 2 is p : P. The same proof appears twice,
    // using u only in the discarded let. v is unrelated.
    for row in [
        json!({"in":2055,"str":{"pre":0,"str":"u"}}),
        json!({"in":2056,"str":{"pre":0,"str":"v"}}),
        json!({"in":2057,"str":{"pre":0,"str":"first"}}),
        json!({"in":2058,"str":{"pre":0,"str":"second"}}),
        json!({"il":1,"param":2055}),
        json!({"il":2,"succ":1}),
        json!({"ie":2054,"sort":1}),
        json!({"ie":2055,"sort":2}),
        json!({"ie":2056,"letE":{"body":2,"name":0,"nondep":false,"type":2055,"value":2054}}),
        json!({"thm":{"all":[2057],"name":2057,"levelParams":[2055],"type":1,"value":2056}}),
    ] {
        writeln!(data, "{row}").unwrap();
    }
    let end = data.len();
    for (params, verdict) in [
        (vec![2056, 2055], Outcome::Accept),
        (vec![2056], Outcome::Reject),
    ] {
        data.truncate(end);
        writeln!(
            data,
            "{}",
            json!({"thm":{"all":[2058],"name":2058,"levelParams":params,"type":1,"value":2056}})
        )
        .unwrap();
        let mut output = Vec::new();
        assert_eq!(
            Run::new(false).check(&mut Cursor::new(&data), &mut output),
            verdict
        );
        let serial: Value = serde_json::from_slice(&output).unwrap();
        file.rewind().unwrap();
        file.set_len(0).unwrap();
        file.write_all(&data).unwrap();
        file.rewind().unwrap();
        output.clear();
        assert_eq!(
            Run::new(false).check_file_parallel(&mut file, &mut output, 4),
            verdict
        );
        let parallel: Value = serde_json::from_slice(&output).unwrap();
        for key in ["code", "location", "checked_declarations", "assumed_axioms"] {
            assert_eq!(serial[key], parallel[key]);
        }
    }
}

#[test]
fn a_failed_stage_cannot_hide_an_earlier_proof_in_the_same_read() {
    let (prefix, rest) = include_str!("prop_fields.ndjson")
        .split_once(r#"{"inductive":"#)
        .unwrap();
    let block = rest
        .lines()
        .next()
        .unwrap()
        .replace(r#""nfields":2"#, r#""nfields":1"#);
    for (ty, body, failed) in [(0, 1, "3"), (1, 0, "2")] {
        let def = json!({"def":{"all":[5],"hints":"abbrev","levelParams":[],"name":5,
            "safety":"safe","type":ty,"value":body}});
        let input = format!("{prefix}{def}\n{{\"inductive\":{block}\n");
        // The same bytes can also arrive in two reads, separated at the
        // declaration boundary. The earlier failure must still win.
        let split = input.find(r#"{"inductive":"#).unwrap();
        let mut reference = None;
        for cut in [split, input.len()] {
            use std::io::Read;
            let (a, b) = input.as_bytes().split_at(cut);
            let mut report = Vec::new();
            let verdict = Run::new(false).check(&mut a.chain(b), &mut report);
            assert_eq!(verdict, Outcome::Reject);
            let result = judgment(&report);
            assert_eq!(result["location"]["declaration"], failed);
            assert_eq!(reference.get_or_insert(result.clone()), &result);
        }
    }
}

#[test]
fn a_pipe_keeps_the_earliest_failed_proof_and_its_input_position() {
    use std::os::fd::OwnedFd;
    let mut input = proposition_and_proof();
    for i in 3..9 {
        writeln!(
            input,
            "{}",
            json!({"in":i,"str":{"pre":0,"str":format!("t{i}")}})
        )
        .unwrap();
    }
    writeln!(input, "{}", json!({"ie":2,"const":{"name":2,"us":[]}})).unwrap();
    let mut through_first_failure = 0;
    for i in 3..9 {
        let proof = if i == 4 || i == 7 { 0 } else { 2 };
        writeln!(
            input,
            "{}",
            json!({"thm":{"all":[i],"levelParams":[],"name":i,"type":1,"value":proof}})
        )
        .unwrap();
        if i == 4 {
            through_first_failure = input.len()
        }
    }
    input.extend_from_slice(b"{malformed}\n");
    let mut first = None;
    for n in [1, 2, 4, 2, 1] {
        let (r, mut w) = std::io::pipe().unwrap();
        w.write_all(&input).unwrap();
        drop(w);
        let mut pipe = File::from(OwnedFd::from(r));
        let mut out = Vec::new();
        let outcome = Run::new(false).check_file_parallel(&mut pipe, &mut out, n);
        let doc: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(outcome, Outcome::Reject, "{doc}");
        assert_eq!(doc["location"]["declaration"], "4");
        assert_eq!(doc["checked_declarations"], "3");
        assert_eq!(
            doc["accounting"]["input_bytes"],
            through_first_failure.to_string()
        );
        let report = judgment(&out);
        assert_eq!(&report, first.get_or_insert_with(|| report.clone()));
    }
}

#[test]
fn pooled_regular_files_have_independent_verdicts_and_ledgers() {
    let mut prefix = proposition_and_proof();
    writeln!(prefix, "{}", json!({"in":3,"str":{"pre":0,"str":"t"}})).unwrap();
    writeln!(prefix, "{}", json!({"ie":2,"const":{"name":2,"us":[]}})).unwrap();
    let run = |i: usize, n: usize| {
        let mut file = fixture_file(&format!("pooled-{i}-{n}"));
        file.write_all(&prefix).unwrap();
        let body = if i.is_multiple_of(3) { 0 } else { 2 };
        writeln!(
            file,
            "{}",
            json!({"thm":{"all":[3],"levelParams":[],"name":3,"type":1,"value":body}})
        )
        .unwrap();
        let mut out = Vec::new();
        file.rewind().unwrap();
        let mut run = Run::new(false);
        let verdict = if n == 1 {
            run.check_file_parallel(&mut file, &mut out, 1)
        } else {
            run.check_file(&mut file, &mut out)
        };
        assert_eq!(
            verdict,
            if body == 0 {
                Outcome::Reject
            } else {
                Outcome::Accept
            }
        );
        judgment(&out)
    };
    let reference: Vec<_> = (0..17).map(|i| run(i, 1)).collect();
    std::thread::scope(|s| {
        for (i, expected) in reference.iter().enumerate() {
            let run = &run;
            s.spawn(move || assert_eq!(&run(i, 0), expected));
        }
    });
}

#[test]
fn a_definition_of_a_proposition_cannot_serve_as_a_theorem_of_prop() {
    let mut file = fixture_file("theorem-formation");
    for version in ["3.1.0", "3.2.0"] {
        let mut input = String::from_utf8(proposition_and_proof())
            .unwrap()
            .replace("3.1.0", version)
            .into_bytes();
        // The definition P : Prop and the proof p : P both check. Reusing
        // the exact roots of the definition as a theorem must fail because
        // Prop itself has type Sort 1. No conversion failure is involved.
        for row in [
            json!({"in":3,"str":{"pre":0,"str":"D"}}),
            json!({"in":4,"str":{"pre":0,"str":"ok"}}),
            json!({"in":5,"str":{"pre":0,"str":"bad"}}),
            json!({"ie":2,"const":{"name":2,"us":[]}}),
            json!({"def":{"all":[3],"hints":"abbrev","levelParams":[],"name":3,
                          "safety":"safe","type":0,"value":1}}),
            json!({"thm":{"all":[4],"levelParams":[],"name":4,"type":1,"value":2}}),
        ] {
            writeln!(input, "{row}").unwrap();
        }
        let valid = input.len();
        let bad = json!({"thm":{"all":[5],"levelParams":[],"name":5,"type":0,"value":1}});
        writeln!(input, "{bad}").unwrap();
        let rejected = input.len();
        input.extend_from_slice(b"{malformed}\n");

        for end in [valid, rejected, input.len()] {
            file.rewind().unwrap();
            file.set_len(0).unwrap();
            file.write_all(&input[..end]).unwrap();
            for threads in [1, 4] {
                file.rewind().unwrap();
                let mut out = Vec::new();
                let result = Run::new(false).check_file_parallel(&mut file, &mut out, threads);
                let report: Value = serde_json::from_slice(&out).unwrap();
                if end == valid {
                    assert_eq!(result, Outcome::Accept, "{report}");
                } else {
                    assert_eq!(result, Outcome::Reject, "{report}");
                    assert_eq!(report["code"], "checking.failed");
                    assert_eq!(report["location"]["declaration"], "5");
                    assert_eq!(report["declaration_kind"], "thm");
                    assert_eq!(report["checked_declarations"], "4");
                    assert_eq!(report["accounting"]["input_bytes"], rejected.to_string());
                }
            }
        }
    }
}

#[test]
fn workers_claim_each_judgment_once_and_report_the_first_failure() {
    use std::io::Read;
    use std::process::Command;

    // One namespace. Warm up with f^512 p, then check f^1536 p.
    // Its successors either use old subterms or introduce fresh roots.
    let mut prefix = proposition_and_proof();
    let mut emit = |row: Value| writeln!(prefix, "{row}").unwrap();
    emit(json!({"in":3,"str":{"pre":0,"str":"f"}}));
    emit(json!({"ie":2,"forallE":{"name":0,"type":1,"body":1,"binderInfo":"default"}}));
    emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":2}}));
    emit(json!({"ie":3,"const":{"name":3,"us":[]}}));
    emit(json!({"ie":4,"const":{"name":2,"us":[]}}));
    for i in 5..=1540 {
        emit(json!({"ie":i,"app":{"fn":3,"arg":i-1}}));
    }
    emit(json!({"in":4,"str":{"pre":1,"str":"warm"}}));
    emit(json!({"thm":{"all":[4],"levelParams":[],"name":4,"type":1,"value":516}}));
    let mut file = fixture_file("continuations");
    for (fresh, invalid) in [(false, 0), (true, 0), (true, 7), (true, 6)] {
        let mut data = prefix.clone();
        let mut boundary = 0;
        for id in 5..=8 {
            let mut emit = |row: Value| writeln!(data, "{row}").unwrap();
            emit(json!({"in":id,"str":{"pre":1,"str":format!("t{id}")}}));
            let mut value = 1545 - id;
            if fresh && id > 5 {
                value = 1535 + id;
                let arg = if invalid != 0 && id >= invalid { 0 } else { 4 };
                emit(json!({"ie":value,"app":{"fn":3,"arg":arg}}));
            }
            emit(json!({"thm":{"all":[id],"levelParams":[],"name":id,"type":1,"value":value}}));
            if id == 6 {
                boundary = data.len();
            }
        }
        file.rewind().unwrap();
        file.set_len(0).unwrap();
        file.write_all(&data).unwrap();
        let mut expected = None;
        for threads in [1, 4] {
            file.rewind().unwrap();
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_kefir"));
            cmd.stdin(file.try_clone().unwrap())
                .env("IN", "/dev/stdin")
                .arg(format!("--proof-threads={threads}"));
            if cfg!(feature = "cache-stats") {
                cmd.arg("--cache-stats");
            }
            let out = cmd.output().unwrap();
            let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
            if invalid == 0 {
                assert_eq!(doc["outcome"], "accept");
            } else {
                assert_eq!(doc["outcome"], "reject");
                assert_eq!(doc["location"]["declaration"], invalid.to_string());
            }
            if cfg!(feature = "cache-stats") {
                let stats: Value = serde_json::from_slice(&out.stderr).unwrap();
                let count = stats["scheduler"]["judgments"].as_u64().unwrap();
                // Later claims may already be in flight when a check fails.
                if invalid == 0 {
                    assert_eq!(count, 5);
                } else {
                    assert!((invalid - 3..=5).contains(&count));
                }
            }
            let report = judgment(&out.stdout);
            assert_eq!(&report, expected.get_or_insert_with(|| report.clone()));
        }
        let (a, b) = data.split_at(boundary);
        let mut output = Vec::new();
        Run::new(false).check(&mut a.chain(b), &mut output);
        assert_eq!(judgment(&output), expected.unwrap());
    }
}

#[test]
fn private_quotient_templates_travel_with_parallel_premises() {
    // Forming Quot r → P needs a private schema before checking the body.
    // The right premise of combine x (Quot.mk r x) needs that schema too.
    let mut file = fixture_file("private-quotient");
    let (prefix, _) = include_str!("quotient_major.ndjson")
        .split_once(r#"{"in":18,"#)
        .unwrap();
    let mut data = prefix.as_bytes().to_vec();
    data.extend_from_slice(
        br#"{"in":18,"str":{"pre":0,"str":"combine"}}
{"ie":128,"forallE":{"name":0,"type":107,"body":87,"binderInfo":"default"}}
{"ie":129,"forallE":{"name":0,"type":87,"body":128,"binderInfo":"default"}}
{"axiom":{"name":18,"levelParams":[],"type":129,"isUnsafe":false}}
{"ie":130,"const":{"name":18,"us":[]}}
{"in":19,"str":{"pre":0,"str":"claim"}}
"#,
    );
    for (arg, verdict) in [(114, "accept"), (87, "reject")] {
        let mut input = data.clone();
        for (i, body) in [(131, 110), (132, arg)] {
            writeln!(
                input,
                "{}",
                json!({"ie":i,"letE":{"name":0,"type":87,"value":110,"body":body,"nondep":false}})
            )
            .unwrap();
        }
        input.extend_from_slice(
            br#"{"ie":133,"app":{"fn":130,"arg":131}}
{"ie":134,"app":{"fn":133,"arg":132}}
{"ie":135,"lam":{"name":0,"type":107,"body":134,"binderInfo":"default"}}
{"thm":{"name":19,"levelParams":[],"all":[19],"type":128,"value":135}}
{"il":5,"succ":4}
"#,
        );
        check_premises(&mut file, &input, verdict, Split::Pair);
    }
}

#[test]
fn both_application_premises_must_finish_in_the_original_scope() {
    // merge : P → P → P. Both halves are closed.
    let mut data = proposition_and_proof();
    let mut emit = |row: Value| writeln!(data, "{row}").unwrap();
    emit(json!({"ie":2,"const":{"name":2,"us":[]}}));
    emit(json!({"in":3,"str":{"pre":0,"str":"merge"}}));
    for (id, body) in [(3, 1), (4, 3)] {
        emit(json!({"ie":id,"forallE":{"name":0,"type":1,"body":body,"binderInfo":"default"}}));
    }
    emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":4}}));
    emit(json!({"ie":5,"const":{"name":3,"us":[]}}));
    emit(json!({"in":4,"str":{"pre":0,"str":"root"}}));
    // select : ∀ Q : Prop, Q → Q → P. With Q = P → P, the second
    // domain has to travel as an original expression, not a constant.
    emit(json!({"in":5,"str":{"pre":0,"str":"select"}}));
    emit(json!({"ie":6,"bvar":0}));
    emit(json!({"ie":7,"bvar":1}));
    for (id, ty, body) in [(8, 7, 1), (9, 6, 8), (10, 0, 9), (11, 0, 3)] {
        emit(json!({"ie":id,"forallE":{"name":0,"type":ty,"body":body,"binderInfo":"default"}}));
    }
    emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":5,"type":10}}));
    emit(json!({"ie":12,"const":{"name":5,"us":[]}}));
    // consume : Prop → P → P. The same syntax can have two obligations.
    emit(json!({"in":6,"str":{"pre":0,"str":"consume"}}));
    emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":6,"type":11}}));
    emit(json!({"ie":13,"const":{"name":6,"us":[]}}));
    emit(json!({"ie":14,"forallE":{"name":0,"type":0,"body":1,"binderInfo":"default"}}));
    // The two domains are independent even when the result reads an
    // argument. Both branches must pass before testing its actual value.
    for (id, ty, body) in [(15, 1, 7), (16, 0, 15), (17, 0, 6), (18, 1, 17)] {
        emit(json!({"ie":id,"forallE":{"name":0,"type":ty,"body":body,"binderInfo":"default"}}));
    }
    for (name, label, ty, id) in [(7, "returnsFirst", 16, 19), (8, "returnsSecond", 18, 20)] {
        emit(json!({"in":name,"str":{"pre":0,"str":label}}));
        emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":name,"type":ty}}));
        emit(json!({"ie":id,"const":{"name":name,"us":[]}}));
    }
    // combine : P → P → P → P → P.
    for (id, body) in [(21, 4), (22, 21)] {
        emit(json!({"ie":id,"forallE":{"name":0,"type":1,"body":body,"binderInfo":"default"}}));
    }
    emit(json!({"in":9,"str":{"pre":0,"str":"combine"}}));
    emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":9,"type":22}}));
    emit(json!({"ie":23,"const":{"name":9,"us":[]}}));
    // consumeLater : ∀ Q : Prop, P → P → Q → P.
    emit(json!({"ie":24,"bvar":2}));
    for (id, ty, body) in [(25, 24, 1), (26, 1, 25), (27, 1, 26), (28, 0, 27)] {
        emit(json!({"ie":id,"forallE":{"name":0,"type":ty,"body":body,"binderInfo":"default"}}));
    }
    emit(json!({"in":10,"str":{"pre":0,"str":"consumeLater"}}));
    emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":10,"type":28}}));
    emit(json!({"ie":29,"const":{"name":10,"us":[]}}));
    // Two balanced trees with a linear chain in each leaf.
    let mut nodes = vec![2; 16];
    let mut next = 30;
    let mut apply = |f, a| {
        let id = next;
        emit(json!({"ie":id,"app":{"fn":f,"arg":a}}));
        next += 1;
        id
    };
    for x in &mut nodes {
        let half = apply(5, *x);
        *x = apply(half, 2);
    }
    while nodes.len() > 2 {
        nodes = nodes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[left, right]| {
                let half = apply(5, left);
                apply(half, right)
            })
            .collect();
    }
    // Each layer reuses both previous proofs. Opening all paths through
    // this small DAG would turn a linear check into an exponential one.
    let (mut x, mut y) = (nodes[0], nodes[1]);
    for _ in 0..32 {
        let half = apply(5, x);
        (x, y) = (y, apply(half, y));
    }
    let shared_chain = (x, y);
    let select = apply(12, 3);
    let l = apply(5, nodes[0]);
    let r = apply(5, nodes[1]);
    // Different parents share one required judgment. Its failure must
    // invalidate the entire tree even if every other branch succeeds.
    let bad = apply(5, 1);
    let diamond = (apply(l, nodes[1]), apply(l, 2));
    let invalid = (apply(bad, nodes[1]), apply(bad, 2));
    // select (P → P) (λ h, ...) (λ h, ...). Neither lambda can be
    // expanded by the surrounding application's independent goal list.
    let local = apply(5, 6);
    let inner = apply(l, 7);
    let continuation = apply(local, inner);
    let bad_inner = apply(l, 1);
    let bad_continuation = apply(local, bad_inner);
    // A nested split must still notice the common premise with two workers.
    let half = apply(5, diamond.0);
    let shared = apply(half, diamond.1);
    let half = apply(5, invalid.0);
    let failing = apply(half, invalid.1);
    // The same node is checked against P by merge and Prop by consume.
    let mixed = apply(13, nodes[0]);
    let different = apply(mixed, 2);
    // One more independent application hides the shared proof.
    let x = apply(l, nodes[0]);
    let y = apply(r, nodes[1]);
    let mut wrap = |term, extra| {
        let half = apply(5, term);
        apply(half, extra)
    };
    let hidden = (wrap(diamond.0, x), wrap(diamond.1, y));
    let mismatch = wrap(different, y);
    // Many cheap wrappers can precede or follow a branching subtree.
    let cheap = apply(5, 2);
    let mut leading = nodes.clone();
    let mut trailing = nodes.clone();
    for _ in 0..16 {
        for (a, b) in leading.iter_mut().zip(&mut trailing) {
            *a = apply(cheap, *a);
            let half = apply(5, *b);
            *b = apply(half, 2);
        }
    }
    // A local third argument keeps the final pair inline. Only the
    // earlier arguments of combine can account for a fork here.
    let good = apply(23, nodes[1]);
    let broken = apply(23, invalid.1);
    let first = apply(broken, nodes[1]);
    let second = apply(good, invalid.1);
    let both = apply(good, diamond.1);
    let branch = apply(23, diamond.0);
    let early_diamond = apply(branch, diamond.1);
    let branch = apply(23, invalid.0);
    let bad_diamond = apply(branch, invalid.1);
    let takes_function = apply(29, 3);
    let later = apply(takes_function, nodes[0]);
    for (i, (rhs, body)) in [
        (6, continuation),
        (6, bad_continuation),
        (1, continuation),
        (6, shared),
        (6, failing),
    ]
    .into_iter()
    .enumerate()
    {
        let id = next + 2 * i as u32;
        emit(json!({"ie":id,"letE":{"name":0,"type":1,"value":rhs,"body":body,"nondep":false}}));
        emit(json!({"ie":id+1,"lam":{"name":0,"type":1,"body":id,"binderInfo":"default"}}));
    }
    let nested = next + 1;
    next += 10;
    // Two different let scopes reference the same older proof at every
    // layer. Planning both recursively would produce 2^32 paths.
    let mut older = 2;
    for _ in 0..32 {
        for i in [next, next + 1] {
            emit(json!({"ie":i,"letE":{"name":0,"type":1,"value":2,"body":older,"nondep":false}}));
        }
        emit(json!({"ie":next+2,"app":{"fn":5,"arg":next}}));
        emit(json!({"ie":next+3,"app":{"fn":next+2,"arg":next+1}}));
        older = next + 3;
        next += 4;
    }
    let finish = |f, left, right, binder| {
        let mut input = data.clone();
        writeln!(input, "{}", json!({"ie":next,"app":{"fn":f,"arg":left}})).unwrap();
        writeln!(
            input,
            "{}",
            json!({"ie":next+1,"app":{"fn":next,"arg":right}})
        )
        .unwrap();
        let (ty, term) = if let Some(domain) = binder {
            writeln!(input,"{}",json!({"ie":next+2,"lam":{"name":0,"type":domain,"body":next+1,"binderInfo":"default"}})).unwrap();
            (if domain == 1 { 3 } else { 14 }, next + 2)
        } else {
            (1, next + 1)
        };
        writeln!(
            input,
            "{}",
            json!({"thm":{"all":[4],"levelParams":[],"name":4,"type":ty,"value":term}})
        )
        .unwrap();
        input
    };

    let mut file = fixture_file("arguments");
    use Split::*;
    for (f, left, right, binder, expected, split) in [
        (5, older, older, None, "accept", Scopes),
        (5, nodes[0], nodes[1], None, "accept", Nested),
        (5, nodes[0], 2, None, "accept", Nested),
        (5, 2, nodes[1], None, "accept", Nested),
        (5, shared_chain.0, shared_chain.1, None, "accept", Shared),
        (5, diamond.0, nodes[1], None, "accept", Shared),
        (5, nodes[0], diamond.0, None, "accept", Shared),
        (5, leading[0], nodes[0], None, "accept", Shared),
        (5, nodes[1], trailing[1], None, "accept", Shared),
        (5, leading[0], leading[1], None, "accept", Nested),
        (5, trailing[0], trailing[1], None, "accept", Nested),
        // The sibling is exposed before the invalid nested application opens.
        (5, invalid.0, nodes[1], None, "reject", Pair),
        (5, nodes[0], different, None, "reject", Pair),
        (both, 6, 2, Some(1), "accept", Pair),
        (early_diamond, 6, 2, Some(1), "accept", Shared),
        (bad_diamond, 6, 2, Some(1), "reject", Pair),
        (later, 6, r, Some(1), "accept", Pair),
        (later, 6, 2, Some(1), "reject", Dependent),
        (first, 6, 2, Some(1), "reject", Pair),
        (second, 6, 2, Some(1), "reject", Pair),
        (5, nodes[0], nodes[0], None, "accept", SharedNested),
        (5, 1, nodes[1], None, "reject", Inline),
        (5, nodes[0], 1, None, "reject", Inline),
        (13, 1, 1, None, "reject", Inline),
        // Equal source and prefix, but P and Prop are different domains.
        (13, 3, 3, None, "reject", Pair),
        (20, nodes[0], nodes[0], None, "reject", Pair),
        (19, 1, nodes[1], None, "accept", Dependent),
        (19, 3, nodes[1], None, "reject", Dependent),
        (20, nodes[0], 1, None, "accept", Dependent),
        (20, nodes[0], 3, None, "reject", Dependent),
        (select, l, r, None, "accept", Pair),
        (select, l, nodes[1], None, "reject", Pair),
        (5, diamond.0, diamond.1, None, "accept", Shared),
        (5, hidden.0, hidden.1, None, "accept", SharedNested),
        // The mismatch can fail before the sibling discovers shared work.
        (5, hidden.0, mismatch, None, "reject", Pair),
        (5, invalid.0, invalid.1, None, "reject", Pair),
        // The same #0 is a proof in one branch and a proposition in the other.
        (5, nodes[0], 6, Some(1), "accept", Pair),
        (5, nodes[0], 6, Some(0), "reject", Inline),
        (select, l, nested, None, "accept", Pair),
        (select, l, nested + 2, None, "reject", Pair),
        (select, l, nested + 4, None, "reject", Pair),
        (select, l, nested + 6, None, "accept", Shared),
        (select, l, nested + 8, None, "reject", Pair),
        (5, diamond.0, different, None, "reject", Pair),
    ] {
        check_premises(&mut file, &finish(f, left, right, binder), expected, split);
    }
}

#[test]
fn a_compact_proof_can_expose_a_second_premise_during_inference() {
    // f : P → P, cases : (P → P) → ((P → P) → P) → P.
    // Each let reuses f^n #0 with a different binding. The syntax is
    // linear, but the number of distinct applications is quadratic.
    let mut file = fixture_file("compact-premises");
    for (n, bad) in [(8, false), (448, false), (448, true)] {
        let mut data = proposition_and_proof();
        let mut emit = |row: Value| writeln!(data, "{row}").unwrap();
        for (i, s) in [(3, "f"), (4, "cases"), (5, "proof")] {
            emit(json!({"in":i,"str":{"pre":0,"str":s}}));
        }
        for (id, ty, body) in [(2, 1, 1), (3, 2, 1), (4, 3, 1), (5, 2, 4)] {
            emit(
                json!({"ie":id,"forallE":{"name":0,"type":ty,"body":body,"binderInfo":"default"}}),
            );
        }
        for (name, ty, id) in [(3, 2, 6), (4, 5, 7)] {
            emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":name,"type":ty}}));
            emit(json!({"ie":id,"const":{"name":name,"us":[]}}));
        }
        emit(json!({"ie":8,"const":{"name":2,"us":[]}}));
        emit(json!({"ie":9,"bvar":0}));
        for i in 10..10 + n {
            emit(json!({"ie":i,"app":{"fn":6,"arg":i-1}}));
        }
        let mut body = 9;
        for i in 10 + n..10 + 2 * n {
            emit(json!({"ie":i,"letE":{"name":0,"type":1,"value":9+n,"body":body,"nondep":false}}));
            body = i;
        }
        // Return f^n (h p) or, incorrectly, f^n h. The right lambda's
        // #0 has a different type from #0 in the left branch.
        let mut right = body + 1;
        emit(json!({"ie":right,"app":{"fn":9,"arg":8}}));
        for _ in 0..n {
            right += 1;
            emit(json!({"ie":right,"app":{"fn":6,"arg":right-1}}));
        }
        for (i, ty, b) in [
            (right + 1, 1, body),
            (right + 2, 2, if bad { 9 + n } else { right }),
        ] {
            emit(json!({"ie":i,"lam":{"name":0,"type":ty,"body":b,"binderInfo":"default"}}));
        }
        emit(json!({"ie":right+3,"app":{"fn":7,"arg":right+1}}));
        emit(json!({"ie":right+4,"app":{"fn":right+3,"arg":right+2}}));
        emit(json!({"thm":{"all":[5],"levelParams":[],"name":5,"type":1,"value":right+4}}));
        check_premises(
            &mut file,
            &data,
            if bad { "reject" } else { "accept" },
            Split::Pair,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Split {
    Inline,
    Pair,
    SharedNested,
    Shared,
    Scopes,
    Dependent,
    Nested,
}

fn check_premises(file: &mut File, data: &[u8], expected: &str, mode: Split) {
    let size = data.len();
    file.set_len(0).unwrap();
    file.rewind().unwrap();
    file.write_all(data).unwrap();
    let mut first = None;
    for threads in [1, 2, 4] {
        file.rewind().unwrap();
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_kefir"));
        cmd.stdin(file.try_clone().unwrap())
            .env("IN", "/dev/stdin")
            .arg(format!("--proof-threads={threads}"));
        if cfg!(feature = "cache-stats") {
            cmd.arg("--cache-stats");
        }
        let out = cmd.output().unwrap();
        let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(doc["outcome"], expected, "{doc}");
        let report = judgment(&out.stdout);
        assert_eq!(&report, first.get_or_insert_with(|| report.clone()));
        if cfg!(feature = "cache-stats") {
            let report: Value = serde_json::from_slice(&out.stderr).unwrap();
            let forks = &report["caches"]["independent_argument_fork"];
            let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
            let parallel = threads > 1 && cpus > 1;
            let split = parallel && !matches!(mode, Split::Inline);
            let hits = forks["hits"].as_u64().unwrap();
            let misses = forks["misses"].as_u64().unwrap();
            if parallel && matches!(mode, Split::Shared | Split::SharedNested) {
                let reuse = &report["caches"]["independent_shared_premise"];
                assert!(
                    reuse["hits"].as_u64().unwrap() > 0,
                    "{expected} ({size} bytes, {threads} workers)"
                );
            }
            if split && matches!(mode, Split::Nested | Split::SharedNested) {
                assert!(hits + misses >= 2, "expected nested forks");
            }
            if mode == Split::Scopes {
                assert!(hits + misses <= 32);
            }
            let steps = &report["caches"]["independent_argument_steps"];
            let stolen = steps["hits"].as_u64().unwrap();
            if threads == 1 {
                assert_eq!(stolen, 0);
            }
            let offers = &report["caches"]["independent_stolen_branch"];
            assert_eq!(
                offers["hits"].as_u64().unwrap() + offers["misses"].as_u64().unwrap(),
                hits + misses
            );
            // A failed local premise can cancel an unstolen sibling.
            if split && stolen + steps["misses"].as_u64().unwrap() == 0 {
                assert_eq!(expected, "reject");
                assert_eq!(offers["hits"], 0);
                assert_eq!(hits, 0);
            }
            assert_eq!(hits + misses > 0, split, "{expected} ({size} bytes)");
            assert_eq!(
                misses > 0,
                split && expected == "reject" && mode != Split::Dependent,
                "{expected} ({size} bytes)"
            );
        }
    }
}
