//! Record encoding: term syntax for both line formats.

use iri_rfc3987::Iri;
use rdf_structural_model::{RDF_DIR_LANG_STRING, XSD_STRING};
use rdf_winnow::is_blank_node_label;

use crate::record_buffer::RecordOutput;
use crate::view::{
    BlankNodeView, GraphView, LiteralAnnotation, LiteralView, NestedView, ObjectView, SubjectView,
    TripleView,
};
use crate::{RdfVersion, WriteError};

/// Encodes one record into its output.
pub(crate) struct RecordEncoder<'a, O> {
    pub(crate) output: &'a mut O,
    pub(crate) escape_tabs: bool,
    pub(crate) blank_node_scope: Option<&'a Iri<String>>,
    pub(crate) limit: usize,
    pub(crate) version: RdfVersion,
    pub(crate) depth: usize,
}

// The methods that every statement passes through are inlined into the two
// encoding entry points, so a borrowed view is taken apart in registers and
// never stored. Escapes, generated labels and triple terms stay calls.
impl<O: RecordOutput> RecordEncoder<'_, O> {
    #[inline(always)]
    fn append(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        self.output.extend(bytes, self.limit)
    }

    fn text(&mut self, value: &str) -> Result<(), WriteError> {
        self.append(value.as_bytes())
    }

    /// `prefix`, `body` and `suffix` in one staged piece.
    #[inline(always)]
    fn framed(&mut self, prefix: &[u8], body: &[u8], suffix: &[u8]) -> Result<(), WriteError> {
        self.output.framed(prefix, body, suffix, self.limit)
    }

    /// An IRI followed by `suffix`.
    #[inline(always)]
    fn iri_then(&mut self, value: &str, suffix: &[u8]) -> Result<(), WriteError> {
        self.framed(b"<", value.as_bytes(), suffix)
    }

    // Use an injective document label for the (scope, label) pair. This
    // preserves identity across positions without a document-sized map.
    fn blank(&mut self, blank: BlankNodeView<'_>, suffix: &[u8]) -> Result<(), WriteError> {
        if let Some(scope) = self.blank_node_scope {
            if !same_bytes(blank.scope().as_str().as_bytes(), scope.as_str().as_bytes()) {
                return Err(WriteError::BlankNodeScope);
            }
            let label = blank.label();
            if !is_plain_label(label.as_bytes()) && !is_blank_node_label(label) {
                return Err(WriteError::BlankNodeLabel);
            }
            return self.framed(b"_:", label.as_bytes(), suffix);
        }
        self.append(b"_:b")?;
        self.hex(blank.scope().as_str().as_bytes())?;
        self.append(b"_")?;
        self.hex(blank.label().as_bytes())?;
        self.append(suffix)
    }

    fn hex(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let room = self.output.grab(2 * bytes.len(), self.limit)?;
        for (pair, &byte) in room.as_chunks_mut::<2>().0.iter_mut().zip(bytes) {
            pair[0] = HEX[usize::from(byte >> 4)];
            pair[1] = HEX[usize::from(byte & 15)];
        }
        Ok(())
    }

    #[inline(always)]
    pub(crate) fn finish_record(&mut self, graph: &GraphView<'_>) -> Result<(), WriteError> {
        match graph {
            GraphView::Default => self.append(b" .\n"),
            GraphView::Iri(iri) => self.framed(b" <", iri.as_str().as_bytes(), b"> .\n"),
            GraphView::BlankNode(blank) => {
                self.append(b" ")?;
                self.blank(*blank, b" .\n")
            }
        }
    }

    #[inline(always)]
    pub(crate) fn triple(&mut self, triple: &TripleView<'_>) -> Result<(), WriteError> {
        self.head(triple)?;
        match &triple.object {
            ObjectView::Triple(inner) => self.nested(*inner),
            object => self.atom(object),
        }
    }

    /// A triple-term object, walked without recursion to the first object
    /// that is not a triple term.
    #[inline(never)]
    fn nested(&mut self, mut inner: NestedView<'_>) -> Result<(), WriteError> {
        if self.version == RdfVersion::V11 {
            return Err(WriteError::Version);
        }
        let mut opened = 0_usize;
        loop {
            if opened == self.depth {
                return Err(WriteError::NestingLimit { limit: self.depth });
            }
            self.append(b"<<( ")?;
            opened += 1;
            let triple = inner.triple();
            self.head(&triple)?;
            if let ObjectView::Triple(deeper) = triple.object {
                inner = deeper;
                continue;
            }
            self.atom(&triple.object)?;
            for _ in 0..opened {
                self.append(b" )>>")?;
            }
            return Ok(());
        }
    }

    /// An object, or any term on its own.
    #[inline(always)]
    pub(crate) fn atom(&mut self, object: &ObjectView<'_>) -> Result<(), WriteError> {
        match object {
            ObjectView::Iri(iri) => self.iri_then(iri.as_str(), b">"),
            ObjectView::BlankNode(blank) => self.blank(*blank, b""),
            ObjectView::Literal(literal) => self.literal(literal),
            ObjectView::Triple(inner) => self.nested(*inner),
        }
    }

    #[inline(always)]
    fn head(&mut self, triple: &TripleView<'_>) -> Result<(), WriteError> {
        match &triple.subject {
            SubjectView::Iri(iri) => self.iri_then(iri.as_str(), b"> ")?,
            SubjectView::BlankNode(blank) => self.blank(*blank, b" ")?,
        }
        self.iri_then(triple.predicate.as_str(), b"> ")
    }

    // The caller supplies a BMP character covered by the RDF 1.2 literal rules.
    fn uchar(&mut self, ch: char) -> Result<(), WriteError> {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let code = ch as usize;
        self.output.grab(6, self.limit)?.copy_from_slice(&[
            b'\\',
            b'u',
            HEX[(code >> 12) & 15],
            HEX[(code >> 8) & 15],
            HEX[(code >> 4) & 15],
            HEX[code & 15],
        ]);
        Ok(())
    }

    /// `@` and the tag; RDF 1.2 writes the tag in lower case.
    fn language(&mut self, language: &str) -> Result<(), WriteError> {
        let lower = self.version == RdfVersion::V12;
        let room = self.output.grab(1 + language.len(), self.limit)?;
        room[0] = b'@';
        let tag = &mut room[1..];
        tag.copy_from_slice(language.as_bytes());
        if lower {
            tag.make_ascii_lowercase();
        }
        Ok(())
    }

    /// Write a literal's lexical form.
    #[inline(always)]
    fn lexical(&mut self, lexical: &str) -> Result<(), WriteError> {
        match escape_position(lexical.as_bytes()) {
            None => self.framed(b"\"", lexical.as_bytes(), b"\""),
            Some(first) => self.escaped(lexical, first),
        }
    }

    /// Write a lexical form whose byte at `first` may start an escape:
    /// unescaped runs in one copy each, and each such byte checked on its
    /// own.
    #[inline(never)]
    fn escaped(&mut self, lexical: &str, first: usize) -> Result<(), WriteError> {
        self.append(b"\"")?;
        let mut rest = lexical;
        let mut next = Some(first);
        while let Some(at) = next {
            let run = &rest.as_bytes()[..at];
            // The escapes every configuration writes join their run in
            // one staged piece.
            let common = match rest.as_bytes()[at] {
                b'"' => Some(*b"\\\""),
                b'\\' => Some(*b"\\\\"),
                b'\n' => Some(*b"\\n"),
                b'\r' => Some(*b"\\r"),
                _ => None,
            };
            if let Some(escape) = common {
                self.framed(b"", run, &escape)?;
                rest = &rest[at + 1..];
                next = escape_position(rest.as_bytes());
                continue;
            }
            self.append(run)?;
            let ch = rest[at..].chars().next().expect("a byte starts a char");
            if !self.escape(ch)? {
                self.text(ch.encode_utf8(&mut [0; 4]))?;
            }
            rest = &rest[at + ch.len_utf8()..];
            next = escape_position(rest.as_bytes());
        }
        self.framed(rest.as_bytes(), b"", b"\"")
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

    #[inline(always)]
    fn literal(&mut self, literal: &LiteralView<'_>) -> Result<(), WriteError> {
        let v12 = self.version == RdfVersion::V12;
        self.lexical(literal.lexical())?;
        match literal.annotation() {
            LiteralAnnotation::String => Ok(()),
            LiteralAnnotation::WrittenString => self.framed(b"^^<", XSD_STRING.as_bytes(), b">"),
            LiteralAnnotation::Datatype(datatype) => {
                let datatype = datatype.as_str().as_bytes();
                if same_bytes(datatype, XSD_STRING.as_bytes()) {
                    return Ok(());
                }
                // RDF 1.2 reserves this datatype for directional literals.
                if v12 && same_bytes(datatype, RDF_DIR_LANG_STRING.as_bytes()) {
                    return Err(WriteError::Version);
                }
                self.framed(b"^^<", datatype, b">")
            }
            LiteralAnnotation::Language(language) => self.language(language.as_str()),
            LiteralAnnotation::Directional(language, direction) => {
                if !v12 {
                    return Err(WriteError::Version);
                }
                self.language(language.as_str())?;
                self.append(b"--")?;
                self.text(direction.as_str())
            }
        }
    }
}

