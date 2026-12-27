use kefir::{Outcome, Run};
use std::io::{self, Read, Write};

const HEADER: &str = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.2.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
"#;
const UNPAIRED: &[u8] = br#"{"ie":0,"strVal":"\ud800"}"#;
const ODD: &[u8] = br#"{"ie":0,"byteArrayVal":"abc"}"#;

// Split escape sequences, raw UTF-8 and CRLF across reader refills.
struct Split<'a>(&'a [u8]);
impl Read for Split<'_> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let n = dst.len().min(1);
        self.0.read(&mut dst[..n])
    }
}

fn check(input: &[u8], confirmed: bool) {
    let mut run = Run::new(false);
    let mut output = Vec::new();
    let outcome = run.check(&mut Split(input), &mut output);
    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(outcome, Outcome::InputError, "{report}");
    assert_eq!(run.malformed_literal(), confirmed, "{report}");
}

#[test]
fn only_confirm_complete_literal_records_in_format_320() {
    for row in [
        UNPAIRED,
        br#"{"in":1,"str":{"pre":0,"str":"\udfff"}}"#,
        b"{\"ie\":0,\"strVal\":\"\xff\"}",
        ODD,
        br#"{"byteArrayVal":"0A","ie":0}"#,
        br#"{"ie":0,"byteArrayVal":[1,2]}"#,
    ] {
        check(&[HEADER.as_bytes(), row].concat(), true);
    }
    for row in [
        &br#"{"ie":0,"strVal":"\ud800",}"#[..],
        br#"{"ie":0,"strVal":"\ud800","ie":1}"#,
        br#"{"ie":0,"strVal":"\ud800","extra":1}"#,
        br#"{"in":1,"str":[0,"\ud800"]}"#,
        br#"{"in":1,"str":{"pre":7,"str":"\ud834\udd1e"}}"#,
        br#"{"ie":0,"natVal":"-1"}"#,
        br#"{"ie":0,"byteArrayVal":"a","ie":1}"#,
    ] {
        check(&[HEADER.as_bytes(), row].concat(), false);
    }
    let old = HEADER.replace("3.2.0", "3.1.0");
    check(&[old.as_bytes(), UNPAIRED].concat(), false);
    for n in [4096, 4097] {
        let mut row = UNPAIRED.to_vec();
        row.resize(n, b' ');
        check(&[HEADER.as_bytes(), &row, b"\r\n"].concat(), n == 4096);
    }
}

#[test]
fn an_output_error_cannot_authorize_a_different_exit_code() {
    let mut run = Run::new(false);
    let input = [HEADER.as_bytes(), UNPAIRED].concat();
    let mut short = [0u8; 1];
    assert_eq!(
        run.check(&mut input.as_slice(), &mut &mut short[..]),
        Outcome::InternalError
    );
    assert!(!run.malformed_literal());
}

#[test]
fn cli_changes_only_the_exit_code_even_after_a_parallel_restart() {
    use std::{fs, path::Path, process::Command};
    const FLAG: &str = "--reject-malformed-literals";
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("kefir-literal-{}", std::process::id()));
    for (row, expected) in [(UNPAIRED, 1), (ODD, 1), (&b"{}"[..], 3)] {
        let mut file = fs::File::create_new(&path).unwrap();
        file.write_all(HEADER.as_bytes()).unwrap();
        file.write_all(row).unwrap();
        file.write_all(b"\n").unwrap();
        // Trigger the worker threshold with an unread sparse suffix.
        file.set_len(8 << 20).unwrap();
        drop(file);
        let invoke = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_kefir"))
                .env("IN", &path)
                .arg("--proof-threads=2")
                .args(args)
                .output()
                .unwrap()
        };
        let plain = invoke(&[]);
        let flagged = invoke(&[FLAG]);
        let duplicate = invoke(&[FLAG, FLAG]);
        fs::remove_file(&path).unwrap();
        assert_eq!(plain.status.code(), Some(3));
        assert_eq!(flagged.status.code(), Some(expected));
        let report: serde_json::Value = serde_json::from_slice(&flagged.stdout).unwrap();
        assert_eq!(report["outcome"], "input_error");
        assert_eq!(plain.stdout, flagged.stdout);
        assert_eq!(duplicate.status.code(), Some(3));
        let report: serde_json::Value = serde_json::from_slice(&duplicate.stdout).unwrap();
        assert_eq!(report["code"], "input.arguments");
    }
}
