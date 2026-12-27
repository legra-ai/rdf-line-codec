use iri_rfc3987::Iri;
use rdf_structural_model::{Quad, Rdf11Quad, Rdf11Triple, Triple};
use tokio::io::AsyncRead;

use crate::beside::Beside;
use crate::cursor::RecordCursor;
use crate::literal_parts::ImpliedDatatypes;
use crate::nesting::MAX_NESTING;
use crate::owned::IntoOwned;
use crate::record_reader::RecordReader;
use crate::{RecordError, SyntaxError};

/// Select the RDF grammar accepted by the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RdfVersion {
    V11,
    V12,
}

/// RDF version labels defined by RDF 1.2 Concepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionAnnouncement {
    V11,
    V12Basic,
    V12,
}

/// A record framing, syntax, or configuration failure.
#[derive(Debug)]
pub enum LineError {
    Record(RecordError),
    /// The record is not valid in the selected syntax.
    Syntax(SyntaxError),
    NestingLimit {
        limit: usize,
    },
    UnsupportedVersion(String),
    /// See [`LineReader::with_comments`](crate::LineReader::with_comments).
    CommentLimit {
        limit: usize,
    },
}

impl std::fmt::Display for LineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Record(error) => error.fmt(f),
            Self::Syntax(reason) => write!(f, "invalid RDF line record: {reason}"),
            Self::UnsupportedVersion(version) => write!(f, "unsupported RDF version {version:?}"),
            Self::CommentLimit { limit } => {
                write!(f, "comments between two statements exceed {limit} bytes")
            }
            Self::NestingLimit { limit } => write!(f, "triple term nesting exceeds {limit}"),
        }
    }
}

impl From<SyntaxError> for LineError {
    fn from(reason: SyntaxError) -> Self {
        Self::Syntax(reason)
    }
}

impl std::error::Error for LineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Record(error) => Some(error),
            _ => None,
        }
    }
}

/// Parser configuration for one RDF document. Give independent documents
/// distinct blank-node scopes. A depth of zero disallows triple terms, and
/// one above 128 counts as that: a triple term takes stack for every level
/// when it is copied, compared or dropped.
///
/// The `*_in_place` methods lend the statement's text from the record,
/// decoding escapes over the record's own bytes; the others return owned
/// values.
pub struct LineSyntax {
    pub(crate) scope: Iri<String>,
    pub(crate) version: RdfVersion,
    pub(crate) depth: usize,
    pub(crate) datatypes: ImpliedDatatypes,
}

impl LineSyntax {
    pub fn new(scope: Iri<String>, version: RdfVersion, depth: usize) -> Self {
        Self {
            scope,
            version,
            depth: depth.min(MAX_NESTING),
            datatypes: ImpliedDatatypes::new(),
        }
    }

