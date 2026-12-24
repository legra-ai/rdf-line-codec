//! The public encoder: statements to N-Triples and N-Quads lines in memory.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;

use crate::nesting::MAX_NESTING;
use crate::record_buffer::{AppendedRecord, RecordOutput};
use crate::record_encoder::RecordEncoder;
use crate::view::{GraphView, ObjectView, QuadView, TripleView};
use crate::{RdfVersion, VersionAnnouncement, WriteError};

/// Encodes statements as lines, appended to the caller's buffer.
///
/// This is the encoder inside [`LineWriter`](crate::LineWriter), without a
/// sink: use it where lines are collected in memory, for example to encode
/// batches on several threads. It accepts borrowed views and structural
/// values alike, through the same code, and copies no term before encoding
/// it.
///
/// ```
/// use std::num::NonZeroUsize;
/// use rdf_line_codec::{
///     GraphView, IriView, LineEncoder, LiteralView, ObjectView, QuadView, RdfVersion,
///     SubjectView, TripleView,
/// };
///
/// let encoder = LineEncoder::new(RdfVersion::V11, NonZeroUsize::MAX, 0);
/// let mut lines = Vec::new();
/// let predicate = IriView::parse("http://example.org/name")?;
/// for (subject, name) in [("http://example.org/1", "Ada"), ("http://example.org/2", "Alan")] {
///     let triple = TripleView::new(
///         SubjectView::Iri(IriView::parse(subject)?),
///         predicate,
///         ObjectView::Literal(LiteralView::string(name)),
///     );
///     encoder.encode_nquad(QuadView::new(triple, GraphView::Default), &mut lines)?;
/// }
/// assert!(lines.starts_with(b"<http://example.org/1> <http://example.org/name> \"Ada\" .\n"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct LineEncoder {
    limit: usize,
    version: RdfVersion,
    depth: usize,
    blank_node_scope: Option<Iri<String>>,
}

impl LineEncoder {
    /// `limit` bounds each encoded line in bytes, including its newline, and
    /// `depth` the nesting of triple terms, 128 at most.
    ///
    /// Blank-node labels are generated from scope and label, so nodes of
    /// different scopes stay distinct.
    #[must_use]
    pub fn new(version: RdfVersion, limit: NonZeroUsize, depth: usize) -> Self {
        Self {
            limit: limit.get(),
            version,
            depth: depth.min(MAX_NESTING),
            blank_node_scope: None,
        }
    }

    /// Preserve valid source labels from a single document scope.
    ///
    /// Encoding refuses a blank node outside that scope or with an invalid
    /// line label. Use [`Self::new`] to encode identities from multiple
    /// scopes.
    #[must_use]
    pub fn preserving_blank_node_labels(
        version: RdfVersion,
        limit: NonZeroUsize,
        depth: usize,
        scope: Iri<String>,
    ) -> Self {
        Self {
            blank_node_scope: Some(scope),
            ..Self::new(version, limit, depth)
        }
    }

    /// Append a triple to `lines` as one N-Triples line.
    ///
    /// # Errors
    /// Refuses a triple that the configuration cannot express, and then
    /// leaves `lines` as it was.
    #[inline]
    pub fn encode_ntriple<'a>(
        &self,
        triple: impl Into<TripleView<'a>>,
        lines: &mut Vec<u8>,
    ) -> Result<(), WriteError> {
        self.ntriple(&triple.into(), &mut AppendedRecord::new(lines))
    }

    /// Append a quad to `lines` as one N-Quads line.
    ///
    /// # Errors
    /// Refuses a quad that the configuration cannot express, and then
    /// leaves `lines` as it was.
    #[inline]
    pub fn encode_nquad<'a>(
        &self,
        quad: impl Into<QuadView<'a>>,
        lines: &mut Vec<u8>,
    ) -> Result<(), WriteError> {
        self.nquad(&quad.into(), &mut AppendedRecord::new(lines))
    }

    /// Append one term to `text` as N-Triples writes it, without a line
    /// ending. [`LineSyntax::parse_term`](crate::LineSyntax::parse_term)
    /// reads it back.
    ///
    /// The byte limit applies to the term.
    ///
    /// # Errors
    /// Refuses a term that the configuration cannot express, and then leaves
    /// `text` as it was.
    pub fn encode_term<'a>(
        &self,
        term: impl Into<ObjectView<'a>>,
        text: &mut Vec<u8>,
    ) -> Result<(), WriteError> {
        let mut output = AppendedRecord::new(text);
        let result = self
            .record(self.version == RdfVersion::V12, &mut output)
            .atom(&term.into());
        match result {
            Ok(()) => output.finish(),
            Err(_) => output.discard(),
        }
        result
    }

    #[inline(always)]
    pub(crate) fn ntriple(
        &self,
        triple: &TripleView<'_>,
        output: &mut impl RecordOutput,
    ) -> Result<(), WriteError> {
        let escape_tabs = self.version == RdfVersion::V12;
        self.encode(triple, &GraphView::Default, escape_tabs, output)
    }

    #[inline(always)]
    pub(crate) fn nquad(
        &self,
        quad: &QuadView<'_>,
        output: &mut impl RecordOutput,
    ) -> Result<(), WriteError> {
        self.encode(&quad.triple, &quad.graph, true, output)
    }

    pub(crate) fn announcement(
        &self,
        announcement: VersionAnnouncement,
        output: &mut impl RecordOutput,
    ) -> Result<(), WriteError> {
        if self.version != RdfVersion::V12 {
            return Err(WriteError::Version);
        }
        let bytes = match announcement {
            VersionAnnouncement::V11 => b"VERSION \"1.1\"\n".as_slice(),
            VersionAnnouncement::V12Basic => b"VERSION \"1.2-basic\"\n".as_slice(),
            VersionAnnouncement::V12 => b"VERSION \"1.2\"\n".as_slice(),
        };
        output.extend(bytes, self.limit)
    }

    pub(crate) const fn version(&self) -> RdfVersion {
        self.version
    }

    #[inline(always)]
    fn record<'a, O: RecordOutput>(
        &'a self,
        escape_tabs: bool,
        output: &'a mut O,
    ) -> RecordEncoder<'a, O> {
        RecordEncoder {
            output,
            escape_tabs,
            limit: self.limit,
            version: self.version,
            depth: self.depth,
            blank_node_scope: self.blank_node_scope.as_ref(),
        }
    }

    #[inline(always)]
    fn encode<O: RecordOutput>(
        &self,
        triple: &TripleView<'_>,
        graph: &GraphView<'_>,
        escape_tabs: bool,
        output: &mut O,
    ) -> Result<(), WriteError> {
        let mut encoder = self.record(escape_tabs, output);
        let result = encoder
            .triple(triple)
            .and_then(|()| encoder.finish_record(graph));
        match result {
            Ok(()) => encoder.output.finish(),
            Err(_) => encoder.output.discard(),
        }
        result
    }
}
