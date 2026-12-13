//! Optional spans for matching long kernel attempts to scheduler records.
//! This module is absent from production builds. Labels are diagnostic only.

use super::{NameId, Names};
use crate::syntax::names::DiagnosticComponent;

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
mod platform {
    pub(super) fn thread() -> Option<u32> {
        let path = std::fs::read_link("/proc/thread-self").ok()?;
        path.file_name()?.to_str()?.parse().ok()
    }

    pub(super) fn stamp() -> Option<u64> {
        unsafe extern "C" {
            fn clock_gettime(clock: i32, ts: *mut [i64; 2]) -> i32;
        }
        let mut ts = [0; 2];
        // SAFETY: CLOCK_MONOTONIC on 64-bit Linux takes a writable timespec
        // of two signed longs. The call retains no pointer. Use the same
        // clock as perf and the runner, without a wall-clock calibration.
        if unsafe { clock_gettime(1, &mut ts) } != 0 {
            return None;
        }
        let [s, ns] = ts;
        u64::try_from(s)
            .ok()?
            .checked_mul(1_000_000_000)?
            .checked_add(ns as u64)
    }
}

#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
mod platform {
    pub(super) fn thread() -> Option<u32> {
        None
    }
    pub(super) fn stamp() -> Option<u64> {
        None
    }
}

thread_local! {
    static TID: Option<u32> = std::env::var_os("KEFIR_PROOF_SPANS").and_then(|_| platform::thread());
}

pub(super) fn start() -> Option<(u32, u64)> {
    let tid = TID.with(|id| *id)?;
    Some((tid, platform::stamp()?))
}

pub(super) fn finish(
    begin: Option<(u32, u64)>,
    kind: &str,
    id: NameId,
    names: &Names,
    before: usize,
    steps: u64,
    ok: bool,
) {
    if let Some((tid, start)) = begin
        && let Some(end) = platform::stamp()
        && end.saturating_sub(start) >= 10_000_000
    {
        // One sampling period. Keep this separate from per-attempt logs.
        let mut buf = [0; 192];
        let label = suffix(names, id, &mut buf);
        eprintln!(
            "PROOF_SPAN {tid} {start} {end} {kind} {} {before} {steps} {ok} {label}",
            id.0
        );
    }
}

// The frozen workers have joined. A retry may spend hours in ordinary
// checking, so identify it before the attempt returns. This annotation
// is for live diagnostics only. ETW supplies the high-resolution clock.
pub(in crate::check::environment) fn repair_span(
    ordinal: u64,
    name: NameId,
    names: &Names,
) -> Option<impl Drop + use<>> {
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Repair(u32);
    impl Drop for Repair {
        fn drop(&mut self) {
            let _ = writeln!(std::io::stderr(), "PROOF_REPAIR {} end", self.0);
        }
    }

    std::env::var_os("KEFIR_PROOF_SPANS")?;
    let start = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis();
    let mut buf = [0; 192];
    let label = suffix(names, name, &mut buf);
    let pid = std::process::id();
    let _ = writeln!(
        std::io::stderr(),
        "PROOF_REPAIR {pid} {start} {ordinal} {label}"
    );
    Some(Repair(pid))
}

// Keep a bounded suffix. Physical name IDs can diverge from the file's
// ordinals, so read the actual frontier while this attempt still owns it.
fn suffix<'a>(names: &Names, mut id: NameId, buf: &'a mut [u8; 192]) -> &'a str {
    let mut pos = buf.len();
    let mut first = true;
    while let Ok(Some((prefix, part))) = names.diagnostic_component(id) {
        let (DiagnosticComponent::String(bytes) | DiagnosticComponent::Number(bytes)) = part;
        if !first {
            pos -= 1;
            buf[pos] = b'.';
        }
        first = false;
        let count = bytes.len().min(pos);
        buf[pos - count..pos].copy_from_slice(&bytes[bytes.len() - count..]);
        pos -= count;
        if pos == 0 {
            break;
        }
        id = prefix;
    }
    // Skip a truncated leading UTF-8 sequence and keep the log on one line.
    while pos < buf.len() && buf[pos] & 0xc0 == 0x80 {
        pos += 1;
    }
    for b in &mut buf[pos..] {
        if b.is_ascii_control() {
            *b = b'?';
        }
    }
    std::str::from_utf8(&buf[pos..]).unwrap_or_default()
}

#[cfg(test)]
#[test]
fn bounded_single_line_labels() {
    use crate::resource::Budget;
    use crate::syntax::names::Component::{Number, String};
    let mut b = Budget::new();
    let mut names = Names::new(&mut b).unwrap();
    let mut buf = [0; 192];
    let root = names
        .append(NameId::ANONYMOUS, String("ab\nc"), &mut b)
        .unwrap();
    let numbered = names.append(root, Number(b"12"), &mut b).unwrap();
    assert_eq!(suffix(&names, numbered, &mut buf), "ab?c.12");
    let text = "λ".repeat(100) + "x";
    let long = names.append(root, String(&text), &mut b).unwrap();
    assert_eq!(suffix(&names, long, &mut buf), "λ".repeat(95) + "x");
}
