//! Persistent session-local de Bruijn environments, with skew-binary skip links.
//! Origin invariant: handles are used only with their creating caller session.
//! Binding slots are opaque caller-owned values, not reusable local identities.
//! No handle interning or cross-store equivalence is supplied here.
use crate::resource::{Budget, ResourceError};
use std::cell::Cell;
#[cfg(target_pointer_width = "64")]
use std::mem::size_of;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub(crate) struct EnvId(u32);
impl EnvId {
    pub(crate) const EMPTY: Self = Self(0);

    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_slot(self) -> u32 {
        self.0
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) struct BindingId(u32);
impl BindingId {
    pub(crate) fn new(slot: u32) -> Self {
        Self(slot)
    }
    pub(crate) fn slot(self) -> u32 {
        self.0
    }
}
// Myers, An applicative random-access stack (1983). Every extension
// keeps one binding and a parent. Equal leading spans of length 2^k - 1
// combine with the new binding to form the next larger skip. An older
// environment can be extended again without copying either path.
#[derive(Clone, Copy)]
struct Node {
    binding: BindingId,
    parent: EnvId,
    skip: EnvId,
    len: u32,
}

#[derive(Default)]
pub(crate) struct Environment {
    nodes: Vec<Node>,
    failure: Cell<Option<ResourceError>>,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Node>() == 16);

impl Environment {
    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_len(&self, env: EnvId) -> Result<u32, ResourceError> {
        Ok(self.node(env)?.len)
    }

    #[cfg(feature = "introspection")]
    pub(crate) fn diagnostic_lookup(
        &self,
        env: EnvId,
        index: u32,
    ) -> Result<BindingId, ResourceError> {
        self.find(env, index, |_| Ok(()))
    }
    pub(crate) fn new() -> Self {
        Self::default()
    }
    fn begin(&self) -> Result<(), ResourceError> {
        if let Some(error) = self.failure.get() {
            return Err(error);
        }
        // Any unwind leaves the owner unusable, even when its caller catches it.
        self.failure.set(Some(ResourceError::Invariant));
        Ok(())
    }
    fn end<T>(&self, result: Result<T, ResourceError>) -> Result<T, ResourceError> {
        self.failure.set(result.as_ref().err().copied());
        result
    }
    fn node(&self, env: EnvId) -> Result<Node, ResourceError> {
        if env == EnvId::EMPTY {
            return Ok(Node {
                binding: BindingId(0),
                parent: EnvId::EMPTY,
                skip: EnvId::EMPTY,
                len: 0,
            });
        }
        self.nodes
            .get((env.0 - 1) as usize)
            .copied()
            .ok_or(ResourceError::Invariant)
    }

    pub(crate) fn len(&self, env: EnvId) -> Result<u32, ResourceError> {
        self.begin()?;
        self.end(self.node(env).map(|node| node.len))
    }

    pub(crate) fn lookup(
        &self,
        env: EnvId,
        index: u32,
        b: &mut Budget,
    ) -> Result<BindingId, ResourceError> {
        self.begin()?;
        self.end(self.find(env, index, |cost| b.charge_work(cost)))
    }

    fn find(
        &self,
        env: EnvId,
        index: u32,
        mut charge: impl FnMut(u64) -> Result<(), ResourceError>,
    ) -> Result<BindingId, ResourceError> {
        charge(2)?;
        let mut current = self.node(env)?;
        if index >= current.len {
            return Err(ResourceError::Invariant);
        }
        let target = current.len - index;
        while current.len > target {
            charge(2)?;
            let skip = self.node(current.skip)?;
            current = if skip.len >= target {
                skip
            } else {
                self.node(current.parent)?
            };
        }
        Ok(current.binding)
    }

    pub(crate) fn extend(
        &mut self,
        env: EnvId,
        binding: BindingId,
        b: &mut Budget,
    ) -> Result<EnvId, ResourceError> {
        self.begin()?;
        let result = (|| {
            b.charge_work(4)?;
            let parent = self.node(env)?;
            let first = self.node(parent.skip)?;
            let second = self.node(first.skip)?;
            let skip = if parent.len - first.len == first.len - second.len {
                first.skip
            } else {
                env
            };
            let len = parent.len.checked_add(1).ok_or(ResourceError::Counter)?;
            let next = self
                .nodes
                .len()
                .checked_add(1)
                .ok_or(ResourceError::Counter)?;
            let id = EnvId(u32::try_from(next).map_err(|_| ResourceError::Counter)?);
            b.grow_vec(&mut self.nodes, next)?;
            self.nodes.push(Node {
                binding,
                parent: env,
                skip,
                len,
            });
            Ok(id)
        })();
        self.end(result)
    }

    pub(crate) fn binding_count(&self) -> usize {
        self.nodes.len()
    }

