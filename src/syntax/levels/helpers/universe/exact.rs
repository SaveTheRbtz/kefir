//! Operation-local comparison of affine maxima under fixed imax guards.
//! A guard fixes a parameter to zero or to a fresh natural plus one.
//! The remaining variables are independent. Compare the maxima at zero,
//! then the greatest offset of each variable as it grows without bound.
use super::*;
use crate::syntax::levels::{LevelPositive, LevelZero};

#[derive(Clone, Copy)]
struct Visit {
    level: LevelId,
    offset: u32,
}
crate::resource::charged::charged! { Visit => 8 }

#[derive(Default)]
struct Scratch {
    // A guard entry is a canonical parameter and its zero/positive assignment.
    guards: Vec<(u32, bool)>,
    visits: Vec<Visit>,
    tests: Vec<LevelId>,
    // (canonical parameter + 1, offset). Key zero is a constant.
    left: Vec<(u32, u32)>,
    right: Vec<(u32, u32)>,
}
crate::resource::charged::charged! { (u32, bool) => 8 }

fn push_frame<T: crate::resource::charged::Charged>(
    stack: &mut Vec<T>,
    value: T,
    budget: &mut Budget,
) -> Result<(), ResourceError> {
    let next = stack.len().checked_add(1).ok_or(ResourceError::Counter)?;
    budget.grow_vec(stack, next)?;
    budget.reserve_frames(1)?;
    stack.push(value);
    Ok(())
}

fn push_value<T: crate::resource::charged::Charged>(
    values: &mut Vec<T>,
    value: T,
    budget: &mut Budget,
) -> Result<(), ResourceError> {
    let next = values.len().checked_add(1).ok_or(ResourceError::Counter)?;
    budget.grow_vec(values, next)?;
    values.push(value);
    Ok(())
}

fn charge_sort(len: usize, budget: &mut Budget) -> Result<(), ResourceError> {
    let cost = (len as u64)
        .checked_mul(u64::from(len.checked_ilog2().unwrap_or(0)) + 2)
        .ok_or(ResourceError::Counter)?;
    budget.charge_work(cost)
}

impl<N: OrderedLevelNames> Helpers<'_, '_, N> {
    pub(super) fn exact_levels(
        &mut self,
        left: LevelId,
        right: LevelId,
        equality: bool,
    ) -> Result<bool, ResourceError> {
        self.attempt(|h| {
            let mut scratch = Scratch::default();
            h.budget.charge_work(6)?;
            let result = scratch.compare(h, left, right, equality);
            let cleanup = scratch.retire(h.budget);
            // A retirement invariant dominates a resource refusal. Otherwise
            // keep the first operation error.
            match cleanup {
                Err(ResourceError::Invariant) => Err(ResourceError::Invariant),
                _ => result.and_then(|value| cleanup.map(|()| value)),
            }
        })
    }

    /// The reference's level order is semantic under the renovation profile.
    /// An unsuccessful 3.1.0 domination probe is only a reason to run the
    /// exact comparison. Its failure never disproves 3.2.0 field formation.
    pub(crate) fn renovation_dominates(
        &mut self,
        greater: LevelId,
        lesser: LevelId,
    ) -> Result<bool, ResourceError> {
        if self.dominates(greater, lesser)? {
            Ok(true)
        } else {
            self.exact_levels(greater, lesser, false)
        }
    }
}

impl Scratch {
    fn compare<N: OrderedLevelNames>(
        &mut self,
        h: &mut Helpers<'_, '_, N>,
        left: LevelId,
        right: LevelId,
        equality: bool,
    ) -> Result<bool, ResourceError> {
        self.collect_guards(h, left, right)?;
        loop {
            h.budget.charge_work(self.guards.len() as u64 + 1)?;
            self.flatten(h, left, true)?;
            self.flatten(h, right, false)?;
            if !dominates(&self.left, &self.right, h.budget)?
                || (equality && !dominates(&self.right, &self.left, h.budget)?)
            {
                return Ok(false);
            }
            // Enumerate every Boolean assignment without a fixed width or
            // an unchecked computation of 2^n. Work exhaustion is terminal.
            let mut carry = true;
            for (_, on) in &mut self.guards {
                *on = !*on;
                if *on {
                    carry = false;
                    break;
                }
            }
            if carry {
                return Ok(true);
            }
        }
    }

