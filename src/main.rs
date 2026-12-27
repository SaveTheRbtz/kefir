#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    any(target_arch = "x86_64", target_arch = "aarch64"),
))]
mod large_blocks;

use kefir::{AxiomPolicy, InputError, Outcome, Run};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn exit_code(outcome: Outcome) -> i32 {
    match outcome {
        Outcome::Accept => 0,
        Outcome::Reject => 1,
        Outcome::Decline => 2,
        Outcome::InputError | Outcome::InternalError => 3,
    }
}
#[derive(Default)]
struct Arguments {
    declarations: bool,
    reject_malformed_literals: bool,
    single_pass: bool,
    cache_stats: bool,
    proof_threads: Option<usize>,
    policy: AxiomPolicy,
}
fn arguments_from(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Result<Arguments, InputError> {
    let mut flags = Arguments::default();
    let mut policy = None;
    for arg in args {
        if cfg!(feature = "introspection") && arg == "--declarations" && !flags.declarations {
            flags.declarations = true;
        } else if let Some(value) = arg
            .to_str()
            .and_then(|s| s.strip_prefix("--proof-threads="))
        {
            let threads = value.parse::<usize>().map_err(|_| InputError::Arguments)?;
            if !(1..=Run::MAX_PROOF_THREADS).contains(&threads)
                || flags.proof_threads.replace(threads).is_some()
            {
                return Err(InputError::Arguments);
            }
        } else if cfg!(feature = "cache-stats") && arg == "--cache-stats" && !flags.cache_stats {
            flags.cache_stats = true;
        } else if arg == "--reject-malformed-literals" && !flags.reject_malformed_literals {
            flags.reject_malformed_literals = true;
        } else if arg == "--single-pass" && !flags.single_pass {
            flags.single_pass = true;
        } else if arg == "--axiom-policy=exclude-native-marked" && policy.is_none() {
            policy = Some(AxiomPolicy::ExcludeNativeMarked);
        } else if arg == "--axiom-policy=allow-all-declared-axioms" && policy.is_none() {
            policy = Some(AxiomPolicy::AllowAllDeclaredAxioms);
        } else {
            return Err(InputError::Arguments);
        }
    }
    flags.policy = policy.unwrap_or_default();
    Ok(flags)
}
fn arguments() -> Result<Arguments, InputError> {
    arguments_from(std::env::args_os().skip(1))
}
fn main() {
    std::process::exit(run_main());
}

/// Fix glibc's mmap threshold at its initial default and disable
/// its dynamic adjustment, so peak RSS does not depend on which large blocks
/// were freed earlier. Memory layout only: no verdict, charge or report
/// field depends on it, so a failed call (return 0) is ignored.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn pin_glibc_mmap_threshold() {
    use std::os::raw::c_int;
    // glibc `malloc.h`: M_MMAP_THRESHOLD.
    const M_MMAP_THRESHOLD: c_int = -3;
    unsafe extern "C" {
        fn mallopt(param: c_int, value: c_int) -> c_int;
    }
    // SAFETY: `mallopt` is the platform C library's documented tuning call;
    // it takes two integers, retains no pointer and is called once, before
    // any checker thread exists.
    let _ = unsafe { mallopt(M_MMAP_THRESHOLD, 128 * 1024) };
}
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn pin_glibc_mmap_threshold() {}

/// The CLI's run: it opts in to proof-row release, so a storage
/// fault reading a released row can end the process with SIGBUS before any
/// report.
fn new_run(declarations: bool, policy: AxiomPolicy) -> Run {
    Run::new_with_axiom_policy(declarations, policy).with_proof_row_release()
}

fn run_main() -> i32 {
    pin_glibc_mmap_threshold();
    // No raw panic payload or attacker-controlled string reaches stderr.
    std::panic::set_hook(Box::new(|_| {}));
    let setup = catch_unwind(|| {
        let arguments = arguments();
        let (declarations, policy) = arguments
            .as_ref()
            .map(|args| (args.declarations, args.policy))
            .unwrap_or_default();
        (new_run(declarations, policy), arguments)
    });
    let (mut run, arguments) = match setup {
        Ok(setup) => setup,
        // No returned run/buffer exists from which to fabricate a report.
        Err(_) => std::process::exit(3),
    };
    // `Run::check` checks on its own thread, so the writer must be `Send`;
    // the unlocked handle is.
    let reject_literals = arguments
        .as_ref()
        .is_ok_and(|args| args.reject_malformed_literals);
    let mut output = std::io::stdout();
    #[cfg(feature = "cache-stats")]
    let cache_stats = arguments.as_ref().is_ok_and(|args| args.cache_stats);
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let args = match arguments {
            Ok(args) => args,
            Err(error) => return run.input_error(error, &mut output),
        };
        if let Some(outcome) = run.bootstrap_error(&mut output) {
            return outcome;
        }
        let Some(path) = std::env::var_os("IN").filter(|path| !path.is_empty()) else {
            return run.input_error(InputError::Io, &mut output);
        };
        let mut input = match std::fs::File::open(path) {
            Ok(input) => input,
            Err(_) => return run.input_error(InputError::Io, &mut output),
        };
        if let Some(threads) = args.proof_threads {
            run.check_file_parallel(&mut input, &mut output, threads)
        } else if args.single_pass {
            run.check_file_single_pass(&mut input, &mut output)
        } else {
            run.check_file(&mut input, &mut output)
        }
    }))
    .unwrap_or_else(|_| {
        catch_unwind(AssertUnwindSafe(|| run.report_panic(&mut output)))
            .unwrap_or(Outcome::InternalError)
    });
    #[cfg(feature = "cache-stats")]
    if cache_stats {
        let _ = kefir::cache_stats::write(std::io::stderr().lock());
    }
    // Reports have been flushed. Do not run session destructors after publication.
    if reject_literals && outcome == Outcome::InputError && run.malformed_literal() {
        std::process::exit(1);
    }
    std::process::exit(exit_code(outcome));
}
