//! Borrow a single resident chunk. Two workers decode disjoint complete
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
}
#[derive(Clone, Copy)]
struct Row {
    offset: u16,
    width: u16,
    value: Candidate,
}

// The shortest recognized line is an application with single-digit IDs.
// The extra slot covers the line straddling the midpoint.
const HALF: usize =
    READER_BUFFER_BYTES / 2 / b"{\"app\":{\"arg\":0,\"fn\":0},\"ie\":0}\n".len() + 1;
const _: () = assert!(READER_BUFFER_BYTES <= 1 << 16);

fn decode(prefix: &Expressions, mut bytes: &[u8], mut offset: usize, rows: &mut [Row]) -> usize {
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
    count
}

pub(in crate::decode::primitive_decode) struct Window {
    // Fixed checking-stack scratch, reused for every chunk. No input buffer
    // can change during join and no proposal contains a borrowed payload.
    rows: [Row; HALF * 2],
    base: u64,
    end: u64,
    current: std::ops::Range<usize>,
    right: usize,
}
const _: () = assert!(size_of::<Option<Window>>() <= READER_BUFFER_BYTES);

impl Window {
    pub(in crate::decode::primitive_decode) fn new() -> Self {
        let empty = Row {
            offset: 0,
            width: 0,
            value: Candidate::App(DenseApp {
                id: 0,
                function: 0,
                argument: 0,
            }),
        };
        Self {
            rows: [empty; HALF * 2],
            base: 0,
            end: 0,
            current: 0..0,
            right: 0,
        }
    }

    fn fill(&mut self, prefix: &Expressions, position: u64, bytes: &[u8]) {
        self.base = position;
        self.end = position + bytes.len() as u64;
        let mid = bytes.len() / 2;
        let split = find_newline(&bytes[mid..]).map_or(bytes.len(), |i| mid + i + 1);
        let (a, b) = self.rows.split_at_mut(HALF);
        let (n, m) = parallelism::join(
            || decode(prefix, &bytes[..split], 0, a),
            || decode(prefix, &bytes[split..], split, b),
        );
        self.current = 0..n;
        self.right = HALF + m;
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
            if bytes.len() < READER_BUFFER_BYTES / 2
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
            if self.current.is_empty() {
                if self.right == 0 {
                    return Ok(None);
                }
                self.current = HALF..std::mem::take(&mut self.right);
                continue;
            }
            let start = self.rows[self.current.start].offset as usize;
            if start > offset {
                return Ok(None);
            }
            if start == offset {
                break;
            }
            // A scalar publication may already have advanced over this row.
            self.current.start += 1;
        }
        let start = match self.rows[self.current.start].value {
            Candidate::Ready(id, _) => id,
            Candidate::App(app) => app.id,
            Candidate::Binder(binder) => binder.id,
        };
        if !decoder.expression_ids.next_dense(start) {
            return Ok(None);
        }
        let room = (line_room as u64).min(b.remaining_storage() / SCRATCH_FACTOR + 1) as usize;
        let mut longest = 1;
        let next = decoder
            .expressions
            .append_resident_syntax(start, b, |span| {
                for row in &self.rows[self.current.clone()] {
                    let n = row.width as usize;
                    if row.offset as usize != offset || n > room {
                        break;
                    }
                    let admitted = match row.value {
                        Candidate::Ready(id, node) => node.append(span, id),
                        Candidate::App(app) => span.append(app.id, app.function, app.argument),
                        Candidate::Binder(d) => {
                            if !decoder.name_ids.in_prefix(d.name) {
                                break;
                            }
                            let Ok(name) = Decoder::name_slot(decoder.name_gap, d.name) else {
                                break;
                            };
                            span.append_binder(
                                d.id,
                                NameId(name),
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
        self.current.start += count as usize;
        Ok((count != 0).then_some(DenseRun {
            bytes: offset - (position - self.base) as usize,
            count,
            refused: None,
        }))
    }
}
