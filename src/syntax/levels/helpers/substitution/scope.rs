//! Universe-scope boundary, separate from U and proof judgments.
use super::*;
use crate::syntax::expressions::{ExprId, ExprKind, Expressions};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ScopeError {
    Resource(ResourceError),
    DuplicateParameter(NameId),
    UnknownParameter(NameId),
    OpenExpression(ExprId),
}
impl From<ResourceError> for ScopeError {
    fn from(error: ResourceError) -> Self {
        Self::Resource(error)
    }
}

impl Levels<'_> {
    /// Check exact-name uniqueness and coverage of all supplied level roots.
    /// Names/levels belong to the same immutable run; no binder/local context is
    /// involved. Unused declared parameters are permitted. This does not check
    /// expression closedness, infer types, compare universes or publish a verdict.
    ///
    /// The parameter map and discovered-source set last only this call. A set
    /// entry means a node's obligations are scheduled, NOT that its scope passed.
    /// Every scheduled node must finish before success; failures return no scope
    /// fact. No result crosses parameter scopes, declarations, threads or stores.
    /// Duplicate/unknown findings must follow the caller's verdict policy (the
    /// positive-only first slice declines); exhaustion is never a scope negative.
    pub(crate) fn check_scope(
        &self,
        names: &impl LevelNames,
        parameters: &[NameId],
        roots: &[LevelId],
        b: &mut Budget,
    ) -> Result<(), ScopeError> {
        // A four-word array covers the same short signatures as the
        // kernel's direct parameter substitution. Bigger and composite
        // shapes still use the ordered graph traversal below.
        if parameters.len() <= 4
            && roots.len() <= 4
            && self.direct_scope(names, parameters, roots, b)?
        {
            cache_event!(DirectLevelScope, lookup(true));
            return Ok(());
        }
        cache_event!(DirectLevelScope, lookup(false));
        run_scope(self, names, parameters, b, |scope| {
            for &root in roots {
                scope.root(root)?;
            }
            Ok(())
        })
    }

    // No semantic equality or source ownership is inferred. The same
    // immutable levels carry an exact has_param flag. A parameter root
    // is discharged by canonical structured name equality only. Check
    // declaration uniqueness even when the level list is empty and scan
    // in the caller's order, preserving the first scope error.
    fn direct_scope(
        &self,
        names: &impl LevelNames,
        parameters: &[NameId],
        roots: &[LevelId],
        b: &mut Budget,
    ) -> Result<bool, ScopeError> {
        let n = parameters.len() as u64;
        b.charge_work(4 + n + n * n.saturating_sub(1) / 2)?;
        let mut seen = [0; 4];
        for (i, &formal) in parameters.iter().enumerate() {
            let key = names.summary(formal, b)?.canonical;
            if seen[..i].contains(&key) {
                return Err(ScopeError::DuplicateParameter(formal));
            }
            seen[i] = key;
        }
        for &root in roots {
            b.charge_work(1)?;
            let level = self.get(root, b)?;
            if !level.has_param() {
                continue;
            }
            let LevelKind::Param(name) = level.kind() else {
                return Ok(false);
            };
            b.charge_work(1 + n)?;
            b.observe(crate::resource::Event::MachineSteps, 1);
            let key = names.summary(name, b)?.canonical;
            if !seen[..parameters.len()].contains(&key) {
                return Err(ScopeError::UnknownParameter(name));
            }
        }
        Ok(true)
    }
}

