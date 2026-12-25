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
#[inline]
fn packed_app(input: &[u8]) -> Option<(usize, super::DenseApp)> {
    use std::arch::x86_64::{
        _mm256_and_si256, _mm256_cmpeq_epi8, _mm256_extract_epi32, _mm256_loadu_si256,
        _mm256_madd_epi16, _mm256_maddubs_epi16, _mm256_movemask_epi8, _mm256_or_si256,
        _mm256_packs_epi32, _mm256_set_epi64x, _mm256_set1_epi8, _mm256_set1_epi16,
        _mm256_set1_epi32, _mm256_set1_epi64x, _mm256_setzero_si256, _mm256_slli_epi64,
        _mm256_sllv_epi64, _mm256_sub_epi64, _mm256_subs_epu8, _mm256_testz_si256,
        _mm256_xor_si256,
    };
    const HEAD: &[u8] = br#"{"app":{"arg":"#;
    // In the shortest record the first comma is at 15, the second at
    // 23 and LF at 31. With up to eight digits the second comma is at
    // most at 37. Find all three boundaries before decoding any number.
    // Longer numbers and short physical windows use the scalar grammar.
    let bytes = input.first_chunk::<63>()?;
    if !bytes.starts_with(HEAD) {
        return None;
    }
    // AVX2 is enabled for this build. Both unaligned loads lie inside
    // bytes (15..47 and 31..63), including across a record boundary.
    let (commas, lf) = unsafe {
        let a = _mm256_loadu_si256(bytes[15..].as_ptr().cast());
        let b = _mm256_loadu_si256(bytes[31..].as_ptr().cast());
        (
            _mm256_movemask_epi8(_mm256_cmpeq_epi8(a, _mm256_set1_epi8(b',' as i8))) as u32,
            _mm256_movemask_epi8(_mm256_cmpeq_epi8(b, _mm256_set1_epi8(b'\n' as i8))) as u32,
        )
    };
    let x = commas.trailing_zeros() as usize;
    let y = (commas & commas.wrapping_sub(1)).trailing_zeros() as usize;
    let z = lf.trailing_zeros() as usize;
    // Widths minus one. Missing delimiters give 32 and fail the same
    // check. Noncanonical punctuation may locate but never validate a row.
    let f = y.wrapping_sub(x + 8);
    let i = (z + 8).wrapping_sub(y);
    if (x | f | i) > 7 {
        return None;
    }
    if (&bytes[15 + x..21 + x] != br#","fn":"#)
        | (&bytes[14 + y..21 + y] != br#"},"ie":"#)
        | (bytes[30 + z] != b'}')
    {
        return None;
    }
    let word = |pos: usize| {
        Some(i64::from_le_bytes(
            bytes.get(pos..pos + 8)?.try_into().ok()?,
        ))
    };
    // Each low byte is the first character of a number. A zero there
    // requires exactly one digit. Drop lookahead using per-lane shifts
    // and require every remaining byte to encode an ASCII decimal digit.
    let result = unsafe {
        // Pad the unused lane with ASCII zeros so the same validation
        // applies to the whole vector.
        let raw = _mm256_set_epi64x(0x3030303030303030, word(21 + y)?, word(21 + x)?, word(14)?);
        let spans = _mm256_set_epi64x(0, i as i64, f as i64, x as i64);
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
        let pairs = _mm256_maddubs_epi16(digits, _mm256_set1_epi16(0x010a));
        let groups = _mm256_madd_epi16(pairs, _mm256_set1_epi32(0x0001_0064));
        // Each four-digit group fits exactly in a signed 16-bit lane.
        let shorts = _mm256_packs_epi32(groups, groups);
        let values = _mm256_madd_epi16(shorts, _mm256_set1_epi32(0x0001_2710));
        super::DenseApp {
            argument: _mm256_extract_epi32::<0>(values) as u32,
            function: _mm256_extract_epi32::<1>(values) as u32,
            id: _mm256_extract_epi32::<4>(values) as u32,
        }
    };
    Some((32 + z, result))
}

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
fn binder_fields<'a>(c: &mut Cursor<'a>) -> Option<BinderTokens<'a>> {
    // Matching the entire literal proves the UTF-8 binder spelling and the
    // following JSON field delimiter together. Escapes use the ordinary parser.
    let info = match c.byte()? {
        b'd' => c
            .literal(br#"default","body":"#)
            .map(|()| BinderInfo::Default)?,
        b's' => c
            .literal(br#"strictImplicit","body":"#)
            .map(|()| BinderInfo::StrictImplicit)?,
        b'i' if c.remaining.get(1) == Some(&b'm') => c
            .literal(br#"implicit","body":"#)
            .map(|()| BinderInfo::Implicit)?,
        b'i' => c
            .literal(br#"instImplicit","body":"#)
            .map(|()| BinderInfo::InstanceImplicit)?,
        _ => return None,
    };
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

pub(super) fn binder_line(input: &[u8]) -> Option<(usize, DenseBinder)> {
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

#[inline(always)]
fn name<'a, R>(input: &'a [u8], found: impl FnOnce(Plan<'a>) -> R) -> Option<R> {
    let mut c = Cursor::new(input);
    c.literal(b"{\"in\":")?;
    let (id, id_number) = c.natural_with_value()?;
    let payload = if c.literal(b",\"str\":{\"pre\":").is_some() {
        let prefix = c.reference()?;
        c.literal(b",\"str\":\"")?;
        let text = c.string()?;
        c.literal(b"}")?;
        SyntaxPlan::NameStr(object(NameStrFields {
            f_pre: prefix,
            f_str: Cow::Borrowed(text),
        }))
    } else {
        c.literal(b",\"num\":{\"i\":")?;
        let component = c.natural()?;
        c.literal(b",\"pre\":")?;
        let prefix = c.reference()?;
        c.literal(b"}")?;
        SyntaxPlan::NameNum(object(NameNumFields {
            f_pre: prefix,
            f_i: component,
        }))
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
    fn values(result: Option<(usize, super::DenseApp)>) -> Option<(usize, [u32; 3])> {
        result.map(|(used, fields)| (used, [fields.argument, fields.function, fields.id]))
    }

    #[test]
    fn packed_boundaries_never_borrow_a_delimiter_from_the_next_record() {
        let next = b"{\"ie\":3,\"app\":{\"arg\":1,\"fn\":2}}\n";
        for (a, f, id) in [
            ("0", "1", "2"),
            ("9", "22222222", "99999999"),
            ("20000000", "0", "20"),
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
                    if [a, f, id].iter().all(|n| n.len() <= 8) {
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
