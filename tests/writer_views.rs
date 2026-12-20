//! Borrowed statements are written as their owned counterparts are.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_line_codec::{
    BlankNodeView, GraphView, IriView, LanguageView, LineEncoder, LineReader, LineSyntax,
    LineWriter, LiteralView, ObjectView, QuadView, RdfVersion, SubjectView, TripleView, WriteError,
};
use rdf_structural_model::{BaseDirection, ModelError, RDF_DIR_LANG_STRING, RDF_LANG_STRING};

const DOCUMENT: &str = concat!(
    "<urn:s> <urn:p> <urn:o> .\n",
    "_:s <urn:p> _:o _:g .\n",
    "<urn:s> <urn:p> \"a \\\"quote\\\"\\n\\t\\u0001\" <urn:g> .\n",
    "<urn:s> <urn:p> \"1\"^^<http://www.w3.org/2001/XMLSchema#integer> <urn:g> .\n",
    "<urn:s> <urn:p> \"chat\"@fr-ca .\n",
    "<urn:s> <urn:p> \"chat\"@he--rtl .\n",
    "<urn:s> <urn:p> <<( _:s <urn:q> <<( <urn:a> <urn:b> \"c\" )>> )>> <urn:g> .\n",
);

fn limit(bytes: usize) -> NonZeroUsize {
    NonZeroUsize::new(bytes).unwrap()
}

fn scope() -> Iri<String> {
    Iri::parse_owned("urn:doc".into()).unwrap()
}

fn syntax() -> LineSyntax {
    LineSyntax::new(scope(), RdfVersion::V12, 2)
}

fn encoder(version: RdfVersion) -> LineEncoder {
    LineEncoder::preserving_blank_node_labels(version, limit(256), 2, scope())
}

fn iri(text: &str) -> IriView<'_> {
    IriView::parse(text).unwrap()
}

