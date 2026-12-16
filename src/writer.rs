use std::{io, num::NonZeroUsize};

use iri_rfc3987::Iri;
use rdf_structural_model::{
    BlankNodeId, GraphName, Literal, LiteralFacets, Quad, Subject, Term, Triple,
};
use rdf_winnow::pn::{is_pn_chars, is_pn_chars_u};
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::{RdfVersion, VersionAnnouncement};

/// A record validation or output failure.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("line output failed: {0}")]
    Io(#[source] io::Error),
    #[error("output exceeds the {limit}-byte record limit")]
    TooLong { limit: usize },
    #[error("value requires RDF 1.2")]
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
    record: Vec<u8>,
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
            record: Vec::new(),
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
        if bytes.len() > self.limit {
            return Err(WriteError::TooLong { limit: self.limit });
        }
        self.record.reserve_exact(bytes.len());
        self.record.extend_from_slice(bytes);
        Ok(())
    }

    /// Validate and encode a triple without writing to the sink.
    pub fn stage_ntriple(&mut self, triple: &Triple) -> Result<(), WriteError> {
        self.stage(triple, &GraphName::Default, self.version == RdfVersion::V12)
    }

    /// Validate and encode a quad without writing to the sink.
    pub fn stage_nquad(&mut self, quad: &Quad) -> Result<(), WriteError> {
        self.stage(quad.triple(), quad.graph(), true)
    }

    fn stage(
        &mut self,
        triple: &Triple,
        graph: &GraphName,
        escape_tabs: bool,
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
        if let Err(error) = encoder.record(triple, graph) {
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
            let written = self.sink.write(&self.record[self.offset..]).await?;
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

struct Encoder<'a> {
    output: &'a mut Vec<u8>,
    escape_tabs: bool,
    blank_node_scope: Option<&'a Iri<String>>,
    limit: usize,
    version: RdfVersion,
    depth: usize,
}

impl Encoder<'_> {
    fn append(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        if bytes.len() > self.limit - self.output.len() {
            return Err(WriteError::TooLong { limit: self.limit });
        }
        if bytes.len() > self.output.capacity() - self.output.len() {
            let capacity = self.output.capacity().saturating_mul(2).min(self.limit);
            let required = self.output.len() + bytes.len();
            self.output
                .reserve_exact(capacity.max(required) - self.output.len());
        }
        self.output.extend_from_slice(bytes);
        Ok(())
    }

    fn text(&mut self, value: &str) -> Result<(), WriteError> {
        self.append(value.as_bytes())
    }

    fn iri(&mut self, value: &str) -> Result<(), WriteError> {
        self.append(b"<")?;
        self.text(value)?;
        self.append(b">")
    }

    // Use an injective document label for the (scope, label) pair. This
    // preserves identity across positions without a document-sized map.
    fn blank(&mut self, blank: &BlankNodeId) -> Result<(), WriteError> {
        if let Some(scope) = self.blank_node_scope {
            if blank.scope() != scope {
                return Err(WriteError::BlankNodeScope);
            }
            let label = blank.label();
            let mut chars = label.chars();
            if !chars
                .next()
                .is_some_and(|ch| is_pn_chars_u(ch) || ch.is_ascii_digit())
                || label.ends_with('.')
                || !chars.all(|ch| ch == '.' || is_pn_chars(ch))
            {
                return Err(WriteError::BlankNodeLabel);
            }
            self.append(b"_:")?;
            return self.text(label);
        }
        self.append(b"_:b")?;
        self.hex(blank.scope().as_str().as_bytes())?;
        self.append(b"_")?;
        self.hex(blank.label().as_bytes())
    }

    fn hex(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for &byte in bytes {
            self.append(&[HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]])?;
        }
        Ok(())
    }

    fn record(&mut self, triple: &Triple, graph: &GraphName) -> Result<(), WriteError> {
        self.triple(triple, self.depth)?;
        match graph {
            GraphName::Default => {}
            GraphName::Iri(iri) => {
                self.append(b" ")?;
                self.iri(iri.as_str())?;
            }
            GraphName::BlankNode(blank) => {
                self.append(b" ")?;
                self.blank(blank)?;
            }
            GraphName::Extension(never) => match *never {},
        }
        self.append(b" .\n")
    }

    fn triple(&mut self, mut triple: &Triple, mut remaining: usize) -> Result<(), WriteError> {
        let mut opened = 0_usize;
        loop {
            match triple.subject() {
                Subject::Iri(iri) => self.iri(iri.as_str())?,
                Subject::BlankNode(blank) => self.blank(blank)?,
                Subject::Extension(never) => match *never {},
            }
            self.append(b" ")?;
            self.iri(triple.predicate().as_str())?;
            self.append(b" ")?;
            match triple.object() {
                Term::Iri(iri) => self.iri(iri.as_str())?,
                Term::BlankNode(blank) => self.blank(blank)?,
                Term::Literal(literal) => self.literal(literal)?,
                Term::Triple(inner) => {
                    if self.version == RdfVersion::V11 {
                        return Err(WriteError::Version);
                    }
                    remaining = remaining
                        .checked_sub(1)
                        .ok_or(WriteError::NestingLimit { limit: self.depth })?;
                    self.append(b"<<( ")?;
                    opened += 1;
                    triple = inner;
                    continue;
                }
                Term::Extension(never) => match *never {},
            }
            for _ in 0..opened {
                self.append(b" )>>")?;
            }
            return Ok(());
        }
    }

    // The caller supplies a BMP character covered by the RDF 1.2 literal rules.
    fn uchar(&mut self, ch: char) -> Result<(), WriteError> {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let code = ch as usize;
        self.append(&[
            b'\\',
            b'u',
            HEX[(code >> 12) & 15],
            HEX[(code >> 8) & 15],
            HEX[(code >> 4) & 15],
            HEX[code & 15],
        ])
    }

    fn language(&mut self, language: &str) -> Result<(), WriteError> {
        if self.version == RdfVersion::V11 {
            return self.text(language);
        }
        for byte in language.bytes() {
            self.append(&[byte.to_ascii_lowercase()])?;
        }
        Ok(())
    }

    fn literal(&mut self, literal: &Literal) -> Result<(), WriteError> {
        self.append(b"\"")?;
        for ch in literal.lexical().chars() {
            match ch {
                '"' => self.append(b"\\\"")?,
                '\\' => self.append(b"\\\\")?,
                '\n' => self.append(b"\\n")?,
                '\r' => self.append(b"\\r")?,
                '\t' if self.escape_tabs => self.append(b"\\t")?,
                '\u{8}' if self.version == RdfVersion::V12 => self.append(b"\\b")?,
                '\u{c}' if self.version == RdfVersion::V12 => self.append(b"\\f")?,
                '\u{0}'..='\u{7}'
                | '\u{b}'
                | '\u{e}'..='\u{1f}'
                | '\u{7f}'
                | '\u{fffe}'
                | '\u{ffff}'
                    if self.version == RdfVersion::V12 =>
                {
                    self.uchar(ch)?;
                }
                _ => self.text(ch.encode_utf8(&mut [0; 4]))?,
            }
        }
        self.append(b"\"")?;
        let metadata = literal.metadata();
        match metadata.facets() {
            LiteralFacets::None => {
                if metadata.datatype().as_str() == "http://www.w3.org/2001/XMLSchema#string" {
                    return Ok(());
                }
                self.append(b"^^")?;
                self.iri(metadata.datatype().as_str())
            }
            LiteralFacets::Language(language) => {
                self.append(b"@")?;
                self.language(language.as_str())
            }
            LiteralFacets::Directional {
                language,
                direction,
            } => {
                if self.version == RdfVersion::V11 {
                    return Err(WriteError::Version);
                }
                self.append(b"@")?;
                self.language(language.as_str())?;
                self.append(b"--")?;
                self.text(direction.as_str())
            }
        }
    }
}
