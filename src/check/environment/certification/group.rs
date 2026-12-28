//! Match a complete original inductive group before authorizing any member.
use super::super::{
    Budget, Environment, ExprId, Formation, NameId, Names, ResourceError, SignatureKind,
    StoredKind, TypeSource, predicates, string::renovation,
};
use super::{Encoding, Manifest};
use crate::{
    decode::primitive_decode::inductives::{
        Constructor, Inductive, Recursor, Request as Group, Span,
    },
    syntax::{expressions::Expressions, levels::Levels},
};

// This inverse index is a total exact lookup on expected member names. The
// group's ordered name checks below establish the actual-to-expected relation
// before any use. No result of a name classifier or semantic query is assumed.
pub(in super::super) const fn inverse_referents<const N: usize>(referents: &[u32]) -> [u16; N] {
    assert!(referents.len() < u16::MAX as usize);
    let mut result = [0; N];
    let mut i = 0;
    while i < referents.len() {
        let name = referents[i] as usize;
        assert!(name > 0 && name <= result.len());
        assert!(result[name - 1] == 0);
        result[name - 1] = (i + 1) as u16;
        i += 1;
    }
    result
}

pub(in super::super) fn expected_referent(
    inverse: &[u16],
    name: u32,
) -> Result<usize, ResourceError> {
    let encoded = *inverse
        .get(name.checked_sub(1).ok_or(ResourceError::Invariant)? as usize)
        .ok_or(ResourceError::Invariant)?;
    Ok(encoded.checked_sub(1).ok_or(ResourceError::Invariant)? as usize)
}

fn list<T>(values: &[T], span: Span) -> Result<&[T], ResourceError> {
    let end = (span.start as usize)
        .checked_add(span.len as usize)
        .ok_or(ResourceError::Counter)?;
    values
        .get(span.start as usize..end)
        .ok_or(ResourceError::Invariant)
}

