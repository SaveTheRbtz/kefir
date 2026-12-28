//! Expression rows use the same stable columns as the other source tables.
//! A private suffix has its own column so large repairs also grow by chunk.
use super::super::StoredExpression;
use crate::resource::{Budget, ResourceError};
use crate::syntax::column::Column;

type Rows = Column<'static, StoredExpression>;

#[derive(Default)]
pub(in crate::syntax::expressions) struct Nodes {
    rows: Rows,
    tail: Option<Box<Rows>>,
}

impl Nodes {
    pub(in crate::syntax::expressions) fn freeze(&mut self, b: &mut Budget) -> Option<Self> {
        if self.rows.is_empty() || self.tail.is_some() {
            return None;
        }
        b.charge_work(1).ok()?;
        Some(Self {
            rows: self.rows.freeze(b)?,
            tail: None,
        })
    }
    pub(in crate::syntax::expressions) fn repair_prefix(
        &self,
        end: usize,
        b: &mut Budget,
    ) -> Result<Self, ResourceError> {
        if self.tail.is_some() {
            return Err(ResourceError::Invariant);
        }
        let rows = self.rows.sealed_prefix(end)?;
        b.charge_work(1)?;
        b.reserve(size_of::<Rows>() as u64)?;
        Ok(Self {
            rows,
            tail: Some(Box::default()),
        })
    }
    pub(in crate::syntax::expressions) fn retire_repair(
        self,
        b: &mut Budget,
    ) -> Result<(), ResourceError> {
        let tail = self.tail.ok_or(ResourceError::Invariant)?;
        let bytes = tail.allocation() + size_of::<Rows>() as u64;
        drop(tail);
        b.release(bytes)
    }
    #[inline(always)]
    pub(in crate::syntax::expressions) fn limit(&self) -> usize {
        match &self.tail {
            Some(tail) => self.rows.len() + tail.capacity(),
            None => self.rows.capacity(),
        }
    }
    #[inline(always)]
    pub(in crate::syntax::expressions) fn len(&self) -> usize {
        self.rows.len() + self.tail.as_ref().map_or(0, |t| t.len())
    }
    #[inline(always)]
    pub(in crate::syntax::expressions) fn get(&self, index: usize) -> Option<&StoredExpression> {
        self.rows
            .get(index)
            .or_else(|| self.tail.as_ref()?.get(index - self.rows.len()))
    }
    #[inline(always)]
    pub(in crate::syntax::expressions) fn push(&mut self, node: StoredExpression) {
        self.tail
            .as_deref_mut()
            .unwrap_or(&mut self.rows)
            .push(node);
    }
    pub(in crate::syntax::expressions) fn truncate(&mut self, len: usize) {
        match &mut self.tail {
            Some(tail) => tail.truncate(
                len.checked_sub(self.rows.len())
                    .expect("truncate of published nodes"),
            ),
            None => self.rows.truncate(len),
        }
    }
}

impl std::ops::Index<usize> for Nodes {
    type Output = StoredExpression;
    #[inline(always)]
    fn index(&self, index: usize) -> &StoredExpression {
        self.get(index).expect("node index in range")
    }
}

#[inline(always)]
pub(in crate::syntax::expressions) fn has_room(nodes: &Nodes, required: usize) -> bool {
    required <= nodes.limit()
}

#[inline(never)]
pub(in crate::syntax::expressions) fn grow(
    budget: &mut Budget,
    nodes: &mut Nodes,
    required: usize,
) -> Result<(), ResourceError> {
    let (rows, n) = match &mut nodes.tail {
        Some(tail) => (tail.as_mut(), required.saturating_sub(nodes.rows.len())),
        None => (&mut nodes.rows, required),
    };
    rows.grow_with(budget, n, |b, old, extend| {
        super::grow_capacity(b, old, n, extend).map(|_| ())
    })
}

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use super::super::CHUNK;
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    fn row(header: u32) -> StoredExpression {
        StoredExpression {
            header,
            fields: [0; 2],
            loose: 0,
        }
    }

    #[test]
    fn stable_prefix_during_growth_and_after_join() {
        let mut budget = Budget::new();
        let mut child = Budget::new();
        let mut writer = Nodes::default();
        grow(&mut budget, &mut writer, CHUNK).unwrap();
        writer.push(row(7));
        let original = writer.rows.as_ptr();
        let mut reader = writer.freeze(&mut child).unwrap();
        assert!(child.snapshot().live_capacity_bytes < 1024);
        let base = reader.rows.as_ptr();
        assert_eq!(base, original);
        assert_eq!(base, writer.rows.as_ptr());
        assert!(reader.freeze(&mut child).is_none());
        assert!(grow(&mut child, &mut reader, 2).is_err());
        assert!(catch_unwind(AssertUnwindSafe(|| writer.truncate(0))).is_err());
        std::thread::scope(|s| {
            s.spawn(move || {
                assert_eq!(reader[0].header, 7);
                assert!(reader.get(1).is_none());
            });
            grow(&mut budget, &mut writer, CHUNK + 1).unwrap();
            assert_eq!(base, writer.rows.as_ptr());
            for i in 1..=CHUNK {
                writer.push(row(i as u32));
            }
            writer.truncate(2);
        });
        assert_eq!(writer[0].header, 7);
        assert_eq!(writer[1].header, 1);
        assert!(catch_unwind(AssertUnwindSafe(|| writer.truncate(0))).is_err());
        writer.truncate(1);
        writer.push(row(13));
        assert_eq!(writer[1].header, 13);
    }

    #[test]
    fn small_store_reuses_one_mapping_and_respects_each_frontier() {
        let mut budget = Budget::new();
        let mut child = Budget::new();
        let mut writer = Nodes::default();
        assert!(writer.freeze(&mut child).is_none());
        grow(&mut budget, &mut writer, 1).unwrap();
        writer.push(row(1));
        let original = writer.rows.as_ptr();
        let old = writer.freeze(&mut child).unwrap();
        let first = child.snapshot();
        assert_eq!(first.peak_live_capacity_bytes, 0);
        assert_eq!(original, old.rows.as_ptr());
        grow(&mut budget, &mut writer, 9).unwrap();
        writer.push(row(2));
        let new = writer.freeze(&mut child).unwrap();
        assert_eq!(
            child.snapshot().live_capacity_bytes,
            first.live_capacity_bytes
        );
        assert_eq!(old.rows.as_ptr(), new.rows.as_ptr());
        assert!(old.get(1).is_none());
        assert_eq!(new[1].header, 2);
        assert!(new.get(2).is_none());
        drop(new);
        assert!(catch_unwind(AssertUnwindSafe(|| writer.truncate(1))).is_err());
        // Retaining a reader keeps the allocation alive even if the writer exits.
        drop(writer);
        assert_eq!(old[0].header, 1);
    }

    #[test]
    fn failed_growth_keeps_the_store_usable() {
        let mut budget = Budget::new();
        let mut writer = Nodes::default();
        grow(&mut budget, &mut writer, 1).unwrap();
        writer.push(row(7));
        let mut full = Budget::new();
        full.reserve(crate::resource::profile::MANAGED_LIVE_BYTES)
            .unwrap();
        assert_eq!(
            grow(&mut full, &mut Nodes::default(), 1),
            Err(ResourceError::Storage)
        );
        assert_eq!(
            grow(&mut full, &mut writer, CHUNK),
            Err(ResourceError::Storage)
        );
        grow(&mut budget, &mut writer, CHUNK).unwrap();
        assert_eq!(writer[0].header, 7);
        writer.truncate(0);
        writer.push(row(11));
        assert_eq!(writer[0].header, 11);
    }
}
