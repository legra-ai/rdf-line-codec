use std::{num::NonZeroUsize, path::Path};

use iri_rfc3987::Iri;
use rdf_line_codec::{LineSyntax, LineWriter, RdfVersion, RecordReader};

async fn canonicalize(input: &[u8], quads: bool) -> Result<Vec<u8>, String> {
    let limit = NonZeroUsize::new(64 * 1024).unwrap();
    let mut reader = RecordReader::new(input, limit);
    let scope = Iri::parse_owned("urn:w3c:canonical".into()).unwrap();
    let syntax = LineSyntax::new(scope.clone(), RdfVersion::V12, 64);
    let mut writer =
        LineWriter::preserving_blank_node_labels(Vec::new(), RdfVersion::V12, limit, 64, scope);
    loop {
        let staged = if quads {
            let Some(quad) = syntax
                .next_nquad(&mut reader)
                .await
                .map_err(|e| e.to_string())?
            else {
                break;
            };
            writer.stage_nquad(&quad)
        } else {
            let Some(triple) = syntax
                .next_ntriple(&mut reader)
                .await
                .map_err(|e| e.to_string())?
            else {
                break;
            };
            writer.stage_ntriple(&triple)
        };
        staged.map_err(|e| e.to_string())?;
        writer.flush().await.map_err(|e| e.to_string())?;
    }
    writer.into_inner().map_err(|e| e.to_string())
}

#[tokio::test]
async fn pinned_rdf12_canonical_manifests_match_exact_bytes() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/w3c");
    let mut failures = Vec::new();
    for (kind, quads, expected_count) in [("triples", false, 41), ("quads", true, 41)] {
        let directory = fixtures.join(format!("rdf12-{kind}-canonical"));
        let cases = std::fs::read_to_string(directory.join("cases.tsv")).unwrap();
        assert_eq!(cases.lines().count(), expected_count);
        for row in cases.lines() {
            let [name, input, expected]: [&str; 3] =
                row.split('\t').collect::<Vec<_>>().try_into().unwrap();
            let input = std::fs::read(directory.join(input)).unwrap();
            let expected = std::fs::read(directory.join(expected)).unwrap();
            match canonicalize(&input, quads).await {
                Ok(actual) if actual == expected => {}
                Ok(actual) => failures.push(format!(
                    "{kind}/{name}: actual {:?}, expected {:?}",
                    String::from_utf8_lossy(&actual),
                    String::from_utf8_lossy(&expected)
                )),
                Err(error) => failures.push(format!("{kind}/{name}: {error}")),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
