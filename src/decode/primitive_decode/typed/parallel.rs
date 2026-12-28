//! Borrow a single resident chunk. Workers decode disjoint complete
//! lines, including across declarations. Only the decoder can consume the
//! resulting proposals, in physical byte order and under its original budget.
use super::*;
use crate::decode::framing::find_newline;
use crate::resource::READER_BUFFER_BYTES;
use crate::run::parallelism;
use crate::syntax::expressions::dense::Application;

#[derive(Clone, Copy)]
enum Candidate {
    Ready(u32, Application),
    App(DenseApp),
    Binder(DenseBinder),
    Monomorphic { id: u32, name: u32 },
}
#[derive(Clone, Copy)]
struct Row {
    // A zero width skips the unused tail of a worker's output. In that
    // case offset is a row count, otherwise it is a physical byte offset.
    offset: u16,
    width: u16,
    value: Candidate,
}

// Each complete interval of N bytes can propose at most N / MIN_LINE
// rows. Rounding down on the left leaves enough slots on the right.
const MIN_LINE: usize = b"{\"app\":{\"arg\":0,\"fn\":0},\"ie\":0}\n".len();
const CAPACITY: usize = READER_BUFFER_BYTES / MIN_LINE;
const _: () = assert!(READER_BUFFER_BYTES <= 1 << 16);

fn decode(
    prefix: &Expressions,
    mut bytes: &[u8],
    mut offset: usize,
    rows: &mut [Row],
    jobs: usize,
) {
    // Move only the proposed cut to the end of a complete line. If a
    // long record consumes the next share, scan this region only once.
    if jobs > 1 {
        let left = jobs / 2;
        let mid = bytes.len() * left / jobs;
        if let Some(lf) = find_newline(&bytes[mid..mid + bytes.len() / jobs]) {
            let cut = mid + lf + 1;
            if bytes.len() - cut >= MIN_LINE {
                // Child tasks share only immutable inputs. Their dense output
                // intervals are disjoint even at maximum record density.
                let (a, b) = rows.split_at_mut(cut / MIN_LINE);
                parallelism::join(
                    || decode(prefix, &bytes[..cut], offset, a, left),
                    || decode(prefix, &bytes[cut..], offset + cut, b, jobs - left),
                );
                return;
            }
        }
    }
    let mut count = 0;
    let mut previous = None;
    while !bytes.is_empty() && count < rows.len() {
        let (width, value) = if let Some((width, app)) = fast::app_line(bytes) {
            let ready = Application::prepare(prefix, app.id, app.function, app.argument, previous);
            previous = ready.map(|node| (app.id, node));
            (
                width,
                ready.map_or(Candidate::App(app), |node| Candidate::Ready(app.id, node)),
            )
        } else {
            previous = None;
            if let Some((width, binder)) = fast::binder_line(bytes) {
                (width, Candidate::Binder(binder))
            } else if let Some((width, id, name)) = fast::monomorphic_line(bytes) {
                (width, Candidate::Monomorphic { id, name })
            } else {
                let Some(lf) = find_newline(bytes) else { break };
                bytes = &bytes[lf + 1..];
                offset += lf + 1;
                continue;
            }
        };
        rows[count] = Row {
            offset: offset as u16,
            width: width as u16,
            value,
        };
        count += 1;
        bytes = &bytes[width..];
        offset += width;
    }
    if count < rows.len() {
        rows[count].offset = (rows.len() - count) as u16;
        rows[count].width = 0;
    }
}

pub(in crate::decode::primitive_decode) struct Window {
    // Fixed checking-stack scratch, reused for every chunk. No input buffer
    // can change during join and no proposal contains a borrowed payload.
    rows: [Row; CAPACITY],
    base: u64,
    end: u64,
    current: usize,
    jobs: usize,
}
const _: () = assert!(size_of::<Option<Window>>() <= READER_BUFFER_BYTES);

impl Window {
    // Small arrivals go directly to the ordered reader, without setting
    // up parallel scratch or waiting for more bytes.
    pub(in crate::decode::primitive_decode) fn eligible(bytes: &[u8]) -> bool {
        bytes.len() >= READER_BUFFER_BYTES / 2
    }

    pub(in crate::decode::primitive_decode) fn new(jobs: usize) -> Self {
        let empty = Row {
            offset: 0,
            width: 0,
            value: Candidate::Monomorphic { id: 0, name: 0 },
        };
        Self {
            rows: [empty; CAPACITY],
            base: 0,
            end: 0,
            current: CAPACITY,
            jobs,
        }
    }

