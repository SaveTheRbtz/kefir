//! Compile small substitutions within a worker's graph.
//!
//! A named definition has already passed formation. Its program supplies the
//! literal lambda prefix from the call's arguments. A Pi program instead
//! checks each argument against the instantiated domain before using it.
//! Only a Pi program can verify original operands without building the call.
//!
//! A closed operand is an ordinary value ID under the exact owner's universe
//! instance. An open operand indexes this invocation's arguments. Programs
//! never refer to the compiler's stack or another graph. Restoring a graph
//! preserves its code, edges and value IDs together.
use super::*;

// The WHNF slot can hold a value, NONE, or a tag with the high bit set.
// Use one-based offsets. A real WHNF always replaces a program.
const UNSUPPORTED: u32 = TYPED_BIT;
const SEEN_ONCE: u32 = NONE - 1;
fn address(tag: u32) -> Option<usize> {
    if tag > UNSUPPORTED && tag < SEEN_ONCE {
        Some(((tag ^ TYPED_BIT) - 1) as usize)
    } else {
        None
    }
}

// One expression per domain and result. Values below CALL are literals
// or argument indices. A postfix CALL | n consumes a head and n > 0
// arguments. When the whole expression is one call on leaves, swap its
// head with its opcode. The leading CALL then allows direct execution.
// A signature bitmap delimits its domain programs. PROJECT has
// two immediate words. A binder stores body, instance and capture mask.
// Bound visits independently of emission so a deep
// left spine cannot consume an unbounded stack before its first output.
pub(super) const WORDS: usize = u32::BITS as usize;
const CALL: u32 = 3 << 30;
// A result too large for the remaining code can still use the compiled
// domains. Its final argument precedes the opcode, source and instance.
const OPEN: u32 = u32::MAX - 3;
const BIND_PI: u32 = u32::MAX - 2;
const BIND_LAMBDA: u32 = u32::MAX - 1;
const PROJECT: u32 = u32::MAX;
struct Program {
    words: [u32; WORDS],
    len: usize,
    left: usize,
    inputs: u32,
    li: u32,
}
impl Program {
    fn new(inputs: u32, li: u32) -> Self {
        Self {
            words: [0; WORDS],
            len: 0,
            left: WORDS,
            inputs,
            li,
        }
    }

    fn emit(&mut self, word: u32) -> bool {
        if self.len == WORDS {
            return false;
        }
        self.words[self.len] = word;
        self.len += 1;
        true
    }
}

// One bit ends each domain after the first and one ends the result.
// The two words immediately after the code hold the last verified span
// and the mask of operands whose values the program never reads.
#[derive(Clone, Copy)]
struct Signature {
    first: Id,
    start: usize,
    ends: u32,
}

impl Signature {
    #[inline(always)]
    fn next_domain(&mut self) -> usize {
        let end = self.start + self.ends.trailing_zeros() as usize + 1;
        self.ends &= self.ends - 1;
        end
    }

    fn arity(self) -> u32 {
        self.ends.count_ones()
    }

    fn end(self) -> usize {
        self.start + (u32::BITS - self.ends.leading_zeros()) as usize
    }
}

enum Call<'a> {
    Graph(Args),
    // Reuse the source spine as registers. Only the checked prefix
    // contains graph IDs, with NONE in place of omitted operands.
    Source(&'a mut [u32], u32),
}

impl Call<'_> {
    fn prefix(&self, len: u32) -> Tail<'_> {
        match self {
            Self::Graph(args) => Tail::Span(args.take(len)),
            Self::Source(ids, _) => Tail::Input(&ids[..len as usize]),
        }
    }
}

