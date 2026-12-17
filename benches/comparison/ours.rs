use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_line_codec::{LineSyntax, LineWriter, RdfVersion, RecordReader};
use rdf_structural_model::{Quad, Rdf11Quad};
use tokio::runtime::Runtime;

use crate::{sink::LineCounter, subjects::Format};

/// rdf-line-codec, driven through its async API on a current-thread
/// runtime.
pub struct Ours {
    runtime: Runtime,
    version: RdfVersion,
}

impl Ours {
    const RECORD_BYTES: usize = 4096;
    const DEPTH: usize = 2;

    pub fn new(version: RdfVersion) -> Self {
        Self {
            runtime: tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("current-thread runtime"),
            version,
        }
    }

    fn limit() -> NonZeroUsize {
        NonZeroUsize::new(Self::RECORD_BYTES).expect("nonzero limit")
    }

    fn syntax(&self) -> LineSyntax {
        let scope = Iri::parse_owned("urn:bench:document".to_owned()).expect("scope IRI");
        LineSyntax::new(scope, self.version, Self::DEPTH)
    }

    fn records(text: &str) -> RecordReader<&[u8]> {
        RecordReader::new(text.as_bytes(), Self::limit())
    }

    fn writer(&self) -> LineWriter<LineCounter> {
        LineWriter::new(
            LineCounter::default(),
            self.version,
            Self::limit(),
            Self::DEPTH,
        )
    }

    pub fn read(&self, format: Format, text: &str) -> usize {
        let syntax = self.syntax();
        self.runtime.block_on(async {
            let mut records = Self::records(text);
            let mut count = 0;
            match format {
                Format::NTriples => {
                    while syntax
                        .next_ntriple(&mut records)
                        .await
                        .expect("reads")
                        .is_some()
                    {
                        count += 1;
                    }
                }
                Format::NQuads => {
                    while syntax
                        .next_nquad(&mut records)
                        .await
                        .expect("reads")
                        .is_some()
                    {
                        count += 1;
                    }
                }
            }
            count
        })
    }

    pub fn read_rdf11(&self, format: Format, text: &str) -> usize {
        let syntax = self.syntax();
        self.runtime.block_on(async {
            let mut records = Self::records(text);
            let mut count = 0;
            match format {
                Format::NTriples => {
                    while syntax
                        .next_rdf11_ntriple(&mut records)
                        .await
                        .expect("reads")
                        .is_some()
                    {
                        count += 1;
                    }
                }
                Format::NQuads => {
                    while syntax
                        .next_rdf11_nquad(&mut records)
                        .await
                        .expect("reads")
                        .is_some()
                    {
                        count += 1;
                    }
                }
            }
            count
        })
    }

    pub fn quads(&self, text: &str) -> Vec<Quad> {
        let syntax = self.syntax();
        self.runtime.block_on(async {
            let mut records = Self::records(text);
            let mut quads = Vec::new();
            while let Some(quad) = syntax.next_nquad(&mut records).await.expect("reads") {
                quads.push(quad);
            }
            quads
        })
    }

    pub fn rdf11_quads(&self, text: &str) -> Vec<Rdf11Quad> {
        let syntax = self.syntax();
        self.runtime.block_on(async {
            let mut records = Self::records(text);
            let mut quads = Vec::new();
            while let Some(quad) = syntax.next_rdf11_nquad(&mut records).await.expect("reads") {
                quads.push(quad);
            }
            quads
        })
    }

    pub fn write(&self, format: Format, quads: &[Quad]) -> usize {
        self.runtime.block_on(async {
            let mut writer = self.writer();
            for quad in quads {
                match format {
                    Format::NTriples => writer.stage_ntriple(quad.triple()),
                    Format::NQuads => writer.stage_nquad(quad),
                }
                .expect("stages");
                writer.flush().await.expect("writes");
            }
            writer.into_inner().expect("complete").lines()
        })
    }

    pub fn write_rdf11(&self, format: Format, quads: &[Rdf11Quad]) -> usize {
        self.runtime.block_on(async {
            let mut writer = self.writer();
            for quad in quads {
                match format {
                    Format::NTriples => writer.stage_rdf11_ntriple(quad.triple()),
                    Format::NQuads => writer.stage_rdf11_nquad(quad),
                }
                .expect("stages");
                writer.flush().await.expect("writes");
            }
            writer.into_inner().expect("complete").lines()
        })
    }
}
