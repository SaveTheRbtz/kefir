//! Compile small substitutions within a worker's graph.
//!
//! A named definition has already passed formation. Its program supplies the
//! literal lambda prefix from the call's arguments. A Pi program instead
//! checks each argument against the instantiated domain before using it.
//! Neither program can satisfy a request to read original syntax.
//!
//! A closed operand is an ordinary value ID under the exact owner's universe
//! instance. An open operand indexes this invocation's arguments. Programs
//! never refer to the compiler's stack or another graph. Each Pi program
//! ends with the edge offset of its last verified argument list, or NONE.
//! Restoring a graph preserves its code, edges and value IDs together.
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
        self.k.steps_by(u64::from(inputs) + 1)?;
        let len = header & 255;
        self.k.steps_by(u64::from(len))?;
        let pc = start + 1;
        let end = pc + len as usize;
        let flat = self.h.code[pc] >= CALL;
        cache_event!(DeltaFlat, lookup(flat));
        let value = if flat {
            self.run_flat(pc, end, args)?
        } else {
            self.run_piece(pc, end, args, inputs)?
        };
        self.apps_from(value, args.after(inputs))
    }

    // A signature omits the already evaluated first domain. One bit
    // marks the last word of each later domain and of the result, so
    // the bitmap alone gives both the arity and the program length.
    #[inline]
    fn run_signature(
        &mut self,
        start: usize,
        mut ends: u32,
        args: Args,
        first: Id,
        expected: Id,
    ) -> R<Id> {
        let len = u32::BITS - ends.leading_zeros();
        // The previous successful call used the same instantiated Pi.
        // Before the first unequal operand its domains and judgments match.
        let last_span = start + len as usize;
        // Charge the words, the span lookup, every comparison and each
        // boundary, even when the matching prefix skips a domain.
        self.k.steps_by(u64::from(len) + 2 * u64::from(args.len))?;
        let mut checked = 0;
        let previous = self.h.code[last_span];
        if previous != NONE {
            let prior = Args {
                start: previous,
                len: args.len,
            };
            for (&x, &y) in self.slice(args).iter().zip(self.slice(prior)) {
                if x != y {
                    break;
                }
                checked += 1;
            }
        }
        let mut pc = start;
        if checked == 0 {
            self.check(self.arg(args, 0), first)?;
            checked = 1;
        } else if checked > 1 {
            // The first domain has no program piece. Consume exactly
            // checked - 1 boundaries, always leaving the result piece.
            for _ in 2..checked {
                ends &= ends - 1;
            }
            pc = start + ends.trailing_zeros() as usize + 1;
            ends &= ends - 1;
        }
        let result = loop {
            let end = start + ends.trailing_zeros() as usize + 1;
            ends &= ends - 1;
            // Only literals and argument indices can stand alone.
            cache_event!(SignatureFlat, lookup(self.h.code[pc] >= CALL));
            let value = if end == pc + 1 {
                self.operand(self.h.code[pc], args)
            } else if self.h.code[pc] >= CALL {
                // The last piece computes the result. Only a full
                // structural match can reuse the caller's expectation.
                let hint = if ends == 0 {
                    expected
                } else {
                    let arg = self.arg(args, checked);
                    // A lambda can use the domain to check its body.
                    // For other terms, finish checking the original before
                    // comparing its type. A conversion-only memo is insufficient.
                    let ty = self.info(arg).ty();
                    if ty == NONE && !matches!(self.node(arg), Node::Lam(..)) {
                        self.infer(arg)?
                    } else {
                        ty
                    }
                };
                cache_event!(SignatureHint, lookup(hint != NONE));
                if hint != NONE && self.matches_flat(pc, end, args, hint)? {
                    if ends == 0 {
                        break hint;
                    }
                    // Only a verified type can reach this point.
                    checked += 1;
                    pc = end;
                    continue;
                }
                let domain = self.run_flat(pc, end, args)?;
                if ends != 0 && hint != NONE {
                    // The hint is the verified intrinsic type of this very
                    // operand. Neither substitution nor conversion can
                    // change that judgment. Finish it without deriving twice.
                    self.verify_equal(hint, domain)?;
                    checked += 1;
                    pc = end;
                    continue;
                }
                domain
            } else {
                self.run_piece(pc, end, args, checked)?
            };
            if ends == 0 {
                debug_assert_eq!(checked, args.len);
                break value;
            }
            self.check(self.arg(args, checked), value)?;
            checked += 1;
            pc = end;
        };
        // A nested check might have replaced this span or grown code.
        // Publish by index only after the entire call succeeds.
        self.h.code[last_span] = args.start;
        Ok(result)
    }

    #[inline]
    fn operand(&self, op: u32, args: Args) -> Id {
        debug_assert!(op < CALL);
        if op < TYPED_BIT {
            op
        } else {
            self.arg(args, op ^ TYPED_BIT)
        }
    }

    // Compare a verified type or supplied result directly with a flat
    // signature. A typed application with a lambda head must still beta
    // reduce. The compiler restricts every index to the checked prefix.
    #[inline]
    fn matches_flat(&mut self, pc: usize, end: usize, args: Args, ty: Id) -> R<bool> {
        let n = end - pc - 2;
        debug_assert_eq!(self.h.code[pc], CALL | n as u32);
        let hit = if let Node::App(head, span, _) = self.node(ty)
            && span.len as usize == n
            && self.operand(self.h.code[end - 1], args) == head
            && !matches!(self.node(head), Node::Lam(..))
        {
            self.k.steps_by(1 + u64::from(span.len))?;
            self.h.code[pc + 1..end - 1]
                .iter()
                .zip(self.slice(span))
                .all(|(&op, &word)| self.operand(op, args) == word)
        } else {
            false
        };
        cache_event!(SignatureIdentity, lookup(hit));
        Ok(hit)
    }

    // All interior words select arguments directly. Resolve them before
    // any operation that could grow the edge or code array.
    #[inline]
    fn run_flat(&mut self, pc: usize, end: usize, args: Args) -> R<Id> {
        let n = end - pc - 2;
        debug_assert_eq!(self.h.code[pc], CALL | n as u32);
        let f = self.operand(self.h.code[end - 1], args);
        let mut actual = [0; MAX_ARITY];
        let actual = &mut actual[..n];
        for (i, value) in actual.iter_mut().enumerate() {
            *value = self.operand(self.h.code[pc + 1 + i], args);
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

    // Read by offset. A nested call can grow the code vector and
    // invalidate a slice. Compilation emits only complete expressions,
    // each leaving exactly one value, and every push costs a word.
    fn run_piece(&mut self, mut pc: usize, end: usize, args: Args, inputs: u32) -> R<Id> {
        let mut stack = [0; WORDS];
        let mut top = 0;
        while pc < end {
            let op = self.h.code[pc];
            pc += 1;
            if op < CALL {
                stack[top] = self.operand(op, args);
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
                    return self.open_result(pc, args.take(inputs), stack[0]);
                } else {
                    // A domain can refer only to arguments checked before it.
                    let d = stack[top - 1];
                    stack[top - 1] = self.build_binder(op, pc, d, args, inputs)?;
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
        let Some(at) = address(self.info(ty).whnf) else {
            return Ok(None);
        };
        if !matches!(self.node(ty), Node::Pi(..)) {
            return Ok(None);
        }
        let ends = self.h.code[at];
        let arity = ends.count_ones();
        if arity > args.len {
            return Ok(None);
        }
        // The highest set bit ends the result. Clear it to locate the
        // previous boundary. A unary program has no preceding domain.
        let bits = u32::BITS - ends.leading_zeros();
        let prior = ends ^ (1 << (bits - 1));
        let pc = at + 1 + (u32::BITS - prior.leading_zeros()) as usize;
        let end = at + 1 + bits as usize;
        self.k.steps_by((end - pc) as u64)?;
        let prefix = args.take(arity);
        let value = if pc + 1 == end {
            self.operand(self.h.code[pc], prefix)
        } else if self.h.code[pc] >= CALL {
            self.run_flat(pc, end, prefix)?
        } else {
            self.run_piece(pc, end, prefix, arity)?
        };
        if arity == args.len {
            Ok(Some(value))
        } else {
            self.applied_tail::<false>(value, args.after(arity))
                .map(Some)
        }
    }

    // A Pi may share an instantiated signature with several heads.
    // Compile its literal domains. Reuse a judgment only for an exact
    // argument in the same instantiated domain, after checking all premises.
    #[inline]
    pub(super) fn signature_plan(&mut self, ty: Id, args: Args, expected: Id) -> R<Option<Id>> {
        let Node::Pi(first, s) = self.node(ty) else {
            return Ok(None);
        };
        if s.li == NONE || s.env != 0 || args.len > u32::BITS || args.len == 0 {
            return Ok(None);
        }
        let mut tag = self.info(ty).whnf;
        if tag == NONE {
            self.info_mut(ty)?.whnf = SEEN_ONCE;
            return Ok(None);
        }
        if tag == SEEN_ONCE {
            tag = self.compile_signature(s, args.len)?;
            if tag == NONE {
                return Ok(None);
            }
            cache_event!(SignaturePlan, lookup(tag != UNSUPPORTED));
            // If resolving closed constants populated the actual WHNF, leave
            // that result in place. No unfinished program is visible.
            if self.info(ty).whnf == SEEN_ONCE {
                self.info_mut(ty)?.whnf = tag;
            }
        }
        let Some(at) = address(tag) else {
            return Ok(None);
        };
        let ends = self.h.code[at];
        let arity = ends.count_ones();
        if arity > args.len {
            return Ok(None);
        }
        cache_event!(SignatureLength, score(true, u64::from(arity)));
        cache_event!(SignatureTail, lookup(arity < args.len));
        if arity == args.len {
            return self
                .run_signature(at + 1, ends, args, first, expected)
                .map(Some);
        }
        // An opaque result type can expose more Pi binders. The caller's
        // expectation concerns the last argument, never this intermediate
        // result. Only the already checked prefix is in its scope.
        let value = self.run_signature(at + 1, ends, args.take(arity), first, NONE)?;
        self.applied_tail::<true>(value, args.after(arity))
            .map(Some)
    }

    #[inline(never)]
    fn compile_signature(&mut self, s: Scope, len: u32) -> R<u32> {
        let mut p = Program::new(1, s.li);
        let mut ends = 0;
        let mut body = s.body;
        while p.inputs < len {
            self.k.step()?;
            let row = self.k.exprs.get(body, self.k.b)?;
            let Some((dom, cod)) = row.pi_operands(self.k.exprs, self.k.b)? else {
                // Compile the literal part once. Continue through the
                // actual result type only after checking this prefix.
                break;
            };
            if !self.compile_piece(&mut p, dom, true)? {
                return Ok(UNSUPPORTED);
            }
            // Every successful piece emits at least one word. Even a
            // projection or binder ends after all its immediate words.
            ends |= 1u32 << (p.len - 1);
            p.inputs += 1;
            body = cod;
        }
        // A partial use may precede a complete use. Don't disable the
        // signature merely because this particular call stopped too soon.
        let row = self.k.exprs.get(body, self.k.b)?;
        if row.pi_operands(self.k.exprs, self.k.b)?.is_some() {
            return Ok(NONE);
        }
        let start = p.len;
        if !self.compile_piece(&mut p, body, true)? {
            // Discard only the incomplete piece. No partial domain can
            // reach this point or supply a typing premise.
            p.len = start;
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
        self.save_program(&p, ends, &[NONE])
    }

    // A program can offer its checked prefix directly as the captures.
    // Later arguments may still be unchecked and must stay out of scope.
    #[inline(never)]
    fn build_binder(&mut self, op: u32, pc: usize, domain: Id, args: Args, inputs: u32) -> R<Id> {
        let body = ExprId::from_stored_original(self.h.code[pc]);
        let li = self.h.code[pc + 1];
        let mask = self.h.code[pc + 2];
        let scope = Scope { body, env: 0, li };
        cache_event!(DagProgramBinder, lookup(op == BIND_LAMBDA));
        self.captured_binder(
            op == BIND_LAMBDA,
            domain,
            scope,
            mask,
            Some(args.take(inputs)),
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
            self.read_scoped::<false>(n, 0, p.li, NONE)
                .map(|id| p.emit(id))
        } else {
            self.compile_node(p, n, root)
        };
        self.k.leave();
        result
    }

    fn compile_node(&mut self, p: &mut Program, n: Expression<'_>, root: bool) -> R<bool> {
        let e = n.id();
        if n.is_application() {
            // Match the inline application width. Wider source spines
            // follow their usual constructor, including its beta policy.
            let mut operands = [e; MAX_ARITY + 1];
            let mut base = operands.len();
            let mut node = n;
            while let Some((f, x)) = node.application_operands(self.k.b) {
                self.k.step()?;
                if base == 1 {
                    return Ok(false);
                }
                base -= 1;
                operands[base] = x;
                node = self.k.exprs.get(f, self.k.b)?;
            }
            let start = p.len;
            if !self.compile_piece(p, node.id(), false)? {
                return Ok(false);
            }
            for &x in &operands[base..] {
                if !self.compile_piece(p, x, false)? {
                    return Ok(false);
                }
            }
            let arity = operands.len() - base;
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
