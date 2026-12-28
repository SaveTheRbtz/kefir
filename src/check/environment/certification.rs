//! One structural matcher over the immutable source and one generated manifest.
//! A successful query matches the entire root including its universe arguments.
//! No partial match survives the query. Binders are compared without opening.
use crate::resource::{Budget, ResourceError};
use crate::syntax::expressions::{ExprId, ExprKind, Expressions};
use crate::syntax::levels::{LevelKind, Levels, NameId};
use crate::syntax::names::{Component, Names};
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;

mod group;
pub(super) use group::{checked_group, expected_referent, inverse_referents, members};

#[derive(Clone, Copy)]
pub(super) enum Encoding {
    Finite(&'static [[u32; 5]]),
    Natural,
    String,
    Byte,
}

pub(super) struct Manifest {
    pub(super) encoding: Encoding,
    pub(super) utf8: &'static [u8],
    pub(super) sequences: &'static [[u32; 2]],
    pub(super) words: &'static [u32],
    pub(super) names: &'static [[u32; 4]],
    pub(super) referents: &'static [u32],
    pub(super) levels: &'static [[u32; 3]],
    pub(super) expressions: &'static [[u32; 4]],
}

pub(super) fn dependencies<const N: usize>(
    masks: &[[u32; N]],
    mask: u32,
    present: &[u32; N],
    internal: &[u32; N],
) -> Result<bool, ResourceError> {
    let expected = masks
        .get(mask.checked_sub(1).ok_or(ResourceError::Invariant)? as usize)
        .ok_or(ResourceError::Invariant)?;
    Ok(expected
        .iter()
        .zip(present)
        .zip(internal)
        .all(|((&required, &present), &own)| required & !(present | own) == 0))
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
struct Pair {
    expected: u32,
    actual: u32,
}
#[derive(Clone, Copy)]
struct Frame {
    pair: Pair,
    mode: u32,
}
#[derive(Default)]
struct Scan<const FINITE: bool> {
    pairs: Vec<Pair>,
    frames: Vec<Frame>,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Pair>() == 8 && size_of::<Frame>() == 12);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Scan<false>>() == 48);

fn row<const N: usize>(rows: &[[u32; N]], id: u32) -> Result<[u32; N], ResourceError> {
    let index = id.checked_sub(1).ok_or(ResourceError::Invariant)? as usize;
    rows.get(index).copied().ok_or(ResourceError::Invariant)
}

impl Manifest {
    fn bytes(&self, start: u32, len: u32) -> Result<&'static [u8], ResourceError> {
        let end = (start as usize)
            .checked_add(len as usize)
            .ok_or(ResourceError::Counter)?;
        self.utf8
            .get(start as usize..end)
            .ok_or(ResourceError::Invariant)
    }

