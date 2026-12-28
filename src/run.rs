//! Single-use public reader/report owner. Unwinding is caught only by the CLI.
use crate::{
    Outcome, candidate_identity,
    check::environment::validation::stream,
    decode::primitive_decode::Decoder,
    report::failure_envelope::{Detail, Envelope, Frozen, Identities, Location},
    report::report_storage::{self, Storage},
    resource::{
        Budget,
        failure::{FailureOutcome, FailureReport},
    },
};
use std::io::{Read, Write};

pub(crate) mod parallelism;

/// Smallest input that `check_file` pre-scans.
#[cfg(target_os = "linux")]
const PRESCAN_MIN_BYTES: u64 = 640 << 20;

/// Whether production pre-scans a regular file of `bytes` bytes.
#[cfg(target_os = "linux")]
fn prescan_selected(bytes: u64) -> bool {
    bytes >= PRESCAN_MIN_BYTES
}

/// Where release puts its private backing file: the temporary directory.
fn release_directory() -> std::path::PathBuf {
    std::env::temp_dir()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ready,
    Checking,
    Finished,
}
/// Input configuration errors identified by the thin CLI or in-process caller.
#[derive(Clone, Copy)]
pub enum InputError {
    Arguments,
    Io,
}
/// Which declared assumptions a single-use run may attempt to admit.
/// This never authorizes native execution or bypasses declaration validation.
/// Record the selected policy alongside the run; reports contain the complete
/// admitted assumption set, but do not attest the configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AxiomPolicy {
    /// Decline exact `_native` string components. This is a name convention,
    /// not a provenance guarantee or a restriction on `sorryAx`.
    #[default]
    ExcludeNativeMarked,
    /// Check every declared axiom ordinarily and report it as an assumption.
    AllowAllDeclaredAxioms,
}
/// One input, one immutable resource profile and at most one report attempt.
/// A panic propagates to the caller; discard semantic state and call report_panic
/// only from the caller's unwind boundary. Never resume checking after a panic.
pub struct Run {
    budget: Budget,
    buffers: Result<Storage, report_storage::Failure>,
    phase: Phase,
    requested: bool,
    axiom_policy: AxiomPolicy,
    release: bool,
    malformed_literal: bool,
    proof_threads: usize,
}
impl Run {
    fn identities() -> Identities {
        let identities = candidate_identity::CANDIDATE_IDENTITIES;
        Identities(identities)
    }
    /// Reserve report buffers before opening/reading input. A failed bootstrap is
    /// retained for reporting; bootstrap_error must be checked before CLI file IO.
    pub fn new(declarations: bool) -> Self {
        Self::new_with_axiom_policy(declarations, AxiomPolicy::ExcludeNativeMarked)
    }
    /// Construct a run with an explicit, immutable assumption-admission policy.
    /// Validation and complete assumption reporting are mandatory in both modes.
    pub fn new_with_axiom_policy(declarations: bool, axiom_policy: AxiomPolicy) -> Self {
        let mut budget = Budget::new();
        let buffers = Storage::bootstrap(&mut budget);
        Self {
            budget,
            buffers,
            phase: Phase::Ready,
            requested: declarations,
            axiom_policy,
            release: false,
            malformed_literal: false,
            proof_threads: 1,
        }
    }
    /// Opt in to releasing checked proof rows in `check_file`.
    ///
    /// Release keeps each checked theorem's proof rows in a private file in
    /// the temporary directory instead of in memory, which lowers peak memory
    /// on large inputs; ids, charges and results are the same with and
    /// without it. The cost is how storage failures end the run. A failed
    /// write to the file is found before publishing and reported as an
    /// internal failure. A proof row that cannot be read back raises SIGBUS,
    /// whose default action terminates the whole process before `check_file`
    /// returns an outcome or publishes a report; kefir installs no handler. An
    /// embedding that cannot accept that should not opt in. The CLI opts in.
    pub fn with_proof_row_release(mut self) -> Self {
        self.release = true;
        self
    }
    /// Whether `check_file` may release checked proof rows.
    pub fn releases_proof_rows(&self) -> bool {
        self.release
    }
    /// Binary bridge for the optional exit policy. Only a successfully
    /// reported terminal input error can set this bit.
    #[doc(hidden)]
    pub fn malformed_literal(&self) -> bool {
        self.malformed_literal
    }
    fn detail(&self) -> Detail {
        if cfg!(feature = "introspection") && self.requested {
            Detail::Unavailable
        } else {
            Detail::NotRequested
        }
    }
    fn frozen(&self) -> Frozen {
        let p = self.budget.progress();
        let b = self.budget.snapshot();
        Frozen {
            checked_declarations: p.checked_declarations,
            input_bytes: p.input_bytes,
            records: p.records,
            work_charged: b.work_charged,
            peak_live_capacity_bytes: b.peak_live_capacity_bytes,
        }
    }
    fn emit(
        &mut self,
        failure: FailureReport,
        location: Option<Location>,
        kind: Option<&str>,
        output: &mut impl Write,
    ) -> Outcome {
        self.phase = Phase::Finished;
        let envelope = Envelope {
            failure,
            identities: Self::identities(),
            frozen: self.frozen(),
            detail: self.detail(),
            declaration_kind: kind,
            location,
        };
        let result = match &mut self.buffers {
            Ok(storage) => storage.publish_failure(&envelope, &mut self.budget, output),
            Err(bootstrap) => {
                report_storage::attempt(bootstrap.emergency.as_mut(), &envelope, output)
                    .map(|_| failure.outcome)
            }
        };
        match result {
            Some(FailureOutcome::Decline) => Outcome::Decline,
            Some(FailureOutcome::InputError) => Outcome::InputError,
            _ => Outcome::InternalError,
        }
    }
    /// Report a retained bootstrap failure without touching input.
    pub fn bootstrap_error(&mut self, output: &mut impl Write) -> Option<Outcome> {
        if self.phase != Phase::Ready {
            return Some(Outcome::InternalError);
        }
        let error = self.buffers.as_ref().err()?.cause;
        Some(self.emit(error.failure_report(), None, None, output))
    }
    /// Terminal configuration error; an observed internal bootstrap failure wins.
    pub fn input_error(&mut self, error: InputError, output: &mut impl Write) -> Outcome {
        if self.phase != Phase::Ready {
            return Outcome::InternalError;
        }
        let mut failure = FailureReport {
            outcome: FailureOutcome::InputError,
            code: match error {
                InputError::Arguments => "input.arguments",
                InputError::Io => "input.io",
            },
        };
        if let Err(bootstrap) = &self.buffers {
            let report = bootstrap.cause.failure_report();
            if report.outcome == FailureOutcome::InternalError {
                failure = report;
            }
        }
        self.emit(failure, None, None, output)
    }
    /// Read and check the supplied lean4export stream, then publish one report.
    /// Missing support declines. Duplicate-name rejection requires supported EOF.
    ///
    /// Checking runs on one scoped thread with a large reserved stack (pages
    /// are committed only on use): the value kernel recurses
    /// natively and declines before it reaches that thread's stack limit. A
    /// panic on the checking thread resumes on the caller's; a thread that
    /// cannot be created is an internal allocation failure.
    pub fn check(
        &mut self,
        reader: &mut (impl Read + Send),
        output: &mut (impl Write + Send),
    ) -> Outcome {
        self.read(reader, output, parallelism::available(), None)
    }

