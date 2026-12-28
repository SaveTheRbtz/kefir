//! Graph-local structural identities. Only the immutable part of a row
//! participates in interning. A source hit recovers a node, never a judgment.

use super::directory::Directory;
use super::*;
use crate::resource::charged::bytes;

struct Row {
    node: Node,
    info: Info,
}

crate::resource::charged::charged! {
    Node => 20,
    Info => 12,
    Row => 32,
    Vec<Row> => 24,
}

const EMPTY: Info = Info {
    inferred: NONE,
    reduction: NONE,
    whnf: NONE,
};

// A retained graph must fit its rows, their next doubling and a nonempty
// header under the quota. Keep the largest eligible power of two contiguous.
// Only graphs that must retire can enter the segmented suffix. Match the
// source arena's 16 MiB growth unit, or one prefix for smaller quotas.
const FIRST: usize = 1 << ((retention::QUOTA - 1) / (2 * bytes::<Row>() as u64)).ilog2();
const CHUNK: usize = (16 << 20) / bytes::<Row>();
const SPAN: usize = if FIRST < CHUNK { FIRST } else { CHUNK };

// The final doubling can be larger than a spill chunk. Many graphs
// cross that boundary in their last declaration. Give them one chunk
// first, keeping the entire prefix directly indexed. If it fills, finish
// the doubling in one more allocation. Even if every growth copies, the
// extra copy is smaller than FIRST and total copying stays below 2x.
const HALF: usize = FIRST / 2;
const PARTIAL: usize = HALF + SPAN;

fn prefix_capacity(len: usize) -> usize {
    if PARTIAL < FIRST && len == HALF {
        PARTIAL
    } else {
        logical(len + 1)
    }
}

#[derive(Default)]
struct Rows {
    first: Vec<Row>,
    spill: Vec<Vec<Row>>,
    len: Id,
    limit: Id,
}

impl Rows {
    #[cold]
    #[inline(never)]
    fn grow(&mut self, b: &mut Budget, reserved: &mut u64) -> R<()> {
        debug_assert_eq!(self.len, self.limit);
        if (self.len as usize) >= FIRST {
            return self.add_chunk(b, reserved);
        }
        let next = prefix_capacity(self.first.len());
        let extra = next - self.first.len();
        charge_bytes(b, reserved, extra * bytes::<Row>())?;
        self.first
            .try_reserve_exact(extra)
            .map_err(|_| alloc_failed())?;
        self.limit = next as Id;
        Ok(())
    }

    fn add_chunk(&mut self, b: &mut Budget, reserved: &mut u64) -> R<()> {
        room(b, reserved, &mut self.spill, 1)?;
        charge_bytes(b, reserved, SPAN * bytes::<Row>())?;
        let mut next = Vec::new();
        next.try_reserve_exact(SPAN).map_err(|_| alloc_failed())?;
        self.spill.push(next);
        self.limit += SPAN as Id;
        Ok(())
    }

    #[cold]
    fn spilled(&self, x: usize) -> &Row {
        let i = x - self.first.len();
        &self.spill[i / SPAN][i % SPAN]
    }

    #[cold]
    fn spilled_mut(&mut self, x: usize) -> &mut Row {
        let i = x - self.first.len();
        &mut self.spill[i / SPAN][i % SPAN]
    }

    #[inline(always)]
    fn push(&mut self, row: Row) {
        debug_assert!(self.len < self.limit);
        self.spill.last_mut().unwrap_or(&mut self.first).push(row);
        self.len += 1;
    }
}

impl std::ops::Index<usize> for Rows {
    type Output = Row;
    #[inline(always)]
    fn index(&self, x: usize) -> &Row {
        if x < self.first.len() {
            &self.first[x]
        } else {
            self.spilled(x)
        }
    }
}
impl std::ops::IndexMut<usize> for Rows {
    #[inline(always)]
    fn index_mut(&mut self, x: usize) -> &mut Row {
        if x < self.first.len() {
            &mut self.first[x]
        } else {
            self.spilled_mut(x)
        }
    }
}

#[derive(Default)]
pub(super) struct Heap {
    pub(super) masks: Vec<[u32; 3]>,
    rows: Rows,
    edges: Vec<Id>,
    pub(super) envs: Vec<(u32, Id)>,
    // Only entries strictly below next_local are active. Reuse the
    // high-water allocation across derive/equal returns and graph handoffs.
    pub(super) domains: Vec<Id>,
    // IDs for one exact prefix of domains, including inactive positions
    // available for replay. Discard the suffix at the first changed domain.
    pub(super) locals: Vec<Id>,
    index: Directory,
    pub(super) contexts: Contexts,
    pub(super) code: Vec<u32>,
    pub(super) source: Exact,
    pub(super) equal_pairs: [Map<(Id, Id), ()>; 3],
}

impl Stored {
    pub(in super::super) const SPILL_HEADER: usize = bytes::<Vec<Row>>() + 2 * bytes::<Id>();

    // Retention prices each row store at a power of two. Charge
    // the live budget only for capacity actually requested.
    pub(in super::super) fn row_padding(&self) -> u64 {
        if PARTIAL < FIRST && self.h.rows.limit as usize == PARTIAL {
            (FIRST.saturating_sub(PARTIAL) * bytes::<Row>()) as u64
        } else {
            0
        }
    }

    // Leave room for the largest single growth while deciding on retention.
    // The actual growth remains independently charged by Directory / map_put.
    pub(in super::super) fn replacement(&self) -> u64 {
        // An arena vector charges the additional logical capacity on
        // doubling. Hash tables charge the whole replacement. Count the
        // next doubling even when there is room in this allocation.
        fn grow<T: crate::resource::charged::Charged>(xs: &[T]) -> u64 {
            logical(xs.len()) as u64 * crate::resource::charged::bytes::<T>() as u64
        }
        let h = &self.h;
        // Spilled graphs outgrew the quota under the doubling policy.
        // Keep that decision even if the smaller actual charge now fits.
        if !h.rows.spill.is_empty() {
            return retention::QUOTA;
        }
        let mut bytes =
            (2 * h.source.slots.len() as u64 * Exact::SLOT as u64).max(h.contexts.replacement());
        for pairs in &h.equal_pairs {
            if !pairs.is_empty() {
                bytes = bytes.max(2 * map_bytes::<(u32, u32), ()>(logical(pairs.len())) as u64);
            }
        }
        // Adjacent applications and bindings have no directory entry.
        // Size the next replacement from the actual slots.
        bytes
            .max(h.index.replacement_bytes())
            .max(grow(&h.rows.first))
            .max(grow(&h.envs))
            .max(grow(&h.edges))
            .max(grow(&h.code))
            // locals grows only with domains and has the same element size.
            .max(grow(&h.domains))
    }
}

// A single directory serves both stores. It tests the whole hash
// before calling the candidate predicate. The high bit identifies the store.
// Both use one-based entries because zero denotes a vacant bucket.
const ENV: u32 = 1 << 31;

#[derive(Clone, Copy)]
enum Tail<'a> {
    Input(&'a [Id]),
    Span(Args),
}

#[inline]
fn range(a: Args) -> std::ops::Range<usize> {
    // Every stored span ends within the append-only edge array.
    a.start as usize..a.start as usize + a.len as usize
}

// Full application collisions cost a second edge scan. Use the same
// placement on every target so even that extra work is deterministic.
#[inline]
fn short_hash(ci: u32, levels: &[LevelId]) -> u32 {
    fingerprint([
        2,
        ci,
        levels[0].slot(),
        levels.get(1).copied().unwrap_or(LevelId::ZERO).slot(),
    ])
}
#[inline]
fn fingerprint<const N: usize>(keys: [u32; N]) -> u32 {
    let mut h = 0x243f_6a88u32;
    for x in keys {
        h = (h ^ x).wrapping_mul(0x9e37_79b1).rotate_left(11);
    }
    (h ^ (h >> 16)) & !ENV
}

