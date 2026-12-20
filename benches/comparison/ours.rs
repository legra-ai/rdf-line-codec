use std::{
    future::Future,
    num::NonZeroUsize,
    pin::pin,
    task::{Context, Poll, Waker},
};

use iri_rfc3987::Iri;
use rdf_line_codec::{LineReader, LineSyntax, LineWriter, RdfVersion, RecordReader};
use rdf_structural_model::{Quad, Rdf11Quad};

use crate::{sink::Sink, subjects::Format};

/// rdf-line-codec, driven through its async API by an allocation-free
/// poll loop: the codec needs no runtime, and the in-memory sources and
/// sinks of the comparison are always ready, so the measurement covers
/// the codec alone, as it does for the synchronous competitors.
pub struct Ours {
    version: RdfVersion,
}

/// Poll `future` to completion with a no-op waker.
pub fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

impl Ours {
    const RECORD_BYTES: usize = 4096;
    const DEPTH: usize = 2;

    pub fn new(version: RdfVersion) -> Self {
        Self { version }
    }

    fn limit() -> NonZeroUsize {
        NonZeroUsize::new(Self::RECORD_BYTES).expect("nonzero limit")
    }

    fn scope() -> Iri<String> {
        Iri::parse_owned("urn:bench:document".to_owned()).expect("scope IRI")
    }

    fn syntax(&self) -> LineSyntax {
        LineSyntax::new(Self::scope(), self.version, Self::DEPTH)
    }

    fn records(text: &str) -> RecordReader<&[u8]> {
        RecordReader::new(text.as_bytes(), Self::limit())
    }

    fn writer<W: Sink>(&self, sink: W) -> LineWriter<W> {
        LineWriter::preserving_blank_node_labels(
            sink,
            self.version,
            Self::limit(),
            Self::DEPTH,
            Self::scope(),
        )
    }

    fn reader<'t>(&self, text: &'t str) -> LineReader<&'t [u8]> {
        LineReader::new(text.as_bytes(), Self::limit(), self.syntax())
    }

    /// Statements lent from the read buffer, the counterpart of the
    /// borrowing competitor readers.
    pub fn read(&self, format: Format, text: &str) -> usize {
        block_on(async {
            let mut reader = self.reader(text);
            let mut count = 0;
            match format {
                Format::NTriples => {
                    while reader.next_ntriple().await.expect("reads").is_some() {
                        count += 1;
                    }
                }
                Format::NQuads | Format::Cells => {
                    while reader.next_nquad().await.expect("reads").is_some() {
                        count += 1;
                    }
                }
            }
            count
        })
    }

    pub fn read_rdf11(&self, format: Format, text: &str) -> usize {
        block_on(async {
            let mut reader = self.reader(text);
            let mut count = 0;
            match format {
                Format::NTriples => {
                    while reader.next_rdf11_ntriple().await.expect("reads").is_some() {
                        count += 1;
                    }
                }
                Format::NQuads | Format::Cells => {
                    while reader.next_rdf11_nquad().await.expect("reads").is_some() {
                        count += 1;
                    }
                }
            }
            count
        })
    }

    /// Owned statements, as a caller that keeps them receives them.
    pub fn read_owned(&self, format: Format, text: &str) -> usize {
        let syntax = self.syntax();
        block_on(async {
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
                Format::NQuads | Format::Cells => {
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

    pub fn quads(&self, text: &str) -> Vec<Quad> {
        let syntax = self.syntax();
        block_on(async {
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
        block_on(async {
            let mut records = Self::records(text);
            let mut quads = Vec::new();
            while let Some(quad) = syntax.next_rdf11_nquad(&mut records).await.expect("reads") {
                quads.push(quad);
            }
            quads
        })
    }

    pub fn write<W: Sink>(&self, format: Format, quads: &[Quad], sink: W) -> W {
        block_on(async {
            let mut writer = self.writer(sink);
            for quad in quads {
                match format {
                    Format::NTriples => writer.stage_ntriple(quad.triple()),
                    Format::NQuads | Format::Cells => writer.stage_nquad(quad),
                }
                .expect("stages");
                writer.flush().await.expect("writes");
            }
            writer.into_inner().expect("complete")
        })
    }

    pub fn write_rdf11<W: Sink>(&self, format: Format, quads: &[Rdf11Quad], sink: W) -> W {
        block_on(async {
            let mut writer = self.writer(sink);
            for quad in quads {
                match format {
                    Format::NTriples => writer.stage_rdf11_ntriple(quad.triple()),
                    Format::NQuads | Format::Cells => writer.stage_rdf11_nquad(quad),
                }
                .expect("stages");
                writer.flush().await.expect("writes");
            }
            writer.into_inner().expect("complete")
        })
    }
}
