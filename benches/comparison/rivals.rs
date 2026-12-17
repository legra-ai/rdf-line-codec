use std::convert::Infallible;

use oxrdf::{Quad as OxQuad, TripleRef};
use oxttl::{NQuadsParser, NQuadsSerializer, NTriplesParser, NTriplesSerializer};
use sophia_api::{
    prelude::{QuadSerializer, QuadSource, TripleSerializer, TripleSource},
    quad::Spog,
    term::SimpleTerm,
};
use sophia_turtle::{
    parser::{nq, nt},
    serializer::{nq::NQuadsSerializer as SophiaNQuads, nt::NTriplesSerializer as SophiaNTriples},
};

pub use crate::rio::Rio;
use crate::{sink::LineCounter, subjects::Format};

/// oxttl 0.2, the maintained successor of rio_turtle.
pub struct Oxttl;

impl Oxttl {
    pub fn read(format: Format, text: &str) -> usize {
        match format {
            Format::NTriples => NTriplesParser::new()
                .for_slice(text)
                .inspect(|triple| assert!(triple.is_ok(), "oxttl reads"))
                .count(),
            Format::NQuads => NQuadsParser::new()
                .for_slice(text)
                .inspect(|quad| assert!(quad.is_ok(), "oxttl reads"))
                .count(),
        }
    }

    pub fn quads(text: &str) -> Vec<OxQuad> {
        NQuadsParser::new()
            .for_slice(text)
            .collect::<Result<_, _>>()
            .expect("oxttl reads")
    }

    pub fn write(format: Format, quads: &[OxQuad]) -> usize {
        match format {
            Format::NTriples => {
                let mut writer = NTriplesSerializer::new().for_writer(LineCounter::default());
                for quad in quads {
                    let triple = TripleRef::new(&quad.subject, &quad.predicate, &quad.object);
                    writer.serialize_triple(triple).expect("oxttl writes");
                }
                writer.finish().lines()
            }
            Format::NQuads => {
                let mut writer = NQuadsSerializer::new().for_writer(LineCounter::default());
                for quad in quads {
                    writer.serialize_quad(quad).expect("oxttl writes");
                }
                writer.finish().lines()
            }
        }
    }
}

/// sophia_turtle 0.10.
pub struct Sophia;

impl Sophia {
    pub fn read(format: Format, text: &str) -> usize {
        let mut count = 0;
        match format {
            Format::NTriples => nt::parse_str(text).for_each_triple(|_| count += 1),
            Format::NQuads => nq::parse_str(text).for_each_quad(|_| count += 1),
        }
        .expect("sophia reads");
        count
    }

    pub fn quads(text: &str) -> Vec<Spog<SimpleTerm<'static>>> {
        nq::parse_str(text).collect_quads().expect("sophia reads")
    }

    pub fn write(format: Format, quads: &[Spog<SimpleTerm<'static>>]) -> usize {
        let mut sink = LineCounter::default();
        match format {
            Format::NTriples => {
                let triples = quads
                    .iter()
                    .map(|([s, p, o], _)| Ok::<_, Infallible>([s, p, o]));
                SophiaNTriples::new(&mut sink)
                    .serialize_triples(triples)
                    .map(|_| ())
                    .expect("sophia writes");
            }
            Format::NQuads => {
                SophiaNQuads::new(&mut sink)
                    .serialize_dataset(&quads)
                    .map(|_| ())
                    .expect("sophia writes");
            }
        }
        sink.lines()
    }
}

/// nquads-syntax 0.21 (rdf-types family): reads a whole N-Quads document.
pub struct NquadsSyntax;

impl NquadsSyntax {
    pub fn read(text: &str) -> usize {
        nquads_syntax::document_from_str(text)
            .expect("nquads-syntax reads")
            .0
            .len()
    }
}