    fn read(
        &mut self,
        reader: &mut (impl Read + Send),
        output: &mut (impl Write + Send),
        threads: usize,
        hint: Option<crate::syntax::expressions::Hint>,
    ) -> Outcome {
        #[cfg(target_family = "wasm")]
        {
            let _ = threads;
            self.check_here(reader, hint, output)
        }
        #[cfg(not(target_family = "wasm"))]
        self.on_check_thread(output, move |this, output| {
            this.proof_threads = if this.requested { 1 } else { threads };
            this.check_here(reader, hint, output)
        })
    }

    /// Check a file with the CPUs available to this process. Proofs run as soon
    /// as their original declaration frontiers become available.
    /// A regular file starts at byte zero. Other readers start at the current position.
    pub fn check_file(
        &mut self,
        file: &mut std::fs::File,
        output: &mut (impl Write + Send),
    ) -> Outcome {
        self.check_file_workers(file, output, None, false)
    }

    /// Use the same automatic worker selection and stream from the current file position.
    pub fn check_file_single_pass(
        &mut self,
        file: &mut std::fs::File,
        output: &mut (impl Write + Send),
    ) -> Outcome {
        self.check_file_workers(file, output, None, true)
    }

    /// Run `check` on one scoped thread with the checking stack.
    #[cfg(not(target_family = "wasm"))]
    fn on_check_thread<W: Write + Send>(
        &mut self,
        output: &mut W,
        check: impl FnOnce(&mut Self, &mut W) -> Outcome + Send,
    ) -> Outcome {
        let checked = std::thread::scope(|scope| {
            let this = &mut *self;
            let output = &mut *output;
            let thread = std::thread::Builder::new()
                .stack_size(crate::check::environment::kernel::CHECK_STACK)
                .spawn_scoped(scope, move || {
                    #[cfg(feature = "cache-stats")]
                    let _flush = crate::cache_stats::Worker;
                    check(this, output)
                });
            thread
                .ok()
                .map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
        });
        match checked {
            Some(outcome) => outcome,
            None => self.emit(
                FailureReport {
                    outcome: FailureOutcome::InternalError,
                    code: "internal.allocation",
                },
                None,
                None,
                output,
            ),
        }
    }
    /// Pre-scan of a regular file; None selects streaming mode.
    /// The production file-size heuristic skips scan overhead on smaller inputs.
    #[cfg(target_os = "linux")]
    fn prescan(file: &std::fs::File) -> Option<crate::syntax::expressions::Hint> {
        if !prescan_selected(file.metadata().ok()?.len()) {
            return None;
        }
        crate::decode::prescan::scan(file)
    }
    #[cfg(not(target_os = "linux"))]
    fn prescan(_: &std::fs::File) -> Option<crate::syntax::expressions::Hint> {
        None
    }

