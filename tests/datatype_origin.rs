//! Whether a document wrote a literal's datatype, read and written back.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_line_codec::{
    DatatypeOrigin, LineEncoder, LineReader, LineSyntax, LineWriter, LiteralView, ObjectView,
    QuadView, RdfVersion, RecordReader, TripleView,
};

const STRING: &str = "http://www.w3.org/2001/XMLSchema#string";
const WRITTEN: Option<DatatypeOrigin> = Some(DatatypeOrigin::Written);
const IMPLIED: Option<DatatypeOrigin> = Some(DatatypeOrigin::Implied);

fn syntax(version: RdfVersion) -> LineSyntax {
    LineSyntax::new(
        Iri::parse_owned("urn:scope".to_owned()).unwrap(),
        version,
        4,
    )
}

fn limit() -> NonZeroUsize {
    NonZeroUsize::new(4096).unwrap()
}

/// Lines as this crate writes them, with the answer for each.
fn cases() -> Vec<(String, Option<DatatypeOrigin>)> {
    let nested = |object: &str| {
        format!("<urn:s> <urn:p> <<( <urn:a> <urn:b> <<( <urn:c> <urn:d> {object} )>> )>> .")
    };
    vec![
        ("<urn:s> <urn:p> \"a\" .".to_owned(), IMPLIED),
        (format!("<urn:s> <urn:p> \"a\"^^<{STRING}> ."), WRITTEN),
        ("<urn:s> <urn:p> <urn:o> .".to_owned(), None),
        ("<urn:s> <urn:p> \"a\"@en .".to_owned(), IMPLIED),
        ("<urn:s> <urn:p> \"1\"^^<urn:d> .".to_owned(), WRITTEN),
        ("<urn:s> <urn:p> _:b .".to_owned(), None),
        (nested("\"a\""), IMPLIED),
        (nested(&format!("\"a\\\"b\"^^<{STRING}>")), WRITTEN),
        (nested("<urn:o>"), None),
        (
            format!("<urn:s> <urn:p> \"a\"^^<{STRING}> <urn:g> ."),
            WRITTEN,
        ),
    ]
}

#[tokio::test]
async fn every_statement_has_its_own_answer_and_is_written_back_the_same() {
    let cases = cases();
    let lines: String = cases.iter().map(|(line, _)| format!("{line}\n")).collect();
    let mut reader = LineReader::new(lines.as_bytes(), limit(), syntax(RdfVersion::V12));
    let encoder = LineEncoder::preserving_blank_node_labels(
        RdfVersion::V12,
        limit(),
        4,
        Iri::parse_owned("urn:scope".to_owned()).unwrap(),
    );
    let mut writer = LineWriter::with_encoder(Vec::new(), encoder);
    let mut origins = Vec::new();
    while let Some(lent) = reader.lend_nquad().await.unwrap() {
        let origin = lent.datatype_origin();
        let quad = QuadView::from(lent.statement()).with_datatype_origin(origin);
        writer.stage_nquad(quad).unwrap();
        writer.write_staged().await.unwrap();
        origins.push(origin);
        assert_eq!(reader.datatype_origin(), origin);
    }
    assert_eq!(reader.datatype_origin(), None);
    assert_eq!(
        origins,
        cases.iter().map(|(_, origin)| *origin).collect::<Vec<_>>()
    );
    assert_eq!(
        String::from_utf8(writer.into_inner().unwrap()).unwrap(),
        lines
    );
}

#[tokio::test]
async fn owned_statements_have_the_same_answers() {
    let cases = cases();
    let lines: String = cases.iter().map(|(line, _)| format!("{line}\n")).collect();
    let syntax = syntax(RdfVersion::V12);
    let mut records = RecordReader::new(lines.as_bytes(), limit());
    for (line, origin) in &cases {
        assert!(syntax.next_nquad(&mut records).await.unwrap().is_some());
        assert_eq!(records.datatype_origin(), *origin, "{line}");
    }
    assert!(syntax.next_nquad(&mut records).await.unwrap().is_none());
    assert_eq!(records.datatype_origin(), None);
}

#[tokio::test]
async fn rdf11_values_and_triples_have_answers_too() {
    let lines = format!("<urn:s> <urn:p> \"a\"^^<{STRING}> .\n<urn:s> <urn:p> \"a\" .\n");
    for origins in [[WRITTEN, IMPLIED]] {
        let mut reader = LineReader::new(lines.as_bytes(), limit(), syntax(RdfVersion::V11));
        let first = reader.lend_rdf11_ntriple().await.unwrap().unwrap();
        assert_eq!(first.datatype_origin(), origins[0]);
        let second = reader.lend_rdf11_nquad().await.unwrap().unwrap();
        assert_eq!(second.datatype_origin(), origins[1]);
        let mut reader = LineReader::new(lines.as_bytes(), limit(), syntax(RdfVersion::V11));
        for origin in origins {
            assert_eq!(
                reader
                    .lend_ntriple()
                    .await
                    .unwrap()
                    .unwrap()
                    .datatype_origin(),
                origin
            );
        }
    }
}

#[tokio::test]
async fn a_failed_pull_has_no_answer() {
    let lines = format!("<urn:s> <urn:p> \"a\"^^<{STRING}> x\n");
    let mut reader = LineReader::new(lines.as_bytes(), limit(), syntax(RdfVersion::V12));
    assert!(reader.lend_ntriple().await.is_err());
    assert_eq!(reader.datatype_origin(), None);
}

/// Without a request, `xsd:string` is left out, also when a view states it.
#[test]
fn the_datatype_is_written_only_on_request() {
    let iri = |text| rdf_line_codec::IriView::parse(text).unwrap();
    let subject = rdf_line_codec::SubjectView::Iri(iri("urn:s"));
    let encoder = LineEncoder::new(RdfVersion::V12, limit(), 4);
    let line = |triple: TripleView<'_>| {
        let mut text = Vec::new();
        encoder.encode_ntriple(triple, &mut text).unwrap();
        String::from_utf8(text).unwrap()
    };
    let short = "<urn:s> <urn:p> \"a\" .\n";
    let full = format!("<urn:s> <urn:p> \"a\"^^<{STRING}> .\n");
    for literal in [
        LiteralView::string("a"),
        LiteralView::typed("a", iri(STRING)).unwrap(),
    ] {
        let triple = TripleView::new(subject, iri("urn:p"), ObjectView::Literal(literal));
        assert_eq!(line(triple), short);
        assert_eq!(line(triple.with_datatype_origin(IMPLIED)), short);
        assert_eq!(line(triple.with_datatype_origin(None)), short);
        assert_eq!(
            line(triple.with_datatype_origin(DatatypeOrigin::Written)),
            full
        );
        // A view inside another one keeps its own request.
        let inner = triple.with_datatype_origin(DatatypeOrigin::Written);
        let outer = TripleView::new(subject, iri("urn:p"), ObjectView::Triple((&inner).into()));
        assert!(line(outer).contains(STRING));
    }
    let tagged =
        LiteralView::language_tagged("a", rdf_line_codec::LanguageView::parse("en").unwrap());
    let tagged = TripleView::new(subject, iri("urn:p"), ObjectView::Literal(tagged));
    assert_eq!(
        line(tagged.with_datatype_origin(DatatypeOrigin::Written)),
        "<urn:s> <urn:p> \"a\"@en .\n"
    );
}
