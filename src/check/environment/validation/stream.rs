//! Acceptance at EOF and first justified rejection.
use super::{Admission, State};
use crate::decode::primitive_decode::{
    DeclarationKind, Decoder, Item,
    declarations::Kind,
    stream::{Failure, Next, Stream, diagnostic::Mapped},
};
use crate::resource::{
    Budget, ResourceError,
    failure::{FailureOutcome, FailureReport},
};
use std::io::Read;

fn priority(report: FailureReport) -> u8 {
    match report.outcome {
        FailureOutcome::InternalError => 3,
        FailureOutcome::InputError => 2,
        FailureOutcome::Decline => 1,
    }
}

fn mapped_report(cause: &Mapped<FailureReport>) -> FailureReport {
    match cause {
        Mapped::Decoder(facts) => facts.selected().report,
        Mapped::Consumer(report) => *report,
    }
}

#[cfg(feature = "introspection")]
fn stream_cleanup_selected(
    result: Option<&Mapped<FailureReport>>,
    cleanup: Option<ResourceError>,
) -> bool {
    cleanup.is_some_and(|error| {
        result.is_none_or(|cause| priority(error.failure_report()) > priority(mapped_report(cause)))
    })
}

#[cfg(feature = "introspection")]
fn capture(
    budget: &mut Budget,
    syntax: (
        &crate::syntax::names::Names,
        &crate::syntax::levels::Levels,
        &crate::syntax::expressions::Expressions,
    ),
    rules: &[crate::report::failure_snapshot::Rule],
    invariant: Option<crate::report::failure_snapshot::InvariantEvidence<'_>>,
) {
    use crate::check::diagnostic::Sources;
    use crate::report::failure_snapshot::{Capture, Snapshot};
    if budget.failure_snapshot().is_some() {
        return;
    }
    let (names, levels, expressions) = syntax;
    budget.capture_failure(Snapshot::capture(Capture {
        declaration: None,
        rules,
        identities: &[],
        invariant,

        mismatch: None,
        sources: Sources {
            expressions,
            levels,
            names,
            locals: None,
        },
    }));
}

/// Reporting-only ownership. All template handles are inaccessible; this token
/// may outlive the decoder because its report data are owned bytes and counts.
/// Retire with the originating budget, or discard the entire run and ledger.
pub(crate) struct Complete {
    state: State,
    records: u64,
    input_bytes: u64,
    rejection: Option<Rejection>,
}
/// A justified supported declaration failure observed at the earliest failing declaration.
/// Only this stream owner constructs it, and successful record validation and cleanup expose it.
#[derive(Clone, Copy)]
pub(crate) struct Rejection {
    record: std::num::NonZeroU64,
    declaration: std::num::NonZeroU64,
    kind: DeclarationKind,
}
impl Rejection {
    pub(crate) fn location(self) -> crate::report::failure_envelope::Location {
        crate::report::failure_envelope::Location {
            record: self.record,
            declaration: Some(self.declaration),
        }
    }
    pub(crate) fn kind(self) -> &'static str {
        self.kind.wire()
    }
}
// Includes the exact Nat.div/Nat.mod frontiers.
#[cfg(target_pointer_width = "64")]
const _: [(); 40 + std::mem::size_of::<State>()] = [(); std::mem::size_of::<Complete>()];
impl Complete {
    pub(crate) fn rejection(&self) -> Option<Rejection> {
        self.rejection
    }
    pub(crate) fn records(&self) -> u64 {
        self.records
    }
    pub(crate) fn input_bytes(&self) -> u64 {
        self.input_bytes
    }
    pub(crate) fn checked(&self) -> u64 {
        self.state.checked
    }
    pub(crate) fn axioms(&self) -> &[u8] {
        self.state.axioms.encoded()
    }
    pub(crate) fn retire(self, budget: &mut Budget) -> Result<(), ResourceError> {
        self.state.retire(budget)
    }
}
/// Original observations survive cleanup selection. Counts are a diagnostic
/// prefix, never evidence that an unread suffix was valid or supported.
#[derive(Debug)]
pub(crate) struct Stopped {
    pub cause: Mapped<FailureReport>,
    pub stream_cleanup: Option<ResourceError>,
    pub state_cleanup: Option<ResourceError>,
    pub checked: u64,
    pub records: u64,
    pub input_bytes: u64,
    pub record: Option<std::num::NonZeroU64>,
    pub declaration: Option<std::num::NonZeroU64>,
    pub kind: Option<DeclarationKind>,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Stopped>() <= 128);
