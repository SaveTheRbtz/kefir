//! Independent judgments of a large declaration. All original syntax
//! belongs to the same frozen frontier. Only a full join can certify it.

use super::*;
#[cfg(test)]
use crate::resource::Snapshot;

// A partition consumes the written annotations and arguments lazily in
// its own scope. Such a computation is conditional on every earlier
// premise, including ones assigned elsewhere. The direction is acyclic:
// binders extend the environment only for their body, and a domain can
// see only arguments to its left. Nothing from a partition is retained.
// The join below is the only place a result can escape.
fn fold(
    ids: std::ops::Range<usize>,
    task: &(impl Fn(usize) -> Option<(u64, u64, Option<bool>)> + Sync),
) -> Option<(u64, u64, Option<bool>)> {
    if ids.len() == 1 {
        return task(ids.start);
    }
    let mid = ids.start + ids.len() / 2;
    let (a, b) =
        crate::run::parallelism::join(|| fold(ids.start..mid, task), || fold(mid..ids.end, task));
    let (work, peak, left) = a?;
    let (more, extra, right) = b?;
    Some((
        work.checked_add(more)?,
        peak.checked_add(extra)?,
        left.zip(right).map(|(a, b)| a && b),
    ))
}

#[derive(Default)]
struct Cost {
    replay: usize,
    hidden: usize,
    sites: usize,
}

// Bits 1 and 2 mark the original visit and cuts, 4 and 8 the overlap
// walk. A second visit uses 16. Only split binders can acquire this bit.
const DISTRIBUTE: u8 = 32;

struct Plan {
    first: u32,
    marks: Vec<u8>,
    visited: usize,
    first_cut: Option<ExprId>,
    multiple_cuts: bool,
    grain: usize,
    workers: usize,
    // Only a rescue plan may distribute the binder premises.
    resized: bool,
}

impl Plan {
    fn split(&self, e: ExprId) -> bool {
        e.slot()
            .checked_sub(self.first)
            .and_then(|i| self.marks.get(i as usize))
            .is_some_and(|mark| mark & 2 != 0)
    }

    // Count new rows once, but propagate cuts through *every* reference to
    // the same subgraph. An older or renumbered child outside the interval
    // remains a whole obligation on its parent. IDs never establish equality.
    fn visit(
        &mut self,
        e: ExprId,
        exprs: &Expressions,
        levels: &Levels,
        b: &mut Budget,
    ) -> Option<bool> {
        let Some(i) = e
            .slot()
            .checked_sub(self.first)
            .map(|i| i as usize)
            .filter(|&i| i < self.marks.len())
        else {
            return Some(false);
        };
        let seen = if self.resized { 16 } else { 1 };
        if self.marks[i] == seen || self.marks[i] == 2 {
            return Some(self.marks[i] == 2);
        }
        b.charge_work(1).ok()?;
        let start = self.visited;
        self.visited += 1;
        let mut child = false;
        for sub in children(e, exprs, levels, b)?.into_iter().flatten() {
            child |= self.visit(sub, exprs, levels, b)?;
        }
        // Count a group only where a cut originates. An inherited cut,
        // including another path into the same DAG, is not a new group.
        let split = child || self.visited - start >= self.grain;
        if split && !child {
            self.multiple_cuts = self.first_cut.replace(e).is_some();
        }
        self.marks[i] = if split { 2 } else { seen };
        Some(split)
    }

    // Never replace a positional plan. Only a complete no-cut pass reaches
    // this retry, so no split bit survives into the second pass. Use another
    // visit mark rather than clearing the interval or allocating a second map.
    fn prepare(
        &mut self,
        root: ExprId,
        exprs: &Expressions,
        levels: &Levels,
        b: &mut Budget,
    ) -> Option<bool> {
        if self.visit(root, exprs, levels, b)? {
            self.select_team(root, exprs, levels, b)?;
            return Some(true);
        }
        let reached = self.visited;
        self.workers = self.workers.min(reached);
        if self.workers < 2 {
            return Some(false);
        }
        // Bound the extra pass by one visit, two overlap walks, one
        // traversal of unvisited rows and a bounded walk of occurrences.
        let work = (self.marks.len() as u64).checked_add(5 * reached as u64 + 1)?;
        if !b.has_work_headroom(work) {
            return Some(false);
        }
        self.resized = true;
        self.grain = reached.div_ceil(self.workers);
        self.visited = 0;
        if !self.visit(root, exprs, levels, b)? || self.visited != reached {
            return Some(false);
        }
        self.select_team(root, exprs, levels, b)?;
        let mut cost = Cost::default();
        if self.workers < 2 || !self.inspect(root, exprs, levels, b, &mut cost)? {
            return Some(false);
        }
        // Every extra lane must have a fresh premise and enough distinct
        // ignored syntax to cover its replay. This bounds structural visits,
        // not the semantic cost of one head or conversion.
        self.workers = self
            .workers
            .min(cost.sites)
            .min(1 + cost.hidden / cost.replay.max(1));
        Some(self.workers > 1)
    }

