use std::num::NonZeroUsize;
use std::task::Poll;

use rdf_line_codec::{RecordError, RecordReader};
use tokio::io::{AsyncWriteExt, duplex};

fn limit(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

#[tokio::test]
async fn preserves_record_boundaries_and_unterminated_last_record() {
    let mut reader = RecordReader::new(&b"a\r\nb\rc\nlast"[..], limit(4));
    for expected in [b"a".as_slice(), b"b", b"c", b"last"] {
        assert_eq!(reader.next_record().await.unwrap(), Some(expected));
    }
    assert_eq!(reader.next_record().await.unwrap(), None);
}

#[tokio::test]
async fn oversized_unterminated_record_fails_without_waiting_for_eof() {
    let (mut writer, stream) = duplex(8);
    writer.write_all(b"abcde").await.unwrap();
    let mut reader = RecordReader::new(stream, limit(4));
    assert!(matches!(
        reader.next_record().await,
        Err(RecordError::TooLong { limit: 4 })
    ));
    assert!(matches!(
        reader.next_record().await,
        Err(RecordError::Stopped)
    ));
}

#[tokio::test]
async fn cancelling_pending_read_preserves_the_partial_record() {
    let (mut writer, stream) = duplex(8);
    writer.write_all(b"ab").await.unwrap();
    let mut reader = RecordReader::new(stream, limit(4));
    {
        let mut next = std::pin::pin!(reader.next_record());
        std::future::poll_fn(|cx| {
            assert!(next.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
    }
    writer.write_all(b"cd\n").await.unwrap();
    assert_eq!(
        reader.next_record().await.unwrap(),
        Some(b"abcd".as_slice())
    );
}

#[tokio::test]
async fn paused_consumer_bounds_source_read_ahead() {
    let input = vec![b'\n'; 16_384];
    let mut reader = RecordReader::new(input.as_slice(), limit(8));
    assert_eq!(reader.next_record().await.unwrap(), Some(b"".as_slice()));
    // The pull API reads at most its documented fixed input buffer per fill.
    assert_eq!(
        reader.source().len(),
        input.len() - RecordReader::<&[u8]>::READ_AHEAD_BYTES
    );
}
