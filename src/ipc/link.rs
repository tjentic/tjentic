//! A session's side of the socket: connecting, starting the runtime when none answers, and the
//! messages it delivers.

use std::{
    error::Error as StdError,
    ffi::{OsStr, OsString},
    fmt,
    fs::{File, OpenOptions},
    io::{self, Read as _, Seek as _, SeekFrom},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

use interprocess::local_socket::tokio::{Stream, prelude::*};
#[cfg(unix)]
use interprocess::local_socket::{GenericFilePath, ToFsName};
use newtype_uuid::TypedUuid;
use process_wrap::std::{ChildWrapper, CommandWrap};
use thiserror::Error;
use tokio::{
    io::{ReadHalf, WriteHalf},
    time::{Instant, sleep, timeout},
};

use super::{
    BUILD, FrameError, PROTOCOL,
    endpoint::{Endpoint, SocketPath},
    wire::{Down, Frames, Pinned, Sink, Up},
};
use crate::{
    domain::{
        message::{Body, EmptyBody, Message},
        plugin::{
            Plugin,
            ports::{HoldError, Revisions},
            replica::{Place, Replica},
        },
        session::{Handle, Wrapper, ports::ProcessTableError},
    },
    folders::PathExt as _,
    plugins::revisions::copies::Archives,
    processes::{EndRuntimeError, Table},
    sqlite::Store,
};

/// How long a session keeps trying to reach a runtime it started.
const PATIENCE: Duration = Duration::from_secs(5);

/// The first wait between tries, doubled after each up to `LAST_WAIT`.
const FIRST_WAIT: Duration = Duration::from_millis(50);

/// The longest wait between tries, so a runtime ready late in the five seconds is still found.
const LAST_WAIT: Duration = Duration::from_millis(400);
/// How long the last try, at the deadline, has to connect and read the runtime's greeting.
const LAST_TRY: Duration = Duration::from_millis(500);

/// How long a pipe has to accept, longer than a runtime takes between two sessions.
#[cfg(windows)]
const ACCEPT: Duration = Duration::from_millis(200);

/// Where a runtime writes its errors, in its state folder.
const LOG: &str = "store-runtime.log";

/// What a runtime says as it fails, before its reason: its process ID tells whoever started it
/// which line of the log it shares with others is its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Failure {
    process: u32,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "runtime {} failed", self.process)
    }
}

impl Failure {
    /// The failure of the runtime `process`.
    pub fn of(process: u32) -> Self {
        Self { process }
    }

    /// The reason `line` gives for it.
    fn reason(self, line: &str) -> Option<&str> {
        line.split_once(&format!("{self}: "))
            .map(|(_, reason)| reason)
    }
}

/// Connects a session to the runtime for its state folder, starting one when none answers.
#[derive(Debug, Clone)]
pub struct Connector {
    endpoint: Endpoint,
    program: PathBuf,
    arguments: Vec<OsString>,
    folder: PathBuf,
    quiet: bool,
}

/// A runtime this started, and where its lines in the log it shares with others begin.
struct Started {
    child: Box<dyn ChildWrapper>,
    log: u64,
}

/// The session couldn't reach a runtime it can talk to.
#[derive(Debug, Error)]
pub enum ConnectError {
    /// The runtime couldn't be started.
    #[error("cannot start the runtime {}", program.display())]
    Start {
        /// The program it ran.
        program: PathBuf,
        /// Why it failed.
        source: io::Error,
    },
    /// The runtime this started failed, for the reason it gave in `store-runtime.log`.
    #[error("TJ's background runtime failed to start: {reason}")]
    Failed {
        /// Its own line, or how it ended when it wrote none.
        reason: String,
    },
    /// The runtime that answers uses another store than this build's, and can't be ended.
    #[error(
        "the background runtime {process} uses the store of another tj, and tj can't end it; end it yourself and try again"
    )]
    Outdated {
        /// Its process ID.
        process: u32,
        /// Why.
        source: EndRuntimeError,
    },
    /// No runtime answered within five seconds of the first try, or of ending an older one.
    #[error("no runtime answered within {} seconds; see store-runtime.log in TJ's state folder", PATIENCE.as_secs())]
    Timeout,
    /// The runtime speaks another protocol and its program wasn't replaced, so it stays; restart
    /// this session for updates.
    #[error("the runtime speaks protocol {theirs} and this session {ours}; restart for updates")]
    Protocol {
        /// This build's protocol.
        ours: u32,
        /// The runtime's.
        theirs: u32,
    },
}