impl Stopped {
    fn new(cause: Mapped<FailureReport>) -> Self {
        Self {
            cause,
            stream_cleanup: None,
            state_cleanup: None,
            checked: 0,
            records: 0,
            input_bytes: 0,
            record: None,
            declaration: None,
            kind: None,
        }
    }
    pub(crate) fn selected(&self) -> FailureReport {
        let mut selected = mapped_report(&self.cause);
        for error in [self.stream_cleanup, self.state_cleanup]
            .into_iter()
            .flatten()
        {
            let report = error.failure_report();
            if priority(report) > priority(selected) {
                selected = report;
            }
        }
        selected
    }
}
pub(crate) fn check_with_axiom_policy<R: Read>(
    reader: &mut R,
    decoder: &mut Decoder,
    budget: &mut Budget,
    axiom_policy: crate::AxiomPolicy,
    schedule: Option<usize>,
) -> Result<Complete, Stopped> {
    let mut state = match State::new(budget) {
        Ok(state) => state,
        Err(error) => {
            #[cfg(feature = "introspection")]
            budget.capture_failure(crate::report::failure_snapshot::Snapshot::rule_invariant(
                crate::report::failure_snapshot::Rule::Setup,
                (error == ResourceError::Invariant)
                    .then_some(crate::report::failure_snapshot::Invariant::Unavailable),
            ));
            return Err(Stopped::new(Mapped::Consumer(error.failure_report())));
        }
    };
    let mut stream = match Stream::<_, FailureReport>::new(reader, decoder, budget) {
        Ok(stream) => stream,
        Err(error) => {
            #[cfg(feature = "introspection")]
            capture(
                budget,
                decoder.syntax(),
                &[crate::report::failure_snapshot::Rule::Setup],
                matches!(
                    error,
                    crate::decode::framing::FrameError::Resource(ResourceError::Invariant)
                )
                .then_some(crate::report::failure_snapshot::InvariantEvidence {
                    invariant: crate::report::failure_snapshot::Invariant::Unavailable,
                    values: &[],
                }),
            );
            let mut stopped = Stopped::new(Failure::<FailureReport>::Framing(error).facts());
            #[cfg(feature = "introspection")]
            let selected_before_cleanup = stopped.selected();
            stopped.state_cleanup = state.retire(budget).err();
            #[cfg(feature = "introspection")]
            if stopped.selected() != selected_before_cleanup {
                budget.replace_failure(crate::report::failure_snapshot::Snapshot::rule_invariant(
                    crate::report::failure_snapshot::Rule::Cleanup,
                    Some(crate::report::failure_snapshot::Invariant::Cleanup),
                ));
            }
            return Err(stopped);
        }
    };
    // Only this invocation can see provisional entries. Its caller publishes a
    // result after resolving all preceding obligations in source order.
    let mut attempted = 0u64;
    let mut rejection = None;
    let mut kind = None;
    budget.switch_bucket(crate::resource::Bucket::Input);
    #[cfg(feature = "cache-stats")]
    let reader = crate::cache_stats::scheduler::Reader::start();
    let mut limited = None;
    let team = crate::run::parallelism::team(schedule.unwrap_or(1), &mut limited);
    let threads = team.map_or(1, |pool| pool.current_num_threads());
    let (mut result, resolved, retained_cleanup) = loop {
        let mut pending = schedule
            .map(|_| super::super::frozen::Pending::since(stream.decoder().syntax().2.len()));
        let mut pipeline = super::super::frozen::Pipeline::default();
        let result = crate::run::parallelism::scope(team, |scope| {
            #[cfg(feature = "cache-stats")]
            let _admission = crate::cache_stats::scheduler::Reader::admitting(scope.is_some());
            let invariant = || ResourceError::Invariant.failure_report();
            let result = loop {
                // This is evidence for this callback only, never the preceding record.
                kind = None;
                stream.skip_syntax(budget);
                if pipeline.has_pending() && stream.may_read() {
                    pipeline
                        .dispatch(
                            scope,
                            pending.as_mut(),
                            &mut state.environment,
                            stream.decoder(),
                        )
                        .ok_or_else(|| Mapped::Consumer(invariant()))?;
                }
                // Join before another read. Earlier jobs still decide the
                // verdict, and a storage pause can resume this decoder.
                if budget.draining() {
                    break Ok(true);
                }
                let next = stream.next(budget, |item, decoder, budget| {
                    // Publish before opening a private stage. A failing stage
                    // cannot be included in a snapshot for earlier judgments.
                    if matches!(&item, Item::Quotient(_) | Item::Inductive(_))
                        || matches!(&item, Item::Declaration(r) if r.safety == super::Safety::Unsafe)
                    {
                        pipeline
                            .dispatch(scope, pending.as_mut(), &mut state.environment, decoder)
                            .ok_or_else(invariant)?;
                    }
                    let declaration_kind = match &item {
                        Item::Declaration(request) => Some(match request.kind {
                            Kind::Axiom => DeclarationKind::Axiom,
                            Kind::Definition => DeclarationKind::Definition,
                            Kind::Theorem => DeclarationKind::Theorem,
                            Kind::Opaque => DeclarationKind::Opaque,
                        }),
                        Item::Inductive(_) => Some(DeclarationKind::Inductive),
                        Item::Quotient(_) => Some(DeclarationKind::Quotient),
                        Item::Syntax => None,
                    };
                    if let Some(declaration_kind) = declaration_kind {
                        attempted = attempted
                            .checked_add(1)
                            .ok_or_else(|| ResourceError::Counter.failure_report())?;
                        kind = Some(declaration_kind);
                        let admission = match item {
                            Item::Declaration(request) => state.check_with_axiom_policy(
                                &request,
                                attempted,
                                decoder,
                                budget,
                                axiom_policy,
                                pending.as_mut(),
                            )?,
                            Item::Inductive(request) => {
                                state.check_inductive(&request, attempted, decoder, budget)?
                            }
                            Item::Quotient(request) => {
                                state.check_quotient(&request, attempted, decoder, budget)?
                            }
                            Item::Syntax => return Err(ResourceError::Invariant.failure_report()),
                        };
                        if admission == Admission::Installed
                            && let Some(jobs) = pending.as_mut()
                        {
                            pipeline
                                .offer(jobs, budget, threads)
                                .ok_or_else(super::unsupported)?;
                        }
                        if admission != Admission::Installed {
                            rejection = Some(Rejection {
                                record: std::num::NonZeroU64::new(budget.progress().records)
                                    .ok_or_else(|| ResourceError::Invariant.failure_report())?,
                                declaration: std::num::NonZeroU64::new(attempted)
                                    .ok_or_else(|| ResourceError::Counter.failure_report())?,
                                kind: declaration_kind,
                            });
                        }
                    }
                    Ok(())
                });
                match next {
                    Ok(Next::End) => break Ok(false),
                    Ok(Next::Item(())) if rejection.is_some() => break Ok(false),
                    Ok(Next::Header | Next::Item(())) => {}
                    Err(error) => {
                        #[cfg(feature = "introspection")]
                        if !matches!(error, Failure::Consumer(_)) {
                            capture(
                                budget,
                                stream.diagnostic_syntax(),
                                &[crate::report::failure_snapshot::Rule::Decode],
                                None,
                            );
                        }
                        break Err(error.facts());
                    }
                }
            };
            // A malformed line or a rejected declaration may end the stream
            // before the next read. Earlier proofs still decide precedence.
            pipeline
                .dispatch(
                    scope,
                    pending.as_mut(),
                    &mut state.environment,
                    stream.decoder(),
                )
                .ok_or_else(|| Mapped::Consumer(invariant()))?;
            result
        });
        let retained = state.retire_retention(budget);
        let resolved = match pending {
            Some(jobs) => {
                let all_published = pipeline.complete(&jobs);
                match pipeline.finish(jobs, &state.environment, stream.decoder(), budget, team) {
                    Some(None) if !all_published && result.is_ok() && rejection.is_none() => None,
                    x => x,
                }
            }
            None => Some(None),
        };
        match (result, resolved, retained) {
            (Ok(true), Some(None), Ok(())) if budget.conflict().is_none() => continue,
            (result, resolved, cleanup) => break (result.map(drop), resolved, cleanup),
        }
    };
    #[cfg(feature = "cache-stats")]
    drop(reader);
    let mut records = stream.decoded_records();
    let mut input_bytes = stream.admitted_bytes();
    let mut record = stream.failure_record();
    // Retire on every terminal path, including an early justified negative.
    // Evaluate both cleanups before choosing their error; neither can be skipped.
    let stream_cleanup = stream.retire(budget);
    let cleanup = super::super::kernel::select_cleanup([retained_cleanup, stream_cleanup]).err();
    // Neither a later decoder error nor a provisional rejection can mask
    // an earlier failed proof. The prefix counts belong to the original
    // declaration. Work and storage include the attempted speculation.
    match resolved {
        Some(None) => {}
        Some(Some(problem))
            if result
                .as_ref()
                .err()
                .is_none_or(|e| mapped_report(e).outcome != FailureOutcome::InternalError) =>
        {
            attempted = problem.ordinal;
            state.checked = attempted - 1;
            records = problem.record;
            input_bytes = problem.bytes;
            record = std::num::NonZeroU64::new(records);
            kind = Some(problem.kind);
            budget.checked_declarations(state.checked);
            budget.decoded_records(records);
            budget.admitted_input(input_bytes);
            rejection = None;
            if let Some(error) = problem.error {
                result = Err(Mapped::Consumer(error));
            } else {
                result = Ok(());
                rejection = Some(Rejection {
                    record: record.expect("published record"),
                    declaration: std::num::NonZeroU64::new(attempted).expect("published ordinal"),
                    kind: problem.kind,
                });
            }
        }
        Some(Some(_)) => {}
        _ => result = Err(Mapped::Consumer(ResourceError::Invariant.failure_report())),
    }
    // Aggregate exhaustion has no unique failing job. Report the last
    // fully verified interval and preserve internal errors.
    if let Some((prefix, _)) = budget.conflict()
        && result
            .as_ref()
            .err()
            .is_none_or(|e| mapped_report(e).outcome != FailureOutcome::InternalError)
    {
        state.checked = prefix.checked_declarations;
        records = prefix.records;
        input_bytes = prefix.input_bytes;
        record = None;
        kind = None;
        result = Err(Mapped::Consumer(crate::resource::failure::CONCURRENT));
    }
    let result_cause = result.err();
    #[cfg(feature = "introspection")]
    let cleanup_supplies_selected = stream_cleanup_selected(result_cause.as_ref(), cleanup);
    let cause = result_cause
        .or_else(|| cleanup.map(|e| Mapped::Consumer(e.failure_report())))
        .or_else(|| {
            if rejection.is_none() {
                state.prefix().err().map(Mapped::Consumer)
            } else {
                None
            }
        });
    if let Some(cause) = cause {
        let mut stopped = Stopped::new(cause);
        #[cfg(feature = "introspection")]
        let selected_before_cleanup = stopped.selected();
        stopped.checked = state.checked;
        stopped.records = records;
        stopped.input_bytes = input_bytes;
        stopped.record = record;
        stopped.declaration = kind.and_then(|_| std::num::NonZeroU64::new(attempted));
        stopped.kind = kind.or_else(|| match cause {
            Mapped::Decoder(facts) => facts.selected().declaration_kind,
            Mapped::Consumer(_) => None,
        });
        stopped.stream_cleanup = cleanup;
        stopped.state_cleanup = state.retire(budget).err();
        #[cfg(feature = "introspection")]
        if cleanup_supplies_selected || stopped.selected() != selected_before_cleanup {
            budget.replace_failure(crate::report::failure_snapshot::Snapshot::rule_invariant(
                crate::report::failure_snapshot::Rule::Cleanup,
                Some(crate::report::failure_snapshot::Invariant::Cleanup),
            ));
        }
        return Err(stopped);
    }
    // Only EOF or a fully validated record with a justified negative reaches here; stream storage
    // retired. A negative owner remains poisoned and can only report that negative;
    // otherwise the state passed prefix validation. No semantic handles escape.
    Ok(Complete {
        state,
        records,
        input_bytes,
        rejection,
    })
}