    // Only after expiring all memo keys. The parent chain contains
    // every skip target, even when two surviving paths share a tail.
    pub(crate) fn compact(
        &mut self,
        mut roots: impl FnMut(&mut dyn FnMut(&mut EnvId)),
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        use crate::syntax::compact::Marks;
        Marks::with_suffix(1, self.nodes.len() + 1, b, |marks, b| {
            roots(&mut |env| marks.mark(env.0));
            marks.trace(b, |slot, m| {
                m.mark(self.nodes[slot as usize - 1].parent.0);
                Ok(())
            })?;
            marks.slide(&mut self.nodes, 1, |node| {
                node.parent.0 = marks.forward(node.parent.0);
                node.skip.0 = marks.forward(node.skip.0);
            });
            roots(&mut |env| env.0 = marks.forward(env.0));
            Ok(())
        })
    }

    // Visit the physical slot exactly once even if multiple branches
    // share this binding.
    pub(crate) fn visit_bindings(&mut self, mut visit: impl FnMut(&mut u32)) {
        for node in &mut self.nodes {
            visit(&mut node.binding.0);
        }
    }

    pub(crate) fn retire(self, b: &mut Budget) -> Result<(), ResourceError> {
        let failure = self.failure.get();
        let bytes = self.nodes.capacity() * crate::resource::charged::bytes::<Node>();
        drop(self);
        b.release(bytes as u64)?;
        failure.map_or(Ok(()), Err)
    }
}

crate::resource::charged::charged! { Node => 16 }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relocation_keeps_only_shared_ancestors_and_repairs_skips() {
        let mut bindings = Environment::new();
        let mut b = Budget::new();
        let mut path = EnvId::EMPTY;
        for n in 0..127 {
            bindings.extend(path, BindingId(900), &mut b).unwrap();
            path = bindings.extend(path, BindingId(n), &mut b).unwrap();
        }
        let mut left = bindings.extend(path, BindingId(170), &mut b).unwrap();
        bindings.extend(left, BindingId(500), &mut b).unwrap();
        let mut right = bindings.extend(path, BindingId(310), &mut b).unwrap();
        bindings
            .compact(
                |visit| {
                    visit(&mut left);
                    visit(&mut right);
                },
                &mut b,
            )
            .unwrap();
        assert_eq!(bindings.binding_count(), 129);
        for (branch, tag) in [(left, 170), (right, 310)] {
            assert_eq!(bindings.lookup(branch, 0, &mut b).unwrap(), BindingId(tag));
            for i in 1..128 {
                assert_eq!(
                    bindings.lookup(branch, i, &mut b).unwrap(),
                    BindingId(127 - i)
                );
            }
        }
        bindings.compact(|_| {}, &mut b).unwrap();
        assert_eq!(bindings.binding_count(), 0);
        bindings.retire(&mut b).unwrap();
    }

    #[test]
    fn random_access_preserves_branches_and_the_entire_payload() {
        let mut env = Environment::new();
        let mut b = Budget::new();
        let mut path = vec![EnvId::EMPTY];
        for i in 0..=65536u32 {
            let parent = *path.last().unwrap();
            let next = env.extend(parent, BindingId(i), &mut b).unwrap();
            path.push(next);
            if i < 256 || (i + 1).is_power_of_two() || i.is_power_of_two() {
                let other = env.extend(parent, BindingId(u32::MAX), &mut b).unwrap();
                assert_eq!(env.len(next).unwrap(), i + 1);
                assert_eq!(env.lookup(other, 0, &mut b).unwrap().0, u32::MAX);
                for j in 0..=i {
                    assert_eq!(env.lookup(next, j, &mut b).unwrap().0, i - j);
                    if j > 0 {
                        assert_eq!(env.lookup(other, j, &mut b).unwrap().0, i - j);
                    }
                }
            }
        }
        for (length, id) in path.into_iter().enumerate().skip(1) {
            let length = length as u32;
            for j in [
                0,
                length / 2,
                length - 1,
                length.wrapping_mul(0x9e3779b9) % length,
            ] {
                let mut cost = 0u64;
                let value = env
                    .find(id, j, |n| {
                        cost += n;
                        Ok(())
                    })
                    .unwrap();
                assert_eq!(value.0, length - 1 - j);
                assert!(cost <= 6 * u64::from(length.ilog2() + 1));
            }
        }
        env.retire(&mut b).unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, 0);
    }

    #[test]
    fn failure_is_sticky_and_cleanup_releases_nodes() {
        let mut env = Environment::new();
        let mut b = Budget::new();
        let one = env.extend(EnvId::EMPTY, BindingId(1), &mut b).unwrap();
        assert!(matches!(
            env.lookup(one, 1, &mut b),
            Err(ResourceError::Invariant)
        ));
        assert!(env.lookup(one, 0, &mut b).is_err());
        assert!(env.retire(&mut b).is_err());
        assert_eq!(b.snapshot().live_capacity_bytes, 0);
    }
}
