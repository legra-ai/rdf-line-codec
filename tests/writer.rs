use std::{future::poll_fn, num::NonZeroUsize, task::Poll};

use iri_rfc3987::Iri;
use rdf_line_codec::{LineSyntax, LineWriter, RdfVersion, WriteError};
use rdf_structural_model::{GraphName, Subject};
use tokio::io::{AsyncReadExt, duplex};

fn syntax(version: RdfVersion) -> LineSyntax {
    LineSyntax::new(Iri::parse_owned("urn:doc".into()).unwrap(), version, 2)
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
    let mut writer = LineWriter::new(source, RdfVersion::V11, limit(128), 0);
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
    let mut writer = LineWriter::new(Vec::new(), RdfVersion::V12, limit(256), 2);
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
    let mut writer = LineWriter::new(Vec::new(), RdfVersion::V11, limit(128), 2);
    assert!(matches!(
        writer.stage_ntriple(&triple),
        Err(WriteError::Version)
    ));
    assert!(writer.into_inner().unwrap().is_empty());
    let mut writer = LineWriter::new(Vec::new(), RdfVersion::V12, limit(8), 2);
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
    let mut writer = LineWriter::new(source, RdfVersion::V11, limit(128), 0);
    writer.stage_ntriple(&triple).unwrap();
    assert!(matches!(writer.flush().await, Err(WriteError::Io(_))));
    assert!(matches!(
        writer.stage_ntriple(&triple),
        Err(WriteError::Stopped)
    ));
}

