//! Structured names: raw handles, exact canonical ids and flat payloads.
//! Canonical identity is name equality only, never declaration installation or
//! level-scope authority. Every handle and ledger belongs to one originating run.
use crate::resource::{Budget, ResourceError, STRUCTURE_DEPTH};
use crate::syntax::column::Column;
use crate::syntax::levels::{LevelNames, NameId, NameSummary, OrderedLevelNames};
use std::cmp::Ordering;
use std::hash::Hasher;
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;

#[cfg(feature = "introspection")]
pub(crate) mod diagnostic;

impl NameId {
    pub(crate) const ANONYMOUS: Self = Self(0);
}

#[derive(Clone, Copy)]
pub(crate) enum Component<'a> {
    Number(&'a [u8]),
    String(&'a str),
}

#[cfg(feature = "introspection")]
#[derive(Clone, Copy)]
pub(crate) enum DiagnosticComponent<'a> {
    Number(&'a [u8]),
    String(&'a [u8]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NameError {
    Resource(ResourceError),
    InvalidNumber,
    NumericRange,
}
impl From<ResourceError> for NameError {
    fn from(e: ResourceError) -> Self {
        Self::Resource(e)
    }
}

#[derive(Clone, Copy, Default)]
struct Name {
    depth_tag: u32,
    prefix: u32,
    canonical: u32,
    offset: u32,
    len: u32,
}
const _: () = assert!(STRUCTURE_DEPTH <= u32::MAX >> 2);
impl Name {
    fn depth(self) -> u32 {
        self.depth_tag >> 2
    }
    // 0 anonymous, 1 number, 2 string. This is also component order.
    fn tag(self) -> u32 {
        self.depth_tag & 3
    }
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Name>() == 20);

#[derive(Clone, Copy, Default)]
struct Entry {
    hash: u64,
    name: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Entry>() == 16);

/// Raw nodes remain distinct. The first representative of an exact name
/// is either the first child of its canonical prefix or has an index entry.
/// The two cases are disjoint. That representative's slot is
/// its canonical id. Append preserves all existing nodes; discard_since removes
/// only a generated suffix with no surviving references. Retained-root compaction
/// still requires remapping this table separately.
/// These flat stores own their charged capacities until the run ledger is
/// retired; dropping Names is not permission to reuse that ledger's live count.
pub(crate) struct Names<'a> {
    prefix: Option<(&'a Names<'a>, usize)>,
    // Published copies own only immutable handles to these columns.
    nodes: Column<'static, Name>,
    bytes: Column<'static, u8>,
    // Only the decoder changes canonical-child links and probe clusters.
    // The decoder always owns an entry for the anonymous name. A repair
    // has no index and a nonzero published cut. It can only copy aliases.
    // Other index-free views are strictly read-only.
    first_child: Vec<u32>,
    published: usize,
    entries: Vec<Entry>,
    indexed: usize,
}

/// A view borrows the original storage and its canonical index. A prefix
/// of a prefix can only narrow what the first view made visible.
impl<'a> TryFrom<(&'a Names<'a>, usize)> for Names<'a> {
    type Error = ResourceError;
    fn try_from((names, end): (&'a Names<'a>, usize)) -> Result<Self, Self::Error> {
        if end == 0 || end > names.len() {
            return Err(ResourceError::Invariant);
        }
        let owner = names.prefix.map_or(names, |(source, _)| source);
        Ok(Self {
            prefix: Some((owner, end)),
            nodes: Column::default(),
            bytes: Column::default(),
            first_child: Vec::new(),
            published: 0,
            entries: Vec::new(),
            indexed: 0,
        })
    }
}

impl<'a> Names<'a> {
    /// Optional diagnostics read exact validated components without semantic
    /// lookup events or work charges. The returned bytes borrow this table.
    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_component(
        &self,
        id: NameId,
    ) -> Result<Option<(NameId, DiagnosticComponent<'_>)>, ResourceError> {
        let name = self.get(id)?;
        Ok(match name.tag() {
            0 if id == NameId::ANONYMOUS => None,
            1 => Some((
                NameId(name.prefix),
                DiagnosticComponent::Number(self.payload(name)),
            )),
            // String components were validated before installation. Diagnostics
            // decode only the bounded prefix that they can emit, rather than
            // rescanning an input-sized component here.
            2 => Some((
                NameId(name.prefix),
                DiagnosticComponent::String(self.payload(name)),
            )),
            _ => return Err(ResourceError::Invariant),
        })
    }

    pub(crate) fn prefix(
        &self,
        id: NameId,
        b: &mut Budget,
    ) -> Result<Option<NameId>, ResourceError> {
        b.observe(crate::resource::Event::TableLookups, 1);
        let n = self.get(id)?;
        Ok((n.tag() != 0).then_some(NameId(n.prefix)))
    }
    pub(crate) fn len(&self) -> usize {
        self.prefix
            .as_ref()
            .map_or(self.nodes.len(), |(_, end)| *end)
    }
    /// Read the existing canonical component index without creating a raw name.
    /// This supplies name identity only; callers must still check declaration
    /// visibility and authority. Component bytes obey the append contract.
    pub(crate) fn find_component(
        &self,
        prefix: NameId,
        component: Component<'_>,
        b: &mut Budget,
    ) -> Result<Option<NameId>, ResourceError> {
        if let Some((source, end)) = &self.prefix {
            if prefix.0 as usize >= *end {
                return Err(ResourceError::Invariant);
            }
            // The immutable index returns the first raw representative. A
            // later first occurrence did not exist in this declaration prefix.
            return Ok(source
                .find_component(prefix, component, b)?
                .filter(|n| (n.0 as usize) < *end));
        }
        let (tag, bytes) = match component {
            Component::Number(n) => (1, n),
            Component::String(s) => (2, s.as_bytes()),
        };
        b.charge_work(bytes.len() as u64 + 1)?;
        let p = self.get(prefix)?;
        if self.first_child.is_empty() {
            return self.find_frozen(p.canonical, tag, bytes, b);
        }
        let first = self.first_child[p.canonical as usize];
        if first == 0 {
            return Ok(None);
        }
        if self.matches_first(first, tag, bytes, b)? {
            return Ok(Some(NameId(first)));
        }
        let prefix = p.canonical;
        if self.entries.is_empty() {
            return Ok(None);
        }
        let hash = Self::hash(prefix, tag, bytes);
        let slot = self.position(hash, prefix, tag, bytes, b)?;
        let entry = self.entries[slot];
        Ok((entry.hash != 0).then_some(NameId(entry.name)))
    }

    /// Discard a generated suffix with NO retained generated roots.
    /// `end` is this store's length at declaration entry, never a foreign/stale
    /// frontier. Before calling, the owner must retire every generated reference
    /// in expressions, levels, locals, frames, caches and environment candidates.
    /// Decoded ID maps refer only below `end`. Slot reuse is sound only under
    /// these construction invariants; this method grants no semantic judgment.
    ///
    /// On exhaustion some suffix may already be gone, but remaining nodes/index
    /// stay consistent. The caller must terminate/discard the run, not publish a
    /// declaration or resume checking. Capacities remain owned and charged for
    /// reuse. No full retained-node-prefix scan, extra allocation or tombstone.
    /// Probe clusters may contain retained entries; adversarial clusters can
    /// cause quadratic total work, with every visit charged.
    pub(crate) fn discard_since(
        &mut self,
        end: usize,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        b.charge_work(1)?;
        if end == 0 || end < self.published || end > self.nodes.len() {
            return Err(ResourceError::Invariant);
        }
        if self.first_child.is_empty() {
            if self.published == 0 {
                return Err(ResourceError::Invariant);
            }
            // Copied aliases share the original payload and canonical ID.
            self.nodes.truncate(end);
            return Ok(());
        }
        while self.nodes.len() > end {
            b.charge_work(1)?;
            let id = self.nodes.len() - 1;
            let n = self.nodes[id];
            if n.canonical as usize == id {
                // Descending removal has already discarded every duplicate and
                // descendant of this first representative. Its prefix survives.
                let prefix = self.get(NameId(n.prefix))?.canonical;
                let first = &mut self.first_child[prefix as usize];
                if *first as usize == id {
                    // The other children were appended later and are gone.
                    *first = 0;
                } else {
                    b.charge_work(n.len as u64 + 1)?;
                    let hash = Self::hash(prefix, n.tag(), self.payload(n));
                    let slot = self.position(hash, prefix, n.tag(), self.payload(n), b)?;
                    if self.entries[slot].name as usize != id || self.indexed == 0 {
                        return Err(ResourceError::Invariant);
                    }
                    self.remove_entry(slot, b)?;
                    self.indexed -= 1;
                }
            }
            self.bytes.truncate(n.offset as usize);
            self.nodes.truncate(id);
            self.first_child.pop();
        }
        Ok(())
    }

    fn remove_entry(&mut self, slot: usize, b: &mut Budget) -> Result<(), ResourceError> {
        let mask = self.entries.len() - 1;
        let mut stop = (slot + 1) & mask;
        // Reserve both the discovery and mutation pass before touching a bucket.
        // A failed reservation leaves the index intact. Load <= 3/4 guarantees
        // a terminating vacancy; explicit bound handles an invariant violation.
        let mut vacant = false;
        for _ in 0..self.entries.len() {
            b.charge_work(2)?;
            if self.entries[stop].hash == 0 {
                vacant = true;
                break;
            }
            stop = (stop + 1) & mask;
        }
        if !vacant {
            return Err(ResourceError::Invariant);
        }
        let mut hole = slot;
        let mut next = (slot + 1) & mask;
        while next != stop {
            let entry = self.entries[next];
            let home = entry.hash as usize & mask;
            // Move only when the vacant bucket lies on this entry's cyclic
            // probe path. Moving across its home would make lookup lose it.
            if hole.wrapping_sub(home) & mask < next.wrapping_sub(home) & mask {
                self.entries[hole] = entry;
                hole = next;
            }
            next = (next + 1) & mask;
        }
        self.entries[hole] = Entry::default();
        Ok(())
    }
    /// Exact suffix lookup for a known spelling. Reading a header suffices
    /// for a tag or length mismatch. The name owns its immutable payload.
    pub(crate) fn prefix_with_string(
        &self,
        id: NameId,
        suffix: &str,
        b: &mut Budget,
    ) -> Result<Option<NameId>, ResourceError> {
        b.observe(crate::resource::Event::TableLookups, 1);
        let n = self.get(id)?;
        let compare = n.tag() == 2 && n.len as usize == suffix.len();
        b.charge_work(1 + if compare { u64::from(n.len) } else { 0 })?;
        match n.tag() {
            0..=2 => {
                Ok((compare && self.payload(n) == suffix.as_bytes()).then_some(NameId(n.prefix)))
            }
            _ => Err(ResourceError::Invariant),
        }
    }

    /// Exact raw prefix/component view; anonymous is the sole absent component.
    pub(crate) fn view(
        &self,
        id: NameId,
        b: &mut Budget,
    ) -> Result<Option<(NameId, Component<'_>)>, ResourceError> {
        // Count API attempts, including invalid handles and work denial.
        b.observe(crate::resource::Event::TableLookups, 1);
        let n = self.get(id)?;
        b.charge_work(n.len as u64 + 1)?;
        Ok(match n.tag() {
            0 => None,
            1 => Some((NameId(n.prefix), Component::Number(self.payload(n)))),
            2 => Some((
                NameId(n.prefix),
                Component::String(
                    std::str::from_utf8(self.payload(n)).map_err(|_| ResourceError::Invariant)?,
                ),
            )),
            _ => return Err(ResourceError::Invariant),
        })
    }
    pub(crate) fn new(b: &mut Budget) -> Result<Self, ResourceError> {
        b.charge_work(1)?;
        let mut nodes = Column::default();
        let mut first_child = Vec::new();
        nodes.grow(b, 1)?;
        b.grow_vec(&mut first_child, 1)?;
        nodes.push(Name::default());
        first_child.push(0);
        Ok(Self {
            nodes,
            bytes: Column::default(),
            first_child,
            published: 0,
            entries: Vec::new(),
            indexed: 0,
            prefix: None,
        })
    }

    pub(crate) fn freeze(&mut self, b: &mut Budget) -> Option<Names<'static>> {
        if self.first_child.is_empty() {
            return None;
        }
        let nodes = self.nodes.freeze(b)?;
        // The cut is monotone, even if publishing a later column fails.
        self.published = self.nodes.len();
        let bytes = self.bytes.freeze(b)?;
        Some(Names {
            prefix: None,
            nodes,
            bytes,
            first_child: Vec::new(),
            published: 0,
            entries: Vec::new(),
            indexed: 0,
        })
    }

    /// Repairs verify only safe theorems and definitions. Their sole source
    /// of generated names is theorem copying. Keep the original payload and
    /// canonical identities, with a private tail of fresh raw headers.
    pub(crate) fn repair_prefix(
        &self,
        end: usize,
        b: &mut Budget,
    ) -> Result<Names<'static>, ResourceError> {
        let last = self
            .nodes
            .get(end.checked_sub(1).ok_or(ResourceError::Invariant)?)
            .ok_or(ResourceError::Invariant)?;
        let byte_end = (last.offset as usize)
            .checked_add(last.len as usize)
            .ok_or(ResourceError::Counter)?;
        let bytes = self.bytes.sealed_prefix(byte_end)?;
        Ok(Names {
            prefix: None,
            nodes: self.nodes.repair_prefix(end, b)?,
            bytes,
            first_child: Vec::new(),
            published: end,
            entries: Vec::new(),
            indexed: 0,
        })
    }

    pub(crate) fn retire_repair(self, b: &mut Budget) -> Result<(), ResourceError> {
        self.nodes.retire_repair(b)
    }

    fn get(&self, id: NameId) -> Result<Name, ResourceError> {
        let slot = id.0 as usize;
        let nodes = match self.prefix {
            Some((_, end)) if slot >= end => return Err(ResourceError::Invariant),
            Some((source, _)) => &source.nodes,
            None => &self.nodes,
        };
        nodes.get(slot).copied().ok_or(ResourceError::Invariant)
    }

    pub(crate) fn resolve_slot(&self, slot: u32, b: &mut Budget) -> Result<NameId, ResourceError> {
        b.observe(crate::resource::Event::TableLookups, 1);
        self.get(NameId(slot))?;
        Ok(NameId(slot))
    }

    fn payload(&self, n: Name) -> &[u8] {
        // Construction checks this span before append. Storage is append-only;
        // a name never references record-buffer memory or an uncommitted prefix.
        let bytes = self
            .prefix
            .as_ref()
            .map_or(&self.bytes, |(source, _)| &source.bytes);
        bytes
            .range(n.offset as usize..n.offset as usize + n.len as usize)
            .expect("component payload was checked before publication")
    }

    // Frozen proof workers normally only resolve raw handles. A spelling
    // lookup must never observe the decoder's live index. Search canonical
    // representatives in this snapshot, charging the bounded scan up front.
    #[cold]
    fn find_frozen(
        &self,
        prefix: u32,
        tag: u32,
        bytes: &[u8],
        b: &mut Budget,
    ) -> Result<Option<NameId>, ResourceError> {
        b.charge_work(self.nodes.len() as u64)?;
        for i in 1..self.nodes.len() {
            let n = self.nodes[i];
            if n.canonical as usize == i
                && n.tag() == tag
                && n.len as usize == bytes.len()
                && self.get(NameId(n.prefix))?.canonical == prefix
            {
                b.charge_work(bytes.len() as u64 + 1)?;
                if self.payload(n) == bytes {
                    return Ok(Some(NameId(n.canonical)));
                }
            }
        }
        Ok(None)
    }

    fn matches_first(
        &self,
        first: u32,
        tag: u32,
        bytes: &[u8],
        b: &mut Budget,
    ) -> Result<bool, ResourceError> {
        b.charge_work(1)?;
        let n = self.get(NameId(first))?;
        if n.tag() != tag || n.len as usize != bytes.len() {
            return Ok(false);
        }
        b.charge_work(bytes.len() as u64 + 1)?;
        Ok(self.payload(n) == bytes)
    }

    fn hash(prefix: u32, tag: u32, bytes: &[u8]) -> u64 {
        let mut h = crate::syntax::hash::FastHasher::new();
        h.write_u32(prefix);
        h.write_u32(tag);
        h.write(bytes);
        let hash = h.finish();
        if hash == 0 { 1 } else { hash }
    }

    fn position(
        &self,
        hash: u64,
        prefix: u32,
        tag: u32,
        bytes: &[u8],
        b: &mut Budget,
    ) -> Result<usize, ResourceError> {
        let mask = self
            .entries
            .len()
            .checked_sub(1)
            .ok_or(ResourceError::Invariant)?;
        let mut slot = hash as usize & mask;
        for _ in 0..self.entries.len() {
            b.charge_work(1)?;
            let entry = self.entries[slot];
            if entry.hash == 0 {
                return Ok(slot);
            }
            if entry.hash == hash {
                let n = self.get(NameId(entry.name))?;
                let p = self.get(NameId(n.prefix))?;
                if p.canonical == prefix && n.tag() == tag && n.len as usize == bytes.len() {
                    b.charge_work(bytes.len() as u64 + 1)?;
                    if self.payload(n) == bytes {
                        return Ok(slot);
                    }
                }
            }
            slot = (slot + 1) & mask;
        }
        Err(ResourceError::Invariant)
    }

    fn grow_index(&mut self, b: &mut Budget) -> Result<(), ResourceError> {
        let capacity = self
            .entries
            .len()
            .checked_mul(2)
            .ok_or(ResourceError::Counter)?
            .max(16);
        let mut replacement = Vec::new();
        b.grow_vec(&mut replacement, capacity)?;
        let result = (|| {
            b.charge_work(capacity as u64 + 1)?;
            replacement.resize(capacity, Entry::default());
            let mask = capacity - 1;
            for e in self.entries.iter().copied().filter(|e| e.hash != 0) {
                let mut slot = e.hash as usize & mask;
                let mut placed = false;
                for _ in 0..capacity {
                    b.charge_work(1)?;
                    if replacement[slot].hash == 0 {
                        replacement[slot] = e;
                        placed = true;
                        break;
                    }
                    slot = (slot + 1) & mask;
                }
                if !placed {
                    return Err(ResourceError::Invariant);
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            release(replacement, b)?;
            return Err(e);
        }
        let old = std::mem::replace(&mut self.entries, replacement);
        release(old, b)
    }

    /// Copy an existing component under its copied parent. On a repair the
    /// writer's indexes are unavailable. Exact parent identity, tag and bytes
    /// establish that the original canonical ID and depth still apply.
    pub(crate) fn append_copy(
        &mut self,
        source: NameId,
        prefix: NameId,
        component: Component<'_>,
        b: &mut Budget,
    ) -> Result<NameId, NameError> {
        if !self.first_child.is_empty() {
            return self.append(prefix, component, b);
        }
        let (tag, bytes) = match component {
            Component::Number(n) => (1, n),
            Component::String(s) => (2, s.as_bytes()),
        };
        if source.0 as usize >= self.published || source == NameId::ANONYMOUS {
            return Err(ResourceError::Invariant.into());
        }
        let original = self.get(source)?;
        if self.get(NameId(original.prefix))?.canonical != self.get(prefix)?.canonical
            || !self.matches_first(source.0, tag, bytes, b)?
        {
            return Err(ResourceError::Invariant.into());
        }
        let slot = self.nodes.len();
        let id = NameId(u32::try_from(slot).map_err(|_| ResourceError::Storage)?);
        self.nodes
            .grow(b, slot.checked_add(1).ok_or(ResourceError::Counter)?)?;
        self.nodes.push(Name {
            prefix: prefix.0,
            ..original
        });
        Ok(id)
    }

    /// Component bytes are decoded UTF-8 or canonical decimal digits, not JSON.
    /// Scanner integration must supply exactly the decoded real-format payload.
    /// All calls use this run's unchanged name table and original charged ledger.
    /// Failure publishes no raw node or canonical entry; reserved capacity may
    /// remain owned. The caller publishes the serialized id only after success.
    pub(crate) fn append(
        &mut self,
        prefix: NameId,
        component: Component<'_>,
        b: &mut Budget,
    ) -> Result<NameId, NameError> {
        if self.first_child.is_empty() {
            return Err(ResourceError::Invariant.into());
        }
        let (tag, bytes) = match component {
            Component::Number(n) => (1, n),
            Component::String(s) => (2, s.as_bytes()),
        };
        // One span reservation covers validation, hashing and payload copying.
        // It is never charged once per byte inside any of those loops.
        b.charge_work(bytes.len() as u64 + 1)?;
        if tag == 1
            && (bytes.is_empty()
                || (bytes.len() > 1 && bytes[0] == b'0')
                || !bytes.iter().all(u8::is_ascii_digit))
        {
            return Err(NameError::InvalidNumber);
        }
        let p = self.get(prefix)?;
        let depth = p.depth().checked_add(1).ok_or(ResourceError::Counter)?;
        if depth > STRUCTURE_DEPTH {
            return Err(ResourceError::StructureDepth.into());
        }
        let len = u32::try_from(bytes.len()).map_err(|_| NameError::NumericRange)?;
        let end = self
            .bytes
            .len()
            .checked_add(bytes.len())
            .ok_or(ResourceError::Counter)?;
        u32::try_from(end).map_err(|_| ResourceError::Storage)?;
        let slot = u32::try_from(self.nodes.len()).map_err(|_| ResourceError::Storage)?;
        // A canonical prefix indexes its first child directly. Only
        // later, distinct children need a hash bucket.
        let first = self.first_child[p.canonical as usize];
        let (canonical, insert) = if first == 0 {
            (slot, None)
        } else if self.matches_first(first, tag, bytes, b)? {
            (first, None)
        } else {
            let hash = Self::hash(p.canonical, tag, bytes);
            let mut position = if self.entries.is_empty() {
                None
            } else {
                Some(self.position(hash, p.canonical, tag, bytes, b)?)
            };
            let existing = position
                .filter(|pos| self.entries[*pos].hash != 0)
                .map(|pos| self.entries[pos].name);
            if existing.is_none() && self.indexed + 1 > self.entries.len() / 4 * 3 {
                self.grow_index(b)?;
                position = Some(self.position(hash, p.canonical, tag, bytes, b)?);
            }
            let position = position.ok_or(ResourceError::Invariant)?;
            (
                existing.unwrap_or(slot),
                existing.is_none().then_some((position, hash)),
            )
        };
        let required = self
            .nodes
            .len()
            .checked_add(1)
            .ok_or(ResourceError::Counter)?;
        self.nodes.grow(b, required)?;
        b.grow_vec(&mut self.first_child, required)?;
        self.bytes.grow(b, end)?;
        let offset = self.bytes.len() as u32;
        self.bytes.extend_from_slice(bytes);
        self.nodes.push(Name {
            depth_tag: (depth << 2) | tag,
            prefix: prefix.0,
            canonical,
            offset,
            len,
        });
        self.first_child.push(0);
        // All failure points precede simultaneous raw/canonical publication.
        if first == 0 {
            self.first_child[p.canonical as usize] = slot;
        } else if let Some((position, hash)) = insert {
            self.entries[position] = Entry { hash, name: slot };
            self.indexed += 1;
        }
        Ok(NameId(slot))
    }

    /// Root-to-leaf lexicographic order, never canonical-id order.
    /// No memo is created; both temporary paths are released before returning.
    /// Panics require whole-run discard, never reuse of an unwound ledger.
    pub(crate) fn compare(
        &self,
        a: NameId,
        c: NameId,
        b: &mut Budget,
    ) -> Result<Ordering, ResourceError> {
        b.charge_work(3)?; // comparison entry and two flat allocation releases
        let (x, y) = (self.get(a)?, self.get(c)?);
        if x.canonical == y.canonical {
            return Ok(Ordering::Equal);
        }
        let mut left = Vec::new();
        let mut right = Vec::new();
        let result = (|| {
            self.path(a, &mut left, b)?;
            self.path(c, &mut right, b)?;
            for (a, c) in left.iter().rev().zip(right.iter().rev()) {
                b.charge_work(1)?;
                let (x, y) = (self.get(*a)?, self.get(*c)?);
                let tag = x.tag().cmp(&y.tag());
                if tag != Ordering::Equal {
                    return Ok(tag);
                }
                if x.tag() == 1 && x.len != y.len {
                    return Ok(x.len.cmp(&y.len));
                }
                b.charge_work(u64::from(x.len.min(y.len)) + 1)?;
                let order = self.payload(x).cmp(self.payload(y));
                if order != Ordering::Equal {
                    return Ok(order);
                }
            }
            Ok(left.len().cmp(&right.len()))
        })();
        let count = left.len() + right.len();
        release(left, b)?;
        release(right, b)?;
        b.release_frames(count)?;
        result
    }

    fn path(
        &self,
        mut id: NameId,
        path: &mut Vec<NameId>,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        while id != NameId::ANONYMOUS {
            b.charge_work(1)?;
            let n = self.get(id)?;
            let len = path.len().checked_add(1).ok_or(ResourceError::Counter)?;
            b.reserve_frames(1)?;
            if let Err(e) = b.grow_vec(path, len) {
                b.release_frames(1)?;
                return Err(e);
            }
            path.push(id);
            id = NameId(n.prefix);
        }
        Ok(())
    }
}

impl LevelNames for Names<'_> {
    fn raw_summary(&self, id: NameId) -> Result<NameSummary, ResourceError> {
        let n = self.get(id)?;
        Ok(NameSummary {
            canonical: n.canonical,
            depth: n.depth(),
        })
    }
}

impl OrderedLevelNames for Names<'_> {
    fn compare_names(
        &self,
        a: NameId,
        c: NameId,
        b: &mut Budget,
    ) -> Result<Ordering, ResourceError> {
        self.compare(a, c, b)
    }
}