    pub(super) fn sequence(&self, id: u32) -> Result<&'static [u32], ResourceError> {
        let [start, len] = row(self.sequences, id)?;
        let end = (start as usize)
            .checked_add(len as usize)
            .ok_or(ResourceError::Counter)?;
        self.words
            .get(start as usize..end)
            .ok_or(ResourceError::Invariant)
    }

    pub(super) fn name(
        &self,
        mut expected: u32,
        mut actual: NameId,
        n: &Names,
        b: &mut Budget,
    ) -> Result<bool, ResourceError> {
        while expected != 0 {
            let [parent, tag, a, c] = row(self.names, expected)?;
            b.charge_work(1)?;
            let Some((actual_parent, component)) = n.view(actual, b)? else {
                return Ok(false);
            };
            let matched = match (tag, component) {
                (0, Component::String(value)) => {
                    let expected = self.bytes(a, c)?;
                    b.charge_work(expected.len() as u64 + 1)?;
                    value.as_bytes() == expected
                }
                (1, Component::Number(value)) => {
                    // Names validates canonical decimal payloads. Overflow is a
                    // completed mismatch with this finite u64 descriptor, not error.
                    b.charge_work(value.len() as u64 + 1)?;
                    let number = std::str::from_utf8(value)
                        .ok()
                        .and_then(|s| s.parse::<u64>().ok());
                    number == Some(u64::from(a) | (u64::from(c) << 32))
                }
                (0 | 1, _) => false,
                _ => return Err(ResourceError::Invariant),
            };
            if !matched {
                return Ok(false);
            }
            actual = actual_parent;
            expected = parent;
        }
        Ok(actual == NameId::ANONYMOUS)
    }

    pub(super) fn names(
        &self,
        expected: u32,
        actual: &[NameId],
        n: &Names,
        b: &mut Budget,
    ) -> Result<bool, ResourceError> {
        let expected = self.sequence(expected)?;
        if expected.len() != actual.len() {
            return Ok(false);
        }
        for (&expected, &actual) in expected.iter().zip(actual) {
            if !self.name(expected, actual, n, b)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn last(&self, expected: u32, actual: Component<'_>) -> Result<Ordering, ResourceError> {
        let [_, tag, a, c] = *self
            .names
            .get(expected.checked_sub(1).ok_or(ResourceError::Invariant)? as usize)
            .ok_or(ResourceError::Invariant)?;
        match (tag, actual) {
            (0, Component::String(value)) => Ok(self.bytes(a, c)?.cmp(value.as_bytes())),
            (0, Component::Number(_)) => Ok(Ordering::Less),
            (1, Component::String(_)) => Ok(Ordering::Greater),
            (1, Component::Number(value)) => {
                let actual = std::str::from_utf8(value)
                    .ok()
                    .and_then(|s| s.parse::<u64>().ok());
                // Canonical decimal names outside u64 exceed every numeric name
                // in this finite manifest. They cannot match by truncation.
                Ok(actual.map_or(Ordering::Less, |value| {
                    (u64::from(a) | (u64::from(c) << 32)).cmp(&value)
                }))
            }
            _ => Err(ResourceError::Invariant),
        }
    }
    pub(super) fn candidate(
        &self,
        actual: NameId,
        n: &Names,
        b: &mut Budget,
        order: Option<&[u32]>,
    ) -> Result<Option<usize>, ResourceError> {
        let Some((_, component)) = n.view(actual, b)? else {
            return Ok(None);
        };
        let length = match component {
            Component::String(s) => s.len(),
            Component::Number(s) => s.len(),
        };
        // Referents are ordered by the last component. The string profiles
        // supply separate index orders over the same manifest.
        let count = order.map_or(self.referents.len(), |order| order.len());
        let referent = |i: usize| order.map_or(i, |order| order[i] as usize);
        // Charge the entire search bound before reading any components.
        b.charge_work(
            (length as u64)
                .checked_add(1)
                .and_then(|n| n.checked_mul(self.referents.len().ilog2().max(9) as u64 + 1))
                .ok_or(ResourceError::Counter)?,
        )?;
        let (mut low, mut high) = (0, count);
        while low < high {
            let middle = low + (high - low) / 2;
            if self.last(self.referents[referent(middle)], component)? == Ordering::Less {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        while low < count {
            let referent = referent(low);
            let expected = self.referents[referent];
            b.charge_work(length as u64 + 1)?;
            if self.last(expected, component)? != Ordering::Equal {
                break;
            }
            if self.name(expected, actual, n, b)? {
                return Ok(Some(referent));
            }
            low += 1;
        }
        Ok(None)
    }
}
impl<const FINITE: bool> Scan<FINITE> {
    fn position(entries: &[Pair], pair: Pair, b: &mut Budget) -> Result<usize, ResourceError> {
        let count = entries
            .len()
            .checked_sub(1)
            .ok_or(ResourceError::Invariant)?;
        if count == 0 || !count.is_power_of_two() {
            return Err(ResourceError::Invariant);
        }
        // Probes are charged. Preserve each manifest’s exact probe sequence.
        fn hash(mut h: impl Hasher, pair: Pair) -> u64 {
            (pair.expected, pair.actual).hash(&mut h);
            h.finish()
        }
        let hash = if FINITE {
            hash(std::collections::hash_map::DefaultHasher::new(), pair)
        } else {
            hash(crate::syntax::hash::FastHasher::new(), pair)
        };
        let mut at = hash as usize & (count - 1);
        for _ in 0..count {
            b.charge_work(1)?;
            let value = entries[at + 1];
            if value.expected == 0 || value == pair {
                return Ok(at + 1);
            }
            at = (at + 1) & (count - 1);
        }
        Err(ResourceError::Invariant)
    }
    fn contains(&self, pair: Pair, b: &mut Budget) -> Result<bool, ResourceError> {
        if self.pairs.is_empty() {
            return Ok(false);
        }
        Ok(self.pairs[Self::position(&self.pairs, pair, b)?].expected != 0)
    }
    fn insert(&mut self, pair: Pair, b: &mut Budget) -> Result<(), ResourceError> {
        // Reuse the vacant probe unless growth changes bucket positions. Full
        // keys still decide every hit; no computation intervenes between this
        // probe and insertion except the explicitly handled rehash.
        let mut vacant = if self.pairs.is_empty() {
            None
        } else {
            let at = Self::position(&self.pairs, pair, b)?;
            if self.pairs[at].expected != 0 {
                return Ok(());
            }
            // The finite manifest charges a second probe at insertion.
            (!FINITE).then_some(at)
        };
        // Bucket zero is an occupancy header, never an expression pair. Expected
        // descriptors are one-based; all probes remain in slots 1..len.
        if self.pairs.is_empty() || self.pairs[0].actual as usize + 1 > (self.pairs.len() - 1) / 2 {
            let count = self
                .pairs
                .len()
                .saturating_sub(1)
                .checked_mul(2)
                .ok_or(ResourceError::Counter)?
                .max(16);
            let mut next = Vec::new();
            let result = (|| {
                b.grow_vec(&mut next, count + 1)?;
                b.charge_work((count + 1) as u64)?;
                next.resize(count + 1, Pair::default());
                for value in self
                    .pairs
                    .iter()
                    .skip(1)
                    .copied()
                    .filter(|x| x.expected != 0)
                {
                    let at = Self::position(&next, value, b)?;
                    next[at] = value;
                    next[0].actual += 1;
                }
                Ok(())
            })();
            if let Err(error) = result {
                let bytes = next.capacity() * crate::resource::charged::bytes::<Pair>();
                drop(next);
                b.release(bytes as u64)?;
                return Err(error);
            }
            let old = std::mem::replace(&mut self.pairs, next);
            let bytes = old.capacity() * crate::resource::charged::bytes::<Pair>();
            drop(old);
            b.release(bytes as u64)?;
            vacant = None;
        }
        let at = match vacant {
            Some(at) => at,
            None => Self::position(&self.pairs, pair, b)?,
        };
        self.pairs[at] = pair;
        self.pairs[0].actual += 1;
        Ok(())
    }
    fn push(
        &mut self,
        expected: u32,
        actual: u32,
        mode: u32,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        b.charge_work(1)?;
        let required = self.frames.len() + 1;
        b.grow_vec(&mut self.frames, required)?;
        b.reserve_frames(1)?;
        self.frames.push(Frame {
            pair: Pair { expected, actual },
            mode,
        });
        Ok(())
    }
    fn retire(self, b: &mut Budget) -> Result<(), ResourceError> {
        let frames = self.frames.len();
        let bytes = self.frames.capacity() * crate::resource::charged::bytes::<Frame>()
            + self.pairs.capacity() * crate::resource::charged::bytes::<Pair>();
        drop(self);
        let storage = b.release(bytes as u64);
        let frames = b.release_frames(frames);
        storage.and(frames)
    }
}
trait Walk {
    const POSTORDER: bool;
    fn finished(&self) -> bool;
    fn push(
        &mut self,
        expected: u32,
        actual: u32,
        mode: u32,
        b: &mut Budget,
    ) -> Result<(), ResourceError>;
    fn pop(&mut self) -> Option<Frame>;
    fn seen(&mut self, pair: Pair, b: &mut Budget) -> Result<bool, ResourceError>;
    fn complete(&mut self, pair: Pair, b: &mut Budget) -> Result<(), ResourceError>;
    fn level_children(
        &mut self,
        m: &Manifest,
        [tag, a, c]: [u32; 3],
        actual: LevelKind,
        names: &Names,
        budget: &mut Budget,
    ) -> Result<bool, ResourceError> {
        match (tag, actual) {
            (0, LevelKind::Zero) => {}
            (1, LevelKind::Succ(x)) => self.push(a, x.slot(), 2, budget)?,
            (2, LevelKind::Param(x)) if m.name(a, x, names, budget)? => {}
            (3, LevelKind::Max(x, y)) | (4, LevelKind::IMax(x, y)) => {
                self.push(c, y.slot(), 2, budget)?;
                self.push(a, x.slot(), 2, budget)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        m: &Manifest,
        expected: u32,
        actual: ExprId,
        e: &Expressions,
        l: &Levels,
        n: &Names,
        b: &mut Budget,
    ) -> Result<bool, ResourceError> {
        self.push(expected, actual.slot(), 0, b)?;
        while let Some(Frame { pair, mode }) = self.pop() {
            b.release_frames(1)?;
            b.charge_work(1)?;
            if mode == 1 {
                self.complete(pair, b)?;
                continue;
            }
            if mode == 2 {
                let [tag, a, c] = row(m.levels, pair.expected)?;
                let id = l.resolve_slot(pair.actual, b)?;
                if !self.level_children(m, [tag, a, c], l.get(id, b)?.kind(), n, b)? {
                    return Ok(false);
                }
                continue;
            }
            let [tag, a, c, d] = row(m.expressions, pair.expected)?;
            // A raw bound leaf has no children or universe scope to revisit.
            // Comparing its complete shape is cheaper than memoizing that fact;
            // every occurrence still performs the checked original-store read.
            if tag == 0 && !matches!(m.encoding, Encoding::Finite(_)) {
                let actual = e.resolve_slot(pair.actual, b)?;
                if !matches!(e.get(actual, b)?.kind(e, l, b)?, ExprKind::Bound(x) if x == a) {
                    return Ok(false);
                }
                continue;
            }
            if self.seen(pair, b)? {
                continue;
            }
            let actual = e.resolve_slot(pair.actual, b)?;
            let kind = e.get(actual, b)?.kind(e, l, b)?;
            // Completion is below every child (including exact universe checks).
            if Self::POSTORDER {
                self.push(pair.expected, pair.actual, 1, b)?;
            }
            match (tag, kind) {
                (0, ExprKind::Bound(x)) if a == x => {}
                (7, ExprKind::Natural(value)) | (9, ExprKind::String(value)) => {
                    let expected = m.bytes(a, c)?;
                    b.charge_work(expected.len() as u64 + 1)?;
                    if value != expected {
                        return Ok(false);
                    }
                }
                (1, ExprKind::Sort(x)) => self.push(a, x.slot(), 2, b)?,
                (2, ExprKind::App(x, y))
                | (3, ExprKind::Pi(_, x, y, _))
                | (4, ExprKind::Lambda(_, x, y, _)) => {
                    self.push(c, y.slot(), 0, b)?;
                    self.push(a, x.slot(), 0, b)?;
                }
                (5, ExprKind::Constant(x, us)) => {
                    let expected = m.sequence(c)?;
                    if !m.name(a, x, n, b)? || us.len() != expected.len() {
                        return Ok(false);
                    }
                    for (&expected, actual) in expected.iter().zip(us).rev() {
                        self.push(expected, actual.slot(), 2, b)?;
                    }
                }
                (8 | 264, ExprKind::Let(actual_name, ty, value, body, nondep)) => {
                    let (ty_id, value_id, body_id) = if let Encoding::Finite(payloads) = m.encoding
                    {
                        if tag != 8 || c != 0 || d != 0 {
                            return Err(ResourceError::Invariant);
                        }
                        let [name, ty, value, body, flags] = row(payloads, a)?;
                        if flags > 1 || name as usize > m.names.len() {
                            return Err(ResourceError::Invariant);
                        }
                        if nondep != (flags == 1) || !m.name(name, actual_name, n, b)? {
                            return Ok(false);
                        }
                        (ty, value, body)
                    } else {
                        if nondep != (tag == 264) {
                            return Ok(false);
                        }
                        (a, c, d)
                    };
                    self.push(body_id, body.slot(), 0, b)?;
                    self.push(value_id, value.slot(), 0, b)?;
                    self.push(ty_id, ty.slot(), 0, b)?;
                }
                (6, ExprKind::Projection(x, i, source)) if m.name(a, x, n, b)? && c == i => {
                    self.push(d, source.slot(), 0, b)?
                }
                _ => return Ok(false),
            }
        }
        Ok(self.finished())
    }
}

impl<const FINITE: bool> Walk for Scan<FINITE> {
    const POSTORDER: bool = true;
    fn finished(&self) -> bool {
        self.frames.is_empty()
    }
    fn push(
        &mut self,
        expected: u32,
        actual: u32,
        mode: u32,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        Scan::push(self, expected, actual, mode, b)
    }
    fn pop(&mut self) -> Option<Frame> {
        self.frames.pop()
    }
    fn seen(&mut self, pair: Pair, b: &mut Budget) -> Result<bool, ResourceError> {
        self.contains(pair, b)
    }
    fn complete(&mut self, pair: Pair, b: &mut Budget) -> Result<(), ResourceError> {
        self.insert(pair, b)
    }
}

// The byte pin uses the same structural comparison with a small, query-local
// worklist. One root, one immutable syntax store, no opened binders. Every
// obligation is conjunctive. Once a pair is visited, all its children must
// succeed before the root can return true. No individual match is exported.
// A collision can only require another visit. On saturation discard the
// entire partial comparison and retry the original growable walk.
struct Inline {
    stack: [Frame; 96],
    len: usize,
    visited: [Pair; 128],
    remaining: u32,
    retry: bool,
}
impl Walk for Inline {
    const POSTORDER: bool = false;
    fn finished(&self) -> bool {
        !self.retry && self.len == 0
    }
    fn push(
        &mut self,
        expected: u32,
        actual: u32,
        mode: u32,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        if self.len == self.stack.len() || self.remaining == 0 {
            self.retry = true;
            return Ok(());
        }
        self.remaining -= 1;
        b.charge_work(1)?;
        b.reserve_frames(1)?;
        self.stack[self.len] = Frame {
            pair: Pair { expected, actual },
            mode,
        };
        self.len += 1;
        Ok(())
    }
    fn pop(&mut self) -> Option<Frame> {
        if self.retry || self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(self.stack[self.len])
    }
    fn seen(&mut self, pair: Pair, _: &mut Budget) -> Result<bool, ResourceError> {
        let entry = &mut self.visited[pair.expected as usize & 127];
        Ok(std::mem::replace(entry, pair) == pair)
    }
    fn complete(&mut self, _: Pair, _: &mut Budget) -> Result<(), ResourceError> {
        Err(ResourceError::Invariant)
    }
}
impl Manifest {
    // Keep the inline worklist off the regular query stack. A full worklist
    // returns no answer and leaves the original root for the growable scan.
    #[inline(never)]
    fn byte_expression(
        &self,
        expected: u32,
        actual: ExprId,
        e: &Expressions,
        l: &Levels,
        n: &Names,
        b: &mut Budget,
    ) -> Result<Option<bool>, ResourceError> {
        b.charge_work(224)?;
        let mut scan = Inline {
            stack: [Frame {
                pair: Pair::default(),
                mode: 0,
            }; 96],
            len: 0,
            visited: [Pair::default(); 128],
            remaining: 4096,
            retry: false,
        };
        let result = scan.run(self, expected, actual, e, l, n, b);
        b.release_frames(scan.len)?;
        Ok((!scan.retry).then_some(result?))
    }
    pub(super) fn expression(
        &self,
        expected: u32,
        actual: ExprId,
        e: &Expressions,
        l: &Levels,
        n: &Names,
        b: &mut Budget,
    ) -> Result<bool, ResourceError> {
        if matches!(self.encoding, Encoding::Byte)
            && let Some(result) = self.byte_expression(expected, actual, e, l, n, b)?
        {
            return Ok(result);
        }
        if matches!(self.encoding, Encoding::Finite(_)) {
            self.scan::<true>(expected, actual, e, l, n, b)
        } else {
            self.scan::<false>(expected, actual, e, l, n, b)
        }
    }
    fn scan<const FINITE: bool>(
        &self,
        expected: u32,
        actual: ExprId,
        e: &Expressions,
        l: &Levels,
        n: &Names,
        b: &mut Budget,
    ) -> Result<bool, ResourceError> {
        let mut scan = Scan::<FINITE>::default();
        let result = scan.run(self, expected, actual, e, l, n, b);
        scan.retire(b)?;
        result
    }
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    Pair => 8,
    Frame => 12,
}

#[test]
fn named_and_inline_let_patterns_keep_their_own_constraints() {
    let mut b = Budget::new();
    let n = Names::new(&mut b).unwrap();
    let l = Levels::new(&mut b).unwrap();
    let mut e = Expressions::default();
    let x = e.append(ExprKind::Bound(0), &l, &n, &mut b).unwrap();
    let root = e
        .append(
            ExprKind::Let(NameId::ANONYMOUS, x, x, x, false),
            &l,
            &n,
            &mut b,
        )
        .unwrap();
    let original = b.snapshot().live_capacity_bytes;
    // A finite let carries a payload index. Only the expected binder name differs.
    let named = Manifest {
        encoding: Encoding::Finite(&[[0, 1, 1, 1, 0], [1, 1, 1, 1, 0]]),
        utf8: b"x",
        names: &[[0, 0, 0, 1]],
        expressions: &[[0, 0, 0, 0], [8, 1, 0, 0], [8, 2, 0, 0]],
        sequences: &[],
        words: &[],
        referents: &[],
        levels: &[],
    };
    assert!(named.expression(2, root, &e, &l, &n, &mut b).unwrap());
    assert!(!named.expression(3, root, &e, &l, &n, &mut b).unwrap());
    for encoding in [Encoding::Natural, Encoding::String, Encoding::Byte] {
        // Inline manifests carry child IDs and encode nondep in the tag.
        let direct = Manifest {
            encoding,
            expressions: &[[0, 0, 0, 0], [8, 1, 1, 1], [264, 1, 1, 1]],
            ..named
        };
        assert!(direct.expression(2, root, &e, &l, &n, &mut b).unwrap());
        assert!(!direct.expression(3, root, &e, &l, &n, &mut b).unwrap());
    }
    assert_eq!(b.snapshot().live_capacity_bytes, original);
}