// The complete append has already been reserved. Fixed lengths keep
// common short spines inline without accessing any spare elements.
#[inline(always)]
fn append_operands(edges: &mut Vec<Id>, xs: &[Id]) {
    debug_assert!(xs.len() <= edges.capacity() - edges.len());
    match xs.len() {
        1 => edges.extend_from_slice(&xs[..1]),
        2 => edges.extend_from_slice(&xs[..2]),
        3 => edges.extend_from_slice(&xs[..3]),
        4 => edges.extend_from_slice(&xs[..4]),
        5 => edges.extend_from_slice(&xs[..5]),
        6 => edges.extend_from_slice(&xs[..6]),
        7 => edges.extend_from_slice(&xs[..7]),
        8 => edges.extend_from_slice(&xs[..8]),
        _ => edges.extend_from_slice(xs),
    }
}

#[cfg(test)]
#[test]
fn append_matches_slice_copy_across_widths_and_offsets() {
    let ids: Vec<Id> = (0..40u32).map(|x| x.wrapping_mul(0x9e37_79b1)).collect();
    for offset in 0..8 {
        for width in 0..=32 {
            let mut dst = Vec::with_capacity(offset + width);
            let cap = dst.capacity();
            dst.extend_from_slice(&ids[..offset]);
            append_operands(&mut dst, &ids[offset..offset + width]);
            assert_eq!(dst, ids[..offset + width]);
            assert_eq!(dst.capacity(), cap);
        }
    }
}

// Fixed-width comparisons cover the entire span. Overlap is harmless.
#[inline(always)]
fn same_operands(a: &[Id], b: &[Id]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    match a.len() {
        1 => a[0] == b[0],
        2 => a[..2] == b[..2],
        n @ 3..=4 => (a[..2] == b[..2]) & (a[n - 2..] == b[n - 2..]),
        n @ 5..=8 => (a[..4] == b[..4]) & (a[n - 4..] == b[n - 4..]),
        n @ 9..=16 => (a[..8] == b[..8]) & (a[n - 8..] == b[n - 8..]),
        _ => a == b,
    }
}

#[cfg(test)]
#[test]
fn operand_equality_checks_the_middle_and_both_ends() {
    let a: Vec<Id> = (0..=2 * MAX_ARITY as u32)
        .map(|i| i.wrapping_mul(0xa13d_2251))
        .collect();
    for end in 0..=a.len() {
        let x = &a[..end];
        let mut b = x.to_vec();
        assert!(same_operands(x, &b));
        for j in 0..end {
            b[j] ^= 1;
            assert!(!same_operands(x, &b));
            b[j] ^= 1;
            assert!(!same_operands(x, &b[..j]));
        }
    }
}

// Every edge of a new application points backwards. The largest
// operand (including the head) can own its immediate successor.
// Compute the owner with the same fold as the fingerprint so splitting
// the application differently never changes where we look for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CallKey {
    newest: Id,
    hash: u32,
}

impl CallKey {
    #[inline]
    fn new(head: Id) -> Self {
        Self {
            newest: head,
            hash: head ^ 0x243f_6a88,
        }
    }

    #[inline]
    fn feed(&mut self, x: Id) {
        self.newest = self.newest.max(x);
        self.hash = self.hash.wrapping_mul(0x9e37_79b1) ^ x;
    }

    // The running hash already covers the entire key in application
    // order. Include the arity and mix the final operand into the high
    // bits as well. Only the exact ordered edge comparison can match.
    #[inline]
    fn fingerprint(self, len: u32) -> u32 {
        let h = self.hash.wrapping_mul(0x9e37_79b1) ^ len;
        (h ^ (h >> 16)) & !ENV
    }

    #[inline]
    fn collect(head: Id, prefix: &[Id], tail: &[Id]) -> Self {
        let mut key = Self::new(head);
        for &x in prefix {
            key.feed(x);
        }
        for &x in tail {
            key.feed(x);
        }
        key
    }

    // The latest row has no successor yet. When it is the last argument
    // the directory will not be consulted and the hash is immaterial.
    #[inline]
    fn for_join(next: Id, head: Id, prefix: &[Id], tail: &[Id]) -> Self {
        let last = tail[tail.len() - 1];
        if last + 1 == next {
            Self::new(last)
        } else {
            Self::collect(head, prefix, tail)
        }
    }
}

impl Heap {
    fn same_captures<const COMPILED: bool>(
        &self,
        env: u32,
        mut current: u32,
        other_env: u32,
        mut older: u32,
        values: &[Id],
    ) -> bool {
        // Compare each witness using its own support. Even equal
        // environment IDs do not imply equal projected values.
        let mut right = other_env;
        let mut left = env;

        while current != 0 && older != 0 {
            let x = if COMPILED {
                values[current.trailing_zeros() as usize]
            } else {
                let Some(x) = self.captured_at(&mut left, current.trailing_zeros()) else {
                    return false;
                };
                x
            };
            if self.captured_at(&mut right, older.trailing_zeros()) != Some(x) {
                return false;
            }
            if COMPILED {
                current &= current - 1;
            } else {
                current >>= 1 + current.trailing_zeros();
            }
            older >>= 1 + older.trailing_zeros();
        }
        current == 0 && older == 0
    }

    #[inline]
    fn captured_at(&self, env: &mut u32, skip: u32) -> Option<Id> {
        for _ in 0..skip {
            if *env == 0 {
                return None;
            }
            *env = self.envs[(*env - 1) as usize].0;
        }
        if *env == 0 {
            return None;
        }
        let (older, x) = self.envs[(*env - 1) as usize];
        *env = older;
        Some(x)
    }
}

impl Dag<'_, '_, '_, '_> {
    #[inline]
    pub(super) fn node(&self, x: Id) -> Node {
        self.h.rows[x as usize].node
    }

    #[inline]
    pub(super) fn info(&self, x: Id) -> Info {
        self.h.rows[x as usize].info
    }

    #[inline]
    pub(super) fn info_mut(&mut self, x: Id) -> &mut Info {
        &mut self.h.rows[x as usize].info
    }

    // No in-progress marker. A nested proof can occupy this position
    // while we compare. Preserve that equation and spill the next one.
    #[inline]
    pub(super) fn record_first(&mut self, hi: Id, receipt: u32) -> bool {
        let row = &mut self.h.rows[hi as usize];
        if let Node::App(_, _, first) = &mut row.node
            && (*first == NONE || *first == receipt)
        {
            *first = receipt;
            return true;
        }
        if binder_owner(hi, row.node) {
            debug_assert!(receipt < TYPED_BIT && receipt & 3 != 3);
            let word = &mut row.info.reduction;
            debug_assert!(*word == hi || *word >= TYPED_BIT);
            let tag = TYPED_BIT | receipt;
            if *word == NONE || *word == hi || *word == tag {
                *word = tag;
                return true;
            }
        }
        false
    }

    #[inline]
    fn publish(&mut self, entry: Option<(u32, usize, u32)>, node: Node) -> R<Id> {
        let id = self.h.rows.len;
        if id >= TYPED_BIT - 1 {
            return no();
        }
        if id == self.h.rows.limit {
            self.h.rows.grow(self.k.b, &mut self.reserved)?;
        }
        if let Some((owner, at, hash)) = entry {
            self.h
                .index
                .insert(owner, at, hash, id + 1, self.k.b, &mut self.reserved)?;
        }
        self.h.rows.push(Row { node, info: EMPTY });
        Ok(id)
    }

