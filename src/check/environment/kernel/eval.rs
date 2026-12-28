//! Call-by-need evaluation, application and weak-head observation.

use super::values::NeutralHead;
use super::*;

// These are kernel constant and universe-instance IDs, never value IDs.
// Each evaluator builds the spine in its own arena.
type StringExpansion<'s> = (&'s str, [(u32, u32); 5]);

// Only delay_probed publishes a suspension. It may later redirect to
// its result, so keep the tag through both states. All other entries are
// finished values and stay that way. The strict bound keeps even a tagged
// ID below the vacant sentinel NONE. With larger IDs, zero disables the
// shortcut and preserves every bit of the ID.
const RECIPE: u32 = if EnvNode::UNTYPED < 1 << 31 {
    1 << 31
} else {
    0
};

// Keep the prefix already read for placement, nearest binder first.
// Parent and value IDs are immutable for the lifetime of this graph.
// A direct child stored in the annotation cannot change either field.
// Only the first count slots belong to owner. Further reads resume at rest.
pub(super) struct Bindings<const N: usize = { u32::BITS as usize }> {
    owner: u32,
    count: u32,
    rest: u32,
    values: [u32; N],
}

impl<const N: usize> Default for Bindings<N> {
    fn default() -> Self {
        Self {
            owner: 0,
            count: 0,
            rest: 0,
            values: [0; N],
        }
    }
}

impl<const N: usize> Bindings<N> {
    #[cfg(feature = "cache-stats")]
    fn stats() -> crate::cache_stats::Cache {
        use crate::cache_stats::Cache;
        if N == u32::BITS as usize {
            Cache::BindingPrefix
        } else {
            Cache::WideBindingPrefix
        }
    }

    #[inline(always)]
    pub(super) fn read(&mut self, envs: &[EnvNode], env: u32, end: u32) -> &[u32; N] {
        let same = self.owner == env;
        #[cfg(feature = "cache-stats")]
        Self::stats().lookup(same && self.count >= end);
        if !same {
            #[cfg(feature = "cache-stats")]
            if self.count != 0 {
                Self::stats().evict();
            }
            self.owner = env;
            self.rest = env;
            self.count = 0;
        }
        if self.count < end {
            let mut cursor = self.rest;
            for value in &mut self.values[self.count as usize..end as usize] {
                let node = envs[cursor as usize];
                debug_assert_eq!(cursor == 0, node.val == NONE);
                *value = node.val;
                cursor = node.parent;
            }
            self.rest = cursor;
            self.count = end;
            #[cfg(feature = "cache-stats")]
            Self::stats().admit(0, 1, std::mem::size_of::<Self>() as u64);
        }
        &self.values
    }
}

impl Bindings {
    #[inline(always)]
    fn project(&mut self, envs: &[EnvNode], env: u32, mut mask: u32) -> u32 {
        self.read(envs, env, u32::BITS - mask.leading_zeros());
        // Use the same order and mixing function as the parent walk.
        // A digest only picks a bucket. same_bindings verifies every hit.
        let mut digest = 0u32;
        while mask != 0 {
            digest = digest.wrapping_mul(0x9e37_79b1) ^ self.values[mask.trailing_zeros() as usize];
            mask &= mask - 1;
        }
        digest
    }
}

