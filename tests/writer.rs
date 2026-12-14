use std::{future::poll_fn, num::NonZeroUsize, task::Poll};

use iri_rfc3987::Iri;
use rdf_line_codec::{LineSyntax, LineWriter, RdfVersion, WriteError};
use rdf_structural_model::{GraphName, Subject};
use tokio::io::{AsyncReadExt, duplex};

fn syntax(version: RdfVersion) -> LineSyntax {
    LineSyntax::new(Iri::parse_owned("urn:doc".into()).unwrap(), version, 2).unwrap()
}

fn limit(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

#[tokio::test]
async fn pending_short_write_resumes_without_duplicating_prefix() {
    let (mut sink, source) = duplex(3);
    let syntax = syntax(RdfVersion::V11);
    let line = b"<urn:s> <urn:p> <urn:o> .\n";
    let triple = syntax
        .parse_ntriple(&line[..line.len() - 1])
        .unwrap()
        .unwrap();
    let mut writer = LineWriter::new(source, RdfVersion::V11, limit(128), 0).unwrap();
    writer.stage_ntriple(&triple).unwrap();
    {
        let mut flush = std::pin::pin!(writer.flush());
        poll_fn(|cx| {
            assert!(flush.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
    }
    assert!(matches!(
        writer.stage_ntriple(&triple),
        Err(WriteError::PendingRecord)
    ));
    let mut output = vec![0; line.len()];
    let (flushed, read) = tokio::join!(writer.flush(), sink.read_exact(&mut output));
    flushed.unwrap();
    read.unwrap();
    assert_eq!(output, line);
}

#[tokio::test]
async fn preserves_graph_blank_identity_and_escaped_literal_round_trip() {
    let syntax = syntax(RdfVersion::V12);
    let quad = syntax
        .parse_nquad(br#"_:g <urn:p> "line\n2"@en--rtl _:g ."#)
        .unwrap()
        .unwrap();
    let mut writer = LineWriter::new(Vec::new(), RdfVersion::V12, limit(256), 2).unwrap();
    writer.stage_nquad(&quad).unwrap();
    writer.flush().await.unwrap();
    let bytes = writer.into_inner().unwrap();
    let parsed = syntax
        .parse_nquad(&bytes[..bytes.len() - 1])
        .unwrap()
        .unwrap();
    let GraphName::BlankNode(graph) = parsed.graph() else {
        panic!("graph blank missing");
    };
    let Subject::BlankNode(subject) = parsed.triple().subject() else {
        panic!("subject blank missing");
    };
    assert_eq!(graph, subject);
    assert_eq!(parsed.triple().object(), quad.triple().object());
}

#[test]
fn rejects_record_limit_and_wrong_version_before_output() {
    let triple = syntax(RdfVersion::V12)
        .parse_ntriple(b"<urn:s> <urn:p> <<( <urn:a> <urn:b> <urn:c> )>> .")
        .unwrap()
        .unwrap();
    let mut writer = LineWriter::new(Vec::new(), RdfVersion::V11, limit(128), 2).unwrap();
    assert!(matches!(
        writer.stage_ntriple(&triple),
        Err(WriteError::Version)
    ));
    assert!(writer.into_inner().unwrap().is_empty());
    let mut writer = LineWriter::new(Vec::new(), RdfVersion::V12, limit(8), 2).unwrap();
    assert!(matches!(
        writer.stage_ntriple(&triple),
        Err(WriteError::TooLong { limit: 8 })
    ));
    assert!(writer.into_inner().unwrap().is_empty());
}

#[tokio::test]
async fn io_failure_is_terminal() {
    let (sink, source) = duplex(3);
    drop(sink);
    let triple = syntax(RdfVersion::V11)
        .parse_ntriple(b"<urn:s> <urn:p> <urn:o> .")
        .unwrap()
        .unwrap();
    let mut writer = LineWriter::new(source, RdfVersion::V11, limit(128), 0).unwrap();
    writer.stage_ntriple(&triple).unwrap();
    assert!(matches!(writer.flush().await, Err(WriteError::Io(_))));
    assert!(matches!(
        writer.stage_ntriple(&triple),
        Err(WriteError::Stopped)
    ));
}
