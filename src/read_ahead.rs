//! The read-ahead buffer, sized from the caller's memory budget.

use std::io;

use memory_budget::reader::{LengthHint, MemoryBudget, MemoryBudgetError};
use tokio::io::{AsyncRead, AsyncReadExt};

/// The buffer the source is read into, and its size at the next refill.
///
/// It is resized only when it is refilled, when no unread byte is left in
/// it. It starts at 1 KiB, or at the hinted length, and doubles up to the
/// budget while reads fill it.
pub(crate) struct ReadAhead {
    // bounded: `max` bytes, the memory budget.
    bytes: Vec<u8>,
    /// The size at the next refill.
    next: usize,
    /// The size up to which reads that fill the buffer double it.
    max: usize,
    hint: Option<LengthHint>,
}

impl ReadAhead {
    /// The size for a source of unknown length.
    pub(crate) const DEFAULT: MemoryBudget = MemoryBudget::new(1024);
    pub(crate) const MINIMUM: MemoryBudget = MemoryBudget::new(256);

    /// A read-ahead with the default budget in the allocation of `bytes`.
    pub(crate) fn new(bytes: Vec<u8>) -> Self {
        let mut read_ahead = Self {
            bytes,
            next: 0,
            max: Self::DEFAULT.bytes(),
            hint: None,
        };
        read_ahead.plan();
        read_ahead
    }

    pub(crate) fn set_budget(&mut self, budget: MemoryBudget) -> Result<(), MemoryBudgetError> {
        self.max = budget.at_least(Self::MINIMUM)?.bytes();
        self.plan();
        Ok(())
    }

    pub(crate) fn set_hint(&mut self, hint: LengthHint) {
        self.hint = Some(hint);
        self.plan();
    }

    /// Size the next refill. A larger buffer left by an earlier document is
    /// used in full, within the budget.
    fn plan(&mut self) {
        let first = self.hint.map_or(Self::DEFAULT.bytes(), |hint| {
            hint.input_buffer(self.max).max(Self::MINIMUM.bytes())
        });
        self.next = first.max(self.bytes.len()).min(self.max);
    }

    /// Replace the buffer's contents after the first `held` bytes with one
    /// read from `source`. Only the start of a document is held, in a buffer
    /// that has its planned size already.
    pub(crate) async fn refill<R: AsyncRead + Unpin>(
        &mut self,
        source: &mut R,
        held: usize,
    ) -> io::Result<usize> {
        if held == 0 {
            self.resize();
        }
        let count = source.read(&mut self.bytes[held..]).await?;
        if count == self.next {
            // The source may have had more to give.
            self.next = (2 * count).min(self.max);
        }
        Ok(count)
    }

    /// Bring the buffer to its planned size; its contents are not kept.
    fn resize(&mut self) {
        if self.bytes.len() < self.next {
            self.bytes.clear();
            self.bytes.reserve_exact(self.next);
            self.bytes.resize(self.next, 0);
        } else if self.bytes.len() > self.next {
            self.bytes.truncate(self.next);
            self.bytes.shrink_to_fit();
        }
    }

    /// The most bytes the buffer may hold.
    pub(crate) fn max(&self) -> usize {
        self.max
    }

    /// The allocation, for another document.
    pub(crate) fn into_bytes(mut self) -> Vec<u8> {
        self.next = self.bytes.len().min(self.max);
        self.resize();
        self.bytes
    }
}

impl std::ops::Deref for ReadAhead {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl std::ops::DerefMut for ReadAhead {
    #[inline]
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}