    // An interval gap alone says nothing about work. Count only syntax in
    // split binder premises missed by the first walk. Each hidden row counts
    // once, even across a diamond or at several binder occurrences.
    fn hidden(
        &mut self,
        e: ExprId,
        exprs: &Expressions,
        levels: &Levels,
        b: &mut Budget,
    ) -> Option<usize> {
        let Some(mark) = e
            .slot()
            .checked_sub(self.first)
            .and_then(|i| self.marks.get_mut(i as usize))
        else {
            return Some(0);
        };
        if *mark != 0 {
            return Some(0);
        }
        b.charge_work(1).ok()?;
        *mark = 1;
        let mut rows = 1;
        let kind = exprs.get(e, b).ok()?.kind(exprs, levels, b).ok()?;
        let mut count = |child| self.hidden(child, exprs, levels, b);
        match kind {
            ExprKind::Lambda(_, d, body, _)
            | ExprKind::Pi(_, d, body, _)
            | ExprKind::App(d, body) => {
                rows += count(d)? + count(body)?;
            }
            ExprKind::Let(_, t, v, body, _) => rows += count(t)? + count(v)? + count(body)?,
            ExprKind::Projection(_, _, child) | ExprKind::MData(_, child) => rows += count(child)?,
            _ => {}
        }
        Some(rows)
    }

    // Part follows occurrences rather than distinct syntax. Count replicated
    // binder extensions and flattened application edges before spawning.
    // Abort once one lane would expand beyond the entire reachable DAG.
    fn inspect(
        &mut self,
        e: ExprId,
        exprs: &Expressions,
        levels: &Levels,
        b: &mut Budget,
        cost: &mut Cost,
    ) -> Option<bool> {
        if !self.split(e) {
            return Some(true);
        }
        let mut head = e;
        loop {
            b.charge_work(1).ok()?;
            let row = exprs.get(head, b).ok()?;
            if let Some((f, a)) = row.application_operands(b) {
                cost.replay += 1;
                if cost.replay > self.visited || !self.inspect(a, exprs, levels, b, cost)? {
                    return Some(false);
                }
                head = f;
                continue;
            }
            if head != e {
                return Some(true);
            }
            let (body, fresh) = match row.kind(exprs, levels, b).ok()? {
                ExprKind::Lambda(_, d, body, _) => (body, self.hidden(d, exprs, levels, b)?),
                ExprKind::Let(_, t, v, body, _) => (
                    body,
                    self.hidden(t, exprs, levels, b)? + self.hidden(v, exprs, levels, b)?,
                ),
                _ => return Some(true),
            };
            cost.replay += 1;
            if cost.replay > self.visited {
                return Some(false);
            }
            cost.hidden += fresh;
            if fresh > 1 {
                self.marks[(e.slot() - self.first) as usize] |= DISTRIBUTE;
                cost.sites += 1;
            }
            return self.inspect(body, exprs, levels, b, cost);
        }
    }

    // A single cut can have a substantial independent sibling. Count rows
    // reached both inside and outside the cut. A diamond confined to either
    // side contributes nothing. The high bits never affect which premises
    // get checked. Each row is visited at most once per side.
    fn overlap(
        &mut self,
        e: ExprId,
        inside: bool,
        exprs: &Expressions,
        levels: &Levels,
        b: &mut Budget,
    ) -> Option<usize> {
        let Some(mark) = e
            .slot()
            .checked_sub(self.first)
            .and_then(|i| self.marks.get_mut(i as usize))
        else {
            return Some(0);
        };
        let inside = inside || self.first_cut == Some(e);
        let bit = if inside { 4 } else { 8 };
        if *mark & bit != 0 {
            return Some(0);
        }
        b.charge_work(1).ok()?;
        let mut shared = usize::from(*mark & (4 | 8) != 0);
        *mark |= bit;
        for sub in children(e, exprs, levels, b)?.into_iter().flatten() {
            shared += self.overlap(sub, inside, exprs, levels, b)?;
        }
        Some(shared)
    }

