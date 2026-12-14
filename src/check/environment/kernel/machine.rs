//! Bidirectional proof worker over the native graph. Source expressions
//! and suspended substitutions share one set of owner IDs with reduction
//! and conversion. No machine-private graph survives a judgment.

use super::*;

mod conversion;
mod typing;

struct Machine<'a, 'e, 'w, 'rows> {
    k: &'a mut Kernel<'e, 'w, 'rows>,
}

pub(super) fn run(k: &mut Kernel<'_, '_, '_>, request: &Request<'_>) -> R<()> {
    let mut machine = Machine { k };
    machine.event(Event::Attempt);
    let result = machine.declaration(request);
    if result.is_ok() {
        machine.event(Event::Completed);
    }
    result
}

impl Machine<'_, '_, '_, '_> {
    fn declaration(&mut self, request: &Request<'_>) -> R<()> {
        let Some(body) = request.value else {
            return no();
        };
        let sort = self.formation_sort(request.ty, 0)?;
        if request.kind == Kind::Theorem && !self.k.is_zero(sort)? {
            return no();
        }
        let ty = self.k.thunk(request.ty, 0, 0)?;
        self.judge(body, 0, Some(ty)).map(|_| ())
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
            let [a, c, i, k, f, e, d, p, b, m] = self.0;
            let _ = writeln!(
                std::io::stderr().lock(),
                "MACHINE attempts={a} completed={c} infer={i} check={k} infer_fallback={f} compare={e} convert_fallback={d} apply={p} bind={b} materialize={m}"
            );
        }
    }
}
