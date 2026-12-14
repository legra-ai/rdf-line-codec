use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_line_codec::{LineError, LineSyntax, RdfVersion, RecordReader};
use rdf_structural_model::{GraphName, Term};

fn syntax(version: RdfVersion) -> LineSyntax {
    LineSyntax::new(
        Iri::parse_owned("urn:input".to_owned()).unwrap(),
        version,
        1,
    )
    .unwrap()
}

#[test]
fn parses_blank_graph_and_preserves_escaped_literal() {
    let syntax = syntax(RdfVersion::V11);
    let quad = syntax
        .parse_nquad(br#"_:a <urn:p> "a\u0062" _:g . # note"#)
        .unwrap()
        .unwrap();
    assert!(matches!(quad.graph(), GraphName::BlankNode(_)));
    let Term::Literal(value) = quad.triple().object() else {
        panic!("expected a literal");
    };
    assert_eq!(value.lexical(), "ab");
}

#[test]
fn distinguishes_versions_and_enforces_nesting() {
    let triple_term = b"<urn:s> <urn:p> <<( <urn:a> <urn:b> <urn:c> )>> .";
    assert!(matches!(
        syntax(RdfVersion::V11).parse_ntriple(triple_term),
        Err(LineError::Syntax)
    ));
    assert!(matches!(
        syntax(RdfVersion::V12)
            .parse_ntriple(triple_term)
            .unwrap()
            .unwrap()
            .object(),
        Term::Triple(_)
    ));
    assert!(matches!(
        syntax(RdfVersion::V12).parse_ntriple(
            b"<urn:s> <urn:p> <<( <urn:a> <urn:b> <<( <urn:x> <urn:y> <urn:z> )>> )>> ."
        ),
        Err(LineError::NestingLimit { limit: 1 })
    ));
}

#[test]
fn refuses_trailing_records_invalid_utf8_and_relative_iris() {
    let syntax = syntax(RdfVersion::V12);
    for record in [
        b"<urn:s> <urn:p> <urn:o> . <urn:a> <urn:b> <urn:c> .".as_slice(),
        b"<urn:s> <urn:p> \"\xff\" .",
        b"<relative> <urn:p> <urn:o> .",
    ] {
        assert!(syntax.parse_ntriple(record).is_err());
    }
    assert!(
        syntax
            .parse_ntriple(br#"<\u0075rn:s> <urn:p> <urn:o> ."#)
            .is_ok()
    );
}

#[tokio::test]
async fn streams_one_shared_triple_over_comments() {
    let syntax = syntax(RdfVersion::V11);
    let data = b"# comment\r\n\n<urn:s> <urn:p> <urn:o> .";
    let mut reader = RecordReader::new(data.as_slice(), NonZeroUsize::new(64).unwrap());
    assert!(syntax.next_ntriple(&mut reader).await.unwrap().is_some());
    assert!(syntax.next_ntriple(&mut reader).await.unwrap().is_none());
}