/// What one try found.
enum Answer {
    Runtime {
        link: Link,
        protocol: u32,
        /// The file name of its store, if it says.
        store: Option<String>,
    },
    /// Nothing listens, it closed, or it is retiring.
    Absent,
}

impl Connector {
    /// Connect to `endpoint`, starting a runtime when none answers by running `program` with
    /// `arguments`, detached, in `folder`, with its errors appended to `store-runtime.log` there.
    pub fn new(
        endpoint: Endpoint,
        program: PathBuf,
        arguments: Vec<OsString>,
        folder: PathBuf,
    ) -> Self {
        Self {
            endpoint,
            program,
            arguments,
            folder,
            quiet: false,
        }
    }

    /// Connect without having the runtime poll the waits, for a caller that added none.
    #[must_use]
    pub fn quietly(self) -> Self {
        Self {
            quiet: true,
            ..self
        }
    }

    /// Connect as `session`, or as no conversation yet. When nothing answers, start a runtime and
    /// try again, waiting 50 ms and doubling up to 400 ms, for up to five seconds, the last try
    /// given half a second to answer. Two sessions starting at once both start one; one wins the
    /// lock, the other exits, and both connect to the winner.
    /// A runtime that is retiring for a newer build is waited out the same way, and so is one
    /// that has another build's store open, once this has ended it.
    pub async fn connect(&self, session: Option<Handle>) -> Result<Link, ConnectError> {
        let mut started = None;
        let link = self.attempt(session, &mut started).await;
        // The runtime this started outlives the call, or exits when it loses the lock. A thread
        // waits for it, so a caller that lives as long as its session, such as `tj mcp`, doesn't
        // keep it as a zombie.
        if let Some(Started { mut child, .. }) = started {
            std::thread::spawn(move || child.wait());
        }
        link
    }

    /// `connect`'s tries, leaving the last runtime it started in `started`.
    async fn attempt(
        &self,
        session: Option<Handle>,
        started: &mut Option<Started>,
    ) -> Result<Link, ConnectError> {
        let mut deadline = Instant::now() + PATIENCE;
        // The runtime this ended, which answers until it has left.
        let mut ended = None;
        let mut wait = FIRST_WAIT;
        loop {
            // Even a try at the deadline gets time to connect and read the greeting.
            let left = deadline
                .saturating_duration_since(Instant::now())
                .max(LAST_TRY);
            match timeout(left, self.answer(session)).await {
                Ok(Answer::Runtime { link, .. }) if ended == Some(link.process) => {}
                Ok(Answer::Runtime {
                    link,
                    protocol,
                    store,
                }) => {
                    // Its connection stays open meanwhile, so its process ID is still its own.
                    let outdated = if ended.is_none() {
                        self.outdated(&link, store.as_deref())?
                    } else {
                        None
                    };
                    if let Some(runtime) = outdated {
                        Table
                            .end_runtime(runtime)
                            .map_err(|source| ConnectError::Outdated {
                                process: runtime.pid(),
                                source,
                            })?;
                        ended = Some(runtime.pid());
                        deadline = Instant::now() + PATIENCE;
                    } else if protocol == PROTOCOL {
                        return Ok(link);
                    } else {
                        return Err(ConnectError::Protocol {
                            ours: PROTOCOL,
                            theirs: protocol,
                        });
                    }
                }
                Ok(Answer::Absent) | Err(_) => {}
            }
            if Instant::now() >= deadline {
                return Err(ConnectError::Timeout);
            }
            // Start one when none is starting: the last one started may have lost the lock, and
            // so exited cleanly, to a runtime that has since retired.
            let running = match started
                .as_mut()
                .map(|started| (started.child.try_wait(), &*started))
            {
                Some((Ok(None), _)) => true,
                Some((Ok(Some(status)), started)) if !status.success() => {
                    return Err(ConnectError::Failed {
                        reason: self
                            .failure_of(started)
                            .unwrap_or_else(|| format!("it ended with {status}")),
                    });
                }
                Some((Ok(Some(_)) | Err(_), _)) | None => false,
            };
            if !running {
                *started = Some(self.start().map_err(|source| ConnectError::Start {
                    program: self.program.clone(),
                    source,
                })?);
            }
            sleep(wait.min(deadline.saturating_duration_since(Instant::now()))).await;
            wait = (wait * 2).min(LAST_WAIT);
        }
    }

