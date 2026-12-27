//! A cursor over one record that lends its terms in place.

use iri_rfc3987::Iri;
use rdf_structural_model::DatatypeOrigin;
use rdf_winnow::{Delimited, Input, LangDirection, RdfResult, blank_node_label, lang_tag};
use winnow::stream::StreamIsPartial;

use crate::beside::Beside;
use crate::unescape::Unescape;
use crate::{LineError, SyntaxError};

/// The unread rest of a record whose bytes were checked to be UTF-8 once,
/// when the cursor was created.
///
/// Each term is split off the record and returned as a borrowed `&str`;
/// escapes are decoded in place, because a decoded escape is never longer
/// than its spelling. No term is copied or checked for UTF-8 again.
pub(crate) struct RecordCursor<'a, 'm> {
    rest: &'a mut [u8],
    beside: &'m mut Beside,
}

/// A language tag and optional base direction, borrowed from the record.
pub(crate) struct LangSuffix<'a> {
    pub(crate) tag: &'a str,
    pub(crate) direction: Option<LangDirection>,
}

impl<'a, 'm> RecordCursor<'a, 'm> {
    /// Check that `record` is one line, as every record of a reader is.
    pub(crate) fn one_line(record: &mut [u8]) -> Result<&mut [u8], SyntaxError> {
        match memchr::memchr2(b'\n', b'\r', record) {
            None => Ok(record),
            Some(_) => Err(SyntaxError::LineEnding),
        }
    }

    /// Check the encoding of a whole record of [one line](Self::one_line)
    /// once and skip leading white space.
    pub(crate) fn new(record: &'a mut [u8], beside: &'m mut Beside) -> Result<Self, LineError> {
        beside.datatype = None;
        beside.comment = None;
        if str::from_utf8(record).is_err() {
            return Err(SyntaxError::Encoding.into());
        }
        let mut cursor = Self {
            rest: record,
            beside,
        };
        cursor.space();
        Ok(cursor)
    }

    pub(crate) fn first(&self) -> Option<u8> {
        self.rest.first().copied()
    }

    pub(crate) fn starts_with(&self, prefix: &[u8]) -> bool {
        self.rest.starts_with(prefix)
    }

    /// Nothing but an optional comment is left.
    pub(crate) fn is_ignored(&mut self) -> bool {
        match self.first() {
            None => true,
            Some(b'#') => {
                self.beside.comment = Some(self.rest.len());
                true
            }
            Some(_) => false,
        }
    }

    pub(crate) fn space(&mut self) {
        let count = self
            .rest
            .iter()
            .position(|&byte| !matches!(byte, b' ' | b'\t'))
            .unwrap_or(self.rest.len());
        self.split(count);
    }

    /// Skip `count` bytes that were looked at before.
    pub(crate) fn skip(&mut self, count: usize) {
        self.split(count);
    }

    /// Skip `prefix`, or fail with `missing`.
    pub(crate) fn take_prefix(
        &mut self,
        prefix: &[u8],
        missing: SyntaxError,
    ) -> Result<(), LineError> {
        if !self.starts_with(prefix) {
            return Err(missing.into());
        }
        self.split(prefix.len());
        Ok(())
    }

    /// The statement terminator, then only white space or a comment.
    pub(crate) fn finish(&mut self) -> Result<(), LineError> {
        self.space();
        self.take_prefix(b".", SyntaxError::MissingTerminator)?;
        self.space();
        if self.is_ignored() {
            Ok(())
        } else {
            Err(SyntaxError::TrailingText.into())
        }
    }

