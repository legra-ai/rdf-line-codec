//! A reader in reused buffers reads exactly as a fresh one does.

use std::num::NonZeroUsize;
use std::path::Path;

use iri_rfc3987::Iri;
use rdf_line_codec::{
    LineReader, LineSyntax, MemoryBudget, RdfVersion, ReaderBuffers, RecordReader,
};

/// One document's configuration.
struct Document<'a> {
    bytes: &'a [u8],
    scope: &'a str,
    budget: usize,
}

impl<'a> Document<'a> {
    fn new(bytes: &'a [u8], scope: &'a str) -> Self {
        Self {
            bytes,
            scope,
            budget: 1024,
        }
    }

    fn reader(&self, buffers: ReaderBuffers) -> LineReader<&'a [u8]> {
        let scope = Iri::parse_owned(self.scope.to_owned()).unwrap();
        let syntax = LineSyntax::new(scope, RdfVersion::V12, 8);
        let limit = NonZeroUsize::new(1 << 16).unwrap();
        LineReader::with_buffers(self.bytes, limit, syntax, buffers)
            .with_memory_budget(MemoryBudget::new(self.budget))
            .unwrap()
    }

    /// The quads of the document and how reading it ended.
    async fn read(&self, buffers: ReaderBuffers) -> (Vec<String>, String, ReaderBuffers) {
        let mut reader = self.reader(buffers);
        let mut quads = Vec::new();
        let end = loop {
            match reader.next_nquad().await {
                Ok(Some(quad)) => quads.push(format!("{quad:?}")),
                end => break format!("{end:?}"),
            }
        };
        (quads, end, reader.into_buffers())
    }

    /// Reads in `buffers` and in fresh ones; both must agree.
    async fn reads_as_fresh(&self, buffers: ReaderBuffers, after: &str) -> ReaderBuffers {
        let (quads, end, used) = self.read(buffers).await;
        let (fresh, fresh_end, _) = self.read(ReaderBuffers::new()).await;
        assert_eq!((quads, end), (fresh, fresh_end), "after {after}");
        used
    }
}

#[tokio::test]
async fn a_document_that_stopped_anywhere_leaves_nothing_behind() {
    let first = format!(
        "VERSION \"1.2\"\n_:b <urn:p> \"{}\"@nl <urn:g> .\r\n<urn:s> <urn:p> _:b .\rbad\n",
        "x".repeat(1500)
    );
    // Starts with LF: a CR that ended the earlier document must not join it.
    let second = Document::new(b"\n_:b <urn:p> \"v\" .\n<urn:t> <urn:p> _:b", "urn:second");
    for length in 0..=first.len() {
        let cut = Document::new(&first.as_bytes()[..length], "urn:first");
        let (_, _, failed) = cut.read(ReaderBuffers::new()).await;
        let mut reader = cut.reader(ReaderBuffers::new());
        let _ = reader.next_nquad().await;
        for buffers in [failed, reader.into_buffers()] {
            second.reads_as_fresh(buffers, &length.to_string()).await;
        }
    }
}

#[tokio::test]
async fn an_unfinished_record_does_not_reach_the_next_document() {
    let limit = NonZeroUsize::new(1 << 16).unwrap();
    let mut reader = RecordReader::new(&b"left"[..], limit);
    assert_eq!(reader.next_record().await.unwrap(), Some(&b"left"[..]));
    let mut reader = RecordReader::with_buffers(&b"right\n"[..], limit, reader.into_buffers());
    assert_eq!(reader.next_record().await.unwrap(), Some(&b"right"[..]));
    assert_eq!(reader.next_record().await.unwrap(), None);
}

#[tokio::test]
async fn buffers_move_between_budgets() {
    let text = format!("<urn:s> <urn:p> \"{}\" .\n", "x".repeat(20_000)).repeat(3);
    let mut buffers = ReaderBuffers::new();
    for budget in [1 << 20, 256, 4096, 1 << 16, 1024] {
        let document = Document {
            budget,
            ..Document::new(text.as_bytes(), "urn:scope")
        };
        buffers = document.reads_as_fresh(buffers, "another budget").await;
    }
}

#[tokio::test]
async fn one_set_of_buffers_reads_the_w3c_suites_as_fresh_readers_do() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/w3c");
    let mut buffers = ReaderBuffers::new();
    let mut read = 0;
    for suite in std::fs::read_dir(root).unwrap() {
        let suite = suite.unwrap().path();
        if !suite.is_dir() {
            continue;
        }
        for file in std::fs::read_dir(suite).unwrap() {
            let path = file.unwrap().path();
            if !path
                .extension()
                .is_some_and(|kind| kind == "nt" || kind == "nq")
            {
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let document = Document::new(&bytes, "urn:scope");
            buffers = document
                .reads_as_fresh(buffers, &path.display().to_string())
                .await;
            read += 1;
        }
    }
    assert!(read > 200, "only {read} fixtures found");
}
