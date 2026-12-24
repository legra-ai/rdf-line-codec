//! Owned copies of statements lent from a record.

use iri_rfc3987::Iri;
use rdf_structural_model::{
    BlankNodeId, GraphName, LanguageTag, Literal, LiteralFacets, LiteralMetadata, Quad,
    Rdf11Literal, Rdf11Quad, Rdf11Term, Rdf11Triple, Subject, Term, Triple,
};

use crate::{LineError, SyntaxError};

/// Copy a value lent from a record into one that owns its text. Every
/// part was validated when it was parsed; nothing is parsed again except
/// a language tag, whose owned form has no unchecked constructor.
pub(crate) trait IntoOwned {
    type Owned;

    fn into_owned(self) -> Result<Self::Owned, LineError>;
}

impl IntoOwned for Iri<&str> {
    type Owned = Iri<String>;

    fn into_owned(self) -> Result<Iri<String>, LineError> {
        Ok(self.to_owned())
    }
}

impl IntoOwned for BlankNodeId<&str> {
    type Owned = BlankNodeId;

    fn into_owned(self) -> Result<BlankNodeId, LineError> {
        BlankNodeId::try_new(self.scope().to_owned(), self.label().to_owned())
            .map_err(|_| SyntaxError::BlankNodeLabel.into())
    }
}

impl IntoOwned for LiteralMetadata<&str> {
    type Owned = LiteralMetadata;

    fn into_owned(self) -> Result<LiteralMetadata, LineError> {
        let language = |tag: &LanguageTag<&str>| {
            LanguageTag::try_new(tag.as_str().to_owned())
                .map_err(|_| LineError::Syntax(SyntaxError::LanguageTag))
        };
        let facets = match self.facets() {
            LiteralFacets::None => LiteralFacets::None,
            LiteralFacets::Language(tag) => LiteralFacets::Language(language(tag)?),
            LiteralFacets::Directional {
                language: tag,
                direction,
            } => LiteralFacets::Directional {
                language: language(tag)?,
                direction: *direction,
            },
        };
        Ok(LiteralMetadata::new(self.datatype().to_owned(), facets))
    }
}

impl IntoOwned for Literal<&str> {
    type Owned = Literal;

    fn into_owned(self) -> Result<Literal, LineError> {
        let metadata = self.metadata().clone().into_owned()?;
        Literal::try_new(self.lexical().to_owned(), metadata)
            .map_err(|_| SyntaxError::LanguageDatatype.into())
    }
}

impl IntoOwned for Rdf11Literal<&str> {
    type Owned = Rdf11Literal;

    fn into_owned(self) -> Result<Rdf11Literal, LineError> {
        let metadata = self.metadata().clone().into_owned()?;
        Rdf11Literal::try_new(self.lexical().to_owned(), metadata)
            .map_err(|_| SyntaxError::LanguageDatatype.into())
    }
}

impl IntoOwned for Subject<&str> {
    type Owned = Subject;

    fn into_owned(self) -> Result<Subject, LineError> {
        Ok(match self {
            Self::Iri(iri) => Subject::Iri(iri.into_owned()?),
            Self::BlankNode(blank) => Subject::BlankNode(blank.into_owned()?),
            Self::Extension(never) => match never {},
        })
    }
}

impl IntoOwned for Term<&str> {
    type Owned = Term;

    fn into_owned(self) -> Result<Term, LineError> {
        Ok(match self {
            Self::Iri(iri) => Term::Iri(iri.into_owned()?),
            Self::BlankNode(blank) => Term::BlankNode(blank.into_owned()?),
            Self::Literal(literal) => Term::Literal(literal.into_owned()?),
            Self::Triple(triple) => Term::triple((*triple).into_owned()?),
            Self::Extension(never) => match never {},
        })
    }
}

impl IntoOwned for Rdf11Term<&str> {
    type Owned = Rdf11Term;

    fn into_owned(self) -> Result<Rdf11Term, LineError> {
        Ok(match self {
            Self::Iri(iri) => Rdf11Term::Iri(iri.into_owned()?),
            Self::BlankNode(blank) => Rdf11Term::BlankNode(blank.into_owned()?),
            Self::Literal(literal) => Rdf11Term::Literal(literal.into_owned()?),
        })
    }
}

impl IntoOwned for GraphName<&str> {
    type Owned = GraphName;

    fn into_owned(self) -> Result<GraphName, LineError> {
        Ok(match self {
            Self::Default => GraphName::Default,
            Self::Iri(iri) => GraphName::Iri(iri.into_owned()?),
            Self::BlankNode(blank) => GraphName::BlankNode(blank.into_owned()?),
            Self::Extension(never) => match never {},
        })
    }
}

impl IntoOwned for Triple<&str> {
    type Owned = Triple;

    fn into_owned(self) -> Result<Triple, LineError> {
        let (subject, predicate, object) = self.into_parts();
        Ok(Triple::new(
            subject.into_owned()?,
            predicate.into_owned()?,
            object.into_owned()?,
        ))
    }
}

impl IntoOwned for Rdf11Triple<&str> {
    type Owned = Rdf11Triple;

    fn into_owned(self) -> Result<Rdf11Triple, LineError> {
        let (subject, predicate, object) = self.into_parts();
        Ok(Rdf11Triple::new(
            subject.into_owned()?,
            predicate.into_owned()?,
            object.into_owned()?,
        ))
    }
}

impl IntoOwned for Quad<&str> {
    type Owned = Quad;

    fn into_owned(self) -> Result<Quad, LineError> {
        let (triple, graph) = self.into_parts();
        Ok(Quad::new(triple.into_owned()?, graph.into_owned()?))
    }
}

impl IntoOwned for Rdf11Quad<&str> {
    type Owned = Rdf11Quad;

    fn into_owned(self) -> Result<Rdf11Quad, LineError> {
        let (triple, graph) = self.into_parts();
        Ok(Rdf11Quad::new(triple.into_owned()?, graph.into_owned()?))
    }
}
