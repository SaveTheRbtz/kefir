//! Recognize structural indexing by checking its open equations in this graph.
//! No source name, observed output or incomplete reduction licenses a step.
use super::*;

// A single, graph-local certificate for a linear lookup. It only stores
// IDs from the completed call, never the probe's local variables.
#[derive(Default, Clone, Copy)]
pub(super) enum Descent {
    #[default]
    Seeking,
    Tried,
    Found {
        head: Id,
        prefix: Args,
        ctor: Id,
        parameters: Args,
    },
}

impl Dag<'_, '_, '_, '_> {
    // The first expensive completed demand pays for at most one bounded
    // probe, only after both pattern arguments have exposed constructors.
    #[cold]
    pub(super) fn try_descent(&mut self, call: Id) -> R<()> {
        // The parameters are closed in this declaration. Neither checked
        // locals nor eigenvariables can be captured by the certificate.
        if self.k.checked_context.is_some()
            || self.next_local != 0
            || self.preserve_syntax
            || self.k.levels.profile() != crate::check::rules::RuleProfile::LeanExport320
        {
            return Ok(());
        }
        let (head, args) = self.parts(call);
        if args.len < 2 || !matches!(self.node(head), Node::Const(..)) {
            return Ok(());
        }
        let index = self.info(self.arg(args, args.len - 1)).normal();
        let list = self.info(self.arg(args, args.len - 2)).normal();
        if list == NONE || index == NONE || !matches!(self.node(index), Node::Small(_, 0)) {
            return Ok(());
        }
        let (ctor, fields) = self.parts(list);
        let Node::Const(cc, _) = self.node(ctor) else {
            return Ok(());
        };
        let Some((family, _)) = self.k.const_view(cc)?.ctor() else {
            return Ok(());
        };
        let Some(&ci) = cache_get!(ConstByCanon, self.k.graph.const_by_canon, &family) else {
            return Ok(());
        };
        let Some(ind) = self.k.const_view(ci)?.ind() else {
            return Ok(());
        };
        if !ind.permissions.data_major()
            || ind.nidx != 0
            || fields.len.checked_sub(ind.nparams) != Some(2)
        {
            return Ok(());
        }
        self.descent = Descent::Tried;
        let prefix = args.take(args.len - 2);
        let parameters = fields.take(ind.nparams);
        let mark = self.next_local;
        let saved = self.k.limit;
        self.k.limit_total(self.k.steps.saturating_add(ARGS_BUDGET));
        let ok = self.descent_equations(head, prefix, ctor, parameters);
        self.k.restore_limit(saved);
        self.next_local = mark;
        match ok {
            Err(e @ (KErr::Resource(_) | KErr::LiteralArithmetic | KErr::StepLimit)) => {
                return Err(e);
            }
            Err(KErr::Abort) if self.k.steps > saved => return Err(KErr::Abort),
            Ok(true) => {
                self.descent = Descent::Found {
                    head,
                    prefix,
                    ctor,
                    parameters,
                }
            }
            _ => {}
        }
        Ok(())
    }

    // With universally quantified x, xs and i, verify the three calls
    // and prove f (C x xs) 0 ↠ x and f (C x xs) (succ i) ≡ f xs i.
    // A common reduct is required. No sampled outcome proves a rule.
    fn descent_equations(&mut self, head: Id, prefix: Args, ctor: Id, parameters: Args) -> R<bool> {
        let Some((nat, _, succ)) = self.k.nat_ctors()? else {
            return Ok(false);
        };
        let nat = self.mk(Node::Const(nat, 0))?;
        let succ = self.mk(Node::Const(succ, 0))?;
        // Derive the fields from the checked constructor, never from
        // whatever element happened to occur in this call.
        let cons = self.apps_from(ctor, parameters)?;
        let ty = self.infer(cons)?;
        let pi = self.whnf(ty)?;
        let Node::Pi(a, _) = self.node(pi) else {
            return Ok(false);
        };
        let x = self.fresh(a)?;
        let rest = self.inst(pi, x)?;
        let rest = self.whnf(rest)?;
        let Node::Pi(b, _) = self.node(rest) else {
            return Ok(false);
        };
        let xs = self.fresh(b)?;
        let i = self.fresh(nat)?;
        let next = self.apps(succ, &[i])?;
        let zero = self.small(0)?;
        let full = self.apps(cons, &[x, xs])?;
        let get = self.apps_from(head, prefix)?;
        let start = self.apps(get, &[full, zero])?;
        let step = self.apps(get, &[full, next])?;
        let tail = self.apps(get, &[xs, i])?;
        let start_type = self.infer(start)?;
        let step_type = self.infer(step)?;
        let tail_type = self.infer(tail)?;
        if !self.equal(start_type, a, Compared::Types)?
            || !self.equal(step_type, tail_type, Compared::Types)?
        {
            return Ok(false);
        }
        if self.whnf(start)? != x {
            return Ok(false);
        }
        let left = self.whnf(step)?;
        let right = self.whnf(tail)?;
        if left == right {
            return Ok(true);
        }
        // Unfolding a course-of-values recursor may leave a projection
        // of its helper on one side and of its recursor on the other.
        let (a, u) = self.parts(left);
        let (b, v) = self.parts(right);
        let (Node::Proj(f, j, y), Node::Proj(g, k, z)) = (self.node(a), self.node(b)) else {
            return Ok(false);
        };
        self.k.steps_by(u64::from(u.len))?;
        Ok(f == g && j == k && self.slice(u) == self.slice(v) && self.whnf(y)? == self.whnf(z)?)
    }

    // The callable and constructor prefixes, including universes, must
    // match exactly. Unmatched shapes keep their ordinary reduction.
    #[inline(never)]
    pub(super) fn descend(&mut self, term: Id) -> R<Option<Id>> {
        let Descent::Found {
            head,
            prefix,
            ctor,
            parameters,
        } = self.descent
        else {
            return Ok(None);
        };
        let (call, args) = self.parts(term);
        if head != call || args.len != prefix.len + 2 {
            return Ok(None);
        }
        self.k.steps_by(u64::from(prefix.len))?;
        if self.slice(prefix) != self.slice(args.take(prefix.len)) {
            return Ok(None);
        }
        let mut list = self.arg(args, prefix.len);
        // A different constructor may ignore its index altogether.
        let mut remaining = None;
        loop {
            self.k.steps_by(1 + u64::from(parameters.len))?;
            let exposed = self.whnf(list)?;
            let (c, fields) = self.parts(exposed);
            if c != ctor
                || fields.len != parameters.len + 2
                || self.slice(parameters) != self.slice(fields.take(parameters.len))
            {
                return Ok(None);
            }
            let n = match remaining {
                Some(n) => n,
                None => {
                    let index = self.whnf(self.arg(args, prefix.len + 1))?;
                    let Node::Small(n, 0) = self.node(index) else {
                        return Ok(None);
                    };
                    n
                }
            };
            self.reduced()?;
            if n == 0 {
                return Ok(Some(self.arg(fields, parameters.len)));
            }
            remaining = Some(n - 1);
            list = self.arg(fields, parameters.len + 1);
        }
    }
}