impl<'w> Dag<'_, '_, 'w, '_> {
    // Only delta on a validated definition may enter with unchecked domains.
    pub(super) fn named_beta(&mut self, h: Id, s: Scope, args: Args) -> R<Id> {
        debug_assert_eq!(s.env, 0);
        debug_assert_ne!(s.li, NONE);
        if self.preserve_syntax {
            return self.beta(s, args);
        }
        let mut tag = self.info(h).whnf;
        if tag == NONE {
            tag = self.compile_delta(s, args.len)?;
            // A shorter call or an unfinished compilation cannot publish.
            if tag != NONE && self.info(h).whnf == NONE {
                self.info_mut(h)?.whnf = tag;
            }
        }
        let Some(start) = address(tag) else {
            cache_event!(DagProgramRun, lookup(false));
            return self.beta(s, args);
        };
        let header = self.h.code[start];
        let inputs = header >> 8;
        if args.len < inputs {
            cache_event!(DagProgramRun, lookup(false));
            return self.beta(s, args);
        }
        cache_event!(DagProgramRun, lookup(true));
        cache_event!(DagProgramWords, score(true, u64::from(inputs)));
        // Preserve the beta span. Charge all additional instruction reads.
        let len = header & 255;
        self.k.steps_by(u64::from(inputs) + 1 + u64::from(len))?;
        let pc = start + 1;
        cache_event!(DeltaFlat, lookup(self.h.code[pc] >= CALL));
        let value = self.run_piece(pc, pc + len as usize, Tail::Span(args.take(inputs)), NONE)?;
        self.apps_from(value, args.after(inputs))
    }

    #[inline(always)]
    fn run_signature(&mut self, mut sig: Signature, mut call: Call<'_>, expected: Id) -> R<Id> {
        let arity = sig.arity();
        cache_event!(SignatureLength, score(true, u64::from(arity)));
        let last_span = sig.end();
        self.k
            .steps_by((last_span - sig.start) as u64 + 2 * u64::from(arity))?;
        // Graph spans can compare the entire prefix before interpreting
        // any domains. Source operands become comparable one at a time.
        let prior = Args {
            start: self.h.code[last_span],
            len: arity,
        };
        let mut matching = prior.start != NONE;
        let mut checked = 0;
        if matching && let Call::Graph(args) = call {
            checked = self
                .slice(args)
                .iter()
                .zip(self.slice(prior))
                .take_while(|(x, y)| x == y)
                .count() as u32;
        }
        let check_only = self.h.code[last_span + 1];
        // The first domain is already instantiated and has no code.
        let mut pc = sig.start;
        for _ in 1..checked {
            pc = sig.next_domain();
        }
        for i in checked..arity {
            let end = if i == 0 { pc } else { sig.next_domain() };
            let term = match &mut call {
                Call::Graph(args) => Term::Value(self.arg(*args, i)),
                Call::Source(ids, env) => {
                    let slot = &mut ids[i as usize];
                    let e = ExprId::from_stored_original(*slot);
                    let term = if check_only & (1 << i) != 0 {
                        *slot = NONE;
                        self.source_term(e, *env, if i == 0 { sig.first } else { NONE })?
                    } else {
                        *slot = self.read::<true>(e, *env, NONE)?;
                        Term::Value(*slot)
                    };
                    if matching && matches!(term, Term::Value(v) if v == self.arg(prior, i)) {
                        pc = end;
                        continue;
                    }
                    matching = false;
                    term
                }
            };
            if i == 0 {
                self.check_term(term, sig.first)?;
            } else {
                let flat = self.h.code[pc] >= CALL;
                cache_event!(SignatureFlat, lookup(flat));
                // Lambdas need a domain. Other operands can supply their
                // intrinsic type to avoid constructing a matching domain.
                let hint = match term {
                    Term::Verified(ty) => ty,
                    Term::Value(v) if flat => {
                        let ty = self.info(v).ty();
                        if ty == NONE && !matches!(self.node(v), Node::Lam(..)) {
                            self.infer(v)?
                        } else {
                            ty
                        }
                    }
                    _ => NONE,
                };
                if flat {
                    cache_event!(SignatureHint, lookup(hint != NONE));
                }
                let domain = self.run_piece(pc, end, call.prefix(i), hint)?;
                if hint == NONE {
                    self.check(term.value()?, domain)?;
                } else if hint != domain {
                    self.verify_equal(hint, domain)?;
                }
            }
            pc = end;
        }
        cache_event!(SignatureFlat, lookup(self.h.code[pc] >= CALL));
        if self.h.code[pc] >= CALL {
            cache_event!(SignatureHint, lookup(expected != NONE));
        }
        let result = self.run_piece(pc, last_span, call.prefix(arity), expected)?;
        // A nested check can grow code. Publish only permanent spans.
        if let Call::Graph(args) = call {
            self.h.code[last_span] = args.start;
        }
        Ok(result)
    }

    #[inline]
    fn operand(&self, op: u32, args: Tail<'_>) -> R<Id> {
        debug_assert!(op < CALL);
        if op < TYPED_BIT {
            return Ok(op);
        }
        let i = op ^ TYPED_BIT;
        match args {
            Tail::Span(span) => Ok(self.arg(span, i)),
            Tail::Input(ids) => ids
                .get(i as usize)
                .copied()
                .filter(|&v| v != NONE)
                .ok_or(KErr::Unsupported),
        }
    }

    // Resolve the operands once, whether the hint matches or we need
    // to build the application. A typed lambda must still beta-reduce.
    #[inline]
    fn run_flat(&mut self, pc: usize, end: usize, args: Tail<'_>, hint: Id) -> R<Id> {
        let n = end - pc - 2;
        debug_assert_eq!(self.h.code[pc], CALL | n as u32);
        let f = self.operand(self.h.code[end - 1], args)?;
        let mut actual = [0; MAX_ARITY];
        let actual = &mut actual[..n];
        for (i, value) in actual.iter_mut().enumerate() {
            *value = self.operand(self.h.code[pc + 1 + i], args)?;
        }
        if hint != NONE {
            let hit = if let Node::App(head, span, _) = self.node(hint)
                && head == f
                && span.len as usize == n
                && !matches!(self.node(f), Node::Lam(..))
            {
                self.k.steps_by(1 + u64::from(span.len))?;
                self.slice(span) == actual
            } else {
                false
            };
            cache_event!(SignatureIdentity, lookup(hit));
            if hit {
                return Ok(hint);
            }
        }
        self.program_call(f, actual)
    }

    #[inline]
    fn program_call(&mut self, f: Id, actual: &[Id]) -> R<Id> {
        // Use exactly the typed application constructor in build(false).
        // Even a matching original lambda application must beta-reduce.
        if let Node::Lam(_, scope) = self.node(f) {
            self.k.enter()?;
            let v = self.template_call(scope, actual);
            self.k.leave();
            return v;
        }
        self.apps(f, actual)
    }

    #[inline]
    fn run_piece(&mut self, pc: usize, end: usize, args: Tail<'_>, hint: Id) -> R<Id> {
        if end == pc + 1 {
            self.operand(self.h.code[pc], args)
        } else if self.h.code[pc] >= CALL {
            self.run_flat(pc, end, args, hint)
        } else {
            self.run_nested(pc, end, args)
        }
    }

    // Read by offset. A nested call can grow the code vector and
    // invalidate a slice. Compilation emits only complete expressions,
    // each leaving exactly one value, and every push costs a word.
    fn run_nested(&mut self, mut pc: usize, end: usize, args: Tail<'_>) -> R<Id> {
        let mut stack = [0; WORDS];
        let mut top = 0;
        while pc < end {
            let op = self.h.code[pc];
            pc += 1;
            if op < CALL {
                stack[top] = self.operand(op, args)?;
                top += 1;
            } else if op >= OPEN {
                if op == PROJECT {
                    let ci = self.h.code[pc];
                    let field = self.h.code[pc + 1];
                    pc += 2;
                    stack[top - 1] = self.template_projection(ci, field, stack[top - 1])?;
                } else if op == OPEN {
                    debug_assert_eq!(top, 1);
                    debug_assert_eq!(pc + 2, end);
                    let Tail::Span(prefix) = args else {
                        return no();
                    };
                    return self.open_result(pc, prefix, stack[0]);
                } else {
                    // A domain can refer only to arguments checked before it.
                    let d = stack[top - 1];
                    stack[top - 1] = self.build_binder(op, pc, d, args)?;
                    pc += 3;
                }
            } else {
                let n = (op ^ CALL) as usize;
                let base = top - n - 1;
                let f = stack[base];
                let actual = &stack[base + 1..top];
                stack[base] = self.program_call(f, actual)?;
                top = base + 1;
            }
        }
        debug_assert_eq!(top, 1);
        Ok(stack[0])
    }

    #[inline(never)]
    fn open_result(&mut self, pc: usize, prefix: Args, last: Id) -> R<Id> {
        let body = ExprId::from_stored_original(self.h.code[pc]);
        let li = self.h.code[pc + 1];
        let row = self.k.exprs.get(body, self.k.b)?;
        let depth = row.loose_range();
        if li == NONE || depth > prefix.len || row.has_free() {
            return no();
        }
        cache_event!(SignatureOpen, score(true, u64::from(prefix.len)));
        self.open_arguments(row, li, prefix, last)
    }

    #[inline]
    pub(super) fn open_arguments(
        &mut self,
        row: Expression<'w>,
        li: u32,
        prefix: Args,
        last: Id,
    ) -> R<Id> {
        let body = row.id();
        let depth = row.loose_range();
        debug_assert!(li != NONE && depth <= prefix.len && !row.has_free());
        // Extend only as far as the oldest captured input. Zero in an
        // absent position is the same placeholder used by extend_for_body.
        // Keep the newest binding pending through the usual body probe.
        self.k.steps_by(u64::from(depth))?;
        let mask = row.plain_binding_mask();
        let mut env = 0;
        for i in (1..depth).rev() {
            let value = if mask.is_some_and(|m| m >> i & 1 == 0) {
                0
            } else {
                self.arg(prefix, prefix.len - 1 - i)
            };
            env = self.push(env, value)?;
        }
        self.open_body(Scope { body, env, li }, row, last)
    }

    // A conversion-only query starts with a separate typing premise.
    // An existing signature can supply just the result of substitution.
    // This never checks an argument or verifies the application.
    // The high bit on whnf also identifies delta programs, so check
    // that this is a Pi before interpreting the arity bitmap.
    #[inline]
    pub(super) fn signature_result(&mut self, ty: Id, args: Args) -> R<Option<Id>> {
        let Some(sig) = self.signature(ty, args.len) else {
            return Ok(None);
        };
        let arity = sig.arity();
        let prior = sig.ends ^ (1 << sig.ends.ilog2());
        let pc = Signature { ends: prior, ..sig }.end();
        let end = sig.end();
        self.k.steps_by((end - pc) as u64)?;
        let value = self.run_piece(pc, end, Tail::Span(args.take(arity)), NONE)?;
        if arity == args.len {
            Ok(Some(value))
        } else {
            self.applied_tail::<false>(value, args.after(arity))
                .map(Some)
        }
    }

    #[inline(always)]
    fn signature(&self, ty: Id, len: u32) -> Option<Signature> {
        if ty == NONE {
            return None;
        }
        let at = address(self.info(ty).whnf)?;
        let Node::Pi(first, _) = self.node(ty) else {
            return None;
        };
        let sig = Signature {
            first,
            start: at + 1,
            ends: self.h.code[at],
        };
        (sig.arity() <= len).then_some(sig)
    }

    // Decide eligibility before touching any operand. After that point
    // a failure belongs to this judgment and must propagate.
    #[inline(never)]
    pub(super) fn direct_signature(
        &mut self,
        f: Id,
        ids: &mut [u32],
        env: u32,
        expected: Id,
    ) -> R<Option<Id>> {
        let len = ids.len() as u32;
        let Some(sig) = self.signature(self.info(f).ty(), len) else {
            return Ok(None);
        };
        if sig.arity() != len || self.h.code[sig.end() + 1] == 0 {
            return Ok(None);
        }
        // As in applied_type, plus one word for the demand mask.
        self.k.steps_by(2 + u64::from(len))?;
        self.k.b.observe(crate::resource::Event::Inferences, 1);
        cache_event!(SignatureTail, lookup(false));
        let result = self.run_signature(sig, Call::Source(ids, env), expected)?;
        cache_event!(SignatureDone, lookup(true));
        Ok(Some(result))
    }

    pub(super) fn signature_plan(&mut self, ty: Id, args: Args, expected: Id) -> R<Option<Id>> {
        if !(1..=u32::BITS).contains(&args.len) {
            return Ok(None);
        }
        // Only graph calls drive compilation, and only on reuse.
        let prior = self.info(ty).whnf;
        if matches!(prior, NONE | SEEN_ONCE) {
            let Node::Pi(_, s) = self.node(ty) else {
                return Ok(None);
            };
            if s.li == NONE || s.env != 0 {
                return Ok(None);
            }
            if prior == NONE {
                self.info_mut(ty)?.whnf = SEEN_ONCE;
                return Ok(None);
            }
            let tag = self.compile_signature(s, args.len)?;
            if tag == NONE {
                return Ok(None);
            }
            cache_event!(SignaturePlan, lookup(tag != UNSUPPORTED));
            if self.info(ty).whnf == SEEN_ONCE {
                self.info_mut(ty)?.whnf = tag;
            }
        }
        let Some(sig) = self.signature(ty, args.len) else {
            return Ok(None);
        };
        let arity = sig.arity();
        // An opaque result may expose more Pi binders. The expectation
        // concerns the final result, never an intermediate prefix.
        let exact = arity == args.len;
        cache_event!(SignatureTail, lookup(!exact));
        let hint = if exact { expected } else { NONE };
        let value = self.run_signature(sig, Call::Graph(args.take(arity)), hint)?;
        if exact {
            Ok(Some(value))
        } else {
            self.applied_tail::<true>(value, args.after(arity))
                .map(Some)
        }
    }

    #[inline(never)]
    fn compile_signature(&mut self, s: Scope, len: u32) -> R<u32> {
        let mut p = Program::new(1, s.li);
        let mut ends = 0;
        let mut body = s.body;
        let mut check_only = 0;
        let row = loop {
            let row = self.k.exprs.get(body, self.k.b)?;
            // The remaining telescope includes every later domain and the
            // result. Only a proven absence lets us omit the argument value.
            if row.ignores_innermost_binder() {
                check_only |= 1 << (p.inputs - 1);
            }
            if p.inputs < len {
                self.k.step()?;
            }
            let Some((dom, cod)) = row.pi_operands(self.k.exprs, self.k.b)? else {
                break row;
            };
            // A partial call must leave compilation open for a longer one.
            if p.inputs == len {
                return Ok(NONE);
            }
            if !self.compile_piece(&mut p, dom, true)? {
                return Ok(UNSUPPORTED);
            }
            ends |= 1 << (p.len - 1);
            p.inputs += 1;
            body = cod;
        };
        let start = p.len;
        if !self.compile_piece(&mut p, body, true)? {
            // Discard only the incomplete piece. No partial domain can
            // reach this point or supply a typing premise.
            p.len = start;
            check_only = 0;
            // OPEN can capture only arguments of this call. A generated
            // signature may also refer to checked locals. In that case
            // leave the application to the graph's ordinary Pi traversal.
            if p.inputs == 1
                || row.has_free()
                || row.loose_range() > p.inputs
                || !p.emit(TYPED_BIT | (p.inputs - 1))
                || !p.emit(OPEN)
                || !p.emit(body.slot())
                || !p.emit(s.li)
            {
                return Ok(UNSUPPORTED);
            }
        }
        ends |= 1u32 << (p.len - 1);
        self.k.step()?;
        self.save_program(&p, ends, &[NONE, check_only])
    }

    // A program can offer its checked prefix directly as the captures.
    // Later arguments may still be unchecked and must stay out of scope.
    #[inline(never)]
    fn build_binder(&mut self, op: u32, pc: usize, domain: Id, args: Tail<'_>) -> R<Id> {
        let body = ExprId::from_stored_original(self.h.code[pc]);
        let li = self.h.code[pc + 1];
        let mask = self.h.code[pc + 2];
        let scope = Scope { body, env: 0, li };
        cache_event!(DagProgramBinder, lookup(op == BIND_LAMBDA));
        self.captured_binder(
            op == BIND_LAMBDA,
            domain,
            scope,
            u64::from(mask),
            Some(args),
        )
    }

    #[inline(never)]
    fn compile_delta(&mut self, s: Scope, supplied: u32) -> R<u32> {
        let mut e = s.body;
        let mut inputs = 1;
        loop {
            self.k.step()?;
            let n = self.k.exprs.get(e, self.k.b)?;
            let Some((_, next)) = n.lambda_operands(self.k.exprs, self.k.b)? else {
                break;
            };
            if inputs == supplied {
                return Ok(NONE);
            }
            if inputs == u32::BITS {
                return Ok(UNSUPPORTED);
            }
            inputs += 1;
            e = next;
        }
        let mut p = Program::new(inputs, s.li);
        let ok = self.compile_piece(&mut p, e, true)?;
        cache_event!(DagProgram, lookup(ok));
        if !ok {
            return Ok(UNSUPPORTED);
        }
        // A definition has a single body and no domain checks.
        self.save_program(&p, (p.inputs << 8) | p.len as u32, &[])
    }

    fn save_program(&mut self, p: &Program, header: u32, suffix: &[u32]) -> R<u32> {
        let code = &mut self.h.code;
        let at = code.len();
        if at >= (SEEN_ONCE - TYPED_BIT - 1) as usize {
            return Ok(UNSUPPORTED);
        }
        room(self.k.b, &mut self.reserved, code, p.len + 1 + suffix.len())?;
        code.push(header);
        code.extend_from_slice(&p.words[..p.len]);
        code.extend_from_slice(suffix);
        Ok(TYPED_BIT | (at as u32 + 1))
    }

    // A leaf emits a single word. Read it in its consumer's frame,
    // keeping the visit limit independent of the number of emitted words.
    #[inline(always)]
    fn compile_piece(&mut self, p: &mut Program, e: ExprId, root: bool) -> R<bool> {
        if p.len == WORDS || p.left == 0 {
            return Ok(false);
        }
        p.left -= 1;
        let n = self.k.exprs.get(e, self.k.b)?;
        if n.has_free() {
            self.k.step()?;
            return Ok(false);
        }
        if let Some(i) = n.bound_index() {
            self.k.step()?;
            return Ok(i < p.inputs && p.emit(TYPED_BIT | (p.inputs - 1 - i)));
        }
        self.k.enter()?;
        let result = if !n.has_loose_bvars() {
            debug_assert_ne!(p.li, NONE);
            self.read_row::<false>(n, 0, p.li).map(|id| p.emit(id))
        } else {
            self.compile_node(p, n, root)
        };
        self.k.leave();
        result
    }

    fn compile_node(&mut self, p: &mut Program, n: Expression<'w>, root: bool) -> R<bool> {
        if n.is_application() {
            // Match the inline application width. Wider source spines
            // follow their usual constructor, including its beta policy.
            let mut operands = [0; MAX_ARITY + 1];
            let (node, args) = self.spine(n, &mut operands)?;
            let arity = args.len();
            self.k.steps_by(arity as u64)?;
            if arity > MAX_ARITY {
                return Ok(false);
            }
            let start = p.len;
            if !self.compile_piece(p, node.id(), false)? {
                return Ok(false);
            }
            for &x in args.iter() {
                if !self.compile_piece(p, ExprId::from_stored_original(x), false)? {
                    return Ok(false);
                }
            }
            let mut op = CALL | arity as u32;
            // Each operand emits at least one word. Equality proves they
            // are all leaves, without mistaking an immediate for an opcode.
            // Nested calls retain the postfix format of their parent.
            if root && p.len - start == arity + 1 {
                std::mem::swap(&mut op, &mut p.words[start]);
            }
            return Ok(p.emit(op));
        }
        let (op, domain, body) = match n.kind(self.k.exprs, self.k.levels, self.k.b)? {
            ExprKind::Projection(name, field, x) => {
                let ci = self.k.const_info(name)?;
                return Ok(self.compile_piece(p, x, false)?
                    && p.emit(PROJECT)
                    && p.emit(ci)
                    && p.emit(field));
            }
            ExprKind::Lambda(_, d, b, _) => (BIND_LAMBDA, d, b),
            ExprKind::Pi(_, d, b, _) => (BIND_PI, d, b),
            _ => return Ok(false),
        };
        // Only compile the domain at this depth. A nested body can have
        // a very different context, so retain its original syntax.
        let row = self.k.exprs.get(body, self.k.b)?;
        let Some(mask) = row.plain_binding_mask() else {
            return Ok(false);
        };
        let parents = mask >> 1;
        if u32::BITS - parents.leading_zeros() > p.inputs {
            return Ok(false);
        }
        let li = if row.has_param() { p.li } else { 0 };
        Ok(self.compile_piece(p, domain, false)?
            && p.emit(op)
            && p.emit(body.slot())
            && p.emit(li)
            && p.emit(parents))
    }
}

#[cfg(test)]
mod tests;
