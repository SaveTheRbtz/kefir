#[cfg(any(windows, target_os = "linux"))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

use kefir::{AxiomPolicy, InputError, Outcome, Run};
use std::ffi::{OsStr, OsString};
use std::io::Write;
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
    files: Vec<OsString>,
    declarations: bool,
    reject_malformed_literals: bool,
    cache_stats: bool,
    proof_threads: Option<usize>,
    memory_mb: Option<u32>,
    policy: AxiomPolicy,
}
fn arguments_from(args: impl IntoIterator<Item = OsString>) -> Result<Arguments, InputError> {
    let mut flags = Arguments::default();
    let mut policy = None;
    let mut positional_after = None;
    let mut args = args.into_iter().peekable();
    let check = args.next_if(|arg| arg == "check").is_some();
    for arg in args {
        if positional_after.is_none() && arg == "--" {
            positional_after = Some(flags.files.len());
            continue;
        }
        if positional_after.is_some() || !arg.as_encoded_bytes().starts_with(b"-") {
            if arg.is_empty() {
                return Err(InputError::Arguments);
            }
            flags.files.push(arg);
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
                || (cfg!(target_family = "wasm") && threads > 1)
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
    if (check && flags.files.is_empty()) || positional_after == Some(flags.files.len()) {
        return Err(InputError::Arguments);
    }
    flags.policy = policy.unwrap_or_default();
    Ok(flags)
}

impl Arguments {
    fn check(&self, path: Option<&OsStr>, out: &mut (impl Write + Send)) -> i32 {
        let mut run = Run::with_memory(
            self.declarations,
            self.policy,
            self.memory_mb.unwrap_or_default(),
        );
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            if let Some(outcome) = run.bootstrap_error(out) {
                return outcome;
            }
            let Some(mut file) = path.and_then(|p| std::fs::File::open(p).ok()) else {
                return run.input_error(InputError::Io, out);
            };
            run.check_file(&mut file, out)
        }))
        .unwrap_or_else(|_| run.report_panic(out));
        if self.reject_malformed_literals
            && outcome == Outcome::InputError
            && run.malformed_literal()
        {
            1
        } else {
            exit_code(outcome)
        }
    }

    fn run(&self) -> i32 {
        let threads = Run::cli_threads(self.proof_threads);
        let mut stdout = std::io::stdout();
        match self.files.as_slice() {
            [] => return self.check(std::env::var_os("IN").as_deref(), &mut stdout),
            [file] => return self.check(Some(file), &mut stdout),
            _ => {}
        }
        // Each driver waits outside the shared pool while its reader and
        // proofs execute there. Never wait for a pipe or stdout on a worker.
        let mut reports = vec![(3, Vec::new()); self.files.len()];
        let pending = std::sync::Mutex::new(self.files.iter().zip(&mut reports));
        let drive = || loop {
            let Some((path, (status, out))) = pending.lock().unwrap().next() else {
                break;
            };
            *status = self.check(Some(path), out);
        };
        std::thread::scope(|scope| {
            for _ in 1..threads.min(self.files.len()) {
                if std::thread::Builder::new()
                    .spawn_scoped(scope, drive)
                    .is_err()
                {
                    break;
                }
            }
            drive();
        });
        let mut status = 0;
        for (code, report) in reports {
            if report.is_empty() || stdout.write_all(&report).is_err() {
                return 3;
            }
            status = status.max(code);
        }
        if stdout.flush().is_err() { 3 } else { status }
    }
}

fn main() {
    // No raw panic payload or attacker-controlled string reaches stderr.
    std::panic::set_hook(Box::new(|_| {}));
    let status = catch_unwind(|| {
        let args = match arguments_from(std::env::args_os().skip(1)) {
            Ok(args) => args,
            Err(error) => {
                return exit_code(Run::new(false).input_error(error, &mut std::io::stdout()));
            }
        };
        let status = args.run();
        #[cfg(feature = "cache-stats")]
        if args.cache_stats {
            let _ = kefir::cache_stats::write(std::io::stderr().lock());
        }
        status
    });
    std::process::exit(status.unwrap_or(3));
}