    /// The process of the runtime at the other end of `link`, unless its `store` is this build's,
    /// or this build has none yet or a later build has replaced it. One that doesn't name its store is of a build whose store had
    /// one name for every schema, so it isn't this build's.
    fn outdated(&self, link: &Link, store: Option<&str>) -> Result<Option<Wrapper>, ConnectError> {
        // One that can't be told stops no command that has this build's store open.
        let Ok(own) = Store::file_in(&self.folder) else {
            return Ok(None);
        };
        if own.file_name().and_then(OsStr::to_str) == store
            || !Store::is_in_use(&self.folder).unwrap_or(false)
        {
            return Ok(None);
        }
        let failed = |source: ProcessTableError| ConnectError::Outdated {
            process: link.process,
            source: source.into(),
        };
        Wrapper::running(link.process, &Table).map_err(failed)
    }

    /// The line the runtime `started` wrote in `store-runtime.log` as it failed.
    fn failure_of(&self, started: &Started) -> Option<String> {
        let mut log = File::open(self.folder.join(LOG)).ok()?;
        log.seek(SeekFrom::Start(started.log)).ok()?;
        let mut lines = Vec::new();
        log.read_to_end(&mut lines).ok()?;
        String::from_utf8_lossy(&lines)
            .lines()
            .rev()
            .find_map(|line| {
                Failure::of(started.child.id())
                    .reason(line)
                    .map(str::to_owned)
            })
    }

    /// Try this endpoint's socket, then the one the runtime recorded, if that is another.
    async fn answer(&self, session: Option<Handle>) -> Answer {
        match self.answer_at(self.endpoint.socket(), session).await {
            Answer::Absent => match self.endpoint.recorded() {
                Some(recorded) => self.answer_at(&recorded, session).await,
                None => Answer::Absent,
            },
            answer @ Answer::Runtime { .. } => answer,
        }
    }

    async fn answer_at(&self, socket: &SocketPath, session: Option<Handle>) -> Answer {
        let Ok(stream) = Self::open(socket).await else {
            return Answer::Absent;
        };
        // What another user runs there is no runtime of this user's, whatever it answers.
        if !stream
            .peer_creds()
            .is_ok_and(|peer| self.endpoint.serves(peer))
        {
            return Answer::Absent;
        }
        let (reader, writer) = tokio::io::split(stream);
        let mut writer = Sink::new(writer);
        let mut frames = Frames::new(reader);
        let hello = Up::Hello {
            protocol: PROTOCOL,
            build: BUILD.to_owned(),
            session: session.map(|session| session.to_string()),
            quiet: self.quiet,
        };
        if writer.send(&hello).await.is_err() {
            return Answer::Absent;
        }
        match frames.next::<Down>().await {
            Some(Ok(Down::Hello {
                protocol,
                process,
                store,
                ..
            })) => Answer::Runtime {
                link: Link {
                    frames,
                    writer,
                    session,
                    process,
                },
                protocol,
                store,
            },
            // Retiring, closed while it exits, or not a runtime TJ can read: try again.
            Some(
                Ok(
                    Down::Retiring
                    | Down::Deliver { .. }
                    | Down::Held { .. }
                    | Down::Refused { .. }
                    | Down::Lingering,
                )
                | Err(_),
            )
            | None => Answer::Absent,
        }
    }

