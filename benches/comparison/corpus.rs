use std::fmt::Write;

/// A generated N-Quads dataset and its N-Triples projection. Every compared
/// reader accepts both texts: RDF 1.1 terms only, with escapes, language
/// tags, datatypes, blank nodes and named and blank graph names.
pub struct Corpus {
    statements: usize,
    nquads: String,
    ntriples: String,
}

impl Corpus {
    const DEFAULT_STATEMENTS: usize = 200_000;
    /// The size used when `cargo test --all-targets` runs the benchmark
    /// without `--bench`, as a smoke test.
    const SMOKE_STATEMENTS: usize = 64;

    pub fn from_env() -> Self {
        let statements = std::env::var("BENCH_STATEMENTS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(if std::env::args().any(|arg| arg == "--bench") {
                Self::DEFAULT_STATEMENTS
            } else {
                Self::SMOKE_STATEMENTS
            });
        Self::generate(statements)
    }

    pub fn generate(statements: usize) -> Self {
        let mut nquads = String::with_capacity(statements * 140);
        let mut ntriples = String::with_capacity(statements * 110);
        let mut triple = String::with_capacity(256);
        for index in 0..statements {
            triple.clear();
            Self::triple(&mut triple, index, statements);
            writeln!(ntriples, "{triple} .").unwrap();
            match index % 3 {
                0 => writeln!(nquads, "{triple} .").unwrap(),
                1 => writeln!(
                    nquads,
                    "{triple} <http://example.org/graph/{}> .",
                    index % 17
                )
                .unwrap(),
                _ => writeln!(nquads, "{triple} _:g{} .", index % 5).unwrap(),
            }
        }
        Self {
            statements,
            nquads,
            ntriples,
        }
    }

    fn triple(text: &mut String, index: usize, statements: usize) {
        if index.is_multiple_of(5) {
            write!(text, "_:b{}", index % 1000).unwrap();
        } else {
            write!(text, "<http://example.org/resource/{}>", index / 4).unwrap();
        }
        write!(text, " <http://example.org/vocab#p{}> ", index % 23).unwrap();
        match index % 5 {
            0 => write!(
                text,
                "<http://example.org/resource/{}>",
                index * 7 % statements
            ),
            1 => write!(text, "\"Value {index} with \\\"quotes\\\" and a\\nbreak\""),
            2 => write!(text, "\"label {index}\"@en-GB"),
            3 => write!(
                text,
                "\"{index}\"^^<http://www.w3.org/2001/XMLSchema#integer>"
            ),
            _ => write!(text, "_:o{}", index % 977),
        }
        .unwrap();
    }

    pub fn statements(&self) -> usize {
        self.statements
    }

    pub fn nquads(&self) -> &str {
        &self.nquads
    }

    pub fn ntriples(&self) -> &str {
        &self.ntriples
    }
}
