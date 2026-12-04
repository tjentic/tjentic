//! The runtime's side of the socket.

use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, Write},
};

use interprocess::local_socket::{
    GenericFilePath, ListenerOptions, ToFsName,
    tokio::{Listener as Socket, Stream, prelude::*},
};
use newtype_uuid::TypedUuid;
use thiserror::Error;
use tokio::io::{ReadHalf, WriteHalf};

use super::{
    BUILD, FrameError, PROTOCOL,
    endpoint::{Endpoint, SocketPath},
    wire::{Down, Frames, Up, send},
};
use crate::domain::{
    message::Message,
    session::{Handle, HandleError},
};

/// The runtime's socket, open while it holds the lock. Dropping it removes the socket file and
/// then releases the lock, so no other runtime can bind before the file is gone.
pub struct Listener {
    // Declared first so it drops first: the socket file goes while the lock is still held.
    socket: Socket,
    path: SocketPath,
    _lock: File,
}

/// The runtime couldn't start listening.
#[derive(Debug, Error)]
pub enum ListenError {
    /// Another runtime holds the lock, so this one exits.
    #[error("another runtime is running")]
    Locked,
    /// The lock file couldn't be opened or locked.
    #[error("cannot take the runtime's lock")]
    Lock(#[source] io::Error),
    /// The socket couldn't be bound.
    #[error("cannot listen on the runtime's socket")]
    Bind(#[source] io::Error),
}

impl Listener {
    /// Take the lock, then bind the socket, replacing a file a crashed runtime left: only the lock
    /// holder removes it, so a live runtime's socket is never removed. Call it inside a tokio
    /// runtime.
    pub fn bind(endpoint: &Endpoint) -> Result<Self, ListenError> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(endpoint.lock())
            .map_err(ListenError::Lock)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(ListenError::Locked),
            Err(TryLockError::Error(error)) => return Err(ListenError::Lock(error)),
        }
        let name = endpoint
            .socket()
            .as_path()
            .to_fs_name::<GenericFilePath>()
            .map_err(ListenError::Bind)?;
        let socket = ListenerOptions::new()
            .name(name)
            .try_overwrite(true)
            .create_tokio()
            .map_err(ListenError::Bind)?;
        // A session whose environment names another runtime folder finds the socket here.
        if let Some(path) = endpoint.socket().as_path().to_str() {
            lock.set_len(0).map_err(ListenError::Lock)?;
            (&lock)
                .write_all(path.as_bytes())
                .map_err(ListenError::Lock)?;
        }
        Ok(Self {
            socket,
            path: endpoint.socket().clone(),
            _lock: lock,
        })
    }

    /// Whether sessions can still reach this listener: on Unix, whether its socket file is still
    /// there, which the end of a login session can remove with the runtime's folder. A named pipe
    /// has no file, so on Windows it always is.
    pub fn reachable(&self) -> bool {
        cfg!(windows) || self.path.as_path().exists()
    }

    /// Leave the socket's path alone when this listener drops: once its file is gone, another
    /// runtime may have bound a socket there.
    pub fn forsake(&mut self) {
        self.socket.do_not_reclaim_name_on_drop();
    }

    /// The next session to connect. Cancel-safe.
    pub async fn accept(&self) -> io::Result<Peer> {
        let (reader, writer) = tokio::io::split(self.socket.accept().await?);
        Ok(Peer {
            frames: Frames::new(reader),
            writer,
        })
    }
}

/// One session's connection, as the runtime sees it.
pub struct Peer {
    frames: Frames<ReadHalf<Stream>>,
    writer: WriteHalf<Stream>,
}

/// What a session said first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Greeting {
    /// The protocol it speaks.
    pub protocol: u32,
    /// Its build.
    pub build: String,
    /// The conversation it holds, once its client gave one.
    pub session: Option<Handle>,
}

/// A session's frame couldn't be read.
#[derive(Debug, Error)]
pub enum ReceiveError {
    /// The session closed the connection.
    #[error("the session closed the connection")]
    Closed,
    /// The frame couldn't be read.
    #[error(transparent)]
    Frame(FrameError),
    /// The session sent a frame where another belongs: a receipt before its greeting, or a
    /// second greeting.
    #[error("the session sent a frame out of order")]
    OutOfOrder,
    /// The session named its conversation in a form TJ doesn't read.
    #[error("the session named its conversation as {session:?}")]
    Session {
        /// What it sent.
        session: String,
        /// Why it was refused.
        source: HandleError,
    },
    /// A receipt named something that isn't a message ID.
    #[error("the session acknowledged {id:?}, which isn't a message ID")]
    Id {
        /// What it sent.
        id: String,
        /// Why it isn't one.
        source: newtype_uuid::ParseError,
    },
}

impl Peer {
    /// The session's first frame.
    pub async fn greeting(&mut self) -> Result<Greeting, ReceiveError> {
        match self.frames.next::<Up>().await {
            None => Err(ReceiveError::Closed),
            Some(Err(error)) => Err(ReceiveError::Frame(error)),
            Some(Ok(Up::Hello {
                protocol,
                build,
                session,
            })) => {
                let session = session
                    .map(|text| {
                        Handle::parse(&text).map_err(|source| ReceiveError::Session {
                            session: text,
                            source,
                        })
                    })
                    .transpose()?;
                Ok(Greeting {
                    protocol,
                    build,
                    session,
                })
            }
            Some(Ok(Up::Received { .. })) => Err(ReceiveError::OutOfOrder),
        }
    }

    /// Answer the greeting with this runtime's protocol, build and process ID.
    pub async fn welcome(&mut self, process: u32) -> io::Result<()> {
        let hello = Down::Hello {
            protocol: PROTOCOL,
            build: BUILD.to_owned(),
            process,
        };
        send(&mut self.writer, &hello).await
    }

    /// Tell the session this runtime is exiting for a newer build.
    pub async fn retire(&mut self) -> io::Result<()> {
        send(&mut self.writer, &Down::Retiring).await
    }

    /// Give the session a message.
    pub async fn deliver(&mut self, message: &Message) -> io::Result<()> {
        let frame = Down::Deliver {
            id: message.id().to_string(),
            body: message.body().as_str().to_owned(),
        };
        send(&mut self.writer, &frame).await
    }

    /// The next message the session says it has. Cancel-safe.
    pub async fn receipt(&mut self) -> Result<TypedUuid<Message>, ReceiveError> {
        match self.frames.next::<Up>().await {
            None => Err(ReceiveError::Closed),
            Some(Err(error)) => Err(ReceiveError::Frame(error)),
            Some(Ok(Up::Received { id })) => {
                id.parse().map_err(|source| ReceiveError::Id { id, source })
            }
            Some(Ok(Up::Hello { .. })) => Err(ReceiveError::OutOfOrder),
        }
    }
}
