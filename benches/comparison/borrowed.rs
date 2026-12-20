//! rdf-line-codec writing from a caller's own storage: oxrdf quads, viewed
//! without copying and without validating their IRIs again.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use oxrdf::{
    BlankNodeRef, GraphNameRef, LiteralRef, NamedNodeRef, NamedOrBlankNodeRef, Quad as OxQuad,
    TermRef, vocab::xsd,
};
use rdf_line_codec::{
    BlankNodeView, GraphView, IriView, LanguageView, LineEncoder, LineWriter, LiteralView,
    ObjectView, QuadView, RdfVersion, SubjectView, TripleView,
};

use crate::{
    ours::block_on,
    sink::{Batches, Sink},
    subjects::Format,
};

pub struct Borrowed;

impl Borrowed {
    const SCOPE: &str = "urn:bench:document";

    fn encoder() -> LineEncoder {
        LineEncoder::preserving_blank_node_labels(
            RdfVersion::V12,
            NonZeroUsize::new(4096).expect("nonzero limit"),
            0,
            Iri::parse_owned(Self::SCOPE.to_owned()).expect("scope IRI"),
        )
    }

    /// Encode batches in memory, the way triplify's encoder threads do.
    pub fn encode<W: Sink>(format: Format, quads: &[OxQuad], mut sink: W) -> W {
        let encoder = Self::encoder();
        for batch in quads.chunks(Batches::QUADS) {
            let mut bytes = Batches::buffer(batch.len());
            for quad in batch {
                match format {
                    Format::NTriples => encoder.encode_ntriple(Self::triple(quad), &mut bytes),
                    Format::NQuads | Format::Cells => {
                        encoder.encode_nquad(Self::quad(quad), &mut bytes)
                    }
                }
                .expect("encodes");
            }
            sink.write_all(&bytes).expect("counts");
        }
        sink
    }

    /// Write each record to an async sink, without flushing it.
    pub fn write<W: Sink>(format: Format, quads: &[OxQuad], sink: W) -> W {
        block_on(async {
            let mut writer = LineWriter::with_encoder(sink, Self::encoder());
            for quad in quads {
                match format {
                    Format::NTriples => writer.stage_ntriple(Self::triple(quad)),
                    Format::NQuads | Format::Cells => writer.stage_nquad(Self::quad(quad)),
                }
                .expect("stages");
                writer.write_staged().await.expect("writes");
            }
            writer.flush().await.expect("flushes");
            writer.into_inner().expect("complete")
        })
    }

    #[inline]
    fn quad(quad: &OxQuad) -> QuadView<'_> {
        let graph = match quad.graph_name.as_ref() {
            GraphNameRef::NamedNode(node) => GraphView::Iri(Self::iri(node)),
            GraphNameRef::BlankNode(node) => GraphView::BlankNode(Self::blank(node)),
            GraphNameRef::DefaultGraph => GraphView::Default,
        };
        QuadView::new(Self::triple(quad), graph)
    }

    #[inline]
    fn triple(quad: &OxQuad) -> TripleView<'_> {
        let subject = match quad.subject.as_ref() {
            NamedOrBlankNodeRef::NamedNode(node) => SubjectView::Iri(Self::iri(node)),
            NamedOrBlankNodeRef::BlankNode(node) => SubjectView::BlankNode(Self::blank(node)),
        };
        let object = match quad.object.as_ref() {
            TermRef::NamedNode(node) => ObjectView::Iri(Self::iri(node)),
            TermRef::BlankNode(node) => ObjectView::BlankNode(Self::blank(node)),
            TermRef::Literal(literal) => ObjectView::Literal(Self::literal(literal)),
            // oxrdf's `rdf-12` feature (enabled by other dev-dependencies)
            // adds triple terms; the generated corpus has none.
            #[allow(unreachable_patterns)]
            _ => unreachable!("the benchmark corpus has no triple terms"),
        };
        TripleView::new(subject, Self::iri(quad.predicate.as_ref()), object)
    }

    // A `NamedNode` was validated when it was built.
    #[inline]
    fn iri(node: NamedNodeRef<'_>) -> IriView<'_> {
        IriView::new_unchecked(node.as_str())
    }

    #[inline]
    fn blank(node: BlankNodeRef<'_>) -> BlankNodeView<'_> {
        BlankNodeView::try_new(IriView::new_unchecked(Self::SCOPE), node.as_str())
            .expect("a blank node has a label")
    }

    #[inline]
    fn literal(literal: LiteralRef<'_>) -> LiteralView<'_> {
        if let Some(language) = literal.language() {
            LiteralView::language_tagged(literal.value(), LanguageView::new_unchecked(language))
        } else if literal.datatype() == xsd::STRING {
            LiteralView::string(literal.value())
        } else {
            LiteralView::typed(literal.value(), Self::iri(literal.datatype()))
                .expect("an ordinary datatype")
        }
    }
}
