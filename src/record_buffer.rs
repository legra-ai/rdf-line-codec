//! Staging storage for one encoded record.

use std::mem::MaybeUninit;

use crate::WriteError;

/// Where a record is encoded to: bytes are only ever appended.
pub(crate) trait RecordOutput {
    /// Claim the next `count` bytes for the caller to fill, refusing to grow
    /// the record past `limit` bytes. One bounds check covers every byte the
    /// caller then writes into the returned room.
    fn grab(&mut self, count: usize, limit: usize) -> Result<&mut [u8], WriteError>;

    /// Keep the finished record.
    fn finish(&mut self);

    /// Drop everything that was appended for this record.
    fn discard(&mut self);

    /// Append `bytes`.
    #[inline(always)]
    fn extend(&mut self, bytes: &[u8], limit: usize) -> Result<(), WriteError> {
        ShortCopy::copy(self.grab(bytes.len(), limit)?, bytes);
        Ok(())
    }

    /// Append `prefix`, `body` and `suffix` behind one bounds check: the
    /// constant delimiters become plain stores and the body one copy.
    #[inline(always)]
    fn framed(
        &mut self,
        prefix: &[u8],
        body: &[u8],
        suffix: &[u8],
        limit: usize,
    ) -> Result<(), WriteError> {
        let room = self.grab(prefix.len() + body.len() + suffix.len(), limit)?;
        ShortCopy::framed(room, prefix, body, suffix);
        Ok(())
    }
}

/// A byte of room to copy into, whether or not it holds a value yet.
trait ByteCell: Copy {
    /// Copy `from` into `into`, which has the same length.
    fn copy_all(into: &mut [Self], from: &[u8]);

    /// Copy a fixed number of bytes as one load and one store.
    fn put<const N: usize>(into: &mut [Self; N], from: &[u8; N]);
}

impl ByteCell for u8 {
    #[inline(always)]
    fn copy_all(into: &mut [Self], from: &[u8]) {
        into.copy_from_slice(from);
    }

    #[inline(always)]
    fn put<const N: usize>(into: &mut [Self; N], from: &[u8; N]) {
        *into = *from;
    }
}

impl ByteCell for MaybeUninit<u8> {
    #[inline(always)]
    fn copy_all(into: &mut [Self], from: &[u8]) {
        into.write_copy_of_slice(from);
    }

    #[inline(always)]
    fn put<const N: usize>(into: &mut [Self; N], from: &[u8; N]) {
        // SAFETY: `[MaybeUninit<u8>; N]` and `[u8; N]` have the same size and
        // alignment, the exclusive reference is valid for writing all `N`
        // bytes, and initialised bytes are valid for `MaybeUninit`.
        unsafe { into.as_mut_ptr().cast::<[u8; N]>().write(*from) };
    }
}

/// Copies of the few dozen bytes of an IRI or a cell value, inlined: a
/// `memcpy` call costs more than the copy itself at that size.
struct ShortCopy;

impl ShortCopy {
    /// Fill `room`, which has their joint length, with the three pieces.
    #[inline(always)]
    fn framed<C: ByteCell>(room: &mut [C], prefix: &[u8], body: &[u8], suffix: &[u8]) {
        let (head, rest) = room.split_at_mut(prefix.len());
        C::copy_all(head, prefix);
        let (middle, tail) = rest.split_at_mut(body.len());
        Self::copy(middle, body);
        C::copy_all(tail, suffix);
    }

    /// Copy `from` into `into`, which has the same length.
    #[inline(always)]
    fn copy<C: ByteCell>(into: &mut [C], from: &[u8]) {
        debug_assert_eq!(into.len(), from.len(), "every cell of the room is filled");
        match from.len() {
            8..=16 => Self::ends::<C, 8>(into, from),
            17..=32 => Self::ends::<C, 16>(into, from),
            33..=64 => Self::ends::<C, 32>(into, from),
            _ => C::copy_all(into, from),
        }
    }

    /// Copy the first and last `N` bytes, which together cover at most
    /// `2 * N` bytes and may overlap.
    #[inline(always)]
    fn ends<C: ByteCell, const N: usize>(into: &mut [C], from: &[u8]) {
        let (Some(first), Some(last)) = (from.first_chunk::<N>(), from.last_chunk::<N>()) else {
            unreachable!("the length selects the chunk size");
        };
        if let Some(room) = into.first_chunk_mut::<N>() {
            C::put(room, first);
        }
        if let Some(room) = into.last_chunk_mut::<N>() {
            C::put(room, last);
        }
    }
}

/// A record appended to the lines that a caller collects. Copied pieces go
/// straight into the spare capacity, which is never zeroed first.
pub(crate) struct AppendedRecord<'a> {
    lines: &'a mut Vec<u8>,
    start: usize,
}

impl<'a> AppendedRecord<'a> {
    #[inline]
    pub(crate) fn new(lines: &'a mut Vec<u8>) -> Self {
        let start = lines.len();
        Self { lines, start }
    }

    #[inline(always)]
    fn check(&self, count: usize, limit: usize) -> Result<(), WriteError> {
        if count > limit - (self.lines.len() - self.start) {
            return Err(WriteError::TooLong { limit });
        }
        Ok(())
    }
}

impl RecordOutput for AppendedRecord<'_> {
    #[inline(always)]
    fn grab(&mut self, count: usize, limit: usize) -> Result<&mut [u8], WriteError> {
        self.check(count, limit)?;
        let from = self.lines.len();
        self.lines.resize(from + count, 0);
        Ok(&mut self.lines[from..])
    }

    #[inline(always)]
    fn extend(&mut self, bytes: &[u8], limit: usize) -> Result<(), WriteError> {
        self.framed(b"", bytes, b"", limit)
    }

    #[inline(always)]
    fn framed(
        &mut self,
        prefix: &[u8],
        body: &[u8],
        suffix: &[u8],
        limit: usize,
    ) -> Result<(), WriteError> {
        let count = prefix.len() + body.len() + suffix.len();
        self.check(count, limit)?;
        self.lines.reserve(count);
        let room = &mut self.lines.spare_capacity_mut()[..count];
        ShortCopy::framed(room, prefix, body, suffix);
        let end = self.lines.len() + count;
        // SAFETY: the `count` bytes past the old length lie within the
        // capacity (they were sliced from it), and `ShortCopy::framed` has
        // just written each of them: it splits the room at the lengths of
        // the pieces, so each piece fills its part exactly.
        unsafe { self.lines.set_len(end) };
        Ok(())
    }

    #[inline]
    fn finish(&mut self) {}

    fn discard(&mut self) {
        self.lines.truncate(self.start);
    }
}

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

impl RecordOutput for RecordBuffer {
    #[inline]
    fn grab(&mut self, count: usize, limit: usize) -> Result<&mut [u8], WriteError> {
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

    fn finish(&mut self) {}

    fn discard(&mut self) {
        self.clear();
    }
}
