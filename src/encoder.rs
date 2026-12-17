//! Record encoding: term syntax for both line formats.

use iri_rfc3987::Iri;
use rdf_structural_model::{
    BlankNodeId, GraphName, LiteralFacets, LiteralMetadata, Rdf11Term, Rdf11Triple, Subject, Term,
    Triple,
};
use rdf_winnow::pn::{is_pn_chars, is_pn_chars_u};

use crate::record_buffer::RecordBuffer;
use crate::{RdfVersion, WriteError};

/// Encodes one record into a [`RecordBuffer`].
pub(crate) struct Encoder<'a> {
    pub(crate) output: &'a mut RecordBuffer,
    pub(crate) escape_tabs: bool,
    pub(crate) blank_node_scope: Option<&'a Iri<String>>,
    pub(crate) limit: usize,
    pub(crate) version: RdfVersion,
    pub(crate) depth: usize,
}

impl Encoder<'_> {
    /// Bytes staged at once when a value is transformed on the way out.
    const CHUNK_BYTES: usize = 64;

    fn append(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        self.output.extend(bytes, self.limit)
    }

    fn text(&mut self, value: &str) -> Result<(), WriteError> {
        self.append(value.as_bytes())
    }

    fn iri(&mut self, value: &str) -> Result<(), WriteError> {
        self.append(b"<")?;
        self.text(value)?;
        self.append(b">")
    }

    // Use an injective document label for the (scope, label) pair. This
    // preserves identity across positions without a document-sized map.
    fn blank(&mut self, blank: &BlankNodeId) -> Result<(), WriteError> {
        if let Some(scope) = self.blank_node_scope {
            if blank.scope() != scope {
                return Err(WriteError::BlankNodeScope);
            }
            let label = blank.label();
            let mut chars = label.chars();
            if !chars
                .next()
                .is_some_and(|ch| is_pn_chars_u(ch) || ch.is_ascii_digit())
                || label.ends_with('.')
                || !chars.all(|ch| ch == '.' || is_pn_chars(ch))
            {
                return Err(WriteError::BlankNodeLabel);
            }
            self.append(b"_:")?;
            return self.text(label);
        }
        self.append(b"_:b")?;
        self.hex(blank.scope().as_str().as_bytes())?;
        self.append(b"_")?;
        self.hex(blank.label().as_bytes())
    }

    fn hex(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut chunk = [0_u8; Self::CHUNK_BYTES];
        for part in bytes.chunks(Self::CHUNK_BYTES / 2) {
            for (pair, &byte) in chunk.as_chunks_mut::<2>().0.iter_mut().zip(part) {
                pair[0] = HEX[usize::from(byte >> 4)];
                pair[1] = HEX[usize::from(byte & 15)];
            }
            self.append(&chunk[..2 * part.len()])?;
        }
        Ok(())
    }

    pub(crate) fn finish_record(&mut self, graph: &GraphName) -> Result<(), WriteError> {
        match graph {
            GraphName::Default => {}
            GraphName::Iri(iri) => {
                self.append(b" ")?;
                self.iri(iri.as_str())?;
            }
            GraphName::BlankNode(blank) => {
                self.append(b" ")?;
                self.blank(blank)?;
            }
            GraphName::Extension(never) => match *never {},
        }
        self.append(b" .\n")
    }

    pub(crate) fn triple(
        &mut self,
        mut triple: &Triple,
        mut remaining: usize,
    ) -> Result<(), WriteError> {
        let mut opened = 0_usize;
        loop {
            self.head(triple.subject(), triple.predicate())?;
            match triple.object() {
                Term::Iri(iri) => self.iri(iri.as_str())?,
                Term::BlankNode(blank) => self.blank(blank)?,
                Term::Literal(literal) => self.literal(literal.lexical(), literal.metadata())?,
                Term::Triple(inner) => {
                    if self.version == RdfVersion::V11 {
                        return Err(WriteError::Version);
                    }
                    remaining = remaining
                        .checked_sub(1)
                        .ok_or(WriteError::NestingLimit { limit: self.depth })?;
                    self.append(b"<<( ")?;
                    opened += 1;
                    triple = inner;
                    continue;
                }
                Term::Extension(never) => match *never {},
            }
            for _ in 0..opened {
                self.append(b" )>>")?;
            }
            return Ok(());
        }
    }

    pub(crate) fn rdf11_triple(&mut self, triple: &Rdf11Triple) -> Result<(), WriteError> {
        if self.version != RdfVersion::V11 {
            return Err(WriteError::Version);
        }
        self.head(triple.subject(), triple.predicate())?;
        match triple.object() {
            Rdf11Term::Iri(iri) => self.iri(iri.as_str()),
            Rdf11Term::BlankNode(blank) => self.blank(blank),
            Rdf11Term::Literal(literal) => self.literal(literal.lexical(), literal.metadata()),
        }
    }

    fn head(&mut self, subject: &Subject, predicate: &Iri<String>) -> Result<(), WriteError> {
        match subject {
            Subject::Iri(iri) => self.iri(iri.as_str())?,
            Subject::BlankNode(blank) => self.blank(blank)?,
            Subject::Extension(never) => match *never {},
        }
        self.append(b" ")?;
        self.iri(predicate.as_str())?;
        self.append(b" ")
    }

    // The caller supplies a BMP character covered by the RDF 1.2 literal rules.
    fn uchar(&mut self, ch: char) -> Result<(), WriteError> {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let code = ch as usize;
        self.append(&[
            b'\\',
            b'u',
            HEX[(code >> 12) & 15],
            HEX[(code >> 8) & 15],
            HEX[(code >> 4) & 15],
            HEX[code & 15],
        ])
    }

    fn language(&mut self, language: &str) -> Result<(), WriteError> {
        if self.version == RdfVersion::V11 || !language.bytes().any(|b| b.is_ascii_uppercase()) {
            return self.text(language);
        }
        let mut chunk = [0_u8; Self::CHUNK_BYTES];
        for part in language.as_bytes().chunks(Self::CHUNK_BYTES) {
            for (out, &byte) in chunk.iter_mut().zip(part) {
                *out = byte.to_ascii_lowercase();
            }
            self.append(&chunk[..part.len()])?;
        }
        Ok(())
    }

    /// Write a literal's lexical form: unescaped runs in one copy each,
    /// and each byte that may start an escape checked on its own.
    fn lexical(&mut self, lexical: &str) -> Result<(), WriteError> {
        let mut rest = lexical;
        while let Some(at) = rest.bytes().position(may_escape) {
            self.text(&rest[..at])?;
            let ch = rest[at..].chars().next().expect("a byte starts a char");
            if !self.escape(ch)? {
                self.text(ch.encode_utf8(&mut [0; 4]))?;
            }
            rest = &rest[at + ch.len_utf8()..];
        }
        self.text(rest)
    }

    /// Write the escape for `ch` when this configuration needs one.
    fn escape(&mut self, ch: char) -> Result<bool, WriteError> {
        let v12 = self.version == RdfVersion::V12;
        match ch {
            '"' => self.append(b"\\\"")?,
            '\\' => self.append(b"\\\\")?,
            '\n' => self.append(b"\\n")?,
            '\r' => self.append(b"\\r")?,
            '\t' if self.escape_tabs => self.append(b"\\t")?,
            '\u{8}' if v12 => self.append(b"\\b")?,
            '\u{c}' if v12 => self.append(b"\\f")?,
            '\u{0}'..='\u{7}'
            | '\u{b}'
            | '\u{e}'..='\u{1f}'
            | '\u{7f}'
            | '\u{fffe}'
            | '\u{ffff}'
                if v12 =>
            {
                self.uchar(ch)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn literal(&mut self, lexical: &str, metadata: &LiteralMetadata) -> Result<(), WriteError> {
        self.append(b"\"")?;
        self.lexical(lexical)?;
        self.append(b"\"")?;
        match metadata.facets() {
            LiteralFacets::None => {
                if metadata.datatype().as_str() == "http://www.w3.org/2001/XMLSchema#string" {
                    return Ok(());
                }
                self.append(b"^^")?;
                self.iri(metadata.datatype().as_str())
            }
            LiteralFacets::Language(language) => {
                self.append(b"@")?;
                self.language(language.as_str())
            }
            LiteralFacets::Directional {
                language,
                direction,
            } => {
                if self.version == RdfVersion::V11 {
                    return Err(WriteError::Version);
                }
                self.append(b"@")?;
                self.language(language.as_str())?;
                self.append(b"--")?;
                self.text(direction.as_str())
            }
        }
    }
}

/// Whether a byte can begin a character that some configuration escapes:
/// ASCII controls, `"`, `\\`, DEL, and the lead byte of U+FFFE / U+FFFF.
fn may_escape(byte: u8) -> bool {
    byte < 0x20 || matches!(byte, b'"' | b'\\' | 0x7f | 0xef)
}
