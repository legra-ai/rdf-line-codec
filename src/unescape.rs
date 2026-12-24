//! In-place escape decoding for IRI, label and literal bodies.

use crate::{LineError, SyntaxError};

/// Decode `UCHAR` (and, in literals, `ECHAR`) escapes in place.
///
/// Implemented on a term's bytes, already known to be UTF-8 because the
/// whole record was checked once. A decoded escape is never longer than its
/// spelling, so the result is written over the input and borrowed from it.
pub(crate) trait Unescape<'a> {
    fn unescape(self, literal: bool) -> Result<&'a str, LineError>;

    /// The bytes as text, for productions that admit no escapes.
    fn text(self) -> &'a str;
}

impl<'a> Unescape<'a> for &'a mut [u8] {
    #[inline]
    fn unescape(self, literal: bool) -> Result<&'a str, LineError> {
        let length = match memchr::memchr(b'\\', self) {
            None => self.len(),
            Some(first) => Decoder::new(self, first).run(literal)?,
        };
        Ok(utf8(&self[..length]))
    }

    #[inline]
    fn text(self) -> &'a str {
        utf8(self)
    }
}

/// View bytes that are known to be UTF-8 as text.
fn utf8(bytes: &[u8]) -> &str {
    debug_assert!(str::from_utf8(bytes).is_ok());
    // SAFETY: every caller passes bytes of a record that `RecordCursor::new`
    // checked to be UTF-8, either untouched or rewritten by `Decoder`, which
    // only moves whole runs between backslashes (ASCII, so never inside a
    // character) and writes complete UTF-8 encodings of `char`s.
    unsafe { str::from_utf8_unchecked(bytes) }
}

/// Rewrites escapes from the first backslash onward.
struct Decoder<'b> {
    bytes: &'b mut [u8],
    read: usize,
    write: usize,
}

impl<'b> Decoder<'b> {
    fn new(bytes: &'b mut [u8], first: usize) -> Self {
        Self {
            bytes,
            read: first,
            write: first,
        }
    }

    /// Decode every escape; return the decoded length.
    fn run(mut self, literal: bool) -> Result<usize, LineError> {
        while self.read < self.bytes.len() {
            let escape = *self.bytes.get(self.read + 1).ok_or(SyntaxError::Escape)?;
            self.read += 2;
            match escape {
                b'u' => self.code_point(4)?,
                b'U' => self.code_point(8)?,
                other if literal => self.push(&[Self::echar(other)?]),
                _ => return Err(SyntaxError::Escape.into()),
            }
            self.copy_run();
        }
        Ok(self.write)
    }

    fn echar(escape: u8) -> Result<u8, LineError> {
        Ok(match escape {
            b't' => b'\t',
            b'b' => 0x08,
            b'n' => b'\n',
            b'r' => b'\r',
            b'f' => 0x0c,
            b'"' => b'"',
            b'\'' => b'\'',
            b'\\' => b'\\',
            _ => return Err(SyntaxError::Escape.into()),
        })
    }

    fn code_point(&mut self, width: usize) -> Result<(), LineError> {
        let digits = self
            .bytes
            .get(self.read..self.read + width)
            .ok_or(SyntaxError::Escape)?;
        let mut code = 0u32;
        for &digit in digits {
            let value = char::from(digit).to_digit(16).ok_or(SyntaxError::Escape)?;
            code = code * 16 + value;
        }
        self.read += width;
        let character = char::from_u32(code).ok_or(SyntaxError::Escape)?;
        let mut encoded = [0; 4];
        let encoded = character.encode_utf8(&mut encoded).as_bytes();
        self.push(encoded);
        Ok(())
    }

    fn push(&mut self, decoded: &[u8]) {
        self.bytes[self.write..self.write + decoded.len()].copy_from_slice(decoded);
        self.write += decoded.len();
    }

    /// Move the literal text up to the next backslash (or the end).
    fn copy_run(&mut self) {
        let rest = &self.bytes[self.read..];
        let run = memchr::memchr(b'\\', rest).unwrap_or(rest.len());
        self.bytes
            .copy_within(self.read..self.read + run, self.write);
        self.read += run;
        self.write += run;
    }
}
