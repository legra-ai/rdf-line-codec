//! Terms on their own, outside a statement.

use rdf_structural_model::Term;

use crate::beside::Beside;
use crate::cursor::RecordCursor;
use crate::owned::IntoOwned;
use crate::{LineError, LineSyntax};

impl LineSyntax {
    /// Parse one term in N-Triples syntax: an IRI, blank node or literal,
    /// or a triple term with RDF 1.2.
    ///
    /// Spaces and tabs may surround the term; a comment, a line ending or
    /// anything else may not. A blank node belongs to the scope of this
    /// syntax, as in a statement. The caller bounds the length of `text`.
    ///
    /// ```
    /// use rdf_line_codec::{LineEncoder, LineSyntax, RdfVersion};
    /// use std::num::NonZeroUsize;
    ///
    /// let scope = iri_rfc3987::Iri::parse("urn:example:document")?.to_owned();
    /// let term = LineSyntax::new(scope, RdfVersion::V12, 4).parse_term(b"\"chat\"@fr")?;
    ///
    /// let mut text = Vec::new();
    /// LineEncoder::new(RdfVersion::V12, NonZeroUsize::MAX, 4).encode_term(&term, &mut text)?;
    /// assert_eq!(text, b"\"chat\"@fr");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`LineError::Syntax`] for anything but one term, and
    /// [`LineError::NestingLimit`] for a triple term nested too deep.
    pub fn parse_term(&self, text: &[u8]) -> Result<Term, LineError> {
        self.parse_term_in_place(&mut text.to_vec())?.into_owned()
    }

    /// As [`Self::parse_term`], borrowing the term from `text`, in which
    /// escapes are decoded.
    ///
    /// # Errors
    /// As [`Self::parse_term`].
    pub fn parse_term_in_place<'a>(
        &'a self,
        text: &'a mut [u8],
    ) -> Result<Term<&'a str>, LineError> {
        let mut beside = Beside::default();
        let mut input = RecordCursor::new(RecordCursor::one_line(text)?, &mut beside)?;
        let term = self.term(&mut input)?;
        input.finish_term()?;
        Ok(term)
    }
}