    /// Parse a single physical record without its line terminator,
    /// borrowing every term from it.
    pub fn parse_ntriple_in_place<'a>(
        &'a self,
        record: &'a mut [u8],
    ) -> Result<Option<Triple<&'a str>>, LineError> {
        self.ntriple_beside(RecordCursor::one_line(record)?, &mut Beside::default())
    }

    pub(crate) fn ntriple_beside<'a>(
        &'a self,
        record: &'a mut [u8],
        beside: &mut Beside,
    ) -> Result<Option<Triple<&'a str>>, LineError> {
        let Some(mut input) = self.statement(record, beside)? else {
            return Ok(None);
        };
        let triple = self.triple(&mut input)?;
        input.finish()?;
        Ok(Some(triple))
    }

    /// Parse a single physical record, retaining its graph name and
    /// borrowing every term from the record.
    pub fn parse_nquad_in_place<'a>(
        &'a self,
        record: &'a mut [u8],
    ) -> Result<Option<Quad<&'a str>>, LineError> {
        self.nquad_beside(RecordCursor::one_line(record)?, &mut Beside::default())
    }

    pub(crate) fn nquad_beside<'a>(
        &'a self,
        record: &'a mut [u8],
        beside: &mut Beside,
    ) -> Result<Option<Quad<&'a str>>, LineError> {
        let Some(mut input) = self.statement(record, beside)? else {
            return Ok(None);
        };
        let triple = self.triple(&mut input)?;
        let graph = self.graph(&mut input)?;
        input.finish()?;
        Ok(Some(Quad::new(triple, graph)))
    }

    /// Parse an N-Triples record into native RDF 1.1 values borrowed from
    /// it. Requires an RDF 1.1 configuration.
    pub fn parse_rdf11_ntriple_in_place<'a>(
        &'a self,
        record: &'a mut [u8],
    ) -> Result<Option<Rdf11Triple<&'a str>>, LineError> {
        self.require_rdf11()?;
        self.rdf11_ntriple_beside(RecordCursor::one_line(record)?, &mut Beside::default())
    }

    pub(crate) fn rdf11_ntriple_beside<'a>(
        &'a self,
        record: &'a mut [u8],
        beside: &mut Beside,
    ) -> Result<Option<Rdf11Triple<&'a str>>, LineError> {
        let Some(mut input) = self.rdf11_statement(record, beside)? else {
            return Ok(None);
        };
        let triple = self.rdf11_triple(&mut input)?;
        input.finish()?;
        Ok(Some(triple))
    }

    /// Parse an N-Quads record into native RDF 1.1 values borrowed from
    /// it. Requires an RDF 1.1 configuration.
    pub fn parse_rdf11_nquad_in_place<'a>(
        &'a self,
        record: &'a mut [u8],
    ) -> Result<Option<Rdf11Quad<&'a str>>, LineError> {
        self.require_rdf11()?;
        self.rdf11_nquad_beside(RecordCursor::one_line(record)?, &mut Beside::default())
    }

    pub(crate) fn rdf11_nquad_beside<'a>(
        &'a self,
        record: &'a mut [u8],
        beside: &mut Beside,
    ) -> Result<Option<Rdf11Quad<&'a str>>, LineError> {
        let Some(mut input) = self.rdf11_statement(record, beside)? else {
            return Ok(None);
        };
        let triple = self.rdf11_triple(&mut input)?;
        let graph = self.graph(&mut input)?;
        input.finish()?;
        Ok(Some(Rdf11Quad::new(triple, graph)))
    }

    /// Parse a single physical record without its line terminator.
    pub fn parse_ntriple(&self, record: &[u8]) -> Result<Option<Triple>, LineError> {
        self.parse_ntriple_in_place(&mut record.to_vec())?
            .map(IntoOwned::into_owned)
            .transpose()
    }

    /// Parse a single physical record, retaining its graph name.
    pub fn parse_nquad(&self, record: &[u8]) -> Result<Option<Quad>, LineError> {
        self.parse_nquad_in_place(&mut record.to_vec())?
            .map(IntoOwned::into_owned)
            .transpose()
    }

    /// Parse a physical N-Triples record into native RDF 1.1 values.
    /// Requires an RDF 1.1 configuration.
    pub fn parse_rdf11_ntriple(&self, record: &[u8]) -> Result<Option<Rdf11Triple>, LineError> {
        self.parse_rdf11_ntriple_in_place(&mut record.to_vec())?
            .map(IntoOwned::into_owned)
            .transpose()
    }

    /// Parse a physical N-Quads record into native RDF 1.1 values.
    /// Requires an RDF 1.1 configuration.
    pub fn parse_rdf11_nquad(&self, record: &[u8]) -> Result<Option<Rdf11Quad>, LineError> {
        self.parse_rdf11_nquad_in_place(&mut record.to_vec())?
            .map(IntoOwned::into_owned)
            .transpose()
    }

    pub async fn next_ntriple<R: AsyncRead + Unpin>(
        &self,
        reader: &mut RecordReader<R>,
    ) -> Result<Option<Triple>, LineError> {
        next_value(reader, |record, beside| {
            self.ntriple_beside(record, beside)?
                .map(IntoOwned::into_owned)
                .transpose()
        })
        .await
    }

    pub async fn next_nquad<R: AsyncRead + Unpin>(
        &self,
        reader: &mut RecordReader<R>,
    ) -> Result<Option<Quad>, LineError> {
        next_value(reader, |record, beside| {
            self.nquad_beside(record, beside)?
                .map(IntoOwned::into_owned)
                .transpose()
        })
        .await
    }

    pub async fn next_rdf11_ntriple<R: AsyncRead + Unpin>(
        &self,
        reader: &mut RecordReader<R>,
    ) -> Result<Option<Rdf11Triple>, LineError> {
        self.require_rdf11()?;
        next_value(reader, |record, beside| {
            self.rdf11_ntriple_beside(record, beside)?
                .map(IntoOwned::into_owned)
                .transpose()
        })
        .await
    }

    pub async fn next_rdf11_nquad<R: AsyncRead + Unpin>(
        &self,
        reader: &mut RecordReader<R>,
    ) -> Result<Option<Rdf11Quad>, LineError> {
        self.require_rdf11()?;
        next_value(reader, |record, beside| {
            self.rdf11_nquad_beside(record, beside)?
                .map(IntoOwned::into_owned)
                .transpose()
        })
        .await
    }

    /// Recognize a case-sensitive RDF 1.2 VERSION announcement. This
    /// reports the document hint without changing the configured grammar.
    pub fn parse_version_announcement(
        &self,
        record: &[u8],
    ) -> Result<Option<VersionAnnouncement>, LineError> {
        self.version_announcement(&mut RecordCursor::new(
            RecordCursor::one_line(&mut record.to_vec())?,
            &mut Beside::default(),
        )?)
    }

    /// The cursor over a statement record, or `None` for a record that
    /// holds no statement: blank, a comment, or a version announcement.
    fn statement<'a, 'm>(
        &self,
        record: &'a mut [u8],
        beside: &'m mut Beside,
    ) -> Result<Option<RecordCursor<'a, 'm>>, LineError> {
        let mut input = RecordCursor::new(record, beside)?;
        if input.is_ignored() || self.version_announcement(&mut input)?.is_some() {
            return Ok(None);
        }
        Ok(Some(input))
    }

    /// Check a record that holds no statement: blank, a comment, or a
    /// version announcement.
    pub(crate) fn check_non_statement(
        &self,
        record: &mut [u8],
        beside: &mut Beside,
    ) -> Result<(), LineError> {
        let mut input = RecordCursor::new(record, beside)?;
        if input.is_ignored() || self.version_announcement(&mut input)?.is_some() {
            Ok(())
        } else {
            Err(SyntaxError::Subject.into())
        }
    }

    fn rdf11_statement<'a, 'm>(
        &self,
        record: &'a mut [u8],
        beside: &'m mut Beside,
    ) -> Result<Option<RecordCursor<'a, 'm>>, LineError> {
        self.require_rdf11()?;
        let mut input = RecordCursor::new(record, beside)?;
        Ok((!input.is_ignored()).then_some(input))
    }

    pub(crate) fn require_rdf11(&self) -> Result<(), LineError> {
        if self.version == RdfVersion::V11 {
            Ok(())
        } else {
            Err(SyntaxError::RequiresRdf11.into())
        }
    }

    fn version_announcement(
        &self,
        input: &mut RecordCursor<'_, '_>,
    ) -> Result<Option<VersionAnnouncement>, LineError> {
        if !input.starts_with(b"VERSION") {
            return Ok(None);
        }
        if self.version != RdfVersion::V12 {
            return Err(SyntaxError::VersionAnnouncement.into());
        }
        input.skip(b"VERSION".len());
        input.space();
        if input.first() != Some(b'"') {
            return Err(SyntaxError::VersionAnnouncement.into());
        }
        let spelling = input.string()?;
        input.space();
        if !input.is_ignored() {
            return Err(SyntaxError::VersionAnnouncement.into());
        }
        match spelling {
            "1.1" => Ok(Some(VersionAnnouncement::V11)),
            "1.2-basic" => Ok(Some(VersionAnnouncement::V12Basic)),
            "1.2" => Ok(Some(VersionAnnouncement::V12)),
            _ => Err(LineError::UnsupportedVersion(spelling.to_owned())),
        }
    }
}

/// Pull records until one holds a statement, stopping the reader on a
/// syntax error.
async fn next_value<R: AsyncRead + Unpin, T>(
    reader: &mut RecordReader<R>,
    mut parse: impl FnMut(&mut [u8], &mut Beside) -> Result<Option<T>, LineError>,
) -> Result<Option<T>, LineError> {
    let mut beside = Beside::default();
    reader.datatype = None;
    loop {
        let Some(record) = reader.next_record_mut().await.map_err(LineError::Record)? else {
            return Ok(None);
        };
        match parse(record, &mut beside) {
            Ok(None) => {}
            Ok(value) => {
                reader.datatype = beside.datatype;
                return Ok(value);
            }
            Err(error) => {
                reader.stopped = true;
                return Err(error);
            }
        }
    }
}
