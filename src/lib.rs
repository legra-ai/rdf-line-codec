//! N-Triples and N-Quads streaming foundations.

use std::io;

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

mod beside;
mod buffers;
mod comments;
mod cursor;
#[cfg(feature = "format")]
mod format;
mod grammar;
mod iri_anchor;
mod lent;
mod line_reader;
mod literal_parts;
mod nesting;
mod owned;
mod read_ahead;
mod record_reader;
mod syntax;
mod syntax_error;
mod term;
mod unescape;
pub use buffers::ReaderBuffers;
pub use comments::LineComment;
#[cfg(feature = "format")]
pub use format::{NTriples, NTriplesFormat};
pub use lent::LentStatement;
pub use line_reader::LineReader;
pub use memory_budget::reader::{LengthHint, MemoryBudget, MemoryBudgetError};
pub use rdf_structural_model::{DatatypeOrigin, DocumentPosition};
pub use record_reader::RecordReader;
pub use syntax::{LineError, LineSyntax, RdfVersion, VersionAnnouncement};
pub use syntax_error::SyntaxError;

mod encoder;
mod record_buffer;
mod record_encoder;
mod view;
mod writer;
pub use encoder::LineEncoder;
pub use view::{
    BlankNodeView, GraphView, IriView, LanguageView, LiteralView, NestedView, ObjectView, QuadView,
    SubjectView, TripleView,
};
pub use writer::{LineWriter, WriteError};
