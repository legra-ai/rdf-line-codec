//! Writing a record and flushing the sink are separate, resumable steps.

use std::{
    future::{Future, poll_fn},
    io,
    num::NonZeroUsize,
    pin::{Pin, pin},
    task::{Context, Poll},
};

use rdf_line_codec::{
    IriView, LineWriter, ObjectView, RdfVersion, SubjectView, TripleView, WriteError,
};
use tokio::io::{AsyncReadExt, AsyncWrite, BufWriter, duplex};

const LINE: &[u8] = b"<urn:s> <urn:p> <urn:o> .\n";

/// Counts flushes, and leaves the first `pending` of them unfinished.
#[derive(Default)]
struct Sink {
    bytes: Vec<u8>,
    flushes: usize,
    pending: usize,
}

impl AsyncWrite for Sink {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.bytes.extend_from_slice(bytes);
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.pending > 0 {
            self.pending -= 1;
            return Poll::Pending;
        }
        self.flushes += 1;
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(context)
    }
}

fn triple() -> TripleView<'static> {
    let iri = |text| IriView::parse(text).unwrap();
    TripleView::new(
        SubjectView::Iri(iri("urn:s")),
        iri("urn:p"),
        ObjectView::Iri(iri("urn:o")),
    )
}

fn writer<W: AsyncWrite + Unpin>(sink: W) -> LineWriter<W> {
    LineWriter::new(sink, RdfVersion::V12, NonZeroUsize::new(128).unwrap(), 0)
}

async fn cancel_while_pending(future: impl Future) {
    let mut future = pin!(future);
    poll_fn(|context| {
        assert!(future.as_mut().poll(context).is_pending());
        Poll::Ready(())
    })
    .await;
}

#[tokio::test]
async fn writing_records_leaves_flushing_to_the_caller() {
    let mut writer = writer(Sink::default());
    for _ in 0..3 {
        writer.stage_ntriple(triple()).unwrap();
        writer.write_staged().await.unwrap();
    }
    writer.flush().await.unwrap();
    let sink = writer.into_inner().unwrap();
    assert_eq!((sink.bytes, sink.flushes), (LINE.repeat(3), 1));
}

#[tokio::test]
async fn written_records_stay_in_a_buffered_sink_until_the_flush() {
    let mut writer = writer(BufWriter::new(Sink::default()));
    writer.stage_ntriple(triple()).unwrap();
    writer.write_staged().await.unwrap();
    let sink = writer.into_inner().unwrap();
    assert_eq!(sink.buffer(), LINE);
    assert!(sink.get_ref().bytes.is_empty());
}

#[tokio::test]
async fn a_cancelled_write_resumes_without_losing_or_repeating_bytes() {
    let (sink, mut source) = duplex(3);
    let mut writer = writer(sink);
    writer.stage_ntriple(triple()).unwrap();
    cancel_while_pending(writer.write_staged()).await;
    assert!(matches!(
        writer.stage_ntriple(triple()),
        Err(WriteError::PendingRecord)
    ));
    let mut output = vec![0; LINE.len()];
    let (written, read) = tokio::join!(writer.write_staged(), source.read_exact(&mut output));
    written.unwrap();
    read.unwrap();
    assert_eq!(output, LINE);
    writer.stage_ntriple(triple()).unwrap();
}

#[tokio::test]
async fn a_cancelled_flush_has_written_its_record_and_can_be_repeated() {
    let mut writer = writer(Sink {
        pending: 1,
        ..Sink::default()
    });
    writer.stage_ntriple(triple()).unwrap();
    cancel_while_pending(writer.flush()).await;
    writer.flush().await.unwrap();
    let sink = writer.into_inner().unwrap();
    assert_eq!((sink.bytes.as_slice(), sink.flushes), (LINE, 1));
}
