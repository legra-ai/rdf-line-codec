//! Literal escaping by runs and records that outgrow the inline buffer.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_line_codec::{LineSyntax, LineWriter, RdfVersion, WriteError};
use rdf_structural_model::{Literal, Subject, Term, Triple};

fn limit(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

fn triple(lexical: &str) -> Triple {
    Triple::new(
        Subject::Iri(Iri::parse_owned("urn:s".into()).unwrap()),
        Iri::parse_owned("urn:p".into()).unwrap(),
        Term::Literal(Literal::string(lexical.to_owned())),
    )
}

async fn encode(lexical: &str, bytes: usize) -> Result<Vec<u8>, WriteError> {
    let mut writer = LineWriter::new(Vec::new(), RdfVersion::V12, limit(bytes), 0);
    writer.stage_ntriple(&triple(lexical))?;
    writer.flush().await?;
    writer.into_inner()
}

#[tokio::test]
async fn escapes_only_the_characters_that_need_it() {
    let lexical = "plain \"q\" \\ \n\r\t\u{8}\u{c}\u{1}\u{7f}\u{fffe}\u{ffff}\u{fffd}é tail";
    let output = encode(lexical, 256).await.unwrap();
    assert_eq!(
        String::from_utf8(output).unwrap(),
        "<urn:s> <urn:p> \"plain \\\"q\\\" \\\\ \\n\\r\\t\\b\\f\\u0001\\u007F\\uFFFE\\uFFFF\u{fffd}é tail\" .\n"
    );
}

#[tokio::test]
async fn long_records_spill_and_round_trip() {
    let lexical: String = (0..400).map(|index| format!("v{index}\"\n")).collect();
    let output = encode(&lexical, 1 << 16).await.unwrap();
    assert!(output.len() > 2048);
    let syntax = LineSyntax::new(
        Iri::parse_owned("urn:doc".into()).unwrap(),
        RdfVersion::V12,
        0,
    );
    let parsed = syntax
        .parse_ntriple(&output[..output.len() - 1])
        .unwrap()
        .unwrap();
    let Term::Literal(value) = parsed.object() else {
        panic!("expected a literal");
    };
    assert_eq!(value.lexical(), lexical);
}

#[tokio::test]
async fn records_past_the_limit_are_refused_inline_and_spilled() {
    let short = "x".repeat(40);
    let long = "x".repeat(700);
    for (lexical, bytes) in [(short.as_str(), 48), (long.as_str(), 720)] {
        assert!(matches!(
            encode(lexical, bytes).await,
            Err(WriteError::TooLong { .. })
        ));
    }
}
