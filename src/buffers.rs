//! The allocations one reader hands to the next.

/// The buffers of a finished, failed or abandoned reader, for reading
/// another document with [`RecordReader::with_buffers`] or
/// [`LineReader::with_buffers`].
///
/// They hold no source and nothing of the previous document counts for the
/// next one. They retain at most twice the memory budget of the reader they
/// came from: its read-ahead buffer, and its record buffer unless a long
/// record made that larger than the budget.
///
/// [`RecordReader::with_buffers`]: crate::RecordReader::with_buffers
/// [`LineReader::with_buffers`]: crate::LineReader::with_buffers
#[derive(Default)]
pub struct ReaderBuffers {
    // bounded: the memory budget of the reader it came from.
    pub(crate) read_ahead: Vec<u8>,
    // bounded: the memory budget of the reader it came from; always empty.
    pub(crate) record: Vec<u8>,
}

impl ReaderBuffers {
    /// Buffers that no reader has used yet.
    pub fn new() -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for ReaderBuffers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReaderBuffers").finish_non_exhaustive()
    }
}
