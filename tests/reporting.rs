use kefir::{Outcome, Run};
use std::io::{self, Write};

const HEADER: &str = r#"{"meta":{"exporter":{"name":"example","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"v","githash":"0000000000000000000000000000000000000000"}}}
"#;

#[test]
fn validate_provenance_even_when_no_declarations_follow() {
    for (header, outcome, code) in [
        (
            HEADER.replace("example", r"caf\u00e9"),
            Outcome::Accept,
            "checked",
        ),
        (
            HEADER.replace("githash", "hash"),
            Outcome::InputError,
            "input.metadata",
        ),
        (
            HEADER.replace("\"example\"", "42"),
            Outcome::InputError,
            "input.metadata",
        ),
        (
            HEADER.replace("3.1.0", "3.1.1"),
            Outcome::Decline,
            "support.format",
        ),
        (
            HEADER.replace("\"name\"", r#""name":"x","na\u006de""#),
            Outcome::InputError,
            "input.duplicate_key",
        ),
    ] {
        let mut output = Vec::new();
        let result = Run::new(false).check(&mut header.as_bytes(), &mut output);
        let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(result, outcome, "{report}");
        assert_eq!(report["code"], code, "{report}");
    }
}

#[test]
fn a_partial_write_is_never_retried_as_another_report() {
    #[derive(Default)]
    struct Partial(usize);
    impl Write for Partial {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 += 1;
            if self.0 == 1 {
                Ok(bytes.len().min(1))
            } else {
                Err(io::Error::other("broken output"))
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    // Exercise the success encoder and the failure encoder.
    for mut input in [HEADER.as_bytes(), b"{}\n"] {
        let mut run = Run::new(false);
        let mut output = Partial::default();
        assert_eq!(run.check(&mut input, &mut output), Outcome::InternalError);
        assert_eq!(run.report_panic(&mut output), Outcome::InternalError);
        assert_eq!(run.check(&mut input, &mut output), Outcome::InternalError);
        assert_eq!(output.0, 2);
    }
}

#[test]
fn memory_is_per_run_and_zero_means_unlimited() {
    let check = |args: &[&str], exit| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_kefir"))
            .env(
                "IN",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/binder_value.ndjson"),
            )
            .args(args)
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(exit), "{report}");
        report
    };
    let default = check(&[], 1);
    let zero = check(&["--memory=0"], 1);
    let intel = check(&["--memory=49152"], 1);
    let zen = check(&["--memory=98304"], 1);
    let tiny = check(&["--memory=1"], 2);
    assert_eq!(tiny["code"], "resource.storage");
    assert_eq!(tiny["accounting"]["input_bytes"], "0");
    assert_eq!(zero["resource_profile"], default["resource_profile"]);
    for row in [&intel, &zen, &tiny] {
        assert_eq!(row["build"], default["build"]);
        assert_ne!(row["resource_profile"], default["resource_profile"]);
    }
    assert_ne!(intel["resource_profile"], zen["resource_profile"]);
    for arg in ["", "-1", "+1", "12MiB", "1.5", "4294967296"] {
        assert_eq!(
            check(&[&format!("--memory={arg}")], 3)["code"],
            "input.arguments"
        );
    }
    assert_eq!(
        check(&["--memory=0", "--memory=2"], 3)["code"],
        "input.arguments"
    );
}

#[test]
fn positional_and_comparator_paths_override_arena_input() {
    let path = "tests/prop_fields.ndjson";
    let check = |args: &[&str], exit| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_kefir"))
            .env("IN", "tests/binder_value.ndjson")
            .args(args)
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(exit), "{args:?} {report}");
        report
    };
    for args in [
        &[path][..],
        &["check", path],
        &["--memory=128", "--", path],
        &["check", path, "--proof-threads=1"],
    ] {
        assert_eq!(check(args, 0)["outcome"], "accept");
    }
    check(&["check", "tests/binder_value.ndjson"], 1);
    for args in [
        &["check"][..],
        &[""],
        &["--"],
        &[path, "--"],
        &["--unknown"],
    ] {
        assert_eq!(check(args, 3)["code"], "input.arguments");
    }
    assert_eq!(check(&["--", "--unknown"], 3)["code"], "input.io");
}

#[test]
fn files_have_independent_reports_in_argument_order() {
    let accepted = "tests/prop_fields.ndjson";
    let rejected = "tests/binder_value.ndjson";
    let missing = "tests/nonexistent-export.ndjson";
    for threads in [1, 2, 4] {
        for (files, exit, expected) in [
            (vec![accepted, accepted], 0, vec!["accept", "accept"]),
            #[cfg(target_os = "linux")]
            (
                vec![rejected, "/dev/stdin", accepted],
                1,
                vec!["reject", "accept", "accept"],
            ),
            (vec![rejected, accepted], 1, vec!["reject", "accept"]),
            (
                vec![accepted, rejected, rejected, accepted, accepted],
                1,
                vec!["accept", "reject", "reject", "accept", "accept"],
            ),
            (
                vec![accepted, missing, rejected, accepted],
                3,
                vec!["accept", "input_error", "reject", "accept"],
            ),
        ] {
            let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_kefir"));
            #[cfg(target_os = "linux")]
            if files.contains(&"/dev/stdin") {
                let (pipe, mut writer) = std::io::pipe().unwrap();
                writer.write_all(HEADER.as_bytes()).unwrap();
                command.stdin(pipe);
            }
            let out = command
                .env("IN", missing)
                .arg("check")
                .arg(format!("--proof-threads={threads}"))
                .arg("--")
                .args(files)
                .output()
                .unwrap();
            let reports: Vec<serde_json::Value> = std::str::from_utf8(&out.stdout)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(out.status.code(), Some(exit), "{reports:?}");
            assert_eq!(
                reports
                    .iter()
                    .map(|r| r["outcome"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                expected
            );
            if exit == 3 {
                assert_eq!(reports[1]["code"], "input.io");
            }
        }
    }
}
