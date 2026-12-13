//! A driver starts before any job can publish to its caller. Compact only
//! in a comparison chain with an optional inference parent, or just after
//! that parent takes a comparison reply. The parent owns every reply handle.
use super::*;

pub(super) struct Region {
    start: usize,
    side: crate::syntax::expressions::Watermark,
    levels: usize,
    next_levels: usize,
    locals: usize,
    pub(super) next: usize,
}

impl Region {
    pub(super) fn new(work: &Working<'_>) -> Self {
        let start = work.expressions.len();
        Self {
            start,
            side: work.expressions.watermark(),
            levels: work.levels.len(),
            next_levels: Expressions::CHUNK,
            locals: work.context.entry_count(),
            next: start.saturating_add(Expressions::CHUNK),
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[cold]
    #[inline(never)]
    pub(super) fn collect(
        &mut self,
        root: &mut Job,
        children: &mut [Job],
        work: &mut Working<'_>,
        templates: &mut crate::check::environment::instantiation::Cache,
        heads: &mut head_cache::Cache,
        plans: &mut crate::syntax::expressions::binding::plan::Cache,
        universes: &mut SharedMemo,
    ) -> Result<(), ResourceError> {
        let before = work.expressions.len();
        self.next = before.saturating_add(Expressions::CHUNK);
        if work.context.entry_count() < self.locals {
            return Err(ResourceError::Invariant);
        }
        work.budget.charge_work(4 * (children.len() as u64 + 1))?;
        // Never move across a suspended normalizer, arithmetic machine, or
        // finite rollback point. Try again after another chunk of progress.
        let first = usize::from(matches!(root.owner, Owner::Inference(_)));
        for job in std::iter::once(&*root).chain(children.iter()).skip(first) {
            let Owner::Comparison(machine) = &job.owner else {
                return Ok(());
            };
            if !machine.can_relocate() {
                return Ok(());
            }
        }
        // Only active entries can be roots. Include the caller's stack
        // in this bound so the cost is independent of retired history.
        // Per active ID allow a slide and two visits to both fields.
        let locals = work.context.depth();
        work.budget.charge_work(5 * locals as u64 + 8)?;
        // Hash keys and values can both contain suffix IDs. Dispose of
        // optional tables before reuse. The structural scratch is unreadable
        // between walks. Universe keys contain only level IDs.
        std::mem::take(templates).retire(&mut work.session.caches, work.budget)?;
        std::mem::take(heads).retire(work)?;
        std::mem::take(plans).retire(&mut work.session.caches, work.budget)?;
        let mut roots = 2 * locals;
        if let Owner::Inference(parent) = &mut root.owner {
            roots += parent.prepare_relocation(&mut work.session.caches, work.budget)?;
        }
        for job in std::iter::once(&mut *root).chain(children.iter_mut()) {
            if let Owner::Comparison(machine) = &mut job.owner {
                roots += machine.prepare_relocation(&mut work.session.caches, work.budget)?;
            }
        }
        work.expressions.retire_region(
            self.side,
            roots,
            |visit| {
                if let Owner::Inference(parent) = &mut root.owner {
                    parent.visit_roots(visit);
                }
                for job in std::iter::once(&mut *root).chain(children.iter_mut()) {
                    if let Owner::Comparison(machine) = &mut job.owner {
                        machine.visit_roots(visit);
                    }
                }
                work.context
                    .visit_active_since(self.locals, self.start, visit);
            },
            work.budget,
        )?;
        let after = work.expressions.len();
        // A small live DAG can still have many roots. Amortize scanning
        // both over new allocations, at least one chunk between attempts.
        let interval = Expressions::CHUNK.max(roots).max(after - self.start);
        self.next = after.saturating_add(interval);
        // Levels grow much more slowly. Rescan surviving term rows only
        // when the accumulated level storage warrants a separate pass.
        let growth = work.levels.len() - self.levels;
        if growth >= self.next_levels && growth >= roots.max(after - self.start) {
            std::mem::take(universes).retire(&mut work.session.caches, work.budget)?;
            work.budget.charge_work(
                4 + 2
                    * (roots as u64
                        + (after - self.start) as u64
                        + work.expressions.list_growth(self.side) as u64),
            )?;
            work.levels.compact_suffix(
                self.levels,
                |map| {
                    if let Owner::Inference(parent) = &mut root.owner {
                        parent.visit_levels(map);
                    }
                    work.expressions.visit_levels(self.side, map)
                },
                work.budget,
            )?;
            let live = work.levels.len() - self.levels;
            self.next_levels = live.saturating_add(
                Expressions::CHUNK
                    .max(live)
                    .max(work.expressions.list_growth(self.side)),
            );
        }
        Ok(())
    }
}