#[tokio::test]
async fn rdf12_writer_canonicalizes_literal_escapes_and_language_case() {
    let syntax = syntax(RdfVersion::V12);
    let mut writer = LineWriter::new(Vec::new(), RdfVersion::V12, limit(512), 2);
    let triple = syntax
        .parse_ntriple(
            r#"<urn:s> <urn:p> "\u0000\u0007\u0008\u000B\u000C\u001F\u007F\uFFFEé"@EN-GB ."#
                .as_bytes(),
        )
        .unwrap()
        .unwrap();
    writer.stage_ntriple(&triple).unwrap();
    writer.flush().await.unwrap();
    let quad = syntax
        .parse_nquad(br#"<urn:s> <urn:p> "chat"@EN-GB--ltr <urn:g> ."#)
        .unwrap()
        .unwrap();
    writer.stage_nquad(&quad).unwrap();
    writer.flush().await.unwrap();
    let output = String::from_utf8(writer.into_inner().unwrap()).unwrap();
    assert_eq!(
        output,
        concat!(
            r#"<urn:s> <urn:p> "\u0000\u0007\b\u000B\f\u001F\u007F\uFFFEé"@en-gb ."#,
            "\n",
            r#"<urn:s> <urn:p> "chat"@en-gb--ltr <urn:g> ."#,
            "\n",
        )
    );
}

#[tokio::test]
async fn selected_w3c_rdf12_literal_outputs_match_canonical_bytes() {
    macro_rules! fixture {
        ($stem:literal) => {
            (
                include_bytes!(concat!(
                    "fixtures/w3c/rdf12-canonical-literals/",
                    $stem,
                    ".nq"
                ))
                .as_slice(),
                include_bytes!(concat!(
                    "fixtures/w3c/rdf12-canonical-literals/",
                    $stem,
                    "-c14n.nq"
                ))
                .as_slice(),
            )
        };
    }
    let syntax = syntax(RdfVersion::V12);
    for (input, expected) in [
        fixture!("literal_all_controls"),
        fixture!("dirlangtagged_string"),
        fixture!("literal_with_UTF8_boundaries"),
    ] {
        let quad = syntax.parse_nquad(input.trim_ascii_end()).unwrap().unwrap();
        let mut writer = LineWriter::new(Vec::new(), RdfVersion::V12, limit(expected.len()), 2);
        writer.stage_nquad(&quad).unwrap();
        writer.flush().await.unwrap();
        assert_eq!(writer.into_inner().unwrap(), expected);
    }
}

#[tokio::test]
async fn preserving_labels_rejects_foreign_scopes_and_invalid_labels_before_output() {
    use rdf_structural_model::{BlankNodeId, Triple};

    let scope = Iri::parse_owned("urn:doc".to_owned()).unwrap();
    let foreign = Iri::parse_owned("urn:foreign".to_owned()).unwrap();
    let predicate = Iri::parse_owned("urn:p".to_owned()).unwrap();
    let parsed = syntax(RdfVersion::V12)
        .parse_ntriple("_:é.a <urn:p> <urn:o> .".as_bytes())
        .unwrap()
        .unwrap();
    let mut writer = LineWriter::preserving_blank_node_labels(
        Vec::new(),
        RdfVersion::V12,
        limit(256),
        0,
        scope.clone(),
    );

    let foreign_triple = Triple::new(
        Subject::BlankNode(BlankNodeId::try_new(foreign, "é.a".to_owned()).unwrap()),
        predicate.clone(),
        parsed.object().clone(),
    );
    assert!(matches!(
        writer.stage_ntriple(&foreign_triple),
        Err(WriteError::BlankNodeScope)
    ));
    for label in ["bad.", "has space", "-bad"] {
        let invalid_triple = Triple::new(
            Subject::BlankNode(BlankNodeId::try_new(scope.clone(), label.to_owned()).unwrap()),
            predicate.clone(),
            parsed.object().clone(),
        );
        assert!(matches!(
            writer.stage_ntriple(&invalid_triple),
            Err(WriteError::BlankNodeLabel)
        ));
    }
    writer.stage_ntriple(&parsed).unwrap();
    writer.flush().await.unwrap();
    assert_eq!(
        writer.into_inner().unwrap(),
        "_:é.a <urn:p> <urn:o> .\n".as_bytes()
    );
}

#[tokio::test]
async fn rdf11_canonical_ntriples_emits_literal_tab_without_escaping() {
    let syntax = syntax(RdfVersion::V11);
    let triple = syntax
        .parse_ntriple(r#"<urn:s> <urn:p> "\t\b\f\r\n\"\\é"@EN ."#.as_bytes())
        .unwrap()
        .unwrap();
    let expected = "<urn:s> <urn:p> \"\t\u{8}\u{c}\\r\\n\\\"\\\\é\"@EN .\n";
    let mut writer = LineWriter::new(Vec::new(), RdfVersion::V11, limit(expected.len()), 0);
    writer.stage_ntriple(&triple).unwrap();
    writer.flush().await.unwrap();
    let output = writer.into_inner().unwrap();
    assert_eq!(output, expected.as_bytes());
    assert_eq!(
        syntax.parse_ntriple(output.trim_ascii_end()).unwrap(),
        Some(triple)
    );
}

#[tokio::test]
async fn nquads_and_rdf12_ntriples_keep_escaped_tabs() {
    let quad = syntax(RdfVersion::V11)
        .parse_nquad(br#"<urn:s> <urn:p> "a\tb" ."#)
        .unwrap()
        .unwrap();
    let expected = b"<urn:s> <urn:p> \"a\\tb\" .\n";
    for (version, nquads) in [(RdfVersion::V11, true), (RdfVersion::V12, false)] {
        let mut writer = LineWriter::new(Vec::new(), version, limit(expected.len()), 0);
        if nquads {
            writer.stage_nquad(&quad).unwrap();
        } else {
            writer.stage_ntriple(quad.triple()).unwrap();
        }
        writer.flush().await.unwrap();
        assert_eq!(writer.into_inner().unwrap(), expected);
    }
}

#[tokio::test]
async fn writes_rdf12_version_announcements_as_bounded_records() {
    use rdf_line_codec::VersionAnnouncement;

    let syntax = syntax(RdfVersion::V12);
    for (hint, line) in [
        (VersionAnnouncement::V11, b"VERSION \"1.1\"\n".as_slice()),
        (
            VersionAnnouncement::V12Basic,
            b"VERSION \"1.2-basic\"\n".as_slice(),
        ),
        (VersionAnnouncement::V12, b"VERSION \"1.2\"\n".as_slice()),
    ] {
        let mut exact = LineWriter::new(Vec::new(), RdfVersion::V12, limit(line.len()), 0);
        exact.stage_version_announcement(hint).unwrap();
        assert!(matches!(
            exact.stage_version_announcement(hint),
            Err(WriteError::PendingRecord)
        ));
        exact.flush().await.unwrap();
        let written = exact.into_inner().unwrap();
        assert_eq!(written, line);
        assert_eq!(
            syntax
                .parse_version_announcement(&written[..written.len() - 1])
                .unwrap(),
            Some(hint)
        );

        let mut short = LineWriter::new(Vec::new(), RdfVersion::V12, limit(line.len() - 1), 0);
        assert!(matches!(
            short.stage_version_announcement(hint),
            Err(WriteError::TooLong { limit }) if limit + 1 == line.len()
        ));
        assert!(short.into_inner().unwrap().is_empty());

        let mut legacy = LineWriter::new(Vec::new(), RdfVersion::V11, limit(line.len()), 0);
        assert!(matches!(
            legacy.stage_version_announcement(hint),
            Err(WriteError::Version)
        ));
        assert!(legacy.into_inner().unwrap().is_empty());
    }
}

#[tokio::test]
async fn native_rdf11_writer_preserves_opaque_datatype_over_resumed_flush() {
    let (mut sink, source) = duplex(3);
    let syntax = syntax(RdfVersion::V11);
    let line =
        b"<urn:s> <urn:p> \"a\tb\"^^<http://www.w3.org/1999/02/22-rdf-syntax-ns#dirLangString> .\n";
    let triple = syntax
        .parse_rdf11_ntriple(&line[..line.len() - 1])
        .unwrap()
        .unwrap();
    let mut writer = LineWriter::new(source, RdfVersion::V11, limit(line.len()), 0);
    writer.stage_rdf11_ntriple(&triple).unwrap();
    {
        let mut flush = std::pin::pin!(writer.flush());
        poll_fn(|cx| {
            assert!(flush.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
    }
    assert!(matches!(
        writer.stage_rdf11_ntriple(&triple),
        Err(WriteError::PendingRecord)
    ));
    let mut output = vec![0; line.len()];
    let (flushed, read) = tokio::join!(writer.flush(), sink.read_exact(&mut output));
    flushed.unwrap();
    read.unwrap();
    assert_eq!(output, line);
    assert_eq!(
        syntax
            .parse_rdf11_ntriple(&output[..output.len() - 1])
            .unwrap(),
        Some(triple),
    );
}

#[tokio::test]
async fn native_rdf11_quad_writer_checks_version_limits_and_graph_identity() {
    let line = b"_:g <urn:p> \"a\\tb\"^^<http://www.w3.org/1999/02/22-rdf-syntax-ns#dirLangString> _:g .\n";
    let syntax = syntax(RdfVersion::V11);
    let quad = syntax
        .parse_rdf11_nquad(&line[..line.len() - 1])
        .unwrap()
        .unwrap();
    let scope = Iri::parse_owned("urn:doc".into()).unwrap();
    let mut writer = LineWriter::preserving_blank_node_labels(
        Vec::new(),
        RdfVersion::V11,
        limit(line.len()),
        0,
        scope.clone(),
    );
    writer.stage_rdf11_nquad(&quad).unwrap();
    writer.flush().await.unwrap();
    assert_eq!(writer.into_inner().unwrap(), line);

    let mut short = LineWriter::preserving_blank_node_labels(
        Vec::new(),
        RdfVersion::V11,
        limit(line.len() - 1),
        0,
        scope,
    );
    assert!(matches!(
        short.stage_rdf11_nquad(&quad),
        Err(WriteError::TooLong { .. })
    ));
    assert!(short.into_inner().unwrap().is_empty());
    let mut wrong = LineWriter::new(Vec::new(), RdfVersion::V12, limit(line.len()), 0);
    assert!(matches!(
        wrong.stage_rdf11_nquad(&quad),
        Err(WriteError::Version)
    ));
    assert!(wrong.into_inner().unwrap().is_empty());
}
