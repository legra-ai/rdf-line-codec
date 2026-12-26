//! Pull-based record framing over a read-ahead buffer.

use std::num::{NonZeroU64, NonZeroUsize};

use memory_budget::reader::{LengthHint, MemoryBudget, MemoryBudgetError};
use rdf_structural_model::{DatatypeOrigin, DocumentPosition};
use rdf_winnow::ByteOrderMark;
use tokio::io::AsyncRead;

use crate::read_ahead::ReadAhead;
use crate::{ReaderBuffers, RecordError};

/// Pull-based framing shared by both line formats.
///
/// The limit counts bytes before CR, LF, or CRLF. Each call borrows the
/// completed record until the next call: a record that lies within the
/// read-ahead buffer is lent from it without a copy, and only a record
/// that spans buffer refills is assembled in a separate record buffer.
/// Dropping a pending call retains any bytes already consumed. An I/O or
/// limit error stops the reader.
///
/// One byte order mark at the very start of the source is skipped. It is no
/// part of the first record, but it counts in positions, which are those in
/// the source.
pub struct RecordReader<R> {
    source: R,
    // bounded: the memory budget.
    buffer: ReadAhead,
    /// Bytes of the document before `buffer`.
    before: u64,
    /// Line feeds of the document before the current record. They are
    /// counted as terminators: the parser may write a decoded one into a
    /// record.
    line_feeds: u64,
    /// Start of the unconsumed bytes in `buffer`.
    position: usize,
    /// End of the bytes read into `buffer`.
    filled: usize,
    /// How many bytes `buffer` holds of a start that may be a byte order
    /// mark; `None` once the document has begun.
    opening: Option<usize>,
    // bounded: never longer than `limit`.
    record: Vec<u8>,
    /// Where the document holds the start of `record`.
    record_start: u64,
    limit: usize,
    /// Buffered bytes of the record lent by the previous call, plus its
    /// terminator, still to be consumed.
    lent: usize,
    delivered: bool,
    after_cr: bool,
    pub(crate) stopped: bool,
    /// How the literal of the statement parsed last from a record got its
    /// datatype.
    pub(crate) datatype: Option<DatatypeOrigin>,
}

/// Where the record found by one buffer scan lives.
enum Found {
    /// Entirely in the read-ahead buffer: its length.
    Buffered(usize),
    /// Completed in the record buffer.
    Assembled,
    /// No terminator in the buffer yet.
    Pending,
}

impl<R: AsyncRead + Unpin> RecordReader<R> {
    /// Bytes that may be buffered ahead of the current record by default.
    pub const READ_AHEAD_BYTES: usize = Self::DEFAULT_MEMORY_BUDGET.bytes();
    /// The default memory budget, 1 KiB.
    pub const DEFAULT_MEMORY_BUDGET: MemoryBudget = ReadAhead::DEFAULT;
    /// The smallest memory budget, 256 bytes.
    pub const MINIMUM_MEMORY_BUDGET: MemoryBudget = ReadAhead::MINIMUM;

    pub fn new(source: R, limit: NonZeroUsize) -> Self {
        Self::with_buffers(source, limit, ReaderBuffers::new())
    }

    /// Read `source` in the allocations of an earlier reader, exactly as a
    /// new reader would. Set the memory budget again: it is not part of
    /// the buffers.
    pub fn with_buffers(source: R, limit: NonZeroUsize, buffers: ReaderBuffers) -> Self {
        Self {
            source,
            buffer: ReadAhead::new(buffers.read_ahead),
            before: 0,
            line_feeds: 0,
            position: 0,
            filled: 0,
            opening: Some(0),
            record: buffers.record,
            record_start: 0,
            limit: limit.get(),
            lent: 0,
            delivered: false,
            after_cr: false,
            stopped: false,
            datatype: None,
        }
    }

