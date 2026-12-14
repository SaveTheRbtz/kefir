//! Experimental proof worker. Keep types as syntax with substitutions, and
//! check arguments before extending the substitution. Only native operations
//! need to allocate the corresponding graph. The machine's indices and
//! judgments have the lifetime of one attempt, even on a retained graph.

use super::*;

mod conversion;
mod typing;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Env {
    Native(u32),
    Virtual(u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Term {
    Value(u32),
    Source(ExprId, Env, u32),
}

impl Term {
    fn source(expr: ExprId, env: u32) -> Self {
        Self::Source(expr, Env::Native(env), 0)
    }
}

#[derive(Clone, Copy)]
enum Function {
    Pi {
        dom: ExprId,
        body: ExprId,
        env: Env,
        li: u32,
    },
    Arrow {
        dom: u32,
        cod: u32,
    },
    LambdaType(u32),
}

#[derive(Clone, Copy)]
struct Frame {
    parent: Env,
    argument: Term,
    native: u32,
}

crate::resource::charged::charged! {
    Frame => 28,
    ((u32, u32), Term) => 24,
}

#[derive(Default)]
pub(super) struct Storage {
    frames: Vec<Frame>,
    // Original syntax is checked at the identity universe substitution.
    // The exact native environment identifies the entire local context.
    types: Map<(u32, u32), Term>,
}

impl Storage {
    fn clear(&mut self) {
        if self.frames.capacity() * crate::resource::charged::bytes::<Frame>() > RETAIN {
            self.frames = Vec::new();
        } else {
            self.frames.clear();
        }
        if map_bytes::<(u32, u32), Term>(self.types.capacity()) > RETAIN {
            self.types = Map::default();
        } else {
            self.types.clear();
        }
    }
}

struct Machine<'a, 'e, 'w, 'rows> {
    k: &'a mut Kernel<'e, 'w, 'rows>,
    storage: &'a mut Storage,
    reserved: u64,
    // Only [0, top) is live. The vector length tracks the charged high
    // water mark so comparison scratch can be reused within this attempt.
    top: usize,
}

pub(super) fn run(
    k: &mut Kernel<'_, '_, '_>,
    storage: &mut Storage,
    request: &Request<'_>,
) -> R<()> {
    let mut machine = Machine {
        k,
        storage,
        reserved: 0,
        top: 0,
    };
    machine.event(Event::Attempt);
    let result = machine.declaration(request);
    if result.is_ok() {
        machine.event(Event::Completed);
    }
    machine.storage.clear();
    machine.k.b.release(machine.reserved)?;
    result
}

impl Machine<'_, '_, '_, '_> {
    fn declaration(&mut self, request: &Request<'_>) -> R<()> {
        let Some(body) = request.value else {
            return no();
        };
        let ty = self.infer(request.ty, 0)?;
        let value = self.eval(ty)?;
        let sort = self.k.sort_of(value)?;
        if request.kind == Kind::Theorem && !self.k.is_zero(sort)? {
            return no();
        }
        self.check(body, 0, Term::source(request.ty, 0))
    }

    fn lookup(&self, expr: ExprId, env: u32) -> Option<Term> {
        self.storage.types.get(&(expr.slot(), env)).copied()
    }

    fn remember(&mut self, expr: ExprId, env: u32, ty: Term) -> R<()> {
        map_put(
            self.k.b,
            &mut self.reserved,
            &mut self.storage.types,
            (expr.slot(), env),
            ty,
        )
    }

    fn bind(&mut self, parent: Env, argument: Term) -> R<Env> {
        self.event(Event::Bind);
        self.k.step()?;
        let index = u32::try_from(self.top).map_err(|_| KErr::Unsupported)?;
        let frame = Frame {
            parent,
            argument,
            native: NONE,
        };
        if self.top < self.storage.frames.len() {
            self.storage.frames[self.top] = frame;
        } else {
            room(self.k.b, &mut self.reserved, &mut self.storage.frames, 1)?;
            self.storage.frames.push(frame);
        }
        self.top += 1;
        Ok(Env::Virtual(index))
    }

    // Follow variable indirections without evaluating a closure or opening a
    // local. Every virtual edge leads to an older substitution.
    fn resolve(&mut self, mut term: Term) -> R<Term> {
        loop {
            match term {
                Term::Value(v) => {
                    let Val::Ind(next) = self.k.vals[v as usize] else {
                        return Ok(term);
                    };
                    self.k.step()?;
                    term = Term::Value(next);
                }
                Term::Source(e, mut env, _) => {
                    let Some(mut i) = self.k.exprs.get(e, self.k.b)?.bound_index() else {
                        return Ok(term);
                    };
                    loop {
                        match env {
                            Env::Native(physical) => {
                                term = Term::Value(self.k.env_at(physical, i)?.val);
                                break;
                            }
                            Env::Virtual(id) => {
                                self.k.step()?;
                                let f = self.storage.frames[id as usize];
                                if i == 0 {
                                    term = f.argument;
                                    break;
                                }
                                env = f.parent;
                                i -= 1;
                            }
                        }
                    }
                }
            }
        }
    }

    // Conversion can require delta, iota, eta or proof irrelevance. Bridge
    // into the graph lazily, once per forced frame. A substitution is never
    // a typing context. In particular it cannot certify a bound variable.
    fn native(&mut self, env: Env) -> R<u32> {
        let id = match env {
            Env::Native(v) => return Ok(v),
            Env::Virtual(i) => i as usize,
        };
        let frame = self.storage.frames[id];
        if frame.native != NONE {
            return Ok(frame.native);
        }
        self.event(Event::Materialize);
        self.k.enter()?;
        let result = (|| {
            let parent = self.native(frame.parent)?;
            let value = self.thunk(frame.argument)?;
            self.k.env_push(parent, value, NONE)
        })();
        self.k.leave();
        let native = result?;
        self.storage.frames[id].native = native;
        Ok(native)
    }

    fn context(&mut self, e: ExprId, env: Env) -> R<u32> {
        if self.k.exprs.get(e, self.k.b)?.loose_range() == 0 {
            Ok(0)
        } else {
            self.native(env)
        }
    }

    fn eval(&mut self, term: Term) -> R<u32> {
        match self.resolve(term)? {
            Term::Value(v) => Ok(v),
            Term::Source(e, env, li) => {
                let env = self.context(e, env)?;
                self.k.eval(e, env, li)
            }
        }
    }

    fn thunk(&mut self, term: Term) -> R<u32> {
        match self.resolve(term)? {
            Term::Value(v) => Ok(v),
            Term::Source(e, env, li) => {
                let env = self.context(e, env)?;
                self.k.thunk(e, env, li)
            }
        }
    }

    fn function(&mut self, term: Term) -> R<Function> {
        let term = self.resolve(term)?;
        if let Term::Source(e, env, li) = term
            && let Some((dom, body)) = self
                .k
                .exprs
                .get(e, self.k.b)?
                .pi_operands(self.k.exprs, self.k.b)?
        {
            return Ok(Function::Pi { dom, body, env, li });
        }
        let v = self.eval(term)?;
        let w = self.k.pi_like(v)?;
        Ok(match self.k.vals[w as usize] {
            Val::Pi(c) => Function::Pi {
                dom: c.dom,
                body: c.body,
                env: Env::Native(c.env),
                li: c.li,
            },
            Val::Arrow { dom, cod } => Function::Arrow { dom, cod },
            Val::LamTy(_) => Function::LambdaType(w),
            _ => return no(),
        })
    }

    fn domain(&mut self, f: Function) -> R<Term> {
        Ok(match f {
            Function::Pi { dom, env, li, .. } => Term::Source(dom, env, li),
            Function::Arrow { dom, .. } => Term::Value(dom),
            Function::LambdaType(v) => Term::Value(self.k.binder_dom(v)?),
        })
    }

    fn apply(&mut self, f: Function, arg: Term) -> R<Term> {
        self.event(Event::Apply);
        Ok(match f {
            Function::Pi { body, env, li, .. } => {
                let row = self.k.exprs.get(body, self.k.b)?;
                let env = if row.loose_range() == 0 {
                    Env::Native(0)
                } else {
                    // Preserve outer de Bruijn offsets without materializing
                    // a discarded argument when native conversion is needed.
                    let arg = match row.plain_binding_mask() {
                        Some(mask) if mask & 1 == 0 => Term::Value(0),
                        _ => arg,
                    };
                    self.bind(env, arg)?
                };
                Term::Source(body, env, li)
            }
            Function::Arrow { cod, .. } => Term::Value(cod),
            Function::LambdaType(v) => {
                let av = self.thunk(arg)?;
                Term::Value(self.k.instantiate(v, av)?)
            }
        })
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
