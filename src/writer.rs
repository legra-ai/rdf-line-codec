use std::{io, num::NonZeroUsize};

use iri_rfc3987::Iri;
use rdf_structural_model::{Rdf11Quad, Rdf11Triple};
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::record_buffer::RecordBuffer;
use crate::view::{QuadView, TripleView};
use crate::{LineEncoder, RdfVersion, VersionAnnouncement};

/// A record validation or output failure.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("line output failed: {0}")]
    Io(#[source] io::Error),
    #[error("output exceeds the {limit}-byte record limit")]
    TooLong { limit: usize },
    #[error("value or staging method is incompatible with the configured RDF version")]
    Version,
    #[error("triple term nesting exceeds {limit}")]
    NestingLimit { limit: usize },
    #[error("blank node does not belong to the configured document scope")]
    BlankNodeScope,
    #[error("blank node identifier is not a line-syntax label")]
    BlankNodeLabel,
    #[error("write the staged record before staging another")]
    PendingRecord,
    #[error("line output stopped after an earlier I/O error")]
    Stopped,
}

/// Bounded async writer for either RDF line format.
///
/// Staging, writing and flushing are separate steps:
///
/// 1. A `stage_*` method encodes one record in memory. It touches no sink.
/// 2. [`Self::write_staged`] hands the record to the sink. The call waits
///    while the sink accepts no bytes, which is the back-pressure. The bytes
///    may still sit in a buffer of the sink, such as a
///    [`BufWriter`](tokio::io::BufWriter) or a compressor.
/// 3. [`Self::flush`] also flushes the sink. Await it when the bytes must
///    leave such a buffer: usually once, at the end of the document.
///    Flushing every record defeats the buffer and ruins compression.
///
/// The writer makes one sink write per record, so put a buffer in front of a
/// sink whose writes are expensive.
///
/// Both output steps can be cancelled: await either again on this writer to
/// resume, without losing or repeating a byte. Until a staged record is
/// written completely, staging another is refused. An I/O failure can leave
/// a partial record in the sink and stops the writer.
pub struct LineWriter<W> {
    sink: W,
    encoder: LineEncoder,
    record: RecordBuffer,
    offset: usize,
    stopped: bool,
}

impl<W: AsyncWrite + Unpin> LineWriter<W> {
    /// The byte limit counts the entire encoded record, including its newline.
    pub fn new(sink: W, version: RdfVersion, limit: NonZeroUsize, depth: usize) -> Self {
        Self::with_encoder(sink, LineEncoder::new(version, limit, depth))
    }

    /// Preserve valid source labels from a single document scope.
    ///
    /// Staging refuses a blank node outside that scope or with an invalid
    /// line label. Use [Self::new] to encode identities from multiple scopes.
    pub fn preserving_blank_node_labels(
        sink: W,
        version: RdfVersion,
        limit: NonZeroUsize,
        depth: usize,
        scope: Iri<String>,
    ) -> Self {
        let encoder = LineEncoder::preserving_blank_node_labels(version, limit, depth, scope);
        Self::with_encoder(sink, encoder)
    }

    /// Write the lines of `encoder` to `sink`.
    pub fn with_encoder(sink: W, encoder: LineEncoder) -> Self {
        Self {
            sink,
            encoder,
            record: RecordBuffer::new(),
            offset: 0,
            stopped: false,
        }
    }

    /// Stage one RDF 1.2 VERSION directive, including its newline.
    ///
    /// The hint is caller-selected and leaves the configured writer grammar
    /// unchanged. Write it before staging the next record. RDF 1.1 writers
    /// reject all directives, including the 1.1 hint.
    pub fn stage_version_announcement(
        &mut self,
        announcement: VersionAnnouncement,
    ) -> Result<(), WriteError> {
        self.check_stage()?;
        self.encoder.announcement(announcement, &mut self.record)
    }

    /// Validate and encode a triple without writing to the sink.
    ///
    /// Takes a [`TripleView`] of the caller's own text, or a reference to a
    /// structural triple.
    #[inline]
    pub fn stage_ntriple<'a>(
        &mut self,
        triple: impl Into<TripleView<'a>>,
    ) -> Result<(), WriteError> {
        self.check_stage()?;
        self.encoder.ntriple(&triple.into(), &mut self.record)
    }

    /// Validate and encode a quad without writing to the sink.
    ///
    /// Takes a [`QuadView`] of the caller's own text, or a reference to a
    /// structural quad.
    #[inline]
    pub fn stage_nquad<'a>(&mut self, quad: impl Into<QuadView<'a>>) -> Result<(), WriteError> {
        self.check_stage()?;
        self.encoder.nquad(&quad.into(), &mut self.record)
    }

    /// Stage a native RDF 1.1 triple. Requires an RDF 1.1 configuration.
    pub fn stage_rdf11_ntriple(&mut self, triple: &Rdf11Triple) -> Result<(), WriteError> {
        self.check_rdf11()?;
        self.stage_ntriple(triple)
    }

    /// Stage a native RDF 1.1 quad. Requires an RDF 1.1 configuration.
    pub fn stage_rdf11_nquad(&mut self, quad: &Rdf11Quad) -> Result<(), WriteError> {
        self.check_rdf11()?;
        self.stage_nquad(quad)
    }

    fn check_rdf11(&self) -> Result<(), WriteError> {
        self.check_stage()?;
        match self.encoder.version() {
            RdfVersion::V11 => Ok(()),
            RdfVersion::V12 => Err(WriteError::Version),
        }
    }

    fn check_stage(&self) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        if !self.record.is_empty() {
            return Err(WriteError::PendingRecord);
        }
        Ok(())
    }

    /// Write the staged record to the sink, without flushing the sink.
    ///
    /// Returns when the sink has accepted every byte; does nothing when no
    /// record is staged.
    pub async fn write_staged(&mut self) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        while self.offset < self.record.len() {
            let rest = &self.record.as_slice()[self.offset..];
            let result = match self.sink.write(rest).await {
                Ok(0) => Err(io::Error::from(io::ErrorKind::WriteZero)),
                result => result,
            };
            self.offset += self.checked(result)?;
        }
        self.record.clear();
        self.offset = 0;
        Ok(())
    }

    /// Write any staged record, then flush the sink.
    pub async fn flush(&mut self) -> Result<(), WriteError> {
        self.write_staged().await?;
        let result = self.sink.flush().await;
        self.checked(result)
    }

    /// Stop the writer on an I/O failure.
    fn checked<T>(&mut self, result: io::Result<T>) -> Result<T, WriteError> {
        result.map_err(|error| {
            self.stopped = true;
            WriteError::Io(error)
        })
    }

    /// Recover the sink once every staged record is written. The sink is not
    /// flushed here; its buffered bytes stay in it.
    pub fn into_inner(self) -> Result<W, WriteError> {
        if self.stopped {
            Err(WriteError::Stopped)
        } else if self.record.is_empty() {
            Ok(self.sink)
        } else {
            Err(WriteError::PendingRecord)
        }
    }
}
