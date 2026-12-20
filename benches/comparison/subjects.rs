use oxrdf::{BlankNode, Quad as OxQuad};
use rdf_line_codec::RdfVersion;
use rdf_structural_model::{Quad, Rdf11Quad};
use sophia_api::{quad::Spog, term::SimpleTerm};

use crate::{
    borrowed::Borrowed,
    corpus::Corpus,
    newcomers::{Oxixml, Purrdf, RdfReader},
    ours::Ours,
    rivals::{NquadsSyntax, Oxttl, Rio, Sophia},
    sink::{ByteCounter, Sink},
    triplify::Triplify,
};

/// The two line syntaxes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    NTriples,
    NQuads,
    /// N-Quads shaped like triplify's output.
    Cells,
}

impl Format {
    pub fn text(self, corpus: &Corpus) -> &str {
        match self {
            Self::NTriples => corpus.ntriples(),
            Self::NQuads => corpus.nquads(),
            Self::Cells => corpus.cells(),
        }
    }
}

/// A comparable operation: every subject of one operation reads the same
/// text or writes the same statements.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Read(Format),
    Write(Format),
}

impl Operation {
    pub const ALL: [Self; 5] = [
        Self::Read(Format::NTriples),
        Self::Read(Format::NQuads),
        Self::Write(Format::NTriples),
        Self::Write(Format::NQuads),
        Self::Write(Format::Cells),
    ];

    pub fn format(self) -> Format {
        match self {
            Self::Read(format) | Self::Write(format) => format,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Read(Format::NTriples) => "read-nt",
            Self::Read(Format::NQuads) => "read-nq",
            Self::Read(Format::Cells) => "read-cells",
            Self::Write(Format::NTriples) => "write-nt",
            Self::Write(Format::NQuads) => "write-nq",
            Self::Write(Format::Cells) => "write-cells",
        }
    }
}

/// The implementation under measurement.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Library {
    /// rdf-line-codec lending RDF 1.2 statements from its read buffer.
    Ours,
    /// rdf-line-codec lending native RDF 1.1 statements.
    OursRdf11,
    /// rdf-line-codec returning owned RDF 1.2 statements.
    OursOwned,
    /// rdf-line-codec encoding borrowed views to batches in memory.
    OursEncoder,
    /// rdf-line-codec writing borrowed views to an async sink.
    OursViews,
    /// The port of triplify's encoder, to batches in memory.
    Triplify,
    Oxttl,
    Rio,
    Sophia,
    NquadsSyntax,
    Oxixml,
    RdfReader,
    Purrdf,
}

impl Library {
    const ALL: [Self; 13] = [
        Self::Ours,
        Self::OursRdf11,
        Self::OursOwned,
        Self::OursEncoder,
        Self::OursViews,
        Self::Triplify,
        Self::Oxttl,
        Self::Rio,
        Self::Sophia,
        Self::NquadsSyntax,
        Self::Oxixml,
        Self::RdfReader,
        Self::Purrdf,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Ours => "rdf-line-codec",
            Self::OursRdf11 => "rdf-line-codec rdf11",
            Self::OursOwned => "rdf-line-codec owned",
            Self::OursEncoder => "rdf-line-codec encoder",
            Self::OursViews => "rdf-line-codec views",
            Self::Triplify => "triplify encoder",
            Self::Oxttl => "oxttl",
            Self::Rio => "rio_turtle",
            Self::Sophia => "sophia_turtle",
            Self::NquadsSyntax => "nquads-syntax",
            Self::Oxixml => "oxixml-turtle",
            Self::RdfReader => "rdf-reader",
            Self::Purrdf => "purrdf-rdf",
        }
    }

    pub fn side(self) -> &'static str {
        match self {
            Self::Ours
            | Self::OursRdf11
            | Self::OursOwned
            | Self::OursEncoder
            | Self::OursViews => "ours",
            _ => "competitor",
        }
    }

    /// nquads-syntax is an N-Quads reader only; the survey newcomers are
    /// measured as readers; the owned and lent statements of this crate
    /// share one writer.
    fn supports(self, operation: Operation) -> bool {
        match self {
            Self::NquadsSyntax => operation == Operation::Read(Format::NQuads),
            Self::OursOwned | Self::Oxixml | Self::RdfReader | Self::Purrdf => {
                matches!(operation, Operation::Read(_))
            }
            Self::OursEncoder | Self::OursViews | Self::Triplify => {
                matches!(operation, Operation::Write(_))
            }
            _ => true,
        }
    }
}

/// One measured (operation, library) pair.
#[derive(Clone, Copy)]
pub struct Subject {
    pub operation: Operation,
    pub library: Library,
}

/// The parsed statements a writer starts from, prepared outside the
/// measurement.
pub enum Input {
    Text,
    Ours(Vec<Quad>),
    OursRdf11(Vec<Rdf11Quad>),
    Oxrdf(Vec<OxQuad>),
    Sophia(Vec<Spog<SimpleTerm<'static>>>),
}

impl Subject {
    pub fn all() -> impl Iterator<Item = Self> {
        Operation::ALL.into_iter().flat_map(|operation| {
            Library::ALL
                .into_iter()
                .filter(move |library| library.supports(operation))
                .map(move |library| Self { operation, library })
        })
    }

