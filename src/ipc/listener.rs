//! The runtime's side of the socket.

#[cfg(unix)]
use std::io::{Seek, SeekFrom, Write};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    path::PathBuf,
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
    wire::{Down, Frames, Held, PluginError, Refusal, Sink, Up},
};
use crate::{
    domain::{
        message::Message,
        plugin::{
            Plugin,
            ports::HoldError,
            replica::{Place, Replica},
        },
        session::{Handle, HandleError},
    },
    plugins::revisions::copies::Archives,
};

/// Why sessions can no longer reach a listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// Its socket file is gone.
    Socket,
    /// Its state folder was replaced, so its lock file is no longer the one it holds.
    State,
    /// Its state folder was removed, and its lock file with it.
    Removed,
}

/// The runtime's socket, open while it holds the lock. Dropping it removes the socket file and
/// then releases the lock, so no other runtime can bind before the file is gone.
pub struct Listener {
    // Declared first so it drops first: the socket file goes while the lock is still held.
    socket: Socket,
    path: SocketPath,
    lock: File,
    #[cfg(windows)]
    record: PathBuf,
    #[cfg(unix)]
    lock_path: PathBuf,
}

impl Drop for Listener {
    /// Clear the recorded socket while the lock is still held, so no session tries it later.
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = self.lock.set_len(0);
        #[cfg(windows)]
        let _ = std::fs::remove_file(&self.record);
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
    /// The socket's path couldn't be written where sessions look for it.
    #[error("cannot record the runtime's socket")]
    Record(#[source] io::Error),
}

/// No session could be accepted, as when the process is out of file handles.
#[derive(Debug, Error)]
pub enum AcceptError {
    /// The socket's accept failed.
    #[error("cannot accept a session")]
    Accept(#[source] io::Error),
}

/// A frame to a session couldn't be written, so the session has gone. Welcoming, retiring and
/// delivering share it: each writes one frame.
#[derive(Debug, Error)]
pub enum ReplyError {
    /// The write failed.
    #[error("cannot write to the session")]
    Write(#[source] io::Error),
}

/// The runtime, still holding its lock, couldn't listen again.
#[derive(Debug, Error)]
pub enum RebindError {
    /// The socket couldn't be bound.
    #[error("cannot listen on the runtime's socket")]
    Bind(#[source] io::Error),
    /// The socket's path couldn't be written where sessions look for it.
    #[error("cannot record the runtime's socket")]
    Record(#[source] io::Error),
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
        let (socket, path) = Self::listen(endpoint).map_err(ListenError::Bind)?;
        Self::record(&lock, endpoint, &path).map_err(ListenError::Record)?;
        Ok(Self {
            socket,
            path,
            lock,
            #[cfg(windows)]
            record: endpoint.record(),
            #[cfg(unix)]
            lock_path: endpoint.lock().to_path_buf(),
        })
    }

    /// Bind again, at `endpoint`'s socket, once this listener's socket file has gone, as when a
    /// login session's end removes the runtime's folder. It still holds the lock, so no other
    /// runtime can have bound there. Call it inside a tokio runtime.
    pub fn rebind(&mut self, endpoint: &Endpoint) -> Result<(), RebindError> {
        let (socket, path) = Self::listen(endpoint).map_err(RebindError::Bind)?;
        // The old socket's file is gone; whatever has its path now isn't this listener's.
        self.forsake();
        self.socket = socket;
        self.path = path;
        Self::record(&self.lock, endpoint, &self.path).map_err(RebindError::Record)
    }

    /// Where it listens.
    pub fn socket(&self) -> &SocketPath {
        &self.path
    }

    /// Bind `endpoint`'s socket, replacing a file a crashed runtime left, and return where it is.
    fn listen(endpoint: &Endpoint) -> io::Result<(Socket, SocketPath)> {
        let own = endpoint.socket().clone();
        match Self::listen_at(endpoint, &own) {
            // Sessions still hold the pipe of a runtime that has gone, and Windows makes no new
            // one of its name until they end. This one holds the lock, so none runs there.
            #[cfg(windows)]
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                let fresh = endpoint.fresh_socket();
                Ok((Self::listen_at(endpoint, &fresh)?, fresh))
            }
            bound => Ok((bound?, own)),
        }
    }