    fn select_team(
        &mut self,
        root: ExprId,
        exprs: &Expressions,
        levels: &Levels,
        b: &mut Budget,
    ) -> Option<()> {
        if self.first_cut == Some(root) {
            // There is just the root spine (or a binder with one whole body).
            self.workers = 1;
        } else if !self.multiple_cuts {
            let shared = self.overlap(root, false, exprs, levels, b)?;
            // Keep the shared premises on one graph if the two sides
            // combined have less than one grain of independent work.
            if self.visited - shared < self.grain {
                self.workers = 1;
            } else {
                // The source interval also contains rows outside this walk.
                // At a single cut, give each owner one grain of reachable
                // syntax, rounding up for the last partial grain. Every
                // extra owner would have to replay the same split path.
                self.workers = self.workers.min(self.visited.div_ceil(self.grain));
            }
        }
        Some(())
    }

    // Fibonacci hashing spreads neighboring spine ends over the available
    // workers. Repeated occurrences stay on one worker for local cache reuse.
    fn owner(&self, e: ExprId) -> usize {
        let hash = e.slot().wrapping_mul(0x9e37_79b1);
        ((u64::from(hash) * self.workers as u64) >> 32) as usize
    }
}

fn children(
    e: ExprId,
    exprs: &Expressions,
    levels: &Levels,
    b: &mut Budget,
) -> Option<[Option<ExprId>; 2]> {
    Some(match exprs.get(e, b).ok()?.kind(exprs, levels, b).ok()? {
        ExprKind::App(f, a) => [Some(f), Some(a)],
        ExprKind::Lambda(_, _, body, _) | ExprKind::Let(_, _, _, body, _) => [Some(body), None],
        _ => [None, None],
    })
}

pub(in crate::check::environment) fn check_parts(
    env: &Environment,
    request: &Request<'_>,
    scope: &Scope<'_>,
    syntax: (&Names, &Levels, &Expressions),
    previous: u32,
    threads: usize,
    b: &mut Budget,
) -> Option<bool> {
    // Only a previously screened job can reach the partitioned retry.
    if !eligible(request, scope) || !matches!(request.kind, Kind::Theorem | Kind::Definition) {
        return Some(false);
    }
    env.check_scope(scope.before, None, scope.expression_end, scope.level_end)
        .ok()?;
    let body = request.value?;
    let first = previous.max(request.ty.slot().saturating_add(1));
    let Some(width) = body.slot().checked_sub(first) else {
        return Some(false);
    };
    let len = width as usize + 1;
    let workers = threads.min(len);
    if workers < 2 {
        return Some(false);
    }
    let mut plan = Plan {
        first,
        marks: Vec::new(),
        visited: 0,
        first_cut: None,
        multiple_cuts: false,
        grain: len.div_ceil(workers),
        resized: false,
        workers,
    };
    // A positional scan reads each row once, then at most once per
    // overlap side. Reserve room for these charges before planning.
    if !b.has_storage_headroom(len.max(8) as u64) || !b.has_work_headroom(4 * len as u64 + 1) {
        return Some(false);
    }
    b.charge_work(len as u64).ok()?;
    b.grow_vec(&mut plan.marks, len).ok()?;
    plan.marks.resize(len, 0);
    let result = (|| {
        if !plan.prepare(body, syntax.2, syntax.1, b)? {
            return Some(false);
        }
        let workers = plan.workers;
        if !b.has_work_headroom(workers as u64) {
            return Some(false);
        }
        let task = |id| {
            let mut budget = b.worker_budget(workers as u64)?;
            let lane = Part {
                plan: &plan,
                id,
                next: 0,
            };
            let mut uncharged = 0;
            let outcome = lane.run(env, request, scope, syntax, &mut budget, &mut uncharged);
            let snapshot = budget.snapshot();
            Some((
                snapshot.work_charged.checked_add(uncharged)?,
                snapshot.peak_live_capacity_bytes,
                outcome,
            ))
        };
        let (total, peak, complete) = fold(0..workers, &task)?;
        let charge = b.charge_work(total);
        b.reserve(peak).ok()?;
        b.release(peak).ok()?;
        charge.ok()?;
        complete
    })();
    let allocation = plan.marks.capacity();
    drop(plan);
    b.release(allocation as u64).ok()?;
    result
}