fn release<T: Copy + crate::resource::charged::Charged>(
    v: Vec<T>,
    b: &mut Budget,
) -> Result<(), ResourceError> {
    let bytes = v
        .capacity()
        .checked_mul(crate::resource::charged::bytes::<T>())
        .ok_or(ResourceError::Counter)?;
    drop(v);
    b.release(bytes as u64)
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    Name => 20,
    Entry => 16,
}

#[cfg(test)]
mod prefix_tests {
    use super::*;
    #[test]
    fn sealed_names_share_rows_but_hide_later_children_and_aliases() {
        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let root = NameId::ANONYMOUS;
        let a = names.append(root, Component::String("A"), &mut b).unwrap();
        let alias = names.append(root, Component::String("A"), &mut b).unwrap();
        let mut early = names.freeze(&mut b).unwrap();
        assert!(early.first_child.is_empty() && early.entries.is_empty());
        assert_eq!(early.nodes.as_ptr(), names.nodes.as_ptr());
        assert_eq!(early.bytes.as_ptr(), names.bytes.as_ptr());
        assert!(early.append(a, Component::String("X"), &mut b).is_err());
        assert_eq!(
            early.discard_since(1, &mut b),
            Err(ResourceError::Invariant)
        );
        assert!(early.freeze(&mut b).is_none());

        // The first child mutates only the writer's own link. Its alias
        // and a differently tagged child exercise both canonical indexes.
        let n = names
            .append(alias, Component::Number(b"42"), &mut b)
            .unwrap();
        let m = names.append(a, Component::String("42"), &mut b).unwrap();
        let copy = names.append(a, Component::Number(b"42"), &mut b).unwrap();
        let later = names.freeze(&mut b).unwrap();
        let cut = names.len();
        assert_eq!(later.get(copy).unwrap().canonical, n.0);
        assert_eq!(later.compare(n, copy, &mut b).unwrap(), Ordering::Equal);
        assert!(
            matches!(later.view(n,&mut b),Ok(Some((parent,Component::Number(b"42")))) if parent == alias)
        );
        for (tag, child) in [(Component::Number(b"42"), n), (Component::String("42"), m)] {
            assert_eq!(early.find_component(a, tag, &mut b).unwrap(), None);
            assert_eq!(
                later.find_component(alias, tag, &mut b).unwrap(),
                Some(child)
            );
            assert!(early.resolve_slot(child.0, &mut b).is_err());
            let limited = Names::try_from((&later, early.len())).unwrap();
            assert_eq!(limited.find_component(a, tag, &mut b).unwrap(), None);
        }
        // Grow past the initial row, byte and hash capacities, then roll
        // the private suffix back while both readers are still alive.
        for i in 0..64 {
            names
                .append(alias, Component::String(&format!("v{i}")), &mut b)
                .unwrap();
        }
        assert_eq!(later.nodes.as_ptr(), names.nodes.as_ptr());
        assert_eq!(later.bytes.as_ptr(), names.bytes.as_ptr());
        assert_eq!(
            later
                .find_component(a, Component::String("v0"), &mut b)
                .unwrap(),
            None
        );
        names.discard_since(cut, &mut b).unwrap();
        assert_eq!(
            names
                .find_component(a, Component::String("42"), &mut b)
                .unwrap(),
            Some(m)
        );
        assert_eq!(
            names.discard_since(cut - 1, &mut b),
            Err(ResourceError::Invariant)
        );
        drop(later);
        assert_eq!(
            early
                .find_component(root, Component::String("A"), &mut b)
                .unwrap(),
            Some(a)
        );
        drop(early);
        // Dropping the last reader never makes published slots writable.
        assert_eq!(
            names.discard_since(cut - 1, &mut b),
            Err(ResourceError::Invariant)
        );
        assert_eq!(
            names
                .find_component(alias, Component::Number(b"42"), &mut b)
                .unwrap(),
            Some(n)
        );
        assert_eq!(
            names.append(a, Component::String("reuse"), &mut b).unwrap(),
            NameId(cut as u32)
        );
    }