impl Manifest {
    fn ordered_names(
        &self,
        sequence: u32,
        actual: impl ExactSizeIterator<Item = NameId>,
        n: &Names,
        b: &mut Budget,
    ) -> Result<bool, ResourceError> {
        let expected = self.sequence(sequence)?;
        if expected.len() != actual.len() {
            return Ok(false);
        }
        b.charge_work(expected.len() as u64 + 1)?;
        for (&expected, actual) in expected.iter().zip(actual) {
            if !self.name(expected, actual, n, b)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Match lengths and order before pairing manifest referents with members.
    pub(in super::super) fn group_names(
        &self,
        [families, constructors, recursors]: [u32; 3],
        first: u32,
        request: &Group<'_>,
        n: &Names,
        b: &mut Budget,
    ) -> Result<Option<impl Iterator<Item = u32> + Clone + use<>>, ResourceError> {
        if self.sequence(families)?.first().copied() != Some(first)
            || !self.ordered_names(families, request.types.iter().map(|x| x.name), n, b)?
            || !self.ordered_names(
                constructors,
                request.constructors.iter().map(|x| x.name),
                n,
                b,
            )?
            || !self.ordered_names(recursors, request.recursors.iter().map(|x| x.name), n, b)?
        {
            return Ok(None);
        }
        Ok(Some(
            self.sequence(families)?
                .iter()
                .chain(self.sequence(constructors)?)
                .chain(self.sequence(recursors)?)
                .copied(),
        ))
    }
}

pub(in super::super) fn checked_group(
    env: &Environment,
    request: &Group<'_>,
) -> Result<(Formation, u32), ResourceError> {
    let phase = env.stage.ok_or(ResourceError::Invariant)?.phase;
    env.check_visibility(phase.before(), Some(phase))?;
    let total = request
        .types
        .len()
        .checked_add(request.constructors.len())
        .and_then(|x| x.checked_add(request.recursors.len()))
        .ok_or(ResourceError::Counter)?;
    if env.entries.len().checked_sub(env.len()) != Some(total) {
        return Err(ResourceError::Invariant);
    }
    Ok((
        phase,
        u32::try_from(env.entries.len()).map_err(|_| ResourceError::Counter)?,
    ))
}

#[derive(Clone, Copy)]
pub(in super::super) enum Member<'a> {
    Family(&'a Inductive),
    Constructor(&'a Constructor),
    Recursor(&'a Recursor),
}
impl Member<'_> {
    pub(in super::super) fn name(self) -> NameId {
        match self {
            Self::Family(x) => x.name,
            Self::Constructor(x) => x.name,
            Self::Recursor(x) => x.name,
        }
    }
    fn ty(self) -> ExprId {
        match self {
            Self::Family(x) => x.ty,
            Self::Constructor(x) => x.ty,
            Self::Recursor(x) => x.ty,
        }
    }
    pub(in super::super) fn kind(self) -> u32 {
        match self {
            Self::Family(_) => 0,
            Self::Constructor(_) => 1,
            Self::Recursor(_) => 2,
        }
    }
    fn signature_kind(self) -> SignatureKind {
        match self {
            Self::Family(_) => SignatureKind::Inductive,
            Self::Constructor(_) => SignatureKind::Constructor,
            Self::Recursor(_) => SignatureKind::Recursor,
        }
    }
    fn parameters(self) -> Span {
        match self {
            Self::Family(x) => x.parameters,
            Self::Constructor(x) => x.parameters,
            Self::Recursor(x) => x.parameters,
        }
    }
    /// Use exact staged slots. Mutual validation can stage constructors
    /// and recursors in a different order from the export arrays.
    pub(in super::super) fn slot(
        self,
        env: &Environment,
        phase: Formation,
        n: &Names,
        b: &mut Budget,
    ) -> Result<u32, ResourceError> {
        let signature = env
            .lookup_visible(self.name(), phase.before(), Some(phase), n, b)?
            .ok_or(ResourceError::Invariant)?;
        let slot = signature.slot.ok_or(ResourceError::Invariant)?;
        if slot < env.committed
            || signature.kind != StoredKind::Signature(self.signature_kind())
            || signature.ty != TypeSource::Original(self.ty())
        {
            return Err(ResourceError::Invariant);
        }
        slot.checked_add(1).ok_or(ResourceError::Counter)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn matches(
        self,
        m: &Manifest,
        row: &[u32; 12],
        request: &Group<'_>,
        n: &Names,
        l: &Levels,
        e: &Expressions,
        b: &mut Budget,
    ) -> Result<bool, ResourceError> {
        let [
            name,
            kind,
            parameters,
            ty,
            value,
            all,
            constructors,
            rules_id,
            metadata,
            inductive,
            ..,
        ] = *row;
        if kind != self.kind() || value != 0 {
            return Err(ResourceError::Invariant);
        }
        if !m.names(parameters, list(request.names, self.parameters())?, n, b)? {
            return Ok(false);
        }
        if !m.expression(ty, self.ty(), e, l, n, b)? {
            // Name 32 is PProd only in the string manifest. This check
            // independently confirms the actual name and profile.
            let (Self::Family(family), Encoding::String, 32) = (self, m.encoding, name) else {
                return Ok(false);
            };
            if !predicates::matches_pprod_320(family, e, l, n, b)? {
                return Ok(false);
            }
        }
        let (metadata, rest) = m.sequence(metadata)?.as_chunks::<2>();
        if !rest.is_empty() {
            return Ok(false);
        }
        match self {
            Self::Family(x) => {
                if inductive != 0 || !m.sequence(rules_id)?.is_empty() {
                    return Err(ResourceError::Invariant);
                }
                Ok(family_metadata(m.encoding, name, x, metadata)?
                    && m.names(all, list(request.names, x.all)?, n, b)?
                    && m.names(constructors, list(request.names, x.constructors)?, n, b)?)
            }
            Self::Constructor(x) => {
                if !m.sequence(all)?.is_empty()
                    || !m.sequence(constructors)?.is_empty()
                    || !m.sequence(rules_id)?.is_empty()
                {
                    return Err(ResourceError::Invariant);
                }
                Ok(metadata
                    == [
                        [1, u32::from(x.is_unsafe)],
                        [5, x.num_params],
                        [8, x.num_fields],
                        [9, x.index],
                    ]
                    && m.name(inductive, x.inductive, n, b)?)
            }
            Self::Recursor(x) => {
                if inductive != 0 || !m.sequence(constructors)?.is_empty() {
                    return Err(ResourceError::Invariant);
                }
                if metadata
                    != [
                        [1, u32::from(x.is_unsafe)],
                        [4, u32::from(x.k)],
                        [5, x.num_params],
                        [6, x.num_indices],
                        [10, x.num_motives],
                        [11, x.num_minors],
                    ]
                    || !m.names(all, list(request.names, x.all)?, n, b)?
                {
                    return Ok(false);
                }
                let rules = list(request.rules, x.rules)?;
                let expected = if matches!(m.encoding, Encoding::String)
                    && renovation::removed_rules(l.profile(), name)
                {
                    &[]
                } else {
                    m.sequence(rules_id)?
                };
                let (expected, rest) = expected.as_chunks::<3>();
                if !rest.is_empty() {
                    return Err(ResourceError::Invariant);
                }
                if expected.len() != rules.len() {
                    return Ok(false);
                }
                b.charge_work(rules.len() as u64 + 1)?;
                for (&[constructor, fields, rhs], actual) in expected.iter().zip(rules) {
                    if fields != actual.num_fields
                        || !m.name(constructor, actual.constructor, n, b)?
                        || !m.expression(rhs, actual.rhs, e, l, n, b)?
                    {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
        }
    }
}
pub(in super::super) fn members<'a>(
    request: &'a Group<'_>,
) -> impl Iterator<Item = Member<'a>> + Clone {
    request
        .types
        .iter()
        .map(Member::Family)
        .chain(request.constructors.iter().map(Member::Constructor))
        .chain(request.recursors.iter().map(Member::Recursor))
}

// Each pin has its own family metadata encoding. In particular the 3.2
// flags for a Nat pin are independent words, while Byte packs one word.
fn family_metadata(
    encoding: Encoding,
    name: u32,
    x: &Inductive,
    metadata: &[[u32; 2]],
) -> Result<bool, ResourceError> {
    let reflexive = match (encoding, x.renovation) {
        (Encoding::Natural, Some(flags)) => {
            return Ok(metadata
                == [
                    [1, u32::from(x.is_unsafe)],
                    [2, u32::from(x.is_recursive)],
                    [5, x.num_params],
                    [6, x.num_indices],
                    [7, x.num_nested],
                    [12, u32::from(flags.impredicative())],
                    [13, u32::from(flags.k())],
                    [14, u32::from(flags.projections())],
                    [15, u32::from(flags.eta())],
                    [16, u32::from(flags.large())],
                ]);
        }
        (Encoding::Byte, Some(flags)) => {
            32 | u32::from(flags.impredicative())
                | u32::from(flags.k()) << 1
                | u32::from(flags.projections()) << 2
                | u32::from(flags.eta()) << 3
                | u32::from(flags.large()) << 4
        }
        (Encoding::String, Some(flags)) => {
            if !renovation::matches_family(name, flags) {
                return Ok(false);
            }
            // The updated schema removed this flag. The other fields
            // and the conversion of the remaining flags are still exact.
            metadata.get(2).ok_or(ResourceError::Invariant)?[1]
        }
        _ => u32::from(x.is_reflexive),
    };
    Ok(metadata
        == [
            [1, u32::from(x.is_unsafe)],
            [2, u32::from(x.is_recursive)],
            [3, reflexive],
            [5, x.num_params],
            [6, x.num_indices],
            [7, x.num_nested],
        ])
}
