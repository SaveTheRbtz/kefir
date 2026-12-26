//! Check closed generated telescopes under injective renaming in signature-only staging.
use super::*;

#[derive(Clone, Copy)]
enum Query {
    Rule(ExprId),
    RecursorType,
}

// These IDs are innermost first, matching Binding::Instantiate. The bound
// limits only this query; ordinary formation and applied checking stay available.
struct Assumptions {
    args: [ExprId; 64],
    ids: [u32; 64],
    len: usize,
}

impl Assumptions {
    fn new(root: ExprId) -> Self {
        Self {
            args: [root; 64],
            ids: [0; 64],
            len: 0,
        }
    }

    fn push(&mut self, work: &mut Working<'_>, arg: ExprId) -> Result<bool, Stop> {
        let ExprKind::Free(id) = kind(work, arg)? else {
            return Ok(false);
        };
        if self.len == self.args.len() {
            return Ok(false);
        }
        work.budget.charge_work(self.len as u64 + 1)?;
        if self.ids[..self.len].contains(&id)
            || work.context.get(id, work.budget)?.value().is_some()
        {
            return Ok(false);
        }
        self.args[self.len] = arg;
        self.ids[self.len] = id;
        self.len += 1;
        Ok(true)
    }
}

impl RuleDomains<'_> {
    // Compare the actual lambda and the actual applied local with this
    // telescope. Fields follow the shared slice and can never match here.
    fn same_domain(&self, k: usize, dom: ExprId, arg: ExprId, ty: ExprId) -> bool {
        if self.domains.get(k) != Some(&dom) {
            return false;
        }
        let s = self.scratch;
        let binder = s.binders[if k < s.parameters { k } else { k + s.indices }];
        binder.expression == arg && binder.ty == ty
    }
}

/// All callers independently check universe scope on the closed source root.
/// The active locals and the signature-only stage remain fixed through cleanup.
fn query(
    work: &mut Working<'_>,
    mut head: ExprId,
    bindings: &Assumptions,
    query: Query,
    scope: Scope<'_>,
    environment: &Environment,
    batch: Option<&mut RuleDomains<'_>>,
) -> Result<bool, Stop> {
    let mut prefix = 0;
    let args = &bindings.args[..bindings.len];
    let ids = &bindings.ids[..bindings.len];
    let expressions = work.expressions.watermark();
    let levels = work.levels.len();
    // Binding and schema matching keep their scratch local; formation_check
    // retires its value arena before returning. Neither operation enters a
    // caller local or installs a signature. Every root retained by the caller
    // therefore predates these marks on both success and refusal.
    let result = (|| {
        if let Query::Rule(expected) = query
            && work.expressions.get(expected, work.budget)?.has_free()
        {
            let abstracted = work.expressions.bind(
                expected,
                0,
                Binding::Abstract(ids),
                work.levels,
                work.names,
                work.budget,
            )?;
            if work.expressions.get(abstracted, work.budget)?.has_free() {
                return Ok(false);
            }
        }
        for (k, i) in (0..args.len()).rev().enumerate() {
            let (dom, body) = match (query, kind(work, head)?) {
                (Query::Rule(_), ExprKind::Lambda(_, dom, body, _))
                | (Query::RecursorType, ExprKind::Pi(_, dom, body, _)) => (dom, body),
                _ => return Ok(false),
            };
            let ty = work.context.get(ids[i], work.budget)?.ty();
            // All preceding arguments participate in opening this domain.
            // Stop at the first different domain, local, or checked type.
            // Keep the original injectivity, active-local and scope checks.
            if let Some(shared) = batch.as_deref()
                && prefix == k
                && k < shared.domains.len()
            {
                work.budget.charge_work(1)?;
                if shared.same_domain(k, dom, args[i], ty) {
                    prefix += 1;
                    if shared.verified {
                        head = body;
                        continue;
                    }
                }
            }
            let opened = if work.expressions.get(dom, work.budget)?.loose_range() == 0 {
                dom
            } else {
                work.expressions.bind(
                    dom,
                    0,
                    Binding::Instantiate(&args[i + 1..]),
                    work.levels,
                    work.names,
                    work.budget,
                )?
            };
            if opened != ty && !matches(work, opened, ty)? {
                return Ok(false);
            }
            head = body;
        }
        let opened = work.expressions.bind(
            head,
            0,
            Binding::Instantiate(args),
            work.levels,
            work.names,
            work.budget,
        )?;
        // All opened domains match the checked assumption types. Distinct
        // variables and support of the original expected type permit the
        // inverse renaming of this independently established body judgment.
        match query {
            Query::Rule(expected) => {
                work.check_formation_rule(opened, expected, scope, environment)
            }
            // Each matched Pi domain already has a sort. This consumer only
            // asks for existence of the iterated imax of those sorts and the
            // checked suffix sort; neither a level nor a path escapes.
            Query::RecursorType => Ok(work
                .try_formation_sort(opened, scope, environment)?
                .is_some()),
        }
    })()?;
    work.retire_rule_probe(expressions, levels)?;
    // The certificate is just equality of these opened domains to these
    // exact assumption types. Every rule still checks its own body.
    // Never remember a partial match or an unfinished formation check.
    if result
        && let Some(shared) = batch
        && prefix == shared.domains.len()
    {
        shared.verified = true;
    }
    Ok(result)
}

