//! Pull-based record framing over a fixed read-ahead buffer.

use std::num::NonZeroUsize;

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::RecordError;

/// Pull-based framing shared by both line formats.
///
/// The limit counts bytes before CR, LF, or CRLF. Each call borrows the
/// completed record until the next call: a record that lies within the
/// read-ahead buffer is lent from it without a copy, and only a record
/// that spans buffer refills is assembled in a separate record buffer.
/// Dropping a pending call retains any bytes already consumed. An I/O or
/// limit error stops the reader.
pub struct RecordReader<R> {
    source: R,
    // bounded: exactly `READ_AHEAD_BYTES`, allocated once.
    buffer: Box<[u8]>,
    /// Start of the unconsumed bytes in `buffer`.
    position: usize,
    /// End of the bytes read into `buffer`.
    filled: usize,
    // bounded: never longer than `limit`.
    record: Vec<u8>,
    limit: usize,
    /// Buffered bytes of the record lent by the previous call, plus its
    /// terminator, still to be consumed.
    lent: usize,
    delivered: bool,
    after_cr: bool,
    pub(crate) stopped: bool,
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
    /// Bytes that may be buffered ahead of the current record.
    pub const READ_AHEAD_BYTES: usize = 1024;

    pub fn new(source: R, limit: NonZeroUsize) -> Self {
        Self {
            source,
            buffer: vec![0; Self::READ_AHEAD_BYTES].into_boxed_slice(),
            position: 0,
            filled: 0,
            record: Vec::new(),
            limit: limit.get(),
            lent: 0,
            delivered: false,
            after_cr: false,
            stopped: false,
        }
    }

    /// Borrow the underlying source. Its position can include read-ahead.
    pub fn source(&self) -> &R {
        &self.source
    }

    /// Read the next record. EOF can terminate a non-empty final record.
    pub async fn next_record(&mut self) -> Result<Option<&[u8]>, RecordError> {
        Ok(self.next_record_mut().await?.map(|record| &*record))
    }

    /// Read the next record, lending it mutably so that a parser can
    /// decode escapes in place. The bytes are discarded by the next call.
    pub(crate) async fn next_record_mut(&mut self) -> Result<Option<&mut [u8]>, RecordError> {
        if self.stopped {
            return Err(RecordError::Stopped);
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
            self.position = 0;
            self.filled = 0;
            match self.source.read(&mut self.buffer).await {
                Ok(count) => self.filled = count,
                Err(error) => {
                    self.stopped = true;
                    return Err(RecordError::Io(error));
                }
            }
        }
        Ok(())
    }

    /// Fill the buffer once and look for the end of the current record.
    async fn scan(&mut self) -> Result<Found, RecordError> {
        self.fill().await?;
        let bytes = &self.buffer[self.position..self.filled];
        if self.after_cr {
            self.after_cr = false;
            if bytes.first() == Some(&b'\n') {
                self.position += 1;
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
            self.record.reserve_exact(count);
            self.record.extend_from_slice(bytes);
            self.position += count;
            return Ok(Found::Pending);
        };
        self.after_cr = bytes[end] == b'\r';
        if self.record.is_empty() {
            return Ok(Found::Buffered(count));
        }
        self.record.reserve_exact(count);
        self.record.extend_from_slice(&bytes[..count]);
        self.position += count + 1;
        self.delivered = true;
        Ok(Found::Assembled)
    }
}
