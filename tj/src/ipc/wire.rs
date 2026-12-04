//! The frames on the socket: one JSON object per line.

use super::FrameError;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, Lines};

/// What a session sends. Fields a newer build adds are ignored, so `Hello` always reads and the
/// protocol numbers decide.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Up {
    /// The session's first frame. `session` is `host:uuid`, absent before a client gives one.
    Hello {
        protocol: u32,
        build: String,
        session: Option<String>,
    },
    /// The session's driver has the message, so the runtime records its receipt.
    Received { id: String },
}

/// What the runtime sends.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Down {
    /// The runtime's answer to a session's `Hello`, with its process ID.
    Hello {
        protocol: u32,
        build: String,
        process: u32,
    },
    /// The runtime is exiting for a newer build; the session connects again.
    Retiring,
    /// A message to the session that has no receipt yet.
    Deliver { id: String, body: String },
}

/// One side's reading half: whole lines, decoded.
pub(super) struct Frames<R>(Lines<BufReader<R>>);

impl<R: AsyncRead + Unpin> Frames<R> {
    pub(super) fn new(reader: R) -> Self {
        Self(BufReader::new(reader).lines())
    }

    /// The next frame, or `None` once the other side has closed. Cancel-safe: dropping the future
    /// before it finishes loses no line.
    pub(super) async fn next<T: for<'a> Deserialize<'a>>(
        &mut self,
    ) -> Option<Result<T, FrameError>> {
        match self.0.next_line().await {
            Ok(Some(line)) => Some(serde_json::from_str(&line).map_err(FrameError::Decode)),
            Ok(None) => None,
            Err(error) => Some(Err(FrameError::Read(error))),
        }
    }
}

/// The frames one side writes.
pub(super) struct Sink<W>(W);

impl<W: AsyncWrite + Unpin> Sink<W> {
    pub(super) fn new(writer: W) -> Self {
        Self(writer)
    }

    /// Write one frame as a line and flush it.
    pub(super) async fn send<T: Serialize>(&mut self, frame: &T) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(frame).map_err(std::io::Error::other)?;
        line.push(b'\n');
        self.0.write_all(&line).await?;
        self.0.flush().await
    }
}
