//! Completed semantic state owned by one validation::State.
//! Original syntax/name origin is the enclosing State's existing caller premise.
//! No TLS, borrowed metadata, ambient parameter slice or private staging escapes.
use super::*;

struct Snapshot {
    raw_imax_rebuild: bool,
    graph: GraphState,
    levels: Vec<crate::syntax::levels::Level>,
    source_level_end: usize,
    source_expression_end: usize,
    before: usize,
    reserved: u64,
}

/// A captured graph becomes visible only after its declaration commits.
/// The snapshot header lives inline with its owner. Only its payload moves
/// between the current attempt and the retained graph's reservation.
#[derive(Default)]
pub(in crate::check::environment) struct Retention {
    slot: Option<Snapshot>,
    published: bool,
}

/// Evaluate every cleanup first. An internal failure dominates a resource
/// decline, matching the existing attempt/session cleanup selection.
pub(in crate::check::environment) fn select_cleanup<const N: usize>(
    results: [Result<(), ResourceError>; N],
) -> Result<(), ResourceError> {
    let errors = results.map(Result::err);
    let selected = errors
        .into_iter()
        .flatten()
        .find(|error| {
            error.failure_report().outcome
                == crate::resource::failure::FailureOutcome::InternalError
        })
        .or_else(|| errors.into_iter().flatten().next());
    selected.map_or(Ok(()), Err)
}

fn retire_snapshot(snapshot: Snapshot, budget: &mut Budget) -> Result<(), ResourceError> {
    let bytes = snapshot.reserved;
    // Each literal has constant-time destruction, including the boxed
    // magnitude and digit buffer of a computed natural. Charge per literal.
    let work = budget.charge_work(snapshot.graph.nats.len() as u64 + 1);
    drop(snapshot);
    let release = budget.release(bytes);
    select_cleanup([work, release])
}

impl Retention {
    pub(in crate::check::environment) fn has_published_graph(&self) -> bool {
        self.published
    }

    pub(in crate::check::environment) fn take_source(&mut self) -> Option<(SourceIndex, u64)> {
        if !self.published {
            return None;
        }
        let s = self.slot.as_mut()?;
        s.graph.dag.take_source(&mut s.reserved)
    }

    pub(super) fn eligible(k: &Kernel<'_, '_, '_>, request: &Request<'_>) -> bool {
        k.quot_types.is_none()
            && k.formation.is_none()
            && k.checked_context.is_none()
            && k.mode == Mode::Safe
            && request.safety == Safety::Safe
            && matches!(request.kind, Kind::Definition | Kind::Theorem)
    }

    /// Called only after session cleanup, publication and checked-count update.
    /// No allocation, charge or other fallible operation follows installation.
    pub(in crate::check::environment) fn publish(&mut self) {
        self.published = self.slot.is_some();
    }

    pub(super) fn restore(&mut self, k: &mut Kernel<'_, '_, '_>) -> R<bool> {
        if k.reserved != 0 || self.published != self.slot.is_some() {
            return Err(ResourceError::Invariant.into());
        }
        self.published = false; // clear before any fallible work or ownership move
        let Some(snapshot) = self.slot.take() else {
            cache_event!(Graph, lookup(false));
            return Ok(false);
        };
        if snapshot.source_expression_end > k.expression_end
            || snapshot.source_level_end > k.level_end
            || snapshot.raw_imax_rebuild != k.levels.has_raw_imax_rebuild()
            || snapshot.before > k.before
            || snapshot.graph.constant_epoch == u32::MAX
        {
            cache_event!(Graph, lookup(false));
            cache_event!(Graph, evict());
            retire_snapshot(snapshot, k.b)?;
            return Ok(false);
        }
        let Snapshot {
            mut graph,
            levels,
            reserved,
            ..
        } = snapshot;
        // The graph owns its generated level handles independently of the
        // decoder. Transfer its charged allocation without copying any rows.
        k.reserved = reserved
            .checked_sub(crate::syntax::levels::Level::allocation_bytes(
                levels.capacity(),
            ))
            .ok_or(ResourceError::Invariant)?;
        k.levels.restore_graph(levels)?;
        // The epoch was checked above. A reused constant must be
        // validated in the new declaration's visibility frontier.
        graph.constant_epoch += 1;
        k.graph = graph;
        cache_event!(Graph, lookup(true));
        // The substitution frontier remains the original source frontier.
        // Restoring generated rows grants no additional input scope.
        Ok(true)
    }