    /// Open the socket `socket`.
    #[cfg(unix)]
    pub(crate) async fn open(socket: &SocketPath) -> io::Result<Stream> {
        Stream::connect(socket.as_path().to_fs_name::<GenericFilePath>()?).await
    }

    /// Open the pipe `socket`, waiting only briefly for a runtime to accept. One that has gone
    /// leaves its pipe for as long as a session holds the other end, and nothing accepts there.
    #[cfg(windows)]
    pub(crate) async fn open(socket: &SocketPath) -> io::Result<Stream> {
        use interprocess::{
            ConnectWaitMode,
            os::windows::named_pipe::{
                local_socket::tokio::Stream as Pipe, pipe_mode::Bytes, tokio::DuplexPipeStream,
            },
        };

        DuplexPipeStream::<Bytes>::connect_by_path_with_wait_mode(
            socket.as_path(),
            ConnectWaitMode::Timeout(ACCEPT),
        )
        .await
        .map(|stream| Stream::from(Pipe::from(stream)))
    }

    /// Start a runtime in a session of its own, with no terminal, so closing the tab that started
    /// it doesn't end it.
    #[cfg(unix)]
    fn start(&self) -> io::Result<Started> {
        let (command, log) = self.command()?;
        let mut wrapped = CommandWrap::from(command);
        wrapped.wrap(process_wrap::std::ProcessSession);
        let child = wrapped.spawn()?;
        Ok(Started { child, log })
    }

    /// Start a runtime with a console of its own that has no window, so closing the tab that
    /// started it doesn't end it and the programs it runs open no window either, in a process
    /// group of its own, and out of the tab's job where the job allows that. A job that forbids
    /// breaking away refuses the start, so it starts inside the job instead.
    #[cfg(windows)]
    fn start(&self) -> io::Result<Started> {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let flags = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;
        let (command, log) = self.command()?;
        let mut wrapped = CommandWrap::from(command);
        wrapped.wrap(process_wrap::std::CreationFlags(
            flags | CREATE_BREAKAWAY_FROM_JOB,
        ));
        let child = match wrapped.spawn() {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                // A command keeps one set of flags, so the retry is a new command.
                let (command, _) = self.command()?;
                let mut wrapped = CommandWrap::from(command);
                wrapped.wrap(process_wrap::std::CreationFlags(flags));
                wrapped.spawn()
            }
            spawned => spawned,
        }?;
        Ok(Started { child, log })
    }

    /// The runtime's command, writing to `store-runtime.log` in its folder, with this process's
    /// environment but for the variables that belong to one session, and the log's length now.
    fn command(&self) -> io::Result<(Command, u64)> {
        self.folder.create_private()?;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.folder.join(LOG))?;
        let length = log.metadata()?.len();
        let mut command = Command::new(&self.program);
        for (name, _) in std::env::vars_os() {
            if Variable(&name).belongs_to_one_session() {
                command.env_remove(name);
            }
        }
        command
            .args(&self.arguments)
            .current_dir(&self.folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        Ok((command, length))
    }
}

/// An environment variable's name.
struct Variable<'a>(&'a OsStr);

impl Variable<'_> {
    /// Whether the variable belongs to one client session, so the runtime, which every session
    /// of a state folder shares, doesn't take it: a client's markers, such as `CLAUDECODE`,
    /// `CLAUDE_CODE_SESSION_ID` and `CODEX_THREAD_ID`, its other session variables, and TJ's
    /// own. `CODEX_HOME` names the user's Codex profile, which the runtime's Codex wakes use.
    fn belongs_to_one_session(&self) -> bool {
        let Some(name) = self.0.to_str() else {
            return false;
        };
        let name = name.to_ascii_uppercase();
        name == "CLAUDECODE"
            || name.starts_with("CLAUDE_CODE_")
            || (name.starts_with("CODEX_") && name != "CODEX_HOME")
            || name.starts_with("TJ_")
    }
}