impl<'e, 'w> Kernel<'e, 'w, '_> {
    #[inline(never)]
    fn force_recipe(&mut self, v: u32) -> R<u32> {
        let (e, env, li) = match self.vals[v as usize] {
            Val::Delayed { e, env, li } => (e, env, li),
            _ => return Err(ResourceError::Invariant.into()),
        };
        // Creating this suspension has already fixed the source, the normalized
        // universe instance and every binding it reads. The memo points to this
        // value whenever the key is representable. Following that same key here
        // would return the very recipe we are forcing.
        let node = self.exprs.get(e, self.b)?;
        let kind = node.kind(self.exprs, self.levels, self.b)?;
        self.enter()?;
        let result = self.eval_inner(e, env, li, kind);
        self.leave();
        let result = result?;
        self.vals[v as usize] = Val::Ind(result);
        Ok(result)
    }

    #[inline]
    pub(super) fn force(&mut self, mut v: u32) -> R<u32> {
        loop {
            match self.vals[v as usize] {
                Val::Ind(t) => v = t,
                // Keep both unevaluated forms on the same out-of-line path.
                Val::Delayed { .. } => v = self.force_recipe(v)?,
                _ => return Ok(v),
            }
        }
    }
    /// PARAM covers every level in every descendant, including constant
    /// arguments and binder domains. If it is clear, substituting the
    /// incoming instance acts as the identity throughout this source.
    /// Values read from bound slots retain their own instances. Limit reuse
    /// to ordinary evaluation without external free-local interpretation.
    #[inline]
    fn evaluation_instance(&self, node: Expression<'w>, li: u32) -> u32 {
        if li != 0
            && !node.has_param()
            && !node.has_free()
            && self.formation.is_none()
            && self.checked_context.is_none()
        {
            0
        } else {
            li
        }
    }

    // Like source_eval_key, this walks at most 32 links per environment.
    // The source fixes the positions. After matching universe instances,
    // raw value IDs suffice for evaluation. Inference still needs types.
    #[inline]
    fn same_bindings(&self, node: Expression<'w>, mut a: u32, mut b: u32) -> bool {
        if a == b {
            return true;
        }
        let Some(mut mask) = node.plain_binding_mask() else {
            return false;
        };
        while mask != 0 {
            if a == 0 || b == 0 {
                return false;
            }
            let left = self.envs[a as usize];
            let right = self.envs[b as usize];
            if mask & 1 != 0 && left.val != right.val {
                return false;
            }
            a = left.parent;
            b = right.parent;
            if a == b {
                break;
            }
            mask >>= 1;
        }
        true
    }

    #[inline]
    fn nearby(&self, node: Expression<'w>, env: u32, li: u32) -> Result<u32, usize> {
        let e = node.id();
        let at = (e.slot().wrapping_mul(0x9e37_79b9)
            >> (u32::BITS - self.nearby_thunks.len().ilog2())) as usize;
        let [old, scope, instance, value] = self.nearby_thunks[at];
        let hit = old == e.slot()
            && instance == li
            && value != NONE
            && self.same_bindings(node, scope, env);
        cache_event!(Nearby, lookup(hit));
        if hit { Ok(value) } else { Err(at) }
    }

    #[inline]
    fn remember_nearby(&mut self, at: usize, e: ExprId, env: u32, li: u32, value: u32) {
        #[cfg(feature = "cache-stats")]
        if self.nearby_thunks[at][3] != NONE {
            crate::cache_stats::Cache::Nearby.evict();
        }
        cache_event!(
            Nearby,
            admit(
                0,
                self.nearby_thunks.len(),
                std::mem::size_of_val(&self.nearby_thunks) as u64
            )
        );
        self.nearby_thunks[at] = [e.slot(), env, li, value];
    }

    #[inline(always)]
    fn bound_value(&mut self, env: u32, index: u32) -> R<u32> {
        let hit = self.bindings.owner == env && index < self.bindings.count;
        cache_event!(BoundValue, lookup(hit));
        if hit {
            // This is the same short walk charged by env_at. The empty
            // environment links to itself with a missing value.
            self.steps_by(u64::from(index) + 1)?;
            let value = self.bindings.values[index as usize];
            if value == NONE {
                return no();
            }
            return Ok(value);
        }
        Ok(self.env_at(env, index)?.val)
    }

    /// A lazily evaluated argument; cheap forms are evaluated directly.
    #[inline(always)]
    pub(super) fn thunk(&mut self, e: ExprId, env: u32, li: u32) -> R<u32> {
        let node = self.exprs.get(e, self.b)?;
        if let Some(index) = node.bound_index() {
            // kind() would observe exactly this read; preserve diagnostics too.
            self.b.observe(crate::resource::Event::TableLookups, 1);
            return self.bound_value(env, index);
        }
        if let Some(lookups) = node.leaf_lookups() {
            let li = self.evaluation_instance(node, li);
            return self.eval_leaf(node, li, lookups);
        }
        if node.is_application() {
            self.b.observe(crate::resource::Event::TableLookups, 1);
            return self.source_value(node, env, li, false);
        }
        self.thunk_general(node, env, li)
    }

    // Both demand modes use the same source, bindings and universe key.
    // A strict hit must still follow the stored recipe to its result.
    #[inline(always)]
    fn source_value(&mut self, node: Expression<'w>, env: u32, li: u32, strict: bool) -> R<u32> {
        let e = node.id();
        debug_assert!(!strict || node.is_application());
        let li = self.evaluation_instance(node, li);
        let env = if node.loose_range() == 0 { 0 } else { env };
        let at = match self.nearby(node, env, li) {
            Ok(v) if strict => {
                self.b.observe(crate::resource::Event::TableLookups, 1);
                return self.force(v);
            }
            Ok(v) => return Ok(v),
            Err(at) => at,
        };
        let value = self.source_miss(node, env, li, strict)?;
        self.remember_nearby(at, e, env, li, value);
        Ok(value)
    }

    // Only strict requests and bounded neutral trees can evaluate now.
    // Check readiness and charge the binding walk before refining a key.
    // Other requests may reuse a value or create a suspension.
    #[inline(never)]
    fn source_miss(&mut self, node: Expression<'w>, env: u32, li: u32, strict: bool) -> R<u32> {
        let e = node.id();
        let ready = if strict {
            true
        } else {
            let ready = match node.neutral_application_reads() {
                Some(reads) => self.ready_function_bindings(env, reads)?,
                None => false,
            };
            cache_event!(NeutralSourceDemand, lookup(ready));
            ready
        };
        let operands = if ready {
            Some(
                node.application_operands(self.b)
                    .ok_or(ResourceError::Invariant)?,
            )
        } else {
            None
        };
        let probe = self.probe_source(node, env, li)?;
        match operands {
            Some((f, a)) => self.eval_probed(e, env, li, ExprKind::App(f, a), probe),
            None => self.delay_probed(e, env, li, probe),
        }
    }

    #[inline(never)]
    fn thunk_general(&mut self, node: Expression<'w>, env: u32, li: u32) -> R<u32> {
        let kind = node.kind(self.exprs, self.levels, self.b)?;
        match kind {
            ExprKind::Lambda(..)
            | ExprKind::Pi(..)
            | ExprKind::Natural(_)
            | ExprKind::String(_) => {
                let li = self.evaluation_instance(node, li);
                self.eval_memoized(node, env, li, kind)
            }
            _ => self.source_value(node, env, li, false),
        }
    }
    fn ready_function_bindings(&mut self, env: u32, mut reads: u32) -> R<bool> {
        if reads == 0 {
            return Ok(true);
        }
        // Charge the original walk, including gaps. The following
        // memo probe can reuse this immutable prefix.
        let end = u32::BITS - reads.leading_zeros();
        self.steps_by(u64::from(end))?;
        let bindings = self.bindings.read(&self.envs, env, end);
        while reads != 0 {
            let id = bindings[reads.trailing_zeros() as usize];
            if id == NONE
                || !matches!(
                    self.vals[id as usize],
                    Val::Const { .. } | Val::Local { .. }
                )
            {
                return Ok(false);
            }
            reads &= reads - 1;
        }
        Ok(true)
    }
    // Direct evaluation and suspension must select the same key. The
    // refined read set, when different, owns the result without a second
    // entry for the full environment.
    #[inline(always)]
    fn probe_source(&mut self, node: Expression<'w>, env: u32, li: u32) -> R<MemoProbe> {
        let e = node.id();
        let loose = node.loose_range();
        // Zero, one and two contiguous reads already fit in a memo key.
        // For wider scopes the source fixes the selected positions.
        // If the first and last selected positions cover every read,
        // the two value IDs are an exact key, even with gaps. A single
        // read supplies both words. NONE denotes a missing binder and
        // must stay on the path that verifies the original environment.
        if loose <= 2 {
            let (tag, v0, v1) = self.ekey(env, loose);
            return Ok(self.memo.probe(&(e.slot(), li, tag, v0, v1)));
        }
        if let Some(bits) = node.plain_binding_mask() {
            if bits.count_ones() <= 2 {
                let values = self.bindings.read(&self.envs, env, loose);
                let first = values[bits.trailing_zeros() as usize];
                let last = values[(loose - 1) as usize];
                if last != NONE {
                    return Ok(self.memo.probe(&(e.slot(), li, 2, first, last)));
                }
            }
            let digest = self.bindings.project(&self.envs, env, bits);
            return Ok(self.memo.source_recipe(e.slot(), li, env, digest, |old| {
                self.same_bindings(node, old, env)
            }));
        }
        // The short exact masks were handled above. For wide, free or
        // metadata-bearing input start with the entire environment.
        let first = self.memo.probe(&(e.slot(), li, 3, env, 0));
        if matches!(first, MemoProbe::Hit(_)) {
            return Ok(first);
        }
        self.refine_source(node, env, li, first)
    }

    // Only the exact environment missed. A failed refinement keeps its
    // original vacancy. Never probe the same key twice.
    #[inline(never)]
    fn refine_source(
        &mut self,
        node: Expression<'w>,
        env: u32,
        li: u32,
        first: MemoProbe,
    ) -> R<MemoProbe> {
        let e = node.id();
        let loose = node.loose_range();
        debug_assert!(loose > 2);
        let eligible = !node.has_free()
            && self.formation.is_none()
            && self.checked_context.is_none()
            && self.steps >= EVAL_READ_MIN_STEPS;
        let key = if loose < u64::BITS {
            let Some(&mask) = cache_get!(SourceSupport, self.source_support, &e.slot()) else {
                return Ok(first);
            };
            let reads = mask.count_ones();
            if reads <= 2 {
                self.sparse_read_key(env, mask)
            } else if eligible && reads <= 16 && mask >> loose == 0 {
                self.representative_read_key(env, mask, reads)?
            } else {
                None
            }
        } else if !eligible {
            None
        } else if loose <= MAX_EVAL_READ_RANGE {
            self.wide_evaluation_read_key(node, env)?
        } else if matches!(first, MemoProbe::Miss(Some(_))) && node.is_application() {
            return self.distant_probe(e, env, li, first);
        } else {
            None
        };
        Ok(match key {
            Some((tag, a, b)) => self.memo.probe(&(e.slot(), li, tag, a, b)),
            None => first,
        })
    }
    #[inline(always)]
    fn delay_probed(&mut self, e: ExprId, env: u32, li: u32, probe: MemoProbe) -> R<u32> {
        let vacancy = match probe {
            MemoProbe::Hit(v) => return Ok(v & !RECIPE),
            MemoProbe::Miss(place) => place,
        };
        // Delayed values have no structural interner key.
        let v = self.push_fresh(Val::Delayed { e, env, li }, None)?;
        self.memo
            .insert_probed(v | RECIPE, vacancy, self.b, &mut self.reserved)?;
        Ok(v)
    }
    pub(super) fn eval(&mut self, e: ExprId, env: u32, li: u32) -> R<u32> {
        let node = self.exprs.get(e, self.b)?;
        self.eval_node(node, env, li)
    }

    #[inline(always)]
    pub(super) fn eval_node(&mut self, node: Expression<'w>, env: u32, li: u32) -> R<u32> {
        if node.is_application() {
            return self.source_value(node, env, li, true);
        }
        self.eval_head(node, env, li)
    }
    #[inline(always)]
    fn eval_head(&mut self, node: Expression<'w>, env: u32, li: u32) -> R<u32> {
        if let Some(lookups) = node.leaf_lookups() {
            let instance = self.evaluation_instance(node, li);
            self.eval_leaf(node, instance, lookups)
        } else if let Some(index) = node.bound_index() {
            self.b.observe(crate::resource::Event::TableLookups, 1);
            let v = self.bound_value(env, index)?;
            self.force(v)
        } else {
            self.eval_other_head(node, env, li)
        }
    }

    // Sorts and constants are closed and always evaluated directly.
    // Neither cache can contain a suspension for them. A hit identifies
    // the same successfully decoded row and normalized universe instance.
    #[inline(always)]
    fn eval_leaf(&mut self, node: Expression<'w>, li: u32, lookups: u64) -> R<u32> {
        let e = node.id();
        debug_assert_eq!(node.loose_range(), 0);
        let at = (e.slot().wrapping_add(li.wrapping_mul(0x9e37_79b9)) as usize) & 127;
        let (source, instance, value) = self.leaf_results[at];
        let hit = source == e.slot() && instance == li && value != NONE;
        cache_event!(Leaves, lookup(hit));
        if hit {
            self.b
                .observe(crate::resource::Event::TableLookups, lookups);
            return Ok(value);
        }
        self.eval_leaf_miss(node, li, lookups, at)
    }
    // Keep decoding and publication out of the inlined leaf hit path.
    #[inline(never)]
    fn eval_leaf_miss(&mut self, node: Expression<'w>, li: u32, lookups: u64, at: usize) -> R<u32> {
        let e = node.id();
        let key = (e.slot(), li);
        let (place, found) = self.memo.leaves.probe(key);
        let cached = (found != NONE).then_some(found);
        cache_event!(LeafValues, lookup(cached.is_some()));
        let value = match cached {
            Some(v) => {
                self.b
                    .observe(crate::resource::Event::TableLookups, lookups);
                debug_assert!(matches!(
                    self.vals[v as usize],
                    Val::Sort(_) | Val::Const { spine: 0, .. }
                ));
                v
            }
            None => {
                let kind = node.kind(self.exprs, self.levels, self.b)?;
                self.enter()?;
                let result = self.eval_inner(e, 0, li, kind);
                self.leave();
                let v = result?;
                if e.slot() < 1 << 31 && li < MEMO_LEVEL_INSTANCES {
                    self.memo
                        .leaves
                        .insert(place, key, v, self.b, &mut self.reserved)?;
                }
                v
            }
        };
        #[cfg(feature = "cache-stats")]
        if self.leaf_results[at].2 != NONE {
            crate::cache_stats::Cache::Leaves.evict();
        }
        cache_event!(Leaves, admit(0, 128, 1536));
        self.leaf_results[at] = (e.slot(), li, value);
        Ok(value)
    }
    #[inline(always)]
    fn eval_memoized(
        &mut self,
        node: Expression<'w>,
        env: u32,
        li: u32,

        kind: ExprKind<'w>,
    ) -> R<u32> {
        let e = node.id();
        let loose = node.loose_range();
        // Bound variables have already selected a binding. Closures
        // are interned directly, never delayed or entered in the memo.
        if let ExprKind::Lambda(_, dom, body, _) | ExprKind::Pi(_, dom, body, _) = kind {
            let form = u32::from(matches!(kind, ExprKind::Pi(..)));
            let c = Clo { dom, body, env, li };
            return self.intern_closure(form, c, loose, self.source_eval_key(node, env, loose));
        }
        let probe = self.probe_source(node, env, li)?;
        let env = if loose == 0 { 0 } else { env };
        self.eval_probed(e, env, li, kind, probe)
    }
    #[inline(always)]
    fn eval_probed(
        &mut self,
        e: ExprId,
        env: u32,
        li: u32,
        kind: ExprKind<'w>,
        probe: MemoProbe,
    ) -> R<u32> {
        let env = if let MemoProbe::Hit(entry) = probe {
            if entry < RECIPE {
                debug_assert!(!matches!(
                    self.vals[entry as usize],
                    Val::Delayed { .. } | Val::Ind(_)
                ));
                return Ok(entry);
            }
            let v = entry & !RECIPE;
            // A matching scope can hold this very recipe in a binding
            // that the expression ignores. Redirect only to the result
            // evaluated in the original capture, as in force_recipe.
            match self.vals[v as usize] {
                Val::Delayed { env, .. } => env,
                _ => return self.force(v),
            }
        } else {
            env
        };
        self.enter()?;
        let r = self.eval_inner(e, env, li, kind);
        self.leave();
        let r = r?;
        debug_assert!(!matches!(
            self.vals[r as usize],
            Val::Delayed { .. } | Val::Ind(_)
        ));
        match probe {
            // A cached suspension already owns this key.
            MemoProbe::Hit(v) => self.vals[(v & !RECIPE) as usize] = Val::Ind(r),
            MemoProbe::Miss(slot) => {
                self.memo
                    .insert_probed(r, slot, self.b, &mut self.reserved)?
            }
        }
        Ok(r)
    }
    // Shared by strict evaluation, forcing a suspension and leaf misses.
    // eval_node and thunk resolve binders and closures before reaching here.
    fn eval_inner(&mut self, e: ExprId, env: u32, li: u32, kind: ExprKind<'w>) -> R<u32> {
        match kind {
            ExprKind::Free(id) => self.checked_free(id),
            ExprKind::Sort(l) => {
                let l = self.subst_level(l, li)?;
                self.push(Val::Sort(l))
            }
            ExprKind::Constant(n, ls) => {
                let ci = self.const_info(n)?;
                // Common universe lists stay on the stack. Rare longer lists
                // use a charged temporary buffer without a fixed arity cap.
                if ls.len() != self.const_view(ci)?.params.len() {
                    return no();
                }
                if ls.len() > LEVEL_ARGS {
                    let li = self.wide_instance(ci, ls, li)?;
                    return self.push(Val::constant(ci, li, 0));
                }
                let mut buf = [LevelId::ZERO; LEVEL_ARGS];
                for (slot, &l) in buf.iter_mut().zip(ls) {
                    *slot = self.canonical_substitution(l, li)?;
                }
                let levels = &buf[..ls.len()];
                let li = self.intern_li(ci, levels)?;
                self.push(Val::constant(ci, li, 0))
            }
            ExprKind::App(first_f, first_a) => self.small_application(first_f, first_a, env, li),
            ExprKind::Let(_, _, v, body, _) => {
                let v = self.thunk(v, env, li)?;
                self.mark_let(v)?;
                let env = self.env_push(env, v, NONE)?;
                self.eval(body, env, li)
            }
            ExprKind::Projection(s, idx, x) => {
                let sci = self.const_info(s)?;
                let x = self.thunk(x, env, li)?;
                self.push(Val::Proj {
                    x,
                    idx,
                    sci,
                    core: NONE,
                })
            }
            ExprKind::Natural(bytes) => {
                let lit = parse_nat(bytes, self.b, &mut self.reserved)?;
                self.nat(lit)
            }
            ExprKind::String(_) => self.push(Val::Str(e)),
            ExprKind::ByteArray(bytes) => self.expand_bytes(bytes),
            _ => no(),
        }
    }
    // Each suffix fits one neutral sequence. A longer prefix is itself an
    // application in the same source environment. Evaluate it through the
    // ordinary exact memo before preparing the suffix, in argument order.
    fn small_application(&mut self, first_f: ExprId, first_a: ExprId, env: u32, li: u32) -> R<u32> {
        let mut slots = [0u32; 8];
        let mut start = slots.len() - 1;
        slots[start] = first_a.slot();
        let mut head = first_f;
        let f = loop {
            let node = self.exprs.get(head, self.b)?;
            if start == 0 {
                break self.eval_node(node, env, li)?;
            }
            let Some((function, argument)) = node.application_operands(self.b) else {
                break self.eval_head(node, env, li)?;
            };
            start -= 1;
            slots[start] = argument.slot();
            head = function;
        };
        let args = &mut slots[start..];
        for slot in args.iter_mut() {
            *slot = self.thunk(ExprId::from_stored_original(*slot), env, li)?;
        }
        // Evaluation has already forced f. A neutral value cannot
        // change while its arguments are built. Apply the whole
        // short spine in one operation, with the same span charge
        // and ordered result identities as apply_many.
        self.application_span(args.len() as u64 + 1)?;
        let (head, prev) = match self.vals[f as usize] {
            Val::Const { ci, li, spine, .. } => (NeutralHead::Constant(ci, li), spine),
            Val::Local { id, spine } => (NeutralHead::Local(id), spine),
            _ => return self.apply_admitted(f, args),
        };
        self.append_neutral(f, head, prev, args)
    }

    #[inline(never)]
    fn eval_other_head(&mut self, node: Expression<'w>, env: u32, li: u32) -> R<u32> {
        debug_assert!(
            !node.is_application() && node.bound_index().is_none() && node.leaf_lookups().is_none()
        );
        let li = self.evaluation_instance(node, li);
        let kind = node.kind(self.exprs, self.levels, self.b)?;
        self.eval_memoized(node, env, li, kind)
    }
    pub(super) fn byte_symbols(&mut self) -> R<[NameId; 7]> {
        self.env
            .byte_symbols(self.before, self.formation, self.names, self.b)?
            .ok_or(KErr::Abort)
    }

    /// The exact checked closure fixes every constructor, its
    /// universe arguments, and UInt8.ofNat : Nat → UInt8. No observer
    /// result is assumed. Evaluation is delayed by thunk_general and
    /// memoized by the ordinary source memo. Only this expansion shares
    /// element applications, keyed exactly by their closed byte value.
    #[inline(never)]
    fn expand_bytes(&mut self, bytes: &[u8]) -> R<u32> {
        let [_, uint, convert, nil, cons, array, wrap] = self.byte_symbols()?;
        let ty_ci = self.const_info(uint)?;
        let of_nat = self.const_info(convert)?;
        let nil = self.const_info(nil)?;
        let cons = self.const_info(cons)?;
        let array = self.const_info(array)?;
        let wrap = self.const_info(wrap)?;
        self.b.charge_work(256 + bytes.len() as u64)?;
        let zero = self.canon_level(LevelId::ZERO)?;
        let nil_li = self.intern_li(nil, &[zero])?;
        let cons_li = self.intern_li(cons, &[zero])?;
        let array_li = self.intern_li(array, &[zero])?;
        let ty = self.push(Val::constant(ty_ci, 0, 0))?;
        let type_arg = self.cell(0, ty, 0)?;
        let mut tail = self.push(Val::constant(nil, nil_li, type_arg))?;
        let mut elements = [NONE; 256];
        for &byte in bytes.iter().rev() {
            self.step()?;
            let element = &mut elements[usize::from(byte)];
            if *element == NONE {
                let lit = self.nat(NatLit::Small(u64::from(byte)))?;
                let spine = self.cell(0, lit, 0)?;
                *element = self.push(Val::constant(of_nat, 0, spine))?;
            }
            let head = self.cell(type_arg, *element, 0)?;
            let spine = self.cell(head, tail, 0)?;
            tail = self.push(Val::constant(cons, cons_li, spine))?;
        }
        let spine = self.cell(type_arg, tail, 0)?;
        let field = self.push(Val::constant(array, array_li, spine))?;
        let spine = self.cell(0, field, 0)?;
        self.push(Val::constant(wrap, 0, spine))
    }

    /// Resolve the committed expansion interface for this exact frontier.
    /// The graph uses the same literal node for strings and large naturals.
    pub(super) fn string_expansion(&mut self, e: ExprId) -> R<Option<StringExpansion<'w>>> {
        let bytes = match self
            .exprs
            .get(e, self.b)?
            .kind(self.exprs, self.levels, self.b)?
        {
            ExprKind::String(bytes) => bytes,
            ExprKind::Natural(_) => return Ok(None),
            _ => return no(),
        };
        let env = self.env;
        let Some([char_n, of_nat_n, nil_n, cons_n, of_list_n]) = env.string_symbols(
            self.before,
            self.formation,
            self.expression_end,
            self.exprs,
            self.levels,
            self.b,
        )?
        else {
            return no();
        };
        self.b.charge_work(2 * bytes.len() as u64 + 32)?;
        let Ok(text) = std::str::from_utf8(bytes) else {
            return no();
        };

        let (char_ci, of_nat_ci, nil_ci, cons_ci, of_list_ci) = (
            self.const_info(char_n)?,
            self.const_info(of_nat_n)?,
            self.const_info(nil_n)?,
            self.const_info(cons_n)?,
            self.const_info(of_list_n)?,
        );
        let zero = self.canon_level(LevelId::ZERO)?;
        let list_li_nil = self.intern_li(nil_ci, &[zero])?;
        let list_li_cons = self.intern_li(cons_ci, &[zero])?;
        Ok(Some((
            text,
            [
                (char_ci, 0),
                (of_nat_ci, 0),
                (nil_ci, list_li_nil),
                (cons_ci, list_li_cons),
                (of_list_ci, 0),
            ],
        )))
    }

    /// Expand a string literal to `String.ofList [Char.ofNat c₁, …]`.
    pub(super) fn expand_str(&mut self, e: ExprId) -> R<u32> {
        if let Some(&v) = cache_get!(StrExpansion, self.str_expansion, &e.slot()) {
            return Ok(v);
        }
        let Some((text, [ty, of_nat, nil, cons, of_list])) = self.string_expansion(e)? else {
            return no();
        };
        let head = |(ci, li), spine| Val::constant(ci, li, spine);
        let char_ty = self.push(head(ty, 0))?;
        let nil_spine = self.cell(0, char_ty, 0)?;
        let mut tail = self.push(head(nil, nil_spine))?;
        for c in text.chars().rev().map(u32::from) {
            self.step()?;
            let lit = self.nat(NatLit::Small(u64::from(c)))?;
            let ch_spine = self.cell(0, lit, 0)?;
            let ch = self.push(head(of_nat, ch_spine))?;
            let s1 = self.cell(0, char_ty, 0)?;
            let s2 = self.cell(s1, ch, 0)?;
            let s3 = self.cell(s2, tail, 0)?;
            tail = self.push(head(cons, s3))?;
        }
        let sp = self.cell(0, tail, 0)?;
        let v = self.push(head(of_list, sp))?;
        cache_map_put!(
            StrExpansion,
            self.b,
            &mut self.reserved,
            &mut self.str_expansion,
            e.slot(),
            v,
        )?;
        Ok(v)
    }
    pub(super) fn str_type(&mut self) -> R<u32> {
        let env = self.env;
        let Some(t) = env.string_type(
            self.before,
            self.formation,
            self.expression_end,
            self.exprs,
            self.levels,
            self.b,
        )?
        else {
            return no();
        };
        self.eval(t, 0, 0)
    }
    /// Apply `f` to several arguments, peeling consecutive lambdas into one
    /// environment extension instead of building a closure per beta step.
    pub(super) fn apply_many(&mut self, f: u32, args: &[u32]) -> R<u32> {
        // Admit the known span once, before forcing or mutation.
        // The monotone index covers lambda peeling and remaining-spine loops;
        // nested reductions retain their own independent charges.
        let work = u64::try_from(args.len())
            .map_err(|_| ResourceError::Counter)?
            .checked_add(1)
            .ok_or(ResourceError::Counter)?;
        self.application_span(work)?;
        self.apply_admitted(f, args)
    }

    /// The caller has charged the entire application, including this
    /// suffix, before evaluating the body of any consumed lambdas.
    pub(super) fn apply_admitted(&mut self, mut f: u32, args: &[u32]) -> R<u32> {
        let mut i = 0;
        while i < args.len() {
            f = self.force(f)?;
            match self.vals[f as usize] {
                Val::Lam(c) => {
                    let mut env = self.env_push(c.env, args[i], NONE)?;
                    i += 1;
                    let mut body = c.body;
                    while i < args.len() {
                        match self
                            .exprs
                            .get(body, self.b)?
                            .lambda_operands(self.exprs, self.b)?
                        {
                            Some((_, inner)) => {
                                env = self.env_push(env, args[i], NONE)?;
                                i += 1;
                                body = inner;
                            }
                            _ => break,
                        }
                    }
                    f = self.eval(body, env, c.li)?;
                }
                Val::Local { id, spine } => {
                    return self.append_neutral(f, NeutralHead::Local(id), spine, &args[i..]);
                }
                Val::Const { ci, li, spine, .. } => {
                    return self.append_neutral(
                        f,
                        NeutralHead::Constant(ci, li),
                        spine,
                        &args[i..],
                    );
                }
                // Project without unfolding the field: a certified head such
                // as `Nat.sub` must meet its arguments before any delta.
                Val::Proj { x, idx, sci, .. } => {
                    let w = self.proj(x, idx, sci)?;
                    let w = self.force(w)?;
                    // The field may itself be another delayed projection.
                    // This is an additional reduction, not argument-span credit.
                    if matches!(self.vals[w as usize], Val::Proj { .. }) {
                        self.step()?;
                    }
                    f = w;
                }
                _ => return no(),
            }
        }
        Ok(f)
    }
    // f is the forced head with this existing spine. Keep the complete
    // suffix together for sequence interning, even after peeling lambdas.
    #[inline]
    fn append_neutral(
        &mut self,
        f: u32,
        head: NeutralHead,
        mut spine: u32,
        args: &[u32],
    ) -> R<u32> {
        // A miss still appends the whole sequence in one pass. Switching
        // to per-cell interning on a low hit rate would pay a separate
        // lookup and insertion for every new prefix.
        if (2..=8).contains(&args.len()) {
            return self.extend_sequence(f, head, spine, args);
        }
        let (&last, prefix) = args.split_last().ok_or(ResourceError::Invariant)?;
        for &a in prefix {
            spine = self.cell(spine, a, 0)?;
        }
        self.extend_neutral(head, spine, last, 0)
    }

    pub(super) fn apply(&mut self, mut f: u32, a: u32) -> R<u32> {
        f = self.force(f)?;
        loop {
            match self.vals[f as usize] {
                Val::Lam(c) => {
                    let env = self.env_push(c.env, a, NONE)?;
                    return self.eval(c.body, env, c.li);
                }
                Val::Local { id, spine } => {
                    return self.extend_neutral(NeutralHead::Local(id), spine, a, 0);
                }
                Val::Const { ci, li, spine, .. } => {
                    return self.extend_neutral(NeutralHead::Constant(ci, li), spine, a, 0);
                }
                Val::Proj { x, idx, sci, .. } => {
                    // As in apply_many, a reduced field may be another
                    // projection. Iterate rather than consuming Rust stack.
                    let w = self.proj(x, idx, sci)?;
                    f = self.force(w)?;
                    if matches!(self.vals[f as usize], Val::Proj { .. }) {
                        self.step()?;
                    }
                }
                _ => return no(),
            }
        }
    }
    /// Instantiate a binder value (function, Pi type or lambda type) at `a`.
    pub(super) fn instantiate(&mut self, f: u32, a: u32) -> R<u32> {
        let f = self.force(f)?;
        match self.vals[f as usize] {
            Val::Pi(c) => {
                let env = self.env_push(c.env, a, NONE)?;
                self.eval(c.body, env, c.li)
            }
            Val::LamTy(c) => {
                let dom = self.eval(c.dom, c.env, c.li)?;
                let env = self.env_push(c.env, a, dom)?;
                self.infer(c.body, env, c.li, false)
            }
            Val::Arrow { cod, .. } => Ok(cod),
            _ => self.apply(f, a),
        }
    }
    pub(super) fn binder_dom(&mut self, f: u32) -> R<u32> {
        match self.vals[f as usize] {
            Val::Pi(c) | Val::LamTy(c) | Val::Lam(c) => self.eval(c.dom, c.env, c.li),
            Val::Arrow { dom, .. } => Ok(dom),
            _ => no(),
        }
    }
    /// Field `idx` of `xs` when it is already a constructor application of `sci`.
    pub(super) fn ctor_field(&mut self, xs: u32, idx: u32, sci: u32) -> R<Option<u32>> {
        if let Val::Const { ci, spine, .. } = self.vals[xs as usize]
            && let Some((family, _)) = self.const_view(ci)?.ctor()
            && family == self.const_view(sci)?.canon
            && let Some(ind) = self.const_view(sci)?.ind()
        {
            let at = ind.nparams + idx;
            let len = self.cells.get(spine).len;
            if at >= len {
                return Ok(None);
            }
            let mut s = spine;
            for _ in 0..(len - 1 - at) {
                s = self.cells.get(s).prev;
            }
            let c = self.cells.get(s);
            return Ok((c.tag == 0).then_some(c.item));
        }
        Ok(None)
    }
    pub(super) fn proj(&mut self, x: u32, idx: u32, sci: u32) -> R<u32> {
        let mut w = self.whnf(x)?;
        if let Val::Str(e) = self.vals[w as usize] {
            let x = self.expand_str(e)?;
            w = self.whnf(x)?;
        }
        if let Val::Const { ci, spine, .. } = self.vals[w as usize]
            && let Some((family, _)) = self.const_view(ci)?.ctor()
            && family == self.const_view(sci)?.canon
        {
            let Some(ind) = self.const_view(sci)?.ind() else {
                return no();
            };
            // Preserve the full projection-free-spine check. Admit its known
            // passes even when source normalization and scratch capacity are warm.
            self.steps_by(u64::from(self.cells.get(spine).len) + 1)?;
            let args = self.spine_args(spine)?;
            let field = args.get((ind.nparams + idx) as usize).copied();
            self.recycle(args)?;
            return field.map_or_else(no, Ok);
        }
        match self.vals[w as usize] {
            Val::Local { id, spine } => {
                self.extend_neutral(NeutralHead::Local(id), spine, sci, idx + 1)
            }
            Val::Const { ci, li, spine, .. } => {
                self.extend_neutral(NeutralHead::Constant(ci, li), spine, sci, idx + 1)
            }
            _ => no(),
        }
    }

    // The common completion is the owner itself. A changed core can
    // only result from a projection, a recursor or quotient reduction.
    // The latter two cannot unfold a definition. Reuse the fourth word
    // and use a separate state to distinguish its interpretation.
    #[inline(always)]
    pub(super) fn core_result(&self, v: u32) -> u32 {
        let m = self.vals.rows[v as usize].meta;
        if let Some(&result) = m.wide.first() {
            return result;
        }
        if m.moved() {
            match self.vals[v as usize] {
                Val::Proj { core, .. }
                | Val::Const {
                    reduction: core, ..
                } => core,
                _ => unreachable!(),
            }
        } else if m.head_or_peer & Meta::SELF_CORE == 0 {
            v
        } else {
            NONE
        }
    }

    #[inline]
    pub(super) fn publish_core(&mut self, v: u32, r: u32) -> R<()> {
        let ValueRow { value, meta: m } = &mut self.vals.rows[v as usize];
        if let Some(old) = m.wide.first_mut() {
            *old = r;
        } else if v == r {
            m.head_or_peer &= !Meta::SELF_CORE;
        } else {
            let slot = match value {
                Val::Proj { core, .. }
                | Val::Const {
                    reduction: core, ..
                } => core,
                _ => return Err(ResourceError::Invariant.into()),
            };
            if *slot != NONE && !m.moved() {
                return Err(ResourceError::Invariant.into());
            }
            *slot = r;
            m.head_or_peer &= !Meta::OTHER_CORE;
        }
        Ok(())
    }

    // ---------- weak head normalisation ----------

    pub(super) fn whnf_core(&mut self, v: u32) -> R<u32> {
        let v = self.force(v)?;
        let cached = self.core_result(v);
        cache_event!(CoreHeads, lookup(cached != NONE));
        if cached != NONE {
            return Ok(cached);
        }
        self.enter()?;
        let mut cur = v;
        let r = (|| loop {
            let next = match self.vals[cur as usize] {
                Val::Const { ci, li, spine, .. } => {
                    let info = self.const_view(ci)?;
                    if info.rec().is_some() {
                        self.iota(ci, li, spine)?
                    } else if info.quot().is_some() {
                        self.quot_reduce(ci, spine)?
                    } else {
                        None
                    }
                }
                Val::Proj { x, idx, sci, .. } => {
                    let xs = self.whnf_core(x)?;
                    self.ctor_field(xs, idx, sci)?
                }
                _ => None,
            };
            let Some(next) = next else {
                break Ok::<u32, KErr>(cur);
            };
            cur = self.force(next)?;
            // Continue a chain at a completed core head. Only the
            // original caller publishes a new result after success.
            let cached = self.core_result(cur);
            cache_event!(CoreHeads, lookup(cached != NONE));
            if cached != NONE {
                break Ok(cached);
            }
        })();
        self.leave();
        let r = r?;
        self.publish_core(v, r)?;
        Ok(r)
    }
    pub(super) fn whnf(&mut self, v: u32) -> R<u32> {
        let v = self.force(v)?;
        let cached = self.vals.rows[v as usize].meta.head();
        cache_event!(WeakHeads, lookup(cached != NONE));
        if cached != NONE {
            return Ok(cached);
        }
        self.enter()?;
        let r = (|| -> R<u32> {
            let mut cur = self.whnf_core(v)?;
            let mut first = cur;
            let mut links = 0u64;
            let result = loop {
                cur = if let Some(next) = self.nat_reduce(cur)? {
                    first = self.whnf_core(next)?;
                    links = 0;
                    first
                } else {
                    let value = self.vals[cur as usize];
                    match value {
                        Val::Const { ci, .. } if self.const_view(ci)?.delta().is_some() => {
                            links += 1;
                            self.unfold_value(cur)?
                        }
                        Val::Proj { x, idx, sci, .. } => {
                            let next = self.proj(x, idx, sci)?;
                            first = self.whnf_core(next)?;
                            links = 0;
                            first
                        }
                        _ => break cur,
                    }
                };
                let cached = self.vals.rows[cur as usize].meta.head();
                cache_event!(WeakHeads, lookup(cached != NONE));
                if cached != NONE {
                    break cached;
                }
            };
            // Each successful unfold records its exact, metered successor.
            // Replay only the final uninterrupted run after success. Numeric
            // and projection reductions take other edges and reset the run.
            for _ in 1..links {
                debug_assert!(!self.vals.rows[first as usize].meta.moved());
                let Val::Const {
                    reduction: delta, ..
                } = self.vals[first as usize]
                else {
                    return Err(ResourceError::Invariant.into());
                };
                first = delta;
                self.vals.rows[first as usize].meta.publish_head(result);
            }
            Ok(result)
        })();
        self.leave();
        let r = r?;
        self.vals.rows[v as usize].meta.publish_head(r);
        Ok(r)
    }
    /// Applying a projection of a bound variable substitutes exactly one
    /// argument. Leave the subject suspended and replay the suffix in order.
    fn select_field(&mut self, pattern: Selector, spine: u32) -> R<Option<u32>> {
        let len = self.cells.get(spine).len;
        let Selector::Projection { arity, body } = pattern else {
            return Ok(None);
        };
        if len < arity {
            return Ok(None);
        }
        let ExprKind::Projection(name, idx, subject) =
            self.exprs
                .get(body, self.b)?
                .kind(self.exprs, self.levels, self.b)?
        else {
            return Err(ResourceError::Invariant.into());
        };
        let Some(index) = self
            .exprs
            .get(subject, self.b)?
            .bound_index()
            .filter(|&i| i < arity)
        else {
            return Ok(None);
        };

        // Cells run backwards. Split off the prefix consumed by the lambdas,
        // checking that none of its eliminators is itself a projection.
        self.steps_by(u64::from(len))?;
        let mut split = spine;
        for _ in arity..len {
            split = self.cells.get(split).prev;
        }
        let mut cursor = split;
        let mut x = NONE;
        for i in 0..arity {
            let cell = self.cells.get(cursor);
            if cell.tag != 0 {
                return Ok(None);
            }
            if i == index {
                x = cell.item;
            }
            cursor = cell.prev;
        }
        debug_assert_ne!(x, NONE);
        self.application_span(u64::from(arity) + u64::from(len == arity))?;
        let sci = self.const_info(name)?;
        let field = self.push(Val::Proj {
            x,
            idx,
            sci,
            core: NONE,
        })?;
        if len == arity {
            return Ok(Some(field));
        }
        self.replay_from(field, spine, split).map(Some)
    }

    pub(super) fn unfold(&mut self, ci: u32, li: u32, spine: u32) -> R<u32> {
        let len = self.cells.get(spine).len;
        let shape = self.selector(ci, len)?;
        if let Some(value) = self.select_field(shape, spine)? {
            return Ok(value);
        }
        let body = self.const_body(ci, li)?;
        self.replay(body, spine)
    }
    fn replay(&mut self, acc: u32, spine: u32) -> R<u32> {
        self.replay_from(acc, spine, 0)
    }
    /// Replay the cells strictly after `base` (up to the tip) onto `acc`.
    pub(super) fn replay_from(&mut self, mut acc: u32, spine: u32, base: u32) -> R<u32> {
        // Inspect the entire suffix before acting on it. A projection or
        // overflow needs the original sequence of applications and selections.
        let mut slots = [0; SMALL_SPINE];
        if let Some(args) = self.cells.short_arguments(spine, base, &mut slots) {
            return if args.is_empty() {
                Ok(acc)
            } else {
                self.apply_many(acc, args)
            };
        }
        let mut items = self.spine_items_from(spine, base)?;
        let result = (|| {
            let mut start = 0;
            for at in 0..items.len() {
                // Invariant: unvisited entries are cell IDs; the completed
                // range start..at holds the original raw argument value IDs.
                // Nested application owns no borrow of the scratch pool.
                let c = self.cells.get(items[at]);
                if c.tag == 0 {
                    items[at] = c.item;
                    continue;
                }
                acc = self.apply_many(acc, &items[start..at])?;
                acc = self.proj(acc, c.tag - 1, c.item)?;
                start = at + 1;
            }
            if start < items.len() {
                acc = self.apply_many(acc, &items[start..])?;
            }
            Ok(acc)
        })();
        items.clear();
        self.scratch_finish(result, [items])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};

    #[test]
    fn core_completion_survives_publication_without_hiding_a_peer_collision() {
        let mut budget = Budget::new();
        let names = Names::new(&mut budget).unwrap();
        let mut levels = Levels::new(&mut budget).unwrap();
        let exprs = Expressions::default();
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let env = Environment::default();
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(
            &env,
            &names,
            &exprs,
            &mut levels,
            &mut budget,
            &scope,
            &mut lane,
        );
        k.init().unwrap();
        let h = k.push(Val::Sort(LevelId::ZERO)).unwrap();
        let p = k
            .push(Val::Proj {
                x: h,
                idx: 0,
                sci: 0,
                core: NONE,
            })
            .unwrap();
        let c = k.push(Val::constant(3, 0, 0)).unwrap();
        let d = k.push(Val::constant(4, 0, 0)).unwrap();
        for (id, expected) in [(c, p), (p, h), (d, d)] {
            assert_eq!(k.core_result(id), NONE);
            assert!(k.vals.rows[id as usize].meta.record_pair(0));
            k.publish_core(id, expected).unwrap();
            assert_eq!(k.core_result(id), expected);
            assert!(k.vals.rows[id as usize].meta.pair(0) == PairState::Confirmed);
            assert!(!k.vals.rows[id as usize].meta.record_pair(1));
            assert!(k.vals.rows[id as usize].meta.pair(1) == PairState::Spill);
            assert_eq!(k.core_result(id), expected);
            k.vals.rows[id as usize].meta.publish_head(h);
            assert_eq!(k.core_result(id), expected);
            assert_eq!(k.vals.rows[id as usize].meta.head(), h);
            assert!(k.vals.rows[id as usize].meta.pair(0) == PairState::Spill);
        }
        // A successful recursive reduction may choose a fresh value
        // for the same term. Only the published reduction owns this slot.
        k.publish_core(c, h).unwrap();
        assert_eq!(k.core_result(c), h);
        let ordinary = k
            .push(Val::Const {
                ci: 5,
                li: 0,
                spine: 0,
                reduction: h,
            })
            .unwrap();
        k.publish_core(ordinary, ordinary).unwrap();
        assert_eq!(k.core_result(ordinary), ordinary);
        assert_eq!(k.unfold_value(ordinary).unwrap(), h);
        if Meta::PEER_END > 0 {
            let top = Meta::PEER_END - 1;
            let v = k.push(Val::constant(9, 0, 0)).unwrap();
            k.publish_core(v, p).unwrap();
            let meta = &mut k.vals.rows[v as usize].meta;
            meta.delayed_spill(top);
            assert!(meta.record_pair(top));
            assert_eq!(meta.head(), NONE);
            assert!(meta.pair(top) == PairState::Confirmed);
            meta.publish_head(EnvNode::UNTYPED - 1);
            assert_eq!(meta.head(), EnvNode::UNTYPED - 1);
            assert_eq!(k.core_result(v), p);
        }
        if EXTRA_CORE == 0 {
            assert!(matches!(
                k.unfold_value(c),
                Err(KErr::Resource(ResourceError::Invariant))
            ));
        }
    }

    #[test]
    fn only_a_complete_unfold_chain_can_supply_its_intermediate_heads() {
        let mut budget = Budget::new();
        let names = Names::new(&mut budget).unwrap();
        let mut levels = Levels::new(&mut budget).unwrap();
        let exprs = Expressions::default();
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let env = Environment::default();
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(
            &env,
            &names,
            &exprs,
            &mut levels,
            &mut budget,
            &scope,
            &mut lane,
        );
        k.init().unwrap();
        // Model the graph left by conversion. Each single unfold is
        // known, but nobody has yet requested the final head.
        let head = k.push(Val::Sort(LevelId::ZERO)).unwrap();
        let mut root = head;
        let chain = std::array::from_fn::<_, 16, _>(|ci| {
            let ci = ci as u32;
            k.consts.push(CInfo {
                name: NameId::ANONYMOUS,
                canon: ci,
                ty: None,
                params: Default::default(),
                epoch: 1,
                natop: 1,
                natpred: 1,
                nonproof: u16::MAX,
                body: Body::Plain {
                    value: None,
                    delta: Some((2, ci + 1)),
                    selector: Selector::Other,
                },
            });
            root = k
                .push(Val::Const {
                    ci,
                    li: 0,
                    spine: 0,
                    reduction: root,
                })
                .unwrap();
            root
        });
        // An aborted probe must leave every cached comparison intact.
        for v in chain {
            assert!(k.vals.rows[v as usize].meta.record_pair(head));
        }
        let saved = k.bounds;
        k.limit_total(k.steps + 8);
        assert!(k.whnf(root).is_err());
        assert!(
            chain
                .iter()
                .all(|&v| k.vals.rows[v as usize].meta.head() == NONE)
        );
        assert!(
            chain
                .iter()
                .all(|&v| k.vals.rows[v as usize].meta.pair(head) == PairState::Confirmed)
        );
        assert_eq!(k.depth, 0);
        k.restore_bounds(saved);

        assert_eq!(k.whnf(root).unwrap(), head);
        assert!(
            chain
                .iter()
                .all(|&v| k.vals.rows[v as usize].meta.pair(head) == PairState::Spill)
        );
        let steps = k.steps;
        for v in chain.into_iter().rev() {
            assert_eq!(k.whnf(v).unwrap(), head);
        }
        assert_eq!(k.steps, steps);
    }

    #[test]
    fn strict_and_lazy_requests_share_a_recipe_after_nearby_eviction() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let one = levels
            .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
            .unwrap();
        let mut exprs = Expressions::default();
        let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
        let prop = push(Sort(LevelId::ZERO));
        let ty = push(Sort(one));
        let var = push(Bound(0));
        let id = push(Lambda(NameId::ANONYMOUS, ty, var, Explicit));
        let pi = push(Pi(NameId::ANONYMOUS, ty, var, Explicit));
        let binding = push(Let(NameId::ANONYMOUS, ty, prop, var, false));
        let app = push(App(id, binding));
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let env = Environment::default();
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
        k.init().unwrap();
        let inner = k.thunk(binding, 0, 0).unwrap();
        let outer = k.thunk(app, 0, 0).unwrap();
        for id in [inner, outer] {
            assert!(matches!(k.vals[id as usize], Val::Delayed { .. }));
        }
        // The two entry points share closures. A lazy variable keeps
        // its suspended binding until a strict occurrence demands it.
        let fun = k.thunk(id, 0, 0).unwrap();
        let arrow = k.eval(pi, 0, 0).unwrap();
        assert_ne!(fun, arrow);
        assert_eq!(k.eval(id, 0, 0).unwrap(), fun);
        assert_eq!(k.thunk(pi, 0, 0).unwrap(), arrow);
        let local = k.env_push(0, outer, NONE).unwrap();
        assert_eq!(k.thunk(var, local, 0).unwrap(), outer);
        assert!(matches!(k.vals[outer as usize], Val::Delayed { .. }));
        k.nearby_thunks.fill([NONE; 4]);
        let v = k.eval(app, 0, 0).unwrap();
        assert_eq!(k.eval(var, local, 0).unwrap(), v);
        assert_eq!(v, k.eval(prop, 0, 0).unwrap());
        k.nearby_thunks.fill([NONE; 4]);
        for (source, id) in [(binding, inner), (app, outer)] {
            assert!(matches!(k.vals[id as usize], Val::Ind(t) if t==v));
            assert_eq!(k.thunk(source, 0, 0).unwrap(), id);
            assert_eq!(k.eval(source, 0, 0).unwrap(), v);
        }
    }

    #[test]
    fn later_let_binding_limits_folding_even_after_a_force() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let mut exprs = Expressions::default();
        let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
        let head = push(Bound(0));
        let x = push(Natural(b"3"));
        let y = push(Natural(b"4"));
        let first = push(App(head, x));
        let app = push(App(first, y));
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let env = Environment::default();
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
        k.init().unwrap();

        // Prepare every operand before the suspension. Even if its row could
        // hold the result, a later let can still refer to the original link.
        // The guard runs before looking up the constant's definition.
        let f = k.push(Val::constant(3, 0, 0)).unwrap();
        let env = k.env_push(0, f, NONE).unwrap();
        k.thunk(x, env, 0).unwrap();
        k.thunk(y, env, 0).unwrap();
        let original = k.thunk(app, env, 0).unwrap();
        assert!(matches!(k.vals[original as usize], Val::Delayed { .. }));
        let result = k.force(original).unwrap();
        assert!(matches!(k.vals[result as usize], Val::Const { .. }));

        let alias = k.thunk(app, env, 0).unwrap();
        k.mark_let(alias).unwrap();
        k.limit_total(k.steps);
        assert!(!k.let_fold_allowed(alias).unwrap());
        assert!(k.let_fold_allowed(result).unwrap());
    }

    #[test]
    fn a_suspended_identity_can_use_the_last_two_frames() {
        for full in [false, true] {
            let mut b = Budget::new();
            let names = Names::new(&mut b).unwrap();
            let mut levels = Levels::new(&mut b).unwrap();
            let one = levels
                .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
                .unwrap();
            let mut exprs = Expressions::default();
            let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
            // (fun X : Sort 1 => X) Prop
            let prop = push(Sort(LevelId::ZERO));
            let ty = push(Sort(one));
            let var = push(Bound(0));
            let id = push(Lambda(NameId::ANONYMOUS, ty, var, Explicit));
            let app = push(App(id, prop));
            let scope = Scope {
                formation: None,
                parameters: &[],
                before: 0,
                mode: Mode::Safe,
                expression_end: exprs.len(),
                level_end: levels.len(),
            };
            let env = Environment::default();
            let mut lane = Lane::default();
            let mut k =
                Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
            k.init().unwrap();
            let v = k.thunk(app, 0, 0).unwrap();
            assert!(matches!(k.vals[v as usize], Val::Delayed { .. }));

            // A failed observation must leave the suspension available for retry.
            k.depth = MAX_DEPTH;
            let observe = |k: &mut Kernel<'_, '_, '_>| {
                if full { k.whnf(v) } else { k.whnf_core(v) }
            };
            assert!(matches!(observe(&mut k), Err(KErr::Unsupported)));
            assert_eq!(k.depth, MAX_DEPTH);
            assert!(matches!(k.vals[v as usize], Val::Delayed { .. }));
            assert_eq!(
                (k.core_result(v), k.vals.rows[v as usize].meta.head()),
                (NONE, NONE)
            );

            // Forcing and head reduction can reuse the same two frames.
            k.depth -= 2;
            let result = observe(&mut k).unwrap();
            assert_eq!(k.depth, MAX_DEPTH - 2);
            assert!(matches!(k.vals[result as usize], Val::Sort(l) if l == LevelId::ZERO));
            k.depth = 0;
            assert_eq!(k.whnf_core(v).unwrap(), result);
            assert_eq!(k.whnf(v).unwrap(), result);
        }
    }

    #[test]
    fn a_projected_recipe_can_fail_and_retry_under_a_different_top_binding() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let one = levels
            .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
            .unwrap();
        let mut exprs = Expressions::default();
        let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
        let prop = push(Sort(LevelId::ZERO));
        let ty = push(Sort(one));
        let var = push(Bound(0));
        let id = push(Lambda(NameId::ANONYMOUS, ty, var, Explicit));

        let skipped = push(Bound(1));
        let app = push(App(id, skipped));
        let last = push(Bound(31));
        let last_app = push(App(id, last));
        let beyond = push(Bound(32));
        let wide_app = push(App(id, beyond));

        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let env = Environment::default();
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
        k.init().unwrap();

        let p = k.eval(prop, 0, 0).unwrap();
        let t = k.eval(ty, 0, 0).unwrap();
        let x = k.fresh_local(t).unwrap();
        let parent = k.env_push(0, p, t).unwrap();
        let other = k.env_push(0, x, t).unwrap();
        let a = k.env_push(parent, p, t).unwrap();
        let b = k.env_push(parent, x, t).unwrap();
        let c = k.env_push(other, p, t).unwrap();
        let v = k.thunk(app, a, 0).unwrap();
        let node = k.exprs.get(app, k.b).unwrap();
        assert!(matches!(k.vals[v as usize], Val::Delayed { .. }));
        assert_eq!(k.nearby(node, b, 0), Ok(v));
        assert!(k.nearby(node, b, 1).is_err());
        assert!(k.nearby(node, c, 0).is_err());
        k.depth = MAX_DEPTH;
        assert!(matches!(k.eval(app, b, 0), Err(KErr::Unsupported)));
        assert!(matches!(k.vals[v as usize], Val::Delayed { .. }));
        assert_eq!(k.depth, MAX_DEPTH);
        k.depth = 0;
        assert_eq!(k.eval(app, b, 0).unwrap(), p);
        assert!(matches!(k.vals[v as usize], Val::Ind(y) if y == p));
        assert_eq!(k.eval(app, a, 0).unwrap(), p);
        assert_eq!(k.eval(app, c, 0).unwrap(), x);

        // A difference at the highest representable position must count.
        // Beyond it, even agreeing values need the full environment key.
        let (mut left, mut right) = (parent, other);
        for _ in 0..31 {
            left = k.env_push(left, p, t).unwrap();
            right = k.env_push(right, p, t).unwrap();
        }
        let last = k.exprs.get(last_app, k.b).unwrap();
        assert_eq!(last.plain_binding_mask(), Some(1 << 31));
        assert!(!k.same_bindings(last, left, right));
        let reads = 1 | (1 << 31);
        assert!(!k.ready_function_bindings(0, reads).unwrap());
        assert!(!k.ready_function_bindings(parent, reads).unwrap());
        // Evict the direct entry on each transition. Only bit 31 is
        // selected. Different younger values must share a recipe and a
        // different value at the selected position needs its own result.
        let mut changed_suffix = parent;
        for _ in 0..31 {
            changed_suffix = k.env_push(changed_suffix, x, t).unwrap();
        }
        let delayed = k.thunk(last_app, left, 0).unwrap();
        k.nearby_thunks.fill([NONE; 4]);
        assert_eq!(k.thunk(last_app, changed_suffix, 0).unwrap(), delayed);
        k.nearby_thunks.fill([NONE; 4]);
        assert_ne!(k.thunk(last_app, right, 0).unwrap(), delayed);
        k.nearby_thunks.fill([NONE; 4]);
        assert_eq!(k.eval(last_app, changed_suffix, 0).unwrap(), p);
        k.nearby_thunks.fill([NONE; 4]);
        assert_eq!(k.eval(last_app, right, 0).unwrap(), x);

        let wide = k.exprs.get(wide_app, k.b).unwrap();
        assert_eq!(wide.plain_binding_mask(), None);
        let one = k.env_push(left, p, t).unwrap();
        let two = k.env_push(left, x, t).unwrap();
        assert!(!k.same_bindings(wide, one, two));
    }

    #[test]
    fn binding_prefix_extends_in_order_and_discards_an_old_tail() {
        let mut rows = vec![EnvNode {
            parent: 0,
            val: NONE,
            annotation: NONE,
        }];
        for i in 0..32 {
            rows.push(EnvNode {
                parent: i,
                val: i + 100,
                annotation: NONE,
            });
        }
        let mut prefix = Bindings::default();
        for (env, mask) in [
            (32, 0b101u32),
            (32, 0b110),
            (32, 1 << 31 | 1),
            (32, u32::MAX),
            (32, 0b1011),
            (3, 0b100),
            (3, 0b11001),
            (0, 0b110),
            (32, 0b1000),
        ] {
            let mut expected = 0u32;
            let mut cursor = env;
            let mut bits = mask;
            while bits != 0 {
                let entry = rows[cursor as usize];
                if bits & 1 != 0 {
                    expected = expected.wrapping_mul(0x9e37_79b1) ^ entry.val;
                }
                cursor = entry.parent;
                bits >>= 1;
            }
            let previous = if prefix.owner == env { prefix.count } else { 0 };
            let retained = previous.max(u32::BITS - mask.leading_zeros());
            assert_eq!(prefix.project(&rows, env, mask), expected);
            assert_eq!(prefix.owner, env);
            assert_eq!(prefix.count, retained);
            // This fixture's environment IDs equal their depths.
            assert_eq!(prefix.rest, env.saturating_sub(retained));
        }
    }

    #[test]
    fn bound_reads_charge_the_walk_and_reject_the_empty_environment() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let mut exprs = Expressions::default();
        let prop = exprs
            .append(Sort(LevelId::ZERO), &levels, &names, &mut b)
            .unwrap();
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let env = Environment::default();
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
        k.init().unwrap();
        let t = k.eval(prop, 0, 0).unwrap();
        let outer = k.env_push(0, t, NONE).unwrap();
        let v = k.fresh_local(t).unwrap();
        let inner = k.env_push(outer, v, NONE).unwrap();
        // The shorter request can reuse a longer prefix. After switching
        // owners, even a valid slot in the old tail is out of scope.
        for (owner, mask) in [(inner, 0b100), (inner, 1), (outer, 1)] {
            k.bindings.project(&k.envs, owner, mask);
            for scope in [inner, outer, 0] {
                for index in 0..=2 {
                    let start = k.steps;
                    let direct = k.env_at(scope, index);
                    let charged = k.steps - start;
                    let start = k.steps;
                    let cached = k.bound_value(scope, index);
                    assert_eq!(k.steps - start, charged);
                    assert_eq!(charged, u64::from(index) + 1);
                    match direct {
                        Ok(node) => assert_eq!(cached.unwrap(), node.val),
                        Err(KErr::Unsupported) => assert!(matches!(cached, Err(KErr::Unsupported))),
                        _ => panic!("unexpected error in env_at"),
                    }
                }
            }
        }
    }

    #[test]
    fn distant_reads_ignore_only_unchanged_or_unread_bindings() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let mut exprs = Expressions::default();
        let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
        let prop = push(Sort(LevelId::ZERO));
        let top = push(Bound(0));
        let low = push(Bound(256));
        let mid = push(Bound(257));
        let high = push(Bound(258));
        let pair = push(App(high, low));
        let many = push(App(pair, mid));
        let missing = push(App(low, top));
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let env = Environment::default();
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
        k.init().unwrap();
        let t = k.eval(prop, 0, 0).unwrap();
        let x = k.fresh_local(t).unwrap();
        let y = k.fresh_local(t).unwrap();
        let short = k.env_push(0, x, t).unwrap();
        let cold = k.thunk(missing, short, 0).unwrap();
        assert!(matches!(k.force(cold), Err(KErr::Unsupported)));
        k.steps_by(EVAL_READ_MIN_STEPS).unwrap();
        let mut p = 0;
        for _ in 0..259 {
            p = k.env_push(p, x, t).unwrap();
        }
        // Even a numerically large ID may describe a very short branch.
        let one = k.env_push(0, y, t).unwrap();
        let hot = k.thunk(missing, one, 0).unwrap();
        assert!(matches!(k.force(hot), Err(KErr::Unsupported)));
        let mut results = Vec::new();
        for changed in [None, Some(0), Some(256), Some(257), Some(258)] {
            let mut s = 0;
            for i in (0..=258).rev() {
                s = k
                    .env_push(s, if changed == Some(i) { y } else { x }, t)
                    .unwrap();
            }
            k.nearby_thunks.fill([NONE; 4]);
            let a = k.thunk(pair, s, 0).unwrap();
            let c = k.thunk(many, s, 0).unwrap();
            results.push((a, c));
        }
        assert_eq!(results[0], results[1]);
        assert_eq!(results[0].0, results[3].0);
        assert_ne!(results[0].1, results[3].1);
        for i in [2, 4] {
            assert_ne!(results[0].0, results[i].0);
            assert_ne!(results[0].1, results[i].1);
        }
        for (a, c) in results {
            k.force(a).unwrap();
            k.force(c).unwrap();
        }
    }

    #[test]
    fn strict_memo_hits_evaluate_the_original_capture() {
        for level in [32, 128, 255, 256, 512] {
            let mut b = Budget::new();
            let names = Names::new(&mut b).unwrap();
            let mut levels = Levels::new(&mut b).unwrap();
            let mut exprs = Expressions::default();
            let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
            let prop = push(Sort(LevelId::ZERO));
            let head = push(Bound(level));
            // The lambda reads the second value, never the newest one.
            let x = push(Bound(2));
            let arg = push(Lambda(NameId::ANONYMOUS, prop, x, Explicit));
            let app = push(App(head, arg));
            let scope = Scope {
                formation: None,
                parameters: &[],
                before: 0,
                mode: Mode::Safe,
                expression_end: exprs.len(),
                level_end: levels.len(),
            };
            let env = Environment::default();
            let mut lane = Lane::default();
            let mut k =
                Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
            k.init().unwrap();
            let t = k.eval(prop, 0, 0).unwrap();
            let x = k.fresh_local(t).unwrap();
            let arrow = k.push(Val::Arrow { dom: t, cod: t }).unwrap();
            let ty = k.push(Val::Arrow { dom: arrow, cod: t }).unwrap();
            let f = k.fresh_local(ty).unwrap();
            let mut shared = k.env_push(0, f, ty).unwrap();
            for _ in 1..level {
                shared = k.env_push(shared, x, t).unwrap();
            }
            let first = k.env_push(shared, x, t).unwrap();
            k.steps_by(4096).unwrap();
            let thunk = k.thunk(app, first, 0).unwrap();
            assert!(matches!(k.vals[thunk as usize], Val::Delayed { .. }));
            // The original suspension is itself an unused binding at this
            // call. Exercise the full memo even for short binding masks.
            k.nearby_thunks.fill([NONE; 4]);
            let sibling = k.env_push(shared, thunk, t).unwrap();
            let v = k.eval(app, sibling, 0).unwrap();
            let Val::Local { spine, .. } = k.vals[v as usize] else {
                panic!()
            };
            let Val::Lam(c) = k.vals[k.cells.get(spine).item as usize] else {
                panic!()
            };
            let linked = matches!(k.vals[thunk as usize],Val::Ind(r) if r==v);
            let captured = k.env_at(c.env, 0).unwrap().val;
            assert!(
                !linked || captured != thunk,
                "self-capture at level {level}"
            );
            let w = k.force(thunk).unwrap();
            assert!(k.defeq(v, w).unwrap());
            k.check_expr(app, t, sibling).unwrap();
        }
    }

    #[test]
    fn source_digest_collision_cannot_choose_the_returned_local() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let mut exprs = Expressions::default();
        let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
        let prop = push(Sort(LevelId::ZERO));
        // A five-argument function selects its first argument. Apply
        // it to five different variables in the surrounding context.
        let mut app = push(Bound(4));
        for _ in 0..5 {
            app = push(Lambda(NameId::ANONYMOUS, prop, app, Explicit));
        }
        for index in 0..5 {
            let arg = push(Bound(index));
            app = push(App(app, arg));
        }
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let env = Environment::default();
        let mut lane = Lane::default();
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
        k.init().unwrap();
        let t = k.eval(prop, 0, 0).unwrap();
        while k.vals.len() < 64 {
            k.fresh_local(t).unwrap();
        }

        // The two digests differ by exactly the marker bit. The first
        // answer must survive a collision with the second, in both orders.
        let left = [55, 56, 28, 31, 20];
        let right = [63, 57, 44, 12, 30];
        for ids in [left, right, left] {
            let mut scope = 0;
            for id in ids.into_iter().rev() {
                scope = k.env_push(scope, id, t).unwrap();
            }
            k.nearby_thunks.fill([NONE; 4]);
            assert_eq!(k.eval(app, scope, 0).unwrap(), ids[0]);
        }
    }
}