// Internal callbacks must propagate every failed root immediately. Scope is
// never exposed to semantic callers and is destroyed before returning a result.
struct Scope<'a, N> {
    levels: &'a Levels<'a>,
    names: &'a N,
    b: &'a mut Budget,
    declared: Map,
    discovered: Map,
    pending: Vec<LevelId>,
}
fn run_scope<N: LevelNames>(
    levels: &Levels,
    names: &N,
    parameters: &[NameId],
    b: &mut Budget,
    body: impl FnOnce(&mut Scope<'_, N>) -> Result<(), ScopeError>,
) -> Result<(), ScopeError> {
    b.charge_work(4)?;
    let mut scope = Scope {
        levels,
        names,
        b,
        declared: Map::default(),
        discovered: Map::default(),
        pending: Vec::new(),
    };
    let result = (|| {
        for &name in parameters {
            scope.b.charge_work(1)?;
            let canonical = names.summary(name, scope.b)?.canonical;
            if scope.declared.get(canonical, scope.b)?.is_some() {
                return Err(ScopeError::DuplicateParameter(name));
            }
            scope.declared.insert(canonical, 0, scope.b)?;
        }
        body(&mut scope)
    })();
    let frames = scope.b.release_frames(scope.pending.len());
    let worklist = release_vec(scope.pending, scope.b);
    let params = release_vec(scope.declared.entries, scope.b);
    let seen = release_vec(scope.discovered.entries, scope.b);
    frames?;
    worklist?;
    params?;
    seen?;
    result
}
impl<N: LevelNames> Scope<'_, N> {
    fn root(&mut self, root: LevelId) -> Result<(), ScopeError> {
        schedule(
            self.levels,
            root,
            &mut self.discovered,
            &mut self.pending,
            self.b,
        )?;
        while let Some(id) = self.pending.pop() {
            self.b.release_frames(1)?;
            self.b.charge_work(1)?;
            self.b.observe(crate::resource::Event::MachineSteps, 1);
            match self.levels.get(id, self.b)?.kind() {
                LevelKind::Param(name) => {
                    if self
                        .declared
                        .get(self.names.summary(name, self.b)?.canonical, self.b)?
                        .is_none()
                    {
                        return Err(ScopeError::UnknownParameter(name));
                    }
                }
                LevelKind::Succ(child) => schedule(
                    self.levels,
                    child,
                    &mut self.discovered,
                    &mut self.pending,
                    self.b,
                )?,
                LevelKind::Max(a, c) | LevelKind::IMax(a, c) => {
                    schedule(
                        self.levels,
                        a,
                        &mut self.discovered,
                        &mut self.pending,
                        self.b,
                    )?;
                    schedule(
                        self.levels,
                        c,
                        &mut self.discovered,
                        &mut self.pending,
                        self.b,
                    )?;
                }
                LevelKind::Zero => {}
            }
        }
        Ok(())
    }
}

// A 16-bit support column keeps each expression small. Ordinary sets
// fit directly. The high half of the codes names immutable wide masks.
// A collision never replaces a mask another row may still refer to.
// Unknown support forces the ordered scope check as before.
const WIDE: u16 = 1 << 15;
const UNKNOWN: u16 = u16::MAX;
crate::resource::charged::charged! { u128 => 16 }

