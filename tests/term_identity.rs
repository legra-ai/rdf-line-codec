//! RDF 1.1 Concepts term equality for values read from N-Triples and N-Quads.
use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_line_codec::{LineSyntax, LineWriter, RdfVersion};
use rdf_structural_model::{Rdf11Term, Rdf11Triple, Subject};

fn syntax(scope: &str) -> LineSyntax {
    LineSyntax::new(
        Iri::parse_owned(scope.to_owned()).unwrap(),
        RdfVersion::V11,
        0,
    )
}

fn object(syntax: &LineSyntax, record: &str) -> Rdf11Term {
    syntax
        .parse_rdf11_ntriple(record.as_bytes())
        .unwrap()
        .unwrap()
        .object()
        .clone()
}

fn triple(syntax: &LineSyntax, record: &str) -> Rdf11Triple {
    syntax
        .parse_rdf11_ntriple(record.as_bytes())
        .unwrap()
        .unwrap()
}

#[test]
fn simple_literal_is_xsd_string() {
    let s = syntax("urn:doc");
    assert_eq!(
        object(&s, r#"<urn:s> <urn:p> "a" ."#),
        object(
            &s,
            r#"<urn:s> <urn:p> "a"^^<http://www.w3.org/2001/XMLSchema#string> ."#
        )
    );
}

#[test]
fn language_tags_compare_case_insensitively() {
    let s = syntax("urn:doc");
    assert_eq!(
        object(&s, r#"<urn:s> <urn:p> "a"@en-US ."#),
        object(&s, r#"<urn:s> <urn:p> "a"@EN-us ."#)
    );
    assert_ne!(
        object(&s, r#"<urn:s> <urn:p> "a"@en ."#),
        object(&s, r#"<urn:s> <urn:p> "a"@en-us ."#)
    );
}

#[test]
fn lexical_forms_and_iris_are_compared_without_normalization() {
    let s = syntax("urn:doc");
    let integer = "<http://www.w3.org/2001/XMLSchema#integer>";
    assert_ne!(
        object(&s, &format!(r#"<urn:s> <urn:p> "01"^^{integer} ."#)),
        object(&s, &format!(r#"<urn:s> <urn:p> "1"^^{integer} ."#))
    );
    assert_ne!(
        object(&s, "<urn:s> <urn:p> <http://a.example/%7e> ."),
        object(&s, "<urn:s> <urn:p> <http://a.example/~> .")
    );
    assert_ne!(
        object(&s, "<urn:s> <urn:p> <HTTP://a.example/> ."),
        object(&s, "<urn:s> <urn:p> <http://a.example/> .")
    );
}

#[test]
fn escapes_denote_the_same_term_as_their_characters() {
    let s = syntax("urn:doc");
    assert_eq!(
        object(&s, r#"<urn:s> <urn:p> "\u0041\U00000042\t" ."#),
        object(&s, "<urn:s> <urn:p> \"AB\\t\" .")
    );
    assert_eq!(
        object(&s, r"<urn:s> <urn:p> <http://a.example/\u0041> ."),
        object(&s, "<urn:s> <urn:p> <http://a.example/A> .")
    );
}

#[test]
fn blank_node_labels_are_scoped_per_document() {
    let first = syntax("urn:doc-1");
    let second = syntax("urn:doc-2");
    let a = triple(&first, "_:b <urn:p> _:b .");
    let (Subject::BlankNode(subject), Rdf11Term::BlankNode(object)) = (a.subject(), a.object())
    else {
        panic!("expected blank nodes");
    };
    assert_eq!(subject, object);
    let b = triple(&second, "_:b <urn:p> _:b .");
    assert_ne!(a, b);
    assert_eq!(a, triple(&first, "_:b <urn:p> _:b ."));
}

#[tokio::test]
async fn equal_terms_write_identically() {
    let s = syntax("urn:doc");
    let limit = NonZeroUsize::new(1 << 10).unwrap();
    let mut outputs = Vec::new();
    for record in [
        r#"<urn:s> <urn:p> "a"^^<http://www.w3.org/2001/XMLSchema#string> ."#,
        r#"<urn:s> <urn:p> "a" ."#,
    ] {
        let mut writer = LineWriter::preserving_blank_node_labels(
            Vec::new(),
            RdfVersion::V11,
            limit,
            0,
            Iri::parse_owned("urn:doc".to_owned()).unwrap(),
        );
        writer.stage_rdf11_ntriple(&triple(&s, record)).unwrap();
        writer.flush().await.unwrap();
        outputs.push(writer.into_inner().unwrap());
    }
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[0], b"<urn:s> <urn:p> \"a\" .\n");
}
