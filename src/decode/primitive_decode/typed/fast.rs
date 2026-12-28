//! Side-effect-free recognition of lean4export's canonical record layouts.
//!
//! Single-record recognition requires the exact end of the framed line.
//! Application and binder runs recognize the same fields followed by LF inside a bounded
//! chunk window. Numeric lookahead cannot consume the closing punctuation.

use super::*;

struct Cursor<'a> {
    // Unconsumed suffix of the supplied record or physical read window.
    remaining: &'a [u8],
}

impl<'a> Cursor<'a> {
    #[inline(always)]
    fn new(input: &'a [u8]) -> Self {
        Self { remaining: input }
    }

    #[inline(always)]
    fn literal(&mut self, expected: &[u8]) -> Option<()> {
        let (prefix, tail) = self.remaining.split_at_checked(expected.len())?;
        if prefix != expected {
            return None;
        }
        // Alternative literals may be tried after failure: only a complete
        // match commits the cursor advance.
        self.remaining = tail;
        Some(())
    }

    #[inline(always)]
    fn byte(&self) -> Option<u8> {
        self.remaining.first().copied()
    }

    #[inline(always)]
    fn natural(&mut self) -> Option<Nat<'a>> {
        self.natural_with_value().map(|(raw, _)| raw)
    }

    #[inline(always)]
    fn natural_with_value(&mut self) -> Option<(Nat<'a>, u32)> {
        let input = self.remaining;
        let mut at = 0;
        let value = if let Some(bytes) = input.get(..8) {
            let word = u64::from_le_bytes(bytes.try_into().ok()?);
            // Large dense exports commonly use eight-digit references. A known
            // full word needs neither a prefix count nor variable alignment.
            let digits = word ^ 0x3030_3030_3030_3030;
            if (digits | digits.wrapping_add(0x0606_0606_0606_0606)) & 0xf0f0_f0f0_f0f0_f0f0 == 0
                && bytes[0] != b'0'
                && !input.get(8).is_some_and(u8::is_ascii_digit)
            {
                let (raw, tail) = input.split_at(8);
                self.remaining = tail;
                return Some((Nat(raw), reduce_digits(digits) as u32));
            }
            let (head, digits) = digits8(word);
            // digits8 validates the first byte as part of the exact prefix.
            // Empty prefixes fail before constructing a Nat or moving the cursor.
            if digits == 0 || (digits > 1 && bytes[0] == b'0') {
                return None;
            }
            at = digits;
            let mut value = u32::try_from(head).ok()?;
            if digits == 8 && input.get(at).is_some_and(u8::is_ascii_digit) {
                for _ in 0..2 {
                    let Some(byte) = input.get(at).copied() else {
                        break;
                    };
                    if !byte.is_ascii_digit() {
                        break;
                    }
                    value = value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
                    at += 1;
                }
                if input.get(at).is_some_and(u8::is_ascii_digit) {
                    return None;
                }
            }
            value
        } else {
            let mut value = 0_u32;
            while let Some(byte) = input.get(at).copied() {
                if !byte.is_ascii_digit() {
                    break;
                }
                value = value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
                at += 1;
            }
            if at == 0 || (at > 1 && input[0] == b'0') {
                return None;
            }
            value
        };
        let (raw, tail) = input.split_at_checked(at)?;
        self.remaining = tail;
        Some((Nat(raw), value))
    }

    #[inline(always)]
    fn reference(&mut self) -> Option<Ref<'a>> {
        let (raw, number) = self.natural_with_value()?;
        Some(Ref {
            raw,
            slot: Cell::new(RefState::Parsed(number)),
        })
    }

    #[inline(always)]
    fn boolean(&mut self) -> Option<bool> {
        match self.byte()? {
            b't' => self.literal(b"true").map(|()| true),
            b'f' => self.literal(b"false").map(|()| false),
            _ => None,
        }
    }

    /// An unescaped JSON string body, bounded by the logical record. Controls
    /// and escapes fall back; the complete body must be UTF-8.
    fn string(&mut self) -> Option<&'a str> {
        let input = self.remaining;
        let mut at = 0_usize;
        loop {
            if let Some(bytes) = input.get(at..at.checked_add(8)?) {
                let word = u64::from_le_bytes(bytes.try_into().ok()?);
                if has_byte(word, b'"')
                    | has_byte(word, b'\\')
                    | has_less(word, 0x20)
                    | (word & 0x8080_8080_8080_8080)
                    == 0
                {
                    at += 8;
                    continue;
                }
            }
            match input.get(at).copied()? {
                b'"' => {
                    let (body, tail) = input.split_at_checked(at)?;
                    let text = std::str::from_utf8(body).ok()?;
                    self.remaining = tail.get(1..)?;
                    return Some(text);
                }
                b'\\' | 0..=0x1f => return None,
                _ => at += 1,
            }
        }
    }

    /// The validated list span is borrowed from this record; publication still
    /// allocates/resolves it once through the common plan.
    fn references(&mut self) -> Option<Refs<'a>> {
        let input = self.remaining;
        self.literal(b"[")?;
        let mut count = 0_usize;
        if self.byte()? != b']' {
            loop {
                self.natural()?;
                count = count.checked_add(1)?;
                match self.byte()? {
                    b',' => self.remaining = self.remaining.get(1..)?,
                    b']' => break,
                    _ => return None,
                }
            }
        }
        self.literal(b"]")?;
        // remaining is a suffix obtained only by checked splits above.
        let consumed = input.len().checked_sub(self.remaining.len())?;
        Some(Refs::Canonical {
            bytes: input.get(..consumed)?,
            count,
        })
    }

    #[inline(always)]
    fn finish<T, R>(&self, value: T, found: impl FnOnce(T) -> R) -> Option<R> {
        self.remaining.is_empty().then(|| found(value))
    }
}