#[derive(Default)]
struct Supports(Vec<u128>);
impl Supports {
    #[inline]
    fn expand(&self, code: u16) -> u128 {
        if code < WIDE {
            return u128::from(code);
        }
        self.0
            .get((code - WIDE) as usize)
            .copied()
            .filter(|&bits| bits != 0)
            .unwrap_or(u128::MAX)
    }
    fn encode_wide(&mut self, bits: u128) -> u16 {
        // Only 127 names are tracked. Bit 127 always forces a walk.
        if bits >> 127 != 0 {
            return UNKNOWN;
        }
        let high = (bits >> 64) as u64;
        let folded = bits as u64 ^ (high ^ (high >> 32)).wrapping_mul(0xd6e8_feb8_6659_fd93);
        let index = ((folded ^ (folded >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 49) as u16;
        // Resolve a collision inside one group of four adjacent masks.
        // An earlier expression can still refer to any occupied slot.
        if self.place(index, bits) {
            return WIDE | index;
        }
        self.alternate(index, bits)
    }

    #[inline]
    fn place(&mut self, index: u16, bits: u128) -> bool {
        // There is no slot for UNKNOWN, including in the last group.
        let Some(entry) = self.0.get_mut(usize::from(index)) else {
            return false;
        };
        if *entry != 0 && *entry != bits {
            return false;
        }
        *entry = bits;
        true
    }

    #[inline(never)]
    fn alternate(&mut self, index: u16, bits: u128) -> u16 {
        for delta in 1..4 {
            let slot = index ^ delta;
            if self.place(slot, bits) {
                return WIDE | slot;
            }
        }
        UNKNOWN
    }

    #[inline]
    fn join(&mut self, a: u16, c: u16) -> u16 {
        let mask = a | c;
        if mask < WIDE || a == c || a == 0 || c == 0 {
            return mask;
        }
        self.encode_wide(self.expand(a) | self.expand(c))
    }
}

#[derive(Default)]
pub(crate) struct OriginalScopeSummary {
    parameters: [[u32; 32]; 4],
    used: usize,
    levels: Vec<u16>,
    expressions: Vec<u16>,
    supports: Supports,
}
impl OriginalScopeSummary {
    pub(crate) fn retire(self, budget: &mut Budget) -> Result<(), ResourceError> {
        let bytes = (self.levels.capacity() as u64 + self.expressions.capacity() as u64) * 2
            + self.supports.0.capacity() as u64 * 16;
        drop(self);
        budget.release(bytes)
    }
    fn known(&self, canonical: u32) -> u128 {
        self.parameters.as_flattened()[..self.used]
            .iter()
            .position(|&id| id == canonical)
            .map_or(0, |i| 1 << i)
    }
    fn record(&mut self, canonical: u32, b: &mut Budget) -> Result<u16, ResourceError> {
        let mut bit = self.known(canonical);
        if bit == 0 {
            if self.used == 127 {
                return Ok(UNKNOWN);
            }
            bit = 1 << self.used;
            self.parameters.as_flattened_mut()[self.used] = canonical;
            self.used += 1;
        }
        if bit < u128::from(WIDE) {
            return Ok(bit as u16);
        }
        if self.supports.0.is_empty() {
            let count = usize::from(WIDE - 1);
            if !b.has_storage_headroom(count as u64 * 16) || !b.has_work_headroom(count as u64 + 1)
            {
                return Ok(UNKNOWN);
            }
            b.charge_work(count as u64)?;
            b.grow_vec(&mut self.supports.0, count)?;
            self.supports.0.resize(count, 0);
        }
        Ok(self.supports.encode_wide(bit))
    }
    fn level(
        &mut self,
        id: LevelId,
        levels: &Levels,
        names: &impl LevelNames,
        b: &mut Budget,
    ) -> Result<u16, ResourceError> {
        let end = id.slot() as usize + 1;
        if end > levels.len() {
            return Ok(UNKNOWN);
        }
        if end > self.levels.len() {
            b.charge_work((end - self.levels.len()) as u64)?;
            b.grow_vec(&mut self.levels, end)?;
            for slot in self.levels.len()..end {
                let id = levels.resolve_slot(slot as u32, b)?;
                let previous = |x: LevelId| {
                    self.levels
                        .get(x.slot() as usize)
                        .copied()
                        .unwrap_or(UNKNOWN)
                };
                let mask = match levels.get(id, b)?.kind() {
                    LevelKind::Zero => 0,
                    LevelKind::Succ(x) => previous(x),
                    LevelKind::Max(x, y) | LevelKind::IMax(x, y) => {
                        self.supports.join(previous(x), previous(y))
                    }
                    LevelKind::Param(n) => self.record(names.summary(n, b)?.canonical, b)?,
                };
                self.levels.push(mask);
            }
        }
        Ok(self.levels[end - 1])
    }
    // The same aggregate charge and capacity admission precede every
    // run. A side operand, a level lookup or a non-inline row ends the
    // prefix before the scalar checker has performed any work for it.
    #[inline(never)]
    fn propagate(&mut self, exprs: &Expressions, mut n: usize, b: &mut Budget) -> usize {
        use crate::resource::Event::TableLookups;
        use crate::syntax::expressions::UniverseOperands;
        let out = &mut self.expressions[..];
        while n < out.len() {
            out[n] = match exprs.universe_operands(n) {
                UniverseOperands::Empty => {
                    b.observe(TableLookups, 2);
                    0
                }
                UniverseOperands::Pair(a, bid) if (a as usize) < n && (bid as usize) < n => {
                    b.observe(TableLookups, 3);
                    let (x, y) = (out[a as usize], out[bid as usize]);
                    let bits = x | y;
                    if bits < WIDE {
                        bits
                    } else {
                        Self::join_overflow(&mut self.supports, x, y)
                    }
                }
                _ => break,
            };
            n += 1;
        }
        n
    }
    fn single(
        &mut self,
        i: usize,
        exprs: &Expressions,
        levels: &Levels,
        names: &impl LevelNames,
        b: &mut Budget,
    ) -> Result<u16, ResourceError> {
        let id = exprs.resolve_slot(i as u32, b)?;
        let row = exprs.get(id, b)?;
        let child = |id: ExprId| {
            self.expressions
                .get(id.slot() as usize)
                .copied()
                .unwrap_or(UNKNOWN)
        };
        let mask = if !row.has_param() {
            0
        } else if let Some((x, y)) = row.application_operands(b) {
            self.supports.join(child(x), child(y))
        } else {
            match row.kind(exprs, levels, b)? {
                ExprKind::Sort(l) => self.level(l, levels, names, b)?,
                ExprKind::Constant(_, ls) => {
                    let mut set = 0;
                    for &l in ls {
                        let s = self.level(l, levels, names, b)?;
                        set = self.supports.join(set, s);
                    }
                    set
                }
                ExprKind::Pi(_, x, y, _) | ExprKind::Lambda(_, x, y, _) | ExprKind::App(x, y) => {
                    self.supports.join(child(x), child(y))
                }
                ExprKind::Let(_, x, y, z, _) => {
                    let p = self.supports.join(child(x), child(y));
                    self.supports.join(p, child(z))
                }
                ExprKind::MData(_, x) | ExprKind::Projection(_, _, x) => child(x),
                _ => UNKNOWN,
            }
        };

        Ok(mask)
    }
    #[inline(never)]
    fn join_overflow(s: &mut Supports, a: u16, b: u16) -> u16 {
        s.join(a, b)
    }

    fn begin(
        &mut self,
        exprs: &Expressions,
        levels: &Levels,
        names: &impl LevelNames,
        params: &[NameId],
        roots: &[ExprId],
        b: &mut Budget,
    ) -> Result<u128, ResourceError> {
        if exprs.is_renumbered() || params.is_empty() {
            return Ok(0);
        }
        let end = roots
            .iter()
            .map(|r| r.slot() as usize + 1)
            .max()
            .unwrap_or(0);
        if end > exprs.len() {
            return Ok(0);
        }
        if end > self.expressions.len() {
            b.grow_vec(&mut self.expressions, end)?;
            b.charge_work((end - self.expressions.len()) as u64)?;
            let mut i = self.expressions.len();
            // Pre-admitted capacity is sufficient. UNKNOWN in the new suffix
            // matches the scalar lookup of any child outside the old prefix.
            self.expressions.resize(end, UNKNOWN);
            loop {
                i = self.propagate(exprs, i, b);
                if i == end {
                    break;
                }
                match self.single(i, exprs, levels, names, b) {
                    Ok(mask) => self.expressions[i] = mask,
                    Err(error) => {
                        self.expressions.truncate(i);
                        return Err(error);
                    }
                }
                i += 1;
            }
        }
        let mut allowed = 0;
        for &n in params {
            allowed |= self.known(names.summary(n, b)?.canonical);
        }
        Ok(allowed)
    }
    #[inline]
    fn covered(&self, allowed: u128, id: u32) -> bool {
        self.expressions
            .get(id as usize)
            .is_some_and(|&s| self.supports.expand(s) & !allowed == 0)
    }
}
impl Expressions {
    /// Declaration-root coverage and closedness only, not inference. Immutable
    /// construction-derived loose/free summaries justify the O(1) root checks:
    /// loose_range == 0 iff no bound index escapes the root's binders; has_free
    /// is false iff no free local occurs. nonDep never suppresses these summaries.
    /// Every name/level/expression originates in this run. No metadata node exists
    /// yet; future metadata constructors must preserve these summary invariants.
    /// A declaration can install nothing until its other semantic checks finish.
    pub(crate) fn check_original_coverage(
        &self,
        levels: &Levels,
        names: &impl LevelNames,
        parameters: &[NameId],
        roots: &[ExprId],
        b: &mut Budget,
        mut summary: Option<&mut OriginalScopeSummary>,
    ) -> Result<(), ScopeError> {
        let context = if let Some(h) = summary.as_deref_mut() {
            h.begin(self, levels, names, parameters, roots, b)?
        } else {
            0
        };
        // Each formal contributes one bit for its canonical name, or
        // zero when untracked. Equal cardinality therefore certifies
        // uniqueness, even for distinct wire ids with the same spelling.
        // Stop at the first uncovered root. A later open root must not
        // take precedence over an earlier unknown universe parameter.
        if context != 0
            && context.count_ones() as usize == parameters.len()
            && let Some(h) = summary.as_deref()
        {
            b.charge_work(1 + parameters.len() as u64)?;
            let mut rest = roots;
            while let Some((&root, more)) = rest.split_first() {
                b.charge_work(1)?;
                if !h.covered(context, root.slot()) {
                    break;
                }
                let node = self.get(root, b)?;
                if node.loose_range() != 0 || node.has_free() {
                    return Err(ScopeError::OpenExpression(root));
                }
                rest = more;
            }
            if rest.is_empty() {
                return Ok(());
            }
        }
        let mut discovered = Map::default();
        let result = run_scope(levels, names, parameters, b, |scope| {
            scope.b.charge_work(3)?; // entry and two allocation releases
            let mut pending = Vec::new();
            let result = (|| {
                for &root in roots {
                    scope.b.charge_work(1)?;
                    let node = self.get(root, scope.b)?;
                    if node.loose_range() != 0 || node.has_free() {
                        return Err(ScopeError::OpenExpression(root));
                    }
                    if context != 0
                        && summary
                            .as_deref()
                            .is_some_and(|h| h.covered(context, root.slot()))
                    {
                        continue;
                    }
                    schedule_expression(self, root, &mut discovered, &mut pending, scope.b)?;
                    while let Some(id) = pending.pop() {
                        scope.b.release_frames(1)?;
                        scope.b.charge_work(1)?;
                        scope.b.observe(crate::resource::Event::MachineSteps, 1);
                        if context != 0
                            && summary
                                .as_deref()
                                .is_some_and(|h| h.covered(context, id.slot()))
                        {
                            continue;
                        }
                        match self.get(id, scope.b)?.kind(self, levels, scope.b)? {
                            ExprKind::Sort(level) => scope.root(level)?,
                            ExprKind::Constant(_, args) => {
                                // Stream borrowed arguments; never copy a declaration's
                                // level lists into a second temporary root vector.
                                for &arg in args {
                                    scope.root(arg)?;
                                }
                            }
                            ExprKind::App(a, c)
                            | ExprKind::Lambda(_, a, c, _)
                            | ExprKind::Pi(_, a, c, _) => {
                                schedule_expression(
                                    self,
                                    a,
                                    &mut discovered,
                                    &mut pending,
                                    scope.b,
                                )?;
                                schedule_expression(
                                    self,
                                    c,
                                    &mut discovered,
                                    &mut pending,
                                    scope.b,
                                )?;
                            }
                            ExprKind::Let(_, ty, value, body, _) => {
                                for child in [ty, value, body] {
                                    schedule_expression(
                                        self,
                                        child,
                                        &mut discovered,
                                        &mut pending,
                                        scope.b,
                                    )?;
                                }
                            }
                            ExprKind::Projection(_, _, target) => schedule_expression(
                                self,
                                target,
                                &mut discovered,
                                &mut pending,
                                scope.b,
                            )?,
                            ExprKind::MData(_, wrapped) => schedule_expression(
                                self,
                                wrapped,
                                &mut discovered,
                                &mut pending,
                                scope.b,
                            )?,
                            ExprKind::Bound(_)
                            | ExprKind::Free(_)
                            | ExprKind::Natural(_)
                            | ExprKind::ByteArray(_)
                            | ExprKind::String(_) => {}
                        }
                    }
                }
                Ok(())
            })();
            let frames = scope.b.release_frames(pending.len());
            let worklist = release_vec(pending, scope.b);
            frames?;
            worklist?;
            result
        });
        release_vec(discovered.entries, b)?;
        result
    }
}
impl Map {
    /// One exact set bit per scheduled handle, grouped in the same word
    /// as its 31 neighbours. A word is keyed by its full block index.
    fn discover(&mut self, id: u32, budget: &mut Budget) -> Result<bool, ResourceError> {
        let a = id >> 5;
        let bit = 1u32 << (id & 31);
        if !self.entries.is_empty() {
            let key = Entry {
                a,
                hash: Self::hash(a),
                value: bit,
            };
            let index = Self::position(&self.entries, key, budget)?;
            let can_insert = self.used < self.entries.len() / 4 * 3;
            let word = &mut self.entries[index];
            if word.hash != 0 {
                let fresh = word.value & bit == 0;
                word.value |= bit;
                return Ok(fresh);
            }
            if can_insert {
                *word = key;
                self.used += 1;
                return Ok(true);
            }
        }
        self.insert(a, bit, budget)?;
        Ok(true)
    }
}

#[inline(always)]
fn schedule_expression(
    e: &Expressions,
    id: ExprId,
    discovered: &mut Map,
    pending: &mut Vec<ExprId>,
    b: &mut Budget,
) -> Result<(), ResourceError> {
    b.charge_work(1)?;
    // Discovery has the same scheduled-only meaning as the level set. Coverage
    // depends only on parameters, not binder depth; closedness is checked at each
    // root even if that expression was discovered earlier under a binder.
    if !e.get(id, b)?.has_param() || !discovered.discover(id.slot(), b)? {
        return Ok(());
    }
    b.reserve_frames(1)?;
    if let Err(error) = b.grow_vec(pending, pending.len() + 1) {
        b.release_frames(1)?;
        return Err(error);
    }
    pending.push(id);
    Ok(())
}

fn schedule(
    levels: &Levels,
    id: LevelId,
    discovered: &mut Map,
    pending: &mut Vec<LevelId>,
    b: &mut Budget,
) -> Result<(), ResourceError> {
    b.charge_work(1)?;
    if !levels.get(id, b)?.has_param() || !discovered.discover(id.slot(), b)? {
        return Ok(());
    }
    // A failed insertion/reservation aborts the entire call; it cannot be reused
    // as a completed query. Flat handles avoid occurrence-tree expansion.
    b.reserve_frames(1)?;
    if let Err(error) = b.grow_vec(pending, pending.len() + 1) {
        b.release_frames(1)?;
        return Err(error);
    }
    pending.push(id);
    Ok(())
}

#[test]
fn covered_formals_certify_only_distinct_canonical_names() {
    use crate::syntax::expressions::ExprKind::*;
    use crate::syntax::names::{Component, Names};
    let mut b = Budget::new();
    let mut ns = Names::new(&mut b).unwrap();
    let [u, alias, v, w] = ["u", "u", "v", "w"].map(|s| {
        ns.append(NameId::ANONYMOUS, Component::String(s), &mut b)
            .unwrap()
    });
    let mut ls = Levels::new(&mut b).unwrap();
    let [lu, lv] = [u, v].map(|n| ls.append(LevelKind::Param(n), &ns, &mut b).unwrap());
    let mut xs = Expressions::default();
    let [su, sv, open] =
        [Sort(lu), Sort(lv), Bound(0)].map(|k| xs.append(k, &ls, &ns, &mut b).unwrap());
    let mut h = OriginalScopeSummary::default();
    h.begin(&xs, &ls, &ns, &[u, v], &[open], &mut b).unwrap();
    let mut check = |params: &[NameId], roots: &[ExprId], b: &mut Budget| {
        xs.check_original_coverage(&ls, &ns, params, roots, b, Some(&mut h))
    };

    assert_eq!(
        check(&[u, alias], &[open], &mut b),
        Err(ScopeError::DuplicateParameter(alias))
    );
    assert_eq!(
        check(&[u, w, w], &[su], &mut b),
        Err(ScopeError::DuplicateParameter(w))
    );
    assert_eq!(check(&[u, w], &[su], &mut b), Ok(()));
    assert_eq!(
        check(&[u], &[su, sv, open], &mut b),
        Err(ScopeError::UnknownParameter(v))
    );
    assert_eq!(
        check(&[u], &[su, open, sv], &mut b),
        Err(ScopeError::OpenExpression(open))
    );
    assert_eq!(
        check(&[], &[sv], &mut b),
        Err(ScopeError::UnknownParameter(v))
    );
    assert_eq!(
        check(&[], &[open], &mut b),
        Err(ScopeError::OpenExpression(open))
    );
    // Two distinct known parameters and two covered roots fit in
    // one entry charge plus one unit per parameter and per root.
    b.charge_work(b.remaining_work() - 5).unwrap();
    check(&[alias, v], &[su, sv], &mut b).unwrap();
    assert_eq!(b.remaining_work(), 0);
    assert_eq!(
        check(&[u], &[su], &mut b),
        Err(ScopeError::Resource(ResourceError::Work))
    );
    h.retire(&mut b).unwrap();
}

#[test]
fn direct_scope_matches_the_ordered_walk() {
    use crate::syntax::names::{Component, Names};
    let mut b = Budget::new();
    let mut names = Names::new(&mut b).unwrap();
    let [u, u2, v, w, t, r] = ["u", "u", "v", "w", "t", "r"].map(|s| {
        names
            .append(NameId::ANONYMOUS, Component::String(s), &mut b)
            .unwrap()
    });
    let mut levels = Levels::new(&mut b).unwrap();
    let [x, alias, y] =
        [u, u2, v].map(|n| levels.append(LevelKind::Param(n), &names, &mut b).unwrap());
    let z = LevelId::ZERO;
    let up = levels.append(LevelKind::Succ(y), &names, &mut b).unwrap();
    let nested = levels
        .append(LevelKind::Max(x, up), &names, &mut b)
        .unwrap();
    let declarations: [&[NameId]; 7] = [
        &[],
        &[u],
        &[u2],
        &[v],
        &[u, u2],
        &[u, v, w, t],
        &[u, v, w, t, r],
    ];
    let lists: [&[LevelId]; 9] = [
        &[],
        &[z],
        &[alias],
        &[x, y],
        &[y, x],
        &[nested],
        &[alias, up],
        &[z, x, x, y],
        &[z, x, y, x, y],
    ];
    for params in declarations {
        for arguments in lists {
            let original = run_scope(&levels, &names, params, &mut b, |scope| {
                for &root in arguments {
                    scope.root(root)?;
                }
                Ok(())
            });
            assert_eq!(
                levels.check_scope(&names, params, arguments, &mut b),
                original
            );
        }
    }
}

#[test]
fn wide_masks_never_confuse_names_or_reassign_buckets() {
    let mut b = Budget::new();
    let before = b.snapshot().live_capacity_bytes;
    let mut s = OriginalScopeSummary::default();
    let tags: Vec<_> = (0..128).map(|n| s.record(n, &mut b).unwrap()).collect();
    let permitted = u128::MAX >> 1;
    assert_eq!(tags[127], UNKNOWN);
    assert_eq!(s.known(127), 0);
    assert_eq!(s.supports.expand(UNKNOWN) & !permitted, 1 << 127);
    let mut exact = Vec::new();
    for i in 0..127 {
        assert_eq!(s.known(i), 1 << i);
        for j in 0..127 {
            let mask = s.supports.join(tags[i as usize], tags[j]);
            if mask != UNKNOWN {
                exact.push((mask, (1u128 << i) | (1u128 << j)));
            }
        }
    }
    assert!(exact.iter().any(|&(_, bits)| bits >> 120 != 0));
    for (mask, bits) in exact {
        assert_eq!(s.supports.expand(mask), bits);
        assert_eq!(s.supports.join(mask, UNKNOWN), UNKNOWN);
    }
    s.retire(&mut b).unwrap();
    assert_eq!(before, b.snapshot().live_capacity_bytes);
}

#[test]
fn alternate_support_never_overwrites_or_issues_unknown_as_a_slot() {
    let mut table = Supports(vec![0; usize::from(WIDE - 1)]);
    let at = WIDE - 1;
    for i in 1..=3 {
        let tag = table.alternate(at, i);
        assert_ne!(tag, UNKNOWN);
        assert_eq!(table.expand(tag), i);
        assert_eq!(table.alternate(at, i), tag);
    }
    assert_eq!(table.alternate(at, 4), UNKNOWN);
    assert_eq!(table.expand(UNKNOWN), u128::MAX);
    for i in 1..=3 {
        let tag = table.alternate(at, i);
        assert_eq!(table.expand(tag), i);
    }
    assert_eq!(Supports::default().alternate(0, 1), UNKNOWN);
}

#[test]
fn colliding_universe_supports_preserve_every_required_name() {
    use crate::syntax::expressions::ExprKind::*;
    use crate::syntax::names::{Component, Names};
    let mut b = Budget::new();
    let mut ns = Names::new(&mut b).unwrap();
    let mut ls = Levels::new(&mut b).unwrap();
    let mut xs = Expressions::default();
    let mut formals = Vec::new();
    let mut sorts = Vec::new();
    for i in 0..120 {
        let n = ns
            .append(
                NameId::ANONYMOUS,
                Component::String(&format!("u{i}")),
                &mut b,
            )
            .unwrap();
        let level = ls.append(LevelKind::Param(n), &ns, &mut b).unwrap();
        formals.push(n);
        sorts.push(xs.append(Sort(level), &ls, &ns, &mut b).unwrap());
    }
    // Each mask hashes to bucket 28883. The corresponding application
    // rows exercise all four positions, including the last alternate.
    let pairs = [(66, 40), (94, 9), (104, 26), (119, 8)];
    let roots = pairs.map(|(x, y)| {
        xs.append(App(sorts[x], sorts[y]), &ls, &ns, &mut b)
            .unwrap()
    });
    let mut h = OriginalScopeSummary::default();
    h.begin(&xs, &ls, &ns, &formals, &sorts, &mut b).unwrap();
    b.grow_vec(&mut h.expressions, xs.len()).unwrap();
    // A group lookup is part of the precharged row operation. Exactly
    // four work units remain for four application rows.
    b.charge_work(b.remaining_work() - roots.len() as u64)
        .unwrap();
    h.begin(&xs, &ls, &ns, &formals, &roots, &mut b).unwrap();
    assert_eq!(b.remaining_work(), 0);

    // A fifth collision cannot displace an immutable earlier result.
    assert_eq!(
        h.supports.encode_wide((1 << 15) | (1 << 79) | (1 << 87)),
        UNKNOWN
    );
    for ((x, y), id) in pairs.into_iter().zip(roots) {
        let bits = (1u128 << x) | (1u128 << y);
        let tag = h.expressions[id.slot() as usize];
        assert_ne!(tag, UNKNOWN);
        assert_eq!(h.supports.expand(tag), bits);
        assert_eq!(h.supports.encode_wide(bits), tag);
        assert!(h.covered(bits, id.slot()));
        assert!(!h.covered(1 << x, id.slot()));
        assert!(!h.covered(1 << y, id.slot()));
    }
    h.retire(&mut b).unwrap();
}

#[test]
fn ordered_support_runs_preserve_inline_and_escaped_binders() {
    use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};
    use crate::syntax::names::{Component, Names};
    let mut b = Budget::new();
    let mut ns = Names::new(&mut b).unwrap();
    let mut ls = Levels::new(&mut b).unwrap();
    let mut xs = Expressions::default();
    let mut formals = Vec::new();
    let mut sorts = Vec::new();
    for i in 0..18 {
        let name = ns
            .append(
                NameId::ANONYMOUS,
                Component::String(&format!("u{i}")),
                &mut b,
            )
            .unwrap();
        let level = ls.append(LevelKind::Param(name), &ns, &mut b).unwrap();
        formals.push(name);
        sorts.push(xs.append(Sort(level), &ls, &ns, &mut b).unwrap());
    }
    let closed = xs.append(Sort(LevelId::ZERO), &ls, &ns, &mut b).unwrap();
    let a = xs.append(App(sorts[1], closed), &ls, &ns, &mut b).unwrap();
    let inner = xs
        .append(
            Lambda(NameId::ANONYMOUS, sorts[17], a, Explicit),
            &ls,
            &ns,
            &mut b,
        )
        .unwrap();
    let mut outer = inner;
    for _ in 0..20 {
        outer = xs.append(App(outer, closed), &ls, &ns, &mut b).unwrap();
    }
    let far = xs
        .append(
            Pi(NameId::ANONYMOUS, outer, sorts[4], Explicit),
            &ls,
            &ns,
            &mut b,
        )
        .unwrap();
    let root = xs.append(App(far, a), &ls, &ns, &mut b).unwrap();
    let mut h = OriginalScopeSummary::default();
    let allowed = h.begin(&xs, &ls, &ns, &formals, &[inner], &mut b).unwrap();
    assert!(h.covered(allowed, inner.slot()));
    assert_eq!(h.expressions[closed.slot() as usize], 0);
    assert!(h.covered(1 << 1, a.slot()));
    assert!(!h.covered(1 << 1, inner.slot()));
    let all = h.begin(&xs, &ls, &ns, &formals, &[root], &mut b).unwrap();
    assert!(h.covered(all, root.slot()));
    for m in [1, 4, 17] {
        assert!(!h.covered(all & !(1 << m), root.slot()));
    }
    h.retire(&mut b).unwrap();
}
