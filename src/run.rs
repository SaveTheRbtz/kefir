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

#[cfg(not(target_family = "wasm"))]
mod parallelism;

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

/// A renumbered decode contradicted its pre-scan hint: nothing was
/// published, and the input must be checked again in streaming mode.
struct Restart;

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
        // wasm32-wasip1 has no threads: check on the calling thread,
        // whose linear-memory stack is sized at link time to CHECK_STACK.
        #[cfg(target_family = "wasm")]
        {
            return self.check_streaming(reader, output);
        }
        #[cfg(not(target_family = "wasm"))]
        self.on_check_thread(output, move |this, output| {
            this.check_streaming(reader, output)
        })
    }

    /// Check a file with the CPUs available to this process. Regular files with
    /// enough independent declarations use parallel proofs at their source frontiers.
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

    /// The serial file reader can release checked proof rows on Linux.
    fn check_file_serial(
        &mut self,
        file: &mut std::fs::File,
        output: &mut (impl Write + Send),
    ) -> Outcome {
        #[cfg(target_family = "wasm")]
        {
            return self.check_file_here(file, output);
        }
        #[cfg(not(target_family = "wasm"))]
        self.on_check_thread(output, move |this, output| {
            this.check_file_here(file, output)
        })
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
    fn check_streaming(&mut self, reader: &mut impl Read, output: &mut impl Write) -> Outcome {
        match self.check_here(reader, None, output) {
            Ok(outcome) => outcome,
            Err(Restart) => Outcome::InternalError, // no hint, no contradiction
        }
    }

    fn check_file_here(&mut self, file: &mut std::fs::File, output: &mut impl Write) -> Outcome {
        use std::io::{Seek, SeekFrom};
        if self.phase != Phase::Ready {
            return Outcome::InternalError;
        }
        if let Some(outcome) = self.bootstrap_error(output) {
            return outcome;
        }
        // A regular file is checked from byte zero in either mode (the
        // pre-scan reads at explicit offsets and never moves the position);
        // any other file is read from where it stands, as `check` reads.
        let regular = file.metadata().is_ok_and(|m| m.is_file());
        if regular && file.seek(SeekFrom::Start(0)).is_err() {
            return self.input_error(InputError::Io, output);
        }
        let hint = if regular { Self::prescan(file) } else { None };
        match self.check_here(file, hint, output) {
            Ok(outcome) => outcome,
            Err(Restart) => {
                // Nothing was published. Discard the attempt whole, including
                // its budget, and stream the file from its start.
                let release = self.release;
                *self = Self::new_with_axiom_policy(self.requested, self.axiom_policy);
                self.release = release;
                if file.seek(SeekFrom::Start(0)).is_err() {
                    return self.input_error(InputError::Io, output);
                }
                self.check_streaming(file, output)
            }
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

    /// Largest representable request for two contiguous partitions per worker.
    /// The running team is limited by available CPUs and independent proof jobs.
    pub const MAX_PROOF_THREADS: usize = usize::MAX / 2;

    /// Check a regular file in one pass and verify independent proofs at
    /// their original declaration frontiers. Restart from the caller's file
    /// offset if any proof or diagnostic needs the serial checker.
    ///
    /// A positive request limits the team size. Small inputs,
    /// nonseekable files and detailed reports use the ordinary reader.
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
        let serial = |this: &mut Self, file: &mut std::fs::File, output: &mut _| {
            if single_pass {
                this.check(file, output)
            } else {
                this.check_file_serial(file, output)
            }
        };
        #[cfg(target_family = "wasm")]
        {
            if requested.is_some_and(|n| n > 1) {
                return self.input_error(InputError::Arguments, output);
            }
            serial(self, file, output)
        }
        #[cfg(not(target_family = "wasm"))]
        {
            use std::io::{Seek, SeekFrom};
            const MIN_PARALLEL_BYTES: u64 = 8 << 20;
            if requested == Some(1) || self.requested {
                return serial(self, file, output);
            }
            let Ok(metadata) = file.metadata() else {
                return serial(self, file, output);
            };
            if !metadata.is_file() || metadata.len() < MIN_PARALLEL_BYTES {
                return serial(self, file, output);
            }
            // check_file starts regular files at byte zero. The streaming
            // entry points preserve the caller's current input position.
            let start = if single_pass {
                let Ok(position) = file.stream_position() else {
                    return serial(self, file, output);
                };
                position
            } else {
                if file.rewind().is_err() {
                    return self.input_error(InputError::Io, output);
                }
                0
            };
            if metadata.len().saturating_sub(start) < MIN_PARALLEL_BYTES {
                return serial(self, file, output);
            }
            let available = parallelism::available();
            let threads = requested.map_or(available, |n| n.min(available));
            if threads == 1 {
                return serial(self, file, output);
            }
            self.on_check_thread(output, move |this, output| {
                this.proof_threads = threads;
                match this.check_here(file, None, output) {
                    Ok(outcome) => outcome,
                    Err(Restart) => {
                        let release = this.release;
                        *this = Self::new_with_axiom_policy(this.requested, this.axiom_policy);
                        this.release = release;
                        if !single_pass {
                            return this.check_file_here(file, output);
                        }
                        if file.seek(SeekFrom::Start(start)).is_err() {
                            return this.input_error(InputError::Io, output);
                        }
                        this.check_streaming(file, output)
                    }
                }
            })
        }
    }

    fn check_here(
        &mut self,
        reader: &mut impl Read,
        hint: Option<crate::syntax::expressions::Hint>,
        output: &mut impl Write,
    ) -> Result<Outcome, Restart> {
        let stack_anchor = 0u8;
        if self.phase != Phase::Ready {
            return Ok(Outcome::InternalError);
        }
        if let Some(outcome) = self.bootstrap_error(output) {
            return Ok(outcome);
        }
        if self.requested && !cfg!(feature = "introspection") {
            return Ok(self.input_error(InputError::Arguments, output));
        }
        self.phase = Phase::Checking;
        let mut decoder = match Decoder::new(&mut self.budget) {
            Ok(decoder) => decoder,
            Err(error) => return Ok(self.emit(error.failure_report(), None, None, output)),
        };
        decoder.set_stack_base(&stack_anchor);
        if self.proof_threads > 1 && decoder.reserve_source(&mut self.budget).is_none() {
            return Err(Restart);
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
            self.proof_threads,
        );
        if self.proof_threads > 1 && !matches!(&result,Ok(c) if c.rejection().is_none()) {
            return Err(Restart);
        }
        if decoder.contradicted() {
            return Err(Restart);
        }
        // A failed writeback could have let a released proof row read back
        // stale: publish an internal failure, never the result.
        let malformed_literal = decoder.malformed_literal;
        let intact = decoder.backing_intact();
        drop(decoder); // remaining completion owns only report bytes and flat retirement
        if !intact {
            return Ok(self.emit(
                FailureReport {
                    outcome: FailureOutcome::InternalError,
                    code: "internal.invariant",
                },
                None,
                None,
                output,
            ));
        }
        Ok(match result {
            Ok(complete) => {
                self.phase = Phase::Finished;
                let detail = self.detail();
                let Ok(storage) = &mut self.buffers else {
                    return Ok(Outcome::InternalError);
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
        })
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
    struct Output<'a>(&'a Cell<bool>, Vec<u8>);
    impl Write for Output<'_> {
        fn write(&mut self, v: &[u8]) -> io::Result<usize> {
            assert!(self.0.get(), "premature report");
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
            emit(json!({"in":id,"str":{"pre":0,"str":format!("proof{id}")}}));
            emit(json!({"ie":id-1,"const":{"name":id-1,"us":[]}}));
            emit(json!({"thm":{"all":[id],"levelParams":[],"name":id,"type":1,"value":id-1}}));
        }
        for tail in [b"".as_slice(),b"{malformed}\n",
          b"{\"in\":4099,\"str\":{\"pre\":0,\"str\":\"bad\"}}\n{\"thm\":{\"all\":[4099],\"levelParams\":[],\"name\":4099,\"type\":1,\"value\":0}}\n"] {
            let mut rows=data.clone();
            rows.extend_from_slice(tail);
            // The first worker cannot start its job until another worker has
            // checked the 128th. The writer has to keep publishing throughout.
            let (tx, rx) = std::sync::mpsc::channel();
            PAUSE_FIRST.set(Some(rx));
            LATER_DONE.set(Some(tx));
            LAST_VERIFIED.set(0);
            let eof=Cell::new(false);
            let mut input=Input{rows:&rows,eof:&eof,progress:vec![]};
            let mut output=Output(&eof,Vec::new());
            let mut run=Run::new(false);
            run.proof_threads=4;
            let result=run.check_here(&mut input,None,&mut output);
            assert!(LATER_DONE.take().is_none());
            assert!(input.progress.len()>=2,"{:?}",input.progress);
            if tail.is_empty() {
                assert!(matches!(result,Ok(Outcome::Accept)));
                assert_eq!(LAST_VERIFIED.get(),4096);
                assert!(!output.1.is_empty());
            } else {
                assert!(result.is_err());
                assert!(output.1.is_empty());
            }
        }
    }).unwrap().join().unwrap();
}
