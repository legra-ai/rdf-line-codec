//! Readers added from the 2026-12-18 competitor survey: oxixml-turtle,
//! the rdf-reader-* async readers and purrdf-rdf.

use std::io::Cursor;

use futures_util::StreamExt;
use rdf_reader_nquads::NquadsReader;
use rdf_reader_ntriples::NtriplesReader;

use crate::subjects::Format;

/// oxixml-turtle 0.1, an oxttl API clone over its own model.
pub struct Oxixml;

impl Oxixml {
    pub fn read(format: Format, text: &str) -> usize {
        match format {
            Format::NTriples => oxixml_turtle::NTriplesParser::new()
                .for_slice(text)
                .inspect(|triple| assert!(triple.is_ok(), "oxixml-turtle reads"))
                .count(),
            Format::NQuads | Format::Cells => oxixml_turtle::NQuadsParser::new()
                .for_slice(text)
                .inspect(|quad| assert!(quad.is_ok(), "oxixml-turtle reads"))
                .count(),
        }
    }
}

/// rdf-reader-ntriples / rdf-reader-nquads 0.5 (RDF.rs), async streams.
pub struct RdfReader;

impl RdfReader {
    pub fn read(format: Format, text: &str) -> usize {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let input = Cursor::new(text.as_bytes().to_vec());
        runtime.block_on(async {
            match format {
                Format::NTriples => {
                    NtriplesReader::from(input)
                        .into_stream()
                        .inspect(|item| assert!(item.is_ok(), "rdf-reader-ntriples reads"))
                        .count()
                        .await
                }
                Format::NQuads | Format::Cells => {
                    NquadsReader::from(input)
                        .into_stream()
                        .inspect(|item| assert!(item.is_ok(), "rdf-reader-nquads reads"))
                        .count()
                        .await
                }
            }
        })
    }
}

/// purrdf-rdf 5.1: parses into a resident dataset.
pub struct Purrdf;

impl Purrdf {
    pub fn read(format: Format, text: &str) -> usize {
        let media_type = match format {
            Format::NTriples => "application/n-triples",
            Format::NQuads | Format::Cells => "application/n-quads",
        };
        let dataset = purrdf_rdf::parse_dataset_from_reader(text.as_bytes(), media_type, None)
            .expect("purrdf-rdf reads");
        purrdf_rdf::flat_rdf_quads(&dataset).count()
    }
}
