//! The local socket between session processes and the background runtime: a Unix socket, or a
//! named pipe on Windows.
//!
//! [`endpoint`] says where the runtime listens and where its lock is, [`listener`] is the
//! runtime's side and [`link`] a session's. Each side's first frame says which protocol it speaks
//! and which build it is.

use thiserror::Error;

pub mod endpoint;
pub mod link;
pub mod listener;
mod wire;

/// The number both sides send first, raised on any change a build of the other side can't read.
pub const PROTOCOL: u32 = 1;

/// This build of `tj`, as each side names itself in its first frame.
pub const BUILD: &str = env!("CARGO_PKG_VERSION");

/// Reading a frame failed.
#[derive(Debug, Error)]
pub enum FrameError {
    /// The socket couldn't be read.
    #[error("cannot read the local socket")]
    Read(#[source] std::io::Error),
    /// A line wasn't a frame this build knows.
    #[error("the other side sent a frame this build can't read")]
    Decode(#[source] serde_json::Error),
}
