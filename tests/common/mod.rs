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