/// Check the actual closed lambda applied to the actual arguments.
pub(super) fn check(
    work: &mut Working<'_>,
    rhs: ExprId,
    applied: ExprId,
    expected: ExprId,
    scope: Scope<'_>,
    environment: &Environment,
    batch: &mut RuleDomains<'_>,
) -> Result<bool, Stop> {
    if scope.formation.is_none() || scope.mode != Mode::Safe || rhs == applied {
        return Ok(false);
    }
    let root = work.expressions.get(rhs, work.budget)?;
    if root.has_free()
        || root.loose_range() != 0
        || work.expressions.get(expected, work.budget)?.loose_range() != 0
    {
        return Ok(false);
    }
    let mut bindings = Assumptions::new(rhs);
    let mut head = applied;
    while head != rhs {
        let ExprKind::App(f, a) = kind(work, head)? else {
            return Ok(false);
        };
        if !bindings.push(work, a)? {
            return Ok(false);
        }
        head = f;
    }
    let result = query(
        work,
        rhs,
        &bindings,
        Query::Rule(expected),
        scope,
        environment,
        Some(batch),
    )?;
    Ok(result)
}

impl Scratch {
    /// The caller requests formation only. Its original ordinary check ignores
    /// the returned path. The recursor itself has not entered the staged signature.
    pub(in super::super) fn formed_recursor_type(
        &self,
        work: &mut Working<'_>,
        root: ExprId,
        scope: Scope<'_>,
        environment: &Environment,
    ) -> Result<bool, Stop> {
        if scope.formation.is_none() || scope.mode != Mode::Safe {
            return Ok(false);
        }
        let node = work.expressions.get(root, work.budget)?;
        if node.has_free() || node.loose_range() != 0 {
            return Ok(false);
        }
        let base = self.parameters + self.indices;
        let mut bindings = Assumptions::new(root);
        for b in self.binders[..self.parameters]
            .iter()
            .chain(&self.binders[base..])
            .rev()
        {
            if !bindings.push(work, b.expression)? {
                return Ok(false);
            }
        }
        if bindings.len == 0 {
            return Ok(false);
        }
        let result = query(
            work,
            root,
            &bindings,
            Query::RecursorType,
            scope,
            environment,
            None,
        )?;
        Ok(result)
    }
}

#[test]
fn changing_a_parameter_rechecks_its_dependent_domain() {
    let mut budget = Budget::new();
    let mut decoder = Decoder::new(&mut budget).unwrap();
    let result = decoder.declaration_session(&mut budget, |work| {
        let expression_end = work.expressions.len();
        let level_end = work.levels.len();
        let mut env = Environment::default();
        let phase = env.begin_stage(expression_end, level_end, work.budget)?;
        let scope = Scope {
            parameters: &[],
            before: phase.before(),
            formation: Some(phase),
            mode: Mode::Safe,
            expression_end,
            level_end,
        };
        with_scratch(work, |w, s| {
            let prop = append(w, ExprKind::Sort(LevelId::ZERO))?;
            let p = binder(w, prop, ReductionPath::start())?;
            let q = binder(w, prop, ReductionPath::start())?;
            let x = binder(w, p.expression, ReductionPath::start())?;
            for b in [p, q, x] {
                push(w, &mut s.binders, b)?;
            }
            // The shared telescope skips the family index Q.
            s.parameters = 1;
            s.indices = 1;
            // fun (P : Prop) (_ : P) => P
            let domains = [prop, append(w, ExprKind::Bound(0))?];
            let rhs = close_by(w, p.expression, 2, |i| [p, x][i], true, &domains)?;
            w.check_root_scope(&[], &[rhs])?;
            let valid = application_binders(w, rhs, &[p, x])?;
            let stale = application_binders(w, rhs, &[q, x])?;
            let mut batch = RuleDomains::new(s, &domains);
            assert!(check(w, rhs, valid, prop, scope, &env, &mut batch)?);
            assert!(batch.verified);
            // Both bodies check at Prop. Only reopening the second domain
            // at Q reveals that x : P cannot be supplied as a proof of Q.
            assert!(w.check_formation_rule(q.expression, prop, scope, &env)?);
            assert!(!check(w, rhs, stale, prop, scope, &env, &mut batch)?);
            assert!(check(w, rhs, valid, prop, scope, &env, &mut batch)?);
            Ok(())
        })
    });
    assert!(matches!(result, Ok(None)));
}
