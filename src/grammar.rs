//! The term grammar shared by both line formats, over a record cursor.

use iri_rfc3987::Iri;
use rdf_structural_model::{
    BaseDirection, BlankNodeId, DatatypeOrigin, GraphName, LanguageTag, Rdf11Term, Rdf11Triple,
    Subject, Term, Triple,
};
use rdf_winnow::LangDirection;

use crate::cursor::RecordCursor;
use crate::literal_parts::LiteralParts;
use crate::{LineError, LineSyntax, RdfVersion, SyntaxError};

impl LineSyntax {
    /// A term on its own, up to the end of the input.
    pub(crate) fn term<'a>(
        &'a self,
        input: &mut RecordCursor<'a, '_>,
    ) -> Result<Term<&'a str>, LineError> {
        if !(input.starts_with(b"<<(") && self.version == RdfVersion::V12) {
            return self.atom(input);
        }
        let Some(within) = self.depth.checked_sub(1) else {
            return Err(LineError::NestingLimit { limit: self.depth });
        };
        input.skip(b"<<(".len());
        input.space();
        let triple = self.triple_within(input, within)?;
        input.take_prefix(b")>>", SyntaxError::UnterminatedTripleTerm)?;
        Ok(Term::triple(triple))
    }

    #[inline]
    pub(crate) fn triple<'a>(
        &'a self,
        input: &mut RecordCursor<'a, '_>,
    ) -> Result<Triple<&'a str>, LineError> {
        self.triple_within(input, self.depth)
    }

    /// A triple whose object nests at most `depth` triple terms.
    fn triple_within<'a>(
        &'a self,
        input: &mut RecordCursor<'a, '_>,
        depth: usize,
    ) -> Result<Triple<&'a str>, LineError> {
        // RDF 1.2 triple terms can nest only in object position. Retain the
        // unfinished subject/predicate pairs in a caller-bounded frame stack,
        // rather than consuming a Rust call frame for every nested term.
        let mut parents = Vec::new();
        loop {
            let (subject, predicate) = self.head(input)?;
            if input.starts_with(b"<<(") && self.version == RdfVersion::V12 {
                if parents.len() == depth {
                    return Err(LineError::NestingLimit { limit: self.depth });
                }
                input.skip(b"<<(".len());
                input.space();
                // bounded: at most the caller's nesting depth.
                parents.push((subject, predicate));
                continue;
            }
            let object = self.atom(input)?;
            let mut triple = Triple::new(subject, predicate, object);
            input.space();
            while let Some((subject, predicate)) = parents.pop() {
                input.take_prefix(b")>>", SyntaxError::UnterminatedTripleTerm)?;
                triple = Triple::new(subject, predicate, Term::triple(triple));
                input.space();
            }
            return Ok(triple);
        }
    }

    /// A term that is not a triple term.
    #[inline(always)]
    fn atom<'a>(&'a self, input: &mut RecordCursor<'a, '_>) -> Result<Term<&'a str>, LineError> {
        Ok(match input.first() {
            Some(b'_') => Term::BlankNode(self.blank(input)?),
            Some(b'"') => Term::Literal(self.literal_parts(input)?.into_rdf12(&self.datatypes)?),
            _ => Term::Iri(input.iri(SyntaxError::Object)?),
        })
    }

    pub(crate) fn rdf11_triple<'a>(
        &'a self,
        input: &mut RecordCursor<'a, '_>,
    ) -> Result<Rdf11Triple<&'a str>, LineError> {
        let (subject, predicate) = self.head(input)?;
        let object = match input.first() {
            Some(b'_') => Rdf11Term::BlankNode(self.blank(input)?),
            Some(b'"') => {
                Rdf11Term::Literal(self.literal_parts(input)?.into_rdf11(&self.datatypes)?)
            }
            _ => Rdf11Term::Iri(input.iri(SyntaxError::Object)?),
        };
        input.space();
        Ok(Rdf11Triple::new(subject, predicate, object))
    }

    pub(crate) fn graph<'a>(
        &'a self,
        input: &mut RecordCursor<'a, '_>,
    ) -> Result<GraphName<&'a str>, LineError> {
        match input.first() {
            Some(b'.') => Ok(GraphName::Default),
            Some(b'_') => Ok(GraphName::BlankNode(self.blank(input)?)),
            _ => Ok(GraphName::Iri(input.iri(SyntaxError::GraphOrTerminator)?)),
        }
    }

    fn head<'a>(
        &'a self,
        input: &mut RecordCursor<'a, '_>,
    ) -> Result<(Subject<&'a str>, Iri<&'a str>), LineError> {
        let subject = if input.first() == Some(b'_') {
            Subject::BlankNode(self.blank(input)?)
        } else {
            Subject::Iri(input.iri(SyntaxError::Subject)?)
        };
        input.space();
        let predicate = input.iri(SyntaxError::Predicate)?;
        input.space();
        Ok((subject, predicate))
    }

    fn blank<'a>(
        &'a self,
        input: &mut RecordCursor<'a, '_>,
    ) -> Result<BlankNodeId<&'a str>, LineError> {
        BlankNodeId::try_new(self.scope.borrow(), input.blank_label()?)
            .map_err(|_| SyntaxError::BlankNodeLabel.into())
    }

    fn literal_parts<'a>(
        &'a self,
        input: &mut RecordCursor<'a, '_>,
    ) -> Result<LiteralParts<'a>, LineError> {
        let value = input.string()?;
        input.datatype(DatatypeOrigin::Implied);
        if self.version == RdfVersion::V12 {
            input.space();
        }
        if input.starts_with(b"^^") {
            input.skip(b"^^".len());
            if self.version == RdfVersion::V12 {
                input.space();
            }
            input.datatype(DatatypeOrigin::Written);
            return Ok(LiteralParts::Typed(
                value,
                input.iri(SyntaxError::MissingDatatype)?,
            ));
        }
        if input.first() != Some(b'@') {
            return Ok(LiteralParts::String(value));
        }
        let suffix = input.lang()?;
        let language = LanguageTag::try_new(suffix.tag).map_err(|_| SyntaxError::LanguageTag)?;
        let direction = match suffix.direction {
            None => return Ok(LiteralParts::Language(value, language)),
            Some(_) if self.version == RdfVersion::V11 => {
                return Err(SyntaxError::BaseDirection.into());
            }
            Some(LangDirection::Ltr) => BaseDirection::Ltr,
            Some(LangDirection::Rtl) => BaseDirection::Rtl,
        };
        Ok(LiteralParts::Directional(value, language, direction))
    }
}
