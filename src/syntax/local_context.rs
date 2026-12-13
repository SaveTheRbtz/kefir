//! Declaration-local identity and membership, not type validation.
use crate::resource::{Budget, CONTEXT_DEPTH, ResourceError};
use crate::syntax::expressions::{BinderInfo, ExprId, Expressions};
use crate::syntax::levels::{LevelNames, NameId};
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;

/// Monotone within one declaration. Never mix context/declaration origins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FreeId(u32);
impl FreeId {
    pub(crate) fn slot(self) -> u32 {
        self.0
    }
}

/// Rule 2 scoped checkedness certificate for a binder type: the caller
/// established `ty` by a completed checking-mode judgement in the preceding
/// active context and universe scope. The wrapper
/// is handle-sized; construction is the named gateway, so raw `ExprId` no
/// longer reaches the context unchecked (tests use the raw test-only entry).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CheckedTy(ExprId);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<CheckedTy>() == size_of::<ExprId>());
impl CheckedTy {
    /// Trusted construction: minting
    /// requires the zero-sized authority token of the authorizing region.
    /// Token constructors are module-private, so out-of-region minting is a
    /// compile error; `scripts/check_checked_mint_sites.py` holds the
    /// exhaustive production mint list with stale-entry detection.
    pub(crate) fn checked(
        ty: ExprId,
        _authority: crate::check::environment::CheckednessMint,
    ) -> Self {
        Self(ty)
    }

    /// Decode-session authority: the enclosing checked syntax (
    /// `expose_checked`) carries the checkedness inside the
    /// ordinary-session inference machine region.
    pub(crate) fn checked_decode_session(
        ty: ExprId,
        _authority: crate::decode::primitive_decode::ordinary_session::CheckednessMint,
    ) -> Self {
        Self(ty)
    }

    pub(crate) fn expr(self) -> ExprId {
        self.0
    }
}

/// Rule 2 scoped checkedness certificate for a binder value; same contract as
/// `CheckedTy` for the optional `let`/binder value handle.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CheckedVal(ExprId);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<CheckedVal>() == size_of::<ExprId>());
impl CheckedVal {
    /// Trusted construction (same token contract as `CheckedTy`): the
    /// decode-session authority, used by the ordinary-session inference
    /// machine where the enclosing checked syntax carries the value's
    /// checkedness. The environment region mints binder
    /// types only; a future environment-side value mint is a deliberate new
    /// authority decision, not a reuse of this gateway.
    pub(crate) fn checked_decode_session(
        value: ExprId,
        _authority: crate::decode::primitive_decode::ordinary_session::CheckednessMint,
    ) -> Self {
        Self(value)
    }

    pub(crate) fn expr(self) -> ExprId {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub(crate) struct Local {
    ty: ExprId,
    value: ExprId,
    name: NameId,
    annotation: BinderInfo,
    has_value: bool,
    // Zero-based stack position while active.
    depth: u16,
}
const _: () = assert!(CONTEXT_DEPTH <= u16::MAX as usize + 1);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Local>() == 16);
impl Local {
    pub(crate) fn ty(self) -> ExprId {
        self.ty
    }
    pub(crate) fn value(self) -> Option<ExprId> {
        self.has_value.then_some(self.value)
    }
    #[allow(
        dead_code,
        reason = "Retained for component regressions and explicit internal inspection"
    )]
    pub(crate) fn name(self) -> NameId {
        self.name
    }
    #[allow(
        dead_code,
        reason = "Retained for component regressions and explicit internal inspection"
    )]
    pub(crate) fn annotation(self) -> BinderInfo {
        self.annotation
    }
}

/// IDs increase with every entry and never reactivate. Before retirement,
/// ID i names row i. From the first retired ID onwards, keep only active
/// rows, in stack order at the end of entries. Both portions can coexist
/// when a child retires its own suffix before the caller returns.
/// Membership grants no typing or conversion judgment.
pub(crate) struct LocalContext {
    entries: Vec<Local>,
    active: Vec<FreeId>,
    issued: usize,
    packed_from: usize,
}
impl LocalContext {
    // A live binding never changes depth. Popping and reusing the same
    // depth does not reactivate the old ID.
    fn active_slot(&self, id: u32) -> Option<usize> {
        if (id as usize) < self.packed_from {
            let depth = self.entries.get(id as usize)?.depth;
            return (self.active.get(depth as usize) == Some(&FreeId(id))).then_some(id as usize);
        }
        // At most CONTEXT_DEPTH IDs, independent of how many have retired.
        let depth = self.active.binary_search_by_key(&id, |id| id.slot()).ok()?;
        Some(self.entries.len() - (self.active.len() - depth))
    }

