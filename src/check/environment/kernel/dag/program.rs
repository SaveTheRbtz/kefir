//! Compile small substitutions within a worker's graph.
//!
//! A named definition has already passed formation. Its program supplies the
//! literal lambda prefix from the call's arguments. A Pi program supplies
//! substitutions for the application checker, which owns verification.
//!
//! A closed operand is an ordinary value ID under the exact owner's universe
//! instance. An open operand indexes this invocation's arguments. Programs
//! never refer to the compiler's stack or another graph. Restoring a graph
//! preserves its code, edges and value IDs together.
use super::*;

// The WHNF slot can hold a value, NONE, or a tag with the high bit set.
// Use one-based offsets. A real WHNF always replaces a program.
const UNSUPPORTED: u32 = TYPED_BIT;
fn address(tag: u32) -> Option<usize> {
    if tag > UNSUPPORTED && tag < NONE {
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
pub(super) const CALL: u32 = 3 << 30;
// A result too large for the remaining code can still use the compiled
// domains. Its final argument precedes the opcode, source and instance.
const OPEN: u32 = u32::MAX - 3;
const BIND_PI: u32 = u32::MAX - 2;
const BIND_LAMBDA: u32 = u32::MAX - 1;
const PROJECT: u32 = u32::MAX;
pub(super) struct Program {
    words: [u32; WORDS],
    len: usize,
    left: usize,
    inputs: u32,
    li: u32,
    // Only used for Pi substitutions.
    ends: u32,
    check_only: u32,
}

impl Program {
    fn new(inputs: u32, li: u32) -> Self {
        Self {
            words: [0; WORDS],
            len: 0,
            left: WORDS,
            ends: 0,
            check_only: 0,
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
pub(super) struct Signature {
    pub(super) first: Id,
    // The tag bounds the offset below 2^31. At most WORDS follow.
    pc: u32,
    ends: u32,
}

impl Signature {
    pub(super) fn arity(self) -> u32 {
        self.ends.count_ones()
    }

    pub(super) fn start(self) -> usize {
        self.pc as usize
    }

    pub(super) fn end(self) -> usize {
        self.start() + (u32::BITS - self.ends.leading_zeros()) as usize
    }

    // Domain boundaries stay relative to the current program counter.
    // The result bit always survives, so the shift is smaller than WORDS.
    pub(super) fn advance(&mut self) {
        let n = self.ends.trailing_zeros() + 1;
        self.pc += n;
        self.ends >>= n;
    }

    pub(super) fn skip_domains(&mut self) {
        let n = u32::BITS - (self.ends ^ (1 << self.ends.ilog2())).leading_zeros();
        self.pc += n;
        self.ends >>= n;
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
                self.info_mut(h).whnf = tag;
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

    #[inline]
    pub(super) fn operand(&self, op: u32, args: Tail<'_>) -> R<Id> {
        debug_assert!(op < CALL);
        if op < TYPED_BIT {
            return Ok(op);
        }
        self.argument(args, op ^ TYPED_BIT)
    }

    #[inline]
    fn argument(&self, args: Tail<'_>, i: u32) -> R<Id> {
        match args {
            Tail::Span(span) => Ok(self.arg(span, i)),
            Tail::Input(ids) => ids
                .get(i as usize)
                .copied()
                .filter(|&v| v != NONE)
                .ok_or(KErr::Unsupported),
        }
    }

    #[inline]
    fn program_call(&mut self, f: Id, actual: &[Id], hint: Id) -> R<Id> {
        // Use exactly the typed application constructor in build(false).
        // Even a matching original lambda application must beta-reduce.
        if let Node::Lam(_, scope) = self.node(f) {
            self.k.enter()?;
            let v = self.template_call(scope, actual);
            self.k.leave();
            return v;
        }
        if hint != NONE {
            let hit = if let Node::App(head, span) = self.node(hint)
                && head == f
                && span.len as usize == actual.len()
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
        self.apps(f, actual)
    }

    #[inline]
    pub(super) fn run_piece(&mut self, pc: usize, end: usize, args: Tail<'_>, hint: Id) -> R<Id> {
        self.substitute(pc, end, args, hint, |d, i| d.h.code[i])
    }

    // New pieces live on the stack. Saved pieces are read by offset,
    // since nested evaluation can grow the graph's instruction vector.
    #[inline]
    fn substitute(
        &mut self,
        pc: usize,
        end: usize,
        args: Tail<'_>,
        hint: Id,
        word: impl Fn(&Self, usize) -> u32,
    ) -> R<Id> {
        let first = word(self, pc);
        if end == pc + 1 {
            return self.operand(first, args);
        }
        if first < CALL {
            return self.run_nested(pc, end, args, hint, word);
        }
        let n = end - pc - 2;
        debug_assert_eq!(first, CALL | n as u32);
        let f = self.operand(word(self, end - 1), args)?;
        let mut actual = [0; MAX_ARITY];
        let actual = &mut actual[..n];
        for (i, value) in actual.iter_mut().enumerate() {
            *value = self.operand(word(self, pc + 1 + i), args)?;
        }
        self.program_call(f, actual, hint)
    }

    // A complete expression leaves one value. Each push costs a word.
    fn run_nested(
        &mut self,
        mut pc: usize,
        end: usize,
        args: Tail<'_>,
        hint: Id,
        word: impl Fn(&Self, usize) -> u32,
    ) -> R<Id> {
        let mut stack = [0; WORDS];
        let mut top = 0;
        while pc < end {
            let op = word(self, pc);
            pc += 1;
            if op < CALL {
                stack[top] = self.operand(op, args)?;
                top += 1;
            } else if op >= OPEN {
                if op == PROJECT {
                    let ci = word(self, pc);
                    let field = word(self, pc + 1);
                    pc += 2;
                    stack[top - 1] = self.template_projection(ci, field, stack[top - 1])?;
                } else if op == OPEN {
                    debug_assert_eq!(top, 1);
                    debug_assert_eq!(pc + 2, end);
                    return self.open_result(word(self, pc), word(self, pc + 1), args, stack[0]);
                } else {
                    // A domain can refer only to arguments checked before it.
                    let d = stack[top - 1];
                    stack[top - 1] = self.build_binder(
                        op,
                        [word(self, pc), word(self, pc + 1), word(self, pc + 2)],
                        d,
                        args,
                    )?;
                    pc += 3;
                }
            } else {
                let n = (op ^ CALL) as usize;
                let base = top - n - 1;
                let f = stack[base];
                let actual = &stack[base + 1..top];
                stack[base] = self.program_call(f, actual, if pc == end { hint } else { NONE })?;
                top = base + 1;
            }
        }
        debug_assert_eq!(top, 1);
        Ok(stack[0])
    }

    #[inline(never)]
    fn open_result(&mut self, body: u32, li: u32, prefix: Tail<'_>, last: Id) -> R<Id> {
        let body = ExprId::from_stored_original(body);
        let row = self.k.exprs.get(body, self.k.b)?;
        let depth = row.loose_range();
        if li == NONE || depth > prefix.len() || row.has_free() {
            return no();
        }
        cache_event!(SignatureOpen, score(true, u64::from(prefix.len())));
        self.open_arguments(row, li, prefix, last)
    }

    #[inline]
    pub(super) fn open_arguments(
        &mut self,
        row: Expression<'w>,
        li: u32,
        prefix: Tail<'_>,
        last: Id,
    ) -> R<Id> {
        let body = row.id();
        let depth = row.loose_range();
        debug_assert!(li != NONE && depth <= prefix.len() && !row.has_free());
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
                self.argument(prefix, prefix.len() - 1 - i)?
            };
            env = self.push(env, value)?;
        }
        self.open_body(Scope { body, env, li }, row, last)
    }

    // The WHNF tag can also refer to a delta program. Only a Pi
    // owns a signature bitmap.
    #[inline(always)]
    pub(super) fn signature(&self, ty: Id, len: u32) -> Option<Signature> {
        if ty == NONE {
            return None;
        }
        let at = address(self.info(ty).whnf)?;
        let Node::Pi(first, _) = self.node(ty) else {
            return None;
        };
        let sig = Signature {
            first,
            pc: (at + 1) as u32,
            ends: self.h.code[at],
        };
        (sig.arity() <= len).then_some(sig)
    }

    // Specialize only a demanded substitution in a closed template.
    // A lone variable or closed result already has direct evaluation.
    #[inline]
    pub(super) fn substitutions(
        &mut self,
        ty: Id,
        s: Scope,
        row: Expression<'w>,
        len: u32,
    ) -> R<Option<Program>> {
        if s.li == NONE
            || s.env != 0
            || len > u32::BITS
            || self.info(ty).whnf != NONE
            || !matches!(self.node(ty), Node::Pi(..))
        {
            return Ok(None);
        }
        if row.has_free() || row.loose_range() > 1 {
            self.info_mut(ty).whnf = UNSUPPORTED;
            return Ok(None);
        }
        if len == 1
            && (!row.has_loose_bvars()
                || row.bound_index().is_some()
                || row.pi_operands(self.k.exprs, self.k.b)?.is_some())
        {
            return Ok(None);
        }
        Ok(Some(Program::new(1, s.li)))
    }

    pub(super) fn save_signature(&mut self, ty: Id, args: Args, p: &Program) -> R<()> {
        // Recursive checks can install a program while this one is private.
        // A complete program ends one piece per input, including the result.
        if self.info(ty).whnf == NONE {
            let tag = if p.ends.count_ones() == p.inputs {
                self.save_program(p, p.ends, &[args.start, p.check_only])?
            } else {
                UNSUPPORTED
            };
            cache_event!(SignaturePlan, lookup(tag != UNSUPPORTED));
            self.info_mut(ty).whnf = tag;
        }
        Ok(())
    }

    // Instantiate one codomain. Formal indices come from syntax,
    // even when two actual arguments currently have the same value.
    pub(super) fn instantiate_piece(
        &mut self,
        p: &mut Program,
        row: Expression<'w>,
        domain: Option<ExprId>,
        args: Tail<'_>,
    ) -> R<Option<Id>> {
        debug_assert_eq!(args.len(), p.inputs);
        if row.ignores_innermost_binder() {
            p.check_only |= 1 << (p.inputs - 1);
        }
        let start = p.len;
        self.k.step()?;
        if self.compile_piece(p, domain.unwrap_or(row.id()), true)? {
            p.ends |= 1 << (p.len - 1);
            if domain.is_some() {
                p.inputs += 1;
            }
            self.k.steps_by((p.len - start) as u64 + 2)?;
            return self
                .substitute(start, p.len, args, NONE, |_, i| p.words[i])
                .map(Some);
        }
        // An incomplete domain is never executable. End the prefix with
        // the original Pi, then continue checking its remaining arguments.
        p.len = start;
        p.check_only = 0;
        if p.inputs > 1
            && !row.has_free()
            && row.loose_range() <= p.inputs
            && p.emit(TYPED_BIT | (p.inputs - 1))
            && p.emit(OPEN)
            && p.emit(row.id().slot())
            && p.emit(p.li)
        {
            p.ends |= 1 << (p.len - 1);
        }
        Ok(None)
    }

    // A program can offer its checked prefix directly as the captures.
    // Later arguments may still be unchecked and must stay out of scope.
    #[inline(never)]
    fn build_binder(
        &mut self,
        op: u32,
        [body, li, mask]: [u32; 3],
        domain: Id,
        args: Tail<'_>,
    ) -> R<Id> {
        let body = ExprId::from_stored_original(body);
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
        if at >= (NONE - TYPED_BIT - 1) as usize {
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
