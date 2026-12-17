//! N-Triples and N-Quads streaming foundations.

use std::io;
use std::num::NonZeroUsize;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

/// Failure while reading a physical record.
#[derive(Debug)]
pub enum RecordError {
    Io(io::Error),
    TooLong { limit: usize },
    Stopped,
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "record input failed: {error}"),
            Self::TooLong { limit } => write!(f, "record exceeds its {limit}-byte limit"),
            Self::Stopped => f.write_str("record input stopped after an earlier error"),
        }
    }
}

impl std::error::Error for RecordError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

/// Pull-based framing shared by both line formats.
///
/// The limit counts bytes before CR, LF, or CRLF. Each call borrows the
/// completed record until the next call: a record that lies within the
/// read-ahead buffer is lent from it without a copy, and only a record
/// that spans buffer refills is assembled in a separate record buffer.
/// Dropping a pending call retains any bytes already consumed. An I/O or
/// limit error stops the reader.
pub struct RecordReader<R> {
    input: BufReader<R>,
    record: Vec<u8>,
    limit: usize,
    /// Buffered bytes of the record lent by the previous call, plus its
    /// terminator, still to be consumed.
    lent: usize,
    delivered: bool,
    after_cr: bool,
    stopped: bool,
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
            input: BufReader::with_capacity(Self::READ_AHEAD_BYTES, source),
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
        self.input.get_ref()
    }

    /// Read the next record. EOF can terminate a non-empty final record.
    pub async fn next_record(&mut self) -> Result<Option<&[u8]>, RecordError> {
        if self.stopped {
            return Err(RecordError::Stopped);
        }
        self.input.consume(core::mem::take(&mut self.lent));
        if self.delivered {
            self.record.clear();
            self.delivered = false;
        }
        loop {
            match self.scan().await? {
                Found::Buffered(length) => {
                    self.lent = length + 1;
                    return Ok(Some(&self.input.buffer()[..length]));
                }
                Found::Assembled => return Ok(self.delivered.then_some(self.record.as_slice())),
                Found::Pending => {}
            }
        }
    }

    /// Fill the buffer once and look for the end of the current record.
    async fn scan(&mut self) -> Result<Found, RecordError> {
        let bytes = match self.input.fill_buf().await {
            Ok(bytes) => bytes,
            Err(error) => {
                self.stopped = true;
                return Err(RecordError::Io(error));
            }
        };
        if self.after_cr {
            self.after_cr = false;
            if bytes.first() == Some(&b'\n') {
                self.input.consume(1);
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
            self.input.consume(count);
            return Ok(Found::Pending);
        };
        self.after_cr = bytes[end] == b'\r';
        if self.record.is_empty() {
            return Ok(Found::Buffered(count));
        }
        self.record.reserve_exact(count);
        self.record.extend_from_slice(&bytes[..count]);
        self.input.consume(count + 1);
        self.delivered = true;
        Ok(Found::Assembled)
    }
}

mod decode;
mod literal_parts;
mod syntax;
pub use syntax::{LineError, LineSyntax, RdfVersion, VersionAnnouncement};

mod encoder;
mod record_buffer;
mod writer;
pub use writer::{LineWriter, WriteError};
