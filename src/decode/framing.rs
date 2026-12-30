//! Bounded physical-line input for the decoder. This does not validate
//! JSON, UTF-8, blank lines, metadata or record fields; the scanner must do so.
use crate::resource::{
    Budget, INITIAL_READER_BYTES, INPUT_BYTES, READER_BUFFER_BYTES, RECORD_BYTES, ResourceError,
};
use std::io::{ErrorKind, Read};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FrameError {
    Resource(ResourceError),
    Io(ErrorKind),
}
impl From<ResourceError> for FrameError {
    fn from(e: ResourceError) -> Self {
        Self::Resource(e)
    }
}

/// Borrows the source so retiring managed buffers cannot invoke an unbounded
/// user-defined reader destructor. Buffers stay paired with their original ledger.
/// The returned slice expires before another read; no complete input is retained.
/// On panic the caller discards the whole run, not merely the current record.
pub(crate) struct Framer<'a, R: Read> {
    reader: &'a mut R,
    chunk: Vec<u8>,
    record: Vec<u8>,
    pos: usize,
    end: usize,
    eof: bool,
    admitted: u64,
    failure: Option<FrameError>,
    input_limit: u64,
    record_limit: usize,
}

/// The logical record is either already contiguous in the current read chunk or
/// assembled in `record` after crossing a chunk boundary.  Indices, rather
/// than a borrowed slice, let `next` finish all accounting before borrowing
/// either backing store.
#[derive(Clone, Copy)]
enum Frame {
    Chunk { start: usize, len: usize },
    Record { len: usize },
}