/// Leading decimal digits of a little-endian word, converted eight at a time.
/// This is Lemire's multiply-shift SWAR conversion in safe integer operations.
#[inline(always)]
fn digits8(word: u64) -> (u64, usize) {
    let digits = word ^ 0x3030_3030_3030_3030;
    let non_digit = (digits | digits.wrapping_add(0x0606_0606_0606_0606)) & 0xf0f0_f0f0_f0f0_f0f0;
    let count = (non_digit.trailing_zeros() >> 3) as usize;
    let value = digits.wrapping_shl((64 - 8 * count) as u32) & ((count != 0) as u64).wrapping_neg();
    (reduce_digits(value), count)
}

#[inline(always)]
fn reduce_digits(mut value: u64) -> u64 {
    value = value.wrapping_mul(2561) >> 8;
    value = (value & 0x00ff_00ff_00ff_00ff).wrapping_mul(6_553_601) >> 16;
    value = (value & 0x0000_ffff_0000_ffff).wrapping_mul(42_949_672_960_001) >> 32;
    value
}

#[inline(always)]
fn has_byte(word: u64, byte: u8) -> u64 {
    has_less(word ^ (0x0101_0101_0101_0101 * u64::from(byte)), 1)
}

#[inline(always)]
fn has_less(word: u64, value: u8) -> u64 {
    word.wrapping_sub(0x0101_0101_0101_0101 * u64::from(value)) & !word & 0x8080_8080_8080_8080
}

fn object<T>(fields: T) -> ObjectOnly<T> {
    ObjectOnly(fields)
}

