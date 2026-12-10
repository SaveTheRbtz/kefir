#![cfg(unix)]

use kefir::{Outcome, Run};
use serde_json::{Value, json};
use std::fs::{OpenOptions, remove_file};
use std::io::{Cursor, Seek, SeekFrom, Write};

// Every theorem has a different original proof. Together they cross both the
// file-size and job-count thresholds for multiple verification workers.
fn theorem_chain(forward_reference: bool) -> Vec<u8> {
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
    let padding = "x".repeat(448);
    for name in 3..=2054 {
        emit(json!({"in":name,"str":{"pre":0,"str":format!("t{name}{padding}")}}));
    }
    for name in 3..=2054 {
        // The future name exists, and the future theorem eventually has the
        // right type. At this declaration it is still unavailable.
        let proof = if forward_reference && name == 1030 {
            name + 1
        } else {
            name - 1
        };
        emit(json!({"ie":name-1,"const":{"name":proof,"us":[]}}));
        emit(json!({"thm":{"all":[name],"levelParams":[],"name":name,"type":1,"value":name-1}}));
    }
    assert!(data.len() >= 1 << 20);
    data
}

#[test]
fn parallel_proofs_respect_source_order_and_input_offset() {
    let path = std::env::temp_dir().join(format!("kefir-proof-workers-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    remove_file(path).unwrap();
    let prefix = b"skip these bytes before checking\n";
    for forward_reference in [false, true] {
        let data = theorem_chain(forward_reference);
        let mut output = Vec::new();
        let serial = Run::new(false).check(&mut Cursor::new(&data), &mut output);
        let mut expected: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(serial == Outcome::Accept, !forward_reference);
        assert!(matches!(
            serial,
            Outcome::Accept | Outcome::Reject | Outcome::Decline
        ));
        file.set_len(0).unwrap();
        file.rewind().unwrap();
        file.write_all(prefix).unwrap();
        file.write_all(&data).unwrap();
        for workers in [2, 4] {
            file.seek(SeekFrom::Start(prefix.len() as u64)).unwrap();
            output.clear();
            assert_eq!(
                Run::new(false).check_file_parallel(&mut file, &mut output, workers),
                serial
            );
            let mut actual: Value = serde_json::from_slice(&output).unwrap();
            if !forward_reference {
                // A successful parallel run accounts for its own scratch and
                // work. A serial replay must reproduce the complete ledger.
                for key in ["work_charged", "peak_live_capacity_bytes"] {
                    actual["accounting"].as_object_mut().unwrap().remove(key);
                    expected["accounting"].as_object_mut().unwrap().remove(key);
                }
            }
            assert_eq!(actual, expected);
        }
    }
}
