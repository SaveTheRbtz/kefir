//! One ordered input stream, not a semantic checker or verdict publisher.
use super::typed::{DenseLine, parallel::Window};
use super::{Decoder, Failure as RecordFailure, Item, Scratch};
use crate::decode::export_header;
use crate::decode::framing::{FrameError, Framer};
use crate::resource::{Budget, ResourceError};
use std::io::Read;

pub(crate) mod diagnostic;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Failure<E> {
    Framing(FrameError),
    Header(export_header::Failure),
    MissingHeader,
    Record {
        failure: RecordFailure,
        /// An input error already observed, even if a later resource failure
        /// prevents completing this record. Never erase it in wire selection.
        repeated_metadata: bool,
    },
    Consumer(E),
}
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Next<T> {
    Header,
    Item(T),
    /// Clean structural EOF of this supported decoder path; never acceptance.
    End,
}
/// Holds the reader and decoder origins fixed for the entire input. A callback
/// may consume a validated record with the same decoder stores, but cannot retain
/// its borrowed declaration payload. No input-sized queue or record copy exists.
/// Failure is terminal, including callback failure; the caller discards semantic
/// candidates/caches and the run after panic. This owner issues no proof verdict.
pub(crate) struct Stream<'r, 'd, R: Read, E> {
    framer: Framer<'r, R>,
    decoder: &'d mut Decoder,
    body_scratch: Scratch,
    parser_width: usize,
    parallel: Option<Window>,
    decoded_records: u64,
    ended: bool,
    failure: Option<Failure<E>>,
}
impl<'r, 'd, R: Read, E: Copy> Stream<'r, 'd, R, E> {
    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_syntax(
        &self,
    ) -> (
        &crate::syntax::names::Names<'static>,
        &crate::syntax::levels::Levels<'static>,
        &crate::syntax::expressions::Expressions,
    ) {
        self.decoder.syntax()
    }

    /// Decoder must be newly created with this budget; syntax bootstrap failures
    /// precede this constructor and require whole-run/ledger discard.
    pub(crate) fn new(
        reader: &'r mut R,
        decoder: &'d mut Decoder,
        b: &mut Budget,
    ) -> Result<Self, FrameError> {
        b.charge_work(1)?;
        if decoder.failure.is_some()
            || decoder.names.len() != 1
            || decoder.levels.len() != 1
            || !decoder.expressions.is_unused()
        {
            return Err(FrameError::Resource(ResourceError::Invariant));
        }
        Ok(Self {
            framer: Framer::new(reader, b)?,
            decoder,
            body_scratch: Scratch::default(),
            parser_width: 1,
            parallel: None,
            decoded_records: 0,
            ended: false,
            failure: None,
        })
    }