/// The runtime couldn't be told the session has a message, so it has gone.
#[derive(Debug, Error)]
pub enum AcknowledgeError {
    /// The write failed.
    #[error("cannot write to the runtime")]
    Write(#[source] io::Error),
}

/// A session's connection to the runtime.
pub struct Link {
    frames: Frames<ReadHalf<Stream>>,
    writer: Sink<WriteHalf<Stream>>,
    session: Option<Handle>,
    process: u32,
}

/// A delivered message couldn't be read.
#[derive(Debug, Error)]
pub enum MessageError {
    /// The frame couldn't be read.
    #[error(transparent)]
    Frame(FrameError),
    /// The runtime sent a frame where another belongs, such as a message to a session that named
    /// no conversation.
    #[error("the runtime sent a frame out of order")]
    OutOfOrder,
    /// The message's ID isn't a UUID.
    #[error("the runtime delivered a message under {id:?}, which isn't a message ID")]
    Id {
        /// What it sent.
        id: String,
        /// Why it isn't one.
        source: newtype_uuid::ParseError,
    },
    /// The message is blank.
    #[error("the runtime delivered a blank message")]
    Body(#[source] EmptyBody),
}

/// The runtime didn't say that it keeps the computer awake.
#[derive(Debug, Error)]
pub enum LingerError {
    /// It couldn't be asked.
    #[error("cannot ask the runtime to keep the computer awake")]
    Send(#[source] std::io::Error),
    /// Its answer couldn't be read.
    #[error("cannot read the runtime's answer")]
    Frame(#[source] FrameError),
    /// It sent another frame where its answer belongs.
    #[error("the runtime sent a frame out of order")]
    OutOfOrder,
    /// It left before it answered.
    #[error("the runtime left before it answered")]
    Left,
}

impl Link {
    /// The runtime's process ID.
    pub fn process(&self) -> u32 {
        self.process
    }

    /// The next message the runtime delivers, or `None` once it has closed the connection or is
    /// retiring; connect again then. Cancel-safe.
    pub async fn message(&mut self) -> Option<Result<Message, MessageError>> {
        let frame = match self.frames.next::<Down>().await? {
            Ok(frame) => frame,
            Err(error) => return Some(Err(MessageError::Frame(error))),
        };
        Some(match (frame, self.session) {
            (Down::Retiring, _) => return None,
            (Down::Deliver { id, body }, Some(session)) => match id.parse::<TypedUuid<Message>>() {
                Err(source) => Err(MessageError::Id { id, source }),
                Ok(id) => Body::new(body)
                    .map(|body| Message::new(id, session, body))
                    .map_err(MessageError::Body),
            },
            (
                Down::Deliver { .. }
                | Down::Hello { .. }
                | Down::Held { .. }
                | Down::Refused { .. }
                | Down::Lingering,
                _,
            ) => Err(MessageError::OutOfOrder),
        })
    }

    /// Tell the runtime this session has the message, so it isn't delivered again.
    pub async fn acknowledge(&mut self, id: TypedUuid<Message>) -> Result<(), AcknowledgeError> {
        self.writer
            .send(&Up::Received { id: id.to_string() })
            .await
            .map_err(AcknowledgeError::Write)
    }

    /// Have the runtime keep the computer awake a little longer, and wait until it does, so that
    /// this process can let go of its own hold.
    pub async fn linger(&mut self) -> Result<(), LingerError> {
        self.writer
            .send(&Up::Linger)
            .await
            .map_err(LingerError::Send)?;
        match self.frames.next::<Down>().await {
            Some(Ok(Down::Lingering)) => Ok(()),
            Some(Ok(_)) => Err(LingerError::OutOfOrder),
            Some(Err(error)) => Err(LingerError::Frame(error)),
            None => Err(LingerError::Left),
        }
    }

    /// Ask the runtime to hold a copy of each of `plugins` at its pin, at `place`, for this
    /// process, downloading through `archives`. The runtime records the hold before it answers.
    async fn ask_hold(
        &mut self,
        place: &Place,
        plugins: &[Plugin],
        archives: &Archives,
    ) -> Result<Vec<Replica>, AskError> {
        let codex_home = match place {
            Place::Own => None,
            // The runtime's own folder isn't the session's, so a relative profile is made whole.
            Place::Codex(home) => {
                let home = std::path::absolute(home).map_err(AskError::unavailable)?;
                Some(home.text().map_err(AskError::unavailable)?.to_owned())
            }
        };
        let request = Up::Hold {
            process: std::process::id(),
            codex_home,
            api: archives.api().to_string(),
            token: archives.token().map(str::to_owned),
            plugins: plugins.iter().map(Pinned::new).collect(),
        };
        // A runtime that closed its end has left; nothing reached it to answer.
        if self.writer.send(&request).await.is_err() {
            return Err(AskError::Left);
        }
        match self.frames.next::<Down>().await {
            Some(Ok(Down::Held { copies })) => copies
                .into_iter()
                .map(|held| held.into_replica(place))
                .collect::<Result<_, _>>()
                .map_err(AskError::unavailable),
            Some(Ok(Down::Refused { refusal })) => Err(AskError::Hold(refusal.into())),
            Some(Ok(Down::Retiring)) | None => Err(AskError::Left),
            Some(Ok(Down::Hello { .. } | Down::Deliver { .. } | Down::Lingering)) => Err(
                AskError::unavailable("the runtime sent a frame out of order"),
            ),
            Some(Err(error)) => Err(AskError::unavailable(error)),
        }
    }
}

/// The plugin copies, as a session reaches them: through its state folder's runtime, the only
/// process that writes them.
pub struct Copies {
    connector: Connector,
    archives: Archives,
}

impl Copies {
    /// The copies `connector`'s runtime holds, downloaded through `archives`.
    pub fn new(connector: Connector, archives: Archives) -> Self {
        Self {
            connector,
            archives,
        }
    }

    /// A new link to the runtime, starting one when none answers.
    async fn link(&self) -> Result<Link, HoldError> {
        self.connector
            .connect(None)
            .await
            .map_err(|error| HoldError::Unavailable(Box::new(error)))
    }
}

/// One runtime didn't hold the plugins.
#[derive(Debug, Error)]
enum AskError {
    /// It went before it answered, as one does when an update replaces it.
    #[error("the runtime left before it answered; start again")]
    Left,
    /// It answered that it can't, or it couldn't be asked.
    #[error(transparent)]
    Hold(HoldError),
}

impl AskError {
    fn unavailable(cause: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self::Hold(HoldError::Unavailable(cause.into()))
    }
}

impl Revisions for Copies {
    /// Ask the state folder's runtime, and ask its successor when it leaves before answering:
    /// the copies it was writing are finished under the lock the successor waits for.
    async fn hold(&self, place: &Place, plugins: &[Plugin]) -> Result<Vec<Replica>, HoldError> {
        const ATTEMPTS: usize = 3;
        for _ in 0..ATTEMPTS {
            let mut link = self.link().await?;
            match link.ask_hold(place, plugins, &self.archives).await {
                Ok(held) => return Ok(held),
                Err(AskError::Hold(error)) => return Err(error),
                Err(AskError::Left) => {}
            }
        }
        Err(HoldError::Unavailable(AskError::Left.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_takes_the_user_s_variables_but_not_one_session_s() {
        for session in [
            "CLAUDECODE",
            "CLAUDE_CODE_SESSION_ID",
            "CLAUDE_CODE_ENTRYPOINT",
            "CODEX_THREAD_ID",
            "CODEX_SANDBOX",
            "TJ_HOST",
            // Windows' variable names ignore case.
            "codex_thread_id",
        ] {
            assert!(
                Variable(OsStr::new(session)).belongs_to_one_session(),
                "{session}"
            );
        }
        for user in [
            "PATH",
            "HOME",
            "GH_TOKEN",
            "GH_CONFIG_DIR",
            "CODEX_HOME",
            "CLAUDE_CONFIG_DIR",
            "XDG_STATE_HOME",
        ] {
            assert!(
                !Variable(OsStr::new(user)).belongs_to_one_session(),
                "{user}"
            );
        }
    }
}
