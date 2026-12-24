use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_line_codec::{LineError, LineSyntax, RdfVersion, RecordReader, VersionAnnouncement};
use rdf_structural_model::{GraphName, Term};

fn syntax(version: RdfVersion) -> LineSyntax {
    LineSyntax::new(
        Iri::parse_owned("urn:input".to_owned()).unwrap(),
        version,
        1,
    )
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
        Err(LineError::Syntax(_))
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
        b"<urn:s\xff> <urn:p> <urn:o> .",
        b"_:b\xff <urn:p> <urn:o> .",
        b"<urn:s> <urn:p> \"v\"@en\xff .",
        b"<urn:s> <urn:p> <urn:o> . # \xff",
        b"# \xff",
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

#[tokio::test]
async fn version_announcement_is_a_hint_in_rdf12_streams() {
    let first = b"VERSION \"1.2\" # advertised\n<urn:s> <urn:p> <urn:o> .";
    let mut reader = RecordReader::new(first.as_slice(), NonZeroUsize::new(128).unwrap());
    let rdf12 = syntax(RdfVersion::V12);
    assert_eq!(
        rdf12
            .parse_version_announcement(b"VERSION \"1.1\"")
            .unwrap(),
        Some(VersionAnnouncement::V11)
    );
    assert_eq!(
        rdf12
            .parse_version_announcement(b"VERSION \"1.2-basic\"")
            .unwrap(),
        Some(VersionAnnouncement::V12Basic)
    );
    assert!(rdf12.next_ntriple(&mut reader).await.unwrap().is_some());
    assert!(rdf12.next_ntriple(&mut reader).await.unwrap().is_none());
    assert!(
        syntax(RdfVersion::V11)
            .parse_version_announcement(b"VERSION \"1.2\"")
            .is_err()
    );
    assert!(
        rdf12
            .parse_version_announcement(b"VERSION \"2.0\"")
            .is_err()
    );
    assert!(
        rdf12
            .parse_version_announcement(b"VERSION \"1.2\" .")
            .is_err()
    );
}

#[tokio::test]
async fn rdf11_native_line_values_preserve_an_ordinary_datatype_reserved_in_rdf12() {
    use rdf_structural_model::Rdf11Term;

    let statement = br#"<urn:s> <urn:p> "opaque"^^<http://www.w3.org/1999/02/22-rdf-syntax-ns#dirLangString> ."#;
    let triple = syntax(RdfVersion::V11)
        .parse_rdf11_ntriple(statement)
        .unwrap()
        .unwrap();
    let Rdf11Term::Literal(literal) = triple.into_parts().2 else {
        panic!("expected literal");
    };
    assert_eq!(literal.lexical(), "opaque");
    assert_eq!(
        literal.metadata().datatype().as_str(),
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#dirLangString",
    );
    assert!(syntax(RdfVersion::V12).parse_ntriple(statement).is_err());

    let quad = br#"_:s <urn:p> "opaque"^^<http://www.w3.org/1999/02/22-rdf-syntax-ns#dirLangString> <urn:g> ."#;
    let mut reader = RecordReader::new(&quad[..], std::num::NonZeroUsize::new(256).unwrap());
    let result = syntax(RdfVersion::V11)
        .next_rdf11_nquad(&mut reader)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        result.into_parts().1,
        rdf_structural_model::GraphName::Iri(_)
    ));
}

#[tokio::test]
async fn native_rdf11_requires_rdf11_grammar_before_reading() {
    let empty = b"";
    let mut reader = RecordReader::new(&empty[..], std::num::NonZeroUsize::new(4).unwrap());
    assert!(
        syntax(RdfVersion::V12)
            .next_rdf11_ntriple(&mut reader)
            .await
            .is_err()
    );
}