    pub(super) fn capture(&mut self, k: &mut Kernel<'_, '_, '_>) -> R<()> {
        if k.quot_types.is_some() || k.checked_context.is_some() {
            return Ok(());
        }
        if self.slot.is_some() || self.published {
            return Err(ResourceError::Invariant.into());
        }

        let level_bytes = k.levels.graph_bytes();
        // Each worker can park a graph. Divide the session cache allowance
        // across the team, leaving active proofs the full storage budget.
        let limit = crate::resource::profile::CACHE_BYTES_PER_SESSION
            / crate::run::parallelism::team_size() as u64;
        if k.reserved.saturating_add(level_bytes) > limit
            && let Some((index, bytes)) = k.graph.dag.take_source(&mut k.reserved)
        {
            drop(index);
            k.b.release(bytes)?;
        }
        let footprint = k.reserved.saturating_add(level_bytes);
        // Keep room for another working set of this size. A graph that
        // cannot grow alongside its replacement should be retired now.
        if footprint > limit || !k.b.has_storage_headroom(footprint) {
            cache_event!(Graph, capacity_rejection());
            return Ok(());
        }
        k.reserved = k
            .reserved
            .checked_add(level_bytes)
            .ok_or(ResourceError::Counter)?;
        let levels = k.levels.take_graph()?;
        // No semantic operation may use k after this take; only attempt cleanup
        // follows. Every retained reference is original or inside this graph.
        let graph = std::mem::take(&mut k.graph);
        let reserved = std::mem::replace(&mut k.reserved, 0);
        cache_event!(Graph, admit(1, 1, reserved));
        self.slot = Some(Snapshot {
            raw_imax_rebuild: k.levels.has_raw_imax_rebuild(),
            graph,
            levels,
            source_level_end: k.level_end,
            source_expression_end: k.expression_end,
            before: k.before,
            reserved,
        });
        Ok(())
    }

    pub(in crate::check::environment) fn retire(
        &mut self,
        budget: &mut Budget,
    ) -> Result<(), ResourceError> {
        self.published = false;
        if let Some(snapshot) = self.slot.take() {
            retire_snapshot(snapshot, budget)?;
        }
        Ok(())
    }
}

#[test]
fn level_comparisons_expire_with_the_generated_rows() {
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let zero = LevelId::ZERO;
    let one = levels
        .append(LevelKind::Succ(zero), &names, &mut b)
        .unwrap();
    let exprs = Expressions::default();
    let env = Environment::default();
    let scope = Scope {
        formation: None,
        parameters: &[],
        before: env.len(),
        mode: Mode::Safe,
        expression_end: exprs.len(),
        level_end: levels.len(),
    };
    let stack = StackRange::default();
    let mut keep = Retention::default();

    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
    k.levels.start_graph().unwrap();
    k.init().unwrap();
    let generated = k
        .levels
        .append(LevelKind::Max(one, zero), k.names, k.b)
        .unwrap();
    assert!(k.level_eq(generated, one).unwrap());
    assert!(!k.level_eq(generated, zero).unwrap());
    keep.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();

    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
    k.levels.start_graph().unwrap();
    assert!(keep.restore(&mut k).unwrap());
    assert_eq!(k.graph.level_eq.len(), 2);
    assert!(k.level_eq(one, generated).unwrap());
    assert!(!k.level_eq(zero, generated).unwrap());
    keep.capture(&mut k).unwrap();
    drop(k);
    levels.end_graph(&mut b).unwrap();
    keep.publish();
    keep.retire(&mut b).unwrap();

    // The next graph owns the same numerical slot, now denoting zero.
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, stack);
    k.levels.start_graph().unwrap();
    assert!(!keep.restore(&mut k).unwrap());
    k.init().unwrap();
    let other = k
        .levels
        .append(LevelKind::Max(zero, zero), k.names, k.b)
        .unwrap();
    assert_eq!(generated, other);
    assert!(!k.level_eq(one, other).unwrap());
    assert!(k.level_eq(zero, other).unwrap());
}