    #[test]
    fn repeated_publication_has_no_new_storage_charges() {
        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let root = NameId::ANONYMOUS;
        for label in ["", "name"] {
            let id = names
                .append(root, Component::String(label), &mut b)
                .unwrap();
            let before = b.snapshot().live_capacity_bytes;
            let one = names.freeze(&mut b).unwrap();
            let two = names.freeze(&mut b).unwrap();
            assert_eq!(
                two.find_component(root, Component::String(label), &mut b)
                    .unwrap(),
                Some(id)
            );
            assert!(
                matches!(one.view(id,&mut b),Ok(Some((_,Component::String(value)))) if value == label)
            );
            drop((one, two));
            assert_eq!(b.snapshot().live_capacity_bytes, before);
        }
    }

    #[test]
    fn adjacent_children_and_aliases_survive_suffix_reuse() {
        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let root = NameId::ANONYMOUS;
        let a = names.append(root, Component::String("a"), &mut b).unwrap();
        let ab = names.append(a, Component::String("b"), &mut b).unwrap();
        assert!(names.entries.is_empty());
        let alias = names.append(root, Component::String("a"), &mut b).unwrap();
        let again = names.append(alias, Component::String("b"), &mut b).unwrap();
        assert_eq!(names.get(again).unwrap().canonical, ab.0);
        assert!(names.entries.is_empty());
        let other = names
            .append(again, Component::Number(b"1"), &mut b)
            .unwrap();
        assert_eq!(
            names
                .find_component(ab, Component::Number(b"1"), &mut b)
                .unwrap(),
            Some(other)
        );
        assert_eq!(
            names
                .find_component(again, Component::String("1"), &mut b)
                .unwrap(),
            None
        );
        assert!(names.entries.is_empty());
        let next = names.append(ab, Component::String("1"), &mut b).unwrap();
        assert_eq!(names.indexed, 1);
        assert_eq!(
            names
                .find_component(again, Component::String("1"), &mut b)
                .unwrap(),
            Some(next)
        );
        names.discard_since(ab.0 as usize, &mut b).unwrap();
        assert_eq!(names.indexed, 0);
        assert_eq!(
            names
                .find_component(a, Component::String("b"), &mut b)
                .unwrap(),
            None
        );
        assert_eq!(names.append(a, Component::String("c"), &mut b).unwrap(), ab);
        assert_eq!(
            names
                .find_component(a, Component::String("c"), &mut b)
                .unwrap(),
            Some(ab)
        );
    }