    // On a hit the constant row is also a witness to its already interned
    // substitution. The ordered parameter names and every canonical actual
    // must match. No identity comes from the fingerprint alone.
    #[inline(always)]
    pub(super) fn short_constant(&mut self, name: NameId, ls: &[LevelId], li: u32) -> R<Id> {
        let ci = self.k.const_info(name)?;
        // Refresh the signature before trusting its parameter names.
        // Keep the same owner through the graph probe and a possible miss.
        let params = self.k.const_view(ci)?.params;
        let Some(owner) = self.k.short_owner(params, ls.len())? else {
            return no();
        };
        let a = self.k.canonical_substitution(ls[0], li)?;
        let b = if ls.len() == 2 {
            self.k.canonical_substitution(ls[1], li)?
        } else {
            LevelId::ZERO
        };
        let levels = &[a, b][..ls.len()];
        let hash = short_hash(ci, levels);
        match self.h.index.probe(0, hash, |word| {
            let Node::Const(old, cli) = self.node(word - 1) else {
                return false;
            };
            old == ci
                && self.k.linsts[cli as usize].owner == owner
                && self.k.li_levels(cli) == levels
        }) {
            Probe::Found(word) => Ok(word - 1),
            Probe::Vacant(at) => {
                let cli = self.k.intern_owned(owner, levels)?;
                if cli == NONE {
                    return no();
                }
                self.publish(Some((0, at, hash)), Node::Const(ci, cli))
            }
        }
    }

    #[inline]
    pub(super) fn mk(&mut self, n: Node) -> R<Id> {
        let (owner, hash) = match n {
            Node::Var(rank, ty) => (ty, fingerprint([0, rank, ty])),
            Node::Sort(l) => (0, fingerprint([1, l.slot()])),
            Node::Const(ci, li) => {
                let hash = if li != 0
                    && matches!(
                        self.k.linsts[li as usize].owner,
                        InstanceOwner::Singleton(_) | InstanceOwner::Pair(_)
                    ) {
                    short_hash(ci, self.k.li_levels(li))
                } else {
                    fingerprint([2, ci, li])
                };
                (0, hash)
            }
            // Only closed and range-only binders use the whole environment.
            // A nonempty exact mask uses captured_binder from both constructors.
            Node::Lam(d, s) => (d, fingerprint([3, d, s.body.slot(), s.env, s.li])),
            Node::Pi(d, s) => (d, fingerprint([4, d, s.body.slot(), s.env, s.li])),
            Node::Fun(d, s) => (d, fingerprint([5, d, s.body.slot(), s.env, s.li])),
            Node::Let(t, s, nondep) => (
                t,
                fingerprint([6, t, s.body.slot(), s.env, s.li, nondep as u32]),
            ),
            Node::Proj(ci, i, x) => (x, fingerprint([7, ci, i, x])),
            Node::Lit(e) => (0, fingerprint([8, e.slot()])),
            Node::Wide(i) => (0, fingerprint([13, i])),
            Node::Small(a, b) => (0, fingerprint([11, a, b])),
            Node::Ascribed(ty, x) => (ty.max(x), fingerprint([12, ty, x])),
            // Applications must compare the actual edges, never their offsets.
            Node::App(..) => return no(),
        };
        match self
            .h
            .index
            .probe(owner, hash, |word| self.node(word - 1) == n)
        {
            Probe::Found(word) => Ok(word - 1),
            Probe::Vacant(at) => self.publish(Some((owner, at, hash)), n),
        }
    }

    // A binder reads only its domain and the outer slots selected by
    // its body's mask. Keep an existing environment as a witness for
    // these slots. A compiled binder has only arguments at hand, so
    // materialize its environment on a miss. Both paths compare every
    // captured value, including zero, under the exact origin and instance.
    #[inline(always)]
    pub(super) fn captured_binder(
        &mut self,
        lambda: bool,
        domain: Id,
        scope: Scope,
        mask: u32,
        prefix: Option<Args>,
    ) -> R<Id> {
        match prefix {
            Some(args) => self.captured_slots::<true>(lambda, domain, scope, u64::from(mask), args),
            None => self.captured_slots::<false>(
                lambda,
                domain,
                scope,
                u64::from(mask),
                Args::default(),
            ),
        }
    }

    #[inline(never)]
    pub(super) fn captured_slots<const COMPILED: bool>(
        &mut self,
        lambda: bool,
        domain: Id,
        mut scope: Scope,
        mask: u64,
        args: Args,
    ) -> R<Id> {
        let node = |s| {
            if lambda {
                Node::Lam(domain, s)
            } else {
                Node::Pi(domain, s)
            }
        };
        if mask == 0 {
            scope.env = 0;
            return self.mk(node(scope));
        }
        let width = (u64::BITS - mask.leading_zeros()) as usize;
        debug_assert!(!COMPILED || width <= args.len as usize);
        self.k.steps_by(width as u64)?;
        // A linked scope is immutable and can witness its own captures.
        // A checked argument prefix may need to become a linked scope on
        // a miss. Keep its selected values with zeroes in absent slots.
        // Only a compact (32-bit) mask can be compiled. The binder itself uses bit zero.
        let mut values = [0u32; (u32::BITS - 1) as usize];
        let mut fold = 0u32;
        let mut bits = mask;
        if COMPILED {
            let captures = &mut values[..width];
            let args = self.slice(args);
            while bits != 0 {
                let i = bits.trailing_zeros() as usize;
                let x = args[args.len() - 1 - i];
                captures[i] = x;
                fold = fold.rotate_left(7).wrapping_mul(0x9e37_79b1) ^ x;
                bits &= bits - 1;
            }
        } else if width >= 8 {
            // At a cache line of bindings, use the same lexical display
            // as slot(). Fill through the oldest required binding once.
            const { assert!(u64::BITS as usize <= WINDOW) }
            if scope.env == 0 {
                return no();
            }
            // Getting the parent past the oldest capture also loads
            // its value. An empty parent is valid at exactly this depth.
            self.displayed(scope.env, width as u32)?;
            let d = &self.display;
            while bits != 0 {
                let i = bits.trailing_zeros() as usize;
                let x = d.at(i).1;
                fold = fold.rotate_left(7).wrapping_mul(0x9e37_79b1) ^ x;
                bits &= bits - 1;
            }
        } else {
            let mut env = scope.env;
            while bits != 0 {
                if env == 0 {
                    return no();
                }
                let (parent, x) = self.h.envs[(env - 1) as usize];
                env = parent;
                if bits & 1 != 0 {
                    fold = fold.rotate_left(7).wrapping_mul(0x9e37_79b1) ^ x;
                }
                bits >>= 1;
            }
        }

        let kind = if lambda { 3 } else { 4 };
        let identity = self.k.exprs.closure_hint(scope.body);
        let key = |body| fingerprint([kind, domain, body, fold, scope.li]);
        let mut hash = key(identity);
        let compared = std::cell::Cell::new(false);
        let extra = std::cell::Cell::new(0u64);
        let lookups = std::cell::Cell::new(1u64);
        let same = |word: u32| {
            let other = match self.node(word - 1) {
                Node::Lam(d, s) if lambda && d == domain => s,
                Node::Pi(d, s) if !lambda && d == domain => s,
                _ => return false,
            };
            if other.li != scope.li {
                return false;
            }
            if other.body != scope.body {
                if compared.replace(true) {
                    return false;
                }
                lookups.set(2);
                if self.k.exprs.closure_hint(other.body) != identity {
                    return false;
                }
                let mut fuel = 32;
                let pair = self
                    .k
                    .exprs
                    .matching_bodies(scope.body, other.body, &mut fuel);
                let visited = u64::from(32 - fuel);
                lookups.set(4 + visited * 2);
                extra.set(extra.get() + visited);
                let Some((current, older)) = pair else {
                    return false;
                };
                // Different spellings need not capture at the same offsets.
                // Meter both spans and use the mask checked by the caller.
                extra.set(extra.get() + width as u64 + u64::from(32 - older.leading_zeros()));
                return u64::from(current) == mask
                    && self
                        .h
                        .same_captures::<COMPILED>(scope.env, current, other.env, older, &values);
            }
            if !COMPILED && scope.env == other.env {
                return true;
            }
            // Charge the full span for every candidate comparison, even on a hash collision.
            extra.set(extra.get() + width as u64);
            let mut env = other.env;
            if COMPILED {
                let captures = &values[..width];
                for (i, &expected) in captures.iter().enumerate() {
                    if env == 0 {
                        return false;
                    }
                    let (parent, x) = self.h.envs[(env - 1) as usize];
                    if (mask >> i) & 1 != 0 && x != expected {
                        return false;
                    }
                    env = parent;
                }
            } else {
                // The fold checked the complete source chain above.
                // A common suffix witnesses every remaining capture.
                let mut bits = mask;
                let mut current = scope.env;
                while bits != 0 {
                    if env == 0 {
                        return false;
                    }
                    let (parent, x) = self.h.envs[(env - 1) as usize];
                    let (next, y) = self.h.envs[(current - 1) as usize];
                    if bits & 1 != 0 && x != y {
                        return false;
                    }
                    if parent == next {
                        return true;
                    }
                    env = parent;
                    current = next;
                    bits >>= 1;
                }
            }
            true
        };
        let mut probe = self.h.index.probe(domain, hash, same);
        // Only one representative per hint. On collision, keep the
        // original body key so unrelated terms of equal depth cannot
        // build a quadratic cluster. The second probe is exact-only.
        if compared.get() && matches!(probe, Probe::Vacant(_)) {
            hash = key(scope.body.slot());
            probe = self.h.index.probe(domain, hash, same);
        }
        self.k
            .b
            .observe(crate::resource::Event::TableLookups, lookups.get());
        if extra.get() != 0 {
            self.k.steps_by(extra.get())?;
        }
        let at = match probe {
            Probe::Found(word) => return Ok(word - 1),
            Probe::Vacant(at) => at,
        };
        if COMPILED {
            self.k.steps_by(width as u64)?;
            scope.env = self.capture_frame(&values[..width])?;
        }
        self.publish(Some((domain, at, hash)), node(scope))
    }