// Shared grammar. The ordinary caller requires end of line; the run caller
// requires a physical LF inside the current bounded read window.
struct AppTokens<'a> {
    function: (Nat<'a>, u32),
    argument: (Nat<'a>, u32),
    id: (Nat<'a>, u32),
}
impl<'a> Cursor<'a> {
    #[inline(always)]
    fn app_tokens(&mut self) -> Option<AppTokens<'a>> {
        self.literal(br#"{"app":{"arg":"#)?;
        let argument = self.natural_with_value()?;
        self.literal(br#","fn":"#)?;
        let function = self.natural_with_value()?;
        self.literal(br#"},"ie":"#)?;
        let id = self.natural_with_value()?;
        self.literal(b"}")?;
        Some(AppTokens {
            function,
            argument,
            id,
        })
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
#[inline(always)]
fn reduce_four(digits: std::arch::x86_64::__m256i) -> [u32; 4] {
    use std::arch::x86_64::{
        _mm256_extract_epi32, _mm256_madd_epi16, _mm256_maddubs_epi16, _mm256_packs_epi32,
        _mm256_set1_epi16, _mm256_set1_epi32,
    };
    // SAFETY: AVX2 is enabled. Each 64-bit lane holds up to eight
    // validated digit values, padded on the left with zeroes.
    unsafe {
        let pairs = _mm256_maddubs_epi16(digits, _mm256_set1_epi16(0x010a));
        let groups = _mm256_madd_epi16(pairs, _mm256_set1_epi32(0x0001_0064));
        // Each four-digit group fits exactly in a signed 16-bit lane.
        let shorts = _mm256_packs_epi32(groups, groups);
        let values = _mm256_madd_epi16(shorts, _mm256_set1_epi32(0x0001_2710));
        [
            _mm256_extract_epi32::<0>(values) as u32,
            _mm256_extract_epi32::<1>(values) as u32,
            _mm256_extract_epi32::<4>(values) as u32,
            _mm256_extract_epi32::<5>(values) as u32,
        ]
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
mod grammar {
    use super::DenseApp;
    use std::arch::x86_64::{
        _mm256_and_si256, _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8,
        _mm256_or_si256, _mm256_set_epi64x, _mm256_set1_epi8, _mm256_sub_epi8, _mm256_subs_epu8,
        _mm256_testz_si256,
    };

    // A canonical row contains three numbers, each 1..=9 digits. For
    // every width triple precompute the admissible interval at each byte.
    // Literals have a single value, leading digits cannot be zero on a
    // multi-digit field, and bytes beyond LF permit the entire byte range.
    const WINDOW: usize = 55;
    const PREFIX: &[u8; 8] = br#"{"app":{"#;
    const TAIL: usize = WINDOW - PREFIX.len();
    // Keep both range checks within a cache line. The digit mask
    // straddles the boundary, but its two lines are already needed.
    #[repr(C, align(64))]
    #[derive(Clone, Copy)]
    struct Pattern {
        low: [u8; TAIL],
        digits: [u8; 32],
        span: [u8; TAIL],
    }
    const _: () = assert!(std::mem::size_of::<Pattern>() == 128);
    impl Pattern {
        const EMPTY: Self = Self {
            low: [0; TAIL],
            span: [255; TAIL],
            digits: [0; 32],
        };
        const fn literal(&mut self, at: usize, s: &[u8]) -> usize {
            let mut i = 0;
            while i < s.len() {
                self.low[at + i] = s[i];
                self.span[at + i] = 0;
                i += 1;
            }
            at + s.len()
        }
        const fn number(&mut self, lane: usize, at: usize, last: usize) -> usize {
            let mut i = 0;
            while i <= last {
                let nonzero = (last != 0 && i == 0) as u8;
                self.low[at + i] = b'0' + nonzero;
                self.span[at + i] = 9 - nonzero;
                // Only the last eight digits fit in the 64-bit input word.
                if i + 8 > last {
                    self.digits[8 * lane + 7 + i - last] = 15;
                }
                i += 1;
            }
            at + last + 1
        }
        const fn app(x: usize, f: usize, i: usize) -> Self {
            let mut row = Self::EMPTY;
            let at = row.literal(0, br#""arg":"#);
            let at = row.number(0, at, x);
            let at = row.literal(at, br#","fn":"#);
            let at = row.number(1, at, f);
            let at = row.literal(at, br#"},"ie":"#);
            let at = row.number(2, at, i);
            let at = row.literal(at, b"}");
            // Three 9-digit fields put LF just beyond the second load.
            if at < TAIL {
                row.literal(at, b"\n");
            }
            row
        }
    }
    // For widths a+1, f+1, i+1 the offsets in our two loads are
    // x = 7+a, y = a+f, z = 8+a+f+i. The lowest three bits of
    // this sum determine a. Given a, the next three determine f,
    // then the last three determine i. No width subtraction or
    // individual masks are needed when reading a row.
    #[inline(always)]
    const fn key(x: usize, y: usize, z: usize) -> usize {
        (x + 8 * (y + 8 * z)) & 511
    }

    static PATTERNS: [Pattern; 512] = {
        let mut table = [Pattern::EMPTY; 512];
        let mut seen = [false; 512];
        let mut i = 0;
        while i < table.len() {
            let (a, f, n) = (i & 7, (i >> 3) & 7, i >> 6);
            let k = key(7 + a, a + f, 8 + a + f + n);
            assert!(!seen[k]);
            seen[k] = true;
            table[k] = Pattern::app(a, f, n);
            i += 1;
        }
        table
    };

    #[inline]
    pub(super) fn packed_app(input: &[u8]) -> Option<(usize, DenseApp)> {
        let line = input.first_chunk::<WINDOW>()?;
        if &line[..PREFIX.len()] != PREFIX {
            return None;
        }
        // The first load starts eight bytes into the row. The first
        // comma's relative offset is also the absolute start of the
        // eight-byte word ending with the final argument digit.
        // SAFETY: AVX2 is enabled. Both 32-byte loads at 8 and 23
        // fit the 55-byte input.
        unsafe {
            let first = _mm256_loadu_si256(line[PREFIX.len()..].as_ptr().cast());
            let last = _mm256_loadu_si256(line[23..].as_ptr().cast());
            let comma = _mm256_set1_epi8(b',' as i8);
            let x = _mm256_movemask_epi8(_mm256_cmpeq_epi8(first, comma)).trailing_zeros() as usize;
            let y = _mm256_movemask_epi8(_mm256_cmpeq_epi8(last, comma)).trailing_zeros() as usize;
            let z = _mm256_movemask_epi8(_mm256_cmpeq_epi8(last, _mm256_set1_epi8(b'\n' as i8)))
                .trailing_zeros() as usize;
            // A wide operand in a dense run implies a wide ID. With
            // nine ID digits, LF lies 16 bytes past the second comma.
            // If the first comma is also visible to the second load,
            // the distance from that earlier comma is greater still.
            if z >= y + 16 {
                return wide(input, x, z);
            }
            // Invalid positions can alias a valid shape. Require every
            // byte through LF to match, including all delimiters, before
            // using the actual positions to load any number.
            let row = &PATTERNS[key(x, y, z)];
            decode(line, row, [x, y, z])
        }
    }

    #[inline(never)]
    fn wide(input: &[u8], x: usize, z: usize) -> Option<(usize, DenseApp)> {
        static WIDE: [Pattern; 81] = {
            let mut table = [Pattern::EMPTY; 81];
            let mut i = 0;
            while i < table.len() {
                table[i] = Pattern::app(i % 9, i / 9, 8);
                i += 1;
            }
            table
        };
        let y = z.checked_sub(16)?;
        let a = x.checked_sub(7)?;
        let f = y.checked_sub(a)?;
        if a > 8 || f > 8 || (z == 32 && input.get(WINDOW) != Some(&b'\n')) {
            return None;
        }
        let line = input.first_chunk::<WINDOW>()?;
        let (len, mut app) = decode(line, &WIDE[a + 9 * f], [x, y, z])?;
        // Validation includes the leading digits of each wide field.
        // Each completed value is bounded by 999_999_999.
        let high = |at: usize| u32::from(line[at] & 15) * 100_000_000;
        if a == 8 {
            app.argument += high(14);
        }
        if f == 8 {
            app.function += high(21 + a);
        }
        app.id += high(29 + y);
        Some((len, app))
    }

    #[inline(always)]
    fn decode(
        line: &[u8; WINDOW],
        row: &Pattern,
        [x, y, z]: [usize; 3],
    ) -> Option<(usize, DenseApp)> {
        // SAFETY: AVX2 is enabled. Both 32-byte loads at 8 and 23
        // fit the 55-byte input, as do offsets 0 and 15 in each
        // 47-byte pattern. The digit mask is exactly 32 bytes.
        unsafe {
            let first = _mm256_loadu_si256(line[PREFIX.len()..].as_ptr().cast());
            let last = _mm256_loadu_si256(line[23..].as_ptr().cast());
            let excess = |v, at: usize| {
                let low = _mm256_loadu_si256(row.low[at..].as_ptr().cast());
                let span = _mm256_loadu_si256(row.span[at..].as_ptr().cast());
                _mm256_subs_epu8(_mm256_sub_epi8(v, low), span)
            };
            let errors = _mm256_or_si256(excess(first, 0), excess(last, 15));
            if _mm256_testz_si256(errors, errors) == 0 {
                return None;
            }
            let word = |at: usize| Some(i64::from_le_bytes(*line.get(at..)?.first_chunk()?));
            let raw = _mm256_set_epi64x(0, word(14 + z)?, word(14 + y)?, word(x)?);
            let digits = _mm256_and_si256(raw, _mm256_loadu_si256(row.digits.as_ptr().cast()));
            let [argument, function, id, _] = super::reduce_four(digits);
            Some((
                24 + z,
                DenseApp {
                    argument,
                    function,
                    id,
                },
            ))
        }
    }
}
#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
use grammar::packed_app;

pub(in crate::decode::primitive_decode) fn app_line(
    input: &[u8],
) -> Option<(usize, super::DenseApp)> {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    if let Some(result) = packed_app(input) {
        return Some(result);
    }
    scalar_app_line(input)
}
fn scalar_app_line(input: &[u8]) -> Option<(usize, super::DenseApp)> {
    let mut c = Cursor::new(input);
    let fields = c.app_tokens()?;
    c.literal(b"\n")?;
    Some((
        input.len() - c.remaining.len(),
        super::DenseApp {
            function: fields.function.1,
            argument: fields.argument.1,
            id: fields.id.1,
        },
    ))
}

#[inline(always)]
fn app<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    let fields = c.app_tokens()?;
    let reference = |(raw, number)| Ref {
        raw,
        slot: Cell::new(RefState::Parsed(number)),
    };
    let function = reference(fields.function);
    let arg = reference(fields.argument);
    let (id, id_number) = fields.id;
    c.finish(
        Plan::Syntax {
            id,
            id_number: Some(id_number),
            payload: SyntaxPlan::App(object(AppFields {
                f_fn: function,
                f_arg: arg,
            })),
        },
        found,
    )
}

struct BinderTokens<'a> {
    name: (Nat<'a>, u32),
    ty: (Nat<'a>, u32),
    body: (Nat<'a>, u32),
    info: BinderInfo,
}

impl<'a> BinderTokens<'a> {
    fn plan(self, pi: bool) -> SyntaxPlan<'a> {
        let reference = |(raw, number)| Ref {
            raw,
            slot: Cell::new(RefState::Parsed(number)),
        };
        SyntaxPlan::Binder(
            pi,
            object(BinderFields {
                f_name: reference(self.name),
                f_type: reference(self.ty),
                f_body: reference(self.body),
                f_binder_info: Cow::Borrowed(match self.info {
                    BinderInfo::Default => "default",
                    BinderInfo::Implicit => "implicit",
                    BinderInfo::StrictImplicit => "strictImplicit",
                    BinderInfo::InstanceImplicit => "instImplicit",
                }),
            }),
        )
    }
}

#[inline(always)]
fn binder_info(c: &mut Cursor<'_>) -> Option<BinderInfo> {
    // Matching the entire literal proves the UTF-8 binder spelling and the
    // following JSON field delimiter together. Escapes use the ordinary parser.
    match c.byte()? {
        b'd' => c
            .literal(br#"default","body":"#)
            .map(|()| BinderInfo::Default),
        b's' => c
            .literal(br#"strictImplicit","body":"#)
            .map(|()| BinderInfo::StrictImplicit),
        b'i' if c.remaining.get(1) == Some(&b'm') => c
            .literal(br#"implicit","body":"#)
            .map(|()| BinderInfo::Implicit),
        b'i' => c
            .literal(br#"instImplicit","body":"#)
            .map(|()| BinderInfo::InstanceImplicit),
        _ => None,
    }
}

#[inline(always)]
fn binder_fields<'a>(c: &mut Cursor<'a>) -> Option<BinderTokens<'a>> {
    let info = binder_info(c)?;
    let body = c.natural_with_value()?;
    c.literal(b",\"name\":")?;
    let name = c.natural_with_value()?;
    c.literal(b",\"type\":")?;
    let ty = c.natural_with_value()?;
    Some(BinderTokens {
        name,
        ty,
        body,
        info,
    })
}

#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
#[inline(always)]
fn four_decimals(raw: [i64; 4], spans: [usize; 4]) -> Option<[u32; 4]> {
    use std::arch::x86_64::{
        _mm256_and_si256, _mm256_cmpeq_epi8, _mm256_or_si256, _mm256_set_epi64x, _mm256_set1_epi8,
        _mm256_set1_epi64x, _mm256_setzero_si256, _mm256_slli_epi64, _mm256_sllv_epi64,
        _mm256_sub_epi64, _mm256_subs_epu8, _mm256_testz_si256, _mm256_xor_si256,
    };
    // Each lane starts at its first digit and has length span + 1.
    // The shift discards any bytes of subsequent punctuation or fields.
    debug_assert!(spans.iter().all(|&n| n <= 7));
    // SAFETY: AVX2 is enabled at compile time. Only register operations.
    unsafe {
        let raw = _mm256_set_epi64x(raw[3], raw[2], raw[1], raw[0]);
        let spans = _mm256_set_epi64x(
            spans[3] as i64,
            spans[2] as i64,
            spans[1] as i64,
            spans[0] as i64,
        );
        let ascii = _mm256_xor_si256(raw, _mm256_set1_epi8(b'0' as i8));
        let zero = _mm256_setzero_si256();
        // The low byte of each lane is the first digit. A leading
        // zero is permitted only in a single-byte field (span zero).
        let leading = _mm256_and_si256(_mm256_cmpeq_epi8(ascii, zero), spans);
        let shifts = _mm256_slli_epi64::<3>(_mm256_sub_epi64(_mm256_set1_epi64x(7), spans));
        let digits = _mm256_sllv_epi64(ascii, shifts);
        let excess = _mm256_subs_epu8(digits, _mm256_set1_epi8(9));
        let invalid = _mm256_or_si256(leading, excess);
        if _mm256_testz_si256(invalid, invalid) == 0 {
            return None;
        }
        Some(reduce_four(digits))
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
#[inline]
fn packed_binder(input: &[u8]) -> Option<(usize, DenseBinder)> {
    use std::arch::x86_64::{
        _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8, _mm256_set1_epi8,
    };
    // Locate an id either before the binder or at its end. Only the first
    // non-digit matters: a carry out of that byte cannot change its index.
    #[inline]
    fn ordinal(input: &[u8]) -> Option<(i64, usize)> {
        let word = u64::from_le_bytes(*input.first_chunk()?);
        let digits = word ^ 0x3030_3030_3030_3030;
        let stop = (digits | digits.wrapping_add(0x0606_0606_0606_0606)) & 0xf0f0_f0f0_f0f0_f0f0;
        let width = stop.trailing_zeros() as usize / 8;
        (width != 0).then_some((word as i64, width))
    }
    let mut c = Cursor::new(input);
    let before = match input.get(2)? {
        b'f' => {
            c.literal(br#"{"forallE":{"binderInfo":""#)?;
            None
        }
        b'i' => {
            c.literal(br#"{"ie":"#)?;
            let id = ordinal(c.remaining)?;
            c.remaining = &c.remaining[id.1..];
            c.literal(br#","lam":{"binderInfo":""#)?;
            Some(id)
        }
        _ => return None,
    };
    let info = binder_info(&mut c)?;
    // With 1..=8 digits each, the two commas lie in 1..=8 and
    // 10..=24. The object ends in 19..=40. At most 17 bytes follow.
    let bytes = c.remaining.first_chunk::<57>()?;
    // SAFETY: AVX2 is enabled and both loads (0..32, 19..51) lie
    // entirely in bytes, even when the record is shorter.
    let (commas, closes) = unsafe {
        let first = _mm256_loadu_si256(bytes.as_ptr().cast());
        let last = _mm256_loadu_si256(bytes[19..].as_ptr().cast());
        (
            _mm256_movemask_epi8(_mm256_cmpeq_epi8(first, _mm256_set1_epi8(b',' as i8))) as u32,
            _mm256_movemask_epi8(_mm256_cmpeq_epi8(last, _mm256_set1_epi8(b'}' as i8))) as u32,
        )
    };
    let x = commas.trailing_zeros() as usize;
    let y = (commas & commas.wrapping_sub(1)).trailing_zeros() as usize;
    let z = 19 + closes.trailing_zeros() as usize;
    let b = x.wrapping_sub(1);
    let n = y.wrapping_sub(x + 9);
    let t = z.wrapping_sub(y + 9);
    if (b | n | t) > 7 {
        return None;
    }
    if (&bytes[x..x + 8] != br#","name":"#) | (&bytes[y..y + 8] != br#","type":"#) {
        return None;
    }
    let (id, width, end) = if let Some((id, width)) = before {
        if &bytes[z..z + 3] != b"}}\n" {
            return None;
        }
        (id, width, z + 3)
    } else {
        if &bytes[z..z + 7] != br#"},"ie":"# {
            return None;
        }
        let (id, width) = ordinal(&bytes[z + 7..])?;
        let at = z + 7 + width;
        if &bytes[at..at + 2] != b"}\n" {
            return None;
        }
        (id, width, at + 2)
    };
    let word = |at: usize| Some(i64::from_le_bytes(*bytes.get(at..)?.first_chunk()?));
    let [body, name, ty, id] = four_decimals(
        [word(0)?, word(x + 8)?, word(y + 8)?, id],
        [b, n, t, width - 1],
    )?;
    Some((
        input.len() - c.remaining.len() + end,
        DenseBinder {
            id,
            pi: before.is_none(),
            name,
            ty,
            body,
            info,
        },
    ))
}

pub(super) fn binder_line(input: &[u8]) -> Option<(usize, DenseBinder)> {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    if let Some(row) = packed_binder(input) {
        return Some(row);
    }
    scalar_binder_line(input)
}

fn scalar_binder_line(input: &[u8]) -> Option<(usize, DenseBinder)> {
    let mut c = Cursor::new(input);
    let (fields, id, pi) = match input.get(2)? {
        b'f' => {
            c.literal(br#"{"forallE":{"binderInfo":""#)?;
            let fields = binder_fields(&mut c)?;
            c.literal(br#"},"ie":"#)?;
            (fields, c.natural_with_value()?.1, true)
        }
        b'i' => {
            c.literal(br#"{"ie":"#)?;
            let id = c.natural_with_value()?.1;
            c.literal(br#","lam":{"binderInfo":""#)?;
            let fields = binder_fields(&mut c)?;
            c.literal(b"}")?;
            (fields, id, false)
        }
        _ => return None,
    };
    c.literal(b"}\n")?;
    Some((
        input.len() - c.remaining.len(),
        DenseBinder {
            id,
            pi,
            info: fields.info,
            name: fields.name.1,
            ty: fields.ty.1,
            body: fields.body.1,
        },
    ))
}

#[inline(always)]
fn pi<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    c.literal(b"{\"forallE\":{\"binderInfo\":\"")?;
    let fields = binder_fields(&mut c)?;
    c.literal(b"},\"ie\":")?;
    let (id, id_number) = c.natural_with_value()?;
    c.literal(b"}")?;
    c.finish(
        Plan::Syntax {
            id,
            id_number: Some(id_number),
            payload: fields.plan(true),
        },
        found,
    )
}

#[inline(always)]
fn bvar<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    c.literal(b"{\"bvar\":")?;
    let index = c.natural()?;
    c.literal(b",\"ie\":")?;
    let (id, id_number) = c.natural_with_value()?;
    c.literal(b"}")?;
    c.finish(
        Plan::Syntax {
            id,
            id_number: Some(id_number),
            payload: SyntaxPlan::Bvar(index),
        },
        found,
    )
}

#[inline(always)]
fn level<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    c.literal(b"{\"il\":")?;
    let (id, id_number) = c.natural_with_value()?;
    let payload = if c.literal(b",\"succ\":").is_some() {
        SyntaxPlan::Succ(c.reference()?)
    } else if c.literal(b",\"param\":").is_some() {
        SyntaxPlan::Param(c.reference()?)
    } else {
        let imax = if c.literal(b",\"imax\":[").is_some() {
            true
        } else {
            c.literal(b",\"max\":[")?;
            false
        };
        let first = c.reference()?;
        c.literal(b",")?;
        let second = c.reference()?;
        c.literal(b"]")?;
        SyntaxPlan::Max(imax, [first, second])
    };
    c.literal(b"}")?;
    c.finish(
        Plan::Syntax {
            id,
            id_number: Some(id_number),
            payload,
        },
        found,
    )
}

#[inline(always)]
fn expression_id_first<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    c.literal(b"{\"ie\":")?;
    let (id, id_number) = c.natural_with_value()?;
    c.literal(b",\"")?;
    let payload = if c.literal(b"sort\":").is_some() {
        SyntaxPlan::Sort(c.reference()?)
    } else if c.literal(b"lam\":{\"binderInfo\":\"").is_some() {
        let fields = binder_fields(&mut c)?;
        c.literal(b"}")?;
        fields.plan(false)
    } else if c.literal(b"letE\":{\"body\":").is_some() {
        let body = c.reference()?;
        c.literal(b",\"name\":")?;
        let name = c.reference()?;
        c.literal(b",\"nondep\":")?;
        let nondep = c.boolean()?;
        c.literal(b",\"type\":")?;
        let ty = c.reference()?;
        c.literal(b",\"value\":")?;
        let value = c.reference()?;
        c.literal(b"}")?;
        SyntaxPlan::Let(object(LetFields {
            f_name: name,
            f_type: ty,
            f_value: value,
            f_body: body,
            f_nondep: nondep,
        }))
    } else if c.literal(b"proj\":{\"idx\":").is_some() {
        let index = c.natural()?;
        c.literal(b",\"struct\":")?;
        let structure = c.reference()?;
        c.literal(b",\"typeName\":")?;
        let type_name = c.reference()?;
        c.literal(b"}")?;
        SyntaxPlan::Projection(object(ProjectionFields {
            f_type_name: type_name,
            f_idx: index,
            f_struct: structure,
        }))
    } else {
        let natural = if c.literal(b"natVal\":\"").is_some() {
            true
        } else {
            c.literal(b"strVal\":\"")?;
            false
        };
        let text = c.string()?;
        if natural && (text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit())) {
            return None;
        }
        if natural {
            SyntaxPlan::NatVal(Cow::Borrowed(text))
        } else {
            SyntaxPlan::StrVal(Cow::Borrowed(text))
        }
    };
    c.literal(b"}")?;
    c.finish(
        Plan::Syntax {
            id,
            id_number: Some(id_number),
            payload,
        },
        found,
    )
}

struct NameTokens<'a> {
    id: Nat<'a>,
    number: u32,
    prefix: Ref<'a>,
    component: Component<'a>,
}

#[inline(always)]
fn name_tokens(input: &[u8]) -> Option<(usize, NameTokens<'_>)> {
    let mut c = Cursor::new(input);
    c.literal(br#"{"in":"#)?;
    let (id, number) = c.natural_with_value()?;
    let (prefix, component) = if c.literal(br#","str":{"pre":"#).is_some() {
        let prefix = c.reference()?;
        c.literal(br#","str":""#)?;
        (prefix, Component::String(c.string()?))
    } else {
        c.literal(br#","num":{"i":"#)?;
        let value = c.natural()?;
        c.literal(br#","pre":"#)?;
        (c.reference()?, Component::Number(value.0))
    };
    c.literal(b"}}")?;
    Some((
        input.len() - c.remaining.len(),
        NameTokens {
            id,
            number,
            prefix,
            component,
        },
    ))
}

#[inline(always)]
fn name<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let (len, row) = name_tokens(input)?;
    if len != input.len() {
        return None;
    }
    let payload = match row.component {
        Component::String(text) => SyntaxPlan::NameStr(object(NameStrFields {
            f_pre: row.prefix,
            f_str: Cow::Borrowed(text),
        })),
        Component::Number(value) => SyntaxPlan::NameNum(object(NameNumFields {
            f_pre: row.prefix,
            f_i: Nat(value),
        })),
    };
    Some(found(Plan::Syntax {
        id: row.id,
        id_number: Some(row.number),
        payload,
    }))
}

pub(super) fn name_line(input: &[u8]) -> Option<(usize, DenseName<'_>)> {
    let (len, row) = name_tokens(input)?;
    let RefState::Parsed(prefix) = row.prefix.slot.get() else {
        return None;
    };
    (input.get(len) == Some(&b'\n')).then_some((
        len + 1,
        DenseName {
            id: row.number,
            prefix,
            component: row.component,
        },
    ))
}

/// The empty universe list needs no side storage or level resolution.
pub(super) fn monomorphic_line(input: &[u8]) -> Option<(usize, u32, u32)> {
    let mut c = Cursor::new(input);
    c.literal(br#"{"const":{"name":"#)?;
    let name = c.natural_with_value()?.1;
    c.literal(br#","us":[]},"ie":"#)?;
    let id = c.natural_with_value()?.1;
    c.literal(b"}\n")?;
    Some((input.len() - c.remaining.len(), id, name))
}

#[inline(always)]
fn constant<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    c.literal(b"{\"const\":{\"name\":")?;
    let name = c.reference()?;
    c.literal(b",\"us\":")?;
    let universes = c.references()?;
    c.literal(b"},\"ie\":")?;
    let (id, id_number) = c.natural_with_value()?;
    c.literal(b"}")?;
    c.finish(
        Plan::Syntax {
            id,
            id_number: Some(id_number),
            payload: SyntaxPlan::Constant(object(ConstantFields {
                f_name: name,
                f_us: universes,
            })),
        },
        found,
    )
}

#[inline(always)]
fn theorem<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    c.literal(b"{\"thm\":{\"all\":")?;
    let all = c.references()?;
    c.literal(b",\"levelParams\":")?;
    let parameters = c.references()?;
    c.literal(b",\"name\":")?;
    let name = c.reference()?;
    c.literal(b",\"type\":")?;
    let ty = c.reference()?;
    c.literal(b",\"value\":")?;
    let value = c.reference()?;
    c.literal(b"}}")?;
    c.finish(
        Plan::Theorem(object(TheoremFields {
            f_name: name,
            f_level_params: parameters,
            f_type: ty,
            f_value: value,
            f_all: all,
        })),
        found,
    )
}

#[inline(always)]
fn definition<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    c.literal(b"{\"def\":{\"all\":")?;
    let all = c.references()?;
    c.literal(b",\"hints\":")?;
    let hint = if c.literal(b"{\"regular\":").is_some() {
        let regular = c.natural()?;
        c.literal(b"}")?;
        Hint::Regular(object(RegularHintFields { f_regular: regular }))
    } else if c.literal(b"\"opaque\"").is_some() {
        Hint::String(Cow::Borrowed("opaque"))
    } else {
        c.literal(b"\"abbrev\"")?;
        Hint::String(Cow::Borrowed("abbrev"))
    };
    c.literal(b",\"levelParams\":")?;
    let parameters = c.references()?;
    c.literal(b",\"name\":")?;
    let name = c.reference()?;
    c.literal(b",\"safety\":\"")?;
    let safety = c.string()?;
    if !matches!(safety, "safe" | "unsafe" | "partial") {
        return None;
    }
    c.literal(b",\"type\":")?;
    let ty = c.reference()?;
    c.literal(b",\"value\":")?;
    let value = c.reference()?;
    c.literal(b"}}")?;
    c.finish(
        Plan::Definition(object(DefinitionFields {
            f_name: name,
            f_level_params: parameters,
            f_type: ty,
            f_value: value,
            f_hints: hint,
            f_safety: Cow::Borrowed(safety),
            f_all: all,
        })),
        found,
    )
}

#[inline(always)]
fn opaque<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    c.literal(b"{\"opaque\":{\"all\":")?;
    let all = c.references()?;
    c.literal(b",\"isUnsafe\":")?;
    let is_unsafe = c.boolean()?;
    c.literal(b",\"levelParams\":")?;
    let parameters = c.references()?;
    c.literal(b",\"name\":")?;
    let name = c.reference()?;
    c.literal(b",\"type\":")?;
    let ty = c.reference()?;
    c.literal(b",\"value\":")?;
    let value = c.reference()?;
    c.literal(b"}}")?;
    c.finish(
        Plan::Opaque(object(OpaqueFields {
            f_name: name,
            f_level_params: parameters,
            f_type: ty,
            f_value: value,
            f_is_unsafe: is_unsafe,
            f_all: all,
        })),
        found,
    )
}

#[inline(always)]
pub(super) fn recognize_with<'a, R>(
    input: &'a [u8],
    found: impl FnOnce(Plan<'a>) -> R,
) -> Option<R> {
    match (input.get(2), input.get(3)) {
        (Some(b'a'), _) => app(input, found),
        (Some(b'f'), _) => pi(input, found),
        (Some(b'b'), _) => bvar(input, found),
        (Some(b'i'), Some(b'l')) => level(input, found),
        (Some(b'i'), Some(b'e')) => expression_id_first(input, found),
        (Some(b'i'), Some(b'n')) => name(input, found),
        (Some(b'c'), _) => constant(input, found),
        (Some(b't'), _) => theorem(input, found),
        (Some(b'd'), _) => definition(input, found),
        (Some(b'o'), _) => opaque(input, found),
        _ => None,
    }
}

#[cfg(all(test, target_arch = "x86_64", target_feature = "avx2"))]
mod packed_tests {
    use super::*;
    fn binder_values(
        result: Option<(usize, DenseBinder)>,
    ) -> Option<(usize, bool, BinderInfo, [u32; 4])> {
        result.map(|(len, b)| (len, b.pi, b.info, [b.body, b.name, b.ty, b.id]))
    }
    fn record(pi: bool, info: &str, [body, name, ty, id]: [&str; 4]) -> String {
        let fields =
            format!(r#"{{"binderInfo":"{info}","body":{body},"name":{name},"type":{ty}}}"#);
        if pi {
            format!("{{\"forallE\":{fields},\"ie\":{id}}}\n")
        } else {
            format!("{{\"ie\":{id},\"lam\":{fields}}}\n")
        }
    }

    #[test]
    fn packed_binders_accept_each_numeric_width_and_field_order() {
        let widths = [
            "0", "51", "208", "1321", "10999", "100069", "5300150", "99999999",
        ];
        for pi in [false, true] {
            for i in 0usize..4096 {
                let fields = [0, 3, 6, 9].map(|shift| widths[(i >> shift) & 7]);
                let mut wire = record(pi, "default", fields);
                wire.push_str(&record(!pi, "implicit", fields));
                let line = wire.as_bytes();
                let actual = binder_values(packed_binder(line));
                assert!(actual.is_some());
                assert_eq!(actual, binder_values(scalar_binder_line(line)));
            }
        }
    }

    #[test]
    fn packed_binders_reject_noncanonical_digits_and_misplaced_punctuation() {
        for pi in [false, true] {
            for info in ["default", "strictImplicit", "implicit", "instImplicit"] {
                let mut wire = record(pi, info, ["0", "8111111", "368", "10000000"]).into_bytes();
                let end = wire.len();
                wire.extend_from_within(..);
                assert!(packed_binder(&wire).is_some());
                for n in 0..=wire.len() {
                    let part = &wire[..n];
                    assert_eq!(
                        binder_values(binder_line(part)),
                        binder_values(scalar_binder_line(part))
                    );
                }
                for pos in 0..end {
                    let old = wire[pos];
                    for byte in [
                        0, b'0', b'6', b'9', b',', b'"', b'}', b'\n', b'/', b':', 0xff,
                    ] {
                        wire[pos] = byte;
                        assert_eq!(
                            binder_values(binder_line(&wire)),
                            binder_values(scalar_binder_line(&wire))
                        );
                    }
                    wire[pos] = old;
                }
            }
            for value in ["01", "123456789", "4294967295", "4294967296", ""] {
                let mut wire = record(pi, "default", [value; 4]);
                wire.push_str(&record(!pi, "default", ["1"; 4]));
                assert!(packed_binder(wire.as_bytes()).is_none());
                assert_eq!(
                    binder_values(binder_line(wire.as_bytes())),
                    binder_values(scalar_binder_line(wire.as_bytes()))
                );
            }
        }
    }

    fn values(result: Option<(usize, super::DenseApp)>) -> Option<(usize, [u32; 3])> {
        result.map(|(used, fields)| (used, [fields.argument, fields.function, fields.id]))
    }

    #[test]
    fn every_application_shape_enforces_the_scalar_byte_classes() {
        for row in 0usize..512 {
            let [a, f, i] = [0, 3, 6].map(|shift| &"12345678"[..1 + ((row >> shift) & 7)]);
            let mut data =
                format!("{{\"app\":{{\"arg\":{a},\"fn\":{f}}},\"ie\":{i}}}\n").into_bytes();
            let len = data.len();
            data.resize(55, b',');
            let expected = values(scalar_app_line(&data));
            assert!(expected.is_some());
            assert_eq!(values(packed_app(&data)), expected);
            for pos in 0..data.len() {
                let old = data[pos];
                for byte in [0, b'/', b'0', b'9', b':', b'\n', 0xff] {
                    data[pos] = byte;
                    let result = values(packed_app(&data));
                    if pos >= len {
                        assert_eq!(result, expected);
                    } else {
                        assert_eq!(result, values(scalar_app_line(&data)));
                    }
                }
                data[pos] = old;
            }
        }
    }

    #[test]
    fn aliased_positions_cannot_authorize_a_different_width() {
        for [a, f, i] in [
            ["100000000", "2", "1"],
            ["1", "100000000", "2"],
            ["1", "2", "1000000000"],
            ["1", "2", "000000001"],
            ["1", "2", "1        "],
        ] {
            let mut line =
                format!("{{\"app\":{{\"arg\":{a},\"fn\":{f}}},\"ie\":{i}}}\n").into_bytes();
            line.resize(80, b'0');
            assert!(packed_app(&line).is_none());
            assert_eq!(values(app_line(&line)), values(scalar_app_line(&line)));
        }
    }

    #[test]
    fn packed_boundaries_never_borrow_a_delimiter_from_the_next_record() {
        let next = b"{\"ie\":3,\"app\":{\"arg\":1,\"fn\":2}}\n";
        for (a, f, id) in [
            ("0", "1", "2"),
            ("9", "22222222", "99999999"),
            ("20000000", "0", "20"),
            ("9", "7", "100000000"),
            ("198720021", "901", "200000000"),
            ("1", "910000000", "911911911"),
            ("198720021", "930020103", "999999999"),
        ] {
            let first = format!("{{\"app\":{{\"arg\":{a},\"fn\":{f}}},\"ie\":{id}}}\n");
            let mut input = first.as_bytes().to_vec();
            input.extend_from_slice(next);
            let expected = values(scalar_app_line(&input));
            assert_eq!(values(packed_app(&input)), expected);
            // The shortest line puts the next comma inside a vector load.
            // Include each truncation at either side of the physical cutoff.
            for n in first.len()..=input.len() {
                assert_eq!(values(app_line(&input[..n])), expected);
            }
            for pos in 0..first.len() {
                let old = input[pos];
                for byte in 0..=u8::MAX {
                    input[pos] = byte;
                    assert_eq!(values(app_line(&input)), values(scalar_app_line(&input)));
                }
                input[pos] = old;
            }
        }
    }

    #[test]
    fn packed_decimals_match_the_record_grammar() {
        let tokens = [
            "0",
            "9",
            "19",
            "918",
            "9012",
            "64523",
            "573621",
            "1234567",
            "98765432",
            "100000000",
            "4294967295",
        ];
        for a in tokens {
            for f in tokens {
                for id in tokens {
                    let text = format!("{{\"app\":{{\"arg\":{a},\"fn\":{f}}},\"ie\":{id}}}\n");
                    let mut data = text.into_bytes();
                    data.extend_from_slice(&[0x80; 48]);
                    assert_eq!(values(app_line(&data)), values(scalar_app_line(&data)));
                    if [a, f, id].iter().all(|n| n.len() <= 8)
                        || (id.len() == 9 && a.len() <= 9 && f.len() <= 9)
                    {
                        assert!(packed_app(&data).is_some());
                    }
                }
            }
        }
        let mut line = b"{\"app\":{\"arg\":312,\"fn\":12345678},\"ie\":70}\n".to_vec();
        let len = line.len();
        line.extend_from_slice(&[0xa0; 48]);
        for n in 0..=line.len() {
            assert_eq!(
                values(app_line(&line[..n])),
                values(scalar_app_line(&line[..n]))
            );
        }
        for pos in 0..len {
            let old = line[pos];
            for byte in [b'0', b'/', b':', b' ', b'.', b'-', 0x80, 0xff] {
                line[pos] = byte;
                assert_eq!(values(app_line(&line)), values(scalar_app_line(&line)));
            }
            line[pos] = old;
        }
    }
}
