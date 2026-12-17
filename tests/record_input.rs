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

#[tokio::test]
async fn records_lent_from_the_buffer_and_assembled_across_refills_agree() {
    let buffer = RecordReader::<&[u8]>::READ_AHEAD_BYTES;
    let lines: Vec<Vec<u8>> = (0..12)
        .map(|index| vec![b'a' + index; buffer / 3 + usize::from(index) * 37])
        .collect();
    let mut text = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        text.extend_from_slice(line);
        text.extend_from_slice(if index % 2 == 0 { b"\r\n" } else { b"\n" });
    }
    let mut reader = RecordReader::new(text.as_slice(), limit(buffer * 2));
    for line in &lines {
        assert_eq!(reader.next_record().await.unwrap(), Some(line.as_slice()));
    }
    assert_eq!(reader.next_record().await.unwrap(), None);
}

#[tokio::test]
async fn crlf_split_by_a_refill_ends_one_record() {
    let (mut writer, stream) = duplex(64);
    let mut reader = RecordReader::new(stream, limit(8));
    writer.write_all(b"ab\r").await.unwrap();
    assert_eq!(reader.next_record().await.unwrap(), Some(b"ab".as_slice()));
    writer.write_all(b"\ncd\n").await.unwrap();
    drop(writer);
    assert_eq!(reader.next_record().await.unwrap(), Some(b"cd".as_slice()));
    assert_eq!(reader.next_record().await.unwrap(), None);
}
