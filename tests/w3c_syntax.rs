use std::{num::NonZeroUsize, path::Path};

use iri_rfc3987::Iri;
use rdf_line_codec::{LineError, LineSyntax, RdfVersion, RecordReader};

async fn parse(bytes: &[u8], version: RdfVersion, quads: bool) -> Result<(), LineError> {
    let syntax = LineSyntax::new(
        Iri::parse_owned("urn:w3c-case".into()).unwrap(),
        version,
        32,
    );
    let mut reader = RecordReader::new(bytes, NonZeroUsize::new(1 << 20).unwrap());
    match (version, quads) {
        (RdfVersion::V11, false) => {
            while syntax.next_rdf11_ntriple(&mut reader).await?.is_some() {}
        }
        (RdfVersion::V11, true) => while syntax.next_rdf11_nquad(&mut reader).await?.is_some() {},
        (RdfVersion::V12, false) => while syntax.next_ntriple(&mut reader).await?.is_some() {},
        (RdfVersion::V12, true) => while syntax.next_nquad(&mut reader).await?.is_some() {},
    }
    Ok(())
}

#[tokio::test]
async fn pinned_w3c_syntax_manifests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/w3c");
    let mut failures = Vec::new();
    for (partition, version, quads, expected_count) in [
        ("rdf11-triples", RdfVersion::V11, false, 70),
        ("rdf11-quads", RdfVersion::V11, true, 87),
        ("rdf12-triples", RdfVersion::V12, false, 34),
        ("rdf12-quads", RdfVersion::V12, true, 31),
    ] {
        let directory = root.join(partition);
        assert!(directory.join("manifest.ttl").is_file(), "{partition}");
        let cases = std::fs::read_to_string(directory.join("cases.tsv")).unwrap();
        assert_eq!(cases.lines().count(), expected_count, "{partition}");
        for row in cases.lines() {
            let (expected, name) = row.split_once('\t').unwrap();
            let bytes = std::fs::read(directory.join(name)).unwrap();
            let result = parse(&bytes, version, quads).await;
            let passed = match expected {
                "Positive" => result.is_ok(),
                "Negative" => matches!(result, Err(LineError::Syntax(_))),
                _ => panic!("unknown expectation {expected}"),
            };
            if !passed {
                failures.push(format!(
                    "{partition}/{name}: expected {expected}, got {result:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn positive_w3c_documents_round_trip_through_writer() {
    use rdf_line_codec::LineWriter;
    use rdf_structural_model::{BlankNodeId, GraphName, Subject, Term, Triple};
    use std::collections::HashMap;

    #[derive(Default)]
    struct Renaming {
        forward: HashMap<BlankNodeId, BlankNodeId>,
        reverse: HashMap<BlankNodeId, BlankNodeId>,
    }
    impl Renaming {
        fn blank(&mut self, a: &BlankNodeId, b: &BlankNodeId) {
            assert_eq!(
                self.forward.entry(a.clone()).or_insert_with(|| b.clone()),
                b
            );
            assert_eq!(
                self.reverse.entry(b.clone()).or_insert_with(|| a.clone()),
                a
            );
        }
        fn graph(&mut self, a: &GraphName, b: &GraphName) {
            match (a, b) {
                (GraphName::BlankNode(a), GraphName::BlankNode(b)) => self.blank(a, b),
                _ => assert_eq!(a, b),
            }
        }
        fn triple(&mut self, a: &Triple, b: &Triple) {
            match (a.subject(), b.subject()) {
                (Subject::BlankNode(a), Subject::BlankNode(b)) => self.blank(a, b),
                (a, b) => assert_eq!(a, b),
            }
            assert_eq!(a.predicate(), b.predicate());
            match (a.object(), b.object()) {
                (Term::BlankNode(a), Term::BlankNode(b)) => self.blank(a, b),
                (Term::Triple(a), Term::Triple(b)) => self.triple(a, b),
                (a, b) => assert_eq!(a, b),
            }
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/w3c");
    let limit = NonZeroUsize::new(1 << 20).unwrap();
    let mut passed = 0;
    for (partition, version, quads) in [
        ("rdf11-triples", RdfVersion::V11, false),
        ("rdf11-quads", RdfVersion::V11, true),
        ("rdf12-triples", RdfVersion::V12, false),
        ("rdf12-quads", RdfVersion::V12, true),
    ] {
        let directory = root.join(partition);
        let cases = std::fs::read_to_string(directory.join("cases.tsv")).unwrap();
        for row in cases
            .lines()
            .filter_map(|row| row.strip_prefix("Positive\t"))
        {
            let source = std::fs::read(directory.join(row)).unwrap();
            let src = LineSyntax::new(Iri::parse_owned("urn:source".into()).unwrap(), version, 32);
            let dst = LineSyntax::new(Iri::parse_owned("urn:output".into()).unwrap(), version, 32);
            let mut records = RecordReader::new(source.as_slice(), limit);
            let mut writer = LineWriter::new(Vec::new(), version, limit, 32);
            let mut expected = Vec::new();
            if quads {
                while let Some(quad) = src.next_nquad(&mut records).await.unwrap() {
                    writer.stage_nquad(&quad).unwrap();
                    writer.flush().await.unwrap();
                    expected.push(quad);
                }
            } else {
                while let Some(triple) = src.next_ntriple(&mut records).await.unwrap() {
                    writer.stage_ntriple(&triple).unwrap();
                    writer.flush().await.unwrap();
                    expected.push(rdf_structural_model::Quad::new(triple, GraphName::Default));
                }
            }
            let bytes = writer.into_inner().unwrap();
            let mut actual = RecordReader::new(bytes.as_slice(), limit);
            let mut renaming = Renaming::default();
            for quad in expected {
                if quads {
                    let parsed = dst.next_nquad(&mut actual).await.unwrap().unwrap();
                    renaming.graph(quad.graph(), parsed.graph());
                    renaming.triple(quad.triple(), parsed.triple());
                } else {
                    let parsed = dst.next_ntriple(&mut actual).await.unwrap().unwrap();
                    renaming.triple(quad.triple(), &parsed);
                }
            }
            assert!(
                actual.next_record().await.unwrap().is_none(),
                "{partition}/{row}"
            );
            passed += 1;
        }
    }
    assert_eq!(passed, 109);
    println!("{passed} positive round trips");
}

#[tokio::test]
async fn positive_rdf11_documents_round_trip_through_native_writer() {
    use rdf_line_codec::LineWriter;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/w3c");
    let limit = NonZeroUsize::new(1 << 20).unwrap();
    let scope = Iri::parse_owned("urn:w3c-native".into()).unwrap();
    let syntax = LineSyntax::new(scope.clone(), RdfVersion::V11, 0);
    for (partition, quads, expected) in [("rdf11-triples", false, 41), ("rdf11-quads", true, 53)] {
        let directory = root.join(partition);
        let cases = std::fs::read_to_string(directory.join("cases.tsv")).unwrap();
        let mut passed = 0;
        for row in cases
            .lines()
            .filter_map(|row| row.strip_prefix("Positive\t"))
        {
            let source = std::fs::read(directory.join(row)).unwrap();
            let mut records = RecordReader::new(source.as_slice(), limit);
            let mut writer = LineWriter::preserving_blank_node_labels(
                Vec::new(),
                RdfVersion::V11,
                limit,
                0,
                scope.clone(),
            );
            if quads {
                let mut expected = Vec::new();
                while let Some(quad) = syntax.next_rdf11_nquad(&mut records).await.unwrap() {
                    writer.stage_rdf11_nquad(&quad).unwrap();
                    writer.flush().await.unwrap();
                    expected.push(quad);
                }
                let output = writer.into_inner().unwrap();
                let mut actual = RecordReader::new(output.as_slice(), limit);
                for quad in expected {
                    assert_eq!(
                        syntax.next_rdf11_nquad(&mut actual).await.unwrap(),
                        Some(quad),
                        "{row}"
                    );
                }
                assert!(
                    syntax
                        .next_rdf11_nquad(&mut actual)
                        .await
                        .unwrap()
                        .is_none()
                );
            } else {
                let mut expected = Vec::new();
                while let Some(triple) = syntax.next_rdf11_ntriple(&mut records).await.unwrap() {
                    writer.stage_rdf11_ntriple(&triple).unwrap();
                    writer.flush().await.unwrap();
                    expected.push(triple);
                }
                let output = writer.into_inner().unwrap();
                let mut actual = RecordReader::new(output.as_slice(), limit);
                for triple in expected {
                    assert_eq!(
                        syntax.next_rdf11_ntriple(&mut actual).await.unwrap(),
                        Some(triple),
                        "{row}"
                    );
                }
                assert!(
                    syntax
                        .next_rdf11_ntriple(&mut actual)
                        .await
                        .unwrap()
                        .is_none()
                );
            }
            passed += 1;
        }
        assert_eq!(passed, expected, "{partition}");
    }
}
