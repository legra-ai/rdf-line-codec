//! A pull reader that lends each statement from its read buffer.

use std::num::NonZeroUsize;

use memory_budget::reader::{LengthHint, MemoryBudget, MemoryBudgetError};
use rdf_structural_model::{
    DatatypeOrigin, DocumentPosition, Quad, Rdf11Quad, Rdf11Triple, Triple,
};
use tokio::io::AsyncRead;

use crate::beside::Beside;
use crate::{LentStatement, LineError, LineSyntax, ReaderBuffers, RecordError, RecordReader};

/// Reads N-Triples or N-Quads statements whose text is borrowed from the
/// read-ahead buffer: a term is never copied, and an escaped term is
/// decoded over its own bytes. Each statement lives until the next call.
///
/// Memory stays bounded by the read-ahead buffer and the record limit;
/// the source is read only when the buffered bytes hold no complete
/// record. An I/O, limit or syntax error stops the reader.
///
/// One byte order mark at the very start of the source is skipped, as
/// [`RecordReader`] does.
pub struct LineReader<R> {
    records: RecordReader<R>,
    syntax: LineSyntax,
    /// Set by an error in the document, which stops the reader.
    failed: bool,
    beside: Beside,
}

impl<R: AsyncRead + Unpin> LineReader<R> {
    /// The default memory budget, 1 KiB.
    pub const DEFAULT_MEMORY_BUDGET: MemoryBudget = RecordReader::<R>::DEFAULT_MEMORY_BUDGET;
    /// The smallest memory budget, 256 bytes.
    pub const MINIMUM_MEMORY_BUDGET: MemoryBudget = RecordReader::<R>::MINIMUM_MEMORY_BUDGET;

    pub fn new(source: R, limit: NonZeroUsize, syntax: LineSyntax) -> Self {
        Self::with_buffers(source, limit, syntax, ReaderBuffers::new())
    }

    /// Read `source` in the allocations of an earlier reader, as
    /// [`RecordReader::with_buffers`] does.
    pub fn with_buffers(
        source: R,
        limit: NonZeroUsize,
        syntax: LineSyntax,
        buffers: ReaderBuffers,
    ) -> Self {
        Self {
            records: RecordReader::with_buffers(source, limit, buffers),
            syntax,
            failed: false,
            beside: Beside::default(),
        }
    }

    /// Set the bytes the read-ahead buffer may take, as
    /// [`RecordReader::with_memory_budget`] does.
    ///
    /// # Errors
    ///
    /// A budget below [`Self::MINIMUM_MEMORY_BUDGET`].
    pub fn with_memory_budget(mut self, budget: MemoryBudget) -> Result<Self, MemoryBudgetError> {
        self.records = self.records.with_memory_budget(budget)?;
        Ok(self)
    }

    /// Size the first read for the source's expected length, as
    /// [`RecordReader::with_length_hint`] does.
    pub fn with_length_hint(mut self, length: LengthHint) -> Self {
        self.records = self.records.with_length_hint(length);
        self
    }

    /// Drop the source and everything read from it, and keep the
    /// allocations for another document.
    pub fn into_buffers(self) -> ReaderBuffers {
        self.records.into_buffers()
    }

    pub fn syntax(&self) -> &LineSyntax {
        &self.syntax
    }

    /// Borrow the underlying source. Its position can include read-ahead.
    pub fn source(&self) -> &R {
        self.records.source()
    }

    /// Where the record at which reading failed starts in the document: its
    /// byte offset and line, as [`RecordReader::record_position`] counts them.
    ///
    /// `None` until reading fails, and also when the source failed, since
    /// that says nothing about the document.
    pub fn error_position(&self) -> Option<DocumentPosition> {
        self.failed.then(|| self.records.record_position())
    }

    pub async fn next_ntriple(&mut self) -> Result<Option<Triple<&str>>, LineError> {
        if !self.advance().await? {
            return Ok(None);
        }
        let record = self.records.current_record_mut();
        self.syntax
            .ntriple_beside(record, &mut self.beside)
            .inspect_err(|_| self.failed = true)
    }

    pub async fn next_nquad(&mut self) -> Result<Option<Quad<&str>>, LineError> {
        if !self.advance().await? {
            return Ok(None);
        }
        let record = self.records.current_record_mut();
        self.syntax
            .nquad_beside(record, &mut self.beside)
            .inspect_err(|_| self.failed = true)
    }

