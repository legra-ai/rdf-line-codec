//! A byte order mark at the start of a document is not a part of it.

use std::io;
use std::num::NonZeroUsize;
use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};

use iri_rfc3987::Iri;
use rdf_line_codec::{DocumentPosition, LineReader, LineSyntax, RdfVersion, RecordReader};
use tokio::io::{AsyncRead, ReadBuf};

const MARK: &str = "\u{FEFF}";
const SIZES: [usize; 6] = [1, 2, 3, 4, 5, usize::MAX];
const LIMIT: NonZeroUsize = NonZeroUsize::new(64).unwrap();

/// Delivers at most `size` bytes per read, and is not ready before each one.
struct Pieces<'a> {
    rest: &'a [u8],
    size: usize,
    waited: bool,
}

impl<'a> Pieces<'a> {
    fn new(rest: &'a [u8], size: usize) -> Self {
        Self {
            rest,
            size,
            waited: false,
        }
    }
}

impl AsyncRead for Pieces<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.waited = !self.waited;
        if self.waited {
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        let count = self.size.min(self.rest.len()).min(buffer.remaining());
        let (now, rest) = self.rest.split_at(count);
        buffer.put_slice(now);
        self.rest = rest;
        Poll::Ready(Ok(()))
    }
}

/// The statements before the end, and where reading failed.
async fn read(document: &[u8], size: usize) -> (Vec<String>, Option<DocumentPosition>) {
    let scope = Iri::parse_owned("urn:scope".to_owned()).unwrap();
    let syntax = LineSyntax::new(scope, RdfVersion::V12, 4);
    let mut reader = LineReader::new(Pieces::new(document, size), LIMIT, syntax);
    let mut quads = Vec::new();
    loop {
        match reader.next_nquad().await {
            Ok(Some(quad)) => quads.push(format!("{quad:?}")),
            Ok(None) => return (quads, None),
            Err(_) => return (quads, Some(reader.error_position().expect("a position"))),
        }
    }
}

/// The records and where each starts.
async fn records(document: &[u8], size: usize) -> Vec<(Vec<u8>, u64)> {
    let mut reader = RecordReader::new(Pieces::new(document, size), LIMIT);
    let mut records = Vec::new();
    while let Some(record) = reader.next_record().await.unwrap() {
        let record = record.to_vec();
        records.push((record, reader.record_position().byte_offset()));
    }
    records
}

#[tokio::test]
async fn a_mark_at_the_start_is_skipped() {
    for document in [
        "",
        "\n",
        "# only a comment",
        "<urn:s> <urn:p> <urn:o> .",
        "VERSION \"1.2\"\n<urn:s> <urn:p> <urn:o> .\n",
        "\r\n# a comment\r\n_:b <urn:p> \"x\" <urn:g> .\r\n",
    ] {
        let expected = read(document.as_bytes(), usize::MAX).await;
        assert_eq!(expected.1, None, "{document:?}");
        let marked = format!("{MARK}{document}");
        for size in SIZES {
            let seen = read(marked.as_bytes(), size).await;
            assert_eq!(seen, expected, "reads of {size}: {marked:?}");
        }
    }
}

#[tokio::test]
async fn the_first_record_starts_after_it() {
    // As long as the limit, which the mark does not count against.
    let long = "x".repeat(LIMIT.get());
    for size in SIZES {
        assert_eq!(records(MARK.as_bytes(), size).await, []);
        let document = format!("{MARK}{long}\r\nb");
        let expected = vec![
            (long.clone().into_bytes(), 3),
            (b"b".to_vec(), 5 + LIMIT.get() as u64),
        ];
        assert_eq!(records(document.as_bytes(), size).await, expected);
    }
}

/// Checks that reading fails in the record that starts where `§` stands.
async fn fails_at_mark(marked: &str) {
    let (before, after) = marked.split_once('§').expect("a mark");
    let expected = DocumentPosition::START.after(before.as_bytes());
    let document = format!("{before}{after}");
    for size in SIZES {
        let (_, position) = read(document.as_bytes(), size).await;
        assert_eq!(position, Some(expected), "reads of {size}: {marked:?}");
    }
}

#[tokio::test]
async fn it_counts_in_the_position_of_an_error() {
    let long = "<urn:s> <urn:p> \"é\" .\n".repeat(400);
    for document in [
        "§] .",
        "<urn:s> <urn:p> \"1\" .\n§<urn:s> ] .",
        &format!("{long}§<urn:s> ] ."),
    ] {
        fails_at_mark(document).await;
        fails_at_mark(&format!("{MARK}{document}")).await;
    }
}

#[tokio::test]
async fn a_mark_elsewhere_is_not_skipped() {
    let statement = "<urn:s> <urn:p> <urn:o> .";
    for document in [
        format!("{MARK}§{MARK}{statement}"),
        format!("§ {MARK}{statement}"),
        format!("\n§{MARK}{statement}"),
        format!("{statement}\n§{MARK}"),
    ] {
        fails_at_mark(&document).await;
    }
}

#[tokio::test]
async fn a_part_of_a_mark_is_an_error() {
    for document in [
        &b"\xEF"[..],
        b"\xEF\xBB",
        b"\xEF\xBB<urn:s> <urn:p> <urn:o> .",
        b"\xEF<urn:s> <urn:p> <urn:o> .",
    ] {
        for size in SIZES {
            let start = Some(DocumentPosition::START);
            assert_eq!(read(document, size).await, (Vec::new(), start));
        }
    }
}

/// A record reader goes on after a dropped call, also inside a mark.
#[test]
fn a_dropped_read_loses_nothing() {
    for document in [
        format!("{MARK}ab\n").into_bytes(),
        b"\xEF\xBCab\n".to_vec(),
        b"\xEF".to_vec(),
    ] {
        let start = if document.starts_with(MARK.as_bytes()) {
            3
        } else {
            0
        };
        let mut reader = RecordReader::new(Pieces::new(&document, 1), LIMIT);
        let mut context = Context::from_waker(Waker::noop());
        let record = loop {
            if let Poll::Ready(record) = pin!(reader.next_record()).poll(&mut context) {
                break record.unwrap().expect("a record").to_vec();
            }
        };
        assert_eq!(record, document[start..].trim_ascii_end());
        assert_eq!(reader.record_position().byte_offset(), start as u64);
    }
}