    pub(crate) fn admitted_bytes(&self) -> u64 {
        self.framer.admitted_bytes()
    }
    /// Complete supported records, including the header, before semantic work.
    /// This is neither a declaration count nor evidence of validated installation.
    pub(crate) fn decoded_records(&self) -> u64 {
        self.decoded_records
    }
    /// Established physical record of a terminal failure, never a declaration
    /// ordinal. Successful records form a contiguous prefix: decoding errors
    /// refer to its next record, consumer errors to the just-decoded record.
    /// Framing/missing-input failures do not establish a record here. No error
    /// or ambiguous/overflowed location is replaced by a fabricated ordinal.
    pub(crate) fn failure_record(&self) -> Option<std::num::NonZeroU64> {
        let record = match self.failure? {
            Failure::Header(_) => 1,
            Failure::Record { .. } => self.decoded_records.checked_add(1)?,
            Failure::Consumer(_) => self.decoded_records,
            Failure::Framing(_) | Failure::MissingHeader => return None,
        };
        std::num::NonZeroU64::new(record)
    }
    /// Production and decoder-bench ignore syntax callbacks. Consume only
    /// eligible applications, binders and names here. Other records reach next().
    pub(crate) fn next_ignoring_syntax(
        &mut self,
        b: &mut Budget,
        consume: impl FnOnce(Item<'_>, &mut Decoder, &mut Budget) -> Result<(), E>,
    ) -> Result<Next<()>, Failure<E>> {
        if self.decoded_records != 0
            && self.failure.is_none()
            && self.decoder.failure.is_none()
            && !self.ended
        {
            let result = self.consume_dense_syntax(b);
            if let Err(error) = result {
                self.failure = Some(error);
                return Err(error);
            }
        }
        self.next(b, |item, decoder, budget| match item {
            Item::Syntax => Ok(()),
            other => consume(other, decoder, budget),
        })
    }

    fn consume_dense_syntax(&mut self, b: &mut Budget) -> Result<(), Failure<E>> {
        loop {
            let window = self.framer.window();
            if self.parser_width > 1 && self.parallel.is_none() && Window::eligible(window) {
                self.parallel = Some(Window::new(self.parser_width));
            }
            let prepared = match &mut self.parallel {
                None => Ok(None),
                Some(cache) => cache.publish(
                    self.decoder,
                    window,
                    self.framer.admitted_bytes(),
                    self.framer.resident_line_bytes(),
                    &mut self.body_scratch,
                    b,
                ),
            };
            let run = match prepared {
                Ok(None) => self.decoder.dense_app(window).map(|first| {
                    self.decoder.publish_dense_run(
                        window,
                        self.framer.resident_line_bytes(),
                        first,
                        &mut self.body_scratch,
                        b,
                    )
                }),
                other => other.transpose(),
            };
            let scalar = if let Some(run) = run {
                let run = run.map_err(|failure| {
                    self.decoder.failure = Some(failure);
                    Failure::Record {
                        failure,
                        repeated_metadata: false,
                    }
                })?;
                if run.count != 0 {
                    self.framer
                        .admit_run(run.bytes, b)
                        .map_err(Failure::Framing)?;
                    self.decoded_records =
                        self.decoded_records
                            .checked_add(run.count)
                            .ok_or(Failure::Framing(FrameError::Resource(
                                ResourceError::Counter,
                            )))?;
                    b.decoded_records(self.decoded_records);
                }
                debug_assert!(run.refused.is_some() || run.count != 0);
                run.refused
            } else {
                self.decoder.dense_binder(window)
            };
            let published = if let Some((take, candidate)) = scalar {
                let line = self.framer.admit_line(take, b).map_err(Failure::Framing)?;
                match candidate {
                    DenseLine::App(app) => {
                        self.decoder
                            .publish_dense_app(app, line, &mut self.body_scratch, b)
                    }
                    DenseLine::Binder(binder) => {
                        self.decoder
                            .publish_dense_binder(binder, line, &mut self.body_scratch, b)
                    }
                }
            } else {
                let window = self.framer.window();
                let Some((take, row)) = self
                    .decoder
                    .dense_name(window, self.framer.resident_line_bytes())
                else {
                    break;
                };
                // The accepted LF and the whole component are resident.
                // Keep the frame alive through the only payload copy and
                // publish byte progress even if appending the name failed.
                let result = self.decoder.publish_dense_name(
                    row,
                    &window[..take - 1],
                    &mut self.body_scratch,
                    b,
                );
                self.framer.admit_run(take, b).map_err(Failure::Framing)?;
                result
            };
            if let Err(failure) = published {
                self.decoder.failure = Some(failure);
                return Err(Failure::Record {
                    failure,
                    repeated_metadata: false,
                });
            }
            self.decoded_records = self.decoded_records.checked_add(1).ok_or(Failure::Framing(
                FrameError::Resource(ResourceError::Counter),
            ))?;
            b.decoded_records(self.decoded_records);
        }
        Ok(())
    }

    /// The callback runs only after complete record grammar, field and reference
    /// validation. Declaration semantic checking/installation are its obligations.
    /// A semantic rejection may be returned as T so the owner can keep structurally
    /// scanning; Err is reserved for terminal failures, never a pending rejection.
    pub(crate) fn next<T>(
        &mut self,
        b: &mut Budget,
        consume: impl FnOnce(Item<'_>, &mut Decoder, &mut Budget) -> Result<T, E>,
    ) -> Result<Next<T>, Failure<E>> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        if self.ended {
            return Ok(Next::End);
        }
        let result = (|| {
            let line = self.framer.next(b).map_err(Failure::Framing)?;
            let Some(line) = line else {
                if self.decoded_records == 0 {
                    return Err(Failure::MissingHeader);
                }
                self.ended = true;
                return Ok(Next::End);
            };
            if self.decoded_records == 0 {
                let profile = super::typed::header(line, b).map_err(Failure::Header)?;
                self.decoder.levels.set_profile(profile);
                if !cfg!(feature = "introspection") && !self.decoder.expressions.is_renumbered() {
                    self.parser_width = crate::run::parallelism::reader_width();
                }
                self.decoded_records = 1;
                b.decoded_records(1);
                return Ok(Next::Header);
            }
            // Framer owns the fixed-chunk byte charge required by item. Its
            // borrow expires before advancing the reader or reusing scratch.
            let item = self
                .decoder
                .item(line, &mut self.body_scratch, b)
                .map_err(|failure| Failure::Record {
                    failure,
                    repeated_metadata: self.decoder.metadata_seen,
                })?;
            // Complete decoding is independent of the consumer's result. One
            // checked increment per record is covered by its coarse decoding
            // charge, never by introspection. Overflow stops before the callback.
            self.decoded_records = self.decoded_records.checked_add(1).ok_or(Failure::Framing(
                FrameError::Resource(ResourceError::Counter),
            ))?;
            b.decoded_records(self.decoded_records);
            consume(item, self.decoder, b)
                .map(Next::Item)
                .map_err(Failure::Consumer)
        })();
        if let Err(error) = result {
            self.failure = Some(error);
        }
        result
    }
    /// Flat scratch buffers retire even under exhausted work. Decoder
    /// stores remain with their external owner and original ledger.
    pub(crate) fn retire(self, b: &mut Budget) -> Result<(), ResourceError> {
        self.framer.retire(b).and(self.body_scratch.retire(b))
    }
}

#[cfg(test)]
mod run_tests {
    use super::*;
    use crate::resource::{Progress, Snapshot, profile};
    use std::fmt::Write;

