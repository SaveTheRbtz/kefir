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
    identities: Identities,
    buffers: Result<Storage, report_storage::Failure>,
    phase: Phase,
    requested: bool,
    axiom_policy: AxiomPolicy,
    malformed_literal: bool,
}
impl Run {
    /// Reserve report buffers before opening/reading input. A failed bootstrap is
    /// retained for reporting; bootstrap_error must be checked before CLI file IO.
    pub fn new(declarations: bool) -> Self {
        Self::new_with_axiom_policy(declarations, AxiomPolicy::ExcludeNativeMarked)
    }
    /// Construct a run with an explicit, immutable assumption-admission policy.
    /// Validation and complete assumption reporting are mandatory in both modes.
    pub fn new_with_axiom_policy(declarations: bool, axiom_policy: AxiomPolicy) -> Self {
        Self::with_memory(declarations, axiom_policy, 0)
    }

    /// Set the managed memory limit for this run in MiB. Zero leaves it uncapped.
    pub fn with_memory(declarations: bool, axiom_policy: AxiomPolicy, memory_mb: u32) -> Self {
        let mut identities = candidate_identity::CANDIDATE_IDENTITIES;
        let limit = if memory_mb == 0 {
            crate::profile::DEFAULT_MEMORY
        } else {
            let bytes = u64::from(memory_mb) << 20;
            identities[2] = crate::identity::resource_profile::encode(&mut std::io::sink(), bytes)
                .expect("bounded profile with build-validated keys");
            bytes
        };
        let mut budget = Budget::with_limit(limit);
        let buffers = Storage::bootstrap(&mut budget);
        Self {
            identities: Identities(identities),
            budget,
            buffers,
            phase: Phase::Ready,
            requested: declarations,
            axiom_policy,
            malformed_literal: false,
        }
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
        let (p, b) = self
            .budget
            .conflict()
            .unwrap_or_else(|| (self.budget.progress(), self.budget.snapshot()));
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
            identities: self.identities,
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
        self.read(reader, output, parallelism::available())
    }

    #[cfg(target_family = "wasm")]
    fn read(
        &mut self,
        reader: &mut (impl Read + Send),
        output: &mut (impl Write + Send),
        threads: usize,
    ) -> Outcome {
        self.check_here(reader, output, threads)
    }

    #[cfg(not(target_family = "wasm"))]
    fn read(
        &mut self,
        reader: &mut (impl Read + Send),
        output: &mut (impl Write + Send),
        threads: usize,
    ) -> Outcome {
        let checked = std::thread::scope(|scope| {
            let this = &mut *self;
            let output = &mut *output;
            let thread = std::thread::Builder::new()
                .stack_size(crate::check::environment::kernel::CHECK_STACK)
                .spawn_scoped(scope, move || {
                    #[cfg(feature = "cache-stats")]
                    let _flush = crate::cache_stats::Worker;
                    this.check_here(reader, output, threads)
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

    /// Check a file with the CPUs available to this process. Proofs run as soon
    /// as their original declaration frontiers become available.
    /// A regular file starts at byte zero. Other readers start at the current position.
    pub fn check_file(
        &mut self,
        file: &mut std::fs::File,
        output: &mut (impl Write + Send),
    ) -> Outcome {
        self.check_file_workers(file, output, None)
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
        self.check_file_workers(file, output, Some(threads))
    }

    fn check_file_workers(
        &mut self,
        file: &mut std::fs::File,
        output: &mut (impl Write + Send),
        requested: Option<usize>,
    ) -> Outcome {
        use std::io::Seek;
        #[cfg(target_family = "wasm")]
        if requested.is_some_and(|n| n > 1) {
            return self.input_error(InputError::Arguments, output);
        }
        let available = parallelism::available();
        let threads = requested.unwrap_or(available).min(available);
        let regular = file.metadata().is_ok_and(|m| m.is_file());
        if regular && requested.is_none() && file.rewind().is_err() {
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
            return pool.install(|| {
                #[cfg(feature = "cache-stats")]
                let _flush = crate::cache_stats::Worker;
                self.check_here(file, output, threads)
            });
        }
        self.read(file, output, threads)
    }

    fn check_here(
        &mut self,
        reader: &mut impl Read,
        output: &mut impl Write,
        threads: usize,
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
        // Detailed attribution observes one declaration at a time.
        let schedule = (cfg!(any(
            target_os = "linux",
            all(windows, target_pointer_width = "64")
        )) && !self.requested)
            .then_some(threads);
        let result = stream::check_with_axiom_policy(
            reader,
            &mut decoder,
            &mut self.budget,
            self.axiom_policy,
            schedule,
        );
        let malformed_literal = decoder.malformed_literal;
        drop(decoder); // remaining completion owns only report bytes and flat retirement
        match result {
            Ok(complete) => {
                self.phase = Phase::Finished;
                let detail = self.detail();
                let Ok(storage) = &mut self.buffers else {
                    return Outcome::InternalError;
                };
                match storage.publish_acceptance(
                    complete,
                    self.identities,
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
            // Deliver fewer than 127 proofs at a time. To unblock the
            // first lane, later publications must reach another lane.
            let len = buf.len().min(4096);
            self.rows.read(&mut buf[..len])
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
            let result=run.check_here(&mut input,&mut output,4);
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
