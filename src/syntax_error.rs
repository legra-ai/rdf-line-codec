//! What was wrong with a record.

/// Why a record, or a term on its own, is not valid in the selected syntax.
///
/// The reasons are found where parsing stopped, so they cost nothing for
/// valid input. [`LineReader::error_position`](crate::LineReader::error_position)
/// tells which record it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SyntaxError {
    /// The record is not UTF-8.
    Encoding,
    /// A line ending inside what was passed as one record.
    LineEnding,
    /// Neither an IRI nor a blank node where the subject belongs.
    Subject,
    /// No IRI where the predicate belongs.
    Predicate,
    /// No IRI, blank node, literal or triple term where the object, or a
    /// term on its own, belongs.
    Object,
    /// Neither a graph name nor the final `.` after the object of a quad.
    GraphOrTerminator,
    /// No IRI after `^^`.
    MissingDatatype,
    /// A triple term as a subject or with RDF 1.1. RDF 1.2 allows it as an
    /// object.
    TripleTerm,
    /// A triple term without its `)>>`.
    UnterminatedTripleTerm,
    /// An IRI without its `>`.
    UnterminatedIri,
    /// A relative IRI: these formats have no base to resolve it against.
    RelativeIri,
    /// Text between `<` and `>` that is not an IRI.
    InvalidIri,
    /// A blank node label that is not one.
    BlankNodeLabel,
    /// A string without its closing `"`.
    UnterminatedString,
    /// An unknown or incomplete escape, or one that is not a character.
    Escape,
    /// A language tag or base direction that is not one.
    LanguageTag,
    /// A base direction with RDF 1.1.
    BaseDirection,
    /// `rdf:langString` or `rdf:dirLangString` written as a datatype, which
    /// needs a language tag instead.
    LanguageDatatype,
    /// No `.` after the statement.
    MissingTerminator,
    /// More than a comment after the `.`, or anything after a term on its
    /// own.
    TrailingText,
    /// A `VERSION` line that RDF 1.1 does not have or that is not complete.
    VersionAnnouncement,
    /// A method for RDF 1.1 values on a syntax set to RDF 1.2.
    RequiresRdf11,
}

impl SyntaxError {
    const fn message(self) -> &'static str {
        match self {
            Self::Encoding => "the record is not UTF-8",
            Self::LineEnding => "the record contains a line ending",
            Self::Subject => "expected an IRI or a blank node as the subject",
            Self::Predicate => "expected an IRI as the predicate",
            Self::Object => "expected an IRI, a blank node, a literal or a triple term",
            Self::GraphOrTerminator => "expected a graph name or '.' after the object",
            Self::MissingDatatype => "expected a datatype IRI after '^^'",
            Self::TripleTerm => "a triple term is allowed only as an object, in RDF 1.2",
            Self::UnterminatedTripleTerm => "expected ')>>' to end the triple term",
            Self::UnterminatedIri => "the IRI has no closing '>'",
            Self::RelativeIri => "the IRI is relative",
            Self::InvalidIri => "the IRI is not valid",
            Self::BlankNodeLabel => "the blank node label is not valid",
            Self::UnterminatedString => "the string has no closing '\"'",
            Self::Escape => "the escape sequence is not valid",
            Self::LanguageTag => "the language tag or base direction is not valid",
            Self::BaseDirection => "a base direction needs RDF 1.2",
            Self::LanguageDatatype => "the datatype needs a language tag",
            Self::MissingTerminator => "expected '.' after the statement",
            Self::TrailingText => "unexpected text after the end",
            Self::VersionAnnouncement => "the VERSION line is not valid here",
            Self::RequiresRdf11 => "RDF 1.1 values need a syntax set to RDF 1.1",
        }
    }
}

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for SyntaxError {}