    /// Set the bytes the read-ahead buffer may take. The budget changes
    /// speed and memory, never which records are read or when a record is
    /// returned. A buffer larger than 1 KiB starts at 1 KiB and doubles
    /// while reads fill it.
    ///
    /// It is *not* a cap on the reader's heap: a record that spans two
    /// reads is assembled in a buffer of its own, within the record limit.
    ///
    /// # Errors
    ///
    /// A budget below [`Self::MINIMUM_MEMORY_BUDGET`].
    pub fn with_memory_budget(mut self, budget: MemoryBudget) -> Result<Self, MemoryBudgetError> {
        self.buffer.set_budget(budget)?;
        Ok(self)
    }

    /// Tell the reader how many bytes the source is expected to deliver,
    /// such as a file's length, to size the first read within the budget.
    /// A wrong hint changes no record.
    pub fn with_length_hint(mut self, length: LengthHint) -> Self {
        self.buffer.set_hint(length);
        self
    }

    /// Drop the source and everything read from it, and keep the
    /// allocations for another document.
    pub fn into_buffers(self) -> ReaderBuffers {
        let mut record = self.record;
        record.clear();
        if record.capacity() > self.buffer.max() {
            record = Vec::new();
        }
        ReaderBuffers {
            read_ahead: self.buffer.into_bytes(),
            record,
        }
    }

    /// Borrow the underlying source. Its position can include read-ahead.
    pub fn source(&self) -> &R {
        &self.source
    }

    /// Where the record returned by the last call starts in the document, or
    /// the one that exceeded the limit: its byte offset and line.
    ///
    /// A line ends with LF or CRLF here. A lone CR ends a record but no line.
    pub fn record_position(&self) -> DocumentPosition {
        let offset = if self.record.is_empty() {
            self.before + self.position as u64
        } else {
            self.record_start
        };
        DocumentPosition::new(offset, NonZeroU64::MIN.saturating_add(self.line_feeds))
    }

    /// Read the next record. EOF can terminate a non-empty final record.
    pub async fn next_record(&mut self) -> Result<Option<&[u8]>, RecordError> {
        Ok(self.next_record_mut().await?.map(|record| &*record))
    }

    /// Whether the document wrote the datatype of the literal in the statement
    /// that [`LineSyntax`](crate::LineSyntax) returned last from this reader,
    /// or the syntax implied it. `None` without a literal. See
    /// [`LentStatement::datatype_origin`](crate::LentStatement::datatype_origin).
    pub const fn datatype_origin(&self) -> Option<DatatypeOrigin> {
        self.datatype
    }

    /// Read the next record, lending it mutably so that a parser can
    /// decode escapes in place. The bytes are discarded by the next call.
    pub(crate) async fn next_record_mut(&mut self) -> Result<Option<&mut [u8]>, RecordError> {
        if self.stopped {
            return Err(RecordError::Stopped);
        }
        if !self.after_cr && (self.lent > 0 || self.delivered) {
            self.line_feeds += 1;
        }
        self.position += core::mem::take(&mut self.lent);
        if self.delivered {
            self.record.clear();
            self.delivered = false;
        }
        loop {
            match self.scan().await? {
                Found::Buffered(length) => {
                    let start = self.position;
                    self.lent = length + 1;
                    return Ok(Some(&mut self.buffer[start..start + length]));
                }
                Found::Assembled => {
                    return Ok(self.delivered.then_some(self.record.as_mut_slice()));
                }
                Found::Pending => {}
            }
        }
    }

    /// Lend the record returned by the last call of `next_record_mut`
    /// again, as it was left by its previous borrower.
    pub(crate) fn current_record_mut(&mut self) -> &mut [u8] {
        if self.lent == 0 {
            &mut self.record
        } else {
            &mut self.buffer[self.position..self.position + self.lent - 1]
        }
    }

    /// Refill the buffer when it is empty.
    async fn fill(&mut self) -> Result<(), RecordError> {
        if self.position == self.filled {
            self.before += self.filled as u64;
            self.position = 0;
            self.filled = 0;
            loop {
                let held = self.opening.unwrap_or(0);
                match self.buffer.refill(&mut self.source, held).await {
                    Ok(count) if self.begins(held + count, count == 0) => break,
                    Ok(_) => {}
                    Err(error) => {
                        self.stopped = true;
                        return Err(RecordError::Io(error));
                    }
                }
            }
        }
        Ok(())
    }