    #[test]
    fn visible_components_and_raw_handles_follow_the_prefix() {
        let mut budget = Budget::new();
        let mut names = Names::new(&mut budget).unwrap();
        let root = NameId::ANONYMOUS;
        let a = names
            .append(root, Component::String("A"), &mut budget)
            .unwrap();
        let alias = names
            .append(root, Component::String("A"), &mut budget)
            .unwrap();
        let n = names
            .append(alias, Component::Number(b"42"), &mut budget)
            .unwrap();
        let complete = names.len();
        let mut view = Names::try_from((&names, complete)).unwrap();
        assert_eq!(
            view.find_component(a, Component::Number(b"42"), &mut budget)
                .unwrap(),
            Some(n)
        );
        assert!(
            matches!(view.view(n,&mut budget),Ok(Some((p,Component::Number(b"42")))) if p==alias)
        );
        let earlier = Names::try_from((&view, alias.0 as usize)).unwrap();
        assert_eq!(
            earlier
                .find_component(root, Component::String("A"), &mut budget)
                .unwrap(),
            Some(a)
        );
        assert!(
            earlier
                .find_component(a, Component::Number(b"42"), &mut budget)
                .unwrap()
                .is_none()
        );
        assert!(earlier.resolve_slot(alias.0, &mut budget).is_err());
        assert!(
            earlier
                .find_component(alias, Component::Number(b"42"), &mut budget)
                .is_err()
        );
        assert!(Names::try_from((&earlier, complete)).is_err());
        assert!(Names::try_from((&names, 0)).is_err());
        assert!(Names::try_from((&names, complete + 1)).is_err());
        assert!(
            view.append(root, Component::String("new"), &mut budget)
                .is_err()
        );
        assert!(view.discard_since(1, &mut budget).is_err());
        assert_eq!(names.len(), complete);
    }
}