/// Bytes that can begin a character some configuration escapes: ASCII
/// controls, `"`, `\\`, DEL, and the lead byte of U+FFFE / U+FFFF.
const MAY_ESCAPE: [bool; 256] = {
    let mut table = [false; 256];
    let mut byte = 0;
    while byte < 0x20 {
        table[byte] = true;
        byte += 1;
    }
    table[b'"' as usize] = true;
    table[b'\\' as usize] = true;
    table[0x7f] = true;
    table[0xef] = true;
    table
};

/// The first byte of `bytes` that may start an escape: eight bytes at a
/// time while none qualifies, then by table lookup within the word.
#[inline]
fn escape_position(bytes: &[u8]) -> Option<usize> {
    const ONES: u64 = u64::from_ne_bytes([0x01; 8]);
    const HIGHS: u64 = u64::from_ne_bytes([0x80; 8]);
    // Set the high bit of each byte equal to zero (may report false
    // positives above a true zero, which the table lookup then rejects).
    let zero = |word: u64| word.wrapping_sub(ONES) & !word & HIGHS;
    let mut offset = 0;
    let (words, _) = bytes.as_chunks::<8>();
    for word in words {
        let word = u64::from_ne_bytes(*word);
        let candidates = word.wrapping_sub(ONES * 0x20) & !word & HIGHS
            | zero(word ^ (ONES * u64::from(b'"')))
            | zero(word ^ (ONES * u64::from(b'\\')))
            | zero(word ^ (ONES * 0x7f))
            | zero(word ^ (ONES * 0xef));
        if candidates != 0 {
            break;
        }
        offset += 8;
    }
    bytes[offset..]
        .iter()
        .position(|&byte| MAY_ESCAPE[usize::from(byte)])
        .map(|at| offset + at)
}

/// Byte equality compared inline in word-sized pieces: these operands are
/// short, where a `memcmp` call costs more than the comparison.
#[inline]
fn same_bytes(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let (left_words, left_tail) = left.as_chunks::<8>();
    let (right_words, right_tail) = right.as_chunks::<8>();
    left_words
        .iter()
        .zip(right_words)
        .all(|(a, b)| u64::from_ne_bytes(*a) == u64::from_ne_bytes(*b))
        && left_tail.iter().zip(right_tail).all(|(a, b)| a == b)
}

/// ASCII letters, digits and `_`: the bytes of a plain label.
const PLAIN_LABEL: [bool; 256] = {
    let mut table = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        let ch = byte as u8;
        table[byte] = ch.is_ascii_alphanumeric() || ch == b'_';
        byte += 1;
    }
    table
};

/// Whether `label` is an ASCII letter-digit-underscore label: always a
/// valid line-syntax blank node label, so the full grammar check is
/// needed only for the rest.
#[inline]
fn is_plain_label(label: &[u8]) -> bool {
    !label.is_empty() && label.iter().all(|&byte| PLAIN_LABEL[usize::from(byte)])
}