    /// Bind the socket `path`, which only `endpoint`'s user can open.
    fn listen_at(endpoint: &Endpoint, path: &SocketPath) -> io::Result<Socket> {
        Self::options(endpoint, path)?.create_tokio()
    }

    #[cfg_attr(
        unix,
        allow(unused_variables, reason = "a Unix socket's folder is private")
    )]
    pub(crate) fn options<'a>(
        endpoint: &Endpoint,
        path: &'a SocketPath,
    ) -> io::Result<ListenerOptions<'a>> {
        let name = path.as_path().to_fs_name::<GenericFilePath>()?;
        let options = ListenerOptions::new().name(name).try_overwrite(true);
        // The pipe admits its user alone; a Unix socket's folder already does.
        #[cfg(windows)]
        let options = {
            use interprocess::os::windows::{
                local_socket::ListenerOptionsExt, security_descriptor::SecurityDescriptor,
            };

            let text = widestring::U16CString::from_str(endpoint.private_pipe())
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
            options.security_descriptor(SecurityDescriptor::deserialize(&text)?)
        };
        Ok(options)
    }

    /// Write the socket's `path` into the held lock file, where a session whose environment names
    /// another runtime folder finds it.
    #[cfg(unix)]
    fn record(mut lock: &File, _: &Endpoint, path: &SocketPath) -> io::Result<()> {
        // From the start, since a rebind writes again through the same handle.
        lock.set_len(0)?;
        lock.seek(SeekFrom::Start(0))?;
        lock.write_all(path.as_bytes())
    }

    /// Write the pipe's `path` beside the lock file, which nothing else can read while it is held.
    #[cfg(windows)]
    fn record(_: &File, endpoint: &Endpoint, path: &SocketPath) -> io::Result<()> {
        std::fs::write(endpoint.record(), path.as_bytes())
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
            match std::fs::metadata(&self.lock_path) {
                Ok(named) if (held.dev(), held.ino()) == (named.dev(), named.ino()) => None,
                Ok(_) => Some(Lost::State),
                Err(_) if self.lock_path.parent().is_some_and(std::path::Path::exists) => {
                    Some(Lost::State)
                }
                Err(_) => Some(Lost::Removed),
            }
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
    pub async fn accept(&self) -> Result<Peer, AcceptError> {
        let stream = self.socket.accept().await.map_err(AcceptError::Accept)?;
        let (reader, writer) = tokio::io::split(stream);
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
    /// Whether it has nothing new for the runtime to poll.
    pub quiet: bool,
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
    /// The session sent a request before its greeting.
    #[error("the session sent a request before its greeting")]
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

/// A session's request couldn't be read.
#[derive(Debug, Error)]
pub enum RequestError {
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
    /// A hold named a download address that isn't a URL.
    #[error("the session asked to download plugins from an address that isn't a URL")]
    Address(#[source] url::ParseError),
    /// A hold named something that isn't a plugin at a pin.
    #[error("the session asked to hold a plugin TJ can't read")]
    Plugin(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// A hold named a Codex profile by a relative path, which the runtime's folder would resolve.
    #[error("the session's Codex profile {} isn't an absolute path", path.display())]
    Profile {
        /// What it sent.
        path: PathBuf,
    },
}

/// What a session asks of the runtime after its greeting.
#[derive(Debug)]
pub enum Request {
    /// The session's driver has the message.
    Received(TypedUuid<Message>),
    /// Hold these plugins at their pins for the session's process.
    Hold(Box<Holding>),
    /// Keep the computer awake a little longer.
    Linger,
}

/// A session's request to hold plugins at their pins.
#[derive(Debug)]
pub struct Holding {
    /// The process that holds them.
    pub process: u32,
    /// Where they are wanted.
    pub place: Place,
    /// Where they are downloaded from.
    pub archives: Archives,
    /// Each plugin at its pin.
    pub plugins: Vec<Plugin>,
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
                quiet,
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
                    quiet,
                })
            }
            Some(Ok(Up::Received { .. } | Up::Hold { .. } | Up::Linger)) => {
                Err(GreetingError::OutOfOrder)
            }
        }
    }

    /// Answer the greeting with this runtime's protocol, build and process ID, and the name of its
    /// `store`, by which a session tells whether it uses the same one.
    pub async fn welcome(&mut self, process: u32, store: &str) -> Result<(), ReplyError> {
        let hello = Down::Hello {
            protocol: PROTOCOL,
            build: BUILD.to_owned(),
            process,
            store: Some(store.to_owned()),
        };
        self.writer.send(&hello).await.map_err(ReplyError::Write)
    }

    /// Tell the session this runtime is exiting for a newer build.
    pub async fn retire(&mut self) -> Result<(), ReplyError> {
        self.writer
            .send(&Down::Retiring)
            .await
            .map_err(ReplyError::Write)
    }

    /// Give the session a message.
    pub async fn deliver(&mut self, message: &Message) -> Result<(), ReplyError> {
        let frame = Down::Deliver {
            id: message.id().to_string(),
            body: message.body().as_str().to_owned(),
        };
        self.writer.send(&frame).await.map_err(ReplyError::Write)
    }

    /// The session's next request: a message it has, or plugins to hold. Cancel-safe.
    pub async fn request(&mut self) -> Result<Request, RequestError> {
        match self.frames.next::<Up>().await {
            None => Err(RequestError::Closed),
            Some(Err(error)) => Err(RequestError::Frame(error)),
            Some(Ok(Up::Received { id })) => id
                .parse()
                .map(Request::Received)
                .map_err(|source| RequestError::Id { id, source }),
            Some(Ok(Up::Hold {
                process,
                codex_home,
                api,
                token,
                plugins,
            })) => {
                let api = url::Url::parse(&api).map_err(RequestError::Address)?;
                let plugins = plugins
                    .into_iter()
                    .map(Plugin::try_from)
                    .collect::<Result<_, _>>()
                    .map_err(|error: PluginError| RequestError::Plugin(error.into()))?;
                let place = match codex_home.map(PathBuf::from) {
                    None => Place::Own,
                    Some(home) if home.is_absolute() => Place::Codex(home),
                    Some(path) => return Err(RequestError::Profile { path }),
                };
                Ok(Request::Hold(Box::new(Holding {
                    process,
                    place,
                    archives: Archives::new(api, token),
                    plugins,
                })))
            }
            Some(Ok(Up::Linger)) => Ok(Request::Linger),
            Some(Ok(Up::Hello { .. })) => Err(RequestError::OutOfOrder),
        }
    }

    /// Say that the computer is kept awake a little longer, where it can be.
    pub async fn answer_linger(&mut self) -> Result<(), ReplyError> {
        self.writer
            .send(&Down::Lingering)
            .await
            .map_err(ReplyError::Write)
    }

    /// Answer a hold: the copies held, or why none are.
    pub async fn answer_hold(
        &mut self,
        held: &Result<Vec<Replica>, HoldError>,
    ) -> Result<(), ReplyError> {
        let frame = match held {
            Ok(replicas) => match replicas.iter().map(Held::try_from).collect() {
                Ok(copies) => Down::Held { copies },
                Err(error) => Down::Refused {
                    refusal: Refusal::Unavailable {
                        cause: error.to_string(),
                    },
                },
            },
            Err(error) => Down::Refused {
                refusal: Refusal::new(error),
            },
        };
        self.writer.send(&frame).await.map_err(ReplyError::Write)
    }
}
