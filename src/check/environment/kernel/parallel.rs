//! Run a graph obligation against the parent’s immutable prefix.
use super::*;
pub(super) fn on_prefix(
    env: &Environment,
    scope: &Scope<'_>,
    (names, source, exprs): (&Names, &Levels, &Expressions),
    universes: crate::syntax::levels::OriginalUniverseScope,
    b: &mut Budget,
    uncharged: &mut u64,
    check: impl FnOnce(&mut Kernel<'_, '_, '_>) -> R<()>,
) -> R<()> {
    #[cfg(feature = "cache-stats")]
    let _flush = crate::cache_stats::Worker;
    let anchor = 0u8;
    let mut lane = Lane::default();
    lane.set_stack_base(&anchor);
    let mut levels = Levels::worker();
    levels.advance_original(scope.level_end, source, universes)?;
    levels.start_graph()?;
    if env.stage.is_some() || env.entries.len() != env.len() {
        return Err(ResourceError::Invariant.into());
    }
    let mut k = Kernel::new_in(env, names, exprs, &mut levels, b, scope, &mut lane);
    let result = check(&mut k);
    let pending = k.steps - k.charged;
    let reserved = k.reserved;
    drop(k);
    let charge = b.charge_work(pending);
    let cleanup = select_cleanup([b.release(reserved), levels.end_graph(b)]);
    if charge == Err(ResourceError::Work) {
        // Do not lose the unflushed steps if the worker ran out of its
        // local allowance. The parent admits the sum at the join.
        *uncharged = pending;
    }

    let operation = match result {
        Err(KErr::Resource(e)) => Err(e),
        _ => Ok(()),
    };
    select_cleanup([operation, charge, cleanup])?;
    result
}