#[cfg(all(test, not(target_family = "wasm")))]
pub(in crate::check::environment) fn with_theorem_fixture<T>(
    input: &str,
    check: impl Fn(
        &super::Environment<'_>,
        &super::Request<'_>,
        &super::Scope<'_>,
        &Decoder,
        &mut Budget,
    ) -> T,
) -> T {
    use crate::check::environment::normalization::{Mode, Scope};
    use std::io::Cursor;

    let mut reader = Cursor::new(input);
    let mut b = Budget::new();
    let mut decoder = Decoder::new(&mut b).unwrap();
    let mut state = State::new(&mut b).unwrap();
    let mut stream = Stream::<_, FailureReport>::new(&mut reader, &mut decoder, &mut b)
        .ok()
        .unwrap();
    let mut ordinal = 0;
    let mut verdict = None;
    while verdict.is_none() {
        let next = stream.next(&mut b, |item, decoder, b| {
            if matches!(item, Item::Syntax) {
                return Ok(());
            }
            ordinal += 1;
            let admission = match item {
                Item::Declaration(r) if r.kind == Kind::Theorem => {
                    let syntax = decoder.syntax();
                    let scope = Scope {
                        formation: None,
                        parameters: r.parameters,
                        before: state.environment.len(),
                        mode: Mode::Safe,
                        expression_end: syntax.2.len(),
                        level_end: syntax.1.len(),
                    };
                    verdict = Some(check(&state.environment, &r, &scope, decoder, b));
                    return Ok(());
                }
                Item::Declaration(r) => state.check_with_axiom_policy(
                    &r,
                    ordinal,
                    decoder,
                    b,
                    crate::AxiomPolicy::ExcludeNativeMarked,
                    None,
                )?,
                Item::Inductive(r) => state.check_inductive(&r, ordinal, decoder, b)?,
                Item::Quotient(r) => state.check_quotient(&r, ordinal, decoder, b)?,
                _ => unreachable!(),
            };
            assert!(admission == Admission::Installed);
            Ok(())
        });
        assert!(matches!(next, Ok(Next::Header | Next::Item(()))));
    }
    verdict.unwrap()
}

