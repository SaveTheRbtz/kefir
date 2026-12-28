//! Application metadata computed from completed children. A prepared row
//! belongs to this stream's dense original prefix, never a renumbered store.
use super::{Expressions, StoredExpression, SyntaxSpan};

#[derive(Clone, Copy)]
pub(crate) struct Application(StoredExpression);

impl Application {
    /// Children are either in the immutable prefix or the previous
    /// application on this parser's own contiguous chain. A dependency
    /// across partitions is left for the ordered writer.
    pub(crate) fn prepare(
        prefix: &Expressions,
        slot: u32,
        function: u32,
        argument: u32,
        previous: Option<(u32, Self)>,
    ) -> Option<Self> {
        let child = |id| {
            if id >= slot {
                return None;
            }
            if let Some((prior, app)) = &previous
                && *prior == id
            {
                return Some(&app.0);
            }
            prefix.nodes.get(id as usize)
        };
        SyntaxSpan::range_application(function, argument, child(function)?, child(argument)?)
            .map(Self)
    }

    /// The writer must still prove that this input line owns the slot.
    pub(crate) fn append(self, span: &mut SyntaxSpan<'_>, slot: u32) -> bool {
        if slot >= span.end || slot as usize != span.store.nodes.len() {
            return false;
        }
        span.store.nodes.push(self.0);
        true
    }
}

#[test]
fn prepared_application_matches_all_bits_of_ordered_construction() {
    use super::{Budget, ExprKind, Levels};
    use crate::syntax::names::Names;

    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let levels = Levels::new(&mut b).unwrap();
    for index in [0, 2, 31, 32, 70000] {
        let mut xs = Expressions::default();
        let x = xs
            .append(ExprKind::Bound(index), &levels, &names, &mut b)
            .unwrap();
        let y = xs
            .append(ExprKind::Bound(0), &levels, &names, &mut b)
            .unwrap();
        let a = Application::prepare(&xs, 2, 0, 1, None).unwrap();
        let c = Application::prepare(&xs, 3, 2, 1, Some((2, a))).unwrap();
        // Without the local predecessor, the same edge crosses the split.
        assert!(Application::prepare(&xs, 3, 2, 1, None).is_none());
        assert!(Application::prepare(&xs, 2, 0, 2, Some((2, a))).is_none());
        let child = xs.append_application(x, y, &mut b).unwrap();
        xs.append_application(child, y, &mut b).unwrap();
        for (slot, node) in [(2, a), (3, c)] {
            let row = xs.nodes[slot];
            assert_eq!(
                (node.0.header, node.0.loose, node.0.fields),
                (row.header, row.loose, row.fields)
            );
        }
    }
}
