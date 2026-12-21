//! Reading under every memory budget: same statements, same promptness.

use std::num::NonZeroUsize;
use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};

use iri_rfc3987::Iri;
use rdf_line_codec::{LengthHint, LineReader, LineSyntax, MemoryBudget, RdfVersion};
use tokio::io::{AsyncRead, ReadBuf};

type Reader<R> = LineReader<R>;

/// Budgets from the minimum to far beyond every document below.
fn budgets() -> impl Iterator<Item = MemoryBudget> {
    let minimum = Reader::<&[u8]>::MINIMUM_MEMORY_BUDGET.bytes();
    [minimum, minimum + 1, 700, 4096, 1 << 16, 1 << 20]
        .into_iter()
        .map(MemoryBudget::new)
        .chain([Reader::<&[u8]>::DEFAULT_MEMORY_BUDGET])
}

fn reader<R: AsyncRead + Unpin>(source: R) -> LineReader<R> {
    let scope = Iri::parse_owned("urn:scope".to_owned()).unwrap();
    let syntax = LineSyntax::new(scope, RdfVersion::V12, 8);
    LineReader::new(source, NonZeroUsize::new(1 << 16).unwrap(), syntax)
}

async fn read_all(mut reader: LineReader<&[u8]>) -> Vec<String> {
    let mut statements = Vec::new();
    while let Some(triple) = reader.next_ntriple().await.unwrap() {
        statements.push(format!("{triple:?}"));
    }
    statements
}

/// Delivers the released bytes, then stays pending; counts its polls.
struct Stalling<'a> {
    released: &'a [u8],
    polls: usize,
}

impl AsyncRead for &mut Stalling<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.polls += 1;
        if self.released.is_empty() {
            return Poll::Pending;
        }
        let count = self.released.len().min(buffer.remaining());
        let (now, rest) = self.released.split_at(count);
        buffer.put_slice(now);
        self.released = rest;
        Poll::Ready(Ok(()))
    }
}

fn lines(count: usize) -> String {
    (0..count)
        .map(|index| format!("<urn:s{index}> <urn:p> \"value {index} \\u00FC\" .\n"))
        .collect()
}

#[test]
fn a_statement_is_returned_once_its_line_has_arrived() {
    for budget in budgets() {
        for count in 1..4 {
            let document = lines(count) + "<urn:incomplete> <urn:p";
            let mut source = Stalling {
                released: document.as_bytes(),
                polls: 0,
            };
            let mut reader = reader(&mut source).with_memory_budget(budget).unwrap();
            let mut cx = Context::from_waker(Waker::noop());
            for _ in 0..count {
                let pull = pin!(reader.next_ntriple()).poll(&mut cx);
                assert!(
                    matches!(pull, Poll::Ready(Ok(Some(_)))),
                    "{budget:?} withheld a statement that had arrived"
                );
            }
            assert!(pin!(reader.next_ntriple()).poll(&mut cx).is_pending());
        }
    }
}

#[test]
fn the_source_is_read_only_while_polled() {
    for budget in budgets() {
        let document = lines(1);
        let mut source = Stalling {
            released: document.as_bytes(),
            polls: 0,
        };
        let mut reader = reader(&mut source).with_memory_budget(budget).unwrap();
        drop(reader.next_ntriple());
        let mut cx = Context::from_waker(Waker::noop());
        assert!(pin!(reader.next_ntriple()).poll(&mut cx).is_ready());
        drop(reader);
        assert_eq!(source.polls, 1, "{budget:?}");
    }
}

#[tokio::test]
async fn every_budget_and_hint_reads_the_same_statements() {
    // Lines longer than the small buffers between ordinary ones.
    let document: String = (0..60)
        .map(|index| {
            let long = "x".repeat(if index % 7 == 0 { 9000 } else { index });
            format!("<urn:s{index}> <urn:p> \"{long}\" .\r\n{}", lines(3))
        })
        .collect();
    let exact = document.len() as u64;
    let expected = read_all(reader(document.as_bytes())).await;
    assert_eq!(expected.len(), 60 * 4);
    for budget in budgets() {
        let plain = reader(document.as_bytes()).with_memory_budget(budget);
        assert_eq!(read_all(plain.unwrap()).await, expected, "{budget:?}");
        for hint in [0, 1, exact - 1, exact, exact + 1, u64::MAX] {
            let hinted = reader(document.as_bytes())
                .with_length_hint(LengthHint::new(hint))
                .with_memory_budget(budget);
            let statements = read_all(hinted.unwrap()).await;
            assert_eq!(statements, expected, "{budget:?}, hint {hint}");
        }
    }
}

#[test]
fn a_budget_below_the_minimum_is_a_typed_error() {
    let minimum = Reader::<&[u8]>::MINIMUM_MEMORY_BUDGET;
    let budget = MemoryBudget::new(minimum.bytes() - 1);
    let Err(error) = reader(&b""[..]).with_memory_budget(budget) else {
        panic!("a budget below the minimum was accepted");
    };
    assert_eq!((error.requested(), error.minimum()), (budget, minimum));
}
