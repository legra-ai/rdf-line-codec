//! Staging storage for one encoded record.

use crate::WriteError;

/// One encoded record: kept inline while it fits, so ordinary records
/// stage without touching the heap, and moved to a heap buffer bounded by
/// the record limit only when it grows past the inline capacity.
pub(crate) struct RecordBuffer {
    inline: [u8; Self::INLINE_BYTES],
    len: usize,
    // bounded: never longer than the writer's record limit.
    spill: Vec<u8>,
}

impl RecordBuffer {
    /// Bytes a record may take before it moves to the heap.
    const INLINE_BYTES: usize = 512;

    pub(crate) fn new() -> Self {
        Self {
            inline: [0; Self::INLINE_BYTES],
            len: 0,
            spill: Vec::new(),
        }
    }

    pub(crate) fn as_slice(&self) -> &[u8] {
        if self.is_spilled() {
            &self.spill
        } else {
            &self.inline[..self.len]
        }
    }

    fn is_spilled(&self) -> bool {
        self.spill.capacity() != 0
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Forget the record, releasing any heap buffer it needed.
    pub(crate) fn clear(&mut self) {
        self.len = 0;
        self.spill = Vec::new();
    }

    /// Append `bytes`, refusing to grow the record past `limit` bytes.
    #[inline]
    pub(crate) fn extend(&mut self, bytes: &[u8], limit: usize) -> Result<(), WriteError> {
        self.grab(bytes.len(), limit)?.copy_from_slice(bytes);
        Ok(())
    }

    /// Claim the next `count` bytes of the record for the caller to fill,
    /// refusing to grow the record past `limit` bytes. One bounds check
    /// covers every byte the caller then writes into the returned room.
    #[inline]
    pub(crate) fn grab(&mut self, count: usize, limit: usize) -> Result<&mut [u8], WriteError> {
        let start = self.len;
        let end = start + count;
        if end > limit {
            return Err(WriteError::TooLong { limit });
        }
        self.len = end;
        if end <= Self::INLINE_BYTES && !self.is_spilled() {
            return Ok(&mut self.inline[start..end]);
        }
        Ok(self.grab_spilled(start, end, limit))
    }

    #[cold]
    fn grab_spilled(&mut self, start: usize, end: usize, limit: usize) -> &mut [u8] {
        if !self.is_spilled() {
            self.spill
                .reserve_exact(end.max(2 * Self::INLINE_BYTES).min(limit));
            self.spill.extend_from_slice(&self.inline[..start]);
        }
        self.spill.resize(end, 0);
        &mut self.spill[start..end]
    }
}
