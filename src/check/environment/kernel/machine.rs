//! Bidirectional proof worker over the native graph. Source expressions
//! and suspended substitutions share one set of owner IDs with reduction
//! and conversion. No machine-private graph survives a judgment.

use super::*;

mod conversion;
mod typing;

struct Machine<'a, 'e, 'w, 'rows> {
    k: &'a mut Kernel<'e, 'w, 'rows>,
}

pub(super) fn run(k: &mut Kernel<'_, '_, '_>, request: &Request<'_>, formed: bool) -> R<()> {
    k.using_registers = true;
    let mut machine = Machine { k };
    machine.event(Event::Attempt);
    let result = machine.declaration(request, formed);
    if result.is_ok() {
        machine.event(Event::Completed);
    }
    result
}

impl Machine<'_, '_, '_, '_> {
    fn declaration(&mut self, request: &Request<'_>, formed: bool) -> R<()> {
        let Some(mut value) = request.value else {
            return no();
        };
        let mut ty = request.ty;
        let mut env = 0;
        let saved = self.k.lexical.cursor;
        let depth = self.k.depth;
        let locals = self.k.binders.len();
        let result = (|| {
            // Share one typed context across matching Pi/lambda binders.
            // A formation donor fixes the original type, declaration kind
            // and ordered universe parameters. A failed donor fails the batch.
            while let Some((domain, cod)) = self
                .k
                .exprs
                .get(ty, self.k.b)?
                .pi_operands(self.k.exprs, self.k.b)?
                && let lambda = self.k.exprs.get(value, self.k.b)?
                && let Some((annotation, body)) = lambda.lambda_operands(self.k.exprs, self.k.b)?
                && domain == annotation
            {
                self.k.enter()?;
                if !formed {
                    self.formation_sort(domain, env)?;
                }
                let dv = self.k.thunk(domain, env, 0)?;
                let x = self.k.open_local(dv)?;
                let inner = self.k.env_push(env, x, dv)?;
                self.k
                    .enter_lexical(env, inner, domain, None, (value, lambda), true);
                (ty, value, env) = (cod, body, inner);
            }
            // The consumer only needs formation and, for theorems,
            // Prop. imax(u, v) is identically zero iff v is. Test the
            // remaining sort before entering a potentially large proof.
            if !formed {
                let level = self.formation_sort(ty, env)?;
                if request.kind == Kind::Theorem && !self.k.is_zero(level)? {
                    return no();
                }
            }
            let expected = self.k.thunk(ty, env, 0)?;
            self.judge(value, env, Some(expected)).map(|_| ())
        })();
        self.k.lexical.cursor = saved;
        self.k.binders.truncate(locals);
        while self.k.depth > depth {
            self.k.leave();
        }
        result
    }

    #[inline(always)]
    fn event(&self, _event: Event) {
        #[cfg(feature = "closure-machine-stats")]
        stats::record(_event);
    }
}

#[derive(Clone, Copy)]
enum Event {
    Attempt,
    Completed,
    Infer,
    Check,
    InferFallback,
    Compare,
    ConvertFallback,
    Apply,
    Bind,
    #[cfg(feature = "closure-machine-stats")]
    TypeHeads,
    #[cfg(feature = "closure-machine-stats")]
    TermHeads,
    #[cfg(feature = "closure-machine-stats")]
    FixedPair,
    #[cfg(feature = "closure-machine-stats")]
    SingleDelta,
    #[cfg(feature = "closure-machine-stats")]
    SharedDelta,
    #[cfg(feature = "closure-machine-stats")]
    Definition,
    Materialize,
}

#[cfg(feature = "closure-machine-stats")]
mod stats {
    use super::Event;
    use std::{cell::RefCell, io::Write};

    #[derive(Default)]
    struct Counts([u64; Event::Materialize as usize + 1]);

    thread_local! {
        static COUNTS: RefCell<Counts> = RefCell::new(Counts::default());
    }

    pub(super) fn record(event: Event) {
        COUNTS.with(|counts| counts.borrow_mut().0[event as usize] += 1);
    }

    impl Drop for Counts {
        fn drop(&mut self) {
            if std::env::var_os("KEFIR_MACHINE_STATS").as_deref() != Some(std::ffi::OsStr::new("1"))
            {
                return;
            }
            let [a, c, i, k, f, e, d, p, b, ty, tm, r, s, l, u, m] = self.0;
            let _ = writeln!(
                std::io::stderr().lock(),
                "MACHINE attempts={a} completed={c} infer={i} check={k} infer_fallback={f} compare={e} convert_fallback={d} apply={p} bind={b} materialize={m} type_heads={ty} term_heads={tm} fixed_pairs={r} single_delta={s} shared_delta={l} definitions={u}"
            );
        }
    }
}
