use super::super::StoredExpression;
use crate::resource::{Budget, ResourceError};
use crate::syntax::column::Column;

pub(in crate::syntax::expressions) type Nodes = Column<'static, StoredExpression>;

#[inline(never)]
pub(in crate::syntax::expressions) fn grow(
    budget: &mut Budget,
    nodes: &mut Nodes,
    required: usize,
) -> Result<(), ResourceError> {
    nodes.grow_with(budget, required, super::next_capacity)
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
        let original = writer.as_ptr();
        let mut reader = Nodes::default();
        writer.freeze_into(&mut reader).unwrap();
        let base = reader.as_ptr();
        assert_eq!(base, original);
        assert_eq!(base, writer.as_ptr());
        assert!(reader.freeze_into(&mut Nodes::default()).is_none());
        assert!(grow(&mut child, &mut reader, 2).is_err());
        assert!(catch_unwind(AssertUnwindSafe(|| writer.truncate(0))).is_err());
        std::thread::scope(|s| {
            s.spawn(move || {
                assert_eq!(reader[0].header, 7);
                assert!(reader.get(1).is_none());
            });
            grow(&mut budget, &mut writer, CHUNK + 1).unwrap();
            assert_eq!(base, writer.as_ptr());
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
        let mut writer = Nodes::default();
        grow(&mut budget, &mut writer, 1).unwrap();
        writer.push(row(1));
        let original = writer.as_ptr();
        let mut old = Nodes::default();
        writer.freeze_into(&mut old).unwrap();
        assert_eq!(original, old.as_ptr());
        budget.reserve(budget.remaining_storage() - 8 * 16).unwrap();
        let work = budget.snapshot().work_charged;
        grow(&mut budget, &mut writer, 9).unwrap();
        assert_eq!(budget.remaining_storage(), 0);
        assert_eq!(budget.snapshot().work_charged - work, 1);
        writer.push(row(2));
        let mut new = Nodes::default();
        writer.freeze_into(&mut new).unwrap();
        assert_eq!(old.as_ptr(), new.as_ptr());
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
        full.reserve(full.remaining_storage()).unwrap();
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