    fn fill(&mut self, prefix: &Expressions, position: u64, bytes: &[u8]) {
        self.base = position;
        self.end = position + bytes.len() as u64;
        self.current = 0;
        decode(
            prefix,
            bytes,
            0,
            &mut self.rows,
            self.jobs.min(bytes.len() / MIN_LINE),
        );
    }

    pub(in crate::decode::primitive_decode) fn publish(
        &mut self,
        decoder: &mut Decoder,
        bytes: &[u8],
        position: u64,
        line_room: usize,
        scratch: &mut Scratch,
        b: &mut Budget,
    ) -> Result<Option<DenseRun>, Failure> {
        if position >= self.end {
            // A short read must never wait to complete a chunk. Each
            // resident byte is proposed at most once.
            // Every row read speculatively must already have its permanent
            // wire ID. Generated temporaries cannot enter a prediction.
            if !Self::eligible(bytes)
                || !decoder
                    .expression_ids
                    .next_dense(decoder.expressions.len() as u32)
            {
                return Ok(None);
            }
            self.fill(&decoder.expressions, position, bytes);
        }
        let mut offset = (position - self.base) as usize;
        loop {
            let Some(row) = self.rows.get(self.current) else {
                return Ok(None);
            };
            if row.width == 0 {
                self.current += row.offset as usize;
                continue;
            }
            let start = row.offset as usize;
            if start > offset {
                return Ok(None);
            }
            if start == offset {
                break;
            }
            // A scalar publication may already have advanced over this row.
            self.current += 1;
        }
        let start = match self.rows[self.current].value {
            Candidate::Ready(id, _) => id,
            Candidate::App(app) => app.id,
            Candidate::Binder(binder) => binder.id,
            Candidate::Monomorphic { id, .. } => id,
        };
        if !decoder.expression_ids.next_dense(start) {
            return Ok(None);
        }
        let room = (line_room as u64).min(b.remaining_storage() / SCRATCH_FACTOR + 1) as usize;
        let mut longest = 1;
        let next = decoder
            .expressions
            .append_resident_syntax(start, b, |span| {
                for row in &self.rows[self.current..] {
                    let n = row.width as usize;
                    if row.offset as usize != offset || n == 0 || n > room {
                        break;
                    }
                    let name = |id| {
                        if !decoder.name_ids.in_prefix(id) {
                            return None;
                        }
                        Decoder::name_slot(decoder.name_gap, id).ok().map(NameId)
                    };
                    let admitted = match row.value {
                        Candidate::Ready(id, node) => node.append(span, id),
                        Candidate::App(app) => span.append(app.id, app.function, app.argument),
                        Candidate::Monomorphic { id, name: index } => {
                            let Some(name) = name(index) else {
                                break;
                            };
                            span.append_monomorphic(id, name, &decoder.names)
                        }
                        Candidate::Binder(d) => {
                            let Some(name) = name(d.name) else {
                                break;
                            };
                            span.append_binder(
                                d.id,
                                name,
                                [d.ty, d.body],
                                d.pi,
                                d.info,
                                &decoder.names,
                            )
                        }
                    };
                    if !admitted {
                        break;
                    }
                    longest = longest.max(n);
                    offset += n;
                }
            })
            .map_err(resource)?;
        let count = decoder.commit_dense_run(start, next, longest, scratch, b)?;
        self.current += count as usize;
        Ok((count != 0).then_some(DenseRun {
            bytes: offset - (position - self.base) as usize,
            count,
            refused: None,
        }))
    }
}

#[test]
fn empty_partitions_hide_all_previous_proposals() {
    let xs = Expressions::default();
    let line = b"{\"app\":{\"arg\":0,\"fn\":0},\"ie\":0}\n";
    assert!(!Window::eligible(line));
    let mut w = Window::new(7);
    let mut bytes = line.repeat(CAPACITY);
    w.fill(&xs, 0, &bytes);
    for (index, row) in w.rows.iter().enumerate() {
        assert_eq!(usize::from(row.offset), index * MIN_LINE);
        assert_eq!(usize::from(row.width), MIN_LINE);
    }
    bytes.fill(b'\n');
    w.fill(&xs, READER_BUFFER_BYTES as u64, &bytes);
    let mut i = 0;
    for _ in 0..7 {
        let skip = w.rows[i];
        assert_eq!(skip.width, 0);
        assert!(skip.offset > 0);
        i += usize::from(skip.offset);
    }
    assert_eq!(i, CAPACITY);
}