    /// Take the `filled` bytes of the buffer, after a byte order mark if they
    /// start the document with one. `false` when the document has more bytes
    /// and they are needed first: these may be a part of a mark, or are all
    /// of one.
    #[inline]
    fn begins(&mut self, filled: usize, complete: bool) -> bool {
        if self.opening.is_some() {
            let skip = ByteOrderMark::skip(&self.buffer[..filled], complete);
            let skip = skip.unwrap_or(filled);
            if skip == filled && !complete {
                self.opening = Some(filled);
                return false;
            }
            self.opening = None;
            self.position = skip;
        }
        self.filled = filled;
        true
    }

    /// Fill the buffer once and look for the end of the current record.
    async fn scan(&mut self) -> Result<Found, RecordError> {
        self.fill().await?;
        let bytes = &self.buffer[self.position..self.filled];
        if self.after_cr {
            self.after_cr = false;
            if bytes.first() == Some(&b'\n') {
                self.position += 1;
                self.line_feeds += 1;
                return Ok(Found::Pending);
            }
        }
        if bytes.is_empty() {
            self.delivered = !self.record.is_empty();
            return Ok(Found::Assembled);
        }
        let end = memchr::memchr2(b'\r', b'\n', bytes);
        let count = end.unwrap_or(bytes.len());
        if count > self.limit - self.record.len() {
            self.stopped = true;
            return Err(RecordError::TooLong { limit: self.limit });
        }
        let Some(end) = end else {
            if self.record.is_empty() {
                self.record_start = self.before + self.position as u64;
            }
            self.assemble(count);
            return Ok(Found::Pending);
        };
        self.after_cr = bytes[end] == b'\r';
        if self.record.is_empty() {
            return Ok(Found::Buffered(count));
        }
        self.assemble(count);
        self.position += 1;
        self.delivered = true;
        Ok(Found::Assembled)
    }

    /// Move the next `count` bytes of the buffer to the record, which has
    /// room for them within the limit.
    ///
    /// The record buffer grows by a quarter or more, so that a record that
    /// spans many refills is not copied for each of them. It never takes
    /// more than the limit.
    fn assemble(&mut self, count: usize) {
        let length = self.record.len();
        let needed = length + count;
        if needed > self.record.capacity() {
            let room = (length + length / 4).max(needed).min(self.limit);
            self.record.reserve_exact(room - length);
        }
        let bytes = &self.buffer[self.position..self.position + count];
        self.record.extend_from_slice(bytes);
        self.position += count;
    }
}

#[cfg(test)]
mod tests {
    use super::{Found, NonZeroUsize, RecordReader};

    /// Reads one record of `length` bytes that has the limit `limit`:
    /// how many bytes moved to a larger buffer, and the largest buffer.
    async fn assembled(length: usize, limit: usize) -> (usize, usize) {
        let text = "x".repeat(length);
        let mut reader = RecordReader::new(text.as_bytes(), NonZeroUsize::new(limit).unwrap());
        let mut moved = 0;
        loop {
            let (held, room) = (reader.record.len(), reader.record.capacity());
            let found = reader.scan().await.unwrap();
            if reader.record.capacity() != room {
                moved += held;
            }
            if matches!(found, Found::Assembled) {
                assert_eq!(reader.record, text.as_bytes());
                return (moved, reader.record.capacity());
            }
        }
    }

    #[tokio::test]
    async fn a_long_record_is_copied_in_proportion_to_its_length() {
        for length in [10_000, 1 << 20, 8 << 20] {
            let (moved, room) = assembled(length, usize::MAX).await;
            assert!(moved <= 5 * length, "{moved} of {length} bytes");
            assert!(room <= length + length / 4 + 1024, "{room} for {length}");
        }
    }

    #[tokio::test]
    async fn the_record_buffer_takes_no_more_than_the_limit() {
        for length in [1025, 5_000, 100_000] {
            assert_eq!(assembled(length, length).await.1, length);
        }
    }
}
