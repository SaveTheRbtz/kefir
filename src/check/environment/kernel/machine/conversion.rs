//! The original operands already own the recipe and reduction state.
//! Exact identity needs no probe. All other pairs enter the native
//! conversion algorithm once, including its bounded syntax comparison.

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
