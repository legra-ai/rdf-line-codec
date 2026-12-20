use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};

use tokio::io::AsyncWrite;

/// An output both the async and the blocking writers accept.
pub trait Sink: io::Write + AsyncWrite + Unpin {}

impl<W: io::Write + AsyncWrite + Unpin> Sink for W {}

/// A discarding writer that counts the bytes it receives, so writers are
/// measured without the cost of an output.
#[derive(Default)]
pub struct ByteCounter {
    bytes: usize,
}

impl ByteCounter {
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    fn take(&mut self, bytes: &[u8]) -> usize {
        self.bytes += bytes.len();
        bytes.len()
    }
}

/// How the in-memory encoders batch their lines: a new buffer per batch, as
/// for a batch that is handed to another thread.
pub struct Batches;

impl Batches {
    pub const QUADS: usize = 1024;
    const QUAD_BYTES: usize = 160;

    pub fn buffer(quads: usize) -> Vec<u8> {
        Vec::with_capacity(quads * Self::QUAD_BYTES)
    }
}

impl io::Write for ByteCounter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(self.take(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl AsyncWrite for ByteCounter {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(self.get_mut().take(bytes)))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}