    /// Largest supported worker limit. The process CPU set caps actual execution.
    pub const MAX_PROOF_THREADS: usize = usize::MAX / 2;

    /// Consume any file or pipe from its current position in one pass.
    /// A single worker drives the same logical proof lanes inline.
    pub fn check_file_parallel(
        &mut self,
        file: &mut std::fs::File,
        output: &mut (impl Write + Send),
        threads: usize,
    ) -> Outcome {
        if threads == 0 || threads > Self::MAX_PROOF_THREADS {
            return self.input_error(InputError::Arguments, output);
        }
        self.check_file_workers(file, output, Some(threads), true)
    }

    fn check_file_workers(
        &mut self,
        file: &mut std::fs::File,
        output: &mut (impl Write + Send),
        requested: Option<usize>,
        single_pass: bool,
    ) -> Outcome {
        use std::io::Seek;
        #[cfg(target_family = "wasm")]
        if requested.is_some_and(|n| n > 1) {
            return self.input_error(InputError::Arguments, output);
        }
        let available = parallelism::available();
        let threads = requested.unwrap_or(available).min(available);
        let regular = file.metadata().is_ok_and(|m| m.is_file());
        if regular && !single_pass && file.rewind().is_err() {
            return self.input_error(InputError::Io, output);
        }
        // Regular readers and their children run in the same bounded pool,
        // even across independent Run instances. A blocking pipe must never
        // occupy the last thread needed to make progress on other inputs.
        if regular
            && !self.requested
            && threads == available
            && threads > 1
            && let Some(pool) = parallelism::pool()
        {
            self.proof_threads = threads;
            return pool.install(|| {
                #[cfg(feature = "cache-stats")]
                let _flush = crate::cache_stats::Worker;
                self.check_here(file, None, output)
            });
        }
        let hint = if regular && !single_pass && self.requested {
            Self::prescan(file)
        } else {
            None
        };
        self.read(file, output, threads, hint)
    }

