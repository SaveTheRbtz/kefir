//! Application metadata computed from completed children. A prepared row
//! belongs to this stream's dense original prefix, never a renumbered store.
use super::{
    BinderInfo, BoundReads, Descriptor, EXPRESSION_DEPTH, Expressions, LevelNames, NameId,
    StoredExpression, SyntaxSpan, new_span,
};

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

impl SyntaxSpan<'_> {
    /// A constant with zero universe parameters consumes no level operands.
    /// Use the live end of the level list, including all preceding records.
    pub(crate) fn append_monomorphic(
        &mut self,
        slot: u32,
        name: NameId,
        names: &impl LevelNames,
    ) -> bool {
        if slot >= self.end || slot as usize != self.store.nodes.len() {
            return false;
        }
        let Ok(summary) = names.raw_summary(name) else {
            return false;
        };
        let Ok((base, _)) = new_span(self.store.level_lists.len(), 0) else {
            return false;
        };
        if summary.depth >= EXPRESSION_DEPTH {
            return false;
        }
        let desc = Descriptor::new(
            6,
            BinderInfo::Default,
            summary.depth + 1,
            0,
            [name.0, base, 0],
        );
        self.store.nodes.push(StoredExpression::encode(
            desc,
            BoundReads::Mask(0),
            0,
            false,
        ));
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

#[test]
fn monomorphic_constant_keeps_live_list_offset() {
    use super::{Budget, ExprKind, Levels};
    use crate::syntax::names::Names;
    let mut b = Budget::new();
    let names = Names::new(&mut b).unwrap();
    let levels = Levels::new(&mut b).unwrap();
    let level = levels.resolve_slot(0, &mut b).unwrap();
    let mut xs = Expressions::default();
    let name = NameId::ANONYMOUS;
    xs.append(ExprKind::Constant(name, &[level]), &levels, &names, &mut b)
        .unwrap();
    xs.append_resident_syntax(1, &mut b, |span| {
        assert!(!span.append_monomorphic(2, name, &names));
        assert!(span.append_monomorphic(1, name, &names));
    })
    .unwrap();
    xs.append(ExprKind::Constant(name, &[]), &levels, &names, &mut b)
        .unwrap();
    let prepared = xs.nodes[1];
    let scalar = xs.nodes[2];
    assert_eq!(prepared.fields, [0, 1]);
    assert_eq!(
        (prepared.header, prepared.loose, prepared.fields),
        (scalar.header, scalar.loose, scalar.fields)
    );
}