    /// The subject chosen by its index in `all()` through `BENCH_SUBJECT`.
    pub fn from_env() -> Option<Self> {
        let index: usize = std::env::var("BENCH_SUBJECT").ok()?.parse().ok()?;
        Self::all().nth(index)
    }

    pub fn label(self) -> String {
        format!("{} {}", self.operation.name(), self.library.name())
    }

    pub fn prepare(self, corpus: &Corpus) -> Input {
        let Operation::Write(format) = self.operation else {
            return Input::Text;
        };
        let text = match format {
            Format::Cells => corpus.cells(),
            Format::NTriples | Format::NQuads => corpus.nquads(),
        };
        match self.library {
            Library::Ours => Input::Ours(Ours::new(RdfVersion::V12).quads(text)),
            Library::OursRdf11 => Input::OursRdf11(Ours::new(RdfVersion::V11).rdf11_quads(text)),
            Library::Oxttl
            | Library::Rio
            | Library::OursEncoder
            | Library::OursViews
            | Library::Triplify => Input::Oxrdf(Oxttl::quads(text)),
            Library::Sophia => Input::Sophia(Sophia::quads(text)),
            Library::NquadsSyntax
            | Library::OursOwned
            | Library::Oxixml
            | Library::RdfReader
            | Library::Purrdf => {
                unreachable!("{} does not write", self.library.name())
            }
        }
    }

    /// Write once into memory and compare with the corpus as oxttl reads
    /// both, so that every writer is checked to write the same statements.
    pub fn verify(self, corpus: &Corpus) {
        let Operation::Write(format) = self.operation else {
            return;
        };
        let output = self.write(format, &self.prepare(corpus), Vec::new());
        let text = std::str::from_utf8(&output).expect("UTF-8 output");
        let written = Self::without_labels(text);
        let expected = Self::without_labels(format.text(corpus));
        assert!(
            written == expected,
            "{} writes other statements",
            self.label()
        );
    }

    /// triplify's own kind of quads come out byte for byte as its encoder
    /// writes them, so it can change encoders without changing its files.
    pub fn verify_same_bytes_as_triplify(corpus: &Corpus) {
        let quads = Oxttl::quads(corpus.cells());
        assert!(
            Borrowed::encode(Format::Cells, &quads, Vec::new())
                == Triplify::write(Format::Cells, &quads, Vec::new()),
            "the encoders differ"
        );
    }

    /// The statements of a text with every blank node named alike, because
    /// sophia renames blank nodes.
    fn without_labels(text: &str) -> Vec<OxQuad> {
        let blank = || BlankNode::new_unchecked("b");
        let mut quads = Oxttl::quads(text);
        for quad in &mut quads {
            if quad.subject.is_blank_node() {
                quad.subject = blank().into();
            }
            if quad.object.is_blank_node() {
                quad.object = blank().into();
            }
            if quad.graph_name.is_blank_node() {
                quad.graph_name = blank().into();
            }
        }
        quads
    }

    /// Run once and return the statements read or written.
    pub fn execute(self, input: &Input, corpus: &Corpus) -> usize {
        match (self.operation, input) {
            (Operation::Read(format), _) => self.read(format, format.text(corpus)),
            (Operation::Write(format), input) => {
                let bytes = self.write(format, input, ByteCounter::default()).bytes();
                assert!(bytes > 0, "{} writes", self.label());
                corpus.statements()
            }
        }
    }

    fn read(self, format: Format, text: &str) -> usize {
        match self.library {
            Library::Ours => Ours::new(RdfVersion::V12).read(format, text),
            Library::OursRdf11 => Ours::new(RdfVersion::V11).read_rdf11(format, text),
            Library::OursOwned => Ours::new(RdfVersion::V12).read_owned(format, text),
            Library::Oxttl => Oxttl::read(format, text),
            Library::Rio => Rio::read(format, text),
            Library::Sophia => Sophia::read(format, text),
            Library::NquadsSyntax => NquadsSyntax::read(text),
            Library::Oxixml => Oxixml::read(format, text),
            Library::RdfReader => RdfReader::read(format, text),
            Library::Purrdf => Purrdf::read(format, text),
            Library::OursEncoder | Library::OursViews | Library::Triplify => {
                unreachable!("{} does not read", self.library.name())
            }
        }
    }

    fn write<W: Sink>(self, format: Format, input: &Input, sink: W) -> W {
        match (self.library, input) {
            (Library::Ours, Input::Ours(quads)) => {
                Ours::new(RdfVersion::V12).write(format, quads, sink)
            }
            (Library::OursRdf11, Input::OursRdf11(quads)) => {
                Ours::new(RdfVersion::V11).write_rdf11(format, quads, sink)
            }
            (Library::OursEncoder, Input::Oxrdf(quads)) => Borrowed::encode(format, quads, sink),
            (Library::OursViews, Input::Oxrdf(quads)) => Borrowed::write(format, quads, sink),
            (Library::Triplify, Input::Oxrdf(quads)) => Triplify::write(format, quads, sink),
            (Library::Oxttl, Input::Oxrdf(quads)) => Oxttl::write(format, quads, sink),
            (Library::Rio, Input::Oxrdf(quads)) => Rio::write(format, quads, sink),
            (Library::Sophia, Input::Sophia(quads)) => Sophia::write(format, quads, sink),
            _ => unreachable!("prepare supplies the matching input"),
        }
    }
}
