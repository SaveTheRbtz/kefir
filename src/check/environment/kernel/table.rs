//! Charged growth of evaluator vectors and maps.

use super::*;

pub(super) fn alloc_failed() -> KErr {
    KErr::Resource(ResourceError::Allocation)
}
/// Reserve `bytes` of storage before the allocator is entered.
pub(super) fn charge_bytes(b: &mut Budget, reserved: &mut u64, bytes: usize) -> R<()> {
    let bytes = u64::try_from(bytes).map_err(|_| KErr::Resource(ResourceError::Counter))?;
    b.reserve(bytes)?;
    *reserved += bytes;
    Ok(())
}
/// Logical capacity of a store holding `n` elements.
pub(super) fn logical(n: usize) -> usize {
    n.max(4).next_power_of_two()
}
/// Popping or clearing scratch leaves its allocation charged. Only grow
/// the reservation when the backing store actually grows.
#[inline]
pub(super) fn room<T: crate::resource::charged::Charged>(
    b: &mut Budget,
    reserved: &mut u64,
    v: &mut Vec<T>,
    extra: usize,
) -> R<()> {
    if extra > v.capacity() - v.len() {
        let next = logical(v.len() + extra);
        charge_bytes(
            b,
            reserved,
            (next - v.capacity()) * crate::resource::charged::bytes::<T>(),
        )?;
        v.try_reserve_exact(next - v.len())
            .map_err(|_| alloc_failed())?;
    }
    Ok(())
}

/// Include control bytes and a group of slack.
pub(super) fn map_bytes<T: crate::resource::charged::Charged>(capacity: usize) -> usize {
    if capacity == 0 {
        return 0;
    }
    capacity.next_power_of_two() * (crate::resource::charged::bytes::<T>() + 1) + 16
}

/// Only a full table can allocate. Reserve the replacement while the old
/// buckets are still live.
pub(super) fn map_put<K: std::hash::Hash + Eq, V>(
    b: &mut Budget,
    reserved: &mut u64,
    m: &mut Map<K, V>,
    k: K,
    v: V,
) -> R<()>
where
    (K, V): crate::resource::charged::Charged,
{
    let n = m.len();
    if n == m.capacity() {
        if let Some(old) = m.get_mut(&k) {
            *old = v;
            return Ok(());
        }
        let next = logical(n + 1);
        charge_bytes(b, reserved, map_bytes::<(K, V)>(2 * next))?;
        m.try_reserve(next - n).map_err(|_| alloc_failed())?;
        if m.capacity().next_power_of_two() != 2 * next {
            return Err(ResourceError::Invariant.into());
        }
        if n != 0 {
            let old = map_bytes::<(K, V)>(n) as u64;
            b.release(old)?;
            *reserved -= old;
        }
    }
    m.insert(k, v);
    Ok(())
}

#[cfg(test)]
#[test]
fn a_refused_resize_preserves_the_source_index_and_its_charge() {
    let mut b = Budget::with_limit(4096);
    let mut reserved = 0;
    let mut source = Map::default();
    let key = |i| (ExprId::from_stored_original(i), 0, NONE);
    let mut next = 0;
    while source.is_empty() || source.len() < source.capacity() {
        map_put(&mut b, &mut reserved, &mut source, key(next), next).unwrap();
        next += 1;
    }
    // The difference fits, but both tables must fit during the resize.
    let before = reserved;
    let hold = b.remaining_storage() - before;
    b.reserve(hold).unwrap();
    assert!(matches!(
        map_put(&mut b, &mut reserved, &mut source, key(next), next),
        Err(KErr::Resource(ResourceError::Storage))
    ));
    assert_eq!(reserved, before);
    b.release(hold).unwrap();
    map_put(&mut b, &mut reserved, &mut source, key(next), next).unwrap();
    assert_eq!(b.snapshot().live_capacity_bytes, reserved);
    for i in 0..=next {
        assert_eq!(source[&key(i)], i);
    }
}
