//! N-Triples as a format for a program that takes any.
#![cfg(feature = "format")]

mod unreliable;

use std::{
    num::{NonZeroU64, NonZeroUsize},
    sync::Arc,
};

use iri_rfc3987::Iri;
use owl_structural_model::{
    DocumentLocation, DocumentSyntax, FormatError, FormatErrorKind, FormatInput, TripleFormat,
    TripleReader,
};
use rdf_line_codec::{LineError, NTriplesFormat};
use rdf_structural_model::{Subject, Triple};
use unreliable::Unreliable;

const SHOP: &str = "# a shop\n<urn:e:a> <urn:e:p> \"one\\u0021\" .\n\n_:b <urn:e:p> <urn:e:c> .\n";

fn location(iri: &str) -> DocumentLocation {
    DocumentLocation::new(Iri::parse(iri).expect("an IRI").into())
}

/// The triples of `text`, up to the first error.
async fn read(
    text: &str,
    location: &DocumentLocation,
    held_bytes: usize,
) -> (Vec<Triple>, Option<FormatError>) {
    let bytes: Arc<[u8]> = text.as_bytes().into();
    let mut input = FormatInput::new(bytes, location, DocumentSyntax::NTriples)
        .with_held_bytes(NonZeroUsize::new(held_bytes).expect("a size"));
    let mut reader = NTriplesFormat.triples(&mut input).await.unwrap();
    let mut triples = Vec::new();
    loop {
        match reader.next_triple().await {
            Ok(Some(triple)) => triples.push(triple),
            Ok(None) => {
                assert!(reader.passed_over().is_nothing());
                return (triples, None);
            }
            Err(error) => return (triples, Some(error)),
        }
    }
}

#[tokio::test]
async fn it_gives_the_triples_with_blank_nodes_of_this_document() {
    assert!(NTriplesFormat.reads(DocumentSyntax::NTriples));
    assert!(!NTriplesFormat.reads(DocumentSyntax::Turtle));
    let (here, error) = read(SHOP, &location("file:///shop"), 4096).await;
    assert!(error.is_none());
    assert_eq!(here.len(), 2);
    let (there, _) = read(SHOP, &location("file:///other"), 4096).await;
    assert_eq!(here[0], there[0]);
    assert!(matches!(here[1].subject(), Subject::BlankNode(_)));
    assert_ne!(here[1].subject(), there[1].subject());
}

#[tokio::test]
async fn an_error_has_its_line_and_the_error_of_the_codec() {
    // A named graph is an error here, and is not left out.
    let text = format!("{SHOP}<urn:e:a> <urn:e:p> <urn:e:c> <urn:e:graph> .\n");
    let (triples, error) = read(&text, &location("file:///shop"), 4096).await;
    let error = error.expect("an error");
    assert_eq!(triples.len(), 2);
    assert_eq!(error.kind(), FormatErrorKind::Decode);
    assert_eq!(error.position().map(|at| at.line()), NonZeroU64::new(5));
    assert!(error.cause().unwrap().is::<LineError>());
}

/// A valid line that is longer than a codec may hold is not a broken one.
#[tokio::test]
async fn a_line_beyond_the_held_bytes_is_an_error_of_that_kind() {
    let text = format!("{SHOP}<urn:e:a> <urn:e:p> \"{}\" .\n", "x".repeat(5000));
    let (triples, error) = read(&text, &location("file:///shop"), 4096).await;
    assert_eq!(triples.len(), 2);
    assert_eq!(error.expect("an error").kind(), FormatErrorKind::Limit);
}

/// A connection that breaks after two statements is not the fault of the
/// document.
#[tokio::test]
async fn a_source_that_fails_halfway_is_not_a_broken_document() {
    let location = location("file:///shop");
    let source = Unreliable {
        text: SHOP.to_owned(),
        whole: 0,
    };
    let mut input = FormatInput::new(source, &location, DocumentSyntax::NTriples);
    let mut reader = NTriplesFormat.triples(&mut input).await.unwrap();
    assert!(reader.next_triple().await.unwrap().is_some());
    assert!(reader.next_triple().await.unwrap().is_some());
    let error = reader.next_triple().await.unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Source, "{error}");
}
