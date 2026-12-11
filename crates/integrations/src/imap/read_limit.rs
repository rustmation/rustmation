use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Bound the decoded IMAP stream so an unsolicited or misdeclared literal
/// cannot grow the protocol parser's receive buffer past the configured limit.
#[derive(Debug)]
pub(super) struct ReadLimit<T> {
    stream: T,
    remaining: usize,
}

impl<T> ReadLimit<T> {
    pub(super) fn new(stream: T, limit: usize) -> Self {
        Self {
            stream,
            remaining: limit,
        }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for ReadLimit<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if buffer.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        let limit = self.remaining.min(buffer.remaining());
        if limit == 0 {
            return Poll::Ready(Err(io::Error::other("IMAP response byte budget exceeded")));
        }
        let mut bounded = ReadBuf::new(buffer.initialize_unfilled_to(limit));
        match Pin::new(&mut self.stream).poll_read(cx, &mut bounded) {
            Poll::Ready(Ok(())) => {
                let count = bounded.filled().len();
                self.remaining -= count;
                buffer.advance(count);
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for ReadLimit<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[tokio::test]
async fn bounds_read_even_when_the_server_sends_more_bytes() {
    use tokio::io::AsyncReadExt;

    let mut stream = ReadLimit::new(&b"0123456789"[..], 5);
    let mut bytes = Vec::new();
    let error = stream.read_to_end(&mut bytes).await.unwrap_err();
    assert_eq!(bytes, b"01234");
    assert_eq!(error.to_string(), "IMAP response byte budget exceeded");
}