impl<'a, R: Read> Framer<'a, R> {
    pub(crate) fn new(reader: &'a mut R, b: &mut Budget) -> Result<Self, FrameError> {
        // Initialize the first buffer and prepay its two flat cleanup actions.
        b.charge_work(INITIAL_READER_BYTES as u64 + 3)?;
        let mut chunk = Vec::new();
        b.grow_vec(&mut chunk, INITIAL_READER_BYTES)?;
        chunk.resize(INITIAL_READER_BYTES, 0);
        Ok(Self {
            reader,
            chunk,
            record: Vec::new(),
            pos: 0,
            end: 0,
            eof: false,
            admitted: 0,
            failure: None,
            input_limit: INPUT_BYTES,
            record_limit: RECORD_BYTES,
        })
    }
    /// Bytes actually admitted to framing, not bytes merely read ahead. Sentinels
    /// proving input/record excess do not enter this count.
    pub(crate) fn admitted_bytes(&self) -> u64 {
        self.admitted
    }
    /// Returns one physical line without LF/CRLF, or final unterminated bytes.
    /// Empty lines are returned, never silently discarded. None is clean IO EOF,
    /// not proof of structurally valid EOF or permission to publish acceptance.
    pub(crate) fn next<'s>(&'s mut self, b: &mut Budget) -> Result<Option<&'s [u8]>, FrameError> {
        if let Some(e) = self.failure {
            return Err(e);
        }
        match self.advance(b) {
            Ok(Some(Frame::Chunk { start, len })) => Ok(Some(&self.chunk[start..start + len])),
            Ok(Some(Frame::Record { len })) => Ok(Some(&self.record[..len])),
            Ok(None) => Ok(None),
            Err(e) => {
                self.failure = Some(e);
                Err(e)
            }
        }
    }
    /// A tentative match cannot inspect beyond the current chunk or record cap.
    pub(crate) fn window(&self) -> &[u8] {
        &self.chunk[self.pos..self.end.min(self.pos.saturating_add(self.record_limit))]
    }

    /// An LF-terminated record at most this long needs no record growth.
    pub(crate) fn resident_line_bytes(&self) -> usize {
        self.record_limit.min(self.record.capacity())
    }

    /// Each line in this prefix was individually matched through LF in the
    /// current window and fits the record allocation. Refill already charged
    /// the full chunk. No record can fail its physical admission in this run.
    pub(crate) fn admit_run(&mut self, bytes: usize, b: &mut Budget) -> Result<(), FrameError> {
        debug_assert!(bytes > 0 && bytes <= self.window().len());
        self.record.clear();
        self.advance_admitted(bytes, b)
    }

    #[inline]
    fn advance_admitted(&mut self, take: usize, b: &mut Budget) -> Result<(), FrameError> {
        self.admitted = self
            .admitted
            .checked_add(take as u64)
            .ok_or(ResourceError::Counter)?;
        b.admitted_input(self.admitted);
        self.pos += take;
        Ok(())
    }

    /// Called only after a complete LF-terminated record matched in window().
    /// Preserve admission and the original record-buffer allocation failure point.
    pub(crate) fn admit_line(&mut self, take: usize, b: &mut Budget) -> Result<&[u8], FrameError> {
        self.record.clear();
        let start = self.pos;
        self.admit_span(take, self.record_limit, b)?;
        Ok(&self.chunk[start..self.pos - 1])
    }

    #[inline]
    fn admit_span(
        &mut self,
        take: usize,
        remaining: usize,
        b: &mut Budget,
    ) -> Result<(), FrameError> {
        if take > remaining {
            self.advance_admitted(remaining, b)?;
            return Err(ResourceError::RecordBytes.into());
        }
        let required = self
            .record
            .len()
            .checked_add(take)
            .ok_or(ResourceError::Counter)?;
        // This in-cap span was inspected by framing, unlike untouched
        // read-ahead. Account it even if allocating its retained copy fails.
        self.advance_admitted(take, b)?;
        b.grow_vec(&mut self.record, required)?;
        Ok(())
    }

    fn advance(&mut self, b: &mut Budget) -> Result<Option<Frame>, FrameError> {
        self.record.clear();
        loop {
            if self.pos == self.end && !self.refill(b)? {
                return Ok((!self.record.is_empty()).then_some(Frame::Record {
                    len: self.record.len(),
                }));
            }
            let remaining = self
                .record_limit
                .checked_sub(self.record.len())
                .ok_or(ResourceError::Invariant)?;
            // Do not wait for a full input buffer when a producer has
            // already supplied a line. Keep a partial line in the same
            // logical chunk, scanning each fragment only once. This keeps
            // record-buffer growth independent of the size of OS reads.
            let limit = self.pos.saturating_add(remaining).saturating_add(1);
            let mut scanned = self.pos;
            let newline = loop {
                let end = self.end.min(limit);
                if let Some(i) = find_newline(&self.chunk[scanned..end]) {
                    break Some(scanned + i);
                }
                if end == limit || end == self.chunk.len() || self.eof {
                    break None;
                }
                scanned = end;
                if !self.refill(b)? {
                    break None;
                }
            };
            let take = newline.map_or(self.end.min(limit), |i| i + 1) - self.pos;
            let start = self.pos;
            self.admit_span(take, remaining, b)?;

            if self.record.is_empty() && (newline.is_some() || self.eof) {
                // Preserve the old record-buffer reservation and allocator-failure
                // point even though this record is returned directly from `chunk`.
                // The budget therefore observes the same growth/charge sequence;
                // only the redundant byte copy is removed.
                let mut len = take - usize::from(newline.is_some());
                if newline.is_some() && len > 0 && self.chunk[start + len - 1] == b'\r' {
                    len -= 1;
                }
                return Ok(Some(Frame::Chunk { start, len }));
            }

            self.record.extend_from_slice(&self.chunk[start..self.pos]);
            if newline.is_some() {
                let mut len = self.record.len() - 1;
                if len > 0 && self.record[len - 1] == b'\r' {
                    len -= 1;
                }
                return Ok(Some(Frame::Record { len }));
            }
        }
    }
    fn refill(&mut self, b: &mut Budget) -> Result<bool, FrameError> {
        if self.eof {
            return Ok(false);
        }
        if self.pos == self.chunk.len() {
            self.pos = 0;
            self.end = 0;
            // Double only on full logical chunks, independent of short reads.
            // Keep extra read-ahead below 0.4% of the input's memory budget.
            let next = 2 * self.chunk.len();
            if next <= READER_BUFFER_BYTES
                && next as u64 <= b.storage_limit() / 256
                && self.admitted < self.input_limit
            {
                b.charge_work(self.chunk.len() as u64)?;
                b.grow_vec(&mut self.chunk, next)?;
                self.chunk.resize(next, 0);
            }
        }
        // A pipe can stay open indefinitely while proofs need the space.
        b.return_spare();
        let buffered = (self.end - self.pos) as u64;
        let remaining = self
            .input_limit
            .checked_sub(self.admitted)
            .and_then(|n| n.checked_sub(buffered))
            .ok_or(ResourceError::Invariant)?;
        if remaining == 0 {
            if buffered != 0 {
                return Ok(false);
            }
            // A single raw sentinel distinguishes EOF from excess. Never scan or
            // charge it as an admitted chunk, and never request arbitrary suffix.
            let mut sentinel = [0];
            loop {
                match self.reader.read(&mut sentinel) {
                    Ok(0) => {
                        self.eof = true;
                        return Ok(false);
                    }
                    Ok(1) => return Err(ResourceError::InputBytes.into()),
                    Ok(_) => return Err(ResourceError::Invariant.into()),
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => return Err(FrameError::Io(e.kind())),
                }
            }
        }
        let room = self.chunk.len() - self.end;
        let target = self.end + remaining.min(room as u64) as usize;
        loop {
            match self.reader.read(&mut self.chunk[self.end..target]) {
                Ok(0) => {
                    self.eof = true;
                    return Ok(false);
                }
                Ok(n) if n <= target - self.end => {
                    // One unit per logical chunk, even for bytewise input.
                    b.charge_work(n as u64 + u64::from(self.end == 0))?;
                    self.end += n;
                    return Ok(true);
                }
                Ok(_) => return Err(ResourceError::Invariant.into()),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(FrameError::Io(e.kind())),
            }
        }
    }
    pub(crate) fn retire(self, b: &mut Budget) -> Result<(), ResourceError> {
        let a = release(self.chunk, b);
        let c = release(self.record, b);
        a.and(c)
    }
}

