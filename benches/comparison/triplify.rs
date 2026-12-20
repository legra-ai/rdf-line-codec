//! The N-Quads encoder of EKGF/triplify, ported for comparison.
//!
//! Source: `src/encode.rs` of <https://github.com/EKGF/triplify> at commit
//! 74ae3af36d87700556677511dd9a1a78d1af3e39. `iri`, `literal`,
//! `needs_escape` and `quoted` are that file's functions; `line` takes an
//! oxrdf quad in place of triplify's own triple type, and `blank` is added
//! because triplify emits no blank nodes and the shared corpus has them.
//!
//! Copyright (c) the EKGF/triplify contributors, MIT License:
//!
//! Permission is hereby granted, free of charge, to any person obtaining a
//! copy of this software and associated documentation files (the
//! "Software"), to deal in the Software without restriction, including
//! without limitation the rights to use, copy, modify, merge, publish,
//! distribute, sublicense, and/or sell copies of the Software, and to permit
//! persons to whom the Software is furnished to do so, subject to the
//! following conditions:
//!
//! The above copyright notice and this permission notice shall be included
//! in all copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
//! OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
//! MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
//! IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
//! CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT
//! OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR
//! THE USE OR OTHER DEALINGS IN THE SOFTWARE.

use oxrdf::{
    BlankNodeRef, GraphNameRef, LiteralRef, NamedNodeRef, NamedOrBlankNodeRef, Quad as OxQuad,
    TermRef, vocab::xsd,
};

use crate::{
    sink::{Batches, Sink},
    subjects::Format,
};

pub struct Triplify;

impl Triplify {
    /// Encode in batches, as triplify's encoder threads do.
    pub fn write<W: Sink>(format: Format, quads: &[OxQuad], mut sink: W) -> W {
        let keeps_graph = format != Format::NTriples;
        for batch in quads.chunks(Batches::QUADS) {
            let mut bytes = Batches::buffer(batch.len());
            for quad in batch {
                line(&mut bytes, quad, keeps_graph);
            }
            sink.write_all(&bytes).expect("counts");
        }
        sink
    }
}

fn line(buf: &mut Vec<u8>, quad: &OxQuad, keeps_graph: bool) {
    match quad.subject.as_ref() {
        NamedOrBlankNodeRef::NamedNode(node) => iri(buf, node),
        NamedOrBlankNodeRef::BlankNode(node) => blank(buf, node),
    }
    buf.push(b' ');
    iri(buf, quad.predicate.as_ref());
    buf.push(b' ');
    match quad.object.as_ref() {
        TermRef::NamedNode(node) => iri(buf, node),
        TermRef::BlankNode(node) => blank(buf, node),
        TermRef::Literal(value) => literal(buf, value),
        // oxrdf's `rdf-12` feature (enabled by other dev-dependencies) adds
        // triple terms; the generated corpus has none.
        #[allow(unreachable_patterns)]
        _ => unreachable!("the benchmark corpus has no triple terms"),
    }
    if keeps_graph {
        match quad.graph_name.as_ref() {
            GraphNameRef::NamedNode(node) => {
                buf.push(b' ');
                iri(buf, node);
            }
            GraphNameRef::BlankNode(node) => {
                buf.push(b' ');
                blank(buf, node);
            }
            GraphNameRef::DefaultGraph => {}
        }
    }
    buf.extend_from_slice(b" .\n");
}

fn blank(buf: &mut Vec<u8>, node: BlankNodeRef<'_>) {
    buf.extend_from_slice(b"_:");
    buf.extend_from_slice(node.as_str().as_bytes());
}

fn iri(buf: &mut Vec<u8>, n: NamedNodeRef<'_>) {
    buf.push(b'<');
    buf.extend_from_slice(n.as_str().as_bytes());
    buf.push(b'>');
}

fn literal(buf: &mut Vec<u8>, l: LiteralRef<'_>) {
    quoted(buf, l.value());
    if let Some(lang) = l.language() {
        buf.push(b'@');
        buf.extend_from_slice(lang.as_bytes());
    } else if l.datatype() != xsd::STRING {
        buf.extend_from_slice(b"^^");
        iri(buf, l.datatype());
    }
}

/// Whether `s` contains anything oxrdf escapes: control characters, `"`,
/// `\`, DEL, or U+FFFE/U+FFFF (UTF-8 `EF BF BE`/`EF BF BF`).
fn needs_escape(s: &str) -> bool {
    let b = s.as_bytes();
    b.iter().enumerate().any(|(i, &c)| {
        c < 0x20
            || c == b'"'
            || c == b'\\'
            || c == 0x7F
            || (c == 0xEF
                && b.get(i + 1) == Some(&0xBF)
                && matches!(b.get(i + 2), Some(0xBE | 0xBF)))
    })
}

/// Same escaping as `oxrdf::literal::print_quoted_str`.
fn quoted(buf: &mut Vec<u8>, s: &str) {
    buf.push(b'"');
    if needs_escape(s) {
        for c in s.chars() {
            match c {
                '\u{8}' => buf.extend_from_slice(b"\\b"),
                '\t' => buf.extend_from_slice(b"\\t"),
                '\n' => buf.extend_from_slice(b"\\n"),
                '\u{C}' => buf.extend_from_slice(b"\\f"),
                '\r' => buf.extend_from_slice(b"\\r"),
                '"' => buf.extend_from_slice(b"\\\""),
                '\\' => buf.extend_from_slice(b"\\\\"),
                '\0'..='\u{1F}' | '\u{7F}' | '\u{FFFE}' | '\u{FFFF}' => {
                    buf.extend_from_slice(format!("\\u{:04X}", u32::from(c)).as_bytes());
                }
                _ => {
                    let mut tmp = [0u8; 4];
                    buf.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
                }
            }
        }
    } else {
        buf.extend_from_slice(s.as_bytes());
    }
    buf.push(b'"');
}
