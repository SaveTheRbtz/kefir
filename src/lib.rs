//! Independent checking of the supported lean4export subset, with bounded reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Accept,
    Reject,
    Decline,
    InputError,
    InternalError,
}
// Introspection diagnostics must never change an outcome.
// std's eprintln! panics when stderr cannot be written, which would turn a
// verdict into an internal panic. In introspection builds this crate-wide
// shadow writes the same text and ignores write failures. It is defined
// before every module so its textual scope covers the whole crate, and it
// keeps diagnostic source text, which experiment scripts patch by anchor,
// unchanged.
#[cfg(feature = "introspection")]
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

#[cfg(feature = "cache-stats")]
pub mod cache_stats;

// Drop the whole expression in production, including occupancy calculations.
macro_rules! cache_event {
    ($cache:ident, $method:ident($($arg:expr),* $(,)?)) => {
        #[cfg(feature = "cache-stats")]
        $crate::cache_stats::Cache::$cache.$method($($arg),*);
    };
}

// These are ordinary full-key HashMap probes and insertions in every build.
macro_rules! cache_get {
    ($id:ident, $table:expr, $key:expr $(,)?) => {{
        let table = &$table;
        let result = table.get($key);
        cache_event!($id, lookup(result.is_some()));
        result
    }};
}

macro_rules! cache_map_put {
    ($id:ident,$budget:expr,$reserved:expr,$table:expr,$key:expr,$value:expr $(,)?) => {{
        #[cfg(feature = "cache-stats")]
        {
            let (budget, reserved, table, key, value) =
                (&mut *$budget, &mut *$reserved, &mut *$table, $key, $value);
            let old = table.len();
            let result = map_put(budget, reserved, table, key, value);
            if result.is_ok() && table.len() != old {
                $crate::cache_stats::Cache::$id.admit(table.len(), table.capacity(), 0);
            }
            result
        }
        #[cfg(not(feature = "cache-stats"))]
        {
            map_put($budget, $reserved, $table, $key, $value)
        }
    }};
}

mod run;
use resource::profile;
pub use run::{AxiomPolicy, InputError, Run};
#[allow(dead_code, reason = "Only build.rs needs the other manifest domains")]
mod identity;
mod candidate_identity {
    include!(concat!(env!("OUT_DIR"), "/identities.rs"));
}

mod check;
mod decode;
mod report;
mod resource;
mod syntax;