/// Find the first LF with eight-byte zero-byte probes. Ordinary safe loads
/// ensure the input boundary never
/// reads padding or crosses the supplied record-cap scan window.
#[inline]
pub(crate) fn find_newline(bytes: &[u8]) -> Option<usize> {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGHS: u64 = 0x8080_8080_8080_8080;
    const LFS: u64 = u64::from_le_bytes([b'\n'; 8]);

    let mut start = 0;
    while start + 32 <= bytes.len() {
        // Four independent u64 probes stay inside the original bounded window.
        // Select the first matching word before locating its first newline.
        let probe = |offset: usize| {
            let word = u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
            let equal = word ^ LFS;
            equal.wrapping_sub(ONES) & !equal & HIGHS
        };
        let m0 = probe(start);
        let m1 = probe(start + 8);
        let m2 = probe(start + 16);
        let m3 = probe(start + 24);
        if (m0 | m1 | m2 | m3) != 0 {
            let (offset, mask) = if m0 != 0 {
                (0, m0)
            } else if m1 != 0 {
                (8, m1)
            } else if m2 != 0 {
                (16, m2)
            } else {
                (24, m3)
            };
            return Some(start + offset + mask.trailing_zeros() as usize / 8);
        }
        start += 32;
    }
    while start + 8 <= bytes.len() {
        let word = u64::from_le_bytes(bytes[start..start + 8].try_into().unwrap());
        let equal = word ^ LFS;
        let mask = equal.wrapping_sub(ONES) & !equal & HIGHS;
        if mask != 0 {
            // The least flagged byte is the first zero byte: subtraction's
            // borrow can flag a later 0x01 only after an earlier actual zero.
            // Little-endian load order makes trailing bits match input order.
            return Some(start + mask.trailing_zeros() as usize / 8);
        }
        start += 8;
    }
    bytes[start..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map(|offset| start + offset)
}
fn release(bytes: Vec<u8>, b: &mut Budget) -> Result<(), ResourceError> {
    let n = bytes.capacity();
    drop(bytes);
    b.release(n as u64)
}
const _: () =
    assert!(INITIAL_READER_BYTES <= READER_BUFFER_BYTES && READER_BUFFER_BYTES <= usize::MAX / 2);

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn complete_lines_are_available_before_the_next_read() {
        let mut b = Budget::new();
        let mut reader = b"first\nsecond\r\npartial".as_slice();
        struct Strict<R>(R, usize);
        impl<R: Read> Read for Strict<R> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.1 += 1;
                if self.1 > 1 {
                    return Err(ErrorKind::BrokenPipe.into());
                }
                self.0.read(buf)
            }
        }
        let mut input = Strict(&mut reader, 0);
        let mut stream = Framer::new(&mut input, &mut b).unwrap();
        assert_eq!(stream.next(&mut b).unwrap(), Some(b"first".as_slice()));
        assert_eq!(stream.next(&mut b).unwrap(), Some(b"second".as_slice()));
        assert_eq!(
            stream.next(&mut b),
            Err(FrameError::Io(ErrorKind::BrokenPipe))
        );
        assert_eq!(stream.admitted_bytes(), 14);
        assert_eq!(
            stream.next(&mut b),
            Err(FrameError::Io(ErrorKind::BrokenPipe))
        );
        assert_eq!(input.1, 2);
    }

    #[test]
    fn small_budgets_keep_the_initial_chunk() {
        let mut b = Budget::with_limit(2 << 20);
        let data = vec![b'a'; 2 * INITIAL_READER_BYTES];
        let mut input = data.as_slice();
        let mut stream = Framer::new(&mut input, &mut b).unwrap();
        assert_eq!(stream.next(&mut b).unwrap(), Some(data.as_slice()));
        assert_eq!(stream.chunk.len(), INITIAL_READER_BYTES);
        stream.retire(&mut b).unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, 0);
    }

    #[test]
    fn fragmentation_preserves_lines_and_capacity_charges() {
        struct Fragmented<'a>(&'a [u8], usize);
        impl Read for Fragmented<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let size = buf.len().min(self.1);
                self.0.read(&mut buf[..size])
            }
        }
        let mut data = vec![b'a'; INITIAL_READER_BYTES - 1];
        data.extend_from_slice(b"\r\nshort\n\n");
        data.extend(std::iter::repeat_n(b'b', 2 * READER_BUFFER_BYTES + 1));
        data.extend_from_slice(b"\nlast");
        let read = |size| {
            let mut b = Budget::new();
            let mut input = Fragmented(&data, size);
            let mut stream = Framer::new(&mut input, &mut b).unwrap();
            assert_eq!(stream.chunk.len(), INITIAL_READER_BYTES);
            let mut rows = Vec::new();
            while let Some(row) = stream.next(&mut b).unwrap() {
                rows.push(row.to_vec());
            }
            assert_eq!(stream.admitted_bytes() as usize, data.len());
            assert_eq!(stream.chunk.len(), READER_BUFFER_BYTES);
            stream.retire(&mut b).unwrap();
            (rows, b.snapshot())
        };
        let expected = read(READER_BUFFER_BYTES);
        assert_eq!(expected.0.len(), 5);
        assert_eq!(expected.0[0].len(), INITIAL_READER_BYTES - 1);
        assert_eq!(expected.0[3].len(), 2 * READER_BUFFER_BYTES + 1);
        for size in [1, 7, 511, READER_BUFFER_BYTES - 1] {
            assert_eq!(read(size), expected);
        }
    }
}