    #[inline]
    pub(super) fn parts(&self, t: Id) -> (Id, Args) {
        match self.node(t) {
            Node::App(head, span, _) => (head, span),
            _ => (t, Args::default()),
        }
    }

    #[inline]
    pub(super) fn slice(&self, a: Args) -> &[Id] {
        &self.h.edges[range(a)]
    }

    #[inline]
    pub(super) fn arg(&self, a: Args, i: u32) -> Id {
        self.slice(a)[i as usize]
    }

    // The short syntax walk already visits the arguments in order. Fold
    // their graph IDs there, avoiding a second traversal. A substituted
    // head may itself be an application, in which case its *operands*
    // have to participate in the key instead of its ID.
    #[inline(always)]
    pub(super) fn read_call<const SRC: bool>(
        &mut self,
        f: Id,
        ids: &mut [Id],
        env: u32,
        li: u32,
    ) -> R<Id> {
        debug_assert!((1..=MAX_ARITY).contains(&ids.len()));
        if !SRC
            && !self.preserve_syntax
            && let Node::Lam(_, s) = self.node(f)
        {
            cache_event!(ResolvedCall, lookup(false));
            return self.read_beta(s, ids, env, li);
        }
        let mut key = CallKey::new(f);
        for x in ids.iter_mut() {
            // Each original operand precedes the already visible root.
            debug_assert!(!SRC || (*x as usize) < self.source_end);
            let row = self
                .k
                .exprs
                .get(ExprId::from_stored_original(*x), self.k.b)?;
            *x = self.read_row::<SRC>(row, env, li)?;
            key.feed(*x);
        }
        let head = self.node(f);
        cache_event!(ResolvedCall, lookup(!matches!(head, Node::App(..))));
        match head {
            Node::App(head, before, _) => self.join(head, before, Tail::Input(ids)),
            _ => self.flat_call(f, ids, key),
        }
    }

    #[inline]
    pub(super) fn apps(&mut self, f: Id, args: &[Id]) -> R<Id> {
        if args.is_empty() {
            return Ok(f);
        }
        let (head, before) = self.parts(f);
        if before.len == 0 && args.len() <= MAX_ARITY {
            return self.flat_call(
                head,
                args,
                CallKey::for_join(self.h.rows.len, head, &[], args),
            );
        }
        self.join(head, before, Tail::Input(args))
    }

    #[inline]
    pub(super) fn apps_from(&mut self, f: Id, tail: Args) -> R<Id> {
        if tail.len == 0 {
            return Ok(f);
        }
        let (head, before) = self.parts(f);
        self.join(head, before, Tail::Span(tail))
    }

    // Keep one copy of each specialization. The flat one neither reads
    // nor copies an old prefix and cannot borrow an existing edge span.
    #[inline(never)]
    fn flat_call(&mut self, head: Id, args: &[Id], key: CallKey) -> R<Id> {
        debug_assert!(
            key == CallKey::collect(head, &[], args)
                || (key.newest + 1 == self.h.rows.len && args.last() == Some(&key.newest))
        );
        self.intern_call(head, Args::default(), Tail::Input(args), Some(key))
    }

    #[inline(never)]
    fn join(&mut self, head: Id, before: Args, tail: Tail<'_>) -> R<Id> {
        self.intern_call(head, before, tail, None)
    }

    #[inline(always)]
    fn intern_call(
        &mut self,
        head: Id,
        before: Args,
        tail: Tail<'_>,
        key: Option<CallKey>,
    ) -> R<Id> {
        let suffix = match tail {
            Tail::Input(args) => args,
            Tail::Span(span) => &self.h.edges[range(span)],
        };
        debug_assert!(!suffix.is_empty());
        if suffix.len() > (NONE - before.len) as usize {
            return no();
        }
        let len = before.len + suffix.len() as u32;
        self.k.steps_by(u64::from(len) + 1)?;
        let prefix = self.slice(before);
        let next = self.h.rows.len;
        cache_event!(FlatCall, lookup(key.is_some()));
        let key = key.unwrap_or_else(|| CallKey::for_join(next, head, prefix, suffix));
        let adjacent = key.newest + 1;
        let entry = if adjacent == next {
            cache_event!(DagAdjacent, lookup(false));
            None
        } else {
            let extra = std::cell::Cell::new(0u64);
            let same = |id| {
                let Node::App(g, span, _) = self.node(id) else {
                    return false;
                };
                if g != head || span.len != len {
                    return false;
                }
                let edges = self.slice(span);
                let equal = if prefix.is_empty() {
                    same_operands(edges, suffix)
                } else {
                    let (left, right) = edges.split_at(prefix.len());
                    left == prefix && right == suffix
                };
                if !equal {
                    // Meter every additional edge scan, including a
                    // conflicting successor with the same head and arity.
                    extra.set(extra.get() + u64::from(len));
                }
                equal
            };
            if same(adjacent) {
                cache_event!(DagAdjacent, lookup(true));
                return Ok(adjacent);
            }
            cache_event!(DagAdjacent, lookup(false));
            let hash = key.fingerprint(len);
            let probe = self
                .h
                .index
                .probe(adjacent - 1, hash, |word| same(word - 1));
            if extra.get() != 0 {
                self.k.steps_by(extra.get())?;
            }
            match probe {
                Probe::Found(word) => return Ok(word - 1),
                Probe::Vacant(at) => Some((adjacent - 1, at, hash)),
            }
        };
        let span = match tail {
            // Existing spans are immutable. A bare head can directly adopt
            // the span, and physically adjacent spans need no repacking.
            Tail::Span(a) if before.len == 0 => a,
            Tail::Span(a) if before.start + before.len == a.start => Args {
                start: before.start,
                len,
            },
            _ => {
                let edges = &mut self.h.edges;
                // A prefix already ending at the append point stays in
                // place. Its old length is fixed in its own node.
                let reuse = before.len != 0 && range(before).end == edges.len();
                let extra = if reuse { len - before.len } else { len };
                if edges.len() > (NONE - extra) as usize {
                    return no();
                }
                let start = if reuse {
                    before.start
                } else {
                    edges.len() as u32
                };
                let end = edges.len() + extra as usize;
                debug_assert!(
                    (self.edge_limit as usize) <= edges.capacity().min(logical(edges.len()))
                );
                if end > self.edge_limit as usize {
                    if end > isize::MAX as usize / std::mem::size_of::<Id>() {
                        return no();
                    }
                    room(self.k.b, &mut self.reserved, edges, extra as usize)?;
                    // Logical capacity only changes on a successful reservation.
                    // Allocator excess alone can never authorize the next span.
                    self.edge_limit = logical(end).min(edges.capacity()).min(NONE as usize) as u32;
                }
                if !reuse && before.len != 0 {
                    edges.extend_from_within(range(before));
                }
                match tail {
                    Tail::Span(a) => edges.extend_from_within(range(a)),
                    Tail::Input(xs) => append_operands(edges, xs),
                }
                Args { start, len }
            }
        };
        self.publish(entry, Node::App(head, span, NONE))
    }

