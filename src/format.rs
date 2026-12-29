//! N-Triples for a program that takes any ontology format.

use owl_structural_model::{
    DocumentBytes, DocumentSyntax, FormatError, FormatInput, PassedOver, TripleFormat, TripleReader,
};
use rdf_structural_model::Triple;
use tokio::io::AsyncRead;

use crate::{LineError, LineReader, LineSyntax, RdfVersion, RecordError, nesting::MAX_NESTING};

/// Reads the triples of N-Triples documents, RDF 1.1 and 1.2, for a loader or
/// a tool that takes any [`TripleFormat`].
///
/// A blank node is scoped to its document. A line has at most as many bytes as
/// the caller lets a codec hold ([`FormatInput::held_bytes`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NTriplesFormat;

/// The triples of one N-Triples document.
pub struct NTriples<R>(LineReader<R>);

impl TripleFormat for NTriplesFormat {
    type Triples<S>
        = NTriples<S::Reader>
    where
        S: DocumentBytes + 'static;

    fn reads(&self, syntax: DocumentSyntax) -> bool {
        syntax == DocumentSyntax::NTriples
    }

    async fn triples<S: DocumentBytes + 'static>(
        &self,
        input: &mut FormatInput<'_, S>,
    ) -> Result<Self::Triples<S>, FormatError> {
        let scope = input.location().iri().clone();
        let syntax = LineSyntax::new(scope, RdfVersion::V12, MAX_NESTING);
        let line = input.held_bytes();
        Ok(NTriples(LineReader::new(input.read().await?, line, syntax)))
    }
}

impl<R: AsyncRead + Send + Unpin> TripleReader for NTriples<R> {
    async fn next_triple(&mut self) -> Result<Option<Triple>, FormatError> {
        match self.0.next_owned_ntriple().await {
            Ok(triple) => Ok(triple),
            Err(error) => Err(error.into_format_error().at(self.0.error_position())),
        }
    }

    /// N-Triples has no named graphs; a statement with one is an error.
    fn passed_over(&self) -> PassedOver {
        PassedOver::NOTHING
    }
}

impl LineError {
    fn into_format_error(self) -> FormatError {
        match self {
            Self::Record(RecordError::Io(error)) => FormatError::read_failed(error),
            Self::Record(RecordError::TooLong { .. })
            | Self::NestingLimit { .. }
            | Self::CommentLimit { .. } => FormatError::limit(self),
            Self::Record(RecordError::Stopped) | Self::Syntax(_) | Self::UnsupportedVersion(_) => {
                FormatError::decode(self)
            }
        }
    }
}

impl<R> std::fmt::Debug for NTriples<R> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("NTriples").finish_non_exhaustive()
    }
}
