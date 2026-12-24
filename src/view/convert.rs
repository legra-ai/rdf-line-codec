//! Views of structural-model values, owned or lent by a reader. Those are
//! validated when they are built, so no conversion checks anything.

use borrow_or_share::Bos;
use iri_rfc3987::Iri;
use rdf_structural_model::{
    BlankNodeId, GraphName, LanguageTag, Literal, LiteralFacets, LiteralMetadata, Quad,
    Rdf11Literal, Rdf11Quad, Rdf11Term, Rdf11Triple, Subject, Term, Triple,
};

use super::statement::Nested;
use super::{
    BlankNodeView, GraphView, IriView, LanguageView, LiteralAnnotation, LiteralView, NestedView,
    ObjectView, QuadView, SubjectView, TripleView,
};

/// The text storage of a structural triple that can nest in a view.
pub trait NestedText: Bos<str> + AsRef<str> + Sized {
    fn nested(triple: &Triple<Self>) -> NestedView<'_>;
}

impl NestedText for String {
    #[inline]
    fn nested(triple: &Triple<Self>) -> NestedView<'_> {
        NestedView::new(Nested::Owned(triple))
    }
}

impl NestedText for &str {
    #[inline]
    fn nested(triple: &Triple<Self>) -> NestedView<'_> {
        NestedView::new(Nested::Lent(triple))
    }
}

impl<'a, T: Bos<str>> From<&'a Iri<T>> for IriView<'a> {
    #[inline]
    fn from(iri: &'a Iri<T>) -> Self {
        Self::new_unchecked(iri.as_str())
    }
}

impl<'a> From<Iri<&'a str>> for IriView<'a> {
    #[inline]
    fn from(iri: Iri<&'a str>) -> Self {
        Self::new_unchecked(iri.as_str())
    }
}

impl<'a, T: AsRef<str>> From<&'a LanguageTag<T>> for LanguageView<'a> {
    #[inline]
    fn from(tag: &'a LanguageTag<T>) -> Self {
        Self::new_unchecked(tag.as_str())
    }
}

impl<'a, T: Bos<str> + AsRef<str>> From<&'a BlankNodeId<T>> for BlankNodeView<'a> {
    #[inline]
    fn from(blank: &'a BlankNodeId<T>) -> Self {
        Self::try_new(blank.scope().into(), blank.label()).expect("a blank node has a label")
    }
}

impl<'a> LiteralView<'a> {
    /// The parts of a checked literal.
    #[inline]
    fn checked<T: Bos<str> + AsRef<str>>(
        lexical: &'a str,
        metadata: &'a LiteralMetadata<T>,
    ) -> Self {
        let annotation = match metadata.facets() {
            LiteralFacets::None => LiteralAnnotation::Datatype(metadata.datatype().into()),
            LiteralFacets::Language(language) => LiteralAnnotation::Language(language.into()),
            LiteralFacets::Directional {
                language,
                direction,
            } => LiteralAnnotation::Directional(language.into(), *direction),
        };
        Self::annotated(lexical, annotation)
    }
}

impl<'a, T: Bos<str> + AsRef<str>> From<&'a Literal<T>> for LiteralView<'a> {
    #[inline]
    fn from(literal: &'a Literal<T>) -> Self {
        Self::checked(literal.lexical(), literal.metadata())
    }
}

impl<'a, T: Bos<str> + AsRef<str>> From<&'a Rdf11Literal<T>> for LiteralView<'a> {
    #[inline]
    fn from(literal: &'a Rdf11Literal<T>) -> Self {
        Self::checked(literal.lexical(), literal.metadata())
    }
}

impl<'a, T: Bos<str> + AsRef<str>> From<&'a Subject<T>> for SubjectView<'a> {
    #[inline]
    fn from(subject: &'a Subject<T>) -> Self {
        match subject {
            Subject::Iri(iri) => Self::Iri(iri.into()),
            Subject::BlankNode(blank) => Self::BlankNode(blank.into()),
            Subject::Extension(never) => match *never {},
        }
    }
}

impl<'a, T: Bos<str> + AsRef<str>> From<&'a GraphName<T>> for GraphView<'a> {
    #[inline]
    fn from(graph: &'a GraphName<T>) -> Self {
        match graph {
            GraphName::Default => Self::Default,
            GraphName::Iri(iri) => Self::Iri(iri.into()),
            GraphName::BlankNode(blank) => Self::BlankNode(blank.into()),
            GraphName::Extension(never) => match *never {},
        }
    }
}

impl<'a, T: NestedText> From<&'a Term<T>> for ObjectView<'a> {
    #[inline]
    fn from(term: &'a Term<T>) -> Self {
        match term {
            Term::Iri(iri) => Self::Iri(iri.into()),
            Term::BlankNode(blank) => Self::BlankNode(blank.into()),
            Term::Literal(literal) => Self::Literal(literal.into()),
            Term::Triple(triple) => Self::Triple(T::nested(triple)),
            Term::Extension(never) => match *never {},
        }
    }
}

impl<'a, T: Bos<str> + AsRef<str>> From<&'a Rdf11Term<T>> for ObjectView<'a> {
    #[inline]
    fn from(term: &'a Rdf11Term<T>) -> Self {
        match term {
            Rdf11Term::Iri(iri) => Self::Iri(iri.into()),
            Rdf11Term::BlankNode(blank) => Self::BlankNode(blank.into()),
            Rdf11Term::Literal(literal) => Self::Literal(literal.into()),
        }
    }
}

impl<'a, T: NestedText> From<&'a Triple<T>> for TripleView<'a> {
    #[inline]
    fn from(triple: &'a Triple<T>) -> Self {
        Self::new(
            triple.subject().into(),
            triple.predicate().into(),
            triple.object().into(),
        )
    }
}

impl<'a, T: Bos<str> + AsRef<str>> From<&'a Rdf11Triple<T>> for TripleView<'a> {
    #[inline]
    fn from(triple: &'a Rdf11Triple<T>) -> Self {
        Self::new(
            triple.subject().into(),
            triple.predicate().into(),
            triple.object().into(),
        )
    }
}

impl<'a, T: NestedText> From<&'a Quad<T>> for QuadView<'a> {
    #[inline]
    fn from(quad: &'a Quad<T>) -> Self {
        Self::new(quad.triple().into(), quad.graph().into())
    }
}

impl<'a, T: Bos<str> + AsRef<str>> From<&'a Rdf11Quad<T>> for QuadView<'a> {
    #[inline]
    fn from(quad: &'a Rdf11Quad<T>) -> Self {
        Self::new(quad.triple().into(), quad.graph().into())
    }
}
