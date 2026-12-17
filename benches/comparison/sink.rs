use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};

use tokio::io::AsyncWrite;

/// A discarding writer that counts the lines it receives, so writers are
/// measured without the output buffer and compared on equal output.
#[derive(Default)]
pub struct LineCounter {
    lines: usize,
}

impl LineCounter {
    pub fn lines(&self) -> usize {
        self.lines
    }

    fn take(&mut self, bytes: &[u8]) -> usize {
        self.lines += bytes.iter().filter(|&&byte| byte == b'\n').count();
        bytes.len()
    }
}

impl io::Write for LineCounter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(self.take(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl AsyncWrite for LineCounter {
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
