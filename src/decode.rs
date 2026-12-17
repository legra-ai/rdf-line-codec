//! Escape decoding for IRI and literal bodies.

use crate::LineError;

fn utf8(bytes: &[u8]) -> Result<&str, LineError> {
    std::str::from_utf8(bytes).map_err(|_| LineError::Syntax)
}

/// Decode `UCHAR` (and, in literals, `ECHAR`) escapes, checking UTF-8.
pub(crate) fn decode(mut bytes: &[u8], literal: bool) -> Result<String, LineError> {
    let mut output = String::with_capacity(bytes.len());
    while let Some(index) = memchr::memchr(b'\\', bytes) {
        output.push_str(utf8(&bytes[..index])?);
        let escape = *bytes.get(index + 1).ok_or(LineError::Syntax)?;
        bytes = &bytes[index + 2..];
        let width = match escape {
            b'u' => 4,
            b'U' => 8,
            other if literal => {
                output.push(match other {
                    b't' => '\t',
                    b'b' => '\u{8}',
                    b'n' => '\n',
                    b'r' => '\r',
                    b'f' => '\u{c}',
                    b'"' => '"',
                    39 => char::from(39),
                    b'\\' => '\\',
                    _ => return Err(LineError::Syntax),
                });
                continue;
            }
            _ => return Err(LineError::Syntax),
        };
        let digits = bytes.get(..width).ok_or(LineError::Syntax)?;
        if !digits.iter().all(u8::is_ascii_hexdigit) {
            return Err(LineError::Syntax);
        }
        let code = u32::from_str_radix(utf8(digits)?, 16).map_err(|_| LineError::Syntax)?;
        output.push(char::from_u32(code).ok_or(LineError::Syntax)?);
        bytes = &bytes[width..];
    }
    output.push_str(utf8(bytes)?);
    Ok(output)
}