    const PREFIX: &str = concat!(
        r#"{"meta":{"exporter":{"name":"lean4export","version":"3.1.0"},"format":{"version":"3.1.0"},"lean":{"githash":"0000000000000000000000000000000000000000","version":"4.36.0"}}}"#,
        "\n",
        r#"{"bvar":0,"ie":0}"#,
        "\n"
    );

    fn generate(last: usize) -> String {
        let mut input = PREFIX.to_owned();
        for i in 1..=last {
            // The previous expression can be both operands. A physical
            // publication, not just advancing the dense ID, is required.
            writeln!(
                input,
                r#"{{"app":{{"arg":{},"fn":{}}},"ie":{i}}}"#,
                i - 1,
                i - 1
            )
            .unwrap();
        }
        input
    }

    #[cfg(not(feature = "introspection"))]
    #[test]
    fn resident_runs_stop_before_growth_and_a_forward_reference() {
        let mut b = Budget::new();
        let mut d = Decoder::new(&mut b).unwrap();
        let mut input = generate(10);
        input.push_str("{\"app\":{\"arg\":11,\"fn\":9},\"ie\":11}\n");
        let mut reader = input.as_bytes();
        let mut s = Stream::<_, ()>::new(&mut reader, &mut d, &mut b).unwrap();
        assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Header));
        assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Item(())));
        let bytes = s.framer.window();
        let first = s.decoder.dense_app(bytes).unwrap();
        let run = s
            .decoder
            .publish_dense_run(
                bytes,
                s.framer.resident_line_bytes(),
                first,
                &mut s.body_scratch,
                &mut b,
            )
            .unwrap();
        // A first append reserves eight small rows. Row 8 needs growth.
        assert_eq!(
            (run.bytes, run.count),
            (generate(7).len() - PREFIX.len(), 7)
        );
        assert!(s.decoder.expression_ids.next_dense(8));
        assert_eq!(s.decoder.expressions.len(), 8);
        s.framer.admit_run(run.bytes, &mut b).unwrap();
        let Some((take, DenseLine::App(row))) = run.refused else {
            panic!("growth must preserve the parsed application")
        };
        let line = s.framer.admit_line(take, &mut b).unwrap();
        s.decoder
            .publish_dense_app(row, line, &mut s.body_scratch, &mut b)
            .unwrap();

        // A syntactically valid line with a forward reference must be
        // left for the precise record parser, including its failure code.
        let bytes = s.framer.window();
        let first = s.decoder.dense_app(bytes).unwrap();
        let run = s
            .decoder
            .publish_dense_run(
                bytes,
                s.framer.resident_line_bytes(),
                first,
                &mut s.body_scratch,
                &mut b,
            )
            .unwrap();
        assert_eq!(
            (run.bytes, run.count),
            (generate(10).len() - generate(8).len(), 2)
        );
        assert!(s.decoder.expression_ids.next_dense(11));
        assert!(run.refused.is_none());
    }

    #[cfg(not(feature = "introspection"))]
    #[test]
    fn work_limited_span_charges_only_the_completed_lines() {
        let mut b = Budget::new();
        let mut d = Decoder::new(&mut b).unwrap();
        let input = generate(11);
        let mut reader = input.as_bytes();
        let mut s = Stream::<_, ()>::new(&mut reader, &mut d, &mut b).unwrap();
        assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Header));
        for _ in 0..=8 {
            assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Item(())));
        }
        // Rows 9 and 10 fit. Row 11 needs more scratch and must retain its
        // parsed operands for precise scalar failure after the prefix.
        b.charge_work(b.remaining_work() - 2).unwrap();
        b.reserve(b.remaining_storage() - 65536).unwrap();
        let before = b.snapshot().live_capacity_bytes;
        let bytes = s.framer.window();
        let first = s.decoder.dense_app(bytes).unwrap();
        let run = s
            .decoder
            .publish_dense_run(
                bytes,
                s.framer.resident_line_bytes(),
                first,
                &mut s.body_scratch,
                &mut b,
            )
            .unwrap();
        let longest = generate(10).len() - generate(9).len() - 1;
        assert_eq!(run.count, 2);
        assert_eq!(b.remaining_work(), 0);
        assert_eq!(b.snapshot().live_capacity_bytes, before);
        assert_eq!(
            b.snapshot().peak_live_capacity_bytes,
            before + 256 * longest as u64
        );
        assert!(s.decoder.expression_ids.next_dense(11));
        assert_eq!(
            run.refused.unwrap().0,
            generate(11).len() - generate(10).len()
        );
    }

    #[derive(Clone, Copy)]
    enum Limit {
        None,
        Work,
        Storage,
        Scratch,
    }

    fn decode(
        input: &str,
        limit: Limit,
        runs: bool,
    ) -> (Progress, Snapshot, usize, Option<Failure<()>>) {
        decode_with_window(input, limit, runs, 1)
    }

    fn decode_with_window(
        input: &str,
        limit: Limit,
        runs: bool,
        width: usize,
    ) -> (Progress, Snapshot, usize, Option<Failure<()>>) {
        let mut reader = input.as_bytes();
        let mut b = Budget::new();
        let mut d = Decoder::new(&mut b).unwrap();
        let mut s = Stream::<_, ()>::new(&mut reader, &mut d, &mut b).unwrap();
        assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Header));
        assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Item(())));
        if matches!(limit, Limit::Scratch) {
            // Grow at row 8. Row 9 fits but row 10 needs another digit,
            // so scratch must fail within a run, before any new node growth.
            for _ in 1..=8 {
                assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Item(())));
            }
        }
        // Exercise the same ordered merge even in builds where diagnostic
        // observation keeps production on its single-record path.
        s.parser_width = width;
        let used = b.snapshot();
        match limit {
            Limit::None => (),
            Limit::Work => b
                .charge_work(profile::WORK_CHARGED - used.work_charged - 3)
                .unwrap(),
            Limit::Storage | Limit::Scratch => {
                let n = generate(1).len() - PREFIX.len() - 1;
                b.reserve(profile::MANAGED_LIVE_BYTES - used.live_capacity_bytes - 256 * n as u64)
                    .unwrap();
            }
        }
        let failure = loop {
            let next = if runs {
                s.next_ignoring_syntax(&mut b, |_, _, _| Ok(()))
            } else {
                s.next(&mut b, |_, _, _| Ok(()))
            };
            match next {
                Ok(Next::End) => break None,
                Err(error) => break Some(error),
                _ => (),
            }
        };
        assert_eq!(s.decoded_records(), b.progress().records);
        assert_eq!(s.admitted_bytes(), b.progress().input_bytes);
        (
            b.progress(),
            b.snapshot(),
            s.decoder.expressions.len(),
            failure,
        )
    }

    #[test]
    fn prepared_windows_match_scalar_across_chunks_and_error_boundaries() {
        let data = generate(2200);
        for limit in [Limit::None, Limit::Work, Limit::Storage, Limit::Scratch] {
            let expected = decode(&data, limit, false);
            for width in [2, 3, 7, 32] {
                assert_eq!(decode_with_window(&data, limit, true, width), expected);
            }
        }
        // Other partitions may contain later well-formed records. They cannot
        // hide an earlier malformed line or supply its forward reference.
        let mut input = generate(1100);
        let mut tail = String::new();
        for id in 1102..=4200 {
            writeln!(tail, r#"{{"app":{{"arg":0,"fn":0}},"ie":{id}}}"#).unwrap();
        }
        for line in [
            r#"{"forallE":{"binderInfo":"default","body":0,"name":0,"type":0},"ie":1101}"#,
            r#"{"ie":1101,"lam":{"binderInfo":"default","body":1100,"name":0,"type":1}}"#,
            r#"{"ie":1101,"lam":{"binderInfo":"default","body":1100,"name":1,"type":1}}"#,
            r#"{"const":{"name":0,"us":[]},"ie":1101}"#,
            r#"{"const":{"name":1,"us":[]},"ie":1101}"#,
            r#"{"const":{"name":0,"us":[0]},"ie":1101}"#,
            r#"{"const":{"name":00,"us":[]},"ie":1101}"#,
            r#"{"const":{"name":0,"us":[]},"ie":1099}"#,
            r#"{"app":{"arg":1102,"fn":0},"ie":1101}"#,
            r#"{"app":{"arg":0,"fn":0},"ie":1099}"#,
            r#"{"app":{"arg":0,"fn":00},"ie":1101}"#,
            r#"{}"#,
        ] {
            let len = input.len();
            writeln!(input, "{line}").unwrap();
            input.push_str(&tail);
            assert_eq!(
                decode_with_window(&input, Limit::None, true, 7),
                decode(&input, Limit::None, false),
                "{line}"
            );
            input.truncate(len);
        }
    }

    #[test]
    fn consecutive_prepared_windows_merge_in_order() {
        let mut data = PREFIX.to_owned();
        for id in 1..=4000 {
            match id % 5 {
                0 => writeln!(data, r#"{{"const":{{"name":0,"us":[]}},"ie":{id}}}"#),
                1 => writeln!(data, r#"{{"const":{{"name":0,"us":[0]}},"ie":{id}}}"#),
                _ => writeln!(data, r#"{{"app":{{"arg":{},"fn":0}},"ie":{id}}}"#, id - 1),
            }
            .unwrap();
        }
        let scalar = decode(&data, Limit::None, false);
        assert_eq!(scalar.2, 4001);
        assert_eq!(scalar.3, None);
        crate::run::parallelism::scope(3, |_| {
            for width in [3, 8, 23] {
                assert_eq!(decode_with_window(&data, Limit::None, true, width), scalar);
            }
        });
    }

    #[test]
    fn name_candidates_need_the_entire_line_and_an_existing_prefix() {
        let mut b = Budget::new();
        let d = Decoder::new(&mut b).unwrap();
        let text = concat!(r#"{"in":1,"str":{"pre":0,"str":"β"}}"#, "\n");
        let line = text.as_bytes();
        let n = line.len();
        assert_eq!(d.dense_name(line, n).unwrap().0, n);
        for i in 0..n {
            assert!(d.dense_name(&line[..i], n).is_none());
            assert!(d.dense_name(line, i).is_none());
        }
        for text in [
            r#"{"in":1,"num":{"i":1,"pre":1}}"#,
            r#"{"in":1,"num":{"i":1,"pre":4294967299}}"#,
            r#"{"in":1,"str":{"pre":0,"str":"\u03b2"}}"#,
            r#"{"in":2,"num":{"i":1,"pre":0}}"#,
        ] {
            assert!(
                d.dense_name(format!("{text}\n").as_bytes(), usize::MAX)
                    .is_none()
            );
        }
    }

    #[test]
    fn resident_names_preserve_prefixes_charges_and_errors() {
        let mut input = generate(0);
        input.push_str(concat!(
            r#"{"in":1,"str":{"pre":0,"str":"α"}}"#,
            "\n",
            r#"{"in":2,"num":{"i":4294967295,"pre":1}}"#,
            "\n",
            r#"{"in":3,"str":{"pre":2,"str":""}}"#,
            "\n",
            r#"{"in":4,"num":{"i":0,"pre":1}}"#,
            "\n",
            r#"{"app":{"arg":0,"fn":0},"ie":1}"#,
            "\n",
            r#"{"forallE":{"binderInfo":"default","body":1,"name":3,"type":0},"ie":2}"#,
            "\n",
        ));
        assert!(decode(&input, Limit::None, false).3.is_none());
        for limit in [Limit::None, Limit::Work, Limit::Storage] {
            assert_eq!(decode(&input, limit, true), decode(&input, limit, false));
        }
        for suffix in [
            r#"{"in":5,"str":{"pre":4,"str":"foo"}}"#,
            r#"{"in":5,"str":{"pre":0,"str":"\u0000"}}"#,
            r#"{"in":5,"num":{"i":123456789012,"pre":3}}"#,
            r#"{"in":5,"num":{"i":1,"pre":5}}"#,
            r#"{"in":2,"num":{"i":2,"pre":0}}"#,
            r#"{"in":6,"num":{"i":3,"pre":0}}"#,
            r#"{"in":5,"num":{"i":01,"pre":0}}"#,
            r#"{"in":5,"num":{"i":1,"pre":0,"pre":0}}"#,
            r#"{"in":5,"num":{"i":1,"pre":0}}x"#,
        ] {
            let data = format!("{input}{suffix}\n");
            assert_eq!(
                decode(&data, Limit::None, true),
                decode(&data, Limit::None, false),
                "{suffix}"
            );
        }
    }

    #[test]
    fn mixed_runs_preserve_work_storage_and_the_first_bad_record() {
        let mut input = generate(1);
        input.push_str(concat!(
            r#"{"forallE":{"binderInfo":"implicit","body":1,"name":0,"type":0},"ie":2}"#,
            "\n",
            r#"{"ie":3,"lam":{"binderInfo":"strictImplicit","body":2,"name":0,"type":1}}"#,
            "\n",
            r#"{"app":{"arg":3,"fn":2},"ie":4}"#,
            "\n",
        ));
        let expected = decode(&input, Limit::None, false);
        assert!(expected.3.is_none());
        assert_eq!(expected.2, 5);
        for limit in [Limit::None, Limit::Work, Limit::Storage] {
            assert_eq!(decode(&input, limit, true), decode(&input, limit, false));
        }
        for suffix in [
            r#"{"forallE":{"binderInfo":"implicit","body":5,"name":0,"type":0},"ie":5}"#,
            r#"{"ie":5,"lam":{"binderInfo":"default","body":0,"name":99,"type":0}}"#,
            r#"{"ie":5,"lam":{"binderInfo":"default","body":4,"name":0,"type":5}}"#,
            r#"{"ie":4,"lam":{"binderInfo":"default","body":3,"name":0,"type":3}}"#,
        ] {
            let data = format!("{input}{suffix}\n");
            let scalar = decode(&data, Limit::None, false);
            assert!(scalar.3.is_some());
            assert_eq!(decode(&data, Limit::None, true), scalar);
        }
        // Keep the binder away from node growth at slot 16.
        for body in [4, 3] {
            let mut data = generate(19);
            writeln!(
                data,
                r#"{{"ie":20,"lam":{{"binderInfo":"default","body":{body},"name":0,"type":1}}}}"#
            )
            .unwrap();
            assert_eq!(
                decode(&data, Limit::None, true),
                decode(&data, Limit::None, false)
            );
        }
    }

    #[cfg(not(feature = "introspection"))]
    #[test]
    fn mixed_run_translates_binder_names_and_preserves_escaped_bodies() {
        use crate::syntax::expressions::{BinderInfo, ExprKind};
        let mut input = generate(32);
        input.push_str(concat!(
            r#"{"in":1,"str":{"pre":0,"str":"before"}}"#,
            "\n",
            r#"{"in":2,"str":{"pre":1,"str":"after"}}"#,
            "\n",
            r#"{"ie":33,"lam":{"binderInfo":"default","body":0,"name":1,"type":1}}"#,
            "\n",
        ));
        for i in 34..48 {
            writeln!(input, r#"{{"app":{{"arg":0,"fn":{}}},"ie":{i}}}"#, i - 1).unwrap();
        }
        // Enter the next operand block with an inline gap of 16. The
        // gap of 17 at the end needs a second distinct escaped body.
        input.push_str(concat!(
            r#"{"forallE":{"binderInfo":"implicit","body":32,"name":2,"type":33},"ie":48}"#,
            "\n",
            r#"{"ie":49,"lam":{"binderInfo":"strictImplicit","body":48,"name":1,"type":34}}"#,
            "\n",
            r#"{"app":{"arg":48,"fn":49},"ie":50}"#,
            "\n",
        ));
        // The first escape (row 33) reserved eight operands. Complete
        // that group in the run, then request one more at row 58.
        for i in 51..58 {
            writeln!(
                input,
                r#"{{"ie":{i},"lam":{{"binderInfo":"default","body":{},"name":2,"type":49}}}}"#,
                i - 17
            )
            .unwrap();
        }
        let suffix = concat!(
            r#"{"ie":58,"lam":{"binderInfo":"default","body":41,"name":2,"type":49}}"#,
            "\n"
        );
        input.push_str(suffix);
        let mut reader = input.as_bytes();
        let mut b = Budget::new();
        let mut d = Decoder::new(&mut b).unwrap();
        let mut s = Stream::<_, ()>::new(&mut reader, &mut d, &mut b).unwrap();
        assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Header));
        // Read expressions 0..=32 and imported name 1. The seven
        // internal names must not consume any imported ordinals.
        for _ in 0..34 {
            assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Item(())));
        }
        s.decoder.quotient_names(&mut b).unwrap();
        for _ in 0..2 {
            assert_eq!(s.next(&mut b, |_, _, _| Ok(())), Ok(Next::Item(())));
        }
        let bytes = s.framer.window();
        let first = s.decoder.dense_app(bytes).unwrap();
        let run = s
            .decoder
            .publish_dense_run(
                bytes,
                s.framer.resident_line_bytes(),
                first,
                &mut s.body_scratch,
                &mut b,
            )
            .unwrap();
        assert_eq!(run.count, 24);
        assert!(s.decoder.expression_ids.next_dense(58));
        s.framer.admit_run(run.bytes, &mut b).unwrap();
        assert_eq!(s.framer.window(), suffix.as_bytes());
        let Some((take, DenseLine::Binder(binder))) = run.refused else {
            panic!("an escaped body must preserve its parsed binder")
        };
        assert_eq!(take, suffix.len());
        let line = s.framer.admit_line(take, &mut b).unwrap();
        s.decoder
            .publish_dense_binder(binder, line, &mut s.body_scratch, &mut b)
            .unwrap();

        let (names, levels, exprs) = s.decoder.syntax();
        let before = names.resolve_slot(1, &mut b).unwrap();
        let after = names.resolve_slot(9, &mut b).unwrap();
        let [x0, x1, x32, x33, x34, x48, x49, x50, x51] = [0, 1, 32, 33, 34, 48, 49, 50, 51]
            .map(|slot| exprs.resolve_slot(slot, &mut b).unwrap());
        for (id, expected) in [
            (x33, ExprKind::Lambda(before, x1, x0, BinderInfo::Default)),
            (x48, ExprKind::Pi(after, x33, x32, BinderInfo::Implicit)),
            (
                x49,
                ExprKind::Lambda(before, x34, x48, BinderInfo::StrictImplicit),
            ),
            (x50, ExprKind::App(x49, x48)),
            (x51, ExprKind::Lambda(after, x49, x34, BinderInfo::Default)),
        ] {
            let row = exprs.get(id, &mut b).unwrap();
            assert_eq!(row.kind(exprs, levels, &mut b).unwrap(), expected);
        }
        for slot in 52..=58 {
            let id = exprs.resolve_slot(slot, &mut b).unwrap();
            let body = exprs.resolve_slot(slot - 17, &mut b).unwrap();
            let row = exprs.get(id, &mut b).unwrap();
            assert_eq!(
                row.kind(exprs, levels, &mut b).unwrap(),
                ExprKind::Lambda(after, x49, body, BinderInfo::Default)
            );
        }
    }

    #[test]
    fn resident_and_scalar_readers_agree_on_progress_charges_and_failures() {
        let input = generate(2200); // crosses a physical read boundary
        for limit in [Limit::None, Limit::Work, Limit::Storage, Limit::Scratch] {
            let expected = decode(&input, limit, false);
            if matches!(limit, Limit::Scratch) {
                assert_eq!(expected.2, 10);
            }
            assert_eq!(decode(&input, limit, true), expected);
            assert_eq!(expected.3.is_some(), !matches!(limit, Limit::None));
        }
        for suffix in [
            r#"{"app":{"arg":5,"fn":6},"ie":6}"#,
            r#"{"app":{"arg":0,"fn":5},"ie":5}"#,
            r#"{"app":{"arg":5,"fn":05},"ie":6}"#,
            r#"{"app":{"arg":5,"fn":5},"ie":8}"#,
            r#"{"app":{"arg":5,"fn":5},"ie":6}"#,
        ] {
            for end in [
                "",
                "\n",
                "\r\n",
                "\n{\"app\":{\"arg\":6,\"fn\":6},\"ie\":7}\n",
            ] {
                let input = generate(5) + suffix + end;
                assert_eq!(
                    decode(&input, Limit::None, true),
                    decode(&input, Limit::None, false)
                );
            }
        }
    }
}
