//! Dense constants with no universe operands.
use super::{
    BinderInfo, BoundReads, Descriptor, EXPRESSION_DEPTH, LevelNames, NameId, StoredExpression,
    SyntaxSpan, new_span,
};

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
fn monomorphic_constant_keeps_live_list_offset() {
    use super::Expressions;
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
