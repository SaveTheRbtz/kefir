//! Generate and check a nonrecursive rule directly against its syntax.
//!
//! After parameters and the motive, each constructor contributes one
//! minor premise. For fields x, its checked type is (x : X) → M i (C x).
//! The required rule under that prefix is exactly λ x, minor x. Checking
//! the field domains and the ordered applications below derives the same
//! result type by Pi elimination. No inference from a sample reduction.
use super::*;

impl Scratch {
    // Only for an ordinary family whose recursor type already matched
    // the generated schema. The caller still checks the whole RHS scope.
    pub(in super::super) fn minor_rule(
        &self,
        work: &mut Working<'_>,
        mut recursor: ExprId,
        mut rhs: ExprId,
        index: usize,
    ) -> Result<Option<RuleInputs>, Stop> {
        let fields = self.fields(index)?;
        work.budget.charge_work(fields.len() as u64 + 1)?;
        if self.families.len() != 1 || fields.iter().any(|f| f.recursive != 0) {
            return Ok(None);
        }
        let root = work.expressions.get(rhs, work.budget)?;
        if root.has_metadata() || root.has_free() || root.loose_range() != 0 {
            return Ok(None);
        }
        // Common order is parameters, one motive, then every minor.
        // Indices and the major are outside this prefix.
        let minor = self.parameters + 1 + index;
        let prefix = self.parameters + 1 + self.constructors.len();
        let after = prefix - minor;
        let mut telescope = None;
        for k in 0..prefix {
            work.budget.charge_work(1)?;
            let ExprKind::Pi(_, domain, body, _) = kind(work, recursor)? else {
                return Ok(None);
            };
            let ExprKind::Lambda(_, d, b, _) = kind(work, rhs)? else {
                return Ok(None);
            };
            if domain != d {
                return Ok(None);
            }
            if k == minor {
                telescope = Some(domain);
            }
            recursor = body;
            rhs = b;
        }
        // Weaken the minor's field types past that minor and the later
        // ones. Variables of earlier fields stay below the cutoff.
        let mut telescope = telescope.ok_or(ResourceError::Invariant)?;
        let shift = u32::try_from(after).map_err(|_| ResourceError::Counter)?;
        let width = u32::try_from(fields.len()).map_err(|_| ResourceError::Counter)?;
        for k in 0..width {
            work.budget.charge_work(1)?;
            let ExprKind::Pi(_, domain, body, _) = kind(work, telescope)? else {
                return Ok(None);
            };
            let ExprKind::Lambda(_, d, b, _) = kind(work, rhs)? else {
                return Ok(None);
            };
            let row = work.expressions.get(domain, work.budget)?;
            if row.loose_range() <= k {
                if domain != d {
                    return Ok(None);
                }
            } else if let Some(i) = row.bound_index() {
                let Some(expected) = i.checked_add(shift) else {
                    return Ok(None);
                };
                if work.expressions.get(d, work.budget)?.bound_index() != Some(expected) {
                    return Ok(None);
                }
            } else {
                // A compound domain that needs weakening can share a
                // large subtree with other fields. Use the full generator
                // and its single schema comparison for this rule.
                return Ok(None);
            }
            telescope = body;
            rhs = b;
        }
        // Read the applications right to left. Even two fields of the same
        // type must use the corresponding binder, exactly once.
        for i in 0..width {
            work.budget.charge_work(1)?;
            let ExprKind::App(f, x) = kind(work, rhs)? else {
                return Ok(None);
            };
            if work.expressions.get(x, work.budget)?.bound_index() != Some(i) {
                return Ok(None);
            }
            rhs = f;
        }
        let Some(head) = width.checked_add(shift - 1) else {
            return Ok(None);
        };
        if work.expressions.get(rhs, work.budget)?.bound_index() != Some(head) {
            return Ok(None);
        }
        let minor = u32::try_from(minor)
            .ok()
            .and_then(std::num::NonZeroU32::new)
            .ok_or(ResourceError::Counter)?;
        Ok(Some(RuleInputs {
            minor,
            self_field: None,
        }))
    }
}