    fn collect_guards<N: OrderedLevelNames>(
        &mut self,
        h: &mut Helpers<'_, '_, N>,
        left: LevelId,
        right: LevelId,
    ) -> Result<(), ResourceError> {
        for level in [left, right] {
            push_frame(&mut self.visits, Visit { level, offset: 0 }, h.budget)?;
        }
        while let Some(Visit { level, .. }) = self.visits.pop() {
            h.budget.release_frames(1)?;
            h.budget.charge_work(1)?;
            let value = h.levels.get(level, h.budget)?;
            if !value.has_param() {
                continue;
            }
            let pair = match value.kind() {
                LevelKind::Zero | LevelKind::Param(_) => continue,
                LevelKind::Succ(level) => {
                    push_frame(&mut self.visits, Visit { level, offset: 0 }, h.budget)?;
                    continue;
                }
                LevelKind::Max(a, b) => [a, b],
                LevelKind::IMax(a, b) => {
                    self.guard_parameters(h, b)?;
                    [a, b]
                }
            };
            for level in pair {
                push_frame(&mut self.visits, Visit { level, offset: 0 }, h.budget)?;
            }
        }
        charge_sort(self.guards.len(), h.budget)?;
        self.guards.sort_unstable();
        self.guards.dedup();
        Ok(())
    }

    fn guard_parameters<N: OrderedLevelNames>(
        &mut self,
        h: &mut Helpers<'_, '_, N>,
        root: LevelId,
    ) -> Result<(), ResourceError> {
        push_frame(&mut self.tests, root, h.budget)?;
        while let Some(level) = self.tests.pop() {
            h.budget.release_frames(1)?;
            h.budget.charge_work(1)?;
            let value = h.levels.get(level, h.budget)?;
            if value.positive() == LevelPositive::Proven || value.zero() == LevelZero::Zero {
                continue;
            }
            match value.kind() {
                LevelKind::Param(name) => {
                    let canonical = h.names.summary(name, h.budget)?.canonical;
                    push_value(&mut self.guards, (canonical, false), h.budget)?;
                }
                LevelKind::Max(a, b) => {
                    push_frame(&mut self.tests, a, h.budget)?;
                    push_frame(&mut self.tests, b, h.budget)?;
                }
                LevelKind::IMax(_, b) => push_frame(&mut self.tests, b, h.budget)?,
                LevelKind::Zero | LevelKind::Succ(_) => return Err(ResourceError::Invariant),
            }
        }
        Ok(())
    }

    fn assignment(&self, canonical: u32, b: &mut Budget) -> Result<Option<bool>, ResourceError> {
        b.charge_work(u64::from(self.guards.len().checked_ilog2().unwrap_or(0)) + 2)?;
        Ok(self
            .guards
            .binary_search_by_key(&canonical, |&(name, _)| name)
            .ok()
            .map(|i| self.guards[i].1))
    }