    // A compiled binder already has an exact directory entry. Reserve
    // its selected values and gaps together. No intermediate prefix is
    // looked up here, so the binder's original vacancy remains valid.
    // As with push(), equal IDs imply equal bindings. Two independently
    // built chains may contain the same values.
    #[inline]
    fn capture_frame(&mut self, values: &[Id]) -> R<u32> {
        debug_assert!((1..32).contains(&values.len()));
        let width = values.len() as u32;
        let table = &mut self.h.envs;
        let len = table.len();
        if len >= (NONE - width) as usize {
            return no();
        }
        let end = len + values.len();
        if end > isize::MAX as usize / std::mem::size_of::<(u32, Id)>() {
            return no();
        }
        if len == 0 || end > logical(len) || end > table.capacity() {
            room(self.k.b, &mut self.reserved, table, values.len())?;
        }
        let id = end as u32;

        let mut parent = 0;
        for &value in values.iter().rev() {
            table.push((parent, value));
            parent = table.len() as u32;
        }
        Ok(id)
    }

    /// Intern one extension as a (parent, value) pair. The empty
    /// environment takes no row, and node zero is an ordinary binding.
    #[inline]
    pub(super) fn push(&mut self, env: u32, x: Id) -> R<u32> {
        debug_assert_ne!(x, NONE);
        // IDs are one-based. The entry at index env would have ID env+1.
        // An extension can never precede its parent. A new edge
        // from the last row is unique and the next row is its slot.
        if let Some(&pair) = self.h.envs.get(env as usize) {
            // A different branch may already occupy this position.
            if pair == (env, x) {
                return Ok(env + 1);
            }
        } else {
            debug_assert_eq!(env as usize, self.h.envs.len());
            if env >= NONE - 1 {
                return no();
            }
            room(self.k.b, &mut self.reserved, &mut self.h.envs, 1)?;
            self.h.envs.push((env, x));
            return Ok(env + 1);
        }
        let hash = fingerprint([10, env, x]) | ENV;
        let at = match self.h.index.probe(env.max(x), hash, |id| {
            self.h.envs[(id - 1) as usize] == (env, x)
        }) {
            Probe::Found(id) => return Ok(id),
            Probe::Vacant(at) => at,
        };
        if self.h.envs.len() >= (NONE - 1) as usize {
            return no();
        }
        let id = self.h.envs.len() as u32 + 1;
        room(self.k.b, &mut self.reserved, &mut self.h.envs, 1)?;
        self.h
            .index
            .insert(env.max(x), at, hash, id, self.k.b, &mut self.reserved)?;
        self.h.envs.push((env, x));
        Ok(id)
    }

    #[inline]
    pub(super) fn outer(&self, env: u32) -> u32 {
        self.h.envs[(env - 1) as usize].0
    }
    #[inline]
    pub(super) fn slot(&mut self, mut env: u32, i: u32) -> R<Id> {
        // Every cached edge already has a binding. Only a miss needs
        // the numeric bound on the length of the chain.
        let d = &self.display;
        if d.root == env && (i as usize) < d.depth {
            self.k.steps_by(u64::from(i) + 1)?;
            return Ok(d.at(i as usize).1);
        }
        if i >= env {
            return no();
        }
        self.k.steps_by(u64::from(i) + 1)?;
        if i >= 8 {
            if i < WINDOW as u32 {
                self.resolve_ancestor(env, i + 1)?;
                return Ok(self.display.at(i as usize).1);
            }
            env = self.resolve_ancestor(env, i)?;
            if env == 0 {
                return no();
            }
            return Ok(self.h.envs[(env - 1) as usize].1);
        }
        for _ in 0..i {
            env = self.h.envs[(env - 1) as usize].0;
            if env == 0 {
                return no();
            }
        }
        Ok(self.h.envs[(env - 1) as usize].1)
    }

    // Caller charges the full logical distance. The last parent may
    // be zero when skipping a whole capture prefix. No path extends
    // through zero, even if an abandoned sibling was longer.
    #[inline]
    pub(super) fn displayed(&mut self, env: u32, skip: u32) -> R<u32> {
        if let Some(owner) = self.display.cached(env, skip) {
            return Ok(owner);
        }
        self.resolve_ancestor(env, skip)
    }

    #[inline(never)]
    pub(super) fn resolve_ancestor(&mut self, env: u32, skip: u32) -> R<u32> {
        debug_assert!(env != 0);
        let depth = skip.min(WINDOW as u32) as usize;
        let mask = WINDOW - 1;
        let d = &mut self.display;
        if d.root != env {
            // Popping drops just the first edge. A push can evict the
            // oldest edge. Siblings keep their common suffix.
            if d.root != 0 && d.depth != 0 && d.links[d.start].0 == env {
                d.start = d.start.wrapping_add(1) & mask;
                d.depth -= 1;
            } else {
                let link = self.h.envs[(env - 1) as usize];
                if d.root != 0 && link.0 == d.root {
                    d.start = d.start.wrapping_sub(1) & mask;
                    d.depth = (d.depth + 1).min(WINDOW);
                } else if d.root == 0 || d.depth == 0 || link.0 != d.links[d.start].0 {
                    d.depth = 1;
                }
                d.links[d.start] = link;
            }
            d.root = env;
        }
        let mut row;
        if depth > d.depth {
            row = d.ancestor(d.depth);
            for i in d.depth..depth {
                if row == 0 {
                    return no();
                }
                let link = self.h.envs[(row - 1) as usize];
                d.links[d.start.wrapping_add(i) & mask] = link;
                row = link.0;
            }
            d.depth = depth;
        } else {
            row = d.ancestor(depth);
        }
        for _ in depth as u32..skip {
            if row == 0 {
                return no();
            }
            row = self.h.envs[(row - 1) as usize].0;
        }
        Ok(row)
    }

