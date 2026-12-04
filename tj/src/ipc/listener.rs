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
    endpoint::Endpoint,
    wire::{Down, Frames, Sink, Up},
};
use crate::domain::{
    message::Message,
    session::{Handle, HandleError},
};

/// Why sessions can no longer reach a listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// Its socket file is gone.
    Socket,
    /// Its state folder was replaced, so its lock file is no longer the one it holds.
    State,
}

/// The runtime's socket, open while it holds the lock. Dropping it removes the socket file and
/// then releases the lock, so no other runtime can bind before the file is gone.
pub struct Listener {
    // Declared first so it drops first: the socket file goes while the lock is still held.
    socket: Socket,
    #[cfg(unix)]
    path: super::endpoint::SocketPath,
    lock: File,
    #[cfg(unix)]
    lock_path: std::path::PathBuf,
}

impl Drop for Listener {
    /// Clear the recorded socket while the lock is still held, so no session tries it later.
    fn drop(&mut self) {
        let _ = self.lock.set_len(0);
    }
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
        let socket = Self::listen(endpoint)?;
        Self::record(&lock, endpoint)?;
        Ok(Self {
            socket,
            #[cfg(unix)]
            path: endpoint.socket().clone(),
            lock,
            #[cfg(unix)]
            lock_path: endpoint.lock().to_path_buf(),
        })
    }

    /// Bind again, at `endpoint`'s socket, once this listener's socket file has gone, as when a
    /// login session's end removes the runtime's folder. It still holds the lock, so no other
    /// runtime can have bound there. Call it inside a tokio runtime.
    pub fn rebind(&mut self, endpoint: &Endpoint) -> Result<(), ListenError> {
        let socket = Self::listen(endpoint)?;
        // The old socket's file is gone; whatever has its path now isn't this listener's.
        self.forsake();
        self.socket = socket;
        #[cfg(unix)]
        {
            self.path = endpoint.socket().clone();
        }
        Self::record(&self.lock, endpoint)
    }

    /// Bind `endpoint`'s socket, replacing a file a crashed runtime left.
    fn listen(endpoint: &Endpoint) -> Result<Socket, ListenError> {
        let name = endpoint
            .socket()
            .as_path()
            .to_fs_name::<GenericFilePath>()
            .map_err(ListenError::Bind)?;
        let options = ListenerOptions::new().name(name).try_overwrite(true);
        // The pipe admits its user alone; a Unix socket's folder already does.
        #[cfg(windows)]
        let options = {
            use interprocess::os::windows::{
                local_socket::ListenerOptionsExt, security_descriptor::SecurityDescriptor,
            };

            let text =
                widestring::U16CString::from_str(endpoint.private_pipe()).map_err(|error| {
                    ListenError::Bind(io::Error::new(io::ErrorKind::InvalidInput, error))
                })?;
            options.security_descriptor(
                SecurityDescriptor::deserialize(&text).map_err(ListenError::Bind)?,
            )
        };
        options.create_tokio().map_err(ListenError::Bind)
    }

    /// Write the socket's path into the held lock file, where a session whose environment names
    /// another runtime folder finds it.
    fn record(lock: &File, endpoint: &Endpoint) -> Result<(), ListenError> {
        if let Some(path) = endpoint.socket().as_path().to_str() {
            lock.set_len(0).map_err(ListenError::Lock)?;
            let mut lock = lock;
            lock.write_all(path.as_bytes()).map_err(ListenError::Lock)?;
        }
        Ok(())
    }

    /// Why sessions can no longer reach this listener for its state folder, if they can't. On
    /// Unix its socket file can go, as when a login session's end removes the runtime's folder,
    /// and its lock file can stop being the one it holds, as when the state folder is deleted
    /// and made again. A named pipe has no file, so on Windows it is never lost.
    pub fn lost(&self) -> Option<Lost> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;

            if !self.path.as_path().exists() {
                return Some(Lost::Socket);
            }
            let held = self.lock.metadata().ok()?;
            let named = std::fs::metadata(&self.lock_path);
            let same =
                named.is_ok_and(|named| (held.dev(), held.ino()) == (named.dev(), named.ino()));
            (!same).then_some(Lost::State)
        }
        #[cfg(windows)]
        None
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
            writer: Sink::new(writer),
        })
    }
}

/// One session's connection, as the runtime sees it.
pub struct Peer {
    frames: Frames<ReadHalf<Stream>>,
    writer: Sink<WriteHalf<Stream>>,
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

/// A session's greeting couldn't be read.
#[derive(Debug, Error)]
pub enum GreetingError {
    /// The session closed the connection.
    #[error("the session closed the connection")]
    Closed,
    /// The frame couldn't be read.
    #[error(transparent)]
    Frame(FrameError),
    /// The session sent a receipt before its greeting.
    #[error("the session sent a receipt before its greeting")]
    OutOfOrder,
    /// The session named its conversation in a form TJ doesn't read.
    #[error("the session named its conversation as {session:?}")]
    Session {
        /// What it sent.
        session: String,
        /// Why it was refused.
        source: HandleError,
    },
}

/// A session's receipt couldn't be read.
#[derive(Debug, Error)]
pub enum ReceiptError {
    /// The session closed the connection.
    #[error("the session closed the connection")]
    Closed,
    /// The frame couldn't be read.
    #[error(transparent)]
    Frame(FrameError),
    /// The session sent a second greeting.
    #[error("the session sent a second greeting")]
    OutOfOrder,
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
    pub async fn greeting(&mut self) -> Result<Greeting, GreetingError> {
        match self.frames.next::<Up>().await {
            None => Err(GreetingError::Closed),
            Some(Err(error)) => Err(GreetingError::Frame(error)),
            Some(Ok(Up::Hello {
                protocol,
                build,
                session,
            })) => {
                let session = session
                    .map(|text| {
                        Handle::parse(&text).map_err(|source| GreetingError::Session {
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
            Some(Ok(Up::Received { .. })) => Err(GreetingError::OutOfOrder),
        }
    }

    /// Answer the greeting with this runtime's protocol, build and process ID.
    pub async fn welcome(&mut self, process: u32) -> io::Result<()> {
        let hello = Down::Hello {
            protocol: PROTOCOL,
            build: BUILD.to_owned(),
            process,
        };
        self.writer.send(&hello).await
    }

    /// Tell the session this runtime is exiting for a newer build.
    pub async fn retire(&mut self) -> io::Result<()> {
        self.writer.send(&Down::Retiring).await
    }

    /// Give the session a message.
    pub async fn deliver(&mut self, message: &Message) -> io::Result<()> {
        let frame = Down::Deliver {
            id: message.id().to_string(),
            body: message.body().as_str().to_owned(),
        };
        self.writer.send(&frame).await
    }

    /// The next message the session says it has. Cancel-safe.
    pub async fn receipt(&mut self) -> Result<TypedUuid<Message>, ReceiptError> {
        match self.frames.next::<Up>().await {
            None => Err(ReceiptError::Closed),
            Some(Err(error)) => Err(ReceiptError::Frame(error)),
            Some(Ok(Up::Received { id })) => {
                id.parse().map_err(|source| ReceiptError::Id { id, source })
            }
            Some(Ok(Up::Hello { .. })) => Err(ReceiptError::OutOfOrder),
        }
    }
}
