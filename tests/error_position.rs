//! Where a failed read says the document went wrong.

use std::io;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::task::{Context, Poll};

use iri_rfc3987::Iri;
use rdf_line_codec::{
    DocumentPosition, LineError, LineReader, LineSyntax, MemoryBudget, RdfVersion, RecordError,
    RecordReader,
};
use tokio::io::{AsyncRead, ReadBuf};

/// Delivers at most `size` bytes per read, then ends or fails.
struct Pieces<'a> {
    rest: &'a [u8],
    size: usize,
    fail: bool,
}

impl AsyncRead for Pieces<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.rest.is_empty() && self.fail {
            return Poll::Ready(Err(io::Error::other("lost")));
        }
        let count = self.size.min(self.rest.len()).min(buffer.remaining());
        let (now, rest) = self.rest.split_at(count);
        buffer.put_slice(now);
        self.rest = rest;
        Poll::Ready(Ok(()))
    }
}

const LIMIT: NonZeroUsize = NonZeroUsize::new(300).unwrap();

fn reader(source: Pieces<'_>) -> LineReader<Pieces<'_>> {
    let scope = Iri::parse_owned("urn:scope".to_owned()).unwrap();
    LineReader::new(source, LIMIT, LineSyntax::new(scope, RdfVersion::V12, 4))
}

fn divisions(text: &str) -> impl Iterator<Item = (Pieces<'_>, MemoryBudget)> {
    [256, 1024, 1 << 14].into_iter().flat_map(move |budget| {
        [1, 5, 97, usize::MAX].into_iter().map(move |size| {
            let source = Pieces {
                rest: text.as_bytes(),
                size,
                fail: false,
            };
            (source, MemoryBudget::new(budget))
        })
    })
}

/// Checks that reading fails in the record that starts where `§` stands.
async fn fails_at_mark(marked: &str) {
    let (before, after) = marked.split_once('§').expect("a mark");
    let expected = DocumentPosition::START.after(before.as_bytes());
    let text = format!("{before}{after}");
    for (source, budget) in divisions(&text) {
        let mut reader = reader(source).with_memory_budget(budget).unwrap();
        assert_eq!(reader.error_position(), None);
        let error = loop {
            match reader.next_nquad().await {
                Ok(Some(_)) => {}
                Ok(None) => panic!("no error in {marked}"),
                Err(error) => break error,
            }
        };
        assert_eq!(reader.error_position(), Some(expected), "{error}: {marked}");
        assert!(matches!(
            reader.next_nquad().await,
            Err(LineError::Record(RecordError::Stopped))
        ));
        assert_eq!(reader.error_position(), Some(expected));
    }
}

#[tokio::test]
async fn the_position_is_the_failing_record() {
    // Escaped line feeds are decoded in the reader's buffer; they are not
    // lines of the document.
    let filler =
        "<urn:s> <urn:p> \"a\\n\\nb\\u000A é\" .\n\n# comment\r\n \r\n<urn:s> <urn:p> _:x .\r";
    let long = "x".repeat(LIMIT.get());
    for case in [
        "§<urn:s> <urn:p> .\n",
        "\n\r\n§<urn:s> <urn:p>",
        "§<urn:s> <a b> 1 .\r\n<urn:s> <urn:p> _:x .",
        "§VERSION \"9\"\n",
        "# \r§VERSION\r\n",
        &format!("§# {long}\n"),
        &format!("<urn:s> <urn:p> _:x .\n§<urn:s> <urn:p> \"{long}\" ."),
    ] {
        for fill in [0, 1, 2, 60] {
            fails_at_mark(&format!("{}{case}", filler.repeat(fill))).await;
        }
    }
}

#[tokio::test]
async fn every_record_has_a_position() {
    let text = "a\nbb\r\n\r\ncc\rdd\n\n".to_owned() + &"e".repeat(280) + "\nf";
    let expected = [
        (0, 1),
        (2, 2),
        (6, 3),
        (8, 4),
        (11, 4),
        (14, 5),
        (15, 6),
        (296, 7),
    ];
    for (source, budget) in divisions(&text) {
        let mut records = RecordReader::new(source, LIMIT)
            .with_memory_budget(budget)
            .unwrap();
        let mut found = Vec::new();
        while records.next_record().await.unwrap().is_some() {
            let position = records.record_position();
            found.push((position.byte_offset(), position.line().get()));
        }
        assert_eq!(found, expected);
    }
}

#[tokio::test]
async fn a_failed_source_has_no_position() {
    let source = Pieces {
        rest: b"<urn:s> <urn:p> _:x .\n<urn:s>",
        size: 7,
        fail: true,
    };
    let mut reader = reader(source);
    assert!(reader.next_nquad().await.unwrap().is_some());
    assert!(matches!(
        reader.next_nquad().await,
        Err(LineError::Record(RecordError::Io(_)))
    ));
    assert_eq!(reader.error_position(), None);
}
