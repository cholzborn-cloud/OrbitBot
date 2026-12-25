use axum::extract::ws::{Message, WebSocket};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio_stream::StreamExt;

use crate::computer::Kind;
use crate::runner::App;

pub async fn proxy(app: &Arc<App>, bot_id: &str, socket: WebSocket) -> Result<(), String> {
    // Its browser stays as long as someone looks at it.
    let _watching = app.watching(bot_id);
    match &app.pc.kind {
        Kind::Docker => {
            let (waking, bot) = (app.clone(), bot_id.to_string());
            tokio::task::spawn_blocking(move || waking.wake_computer(&bot))
                .await
                .map_err(|error| error.to_string())??;
            let mut child = Command::new("docker")
                .args([
                    "exec",
                    "--interactive",
                    &crate::sandbox::container_name(bot_id),
                    "socat",
                    "-",
                    // A container that just started needs a moment until its screen answers.
                    "TCP:127.0.0.1:5900,retry=40,interval=0.25",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| format!("screen stream: {error}"))?;
            let reader = child.stdout.take().expect("screen stdout");
            let writer = child.stdin.take().expect("screen stdin");
            forward(socket, reader, writer, Some(child)).await;
            Ok(())
        }
        Kind::Ssh { .. } => {
            let mut command = Command::from(app.pc.ssh(&["-W".into(), "127.0.0.1:5900".into()]));
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| format!("screen stream: {error}"))?;
            let reader = child.stdout.take().expect("screen stdout");
            let writer = child.stdin.take().expect("screen stdin");
            forward(socket, reader, writer, Some(child)).await;
            Ok(())
        }
        Kind::Local | Kind::Mac => {
            Err("Live screen is available for Docker sandboxes and SSH Macs".into())
        }
    }
}

/// The browser side of the stream: a WebSocket, or a stand-in in tests.
trait Socket {
    async fn send(&mut self, message: Message) -> Result<(), axum::Error>;
    async fn next(&mut self) -> Option<Result<Message, axum::Error>>;
}

impl Socket for WebSocket {
    async fn send(&mut self, message: Message) -> Result<(), axum::Error> {
        WebSocket::send(self, message).await
    }

    async fn next(&mut self) -> Option<Result<Message, axum::Error>> {
        StreamExt::next(self).await
    }
}

async fn forward<S, R, W>(mut socket: S, mut reader: R, mut writer: W, mut child: Option<Child>)
where
    S: Socket,
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buffer = vec![0u8; 16 * 1024]; // on the heap, like `mac::read_body`
    loop {
        tokio::select! {
            read = reader.read(&mut buffer) => {
                match read {
                    Ok(0) | Err(_) => break,
                    Ok(size) => {
                        if socket.send(Message::Binary(buffer[..size].to_vec().into())).await.is_err() {
                            break;
                        }
                    }
                }
            }
            message = socket.next() => {
                match message {
                    // A screen that no longer takes input ends the stream: never drop keys and
                    // clicks while the picture goes on.
                    Some(Ok(Message::Binary(bytes))) => {
                        if writer.write_all(&bytes).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(bytes))) => {
                        if socket.send(Message::Pong(bytes)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
    if let Some(child) = child.as_mut() {
        let _ = child.kill().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Sends one input message, then stays open without a word.
    struct OneInput(bool);

    impl Socket for OneInput {
        async fn send(&mut self, _: Message) -> Result<(), axum::Error> {
            Ok(())
        }

        async fn next(&mut self) -> Option<Result<Message, axum::Error>> {
            if std::mem::replace(&mut self.0, true) {
                std::future::pending().await
            } else {
                Some(Ok(Message::Binary(vec![1, 2, 3].into())))
            }
        }
    }

    /// A screen whose input side is gone.
    struct Broken;

    impl AsyncWrite for Broken {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            _: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_screen_that_takes_no_more_input_ends_the_stream() {
        // The picture side stays open and silent; only the input side failed.
        let (_screen, reader) = tokio::io::duplex(64);
        let ended = tokio::time::timeout(
            Duration::from_secs(2),
            forward(OneInput(false), reader, Broken, None),
        )
        .await;
        assert!(ended.is_ok(), "the stream hangs on with a dead input side");
    }
}