    // At a known active depth no search or membership check is needed.
    fn slot_at(&self, depth: usize) -> usize {
        let id = self.active[depth].slot() as usize;
        if id < self.packed_from {
            id
        } else {
            self.entries.len() - (self.active.len() - depth)
        }
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_get(&self, id: u32) -> Option<(Local, bool)> {
        let slot = self.active_slot(id);
        if (id as usize) < self.packed_from {
            Some((*self.entries.get(id as usize)?, slot.is_some()))
        } else {
            Some((self.entries[slot?], true))
        }
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_len(&self) -> usize {
        self.issued
    }

    pub(crate) fn new(b: &mut Budget) -> Result<Self, ResourceError> {
        // Prepay both vector releases.
        b.charge_work(2)?;
        Ok(Self {
            entries: Vec::new(),
            active: Vec::new(),
            issued: 0,
            packed_from: usize::MAX,
        })
    }
    /// Exact active-stack identity within this context owner. IDs are never
    /// reused or reactivated, so an equal top implies the same immutable stack.
    /// Zero names empty; an exhausted sentinel range disables memo admission.
    pub(crate) fn cache_identity(&self) -> Option<u32> {
        self.active
            .last()
            .map_or(Some(0), |id| id.slot().checked_add(1))
    }

    pub(crate) fn depth(&self) -> usize {
        self.active.len()
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.issued
    }

    // When an outer owner retires from an earlier mark, slide its live
    // suffix down in increasing order. The write cursor never passes
    // an unread row. Later pops and pushes maintain this layout.
    fn pack_since(&mut self, mark: usize) {
        if mark >= self.issued || mark >= self.packed_from {
            return;
        }
        let first = self
            .active
            .partition_point(|id| (id.slot() as usize) < mark);
        for i in first..self.active.len() {
            let old = self.slot_at(i);
            let next = mark + (i - first);
            debug_assert!(next <= old);
            self.entries[next] = self.entries[old];
        }
        self.entries.truncate(mark + (self.active.len() - first));
        self.packed_from = mark;
    }

    pub(crate) fn visit_active_since(
        &mut self,
        mark: usize,
        start: usize,
        visit: &mut dyn FnMut(&mut ExprId),
    ) {
        self.pack_since(mark);
        // The active suffix after this mark is now contiguous, even
        // if a previous collection started at a lower ID.
        for (&id, local) in self.active.iter().rev().zip(self.entries.iter_mut().rev()) {
            if (id.slot() as usize) < mark {
                break;
            }
            // Local types often come from the immutable prefix.
            if local.ty.slot() as usize >= start {
                visit(&mut local.ty);
            }
            if local.value.slot() as usize >= start {
                visit(&mut local.value);
            }
        }
    }

    /// All child owners/caches have retired and the original active stack has
    /// been restored. No reference to a departed payload may escape.
    /// Increasing active IDs prove this whole appended suffix inactive without
    /// a second per-entry validation pass. No ID is recycled.
    pub(crate) fn retire_inactive_since(
        &mut self,
        mark: usize,
        depth: usize,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        if mark > self.issued
            || self.depth() != depth
            || self
                .active
                .last()
                .is_some_and(|id| id.slot() as usize >= mark)
        {
            return Err(ResourceError::Invariant);
        }
        b.charge_work(1)?;
        if mark < self.issued && mark < self.packed_from {
            // There are no active IDs in the suffix, so no slide is needed.
            self.entries.truncate(mark);
            self.packed_from = mark;
        }
        Ok(())
    }

    /// Production entry: binder types and, when present, values must present
    /// scoped checkedness certificates — (checked
    /// before the local context is extended; obligations travel with terms).
    /// This routine validates table references and absence of loose indices,
    /// not the certificates' semantic obligations.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enter_checked(
        &mut self,
        ty: CheckedTy,
        value: Option<CheckedVal>,
        name: NameId,
        annotation: BinderInfo,
        expressions: &Expressions,
        names: &impl LevelNames,
        b: &mut Budget,
    ) -> Result<FreeId, ResourceError> {
        self.enter_impl(
            ty.expr(),
            value.map(CheckedVal::expr),
            name,
            annotation,
            expressions,
            names,
            b,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn enter_impl(
        &mut self,
        ty: ExprId,
        value: Option<ExprId>,
        name: NameId,
        annotation: BinderInfo,
        expressions: &Expressions,
        names: &impl LevelNames,
        b: &mut Budget,
    ) -> Result<FreeId, ResourceError> {
        b.charge_work(1)?;
        if crate::resource::traced!("local_context.limit", (self.active.len(), CONTEXT_DEPTH), {
            self.active.len() >= CONTEXT_DEPTH
        }) {
            return Err(ResourceError::ContextDepth);
        }
        names.summary(name, b)?;
        if expressions.get(ty, b)?.loose_range() != 0 {
            return Err(ResourceError::Invariant);
        }
        if let Some(value) = value
            && expressions.get(value, b)?.loose_range() != 0
        {
            return Err(ResourceError::Invariant);
        }
        let local = Local {
            ty,
            value: value.unwrap_or(ty),
            name,
            annotation,
            has_value: value.is_some(),
            depth: self.active.len() as u16,
        };
        self.append(local, b)
    }

    fn append(&mut self, local: Local, b: &mut Budget) -> Result<FreeId, ResourceError> {
        let slot = crate::resource::traced!("local_context.slot_limit", self.issued, {
            u32::try_from(self.issued).map_err(|_| ResourceError::Storage)
        })?;
        let count = self.issued.checked_add(1).ok_or(ResourceError::Counter)?;
        let rows = self
            .entries
            .len()
            .checked_add(1)
            .ok_or(ResourceError::Counter)?;
        let depth = self.active.len() + 1;
        b.grow_vec(&mut self.entries, rows)?;
        b.grow_vec(&mut self.active, depth)?;
        // All fallible steps precede publication.
        let id = FreeId(slot);
        self.entries.push(local);
        self.active.push(id);
        self.issued = count;
        Ok(id)
    }

    pub(crate) fn leave(&mut self, expected: FreeId, b: &mut Budget) -> Result<(), ResourceError> {
        b.charge_work(1)?;
        if self.active.last().copied() != Some(expected) {
            return Err(ResourceError::Invariant);
        }
        if expected.slot() as usize >= self.packed_from {
            self.entries.pop();
        }
        self.active.pop();
        Ok(())
    }

    /// Driver-owned checkpoint from an immediate child's entry. Every owner
    /// and cache above that child must retire before this call; no abandoned
    /// handle may subsequently escape. Identities are never recycled. Failure
    /// requires whole-declaration discard, even after a partial unwind.
    pub(crate) fn unwind_to(&mut self, depth: usize, b: &mut Budget) -> Result<(), ResourceError> {
        if depth > self.active.len() {
            return Err(ResourceError::Invariant);
        }
        while self.active.len() > depth {
            let local = *self.active.last().ok_or(ResourceError::Invariant)?;
            self.leave(local, b)?;
        }
        Ok(())
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_is_active(&self, id: u32) -> bool {
        self.active_slot(id).is_some()
    }
    /// Unavailable local identity is an internal scope failure, never evidence
    /// that two terms differ or that a proof is invalid.
    pub(crate) fn get(&self, id: u32, b: &mut Budget) -> Result<Local, ResourceError> {
        b.charge_work(1)?;
        let slot = self.active_slot(id).ok_or(ResourceError::Invariant)?;
        Ok(self.entries[slot])
    }
    /// Release even with active binders after an interrupted declaration. The
    /// caller must discard every free-containing expression and context cache.
    pub(crate) fn retire(self, b: &mut Budget) -> Result<(), ResourceError> {
        let a = release(self.entries, b);
        let c = release(self.active, b);
        a.and(c)
    }
}
fn release<T: Copy + crate::resource::charged::Charged>(
    values: Vec<T>,
    b: &mut Budget,
) -> Result<(), ResourceError> {
    let bytes = values
        .capacity()
        .checked_mul(crate::resource::charged::bytes::<T>())
        .ok_or(ResourceError::Counter)?;
    drop(values);
    b.release(bytes as u64)
}

// Charged sizes (64-bit layout) of this module's stored types.
crate::resource::charged::charged! {
    FreeId => 4,
    Local => 16,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_skips_inactive_history_without_reusing_local_ids() {
        let term = ExprId::from_stored_original;
        let mut ctx = LocalContext {
            entries: (0..6)
                .map(|i| Local {
                    ty: term(50 + i),
                    value: term(60 + i),
                    has_value: true,
                    name: NameId::ANONYMOUS,
                    annotation: BinderInfo::Default,
                    depth: (i / 2) as u16,
                })
                .collect(),
            active: vec![FreeId(0), FreeId(2), FreeId(4)],
            issued: 6,
            packed_from: usize::MAX,
        };
        let mut seen = Vec::new();
        ctx.visit_active_since(2, 53, &mut |id| {
            seen.push(id.slot());
            *id = term(id.slot() - 1);
        });
        assert_eq!(seen, [54, 64, 62]);
        assert_eq!(ctx.cache_identity(), Some(5));
        assert_eq!(ctx.entries[3].ty, term(53));
        assert_eq!(ctx.entries[2].ty, term(52));
        assert_eq!(ctx.entries[2].value(), Some(term(61)));
        assert_eq!(ctx.entry_count(), 6);
        assert_eq!(ctx.entries.len(), 4);
        assert_eq!(ctx.active_slot(0), Some(0));
        assert_eq!(ctx.active_slot(2), Some(2));
        assert_eq!(ctx.active_slot(4), Some(3));
        for id in [1, 3, 5, 6, u32::MAX] {
            assert_eq!(ctx.active_slot(id), None);
        }
        #[cfg(feature = "introspection")]
        {
            assert!(ctx.diagnostic_get(1).is_some());
            assert!(ctx.diagnostic_get(3).is_none());
            assert!(ctx.diagnostic_get(5).is_none());
            assert_eq!(ctx.diagnostic_get(4), Some((ctx.entries[3], true)));
        }
    }
    fn bind(ctx: &mut LocalContext, b: &mut Budget) -> FreeId {
        let term = ExprId::from_stored_original(ctx.entry_count() as u32);
        ctx.append(
            Local {
                ty: term,
                value: term,
                name: NameId::ANONYMOUS,
                annotation: BinderInfo::Default,
                has_value: false,
                depth: ctx.depth() as u16,
            },
            b,
        )
        .unwrap()
    }

    #[test]
    fn older_collection_can_absorb_an_already_packed_suffix() {
        let b = &mut Budget::new();
        let mut ctx = LocalContext::new(b).unwrap();
        let first = bind(&mut ctx, b);
        let old = bind(&mut ctx, b);
        ctx.leave(old, b).unwrap();
        let second = bind(&mut ctx, b);
        let gap = bind(&mut ctx, b);
        ctx.leave(gap, b).unwrap();
        let third = bind(&mut ctx, b);
        ctx.visit_active_since(3, 0, &mut |_| {});
        assert_eq!(ctx.entries.len(), 4);
        let fourth = bind(&mut ctx, b);
        ctx.visit_active_since(1, 0, &mut |_| {});
        assert_eq!(ctx.entries.len(), 4);
        for id in [first, second, third, fourth] {
            assert_eq!(ctx.get(id.slot(), b).unwrap().ty().slot(), id.slot());
        }
        assert_eq!(ctx.leave(old, b), Err(ResourceError::Invariant));
        assert_eq!(
            ctx.retire_inactive_since(3, 4, b),
            Err(ResourceError::Invariant)
        );
        assert_eq!(ctx.cache_identity(), Some(6));
        ctx.unwind_to(1, b).unwrap();
        ctx.retire_inactive_since(1, 1, b).unwrap();
        let next = bind(&mut ctx, b);
        for id in [old, second, gap, third, fourth] {
            assert_eq!(ctx.get(id.slot(), b), Err(ResourceError::Invariant));
        }
        assert_eq!(next.slot(), 6);
        assert_eq!(ctx.get(next.slot(), b).unwrap().ty().slot(), 6);
        ctx.retire(b).unwrap();
    }

    #[test]
    fn retired_payload_space_depends_on_depth_only() {
        let b = &mut Budget::new();
        let mut ctx = LocalContext::new(b).unwrap();
        let expired = bind(&mut ctx, b);
        ctx.leave(expired, b).unwrap();
        ctx.retire_inactive_since(0, 0, b).unwrap();
        let cap = ctx.entries.capacity();
        for _ in 0..=u16::MAX {
            let id = bind(&mut ctx, b);
            ctx.leave(id, b).unwrap();
        }
        assert_eq!(ctx.entries.capacity(), cap);
        for _ in 0..CONTEXT_DEPTH {
            bind(&mut ctx, b);
        }
        assert_eq!(ctx.entry_count(), 2 + u16::MAX as usize + CONTEXT_DEPTH);
        assert_eq!(ctx.entries.len(), CONTEXT_DEPTH);
        assert_eq!(ctx.get(0, b), Err(ResourceError::Invariant));
        assert_eq!(
            ctx.get((ctx.entry_count() - 1) as u32, b).unwrap().depth,
            (CONTEXT_DEPTH - 1) as u16
        );
        ctx.retire(b).unwrap();
    }
}