fn with_object(object: ObjectView<'_>) -> TripleView<'_> {
    TripleView::new(SubjectView::Iri(iri("urn:s")), iri("urn:p"), object)
}

#[test]
fn views_owned_and_lent_statements_encode_alike() {
    let encoder = encoder(RdfVersion::V12);
    let (graph, datatype) = (iri("urn:g"), "http://www.w3.org/2001/XMLSchema#integer");
    let blank = |label| BlankNodeView::try_new(iri("urn:doc"), label).unwrap();
    let innermost = TripleView::new(
        SubjectView::Iri(iri("urn:a")),
        iri("urn:b"),
        ObjectView::Literal(LiteralView::string("c")),
    );
    let inner = TripleView::new(
        SubjectView::BlankNode(blank("s")),
        iri("urn:q"),
        ObjectView::Triple((&innermost).into()),
    );
    let literal = ObjectView::Literal;
    let french = LanguageView::parse("fr-CA").unwrap();
    let hebrew = LanguageView::parse("he").unwrap();
    let views = [
        QuadView::new(
            with_object(ObjectView::Iri(iri("urn:o"))),
            GraphView::Default,
        ),
        QuadView::new(
            TripleView::new(
                SubjectView::BlankNode(blank("s")),
                iri("urn:p"),
                ObjectView::BlankNode(blank("o")),
            ),
            GraphView::BlankNode(blank("g")),
        ),
        QuadView::new(
            with_object(literal(LiteralView::string("a \"quote\"\n\t\u{1}"))),
            GraphView::Iri(graph),
        ),
        QuadView::new(
            with_object(literal(LiteralView::typed("1", iri(datatype)).unwrap())),
            GraphView::Iri(graph),
        ),
        QuadView::new(
            with_object(literal(LiteralView::language_tagged("chat", french))),
            GraphView::Default,
        ),
        QuadView::new(
            with_object(literal(LiteralView::directional(
                "chat",
                hebrew,
                BaseDirection::Rtl,
            ))),
            GraphView::Default,
        ),
        QuadView::new(
            with_object(ObjectView::Triple((&inner).into())),
            GraphView::Iri(graph),
        ),
    ];
    let mut viewed = Vec::new();
    for view in views {
        encoder.encode_nquad(view, &mut viewed).unwrap();
    }
    assert_eq!(String::from_utf8(viewed).unwrap(), DOCUMENT);

    let mut owned = Vec::new();
    for line in DOCUMENT.lines() {
        let quad = syntax().parse_nquad(line.as_bytes()).unwrap().unwrap();
        encoder.encode_nquad(&quad, &mut owned).unwrap();
    }
    assert_eq!(String::from_utf8(owned).unwrap(), DOCUMENT);
}

#[tokio::test]
async fn statements_lent_by_the_reader_are_written_without_copying_them() {
    let mut reader = LineReader::new(DOCUMENT.as_bytes(), limit(256), syntax());
    let mut writer = LineWriter::with_encoder(Vec::new(), encoder(RdfVersion::V12));
    while let Some(quad) = reader.next_nquad().await.unwrap() {
        writer.stage_nquad(&quad).unwrap();
        writer.write_staged().await.unwrap();
    }
    let output = writer.into_inner().unwrap();
    assert_eq!(String::from_utf8(output).unwrap(), DOCUMENT);
}

#[test]
fn views_do_not_lose_validation() {
    assert!(IriView::parse("http://example.org/a b").is_err());
    assert!(IriView::parse("relative").is_err());
    assert!(LanguageView::parse("not a tag").is_err());
    assert_eq!(
        BlankNodeView::try_new(iri("urn:doc"), ""),
        Err(ModelError::EmptyBlankNode)
    );
    assert_eq!(
        LiteralView::typed("x", iri(RDF_LANG_STRING)),
        Err(ModelError::InconsistentLiteralFacets)
    );
}

#[test]
fn rdf12_refuses_a_directional_datatype_without_a_direction() {
    let literal = LiteralView::typed("x", iri(RDF_DIR_LANG_STRING)).unwrap();
    let triple = with_object(ObjectView::Literal(literal));
    let mut lines = Vec::new();
    assert!(matches!(
        encoder(RdfVersion::V12).encode_ntriple(triple, &mut lines),
        Err(WriteError::Version)
    ));
    assert!(lines.is_empty());
    encoder(RdfVersion::V11)
        .encode_ntriple(triple, &mut lines)
        .unwrap();
    assert!(!lines.is_empty());
}

#[test]
fn a_refused_statement_leaves_the_collected_lines_alone() {
    let encoder = encoder(RdfVersion::V12);
    let mut lines = Vec::new();
    let short = with_object(ObjectView::Iri(iri("urn:o")));
    encoder.encode_ntriple(short, &mut lines).unwrap();
    let long = "x".repeat(256);
    let long = with_object(ObjectView::Literal(LiteralView::string(&long)));
    assert!(matches!(
        encoder.encode_ntriple(long, &mut lines),
        Err(WriteError::TooLong { limit: 256 })
    ));
    encoder.encode_ntriple(short, &mut lines).unwrap();
    assert_eq!(lines, b"<urn:s> <urn:p> <urn:o> .\n".repeat(2));
}

#[test]
fn every_text_length_is_copied_whole() {
    let encoder = LineEncoder::new(RdfVersion::V12, limit(4096), 0);
    let text: String = ('a'..='z').cycle().take(700).collect();
    let (mut lines, mut expected) = (Vec::new(), String::new());
    for length in 0..text.len() {
        let subject = format!("urn:{}", &text[..length]);
        let lexical = &text[..length];
        let triple = TripleView::new(
            SubjectView::Iri(iri(&subject)),
            iri("urn:p"),
            ObjectView::Literal(LiteralView::string(lexical)),
        );
        encoder.encode_ntriple(triple, &mut lines).unwrap();
        expected.push_str(&format!("<{subject}> <urn:p> \"{lexical}\" .\n"));
    }
    assert!(String::from_utf8(lines).unwrap() == expected);
}
