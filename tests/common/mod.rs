use serde_json::Value;

// Compare every reported field except the cost of execution, which depends
// on cache residency and how many graphs are live at the same time.
pub fn judgment(bytes: &[u8]) -> Value {
    let mut report: Value = serde_json::from_slice(bytes).unwrap();
    let accounting = report["accounting"].as_object_mut().unwrap();
    for field in ["work_charged", "peak_live_capacity_bytes"] {
        let count = accounting.remove(field).unwrap();
        assert!(count.as_str().unwrap().parse::<u64>().unwrap() > 0);
    }
    report
}

// Compare marginal work on one graph. Worker placement alone can change
// the cost of the common prefix by more than the saving under test.
pub fn work(input: &str, expected: kefir::Outcome) -> u64 {
    use std::io::{Seek, Write};
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "work-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let mut file = std::fs::File::create_new(&path).unwrap();
    file.write_all(input.as_bytes()).unwrap();
    file.rewind().unwrap();
    let mut report = Vec::new();
    let result = kefir::Run::new(false).check_file_parallel(&mut file, &mut report, 1);
    drop(file);
    std::fs::remove_file(path).unwrap();
    assert_eq!(result, expected, "{}", String::from_utf8_lossy(&report));
    let doc: Value = serde_json::from_slice(&report).unwrap();
    doc["accounting"]["work_charged"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}
