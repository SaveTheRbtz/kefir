//! Split a long declaration into independent typing premises after the other
//! declarations have joined. A worker replays just the enclosing binders and
//! application spines in its own graph. Only original syntax crosses threads.
//!
//! The plan selects occurrences to decompose. It cannot certify any of them.
//! Each worker visits the same split nodes, in source argument order. An earlier
//! argument's value suffices to instantiate the next domain. Its typing premise
//! must still succeed on its owner before the joint result can be used. No
//! partial judgment, generated level or graph escapes this attempt.

use super::*;
use crate::resource::Snapshot;
use crate::resource::charged::{bytes, charged};

type Handle<'s> = std::thread::ScopedJoinHandle<'s, Option<(Snapshot, bool)>>;
charged! { Handle<'_> => 24, }

struct Plan {
    first: u32,
    marks: Vec<u8>,
    visited: usize,
    first_cut: Option<ExprId>,
    multiple_cuts: bool,
    grain: usize,
    workers: usize,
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
        if self.marks[i] != 0 {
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
        self.marks[i] = if split { 2 } else { 1 };
        Some(split)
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
    if !eligible(request, scope)
        || !matches!(request.kind, Kind::Theorem | Kind::Definition)
        || syntax.1.has_raw_imax_rebuild()
    {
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
        workers,
    };
    b.charge_work(len as u64).ok()?;
    b.grow_vec(&mut plan.marks, len).ok()?;
    plan.marks.resize(len, 0);
    let result = (|| {
        if !plan.visit(body, syntax.2, syntax.1, b)? {
            return Some(false);
        }
        plan.select_team(body, syntax.2, syntax.1, b)?;
        let workers = plan.workers;
        let handles_bytes = (workers as u64).checked_mul(bytes::<Handle<'_>>() as u64)?;
        b.reserve(handles_bytes).ok()?;
        let plan = &plan;
        let joined = std::thread::scope(|s| {
            let mut handles = Vec::<Handle<'_>>::new();
            handles.try_reserve_exact(workers).ok()?;
            for id in 0..workers {
                let budget = b.worker_budget(workers as u64)?;
                let lane = Part { plan, id };
                handles.push(
                    std::thread::Builder::new()
                        .stack_size(CHECK_STACK)
                        .spawn_scoped(s, move || lane.run(env, request, scope, syntax, budget))
                        .ok()?,
                );
            }
            let mut peak = 0u64;
            let mut complete = true;
            for handle in handles {
                let (snapshot, success) = handle.join().ok()??;
                b.charge_work(snapshot.work_charged).ok()?;
                peak = peak.checked_add(snapshot.peak_live_capacity_bytes)?;
                complete &= success;
            }
            b.reserve(peak).ok()?;
            b.release(peak).ok()?;
            Some(complete)
        });
        b.release(handles_bytes).ok()?;
        joined
    })();
    let allocation = plan.marks.capacity();
    drop(plan);
    b.release(allocation as u64).ok()?;
    result
}

struct Part<'a> {
    plan: &'a Plan,
    id: usize,
}

impl Environment<'_> {
    // A no-rule hit suppresses work. Concurrent writes to even one shared bit
    // would make the ledger depend on which part got there first. Borrow all
    // six frozen columns and start each part with a private, cold memo.
    fn part_reader(&self, b: &mut Budget) -> Option<Environment<'_>> {
        if self.stage.is_some() || self.entries.len() != self.len() {
            return None;
        }
        let mut no_rule = Vec::new();
        let words = self.by_name.len().div_ceil(64);
        b.grow_vec(&mut no_rule, words).ok()?;
        no_rule.resize_with(words, Default::default);
        Some(Environment {
            entries: self.entries.prefix(self.entries.len()).ok()?,
            by_name: self.by_name.prefix(self.by_name.len()).ok()?,
            names: self.names.prefix(self.names.len()).ok()?,
            hints: self.hints.prefix(self.hints.len()).ok()?,
            recursors: self.recursors.prefix(self.recursors.len()).ok()?,
            rules: self.rules.prefix(self.rules.len()).ok()?,
            natural: self.natural,
            native_natural: self.native_natural,
            predicates: self.predicates,
            string: self.string,
            finite: self.finite,
            quotient: self.quotient,
            annotation_identity: self.annotation_identity,
            committed: self.committed,
            epoch: self.epoch,
            stage: None,
            no_rule,
        })
    }
}

impl Part<'_> {
    fn run(
        &self,
        env: &Environment,
        request: &Request<'_>,
        scope: &Scope<'_>,
        (names, source, exprs): (&Names, &Levels, &Expressions),
        mut b: Budget,
    ) -> Option<(Snapshot, bool)> {
        #[cfg(feature = "cache-stats")]
        let _flush = crate::cache_stats::Worker;
        let anchor = 0u8;
        let mut lane = Lane::default();
        lane.set_stack_base(&anchor);
        let universes = source.original_scope();
        let mut levels = Levels::worker();
        levels
            .advance_original(scope.level_end, source, Some(&universes))
            .ok()?;
        levels.start_graph().ok()?;
        let reader = env.part_reader(&mut b)?;
        let mut k = Kernel::new_in(&reader, names, exprs, &mut levels, &mut b, scope, &mut lane);
        k.checked_at_review = Some(0);
        let body = request.value?;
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
            self.check(&mut k, body, expected, 0)
        })();
        #[cfg(feature = "introspection")]
        markers::finish(
            begin,
            "Part",
            request.name,
            names,
            scope.before,
            k.steps,
            result.is_ok(),
        );
        let pending = k.steps - k.charged;
        let reserved = k.reserved;
        drop(k);
        let charge = b.charge_work(pending);
        let cleanup = select_cleanup([
            b.release(reserved),
            levels.end_graph(&mut b),
            reader.retire(&mut b),
        ]);
        let ok = match finish_attempt(result, charge, cleanup, false) {
            Ok((ok, _)) => ok,
            Err(e) if e == ResourceError::Storage.into() => false,
            Err(_) => return None,
        };
        Some((b.snapshot(), ok))
    }

    fn check(&self, k: &mut Kernel<'_, '_, '_>, e: ExprId, ty: u32, env: u32) -> R<()> {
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
                let dt = k.infer(d, env, 0, true)?;
                k.sort_of(dt)?;
                let dv = k.eval(d, env, 0)?;
                let pi = k.pi_like(ty)?;
                let pd = k.binder_dom(pi)?;
                if !k.defeq_types(dv, pd)? {
                    return no();
                }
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
                let tt = k.infer(t, env, 0, true)?;
                k.sort_of(tt)?;
                let tv = k.eval(t, env, 0)?;
                k.check_expr(v, tv, env)?;
                let vv = k.thunk(v, env, 0)?;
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
        &self,
        k: &mut Kernel<'_, '_, '_>,
        mut head: ExprId,
        ty: u32,
        env: u32,
        own: bool,
    ) -> R<()> {
        let mut args = k.scratch.pop().unwrap_or_default();
        args.clear();
        let r = (|| {
            while let Some((f, a)) = k.exprs.get(head, k.b)?.application_operands(k.b) {
                k.step()?;
                k.scratch_room(&mut args, 1)?;
                args.push(a.slot());
                head = f;
            }
            let mut fty = k.infer(head, env, 0, true)?;
            for &slot in args.iter().rev() {
                let arg = ExprId::from_stored_original(slot);
                let pi = k.pi_like(fty)?;
                let dom = k.binder_dom(pi)?;
                if self.plan.split(arg) {
                    self.check(k, arg, dom, env)?;
                } else if own {
                    k.check_expr(arg, dom, env)?;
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
}