#[cfg(all(
    test,
    any(target_os = "linux", all(windows, target_pointer_width = "64"))
))]
mod pressure {
    use super::super::super::frozen::{Pending, Pipeline};
    use super::*;
    const INPUT: &[u8] = br#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"ns"}}
{"in":2,"str":{"pre":1,"str":"a"}}
{"in":3,"str":{"pre":1,"str":"b"}}
{"ie":0,"sort":0}
{"ie":1,"bvar":0}
{"ie":2,"forallE":{"binderInfo":"default","name":0,"type":0,"body":0}}
{"ie":3,"lam":{"binderInfo":"default","name":0,"type":0,"body":1}}
{"def":{"all":[2],"hints":"abbrev","levelParams":[],"name":2,"safety":"safe","type":2,"value":3}}
{"ie":4,"lam":{"binderInfo":"default","name":0,"type":0,"body":1}}
{"def":{"all":[3],"hints":"abbrev","levelParams":[],"name":3,"safety":"safe","type":2,"value":4}}
"#;

    #[test]
    fn a_storage_pause_keeps_the_decoder_and_resumes_the_same_stream() {
        std::thread::Builder::new()
            .stack_size(crate::check::environment::kernel::CHECK_STACK)
            .spawn(check_split_input)
            .unwrap()
            .join()
            .unwrap();
    }

