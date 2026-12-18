//! Compare the two current heads, retaining each rigid operand across
//! steps on the other side. The graph owns all substitutions and reducts.

use super::super::defeq::Compared;
use super::*;

impl Machine<'_, '_, '_, '_> {
    #[inline]
    pub(super) fn require_type(&mut self, actual: u32, expected: Option<u32>) -> R<()> {
        if let Some(expected) = expected {
            self.event(Event::Compare);
            if actual != expected {
                self.event(Event::ConvertFallback);
                if !self.k.defeq_types(actual, expected)? {
                    return no();
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Head {
    Fixed,
    Delta,
    Eliminate,
    Arithmetic,
}

impl Kernel<'_, '_, '_> {
    #[inline]
    fn conversion_head(&mut self, v: u32, mode: Compared) -> R<Head> {
        Ok(match self.vals[v as usize] {
            Val::Const { ci, spine, .. } => {
                let delta = {
                    let info = self.const_view(ci)?;
                    if info.rec().is_some() || info.quot().is_some() {
                        return Ok(Head::Eliminate);
                    }
                    info.delta()
                };
                // Only a unary or binary constant can enter literal
                // evaluation. A type cannot be a natural number.
                if mode != Compared::Types && matches!(self.cells.get(spine).len, 1 | 2) {
                    Head::Arithmetic
                } else if delta.is_some() {
                    Head::Delta
                } else {
                    Head::Fixed
                }
            }
            Val::Proj { .. } => Head::Eliminate,
            _ => Head::Fixed,
        })
    }

    /// The caller forced each value and compared literal and binder
    /// forms. A delta step already computes the delta-free weak head.
    /// Each recursive argument comparison re-enters this same machine.
    pub(in super::super) fn compare_heads(
        &mut self,
        mut a: u32,
        mut c: u32,
        mode: Compared,
    ) -> R<bool> {
        use Head::*;
        #[cfg(feature = "closure-machine-stats")]
        stats::record(if mode == Compared::Types {
            Event::TypeHeads
        } else {
            Event::TermHeads
        });
        let mut left = self.conversion_head(a, mode)?;
        let mut right = self.conversion_head(c, mode)?;
        if matches!(left, Eliminate) || matches!(right, Eliminate) {
            if self.try_recursor_congruence(a, c)? {
                return Ok(true);
            }
            if matches!(left, Eliminate) {
                a = self.whnf_core(a)?;
                left = self.conversion_head(a, mode)?;
            }
            if matches!(right, Eliminate) {
                c = self.whnf_core(c)?;
                right = self.conversion_head(c, mode)?;
            }
            if a == c {
                return Ok(true);
            }
            if let Some(r) = self.quick(a, c)? {
                return Ok(r);
            }
            if self.proj_structs(a, c)? {
                return Ok(true);
            }
        }
        // Even a matching neutral head can be a proof. Check its
        // proposition before any potentially expensive argument.
        if mode == Compared::Terms
            && let Some(ta) = self.is_proof(a)?
            && let Some(tc) = self.infer_value(c)?
        {
            return self.defeq_types(ta, tc);
        }
        let offered = (a, c);
        loop {
            match (left, right) {
                (Fixed, Fixed) => {
                    #[cfg(feature = "closure-machine-stats")]
                    stats::record(Event::FixedPair);
                    break;
                }
                (Delta, Fixed) => {
                    a = self.unfold_value(a)?;
                    left = self.conversion_head(a, mode)?;
                }
                (Fixed, Delta) => {
                    c = self.unfold_value(c)?;
                    right = self.conversion_head(c, mode)?;
                }
                _ => {
                    #[cfg(feature = "closure-machine-stats")]
                    stats::record(Event::SharedDelta);
                    // Preserve the bounded argument and priority policy
                    // when both sides can move and all arithmetic guards.
                    (a, c) = match self.lazy_delta(a, c, true, mode == Compared::Types)? {
                        Lazy::Decided(r) => return Ok(r),
                        Lazy::Stuck(a, c) => (a, c),
                    };
                    break;
                }
            }
            #[cfg(feature = "closure-machine-stats")]
            stats::record(Event::SingleDelta);
            if a == c {
                return Ok(true);
            }
            if let Some(r) = self.quick(a, c)? {
                return Ok(r);
            }
        }
        self.finish_conversion(a, c, offered, mode)
    }
}