    /// Only white space is left.
    pub(crate) fn finish_term(&mut self) -> Result<(), LineError> {
        self.space();
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(SyntaxError::TrailingText.into())
        }
    }

    /// An IRI, where `missing` tells what is wrong without one.
    pub(crate) fn iri(&mut self, missing: SyntaxError) -> Result<Iri<&'a str>, LineError> {
        let Some(token) = Delimited::iri_ref(self.rest) else {
            return Err(self.not_an_iri(missing).into());
        };
        let body = self.body(&token).unescape(false)?;
        self.beside.anchor.parse(body)
    }

    #[cold]
    fn not_an_iri(&self, missing: SyntaxError) -> SyntaxError {
        if self.starts_with(b"<<") {
            SyntaxError::TripleTerm
        } else if self.first() != Some(b'<') {
            missing
        } else if memchr::memchr(b'>', self.rest).is_none() {
            SyntaxError::UnterminatedIri
        } else {
            SyntaxError::InvalidIri
        }
    }

    /// Note how the literal just read got its datatype.
    pub(crate) fn datatype(&mut self, origin: DatatypeOrigin) {
        self.beside.datatype = Some(origin);
    }

    pub(crate) fn blank_label(&mut self) -> Result<&'a str, LineError> {
        Ok(self.token(blank_node_label)?.text())
    }

    /// The decoded body of a double-quoted string.
    pub(crate) fn string(&mut self) -> Result<&'a str, LineError> {
        let (end, has_escapes) = self.string_end().ok_or(SyntaxError::UnterminatedString)?;
        let body = &mut self.split(end + 1)[1..end];
        if has_escapes {
            body.unescape(true)
        } else {
            Ok(body.text())
        }
    }

    /// Where the quote is that ends the string at the front, and whether a
    /// backslash comes before it. A record is one line, so no line ending is looked
    /// for.
    fn string_end(&self) -> Option<(usize, bool)> {
        if self.first() != Some(b'"') {
            return None;
        }
        let mut has_escapes = false;
        let mut at = 1;
        loop {
            at += memchr::memchr2(b'"', b'\\', self.rest.get(at..)?)?;
            if self.rest[at] == b'"' {
                return Some((at, has_escapes));
            }
            has_escapes = true;
            at += 2;
        }
    }

    pub(crate) fn lang(&mut self) -> Result<LangSuffix<'a>, LineError> {
        let start = self.rest.as_ptr() as usize;
        let (consumed, body, direction) = {
            let mut input = Self::input(self.rest);
            let tag = lang_tag(&mut input).map_err(|_| SyntaxError::LanguageTag)?;
            let offset = tag.tag.as_ptr() as usize - start;
            let consumed = self.rest.len() - input.len();
            (consumed, offset..offset + tag.tag.len(), tag.direction)
        };
        Ok(LangSuffix {
            tag: (&mut self.split(consumed)[body]).text(),
            direction,
        })
    }

    /// Run `lexer` over the rest, split off what it consumed and return the
    /// part of it that the lexer reported.
    fn token(
        &mut self,
        lexer: impl for<'b> FnOnce(&mut Input<'b>) -> RdfResult<&'b [u8]>,
    ) -> Result<&'a mut [u8], LineError> {
        let start = self.rest.as_ptr() as usize;
        let (consumed, body) = {
            let mut input = Self::input(self.rest);
            let body = lexer(&mut input).map_err(|_| SyntaxError::BlankNodeLabel)?;
            let offset = body.as_ptr() as usize - start;
            (self.rest.len() - input.len(), offset..offset + body.len())
        };
        Ok(&mut self.split(consumed)[body])
    }

    /// Split `token` off the rest and return what it encloses.
    fn body(&mut self, token: &Delimited) -> &'a mut [u8] {
        &mut self.split(token.consumed())[token.body()]
    }

    /// A complete (not partial) lexer input over `bytes`.
    fn input(bytes: &[u8]) -> Input<'_> {
        let mut input = Input::new(bytes);
        let _ = input.complete();
        input
    }

    /// Split the first `count` bytes off the rest.
    fn split(&mut self, count: usize) -> &'a mut [u8] {
        let (head, tail) = core::mem::take(&mut self.rest).split_at_mut(count);
        self.rest = tail;
        head
    }
}
