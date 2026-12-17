//! Reader and writer throughput and peak heap use against the Rust crates
//! that read or write N-Triples and N-Quads: oxttl, rio_turtle,
//! sophia_turtle and nquads-syntax (reader only).
//!
//! Run with `cargo bench --bench comparison`. `BENCH_STATEMENTS` sets the
//! size of the generated dataset; without `--bench`, as under `cargo test`,
//! a small corpus runs as a smoke test. `BENCH_SUBJECT=<index>` runs only
//! that subject repeatedly, for a profiler. `BENCH_RESULTS=<path>` also
//! writes the measurements as TSV for `scripts/competitor_watch.py`.

mod corpus;
mod measure;
mod ours;
mod rio;
mod rivals;
mod sink;
mod subjects;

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
        for _ in 0..10 {
            subject.run(&corpus);
        }
        return;
    }
    println!("{}", Measurement::HEADER);
    let measurements: Vec<Measurement> = Subject::all()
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
    Results::from_env().write(&measurements);
}