    #[cfg(test)]
    pub(super) fn cached(&self, e: ExprId, env: u32, li: u32) -> Option<Id> {
        match self.h.source.dag_source(e.slot(), env, li) {
            MemoProbe::Hit(id) => Some(id),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(super) fn save(&mut self, e: ExprId, env: u32, li: u32, x: Id) -> R<()> {
        let MemoProbe::Miss(v) = self.h.source.dag_source(e.slot(), env, li) else {
            return no();
        };
        self.h
            .source
            .insert_probed(x, v, self.k.b, &mut self.reserved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_includes_the_next_growth_of_the_row_store() {
        let mut stored = Stored::default();
        let mut b = Budget::new();
        for i in 0..4097 {
            if i == stored.h.rows.limit {
                stored.h.rows.grow(&mut b, &mut stored.reserved).unwrap();
            }
            stored.h.rows.push(Row {
                node: Node::Small(i, 0),
                info: EMPTY,
            });
        }
        assert_eq!(stored.replacement(), 8192 * 32);
        stored.h.edges.resize(65537, 0);
        assert_eq!(stored.replacement(), 131072 * 4);
    }

    #[test]
    fn prefix_growth_preserves_the_retention_weight_and_copy_bound() {
        let mut graph = Stored::default();
        let mut capacity = 0;
        let mut copied = 0;
        while capacity < FIRST {
            let next = prefix_capacity(capacity);
            assert!(capacity < next && next <= FIRST);
            if capacity == HALF {
                assert_eq!(next, PARTIAL.min(FIRST));
            }
            copied += capacity;
            assert!(copied < 2 * next);
            graph.h.rows.limit = next as Id;
            let actual = (next * bytes::<Row>()) as u64;
            let weight = (logical(capacity + 1) * bytes::<Row>()) as u64;
            assert_eq!(actual + graph.row_padding(), weight);
            capacity = next;
        }
        assert_eq!(graph.row_padding(), 0);
    }

    #[test]
    fn only_ineligible_graphs_spill_and_their_prefix_does_not_move() {
        let prefix = FIRST as u64 * bytes::<Row>() as u64;
        assert!(2 * prefix < retention::QUOTA);
        assert!(4 * prefix >= retention::QUOTA);

        // Exercise the spill boundary with a four-row prefix.
        let mut stored = Stored::default();
        let mut b = Budget::new();
        let rows = &mut stored.h.rows;
        let row = |i| Row {
            node: Node::Small(i, 0),
            info: EMPTY,
        };
        rows.grow(&mut b, &mut stored.reserved).unwrap();
        for i in 0..4 {
            rows.push(row(i));
        }
        let grant = (SPAN * bytes::<Row>() + 4 * bytes::<Vec<Row>>()) as u64;
        let spare = crate::resource::profile::MANAGED_LIVE_BYTES - stored.reserved - grant + 1;
        b.reserve(spare).unwrap();
        assert!(matches!(
            rows.add_chunk(&mut b, &mut stored.reserved),
            Err(KErr::Resource(ResourceError::Storage))
        ));
        assert_eq!(rows.len, 4);
        assert!(rows.spill.is_empty());
        // Like other failed attempts, the owner holds any partial charge
        // until cleanup. Retry on a fresh graph with the full grant.
        let mut stored = Stored::default();
        let mut b = Budget::new();
        let rows = &mut stored.h.rows;
        rows.grow(&mut b, &mut stored.reserved).unwrap();
        for i in 0..4 {
            rows.push(row(i));
        }
        let first = rows.first.as_ptr();
        let before = stored.reserved;
        rows.add_chunk(&mut b, &mut stored.reserved).unwrap();
        assert_eq!(stored.reserved - before, grant);
        for i in 0..SPAN as Id {
            rows.push(row(i + 4));
        }
        rows[4].info.remember(0);
        rows.add_chunk(&mut b, &mut stored.reserved).unwrap();
        rows.push(row(4 + SPAN as Id));
        assert_eq!(rows.first.as_ptr(), first);
        assert_eq!(rows[4].info.known(), 0);
        for i in [0, 3, 4, SPAN + 3, SPAN + 4] {
            assert!(rows[i].node == Node::Small(i as u32, 0));
        }
        assert_eq!(stored.replacement(), retention::QUOTA);
    }

    #[test]
    fn short_and_wide_calls_share_every_split_and_charge_before_publication() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let f = d.fresh(t).unwrap();
            let x = d.fresh(t).unwrap();
            let y = d.fresh(t).unwrap();
            // Occupy y's successor before probing the directory.
            let z = d.fresh(t).unwrap();
            for n in 1..=MAX_ARITY + 1 {
                let mut edges = [x; MAX_ARITY + 1];
                edges[n / 2] = y;
                let edges = &edges[..n];
                let call = d.apps(f, edges).unwrap();
                let span = d.parts(call).1;
                assert_eq!(d.slice(span), edges);
                for split in 0..=n {
                    let prefix = d.apps(f, &edges[..split]).unwrap();
                    let suffix = &edges[split..];
                    assert_eq!(d.apps(prefix, suffix).unwrap(), call);
                    assert_eq!(d.apps_from(prefix, span.after(split as u32)).unwrap(), call);
                }
            }
            let entry = d.h.rows.len;
            let edges = d.h.edges.len();
            let bounds = d.k.limit;
            d.k.limit_total(d.k.steps + 3);
            let denied = d.apps(f, &[z, y, x]);
            d.k.restore_limit(bounds);
            assert!(matches!(denied, Err(KErr::Abort)));
            assert_eq!(entry, d.h.rows.len);
            assert_eq!(edges, d.h.edges.len());
            assert_eq!(d.apps(f, &[z, y, x]).unwrap(), entry);
        });
    }

    #[test]
    fn application_identity_uses_all_edges_even_on_a_hash_collision() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            assert_eq!(t, 0);
            let f = d.fresh(t).unwrap();
            let x = d.fresh(t).unwrap();
            let y = d.fresh(t).unwrap();
            let fx = d.apps(f, &[x]).unwrap();
            let fxy = d.apps(fx, &[y]).unwrap();
            let pair = d.parts(fxy).1;
            assert_eq!(d.slice(d.parts(fx).1), &[x]);
            assert_eq!(d.slice(pair), &[x, y]);
            assert_eq!(d.apps(f, &[x, y]).unwrap(), fxy);
            assert_eq!(d.apps(fxy, &[]).unwrap(), fxy);
            assert_eq!(
                d.apps_from(
                    fx,
                    Args {
                        start: pair.start + 1,
                        len: 1
                    }
                )
                .unwrap(),
                fxy
            );

            // Plant a second directory entry for the wrong permutation under
            // the exact fingerprint sought by the next lookup.
            let hash = CallKey::collect(f, &[], &[y, x]).fingerprint(2);
            let Probe::Vacant(at) = d.h.index.probe(y, hash, |_| false) else {
                unreachable!()
            };
            d.h.index
                .insert(y, at, hash, fxy + 1, d.k.b, &mut d.reserved)
                .unwrap();
            // Allow the base scan, but not a failed comparison under
            // the same hash. No payload may escape the interrupted call.
            let start = d.k.steps;
            let before = (d.h.rows.len, d.h.edges.len());
            let bounds = d.k.limit;
            d.k.limit_total(start + 3);
            let denied = d.apps(f, &[y, x]);
            d.k.restore_limit(bounds);
            assert!(matches!(denied, Err(KErr::Abort)));
            assert_eq!(d.k.steps - start, 5);
            assert_eq!((d.h.rows.len, d.h.edges.len()), before);
            let fyx = d.apps(f, &[y, x]).unwrap();
            assert_ne!(fyx, fxy);
            d.info_mut(fxy).remember(t);
            assert_eq!(d.info(fxy).ty(), NONE);
            assert_eq!(d.info(fyx).known(), NONE);

            let g = d.fresh(t).unwrap();
            let gxy = d.apps_from(g, pair).unwrap();
            assert!(d.parts(gxy).1 == pair);
            let wide = d.apps_from(fyx, pair).unwrap();
            for _ in 0..100 {
                let h = d.fresh(t).unwrap();
                d.apps(h, &[x, h, y]).unwrap();
            }
            assert_eq!(d.slice(d.parts(wide).1), &[y, x, x, y]);
            assert_eq!(d.apps(f, &[y, x]).unwrap(), fyx);
            assert_eq!(d.apps(g, &[x, y]).unwrap(), gxy);
            assert_eq!(d.slice(pair), &[x, y]);
        });
    }

    #[test]
    fn an_adjacent_owner_survives_reassociation_and_growing_the_directory() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let f = d.fresh(t).unwrap();
            let x = d.fresh(t).unwrap();
            let fx = d.apps(f, &[x]).unwrap();
            assert_eq!(fx, x + 1);
            let y = d.fresh(t).unwrap();
            // The largest child occurs in the middle. Only one call
            // can own its successor. Another permutation must be indexed.
            let a = d.apps(fx, &[y, x]).unwrap();
            assert_eq!(a, y + 1);
            let b = d.apps(f, &[x, x, y]).unwrap();
            let c = d.apps(f, &[x, y, y]).unwrap();
            assert_ne!(a, b);
            assert_ne!(a, c);
            assert_ne!(b, c);
            let args = d.parts(a).1;
            let g = d.fresh(t).unwrap();
            let ga = d.apps_from(g, args).unwrap();
            assert_eq!(ga, g + 1);
            let before = d.h.index.replacement_bytes();
            for i in 1..=512 {
                let val = d.mk(Node::Small(i, 0)).unwrap();
                d.apps(f, &[val, x]).unwrap();
            }
            assert!(d.h.index.replacement_bytes() > before);
            assert_eq!(d.apps(f, &[x, y, x]).unwrap(), a);
            assert_eq!(d.apps_from(fx, args.after(1)).unwrap(), a);
            assert_eq!(d.apps_from(f, args).unwrap(), a);
            assert_eq!(d.apps(fx, &[x, y]).unwrap(), b);
            assert_eq!(d.apps(fx, &[y, y]).unwrap(), c);
            assert_eq!(d.apps(g, &[x, y, x]).unwrap(), ga);
        });
    }

    #[test]
    fn failed_edge_charge_cannot_spend_allocator_slack() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let f = d.fresh(t).unwrap();
            let x = d.fresh(t).unwrap();
            d.apps(f, &[x; 4]).unwrap();
            // Mimic an allocator returning more than the logical request.
            d.h.edges.try_reserve_exact(8).unwrap();
            let y = d.fresh(t).unwrap();
            let before = (d.h.rows.len, d.reserved);
            let remaining =
                crate::resource::profile::MANAGED_LIVE_BYTES - d.k.b.snapshot().live_capacity_bytes;
            d.k.b.reserve(remaining).unwrap();
            assert!(matches!(
                d.apps(f, &[y]),
                Err(KErr::Resource(ResourceError::Storage))
            ));
            assert_eq!((d.h.rows.len, d.reserved), before);
            assert_eq!(d.h.edges.as_slice(), &[x; 4]);
            assert_eq!(d.edge_limit, 4);
            d.k.b.release(remaining).unwrap();
            let call = d.apps(f, &[y]).unwrap();
            assert_eq!(d.edge_limit, 8);
            assert_eq!(d.slice(d.parts(call).1), &[y]);
        });
    }

    #[test]
    fn edge_limit_tracks_logical_room_when_the_allocator_has_spare_capacity() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let f = d.fresh(t).unwrap();
            assert_eq!(d.edge_limit, 0);
            let x = d.fresh(t).unwrap();
            d.apps(f, &[x]).unwrap();
            d.h.edges.try_reserve_exact(1024).unwrap();
            for width in [1, 3, 2, 15, 9, 32, 8, 1, 32, 128] {
                let x = d.fresh(t).unwrap();
                let edges = vec![x; width];
                let call = d.apps(f, &edges).unwrap();
                assert_eq!(d.edge_limit as usize, logical(d.h.edges.len()));
                assert_eq!(d.slice(d.parts(call).1), edges.as_slice());
            }
        });
    }

    #[test]
    fn exhausted_span_charge_cannot_publish_a_partial_call() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let f = d.fresh(t).unwrap();
            let saved = d.k.limit;
            let reserved = d.reserved;
            let owner = d.k.reserved;
            d.k.limit_total(d.k.steps);
            assert!(matches!(d.apps(f, &[t, f]), Err(KErr::Abort)));
            d.k.restore_limit(saved);
            assert!(d.h.edges.is_empty());
            assert_eq!(d.reserved, reserved);
            let app = d.apps(f, &[t, f]).unwrap();
            assert_eq!(d.slice(d.parts(app).1), &[t, f]);
            assert!(d.reserved > reserved);
            assert_eq!(d.k.reserved, owner);
        });
    }

    #[test]
    fn direct_extensions_survive_sibling_insertions_and_growth() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let x = d.fresh(t).unwrap();
            let y = d.fresh(t).unwrap();
            let before = d.h.index.replacement_bytes();
            let mut env = 0;
            for _ in 0..256 {
                let parent = env;
                env = d.push(parent, t).unwrap();
                assert_eq!(env, parent + 1);
            }
            assert_eq!(d.h.index.replacement_bytes(), before);
            let end = env;
            for parent in 0..end {
                let left = d.push(parent, x).unwrap();
                let right = d.push(parent, y).unwrap();
                assert_ne!(left, right);
                assert_eq!(d.outer(left), parent);
                assert_eq!(d.slot(right, 0).unwrap(), y);
            }
            assert!(d.h.index.replacement_bytes() > before);
            for parent in 0..end {
                assert_eq!(d.push(parent, t).unwrap(), parent + 1);
                assert_eq!(d.push(parent, x).unwrap(), end + 2 * parent + 1);
                assert_eq!(d.push(parent, y).unwrap(), end + 2 * parent + 2);
            }
            let next = d.push(end, t).unwrap();
            assert_ne!(next, end + 1);
            assert_eq!(d.push(end, t).unwrap(), next);
        });
    }

    #[test]
    fn the_empty_environment_cannot_supply_a_binding() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let env = d.push(0, t).unwrap();
            assert_eq!(d.slot(env, 0).unwrap(), t);
            assert!(matches!(d.slot(env, 1), Err(KErr::Unsupported)));
            assert!(matches!(d.slot(env, 2), Err(KErr::Unsupported)));
            assert!(matches!(d.slot(0, 0), Err(KErr::Unsupported)));
        });
    }

    #[test]
    fn sparse_captures_reuse_only_reachable_bindings_and_charge_the_full_span() {
        with_empty(|d| {
            let ty = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let x = d.fresh(ty).unwrap();
            let y = d.fresh(ty).unwrap();
            for width in [7u32, 8, 31, 63] {
                let mask = 1u64 << (width - 1) | 1;
                let scope = |env| Scope {
                    body: ExprId::from_stored_original(width),
                    env,
                    li: 0,
                };
                let mut parent = d.push(0, ty).unwrap();
                for _ in 2..width {
                    parent = d.push(parent, x).unwrap();
                }
                let first = d.push(parent, x).unwrap();
                let sibling = d.push(parent, y).unwrap();
                let saved = d
                    .captured_slots::<false>(false, ty, scope(first), mask, Args::default())
                    .unwrap();
                // A full display may return the oldest binding, even if
                // its value is zero. A sibling changes just the newest.
                assert_eq!(d.slot(first, width - 1).unwrap(), ty);
                let before = d.k.steps;
                assert_eq!(
                    d.captured_slots::<false>(false, ty, scope(first), mask, Args::default())
                        .unwrap(),
                    saved
                );
                assert_eq!(d.k.steps - before, u64::from(width));
                assert_ne!(
                    d.captured_slots::<false>(false, ty, scope(sibling), mask, Args::default())
                        .unwrap(),
                    saved
                );
                // The cached empty ancestor of a shorter chain is not
                // an environment that can supply the oldest binding.
                assert_eq!(d.displayed(parent, width - 1).unwrap(), 0);
                let before = d.k.steps;
                assert!(matches!(
                    d.captured_slots::<false>(false, ty, scope(parent), mask, Args::default()),
                    Err(KErr::Unsupported)
                ));
                assert_eq!(d.k.steps - before, u64::from(width));
            }
        });
    }

    #[test]
    fn compiled_frame_preserves_order_and_an_empty_outer_scope() {
        with_empty(|d| {
            let z = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let x = d.fresh(z).unwrap();
            let y = d.fresh(z).unwrap();
            let mut values = [z; 31];
            for width in 1..=31 {
                values[width - 1] = if width % 2 == 0 { x } else { y };
                let id = d.capture_frame(&values[..width]).unwrap();
                let mut at = id;
                for (i, &expected) in values[..width].iter().enumerate() {
                    assert_eq!(d.slot(id, i as u32).unwrap(), expected);
                    at = d.outer(at);
                }
                assert_eq!(at, 0);
                assert!(matches!(d.slot(id, width as u32), Err(KErr::Unsupported)));
                let more = d.push(id, z).unwrap();
                assert_eq!(d.outer(more), id);
                assert_eq!(d.push(id, z).unwrap(), more);
            }
        });
    }
    #[test]
    fn binder_probe_compares_the_same_slots_across_both_representations() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let f = d.fresh(t).unwrap();
            let x = d.fresh(t).unwrap();
            let y = d.fresh(t).unwrap();
            // Deliberately exercise a zero-valued captured slot.
            let mut slots = [t, x, t, x, t, x, t];
            for mask in 0u32..128 {
                let scope = |env| Scope {
                    body: ExprId::from_stored_original(1 + mask),
                    env,
                    li: 0,
                };
                let mut a = 0;
                for &slot in &slots {
                    a = d.push(a, slot).unwrap();
                }
                let first = d.captured_binder(false, t, scope(a), mask, None).unwrap();
                for i in 0..slots.len() {
                    let original = slots[i];
                    slots[i] = y;
                    let mut b = 0;
                    for &slot in &slots {
                        b = d.push(b, slot).unwrap();
                    }
                    let call = d.apps(f, &slots).unwrap();
                    let checked = Some(d.parts(call).1);
                    let compiled = d
                        .captured_binder(false, t, scope(0), mask, checked)
                        .unwrap();
                    let raw = d.captured_binder(false, t, scope(b), mask, None).unwrap();
                    assert_eq!(compiled, raw);
                    assert_eq!(raw == first, mask & (1 << (slots.len() - 1 - i)) == 0);
                    slots[i] = original;
                }
                if mask != 0 {
                    let width = mask.ilog2();
                    let mut short = 0;
                    for _ in 0..width {
                        short = d.push(short, x).unwrap();
                    }
                    assert!(matches!(
                        d.captured_binder(false, t, scope(short), mask, None),
                        Err(KErr::Unsupported)
                    ));
                }
            }
        });
    }

    #[test]
    fn compiled_captures_count_from_the_end_of_the_checked_prefix() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let f = d.fresh(t).unwrap();
            let x = d.fresh(t).unwrap();
            let y = d.fresh(t).unwrap();
            let z = d.fresh(t).unwrap();
            // Require the newest and the furthest representable capture.
            // A leading argument and the middle slots are irrelevant.
            let mask = (1 << 30) | 1;
            let scope = |env| Scope {
                body: ExprId::from_stored_original(1),
                env,
                li: 0,
            };
            let mut inputs = [z; 32];
            inputs[1] = x;
            inputs[31] = y;
            let call = d.apps(f, &inputs).unwrap();
            let args = d.parts(call).1;
            let compiled = d
                .captured_binder(false, t, scope(0), mask, Some(args))
                .unwrap();
            let mut env = d.push(0, x).unwrap();
            for _ in 0..29 {
                env = d.push(env, t).unwrap();
            }
            let env = d.push(env, y).unwrap();
            assert_eq!(
                d.captured_binder(false, t, scope(env), mask, None).unwrap(),
                compiled
            );
            inputs[1] = z;
            let call = d.apps(f, &inputs).unwrap();
            let changed = d.parts(call).1;
            assert_ne!(
                d.captured_binder(false, t, scope(0), mask, Some(changed))
                    .unwrap(),
                compiled
            );
        });
    }

    #[test]
    fn sparse_binders_compare_only_captured_values_even_across_hash_collisions() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let x = d.fresh(t).unwrap();
            let y = d.fresh(t).unwrap();
            let z = d.fresh(t).unwrap();
            let body = ExprId::from_stored_original(1);
            // Treat the body as reading outer slots zero and two. The
            // middle slot and extra outer frames must not affect identity.
            let scope = |env| Scope { body, env, li: 0 };
            let parent = d.push(0, y).unwrap();
            let unused = d.push(parent, z).unwrap();
            let env = d.push(unused, x).unwrap();
            let more = d.push(parent, y).unwrap();
            let hole = d.push(more, t).unwrap();
            let same = d.push(hole, x).unwrap();
            let short = d.push(0, x).unwrap();
            let before = d.h.envs.len();
            let a = d.captured_binder(true, t, scope(env), 5, None).unwrap();
            assert_eq!(d.captured_binder(true, t, scope(same), 5, None).unwrap(), a);
            assert_eq!(d.h.envs.len(), before);
            assert!(matches!(
                d.captured_binder(true, t, scope(short), 5, None),
                Err(KErr::Unsupported)
            ));
            assert_ne!(d.captured_binder(false, t, scope(env), 5, None).unwrap(), a);
            let original = Scope {
                li: NONE,
                ..scope(env)
            };
            assert_ne!(d.captured_binder(true, t, original, 5, None).unwrap(), a);
            // Even when two groups of inputs have the same fingerprint,
            // their final captured value must match before sharing.
            let f = d.fresh(t).unwrap();
            let full = d.apps(f, &[z, t, x]).unwrap();
            let args = d.parts(full).1;
            let fold = x.rotate_left(7).wrapping_mul(0x9e37_79b1) ^ z;
            let hash = fingerprint([3, t, body.slot(), fold, 0]);
            let Probe::Vacant(at) = d.h.index.probe(t, hash, |_| false) else {
                unreachable!()
            };
            d.h.index
                .insert(t, at, hash, a + 1, d.k.b, &mut d.reserved)
                .unwrap();
            let wrong = d.captured_binder(true, t, scope(0), 5, Some(args)).unwrap();
            assert_ne!(wrong, a);
            let other = d.push(0, z).unwrap();
            let gap = d.push(other, y).unwrap();
            let changed = d.push(gap, x).unwrap();
            assert_eq!(
                d.captured_binder(true, t, scope(changed), 5, None).unwrap(),
                wrong
            );
        });
    }

    #[test]
    fn source_and_closures_keep_exact_bindings_and_origin() {
        with_empty(|d| {
            let t = d.mk(Node::Sort(LevelId::ZERO)).unwrap();
            let a = d.fresh(t).unwrap();
            let b = d.fresh(t).unwrap();
            let outer = d.push(0, t).unwrap();
            let left = d.push(outer, a).unwrap();
            let right = d.push(outer, b).unwrap();
            assert_eq!(d.push(outer, a).unwrap(), left);
            assert_eq!(d.slot(left, 1).unwrap(), t);
            assert_eq!(d.slot(right, 0).unwrap(), b);
            assert!(matches!(d.slot(right, 2), Err(KErr::Unsupported)));
            assert!(matches!(d.slot(0, 0), Err(KErr::Unsupported)));

            // Opaque source key. This test never evaluates the body.
            let body = ExprId::from_stored_original(1);
            let s = Scope {
                body,
                env: left,
                li: NONE,
            };
            let lam = d.mk(Node::Lam(t, s)).unwrap();
            assert_ne!(lam, d.mk(Node::Lam(t, Scope { env: right, ..s })).unwrap());
            assert_ne!(lam, d.mk(Node::Lam(t, Scope { li: 0, ..s })).unwrap());
            assert_ne!(lam, d.mk(Node::Pi(t, s)).unwrap());
            d.save(body, left, NONE, a).unwrap();
            d.save(body, right, NONE, b).unwrap();
            assert_eq!(d.cached(body, left, 0), None);
            assert_eq!(d.cached(body, left, NONE), Some(a));
            assert_eq!(d.cached(body, right, NONE), Some(b));
        });
    }
}