    fn check_here(
        &mut self,
        reader: &mut impl Read,
        hint: Option<crate::syntax::expressions::Hint>,
        output: &mut impl Write,
    ) -> Outcome {
        let stack_anchor = 0u8;
        if self.phase != Phase::Ready {
            return Outcome::InternalError;
        }
        if let Some(outcome) = self.bootstrap_error(output) {
            return outcome;
        }
        if self.requested && !cfg!(feature = "introspection") {
            return self.input_error(InputError::Arguments, output);
        }
        self.phase = Phase::Checking;
        let mut decoder = match Decoder::new(&mut self.budget) {
            Ok(decoder) => decoder,
            Err(error) => return self.emit(error.failure_report(), None, None, output),
        };
        decoder.set_stack_base(&stack_anchor);
        // One physical thread executes the same reservations, domains and
        // retries inline. Detailed attribution and renumbering require the
        // ordinary declaration owner. Portable targets lack a mapped prefix.
        let schedule = (cfg!(any(
            target_os = "linux",
            all(windows, target_pointer_width = "64")
        )) && !self.requested
            && hint.is_none())
        .then_some(self.proof_threads);
        if schedule.is_some() && decoder.reserve_source(&mut self.budget).is_none() {
            return self.emit(
                crate::resource::ResourceError::Storage.failure_report(),
                None,
                None,
                output,
            );
        }
        if let Some(hint) = hint {
            // A refused reservation leaves the decoder streaming; release
            // needs the opt-in and a disk-backed temporary directory
            let directory = self.release.then(release_directory);
            let _renumbered = decoder.renumber(hint, directory.as_deref());
        }
        let result = stream::check_with_axiom_policy(
            reader,
            &mut decoder,
            &mut self.budget,
            self.axiom_policy,
            schedule,
        );
        if decoder.contradicted() {
            // The optional serial pre-scan disagreed with the bytes read.
            // A contradictory backing store cannot establish any verdict.
            return self.emit(
                crate::resource::ResourceError::Invariant.failure_report(),
                None,
                None,
                output,
            );
        }
        // A failed writeback could have let a released proof row read back
        // stale: publish an internal failure, never the result.
        let malformed_literal = decoder.malformed_literal;
        let intact = decoder.backing_intact();
        drop(decoder); // remaining completion owns only report bytes and flat retirement
        if !intact {
            return self.emit(
                FailureReport {
                    outcome: FailureOutcome::InternalError,
                    code: "internal.invariant",
                },
                None,
                None,
                output,
            );
        }
        match result {
            Ok(complete) => {
                self.phase = Phase::Finished;
                let detail = self.detail();
                let Ok(storage) = &mut self.buffers else {
                    return Outcome::InternalError;
                };
                match storage.publish_acceptance(
                    complete,
                    Self::identities(),
                    detail,
                    &mut self.budget,
                    output,
                ) {
                    Some(0) => Outcome::Accept,
                    Some(1) => Outcome::Reject,
                    Some(2) => Outcome::Decline,
                    _ => Outcome::InternalError,
                }
            }
            Err(stopped) => {
                let location = stopped.record.map(|record| Location {
                    record,
                    declaration: stopped.declaration,
                });
                let failure = stopped.selected();
                let outcome = self.emit(
                    failure,
                    location,
                    stopped.kind.map(|kind| kind.wire()),
                    output,
                );
                self.malformed_literal = malformed_literal
                    && outcome == Outcome::InputError
                    && matches!(failure.code, "input.framing" | "input.field");
                outcome
            }
        }
    }
    /// CLI unwind boundary only. A begun report attempt can never be retried.
    pub fn report_panic(&mut self, output: &mut impl Write) -> Outcome {
        if self.phase == Phase::Finished {
            return Outcome::InternalError;
        }
        self.emit(
            FailureReport {
                outcome: FailureOutcome::InternalError,
                code: "internal.panic",
            },
            None,
            None,
            output,
        )
    }
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static PAUSE_FIRST: std::cell::Cell<Option<std::sync::mpsc::Receiver<()>>> = const { std::cell::Cell::new(None) };
    pub(crate) static LATER_DONE: std::cell::Cell<Option<std::sync::mpsc::Sender<()>>> = const { std::cell::Cell::new(None) };
    pub(crate) static LAST_VERIFIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn proofs_advance_on_an_open_stream_and_late_failure_blocks_publication() {
    use serde_json::json;
    use std::cell::Cell;
    use std::io::{self, Read, Write};
    // No file, seek, size, clock, polling, or EOF until the producer
    // observes progress after two separate stretches of additional input.
    struct Input<'a> {
        rows: &'a [u8],
        eof: &'a Cell<bool>,
        progress: Vec<usize>,
    }
    impl Read for Input<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let verified = LAST_VERIFIED.get();
            if verified > self.progress.last().copied().unwrap_or(0) {
                self.progress.push(verified);
            }
            if self.rows.is_empty() {
                assert!(self.progress.len() >= 2, "{:?}", self.progress);
                self.eof.set(true);
            }
            self.rows.read(buf)
        }
    }
    struct Output<'a>(&'a Cell<bool>, Vec<u8>, bool);
    impl Write for Output<'_> {
        fn write(&mut self, v: &[u8]) -> io::Result<usize> {
            self.2 |= !self.0.get();
            self.1.write(v)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    std::thread::Builder::new().stack_size(crate::check::environment::kernel::CHECK_STACK).spawn(||{
        let mut data=Vec::new();
        let mut emit=|row| writeln!(&mut data,"{row}").unwrap();
        emit(json!({"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0".repeat(40)}}}));
        emit(json!({"ie":0,"sort":0}));
        emit(json!({"in":1,"str":{"pre":0,"str":"P"}}));
        emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}));
        emit(json!({"in":2,"str":{"pre":0,"str":"p"}}));
        emit(json!({"ie":1,"const":{"name":1,"us":[]}}));
        emit(json!({"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":1}}));
        for id in 3..=4098 {
            emit(json!({"in":id,"str":{"pre":1,"str":format!("proof{id}")}}));
            emit(json!({"ie":id-1,"const":{"name":id-1,"us":[]}}));
            emit(json!({"thm":{"all":[id],"levelParams":[],"name":id,"type":1,"value":id-1}}));
        }
        for tail in [b"".as_slice(),b"{malformed}\n",
          b"{\"in\":4099,\"str\":{\"pre\":0,\"str\":\"bad\"}}\n{\"thm\":{\"all\":[4099],\"levelParams\":[],\"name\":4099,\"type\":1,\"value\":0}}\n"] {
            let mut rows=data.clone();
            rows.extend_from_slice(tail);
            // All proofs have the same parent. Stall its first worker until
            // another worker has checked a proof beyond the first 127.
            if parallelism::available() > 1 {
                let (tx, rx) = std::sync::mpsc::channel();
                PAUSE_FIRST.set(Some(rx));
                LATER_DONE.set(Some(tx));
            }
            LAST_VERIFIED.set(0);
            let eof=Cell::new(false);
            let mut input=Input{rows:&rows,eof:&eof,progress:vec![]};
            let mut output=Output(&eof,Vec::new(),false);
            let mut run=Run::new(false);
            run.proof_threads=4;
            let result=run.check_here(&mut input,None,&mut output);
            assert!(LATER_DONE.take().is_none());
            assert!(input.progress.len()>=2,"{:?}",input.progress);
            let report:serde_json::Value=serde_json::from_slice(&output.1).unwrap();
            if tail.starts_with(b"{malformed") {
                assert_eq!(result,Outcome::InputError);
                assert_eq!(report["outcome"],"input_error");
            }else if tail.is_empty() {
                assert_eq!(result, Outcome::Accept);
                assert!(!output.2,"accepted before EOF");
                assert_eq!(LAST_VERIFIED.get(),4096);
                assert!(!output.1.is_empty());
            } else {
                assert!(matches!(result, Outcome::Reject | Outcome::Decline), "{result:?} {report}");
                assert!(!output.1.is_empty());
            }
        }
    }).unwrap().join().unwrap();
}
