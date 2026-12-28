//! Universe substitution, canonicalization and level-instance sharing.

use super::*;

impl<'e, 'w> Kernel<'e, 'w, '_> {
    #[cfg(test)]
    pub(super) fn subst_level(&mut self, l: LevelId, li: u32) -> R<LevelId> {
        if li != 0 {
            let node = self.levels.get(l, self.b)?;
            if node.has_param() {
                return self.subst_parametric(l, li, node.kind());
            }
        }
        Ok(l)
    }

    #[inline]
    pub(super) fn canonical_substitution(&mut self, l: LevelId, li: u32) -> R<LevelId> {
        if li != 0 {
            let node = self.levels.get(l, self.b)?;
            if node.has_param() {
                let kind = node.kind();
                let actual = self.subst_parametric(l, li, kind)?;
                // The instance holds canonical arguments. A parameter returns
                // one of them verbatim. Composite substitutions can create new
                // levels, which still need their own representative.
                if matches!(kind, LevelKind::Param(_)) {
                    return Ok(actual);
                }
                return self.canon_level(actual);
            }
        }
        self.canon_level(l)
    }

    #[inline]
    fn subst_parametric(&mut self, l: LevelId, li: u32, kind: LevelKind) -> R<LevelId> {
        if let Some(&r) = cache_get!(LevelSubst, self.graph.level_subst, &(l.slot(), li)) {
            return Ok(r);
        }
        self.substitute_new(l, li, kind)
    }

    #[inline(never)]
    fn substitute_new(&mut self, l: LevelId, li: u32, kind: LevelKind) -> R<LevelId> {
        let r = if !matches!(kind, LevelKind::Param(_))
            && let Some(value) = self.substitute_ready(l, li, kind)?
        {
            self.b.observe(crate::resource::Event::MachineSteps, 1);
            value
        } else {
            self.subst_template(l, li, kind)?
        };
        cache_map_put!(
            LevelSubst,
            self.b,
            &mut self.reserved,
            &mut self.graph.level_subst,
            (l.slot(), li),
            r,
        )?;
        Ok(r)
    }

    // Use raw child results from this exact instance. An uncached
    // parameter can be resolved directly without publishing an entry.
    // Never descend into another composite here. A miss still takes
    // just one iterative DAG walk.
    fn substitute_ready(&mut self, l: LevelId, li: u32, kind: LevelKind) -> R<Option<LevelId>> {
        if self.subst_end > self.levels.len() || l.slot() as usize >= self.subst_end {
            return Err(ResourceError::Invariant.into());
        }
        // One parent, at most two child reads and two probes.
        self.b.charge_work(5)?;
        let mut operand = |id: LevelId| -> R<Option<LevelId>> {
            let node = self.levels.get(id, self.b)?;
            if !node.has_param() {
                return Ok(Some(id));
            }
            if let Some(&raw) = cache_get!(LevelSubst, self.graph.level_subst, &(id.slot(), li)) {
                return Ok(Some(raw));
            }
            if matches!(node.kind(), LevelKind::Param(_))
                && self.graph.linsts[li as usize].owner.arity() <= LEVEL_ARGS as u32
            {
                return self.subst_template(id, li, node.kind()).map(Some);
            }
            Ok(None)
        };
        let result = match kind {
            LevelKind::Succ(a) => {
                let Some(x) = operand(a)? else {
                    return Ok(None);
                };
                if a == x {
                    l
                } else {
                    self.levels.append(LevelKind::Succ(x), self.names, self.b)?
                }
            }
            LevelKind::Max(a, b) | LevelKind::IMax(a, b) => {
                let Some(x) = operand(a)? else {
                    return Ok(None);
                };
                if a == b {
                    return Ok(Some(if a == x { l } else { x }));
                }
                let Some(y) = operand(b)? else {
                    return Ok(None);
                };
                if a == x && b == y {
                    l
                } else if matches!(kind, LevelKind::Max(..)) {
                    self.levels
                        .with_helpers(self.names, self.b, |h| h.max(x, y))?
                } else {
                    self.imax(x, y)?
                }
            }
            _ => return Err(ResourceError::Invariant.into()),
        };
        Ok(Some(result))
    }

    fn subst_template(&mut self, l: LevelId, li: u32, kind: LevelKind) -> R<LevelId> {
        let inst = self.graph.linsts[li as usize];
        let params: &[NameId] = match &inst.owner {
            InstanceOwner::Declared { ci, .. } => {
                let span = self.const_view(*ci)?.params;
                super::super::view(&self.env.names, span)?
            }
            InstanceOwner::Singleton(formal) => std::slice::from_ref(formal),
            InstanceOwner::Pair(formals) => formals,
            InstanceOwner::Committed(span) => super::super::view(&self.env.names, *span)?,
        };
        // The instance store is immutable during substitution. Borrow this
        // disjoint field rather than copying an unbounded replacement list.
        let args = &self.graph.linst_levels
            [inst.start as usize..(inst.start + inst.owner.arity()) as usize];
        let names = self.names;
        // Match the bounded instance buffer. Wider mappings keep
        // the exact table to avoid an unbounded duplicate scan.
        let r = if params.len() <= LEVEL_ARGS
            && let LevelKind::Param(name) = kind
        {
            // The source leaf is already decoded. Replacements can be newer
            // than the source frontier, but must exist in this same level store.
            let n = params.len() as u64;
            self.b.charge_work(4 + n + n * n.saturating_sub(1) / 2)?;
            if self.subst_end > self.levels.len()
                || l.slot() as usize >= self.subst_end
                || params.len() != args.len()
            {
                return Err(ResourceError::Invariant.into());
            }
            let target = names.summary(name, self.b)?.canonical;
            let mut seen = [0; LEVEL_ARGS];
            let mut result = None;
            for (i, (&formal, &actual)) in params.iter().zip(args).enumerate() {
                let key = names.summary(formal, self.b)?.canonical;
                self.levels.get(actual, self.b)?;
                if seen[..i].contains(&key) {
                    return Err(ResourceError::Invariant.into());
                }
                seen[i] = key;
                if key == target {
                    result = Some(actual);
                }
            }
            self.b.observe(crate::resource::Event::MachineSteps, 1);
            result.ok_or(ResourceError::Invariant)?
        } else {
            self.levels
                .with_substitution(names, self.subst_end, params, args, self.b, |s| s.apply(l))?
        };
        Ok(r)
    }
    /// In the 3.1 ordered comparison, succ(imax(u, 1)) can differ from
    /// succ(max(u, 1)). Substitution keeps the raw parent iff both children
    /// retain their original slots, even for a second spelling of u. An
    /// argument can be forwarded through other templates, so preserve its
    /// identity before seeing which declaration will consume it. In 3.2
    /// universe equality is extensional and cannot observe this distinction.
    #[inline]
    pub(super) fn preserve_level_slots(&self) -> bool {
        self.levels.has_raw_imax_rebuild()
            && self.levels.profile() == crate::check::rules::RuleProfile::LeanExport310
    }

    /// One representative per structurally equal level: the level store gives
    /// every constructed node a fresh identity, which would otherwise split
    /// equal constant instances and sorts.
    pub(super) fn canon_level(&mut self, l: LevelId) -> R<LevelId> {
        if l == LevelId::ZERO
            || (self.preserve_level_slots() && self.levels.get(l, self.b)?.has_param())
        {
            return Ok(l);
        }
        if let Some(&c) = cache_get!(CanonOf, self.graph.canon_of, &l.slot()) {
            return Ok(c);
        }
        let key = match self.levels.get(l, self.b)?.kind() {
            LevelKind::Zero => return Ok(LevelId::ZERO),
            LevelKind::Succ(a) => (1u8, self.canon_level(a)?.slot(), 0),
            LevelKind::Max(a, c) => (2, self.canon_level(a)?.slot(), self.canon_level(c)?.slot()),
            LevelKind::IMax(a, c) => (3, self.canon_level(a)?.slot(), self.canon_level(c)?.slot()),
            LevelKind::Param(n) => (4, self.canon(n)?, 0),
        };
        let c = match cache_get!(LevelIndex, self.graph.level_index, &key) {
            Some(&c) => c,
            None => {
                cache_map_put!(
                    LevelIndex,
                    self.b,
                    &mut self.reserved,
                    &mut self.graph.level_index,
                    key,
                    l
                )?;
                l
            }
        };
        cache_map_put!(
            CanonOf,
            self.b,
            &mut self.reserved,
            &mut self.graph.canon_of,
            l.slot(),
            c
        )?;
        Ok(c)
    }
    pub(super) fn succ(&mut self, l: LevelId) -> R<LevelId> {
        if let Some(&r) = cache_get!(SuccOf, self.graph.succ_of, &l.slot()) {
            return Ok(r);
        }
        let r = self.levels.append(LevelKind::Succ(l), self.names, self.b)?;
        cache_map_put!(
            SuccOf,
            self.b,
            &mut self.reserved,
            &mut self.graph.succ_of,
            l.slot(),
            r
        )?;
        Ok(r)
    }
    pub(super) fn imax(&mut self, a: LevelId, c: LevelId) -> R<LevelId> {
        // imax(0, c), imax(a, 0) and imax(c, c) all select the
        // right handle. The positive-right max rule makes the same
        // choice. Use only literal zero and exact slot identity.
        if a == LevelId::ZERO || c == LevelId::ZERO || a == c {
            return Ok(c);
        }
        let names = self.names;
        Ok(self.levels.with_helpers(names, self.b, |h| h.imax(a, c))?)
    }

    // Under 3.2 levels denote natural-valued functions. Successor
    // distributes over max, so equal greatest offsets for each leaf
    // and an equal constant floor suffice. Parameters and imax are
    // opaque. Only identical immutable handles witness a match. A miss
    // leaves equality undecided, including when two handles are aliases.
    #[inline(never)]
    fn same_maximum(&mut self, a: LevelId, b: LevelId) -> R<bool> {
        // Bound unfolded leaves, including every repeated visit to a
        // shared subgraph. Each split creates one more leaf and needs
        // at most one pending slot. Only Param and IMax enter the table,
        // so the zero level is an unambiguous empty bucket.
        const N: usize = u64::BITS as usize;
        let mut atoms = [LevelId::ZERO; N];
        let mut offsets = [[0u32; N]; 2];
        let mut floor = [0; 2];
        let mut pending = [(LevelId::ZERO, 0); N];
        for (side, mut cur) in [a, b].into_iter().enumerate() {
            let (mut top, mut splits) = (0, 0);
            // Offset plus one, reserving zero for an absent leaf.
            let mut offset = 1u32;
            loop {
                self.b.charge_work(1)?;
                match self.levels.get(cur, self.b)?.kind() {
                    LevelKind::Succ(_) => {
                        // Peel the entire successor chain using its stored
                        // base and depth, even when several branches share it.
                        let (base, count) = self
                            .levels
                            .with_helpers(self.names, self.b, |h| h.offset(cur))?;
                        let Some(next) = offset.checked_add(count) else {
                            return Ok(false);
                        };
                        offset = next;
                        cur = base;
                        continue;
                    }
                    LevelKind::Max(x, y) => {
                        if splits == N - 1 {
                            return Ok(false);
                        }
                        splits += 1;
                        pending[top] = (y, offset);
                        top += 1;
                        cur = x;
                        continue;
                    }
                    LevelKind::Zero => {}
                    LevelKind::Param(_) | LevelKind::IMax(..) => {
                        let first = cur.slot().wrapping_mul(0x9e37_79b1) >> (u32::BITS - N.ilog2());
                        let mut i = first as usize;
                        let mut probes = 1;
                        while atoms[i] != LevelId::ZERO && atoms[i] != cur {
                            if probes == N {
                                self.b.charge_work(N as u64)?;
                                return Ok(false);
                            }
                            probes += 1;
                            i = (i + 1) % N;
                        }
                        self.b.charge_work(probes as u64)?;
                        if atoms[i] == LevelId::ZERO {
                            if side == 1 {
                                return Ok(false);
                            }
                            atoms[i] = cur;
                        }
                        offsets[side][i] = offsets[side][i].max(offset);
                    }
                }
                // Every leaf is nonnegative, so even a nonconstant
                // term with offset k dominates the constant k.
                floor[side] = floor[side].max(offset);
                if top == 0 {
                    break;
                }
                top -= 1;
                (cur, offset) = pending[top];
            }
        }
        self.b.charge_work(N as u64)?;
        Ok(floor[0] == floor[1] && offsets[0] == offsets[1])
    }

    pub(super) fn level_eq(&mut self, a: LevelId, c: LevelId) -> R<bool> {
        if a == c {
            return Ok(true);
        }
        let key = if a.slot() < c.slot() {
            (a.slot(), c.slot())
        } else {
            (c.slot(), a.slot())
        };
        if let Some(&r) = cache_get!(LevelEq, self.graph.level_eq, &key) {
            return Ok(r);
        }
        let names = self.names;
        let witnessed = self.levels.profile() == crate::check::rules::RuleProfile::LeanExport320
            && self.same_maximum(a, c)?;
        let r = witnessed
            || self
                .levels
                .with_helpers(names, self.b, |h| h.compare_universes(a, c))?
                == UniverseComparison::Equal;
        cache_map_put!(
            LevelEq,
            self.b,
            &mut self.reserved,
            &mut self.graph.level_eq,
            key,
            r
        )?;
        Ok(r)
    }
    pub(super) fn is_zero(&mut self, l: LevelId) -> R<bool> {
        Ok(self.levels.get(l, self.b)?.zero() == LevelZero::Zero)
    }
    pub(super) fn li_levels(&self, li: u32) -> &[LevelId] {
        let inst = self.graph.linsts[li as usize];
        &self.graph.linst_levels[inst.start as usize..(inst.start + inst.owner.arity()) as usize]
    }
    /// Cold overflow for the existing typed universe substitution. Both callers
    /// validate exact arity first. No instance is published until every level
    /// has been substituted/canonicalized and `intern_li` has completed.
    ///
    /// The local owner reserves its rounded Vec payload in the run budget,
    /// independently of persistent attempt storage. No buffer is retained;
    /// drop precedes release on success, local abort and mandatory failure.
    #[cold]
    pub(super) fn wide_instance(&mut self, ci: u32, source: &[LevelId], li: u32) -> R<u32> {
        let mut buffer = Vec::new();
        let mut reserved = 0;
        let result = (|| {
            room(self.b, &mut reserved, &mut buffer, source.len())?;
            self.steps_by(source.len() as u64)?;
            for &level in source {
                buffer.push(self.canonical_substitution(level, li)?);
            }
            self.intern_li(ci, &buffer)
        })();
        self.finish_level_buffer(result, buffer, reserved)
    }
    /// Retire the complete temporary payload before entering recursive typing.
    fn finish_level_buffer<T>(
        &mut self,
        result: R<T>,
        buffer: Vec<LevelId>,
        reserved: u64,
    ) -> R<T> {
        drop(buffer);
        if let Err(error) = self.b.release(reserved) {
            // As with scratch_finish, preserve an existing internal operation
            // error; otherwise an internal cleanup failure dominates decline.
            let internal = matches!(result, Err(KErr::Resource(e)) if
                e.failure_report().outcome == crate::resource::failure::FailureOutcome::InternalError);
            if !internal {
                return Err(error.into());
            }
        }
        result
    }
    /// Transfer exact ordered levels to another validated constant. Short
    /// lists use bounded stack workspace; long lists retire their charged
    /// buffer here, before callers recurse through constructor/projection types.
    pub(super) fn rebind_instance(&mut self, ci: u32, li: u32) -> R<u32> {
        if li == 0 {
            return Ok(li);
        }
        let old = self.graph.linsts[li as usize].owner;
        if self.same_instance_owner(old, self.instance_owner(ci, old.arity())?)? {
            return Ok(li);
        }
        let inst = self.graph.linsts[li as usize];
        let (start, len) = (inst.start as usize, inst.owner.arity() as usize);
        if len <= LEVEL_ARGS {
            let mut buffer = [LevelId::ZERO; LEVEL_ARGS];
            buffer[..len].copy_from_slice(&self.graph.linst_levels[start..start + len]);
            return self.intern_li(ci, &buffer[..len]);
        }
        self.rebind_wide_instance(ci, start, len)
    }
    #[cold]
    fn rebind_wide_instance(&mut self, ci: u32, start: usize, len: usize) -> R<u32> {
        let mut buffer = Vec::new();
        let mut reserved = 0;
        let result = (|| {
            room(self.b, &mut reserved, &mut buffer, len)?;
            self.steps_by(len as u64)?;
            buffer.extend_from_slice(&self.graph.linst_levels[start..start + len]);
            self.intern_li(ci, &buffer)
        })();
        self.finish_level_buffer(result, buffer, reserved)
    }
    /// An exact match includes arity and the order of the current signature's formals.
    #[inline]
    pub(super) fn short_owner(
        &self,
        params: super::super::Span,
        arity: usize,
    ) -> R<Option<InstanceOwner>> {
        Ok(
            match (arity, super::super::view(&self.env.names, params)?) {
                (1, [formal]) => Some(InstanceOwner::Singleton(*formal)),
                (2, [a, b]) => Some(InstanceOwner::Pair([*a, *b])),
                _ => None,
            },
        )
    }

    /// Read only an already loaded signature in the current epoch. A retained
    /// name alone cannot approve a new substitution shortcut.
    pub(super) fn instance_owner(&self, ci: u32, arity: u32) -> R<InstanceOwner> {
        if (1..=4).contains(&arity)
            && let Some(info) = self
                .graph
                .consts
                .get(ci as usize)
                .filter(|i| i.epoch == self.graph.constant_epoch)
        {
            if arity <= 2 {
                if let Some(owner) = self.short_owner(info.params, arity as usize)? {
                    return Ok(owner);
                }
            } else if super::super::view(&self.env.names, info.params)?.len() == arity as usize
                && let Some(span) = self.committed_formal_span(info)?
            {
                return Ok(InstanceOwner::Committed(span));
            }
        }
        Ok(InstanceOwner::Declared { ci, arity })
    }

    // The signature has already passed visibility and safety checks. Only
    // its own committed parameter slice can supply a stable span. Names
    // outside the committed prefix may be reused after a staged rollback.
    fn committed_formal_span(&self, info: &CInfo) -> R<Option<super::super::Span>> {
        let Some(slot) = self
            .env
            .by_name
            .get(info.canon as usize)
            .and_then(|v| v.load(std::sync::atomic::Ordering::Relaxed).checked_sub(1))
        else {
            return Ok(None);
        };
        let index = slot as usize;
        if index >= self.before || index >= self.env.len() {
            return Ok(None);
        }
        let span = self
            .env
            .entries
            .get(index)
            .ok_or(ResourceError::Invariant)?
            .parameters;
        Ok((span == info.params).then_some(span))
    }

    fn same_instance_owner(&self, a: InstanceOwner, b: InstanceOwner) -> R<bool> {
        if a == b {
            return Ok(true);
        }
        if let (InstanceOwner::Committed(a), InstanceOwner::Committed(b)) = (a, b) {
            let names = &self.env.names;
            return Ok(super::super::view(names, a)? == super::super::view(names, b)?);
        }
        Ok(false)
    }

    // All callers supply canonical levels, including copied arguments
    // from other instances. A bare parameter uses that fact on substitution.
    pub(super) fn intern_li(&mut self, ci: u32, levels: &[LevelId]) -> R<u32> {
        if levels.is_empty() {
            return Ok(0);
        }
        let arity = u32::try_from(levels.len()).map_err(|_| ResourceError::Counter)?;
        let owner = self.instance_owner(ci, arity)?;
        self.intern_owned(owner, levels)
    }

    // The caller has resolved the owner against this constant's current
    // signature. The full mapping still decides every collision.
    pub(super) fn intern_owned(&mut self, owner: InstanceOwner, levels: &[LevelId]) -> R<u32> {
        use std::hash::Hasher;
        debug_assert_eq!(owner.arity() as usize, levels.len());
        let mut h = FastHasher::new();
        match owner {
            InstanceOwner::Declared { ci, .. } => h.write_u32(ci),
            InstanceOwner::Singleton(formal) => h.write_u32(formal.0),
            InstanceOwner::Pair([a, b]) => {
                h.write_u32(a.0);
                h.write_u32(b.0);
            }
            InstanceOwner::Committed(span) => {
                for name in super::super::view(&self.env.names, span)? {
                    h.write_u32(name.0);
                }
            }
        }
        for l in levels {
            h.write_u32(l.slot());
        }
        let key = h.finish();
        let mut cur = self.graph.linst_index.get(&key).copied().unwrap_or(NONE);
        let head = cur;
        while cur != NONE {
            // The caller's initial span does not bound a collision chain.
            // Charge each wide candidate before inspection/comparison; the
            // fingerprint never substitutes for completed exact equality.
            if levels.len() > LEVEL_ARGS {
                self.steps_by(levels.len() as u64)?;
            }
            let inst = self.graph.linsts[cur as usize];
            if self.same_instance_owner(inst.owner, owner)? && self.li_levels(cur) == levels {
                cache_event!(LinstIndex, lookup(true));
                return Ok(cur);
            }
            cur = inst.next;
        }
        cache_event!(LinstIndex, lookup(false));
        let id = self.graph.linsts.len() as u32;
        let start = self.graph.linst_levels.len() as u32;
        room(
            self.b,
            &mut self.reserved,
            &mut self.graph.linst_levels,
            levels.len(),
        )?;
        room(self.b, &mut self.reserved, &mut self.graph.linsts, 1)?;
        self.graph.linst_levels.extend_from_slice(levels);
        self.graph.linsts.push(LInst {
            owner,
            start,
            next: head,
        });
        cache_map_put!(
            LinstIndex,
            self.b,
            &mut self.reserved,
            &mut self.graph.linst_index,
            key,
            id
        )?;
        Ok(id)
    }
    /// Same constant use under two instances: equal universe arguments.
    pub(super) fn same_levels(&mut self, a: u32, c: u32) -> R<bool> {
        if a == c {
            return Ok(true);
        }
        let (la, lc) = (self.graph.linsts[a as usize], self.graph.linsts[c as usize]);
        if la.owner.arity() != lc.owner.arity() {
            return Ok(false);
        }
        if la.owner.arity() as usize > LEVEL_ARGS {
            self.steps_by(u64::from(la.owner.arity()))?;
        }
        for offset in 0..la.owner.arity() as usize {
            // Read stable handles before the mutating universe comparison;
            // no owned copies survive that operation.
            let x = self.graph.linst_levels[la.start as usize + offset];
            let y = self.graph.linst_levels[lc.start as usize + offset];
            if !self.level_eq(x, y)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // ---------- constants ----------
}

#[cfg(test)]
#[test]
fn affine_witnesses_respect_offsets_floors_and_guards() {
    use crate::check::rules::RuleProfile::LeanExport320;
    use crate::syntax::levels::LevelKind::*;
    use crate::syntax::names::Component;
    let mut b = Budget::new();
    let mut names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    levels.set_profile(LeanExport320);
    let [u, v, alias] = ["u", "v", "u"].map(|s| {
        let n = names
            .append(NameId::ANONYMOUS, Component::String(s), &mut b)
            .unwrap();
        levels.append(Param(n), &names, &mut b).unwrap()
    });
    let params = std::array::from_fn::<_, 65, _>(|i| {
        let label = format!("fresh{i}");
        let name = names
            .append(NameId::ANONYMOUS, Component::String(&label), &mut b)
            .unwrap();
        levels.append(Param(name), &names, &mut b).unwrap()
    });
    let z = LevelId::ZERO;
    let mut add = |kind| levels.append(kind, &names, &mut b).unwrap();
    let one = add(Succ(z));
    let u1 = add(Succ(u));
    let v1 = add(Succ(v));
    let uv = add(Max(u, v));
    let vu = add(Max(v, u));
    let uv1 = add(Succ(uv));
    let shifted = add(Max(v1, u1));
    let mismatch = add(Max(v, u1));
    let floor = add(Max(one, u));
    let guard = add(IMax(u, v));
    let guard2 = add(IMax(v, u));
    let guarded = add(Max(guard, one));
    let reversed = add(Max(one, guard));
    let mut large = uv;
    for _ in 0..12 {
        large = add(Max(large, large));
    }
    // Fill the table including collisions, then try an absent atom.
    let full = params[..64]
        .iter()
        .copied()
        .reduce(|a, b| add(Max(a, b)))
        .unwrap();
    let other = params[..64]
        .iter()
        .rev()
        .copied()
        .reduce(|a, b| add(Max(a, b)))
        .unwrap();
    let missing = params[1..]
        .iter()
        .copied()
        .reduce(|a, b| add(Max(a, b)))
        .unwrap();
    let extended = add(Max(full, params[64]));
    let flipped = add(Max(params[64], other));
    let mut deep = u;
    for _ in 0..4096 {
        deep = add(Succ(deep));
    }
    let twins = add(Max(deep, deep));
    let roots = [
        z, one, u, v, alias, u1, v1, uv, vu, uv1, shifted, mismatch, floor, guard, guard2, guarded,
        reversed,
    ];
    let exprs = Expressions::default();
    let scope = Scope {
        formation: None,
        parameters: &[],
        before: 0,
        mode: Mode::Safe,
        expression_end: 0,
        level_end: levels.len(),
    };
    let env = Environment::default();
    let mut lane = Lane::default();
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.init().unwrap();
    let before = k.b.remaining_work();
    assert!(k.same_maximum(twins, deep).unwrap());
    assert!(before - k.b.remaining_work() < 4096);
    assert!(k.same_maximum(uv, vu).unwrap());
    assert!(k.same_maximum(uv1, shifted).unwrap());
    assert!(k.same_maximum(guarded, reversed).unwrap());
    assert!(!k.same_maximum(uv1, mismatch).unwrap());
    assert!(!k.same_maximum(u, floor).unwrap());
    assert!(!k.same_maximum(guard, guard2).unwrap());
    assert!(k.same_maximum(full, other).unwrap());
    assert!(!k.same_maximum(full, missing).unwrap());
    assert!(k.level_eq(extended, flipped).unwrap());
    assert!(k.level_eq(large, uv).unwrap());
    for a in roots {
        for c in roots {
            let expected = k
                .levels
                .with_helpers(k.names, k.b, |h| h.compare_universes(a, c))
                .unwrap()
                == UniverseComparison::Equal;
            assert!(!k.same_maximum(a, c).unwrap() || expected);
            assert_eq!(k.level_eq(a, c).unwrap(), expected);
        }
    }
}
