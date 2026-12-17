use std::{io, num::NonZeroUsize};

use iri_rfc3987::Iri;
use rdf_structural_model::{GraphName, Quad, Rdf11Quad, Rdf11Triple, Triple};
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::encoder::Encoder;
use crate::record_buffer::RecordBuffer;
use crate::{RdfVersion, VersionAnnouncement};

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
    #[error("flush the staged record before staging another")]
    PendingRecord,
    #[error("line output stopped after an earlier I/O error")]
    Stopped,
}

/// Bounded async writer for either RDF line format.
///
/// Stage one record, then await [Self::flush] before obtaining another
/// input value. A cancelled flush can be resumed on this writer. An I/O
/// failure can leave a partial record in the sink and stops the writer.
pub struct LineWriter<W> {
    sink: W,
    record: RecordBuffer,
    offset: usize,
    limit: usize,
    version: RdfVersion,
    depth: usize,
    stopped: bool,
    blank_node_scope: Option<Iri<String>>,
}

impl<W: AsyncWrite + Unpin> LineWriter<W> {
    /// The byte limit counts the entire encoded record, including its newline.
    pub fn new(sink: W, version: RdfVersion, limit: NonZeroUsize, depth: usize) -> Self {
        Self {
            sink,
            record: RecordBuffer::new(),
            offset: 0,
            limit: limit.get(),
            version,
            depth,
            stopped: false,
            blank_node_scope: None,
        }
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
        let mut writer = Self::new(sink, version, limit, depth);
        writer.blank_node_scope = Some(scope);
        writer
    }

    /// Stage one RDF 1.2 VERSION directive, including its newline.
    ///
    /// The hint is caller-selected and leaves the configured writer grammar
    /// unchanged. Flush it before staging the next record. RDF 1.1 writers
    /// reject all directives, including the 1.1 hint.
    pub fn stage_version_announcement(
        &mut self,
        announcement: VersionAnnouncement,
    ) -> Result<(), WriteError> {
        self.check_stage()?;
        if self.version != RdfVersion::V12 {
            return Err(WriteError::Version);
        }
        let bytes = match announcement {
            VersionAnnouncement::V11 => b"VERSION \"1.1\"\n".as_slice(),
            VersionAnnouncement::V12Basic => b"VERSION \"1.2-basic\"\n".as_slice(),
            VersionAnnouncement::V12 => b"VERSION \"1.2\"\n".as_slice(),
        };
        self.record.extend(bytes, self.limit)
    }

    /// Validate and encode a triple without writing to the sink.
    pub fn stage_ntriple(&mut self, triple: &Triple) -> Result<(), WriteError> {
        self.stage(
            &GraphName::Default,
            self.version == RdfVersion::V12,
            |encoder| encoder.triple(triple, encoder.depth),
        )
    }

    /// Validate and encode a quad without writing to the sink.
    pub fn stage_nquad(&mut self, quad: &Quad) -> Result<(), WriteError> {
        self.stage(quad.graph(), true, |encoder| {
            encoder.triple(quad.triple(), encoder.depth)
        })
    }

    /// Stage a native RDF 1.1 triple. Requires an RDF 1.1 configuration.
    pub fn stage_rdf11_ntriple(&mut self, triple: &Rdf11Triple) -> Result<(), WriteError> {
        self.stage(&GraphName::Default, false, |encoder| {
            encoder.rdf11_triple(triple)
        })
    }

    /// Stage a native RDF 1.1 quad. Requires an RDF 1.1 configuration.
    pub fn stage_rdf11_nquad(&mut self, quad: &Rdf11Quad) -> Result<(), WriteError> {
        self.stage(quad.graph(), true, |encoder| {
            encoder.rdf11_triple(quad.triple())
        })
    }

    fn stage(
        &mut self,
        graph: &GraphName,
        escape_tabs: bool,
        encode: impl FnOnce(&mut Encoder<'_>) -> Result<(), WriteError>,
    ) -> Result<(), WriteError> {
        self.check_stage()?;
        let mut encoder = Encoder {
            output: &mut self.record,
            escape_tabs,
            limit: self.limit,
            version: self.version,
            depth: self.depth,
            blank_node_scope: self.blank_node_scope.as_ref(),
        };
        if let Err(error) = encode(&mut encoder).and_then(|()| encoder.finish_record(graph)) {
            self.record.clear();
            return Err(error);
        }
        Ok(())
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

    /// Write any staged bytes and flush the underlying sink.
    pub async fn flush(&mut self) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        if let Err(error) = self.flush_inner().await {
            self.stopped = true;
            return Err(WriteError::Io(error));
        }
        self.record.clear();
        self.offset = 0;
        Ok(())
    }

    async fn flush_inner(&mut self) -> io::Result<()> {
        while self.offset < self.record.len() {
            let written = self
                .sink
                .write(&self.record.as_slice()[self.offset..])
                .await?;
            if written == 0 {
                return Err(io::Error::from(io::ErrorKind::WriteZero));
            }
            self.offset += written;
        }
        self.sink.flush().await
    }

    /// Recover the sink after successful delivery of all staged records.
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
