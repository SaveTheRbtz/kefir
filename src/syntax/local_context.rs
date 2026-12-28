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

    pub(crate) fn expr(self) -> ExprId {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Local {
    id: FreeId,
    ty: ExprId,
    name: NameId,
    annotation: BinderInfo,
}
impl Local {
    pub(crate) fn ty(self) -> ExprId {
        self.ty
    }
    #[cfg(feature = "introspection")]
    pub(crate) fn name(self) -> NameId {
        self.name
    }
    #[cfg(feature = "introspection")]
    pub(crate) fn annotation(self) -> BinderInfo {
        self.annotation
    }
}

/// Generated telescopes contain assumptions only. Let bindings live inside
/// the graph. Popping a binder releases its row but never reuses its ID.
pub(crate) struct LocalContext {
    active: Vec<Local>,
    issued: u32,
}

impl LocalContext {
    pub(crate) fn new(b: &mut Budget) -> Result<Self, ResourceError> {
        b.charge_work(1)?;
        Ok(Self {
            active: Vec::new(),
            issued: 0,
        })
    }

    fn lookup(&self, id: u32) -> Option<Local> {
        // Most telescopes have no holes. After a pop the surviving IDs
        // are still strictly increasing, so binary search is exact.
        if let Some(&row) = self.active.get(id as usize)
            && row.id.slot() == id
        {
            return Some(row);
        }
        self.active
            .binary_search_by_key(&id, |row| row.id.slot())
            .ok()
            .map(|i| self.active[i])
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_get(&self, id: u32) -> Option<Local> {
        self.lookup(id)
    }

    pub(crate) fn get(&self, id: u32, b: &mut Budget) -> Result<Local, ResourceError> {
        b.charge_work(1)?;
        self.lookup(id).ok_or(ResourceError::Invariant)
    }

    pub(crate) fn enter_checked(
        &mut self,
        ty: CheckedTy,
        name: NameId,
        annotation: BinderInfo,
        expressions: &Expressions,
        names: &impl LevelNames,
        b: &mut Budget,
    ) -> Result<FreeId, ResourceError> {
        b.charge_work(1)?;
        names.summary(name, b)?;
        if expressions.get(ty.expr(), b)?.loose_range() != 0 {
            return Err(ResourceError::Invariant);
        }
        self.append(ty.expr(), name, annotation, b)
    }

    fn append(
        &mut self,
        ty: ExprId,
        name: NameId,
        annotation: BinderInfo,
        b: &mut Budget,
    ) -> Result<FreeId, ResourceError> {
        let depth = self.active.len();
        if depth >= CONTEXT_DEPTH {
            return Err(ResourceError::ContextDepth);
        }
        let id = FreeId(self.issued);
        let issued = self.issued.checked_add(1).ok_or(ResourceError::Storage)?;
        b.grow_vec(&mut self.active, depth + 1)?;
        self.active.push(Local {
            id,
            ty,
            name,
            annotation,
        });
        self.issued = issued;
        Ok(id)
    }

    pub(crate) fn leave(&mut self, expected: FreeId, b: &mut Budget) -> Result<(), ResourceError> {
        b.charge_work(1)?;
        if self.active.last().map(|row| row.id) != Some(expected) {
            return Err(ResourceError::Invariant);
        }
        self.active.pop();
        Ok(())
    }

    pub(crate) fn retire(self, b: &mut Budget) -> Result<(), ResourceError> {
        let bytes = self
            .active
            .capacity()
            .checked_mul(crate::resource::charged::bytes::<Local>())
            .ok_or(ResourceError::Counter)?;
        drop(self);
        b.release(bytes as u64)
    }
}
crate::resource::charged::charged! {FreeId => 4, Local => 16}

#[cfg(test)]
mod tests {
    use super::*;
    fn bind(c: &mut LocalContext, b: &mut Budget) -> FreeId {
        c.append(
            ExprId::from_stored_original(c.issued),
            NameId::ANONYMOUS,
            BinderInfo::Default,
            b,
        )
        .unwrap()
    }
    #[test]
    fn a_popped_binder_cannot_alias_its_replacement() {
        let b = &mut Budget::new();
        let mut ctx = LocalContext::new(b).unwrap();
        let a = bind(&mut ctx, b);
        let gone = bind(&mut ctx, b);
        assert_eq!(ctx.leave(a, b), Err(ResourceError::Invariant));
        ctx.leave(gone, b).unwrap();
        let next = bind(&mut ctx, b);
        let last = bind(&mut ctx, b);
        assert_eq!(ctx.get(gone.slot(), b), Err(ResourceError::Invariant));
        for id in [a, next, last] {
            assert_eq!(ctx.get(id.slot(), b).unwrap().ty().slot(), id.slot());
        }
        ctx.retire(b).unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, 0);
    }
    #[test]
    fn retired_payload_space_depends_on_depth_only() {
        let b = &mut Budget::new();
        let mut ctx = LocalContext::new(b).unwrap();
        let expired = bind(&mut ctx, b);
        ctx.leave(expired, b).unwrap();
        let cap = ctx.active.capacity();
        for _ in 0..=u16::MAX {
            let id = bind(&mut ctx, b);
            ctx.leave(id, b).unwrap();
        }
        assert_eq!(ctx.active.capacity(), cap);
        for _ in 0..CONTEXT_DEPTH {
            bind(&mut ctx, b);
        }
        assert_eq!(ctx.active.len(), CONTEXT_DEPTH);
        assert_eq!(ctx.get(0, b), Err(ResourceError::Invariant));
        assert_eq!(
            ctx.get(ctx.issued - 1, b).unwrap().ty().slot(),
            ctx.issued - 1
        );
        ctx.retire(b).unwrap();
    }
}
