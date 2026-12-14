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
/// completed record until the next call. Dropping a pending call retains any
/// bytes already consumed. An I/O or limit error stops the reader.
pub struct RecordReader<R> {
    input: BufReader<R>,
    record: Vec<u8>,
    limit: usize,
    delivered: bool,
    after_cr: bool,
    stopped: bool,
}

impl<R: AsyncRead + Unpin> RecordReader<R> {
    /// Bytes that may be buffered ahead of the current record.
    pub const READ_AHEAD_BYTES: usize = 8192;

    pub fn new(source: R, limit: NonZeroUsize) -> Self {
        Self {
            input: BufReader::with_capacity(Self::READ_AHEAD_BYTES, source),
            record: Vec::new(),
            limit: limit.get(),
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
        if self.delivered {
            self.record.clear();
            self.delivered = false;
        }

        loop {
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
                    continue;
                }
            }
            if bytes.is_empty() {
                self.delivered = !self.record.is_empty();
                return Ok(self.delivered.then_some(self.record.as_slice()));
            }

            let end = bytes.iter().position(|byte| matches!(byte, b'\r' | b'\n'));
            let count = end.unwrap_or(bytes.len());
            if count > self.limit - self.record.len() {
                self.stopped = true;
                return Err(RecordError::TooLong { limit: self.limit });
            }
            self.record.reserve_exact(count);
            self.record.extend_from_slice(&bytes[..count]);
            if let Some(end) = end {
                self.after_cr = bytes[end] == b'\r';
                self.input.consume(count + 1);
                self.delivered = true;
                return Ok(Some(&self.record));
            }
            self.input.consume(count);
        }
    }
}

mod syntax;
pub use syntax::{LineError, LineSyntax, RdfVersion, VersionAnnouncement};

mod writer;
pub use writer::{LineWriter, WriteError};
