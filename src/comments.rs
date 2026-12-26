//! Comments, for a reader that keeps them.

use std::num::NonZeroUsize;

use rdf_structural_model::DocumentPosition;

use crate::LineError;

/// A comment in a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineComment {
    text: String,
    position: DocumentPosition,
    is_beside: bool,
    is_detached: bool,
}

impl LineComment {
    /// The comment in the last `length` bytes of the record at `start`.
    pub(crate) fn new(
        record: &[u8],
        length: usize,
        start: DocumentPosition,
        is_beside: bool,
    ) -> Self {
        let at = record.len() - length;
        let text = str::from_utf8(&record[at + 1..]).expect("the record was checked");
        Self {
            text: text.to_owned(),
            position: DocumentPosition::new(start.byte_offset() + at as u64, start.line()),
            is_beside,
            is_detached: false,
        }
    }

    /// Everything between the `#` and the end of the line, white space
    /// included.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub fn into_text(self) -> String {
        self.text
    }

    /// The place of the `#`.
    #[must_use]
    pub const fn position(&self) -> DocumentPosition {
        self.position
    }

    /// Whether the comment is on the line of the statement that was read
    /// last. The others have a line of their own, or follow a version
    /// announcement, and come before the next statement.
    #[must_use]
    pub const fn is_beside(&self) -> bool {
        self.is_beside
    }

    /// Whether an empty line follows. This is known, and can be `true`, only
    /// for a comment with a line of its own.
    #[must_use]
    pub const fn is_detached(&self) -> bool {
        self.is_detached
    }
}

/// The comments that were read and not taken yet.
pub(crate) struct Comments {
    // bounded: by `limit` bytes.
    read: Vec<LineComment>,
    bytes: usize,
    limit: usize,
}

impl Comments {
    pub(crate) fn new(limit: NonZeroUsize) -> Self {
        Self {
            read: Vec::new(),
            bytes: 0,
            limit: limit.get(),
        }
    }

    /// Keep a comment; see [`LineComment::new`].
    pub(crate) fn add(
        &mut self,
        record: &[u8],
        length: usize,
        start: DocumentPosition,
        is_beside: bool,
    ) -> Result<(), LineError> {
        let limit = self.limit;
        let bytes = length + size_of::<LineComment>();
        if bytes > limit - self.bytes {
            return Err(LineError::CommentLimit { limit });
        }
        self.bytes += bytes;
        self.read
            .push(LineComment::new(record, length, start, is_beside));
        Ok(())
    }

    /// An empty line follows what was read last.
    pub(crate) fn detach(&mut self) {
        if let Some(last) = self.read.last_mut().filter(|last| !last.is_beside) {
            last.is_detached = true;
        }
    }

    pub(crate) fn take(&mut self) -> Vec<LineComment> {
        self.bytes = 0;
        std::mem::take(&mut self.read)
    }
}