    fn check_split_input() {
        // Make the first proof run inline before reading the second chunk.
        // A byte below its normal peak forces cache retirement. With the
        // graph released it fits, and the reader must continue where it left off.
        let mut prefix = std::str::from_utf8(INPUT)
            .unwrap()
            .split_once(r#"{"def""#)
            .unwrap()
            .0
            .to_owned();
        let mut arg = 1;
        for i in 4..1028 {
            prefix.push_str(&format!(
                "{{\"ie\":{i},\"app\":{{\"fn\":3,\"arg\":{arg}}}}}\n"
            ));
            arg = i;
        }
        prefix.push_str(
            r#"{"ie":1028,"lam":{"binderInfo":"default","name":0,"type":0,"body":1027}}
{"def":{"all":[2],"hints":"abbrev","levelParams":[],"name":2,"safety":"safe","type":2,"value":1028}}
"#,
        );
        let rest = r#"{"def":{"all":[3],"hints":"abbrev","levelParams":[],"name":3,"safety":"safe","type":2,"value":3}}
"#;
        let check = |b: &mut Budget, rest: &[u8]| {
            let mut decoder = Decoder::new(b).unwrap();
            check_with_axiom_policy(
                &mut prefix.as_bytes().chain(rest),
                &mut decoder,
                b,
                crate::AxiomPolicy::default(),
                Some(1),
            )
        };
        let mut base = Budget::new();
        assert_eq!(check(&mut base, &[]).unwrap().checked(), 1);
        let mut limited = Budget::new();
        let available = base.snapshot().peak_live_capacity_bytes - 1;
        limited
            .reserve(limited.remaining_storage() - available)
            .unwrap();
        let completed = check(&mut limited, rest.as_bytes()).unwrap();
        assert_eq!(completed.checked(), 2);
        assert!(completed.rejection().is_none());
        assert_eq!(completed.input_bytes(), (prefix.len() + rest.len()) as u64);
        assert_eq!(crate::run::LAST_VERIFIED.get(), 1);
        assert!(!limited.deferred());

        // If the proof cannot fit even alone, the shortage belongs to
        // this declaration. It is no longer a concurrent reservation.
        let mut short = Budget::new();
        let peak = limited.snapshot().peak_live_capacity_bytes;
        let used = available - (limited.storage_limit() - peak);
        short.reserve(short.remaining_storage() - used + 1).unwrap();
        let failure = check(&mut short, rest.as_bytes()).err().unwrap();
        assert_eq!(failure.selected(), ResourceError::Storage.failure_report());
        assert_eq!(failure.declaration.unwrap().get(), 1);
        assert_eq!(failure.checked, 0);
        assert!(short.conflict().is_none());
    }

    #[test]
    fn failed_proof_stops_before_the_next_read() {
        let invalid = std::str::from_utf8(INPUT)
            .unwrap()
            .replace(r#""body":1"#, r#""body":0"#);
        let mut tail = &b"{unread}\n"[..];
        let mut b = Budget::new();
        let mut decoder = Decoder::new(&mut b).unwrap();
        let done = check_with_axiom_policy(
            &mut invalid.as_bytes().chain(&mut tail),
            &mut decoder,
            &mut b,
            crate::AxiomPolicy::default(),
            Some(1),
        )
        .unwrap();
        assert_eq!(done.rejection().unwrap().declaration.get(), 1);
        assert_eq!(tail, b"{unread}\n");
    }

    #[test]
    fn shared_exhaustion_has_no_racing_declaration_location() {
        let run = |b: &mut Budget, threads| {
            let mut decoder = Decoder::new(b).unwrap();
            check_with_axiom_policy(
                &mut &INPUT[..],
                &mut decoder,
                b,
                crate::AxiomPolicy::default(),
                Some(threads),
            )
        };
        let mut b = Budget::new();
        assert_eq!(run(&mut b, 1).unwrap().checked(), 2);
        let work = b.snapshot().work_charged;

        let mut exact = Budget::new();
        exact.charge_work(exact.remaining_work() - work).unwrap();
        let completed = run(&mut exact, 1).unwrap();
        assert_eq!(completed.checked(), 2);
        assert!(completed.rejection().is_none());
        assert_eq!(exact.remaining_work(), 0);
        assert_eq!(exact.conflict(), None);

        let decline = |threads, allowance| {
            let mut short = Budget::new();
            let spent = short.remaining_work() - allowance;
            short.charge_work(spent).unwrap();
            let stopped = run(&mut short, threads).err().unwrap();
            assert_eq!(stopped.selected(), crate::resource::failure::CONCURRENT);
            assert_eq!(stopped.checked, 0);
            assert!(
                stopped.record.is_none() && stopped.declaration.is_none() && stopped.kind.is_none()
            );
            short.conflict().unwrap().1.work_charged - spent
        };
        // Only the single-worker run tests the one-unit boundary.
        // Leave the parallel runs no work after serial admission.
        let admission = decline(1, work - 1);
        for threads in [2, 4] {
            decline(threads, admission);
        }
    }

    // Leave the first proof without scratch, then allow its successor to finish.
    // Force its cache out. Resolution may check the first proof exactly once,
    // and trying to verify the already completed second slot would be an error.
    #[test]
    fn eviction_keeps_verified_jobs_and_resolves_the_earliest_gap() {
        // Force either one gap or two. Two gaps may run together. A
        // later rejection must never shadow an earlier one.
        let invalid = std::str::from_utf8(INPUT)
            .unwrap()
            .replace(r#""body":1"#, r#""body":0"#);
        let mut limited = None;
        let team = crate::run::parallelism::team(3, &mut limited);
        for (input, gaps, rejected) in [
            (INPUT, 0, false),
            (INPUT, 1, false),
            (INPUT, 2, false),
            (invalid.as_bytes(), 1, true),
            (invalid.as_bytes(), 2, true),
        ] {
            let mut b = Budget::new();
            let mut state = State::new(&mut b).unwrap();
            let mut decoder = Decoder::new(&mut b).unwrap();
            let mut reader = input;
            let mut stream = Stream::<_, FailureReport>::new(&mut reader, &mut decoder, &mut b)
                .ok()
                .unwrap();
            let mut pending = Pending::default();
            let mut pipeline = Pipeline::default();
            let mut ordinal = 0;
            while ordinal < 2 {
                let next = stream.next(&mut b, |item, decoder, b| {
                    let Item::Declaration(r) = item else {
                        return Ok(());
                    };
                    ordinal += 1;
                    assert!(
                        state.check_with_axiom_policy(
                            &r,
                            ordinal,
                            decoder,
                            b,
                            crate::AxiomPolicy::default(),
                            Some(&mut pending)
                        )? == Admission::Installed
                    );
                    pipeline.offer(&pending, b, 2).unwrap();
                    let hold = if ordinal <= gaps {
                        b.remaining_storage()
                    } else {
                        0
                    };
                    b.reserve(hold).unwrap();
                    pipeline
                        .dispatch(None, Some(&mut pending), &mut state.environment, decoder)
                        .unwrap();
                    b.release(hold).unwrap();
                    assert_eq!(b.deferred(), gaps != 0);
                    assert_eq!(b.draining(), gaps != 0 || rejected);
                    let before = pending.verified_prefix();
                    assert_eq!(before, if gaps != 0 { 0 } else { ordinal as usize });
                    // Occupy the complete shared pool between declarations.
                    let free = b.remaining_storage();
                    b.reserve(free).unwrap();
                    b.release(free).unwrap();
                    assert_eq!(pending.verified_prefix(), before);
                    Ok(())
                });
                assert!(matches!(next, Ok(Next::Header | Next::Item(()))));
            }
            stream.retire(&mut b).unwrap();
            let problem = pipeline
                .finish(pending, &state.environment, &decoder, &mut b, team)
                .unwrap();
            assert_eq!(
                problem.map(|p| (p.ordinal, p.error)),
                rejected.then_some((1, None))
            );
            assert_eq!(b.conflict(), None);
            assert!(!b.deferred());
        }
    }
}
