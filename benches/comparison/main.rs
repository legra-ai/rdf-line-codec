//! Reader and writer throughput and peak heap use against the Rust crates
//! that read or write N-Triples and N-Quads: oxttl, rio_turtle,
//! sophia_turtle and nquads-syntax (reader only), plus the readers
//! oxixml-turtle, rdf-reader-ntriples/-nquads and purrdf-rdf, and a port of
//! triplify's N-Quads encoder. `write-cells` writes triplify-shaped quads:
//! table cells in one named graph, without blank nodes.
//!
//! Run with `cargo bench --bench comparison`. `BENCH_STATEMENTS` sets the
//! size of the generated dataset; without `--bench`, as under `cargo test`,
//! a small corpus runs as a smoke test. `BENCH_SUBJECT=<index>` runs only
//! that subject repeatedly (`BENCH_REPEAT` times, default 10), for a
//! profiler or an instruction count. `BENCH_ONLY=<text>` measures only the
//! subjects whose label contains it. `BENCH_RESULTS=<path>` also
//! writes the measurements as TSV for `scripts/competitor_watch.py`.

mod borrowed;
mod corpus;
mod measure;
mod newcomers;
mod ours;
mod rio;
mod rivals;
mod sink;
mod subjects;
mod triplify;

use measure::{Measurement, PeakAllocator, Results};
use subjects::Subject;

#[global_allocator]
static ALLOCATOR: PeakAllocator = PeakAllocator::new();

fn main() {
    let corpus = corpus::Corpus::from_env();
    println!(
        "corpus: {} statements, {} N-Triples bytes, {} N-Quads bytes",
        corpus.statements(),
        corpus.ntriples().len(),
        corpus.nquads().len(),
    );
    if let Some(subject) = Subject::from_env() {
        let repeat = std::env::var("BENCH_REPEAT")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(10);
        let input = subject.prepare(&corpus);
        for _ in 0..repeat {
            subject.execute(&input, &corpus);
        }
        return;
    }
    println!("{}", Measurement::HEADER);
    let only = std::env::var("BENCH_ONLY").unwrap_or_default();
    let measurements: Vec<Measurement> = Subject::all()
        .filter(|subject| subject.label().contains(&only))
        .map(|subject| {
            let measurement = Measurement::take(&ALLOCATOR, subject, &corpus);
            println!("{measurement}");
            measurement
        })
        .collect();
    for measurement in &measurements {
        assert_eq!(
            measurement.result(),
            corpus.statements(),
            "{} must read or write every statement",
            measurement.label()
        );
    }
    for subject in Subject::all() {
        subject.verify(&corpus);
    }
    Subject::verify_same_bytes_as_triplify(&corpus);
    Results::from_env().write(&measurements);
}