    /// Requires an RDF 1.1 configuration.
    pub async fn next_rdf11_ntriple(&mut self) -> Result<Option<Rdf11Triple<&str>>, LineError> {
        self.syntax.require_rdf11()?;
        if !self.advance().await? {
            return Ok(None);
        }
        let record = self.records.current_record_mut();
        self.syntax
            .rdf11_ntriple_beside(record, &mut self.beside)
            .inspect_err(|_| self.failed = true)
    }

    /// Requires an RDF 1.1 configuration.
    pub async fn next_rdf11_nquad(&mut self) -> Result<Option<Rdf11Quad<&str>>, LineError> {
        self.syntax.require_rdf11()?;
        if !self.advance().await? {
            return Ok(None);
        }
        let record = self.records.current_record_mut();
        self.syntax
            .rdf11_nquad_beside(record, &mut self.beside)
            .inspect_err(|_| self.failed = true)
    }

    /// Whether the document wrote the datatype of the literal in the statement
    /// returned last, or the syntax implied it. `None` without a literal. See
    /// [`LentStatement::datatype_origin`], which answers while the statement
    /// is still borrowed.
    pub fn datatype_origin(&self) -> Option<DatatypeOrigin> {
        self.beside.datatype.filter(|_| !self.failed)
    }

    /// As [`Self::next_ntriple`], with the origin of the datatype.
    pub async fn lend_ntriple(&mut self) -> Result<Option<LentStatement<Triple<&str>>>, LineError> {
        if !self.advance().await? {
            return Ok(None);
        }
        let record = self.records.current_record_mut();
        let parsed = self.syntax.ntriple_beside(record, &mut self.beside);
        self.failed = parsed.is_err();
        Ok(parsed?.map(|statement| LentStatement::new(statement, self.beside.datatype)))
    }

    /// As [`Self::next_nquad`], with the origin of the datatype.
    pub async fn lend_nquad(&mut self) -> Result<Option<LentStatement<Quad<&str>>>, LineError> {
        if !self.advance().await? {
            return Ok(None);
        }
        let record = self.records.current_record_mut();
        let parsed = self.syntax.nquad_beside(record, &mut self.beside);
        self.failed = parsed.is_err();
        Ok(parsed?.map(|statement| LentStatement::new(statement, self.beside.datatype)))
    }

    /// As [`Self::next_rdf11_ntriple`], with the origin of the datatype. Requires an RDF 1.1
    /// configuration.
    pub async fn lend_rdf11_ntriple(
        &mut self,
    ) -> Result<Option<LentStatement<Rdf11Triple<&str>>>, LineError> {
        self.syntax.require_rdf11()?;
        if !self.advance().await? {
            return Ok(None);
        }
        let record = self.records.current_record_mut();
        let parsed = self.syntax.rdf11_ntriple_beside(record, &mut self.beside);
        self.failed = parsed.is_err();
        Ok(parsed?.map(|statement| LentStatement::new(statement, self.beside.datatype)))
    }

    /// As [`Self::next_rdf11_nquad`], with the origin of the datatype. Requires an RDF 1.1
    /// configuration.
    pub async fn lend_rdf11_nquad(
        &mut self,
    ) -> Result<Option<LentStatement<Rdf11Quad<&str>>>, LineError> {
        self.syntax.require_rdf11()?;
        if !self.advance().await? {
            return Ok(None);
        }
        let record = self.records.current_record_mut();
        let parsed = self.syntax.rdf11_nquad_beside(record, &mut self.beside);
        self.failed = parsed.is_err();
        Ok(parsed?.map(|statement| LentStatement::new(statement, self.beside.datatype)))
    }

    /// Move to the next record that may hold a statement. A record that
    /// holds none is checked through the owned parser and skipped.
    async fn advance(&mut self) -> Result<bool, LineError> {
        self.beside.datatype = None;
        if self.failed {
            return Err(LineError::Record(RecordError::Stopped));
        }
        loop {
            let next = self.records.next_record_mut().await.map_err(|error| {
                self.failed = matches!(error, RecordError::TooLong { .. });
                LineError::Record(error)
            });
            let Some(record) = next? else {
                return Ok(false);
            };
            if Self::may_hold_statement(record) {
                return Ok(true);
            }
            if let Err(error) = self.syntax.check_non_statement(record) {
                self.failed = true;
                return Err(error);
            }
        }
    }

    /// Whether a record is anything but blank, a comment or a version
    /// announcement, judged by its first non-blank byte.
    fn may_hold_statement(record: &[u8]) -> bool {
        match record.iter().find(|&&byte| !matches!(byte, b' ' | b'\t')) {
            None | Some(b'#') => false,
            Some(b'V') => !record.trim_ascii_start().starts_with(b"VERSION"),
            Some(_) => true,
        }
    }
}