    fn positive<N: OrderedLevelNames>(
        &mut self,
        h: &mut Helpers<'_, '_, N>,
        root: LevelId,
    ) -> Result<bool, ResourceError> {
        push_frame(&mut self.tests, root, h.budget)?;
        while let Some(level) = self.tests.pop() {
            h.budget.release_frames(1)?;
            h.budget.charge_work(1)?;
            let value = h.levels.get(level, h.budget)?;
            if value.zero() == LevelZero::Zero {
                continue;
            }
            if match value.kind() {
                _ if value.positive() == LevelPositive::Proven => true,
                LevelKind::Param(name) => {
                    let canonical = h.names.summary(name, h.budget)?.canonical;
                    self.assignment(canonical, h.budget)?
                        .ok_or(ResourceError::Invariant)?
                }
                LevelKind::Max(a, b) => {
                    push_frame(&mut self.tests, a, h.budget)?;
                    push_frame(&mut self.tests, b, h.budget)?;
                    false
                }
                LevelKind::IMax(_, b) => {
                    push_frame(&mut self.tests, b, h.budget)?;
                    false
                }
                LevelKind::Zero | LevelKind::Succ(_) => return Err(ResourceError::Invariant),
            } {
                h.budget.release_frames(self.tests.len())?;
                self.tests.clear();
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn flatten<N: OrderedLevelNames>(
        &mut self,
        h: &mut Helpers<'_, '_, N>,
        root: LevelId,
        left: bool,
    ) -> Result<(), ResourceError> {
        if left {
            self.left.clear();
        } else {
            self.right.clear();
        }
        push_frame(
            &mut self.visits,
            Visit {
                level: root,
                offset: 0,
            },
            h.budget,
        )?;
        while let Some(Visit { level, offset }) = self.visits.pop() {
            h.budget.release_frames(1)?;
            h.budget.charge_work(1)?;
            let entry = match h.levels.get(level, h.budget)?.kind() {
                LevelKind::Zero => (0, offset),
                LevelKind::Param(name) => {
                    let canonical = h.names.summary(name, h.budget)?.canonical;
                    match self.assignment(canonical, h.budget)? {
                        Some(false) => (0, offset),
                        is_positive => (
                            canonical.checked_add(1).ok_or(ResourceError::Counter)?,
                            offset
                                .checked_add(u32::from(is_positive == Some(true)))
                                .ok_or(ResourceError::Counter)?,
                        ),
                    }
                }
                LevelKind::Succ(level) => {
                    let offset = offset.checked_add(1).ok_or(ResourceError::Counter)?;
                    push_frame(&mut self.visits, Visit { level, offset }, h.budget)?;
                    continue;
                }
                LevelKind::IMax(_, b) if !self.positive(h, b)? => (0, offset),
                LevelKind::Max(a, b) | LevelKind::IMax(a, b) => {
                    for level in [a, b] {
                        push_frame(&mut self.visits, Visit { level, offset }, h.budget)?;
                    }
                    continue;
                }
            };
            let terms = if left {
                &mut self.left
            } else {
                &mut self.right
            };
            push_value(terms, entry, h.budget)?;
        }
        let terms = if left {
            &mut self.left
        } else {
            &mut self.right
        };
        charge_sort(terms.len(), h.budget)?;
        terms.sort_unstable();
        Ok(())
    }

    fn retire(self, b: &mut Budget) -> Result<(), ResourceError> {
        let errors = [
            b.release_frames(self.visits.len() + self.tests.len()).err(),
            release_vec(self.guards, b).err(),
            release_vec(self.visits, b).err(),
            release_vec(self.tests, b).err(),
            release_vec(self.left, b).err(),
            release_vec(self.right, b).err(),
        ];
        if errors.contains(&Some(ResourceError::Invariant)) {
            return Err(ResourceError::Invariant);
        }
        errors.into_iter().flatten().next().map_or(Ok(()), Err)
    }
}

fn dominates(
    greater: &[(u32, u32)],
    lesser: &[(u32, u32)],
    b: &mut Budget,
) -> Result<bool, ResourceError> {
    b.charge_work(greater.len() as u64 + lesser.len() as u64 + 1)?;
    if greater.iter().map(|&(_, offset)| offset).max()
        < lesser.iter().map(|&(_, offset)| offset).max()
    {
        return Ok(false);
    }
    let mut next = greater.iter().rev().peekable();
    let mut previous = None;
    for &(key, offset) in lesser.iter().rev() {
        if key == 0 || previous == Some(key) {
            continue;
        }
        previous = Some(key);
        while next.peek().is_some_and(|&&(other, _)| other > key) {
            next.next();
        }
        if !next
            .peek()
            .is_some_and(|&&(other, maximum)| other == key && maximum >= offset)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::rules::RuleProfile::{LeanExport310, LeanExport320};
    use crate::syntax::levels::{LevelKind::*, Levels, NameId};
    use crate::syntax::names::{Component, Names};

    #[test]
    fn imax_guards_respect_aliases_and_zero_assignments() {
        use UniverseComparison::{Equal, NotEqual};
        for profile in [LeanExport310, LeanExport320] {
            let mut b = Budget::new();
            let mut names = Names::new(&mut b).unwrap();
            let mut levels = Levels::new(&mut b).unwrap();
            levels.set_profile(profile);
            let [u, v, w, alias] = ["u", "v", "w", "v"].map(|s| {
                let n = names
                    .append(NameId::ANONYMOUS, Component::String(s), &mut b)
                    .unwrap();
                levels.append(Param(n), &names, &mut b).unwrap()
            });
            let mut add = |kind| levels.append(kind, &names, &mut b).unwrap();
            let uv = add(IMax(u, v));
            let repeated = add(IMax(uv, alias));
            let vu = add(IMax(v, u));
            let max = add(Max(u, v));
            let succ = add(Succ(uv));
            let vw = add(Max(v, w));
            let lhs = add(IMax(u, vw));
            let uw = add(IMax(u, w));
            let rhs = add(Max(uv, uw));
            let nested = add(IMax(u, uv));
            let wrong = add(IMax(uv, w));
            let x = add(IMax(v, w));
            let assoc = add(IMax(u, x));
            levels
                .with_helpers(&names, &mut b, |h| {
                    let expected = if profile == LeanExport320 {
                        Equal
                    } else {
                        NotEqual
                    };
                    assert_eq!(h.compare_universes(uv, repeated)?, expected);
                    assert_eq!(h.compare_universes(lhs, rhs)?, expected);
                    assert_eq!(h.compare_universes(uv, nested)?, expected);
                    assert_eq!(h.compare_universes(uv, max)?, NotEqual);
                    assert_eq!(h.compare_universes(uv, vu)?, NotEqual);
                    assert_eq!(h.compare_universes(uv, succ)?, NotEqual);
                    // u=2, v=0, w=1 separates these two.
                    assert_eq!(h.compare_universes(assoc, wrong)?, NotEqual);
                    if profile == LeanExport320 {
                        assert!(h.renovation_dominates(max, uv)?);
                        assert!(h.renovation_dominates(uv, v)?);
                        assert!(!h.renovation_dominates(uv, u)?);
                        assert!(!h.renovation_dominates(uv, succ)?);
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    #[test]
    fn exact_failure_retires_both_stacks_and_poisons_the_operation() {
        let mut b = Budget::new();
        let mut names = Names::new(&mut b).unwrap();
        let n = names
            .append(NameId::ANONYMOUS, Component::String("u"), &mut b)
            .unwrap();
        let mut levels = Levels::new(&mut b).unwrap();
        levels.set_profile(LeanExport320);
        let u = levels.append(Param(n), &names, &mut b).unwrap();
        let right = levels.append(IMax(u, u), &names, &mut b).unwrap();
        let live = b.snapshot().live_capacity_bytes;
        let limit = crate::resource::profile::WORKLIST_FRAMES;
        // Two visits fit. Entering the imax guard also owns a test stack,
        // then rescheduling the two children exceeds the available frames.
        b.reserve_frames(limit - 2).unwrap();
        let result = levels.with_helpers(&names, &mut b, |h| {
            assert_eq!(h.exact_levels(u, right, true), Err(ResourceError::Storage));
            assert_eq!(h.compare_universes(u, u), Err(ResourceError::Storage));
            Ok(())
        });
        assert_eq!(result, Err(ResourceError::Storage));
        b.release_frames(limit - 2).unwrap();
        b.reserve_frames(limit).unwrap();
        b.release_frames(limit).unwrap();
        assert_eq!(b.snapshot().live_capacity_bytes, live);
    }
}