struct Part<'a> {
    plan: &'a Plan,
    id: usize,
    next: usize,
}

// Both an application branch and a recovery partition see the exact same
// immutable columns as their parent. Generated levels and all
// derived values stay local. Only the completed judgment crosses the join.
pub(super) fn on_prefix(
    env: &Environment,
    scope: &Scope<'_>,
    (names, source, exprs): (&Names, &Levels, &Expressions),
    universes: &crate::syntax::levels::OriginalUniverseScope,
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
    levels.advance_original(scope.level_end, source, Some(universes))?;
    levels.start_graph()?;
    if env.stage.is_some() || env.entries.len() != env.len() {
        return Err(ResourceError::Invariant.into());
    }
    let mut k = Kernel::new_in(env, names, exprs, &mut levels, b, scope, &mut lane);
    // A peer observing a concurrent negative memo write could skip charged
    // work. Keep its private failure table, without a name-sized bitmap.
    k.no_rule = &[];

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
impl Part<'_> {
    fn run(
        mut self,
        env: &Environment,
        request: &Request<'_>,
        scope: &Scope<'_>,
        syntax: (&Names, &Levels, &Expressions),
        b: &mut Budget,
        uncharged: &mut u64,
    ) -> Option<bool> {
        let body = request.value?;
        let checked = on_prefix(
            env,
            scope,
            syntax,
            &syntax.1.original_scope(),
            b,
            uncharged,
            |k| {
                k.checked_at_review = Some(0);

                #[cfg(feature = "introspection")]
                let begin = markers::start();
                let result = (|| {
                    k.init()?;
                    let tt = k.infer(request.ty, 0, 0, true)?;
                    let sort = k.sort_of(tt)?;
                    if request.kind == Kind::Theorem && !k.is_zero(sort)? {
                        return no();
                    }
                    let expected = k.eval(request.ty, 0, 0)?;
                    self.check(k, body, expected, 0)
                })();
                #[cfg(feature = "introspection")]
                markers::finish(
                    begin,
                    "Part",
                    request.name,
                    syntax.0,
                    scope.before,
                    k.steps,
                    result.is_ok(),
                );

                result
            },
        );
        match checked {
            Ok(()) => Some(true),
            Err(KErr::Resource(ResourceError::Storage | ResourceError::Work)) => Some(false),
            Err(KErr::Resource(_) | KErr::LiteralArithmetic) => None,
            Err(_) => Some(false),
        }
    }
    // Split large, independent sites in source order. A small annotation
    // can still be expensive to reduce. Keep those sites on their stable
    // syntax owners so they do not steer consecutive large ones.
    fn binder_owner(&mut self, e: ExprId) -> usize {
        if !self.plan.resized
            || self.plan.marks[(e.slot() - self.plan.first) as usize] & DISTRIBUTE == 0
        {
            return self.plan.owner(e);
        }
        let owner = self.next;
        self.next = (self.next + 1) % self.plan.workers;
        owner
    }

    fn check(&mut self, k: &mut Kernel<'_, '_, '_>, e: ExprId, ty: u32, env: u32) -> R<()> {
        let own = self.plan.owner(e) == self.id;
        if !self.plan.split(e) {
            return if own {
                k.check_expr(e, ty, env)
            } else {
                Ok(())
            };
        }
        k.enter()?;
        let result = (|| match k.exprs.get(e, k.b)?.kind(k.exprs, k.levels, k.b)? {
            ExprKind::Lambda(_, d, body, _) => {
                let pi = k.pi_like(ty)?;
                let dv = if self.binder_owner(e) != self.id {
                    k.thunk(d, env, 0)?
                } else {
                    let dt = k.infer(d, env, 0, true)?;
                    k.sort_of(dt)?;
                    let dv = k.eval(d, env, 0)?;
                    let pd = k.binder_dom(pi)?;
                    if !k.defeq_types(dv, pd)? {
                        return no();
                    }
                    dv
                };
                let x = k.open_local(dv)?;
                let r = (|| {
                    let cod = k.instantiate(pi, x)?;
                    let inner = k.env_push(env, x, dv)?;
                    self.check(k, body, cod, inner)
                })();
                k.close_local();
                r
            }
            ExprKind::Let(_, t, v, body, _) => {
                let (tv, vv) = if self.binder_owner(e) != self.id {
                    (k.thunk(t, env, 0)?, k.thunk(v, env, 0)?)
                } else {
                    let tt = k.infer(t, env, 0, true)?;
                    k.sort_of(tt)?;
                    let tv = k.eval(t, env, 0)?;
                    k.check_expr(v, tv, env)?;
                    let vv = k.thunk(v, env, 0)?;
                    (tv, vv)
                };
                k.mark_let(vv)?;
                let inner = k.env_push(env, vv, tv)?;
                self.check(k, body, ty, inner)
            }
            ExprKind::App(..) => self.application(k, e, ty, env, own),
            _ if own => k.check_expr(e, ty, env),
            _ => Ok(()),
        })();
        k.leave();
        result
    }

    fn application(
        &mut self,
        k: &mut Kernel<'_, '_, '_>,
        mut head: ExprId,
        ty: u32,
        env: u32,
        own: bool,
    ) -> R<()> {
        let mut args = k.scratch.pop().unwrap_or_default();
        args.clear();
        let r = (|| {
            // A non-owner only needs the domains through its final split.
            let mut last = None;
            while let Some((f, a)) = k.exprs.get(head, k.b)?.application_operands(k.b) {
                if last.is_none() && self.plan.split(a) {
                    last = Some(args.len());
                }
                k.step()?;
                k.scratch_room(&mut args, 1)?;
                args.push(a.slot());
                head = f;
            }
            if !own && last.is_none() {
                return Ok(());
            }
            let mut fty = k.infer(head, env, 0, true)?;
            for (i, &slot) in args.iter().enumerate().rev() {
                let arg = ExprId::from_stored_original(slot);
                let pi = k.pi_like(fty)?;
                let split = self.plan.split(arg);
                if split || own {
                    let dom = k.binder_dom(pi)?;
                    if split {
                        self.check(k, arg, dom, env)?;
                    } else {
                        k.check_expr(arg, dom, env)?;
                    }
                }
                if !own && last == Some(i) {
                    return Ok(());
                }
                let val = k.thunk(arg, env, 0)?;
                fty = k.instantiate(pi, val)?;
            }
            if own && !k.defeq_types(fty, ty)? {
                return no();
            }
            Ok(())
        })();
        k.scratch_finish(r, [args])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::expressions::{BinderInfo::Default as Explicit, ExprKind::*};

    // Under P : Prop, p : P, f : P -> P, g : P -> P -> P,
    // check let x : P := p in g (f x) (f (f x)) or use (f p) on the right.
    fn example(fault: &str, workers: usize, shared: bool) -> Option<bool> {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let levels = Levels::new(&mut b).unwrap();
        let mut exprs = Expressions::default();
        let n = NameId::ANONYMOUS;
        let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
        let prop = push(Sort(LevelId::ZERO));
        let [a, p, q, r, s] = [0, 1, 2, 3, 4].map(|i| push(Bound(i)));
        let fty = push(Pi(n, p, q, Explicit));
        let inner = push(Pi(n, r, s, Explicit));
        let gty = push(Pi(n, q, inner, Explicit));
        let result = if fault == "result" { inner } else { r };
        let ty = [gty, fty, a, prop]
            .into_iter()
            .fold(result, |body, d| push(Pi(n, d, body, Explicit)));
        let fx = push(App(q, a));
        let left = push(App(p, if fault == "left" { q } else { fx }));
        let other = if shared { fx } else { push(App(q, r)) };
        let right = push(App(q, if fault == "right" { p } else { other }));
        let body = push(App(left, right));
        let body = push(Let(n, r, if fault == "let" { p } else { q }, body, false));
        let domain = if fault == "binder" { fty } else { gty };
        let value = [domain, fty, a, prop]
            .into_iter()
            .fold(body, |body, d| push(Lambda(n, d, body, Explicit)));
        let req = Request {
            kind: Kind::Theorem,
            name: n,
            parameters: &[],
            ty,
            value: Some(value),
            all: &[n],
            safety: Safety::Safe,
            hint: None,
        };
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let before = b.snapshot();
        let answer = check_parts(
            &Environment::default(),
            &req,
            &scope,
            (&names, &levels, &exprs),
            0,
            workers,
            &mut b,
        );
        assert_eq!(before.live_capacity_bytes, b.snapshot().live_capacity_bytes);
        assert!(before.work_charged < b.snapshot().work_charged);
        answer
    }

    #[test]
    fn renewal_requires_checked_progress_and_preserves_the_ledger() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let env = Environment::default();
        let exprs = Expressions::default();
        let mut lane = Lane::default();
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: 0,
            level_end: levels.len(),
        };
        let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
        k.init().unwrap();
        k.steps = MAX_STEPS + 1;
        k.infer_cache.insert((0, 0, 0), Inferred::new(0, true));
        assert!(k.exhausted().unwrap(), "a frozen worker must yield");
        k.checked_at_review = Some(0);
        let work = k.b.snapshot().work_charged;
        k.flush_steps(k.steps).unwrap();
        assert_eq!(k.charged, MAX_STEPS + 1);
        assert_eq!(
            k.b.snapshot().work_charged - work,
            k.steps + k.infer_cache.capacity() as u64
        );
        assert!(!k.exhausted().unwrap());
        let previous_deadline = k.deadline;
        k.steps = k.deadline + 1;
        k.infer_cache.insert((1, 0, 0), Inferred::new(0, false));
        assert!(
            k.exhausted().unwrap(),
            "an unchecked type earns no extension"
        );
        k.infer_cache.insert((1, 0, 0), Inferred::new(0, true));
        assert!(!k.exhausted().unwrap());
        assert_eq!(k.deadline - k.steps, previous_deadline);
        k.steps += MAX_STEPS + 1;
        assert!(
            !k.exhausted().unwrap(),
            "one long argument can still finish"
        );
        k.steps = k.deadline + 1;
        assert!(k.exhausted().unwrap(), "old inferences cannot pay twice");
    }

    #[test]
    fn sharing_within_one_branch_does_not_serialize_independent_checks() {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let levels = Levels::new(&mut b).unwrap();
        let mut exprs = Expressions::default();
        let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
        let x = push(Bound(0));
        let y = push(Bound(1));
        let mut diamond = |arg| {
            let prefix = push(App(x, arg));
            push(App(prefix, arg))
        };
        let common = (0..3).fold(x, |arg, _| diamond(arg));
        let left = diamond(common);
        let right = (0..3).fold(y, |arg, _| diamond(arg));
        let large = diamond(right);
        let spine = push(App(x, left));
        let nested = push(App(spine, common));
        let independent = push(App(spine, right));
        let joined = push(App(spine, large));
        for (root, multiple, available, workers) in [
            (nested, false, 2, 1),
            (independent, false, 2, 2),
            (joined, true, 2, 2),
            // A sparse interval can offer more workers than this single
            // cut can use. Multiple cuts retain their original team.
            (independent, false, 6, 2),
            (joined, true, 6, 6),
        ] {
            let mut plan = Plan {
                first: y.slot() + 1,
                marks: vec![0; (root.slot() - y.slot()) as usize],
                visited: 0,
                first_cut: None,
                multiple_cuts: false,
                grain: 8,
                resized: false,
                workers: available,
            };
            assert_eq!(plan.visit(root, &exprs, &levels, &mut b), Some(true));
            assert_eq!(plan.multiple_cuts, multiple);
            let cuts = plan.marks.clone();
            plan.select_team(root, &exprs, &levels, &mut b).unwrap();
            assert_eq!(plan.workers, workers);
            assert!(plan.marks.iter().zip(cuts).all(|(new, old)| new & 3 == old));
        }
    }

    #[test]
    fn all_premises_are_required_across_partitions() {
        for shared in [false, true] {
            for workers in [2, 3, 5, 11] {
                assert_eq!(
                    example("", workers, shared),
                    Some(true),
                    "workers={workers}"
                );
                for fault in ["left", "right", "let", "binder", "result"] {
                    assert_eq!(
                        example(fault, workers, shared),
                        Some(false),
                        "fault={fault} workers={workers}"
                    );
                }
            }
        }
    }

    // The application uses both f and g. Their domains are checked by
    // consecutive owners. Neither a good body nor a peer can waive a check.
    fn rescued_telescope(fault: &str, workers: usize) -> Snapshot {
        let mut b = Budget::new();
        let names = Names::new(&mut b).unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        let one = levels
            .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
            .unwrap();
        let mut exprs = Expressions::default();
        let n = NameId::ANONYMOUS;
        let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
        let prop = push(Sort(LevelId::ZERO));
        let type1 = push(Sort(one));
        let [a, p, q, r, s] = [0, 1, 2, 3, 4].map(|i| push(Bound(i)));
        // P : Prop, p : P, f : P → P, g : P → P → P ⊢ P
        let fty = push(Pi(n, p, q, Explicit));
        let inner = push(Pi(n, r, s, Explicit));
        let gty = push(Pi(n, q, inner, Explicit));
        let unary = push(Pi(n, q, r, Explicit));
        let ty = [gty, fty, a, prop]
            .into_iter()
            .fold(r, |body, d| push(Pi(n, d, body, Explicit)));
        // Widen the interval without adding work to the reachable DAG.
        for _ in 0..64 {
            push(Bound(0));
        }
        // Each annotation has private syntax hidden from the spine walk.
        // A valid annotation reduces to the declared domain. Replace the
        // first with a malformed type or make the last one well formed but
        // unequal to the declared binary function type.
        let mut domains = [prop, a, fty, gty];
        if fault == "early" {
            domains[0] = type1;
        }
        if fault == "late" {
            domains[3] = unary;
        }
        for (d, sort) in domains.iter_mut().zip([type1, prop, prop, prop]) {
            for _ in 0..8 {
                *d = push(Let(n, sort, *d, a, false));
            }
        }
        // let x : P := p in g (f x) (f x)
        let fx = push(App(q, if fault == "shared" { p } else { a }));
        let left = push(App(p, fx));
        let application = push(App(left, fx));
        let body = push(Let(
            n,
            r,
            if fault == "let" { p } else { q },
            application,
            false,
        ));
        let mut value = body;
        let mut lambdas = [body; 4];
        for (slot, d) in lambdas.iter_mut().zip(domains.into_iter().rev()) {
            value = push(Lambda(n, d, value, Explicit));
            *slot = value;
        }

        let first = ty.slot() + 1;
        let len = (value.slot() - first + 1) as usize;
        let mut plan = Plan {
            first,
            marks: vec![0; len],
            visited: 0,
            first_cut: None,
            multiple_cuts: false,
            grain: len.div_ceil(workers),
            resized: false,
            workers,
        };
        assert_eq!(plan.prepare(value, &exprs, &levels, &mut b), Some(true));
        assert!(plan.resized);
        assert_eq!(plan.workers, workers);
        for e in lambdas {
            assert!(plan.split(e));
            assert_ne!(plan.marks[(e.slot() - first) as usize] & DISTRIBUTE, 0);
        }
        assert!(!plan.split(fx));

        let req = Request {
            kind: Kind::Theorem,
            name: n,
            parameters: &[],
            ty,
            value: Some(value),
            all: &[n],
            safety: Safety::Safe,
            hint: None,
        };
        let scope = Scope {
            formation: None,
            parameters: &[],
            before: 0,
            mode: Mode::Safe,
            expression_end: exprs.len(),
            level_end: levels.len(),
        };
        let before = b.snapshot();
        let answer = check_parts(
            &Environment::default(),
            &req,
            &scope,
            (&names, &levels, &exprs),
            0,
            workers,
            &mut b,
        );
        assert_eq!(
            answer,
            Some(fault.is_empty()),
            "fault={fault} workers={workers}"
        );
        let after = b.snapshot();
        assert_eq!(before.live_capacity_bytes, after.live_capacity_bytes);
        assert!(before.work_charged < after.work_charged);
        if fault.is_empty() {
            use crate::resource::profile::{MANAGED_LIVE_BYTES, WORK_CHARGED};
            // The plan owns the only shared allocation. Check a shortfall
            // before planning, and a tiny leftover after partitioning.
            let setup = len as u64;
            for (space, work, planned) in [
                (setup, 0, false),
                (setup - 1, WORK_CHARGED, false),
                (setup, WORK_CHARGED, true),
            ] {
                let mut low = Budget::new();
                low.reserve(MANAGED_LIVE_BYTES - space).unwrap();
                low.charge_work(WORK_CHARGED - work).unwrap();
                let initial = low.snapshot();
                assert_eq!(
                    check_parts(
                        &Environment::default(),
                        &req,
                        &scope,
                        (&names, &levels, &exprs),
                        0,
                        workers,
                        &mut low
                    ),
                    Some(false)
                );
                let final_state = low.snapshot();
                assert_eq!(initial.live_capacity_bytes, final_state.live_capacity_bytes);
                assert_eq!(initial.work_charged < final_state.work_charged, planned);
            }
        }

        after
    }

    #[test]
    fn resized_team_requires_every_domain_and_shared_argument() {
        for workers in [2, 4] {
            for fault in ["", "early", "late", "let", "shared"] {
                let check = |threads| {
                    crate::run::parallelism::scope(threads, |_| rescued_telescope(fault, workers))
                };
                assert_eq!(check(1), check(workers), "fault={fault} workers={workers}");
            }
        }
    }

    #[test]
    fn dependent_arguments_observe_the_correct_occurrence() {
        for sparse in [false, true] {
            for fault in ["", "domain", "tail"] {
                let mut b = Budget::new();
                let names = Names::new(&mut b).unwrap();
                let mut levels = Levels::new(&mut b).unwrap();
                let one = levels
                    .append(LevelKind::Succ(LevelId::ZERO), &names, &mut b)
                    .unwrap();
                let mut exprs = Expressions::default();
                let n = NameId::ANONYMOUS;
                let mut push = |kind| exprs.append(kind, &levels, &names, &mut b).unwrap();
                let prop = push(Sort(LevelId::ZERO));
                let [g, p, q] = [0, 1, 2].map(|i| push(Bound(i)));
                let gty = [p, g, prop]
                    .into_iter()
                    .fold(q, |body, d| push(Pi(n, d, body, Explicit)));
                let ty = [gty, g, prop]
                    .into_iter()
                    .fold(q, |body, d| push(Pi(n, d, body, Explicit)));
                let mut domains = [gty, g, prop];
                if sparse {
                    let type1 = push(Sort(one));
                    for (d, sort) in domains.iter_mut().zip([prop, prop, type1]) {
                        for _ in 0..14 {
                            *d = push(Let(n, sort, *d, g, false));
                        }
                    }
                }
                // Under P : Prop, p : P and g, the nested call is g P p p.
                let head = push(App(g, if fault == "domain" { p } else { q }));
                // Distinct spines let the sparse plan isolate two ordinary
                // arguments before the nested call. Otherwise share the call.
                let f = if sparse { push(App(g, q)) } else { head };
                let inner = push(App(f, p));
                let shared = push(App(inner, if fault == "tail" { q } else { p }));
                let outer = push(App(head, if sparse { p } else { shared }));
                let both = push(App(outer, shared));
                let value = domains
                    .into_iter()
                    .fold(both, |body, d| push(Lambda(n, d, body, Explicit)));
                if sparse {
                    let first = ty.slot() + 1;
                    let len = (value.slot() - first + 1) as usize;
                    let mut plan = Plan {
                        first,
                        marks: vec![0; len],
                        visited: 0,
                        first_cut: None,
                        multiple_cuts: false,
                        grain: len.div_ceil(3),
                        resized: false,
                        workers: 3,
                    };
                    assert_eq!(plan.prepare(value, &exprs, &levels, &mut b), Some(true));
                    assert!(plan.split(shared));
                    assert_eq!(plan.workers, 3);
                }
                let req = Request {
                    kind: Kind::Theorem,
                    name: n,
                    parameters: &[],
                    ty,
                    value: Some(value),
                    all: &[n],
                    safety: Safety::Safe,
                    hint: None,
                };
                let scope = Scope {
                    formation: None,
                    parameters: &[],
                    before: 0,
                    mode: Mode::Safe,
                    expression_end: exprs.len(),
                    level_end: levels.len(),
                };
                for threads in [3, 4, 8] {
                    let mut check = || {
                        let before = b.snapshot();
                        assert_eq!(
                            check_parts(
                                &Environment::default(),
                                &req,
                                &scope,
                                (&names, &levels, &exprs),
                                0,
                                threads,
                                &mut b
                            ),
                            Some(fault.is_empty()),
                            "{fault} {threads}"
                        );
                        let after = b.snapshot();
                        assert_eq!(after.live_capacity_bytes, before.live_capacity_bytes);
                        after.work_charged - before.work_charged
                    };
                    assert_eq!(check(), check());
                }
            }
        }
    }
}
