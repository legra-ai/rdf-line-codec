use iri_rfc3987::Iri;
use rdf_line_codec::{LineError, LineSyntax, LineWriter, RdfVersion, WriteError};
use std::num::NonZeroUsize;

fn record(depth: usize) -> String {
    let mut object = "<urn:leaf>".to_owned();
    for _ in 0..depth {
        object = format!("<<( <urn:s> <urn:p> {object} )>>");
    }
    format!("<urn:root> <urn:claims> {object} .")
}

#[tokio::test]
async fn caller_budget_above_thirty_two_round_trips_without_recursive_traversal() {
    for depth in [40, 64, 128] {
        let syntax = LineSyntax::new(
            Iri::parse_owned("urn:input".to_owned()).unwrap(),
            RdfVersion::V12,
            depth,
        );
        let triple = syntax
            .parse_ntriple(record(depth).as_bytes())
            .unwrap()
            .unwrap();
        let mut writer = LineWriter::new(
            Vec::new(),
            RdfVersion::V12,
            NonZeroUsize::new(16 * 1024).unwrap(),
            depth,
        );
        writer.stage_ntriple(&triple).unwrap();
        writer.flush().await.unwrap();
        let output = writer.into_inner().unwrap();
        assert_eq!(
            syntax.parse_ntriple(output.trim_ascii_end()).unwrap(),
            Some(triple)
        );
    }
}

#[tokio::test]
async fn the_actual_caller_depth_is_enforced_before_delivery() {
    let syntax = LineSyntax::new(
        Iri::parse_owned("urn:input".to_owned()).unwrap(),
        RdfVersion::V12,
        64,
    );
    assert!(matches!(
        syntax.parse_ntriple(record(65).as_bytes()),
        Err(LineError::NestingLimit { limit: 64 })
    ));
    let triple = syntax
        .parse_ntriple(record(40).as_bytes())
        .unwrap()
        .unwrap();
    let mut writer = LineWriter::new(
        Vec::new(),
        RdfVersion::V12,
        NonZeroUsize::new(16 * 1024).unwrap(),
        39,
    );
    assert!(matches!(
        writer.stage_ntriple(&triple),
        Err(WriteError::NestingLimit { limit: 39 })
    ));
    writer.flush().await.unwrap();
    assert!(writer.into_inner().unwrap().is_empty());
}
