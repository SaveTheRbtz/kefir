#[cfg(any(windows, target_os = "linux"))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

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
    file: Option<std::ffi::OsString>,
    declarations: bool,
    reject_malformed_literals: bool,
    cache_stats: bool,
    proof_threads: Option<usize>,
    memory_mb: Option<u32>,
    policy: AxiomPolicy,
}
fn arguments_from(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Result<Arguments, InputError> {
    let mut flags = Arguments::default();
    let mut policy = None;
    let mut positional_only = false;
    let mut args = args.into_iter().peekable();
    let check = args.next_if(|arg| arg == "check").is_some();
    for arg in args {
        if !positional_only && arg == "--" {
            if flags.file.is_some() {
                return Err(InputError::Arguments);
            }
            positional_only = true;
            continue;
        }
        if positional_only || !arg.as_encoded_bytes().starts_with(b"-") {
            if arg.is_empty() || flags.file.replace(arg).is_some() {
                return Err(InputError::Arguments);
            }
            continue;
        }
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
        } else if let Some(value) = arg.to_str().and_then(|s| s.strip_prefix("--memory=")) {
            let mb = value.parse::<u32>().map_err(|_| InputError::Arguments)?;
            if !value.bytes().all(|b| b.is_ascii_digit()) || flags.memory_mb.replace(mb).is_some() {
                return Err(InputError::Arguments);
            }
        } else if cfg!(feature = "cache-stats") && arg == "--cache-stats" && !flags.cache_stats {
            flags.cache_stats = true;
        } else if arg == "--reject-malformed-literals" && !flags.reject_malformed_literals {
            flags.reject_malformed_literals = true;
        } else if arg == "--axiom-policy=exclude-native-marked" && policy.is_none() {
            policy = Some(AxiomPolicy::ExcludeNativeMarked);
        } else if arg == "--axiom-policy=allow-all-declared-axioms" && policy.is_none() {
            policy = Some(AxiomPolicy::AllowAllDeclaredAxioms);
        } else {
            return Err(InputError::Arguments);
        }
    }
    if (check || positional_only) && flags.file.is_none() {
        return Err(InputError::Arguments);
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

fn run_main() -> i32 {
    // No raw panic payload or attacker-controlled string reaches stderr.
    std::panic::set_hook(Box::new(|_| {}));
    let setup = catch_unwind(|| {
        let arguments = arguments();
        let (declarations, policy, memory) = arguments
            .as_ref()
            .map(|args| {
                (
                    args.declarations,
                    args.policy,
                    args.memory_mb.unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        (Run::with_memory(declarations, policy, memory), arguments)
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
        let Some(path) = args
            .file
            .or_else(|| std::env::var_os("IN").filter(|path| !path.is_empty()))
        else {
            return run.input_error(InputError::Io, &mut output);
        };
        let mut input = match std::fs::File::open(path) {
            Ok(input) => input,
            Err(_) => return run.input_error(InputError::Io, &mut output),
        };
        if let Some(threads) = args.proof_threads {
            run.check_file_parallel(&mut input, &mut output, threads)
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
