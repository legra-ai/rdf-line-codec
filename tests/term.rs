//! One term on its own, read and written.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_line_codec::{LineEncoder, LineError, LineSyntax, RdfVersion, WriteError};
use rdf_structural_model::Term;

fn scope() -> Iri<String> {
    Iri::parse_owned("urn:test:document".to_owned()).unwrap()
}

fn syntax(version: RdfVersion, depth: usize) -> LineSyntax {
    LineSyntax::new(scope(), version, depth)
}

fn encoder(version: RdfVersion, depth: usize) -> LineEncoder {
    LineEncoder::preserving_blank_node_labels(version, NonZeroUsize::MAX, depth, scope())
}

#[test]
fn every_kind_of_term_round_trips() {
    for text in [
        "<http://example.org/é>",
        "_:x",
        r#""""#,
        r#""a\"\\\n\t""#,
        r#""1"^^<http://www.w3.org/2001/XMLSchema#integer>"#,
        r#""chat"@fr"#,
        r#""chat"@ar--rtl"#,
        r#"<<( <ex:s> <ex:p> "o" )>>"#,
        "<<( _:x <ex:p> <<( <ex:s> <ex:p> _:x )>> )>>",
    ] {
        let term = syntax(RdfVersion::V12, 2)
            .parse_term(text.as_bytes())
            .unwrap();
        let mut written = b"kept ".to_vec();
        encoder(RdfVersion::V12, 2)
            .encode_term(&term, &mut written)
            .unwrap();
        assert_eq!(written, format!("kept {text}").as_bytes());
    }
}

#[test]
fn a_term_is_the_object_of_a_statement() {
    let syntax = syntax(RdfVersion::V12, 2);
    for object in [r#""\u00e9"@en"#, "_:x", r#"<<( <ex:s> <ex:p> "o" )>>"#] {
        let line = format!("<ex:s> <ex:p> {object} .");
        let triple = syntax.parse_ntriple(line.as_bytes()).unwrap().unwrap();
        assert_eq!(
            &syntax.parse_term(object.as_bytes()).unwrap(),
            triple.object()
        );
    }
}

#[test]
fn a_lent_term_borrows_the_text() {
    let syntax = syntax(RdfVersion::V11, 0);
    let mut text = br#" "\u00e9t\u00e9" "#.to_vec();
    let Term::Literal(literal) = syntax.parse_term_in_place(&mut text).unwrap() else {
        panic!("a literal");
    };
    assert_eq!(literal.lexical(), "été");
}

#[test]
fn anything_but_one_term_is_refused() {
    let syntax = syntax(RdfVersion::V12, 4);
    for text in [
        "",
        " ",
        "<ex:s> .",
        "<ex:s> <ex:p>",
        "<ex:s> # comment",
        "<ex:s>\n",
        "<relative>",
        "<ex:s",
        "\"open",
        "_:",
        "ex:s",
        "VERSION \"1.2\"",
        "<<( <ex:s> <ex:p> <ex:o> )>> .",
        "<<( <ex:s> <ex:p> <ex:o> )>",
        "<<( <ex:s> <ex:p> )>>",
        "<<( \"s\" <ex:p> <ex:o> )>>",
        "<< <ex:s> <ex:p> <ex:o> >>",
    ] {
        assert!(
            matches!(
                syntax.parse_term(text.as_bytes()),
                Err(LineError::Syntax(_))
            ),
            "{text:?}"
        );
    }
    assert!(matches!(
        syntax.parse_term(b"\"\xff\""),
        Err(LineError::Syntax(_))
    ));
}

#[test]
fn nesting_counts_the_term_itself() {
    let nested = "<<( <ex:s> <ex:p> <<( <ex:s> <ex:p> <ex:o> )>> )>>";
    let term = syntax(RdfVersion::V12, 2)
        .parse_term(nested.as_bytes())
        .unwrap();
    for depth in [0, 1] {
        assert!(matches!(
            syntax(RdfVersion::V12, depth).parse_term(nested.as_bytes()),
            Err(LineError::NestingLimit { limit }) if limit == depth
        ));
        let mut text = b"kept".to_vec();
        assert!(matches!(
            encoder(RdfVersion::V12, depth).encode_term(&term, &mut text),
            Err(WriteError::NestingLimit { limit }) if limit == depth
        ));
        assert_eq!(text, b"kept");
    }
}

#[test]
fn rdf_1_1_has_no_triple_terms() {
    let text = b"<<( <ex:s> <ex:p> <ex:o> )>>";
    assert!(matches!(
        syntax(RdfVersion::V11, 4).parse_term(text),
        Err(LineError::Syntax(_))
    ));
    let term = syntax(RdfVersion::V12, 4).parse_term(text).unwrap();
    assert!(matches!(
        encoder(RdfVersion::V11, 4).encode_term(&term, &mut Vec::new()),
        Err(WriteError::Version)
    ));
}

#[test]
fn the_byte_limit_applies_to_the_term() {
    let term = syntax(RdfVersion::V12, 0).parse_term(b"<ex:s>").unwrap();
    for (limit, fits) in [(5, false), (6, true)] {
        let encoder = LineEncoder::new(RdfVersion::V12, NonZeroUsize::new(limit).unwrap(), 0);
        let mut text = b"kept".to_vec();
        assert_eq!(encoder.encode_term(&term, &mut text).is_ok(), fits);
        assert_eq!(text.len(), if fits { 10 } else { 4 });
    }
}
