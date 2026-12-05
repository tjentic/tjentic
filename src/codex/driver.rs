//! Codex's side of a session TJ starts: whether a folder's selection may load, the screen's
//! command line, and the thread a new launch started.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

use chrono::Utc;
use thiserror::Error;
use uuid::Uuid;

use super::{
    Program,
    binding::{self, Found, SearchError},
    instructions::{self, TooLongError},
    server::{self, Server},
    settings::{self, Loading, NotTextError, Screen as Settings, Trust},
    trust::{self, ReadError},
    wire::{ConfigRead, HooksList, ThreadResume},
};
use crate::{
    domain::{
        client::Client,
        plugin::replica::Place,
        session::{Conversation, Handle, Screen, Start, ports::Driver as Port},
    },
    sqlite::worker::Worker,
    worktree::{GitError, Worktree},
};

/// Asks the user whether Codex may trust a folder, as Codex's own screen would: `Some` with the
/// answer, or `None` when no one can be asked, as when standard input isn't a terminal.
pub type Question = Box<dyn FnMut(&Path) -> Option<bool>>;

/// Codex couldn't be started as TJ starts it.
#[derive(Debug, Error)]
pub enum Error {
    /// Codex's settings couldn't be read.
    #[error(transparent)]
    Settings(#[from] ReadError),
    /// The folder's repository couldn't be read.
    #[error("cannot read the repository of {}", folder.display())]
    Repository {
        /// The folder.
        folder: PathBuf,
        /// Why.
        source: GitError,
    },
    /// TJ's store couldn't be reached.
    #[error("cannot reach TJ's store")]
    Store(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// A folder can't be passed to Codex.
    #[error(transparent)]
    Text(#[from] NotTextError),
    /// Codex's app-server failed.
    #[error(transparent)]
    Server(#[from] server::Error),
    /// Another process writes the thread.
    #[error(
        "Codex already has session {0} loaded, in another Codex terminal or in its app-server daemon after that terminal closed. Close the other terminal. If none is open, run codex app-server daemon stop once no other Codex work is running, then retry."
    )]
    Held(Uuid),
    /// Codex resumed another thread or folder than the one asked for.
    #[error("Codex resumed {found} in {}, not {thread} in {}", found_folder.display(), folder.display())]
    Resumed {
        /// The thread asked for.
        thread: Uuid,
        /// Its folder.
        folder: PathBuf,
        /// The thread Codex resumed.
        found: String,
        /// Its folder.
        found_folder: PathBuf,
    },
    /// The command line is too long to start.
    #[error(transparent)]
    TooLong(#[from] TooLongError),
    /// The thread a new launch started couldn't be searched for.
    #[error(transparent)]
    Search(#[from] SearchError),
    /// No one thread is the launch's.
    #[error("{}", unbound(*.0))]
    Unbound(Found),
}

/// Why a launch's thread wasn't found.
fn unbound(found: Found) -> &'static str {
    match found {
        Found::Several => "more than one Codex thread carries this launch's instructions",
        Found::Nothing | Found::One(_) => "no Codex thread carries this launch's instructions",
    }
}

/// What a new launch's screen needs to be found by after it exits.
#[derive(Debug)]
struct Launched {
    folder: PathBuf,
    instructions: String,
    since: i64,
}

/// Codex, driven by TJ.
pub struct Driver {
    program: Program,
    home: PathBuf,
    tj: PathBuf,
    worker: Arc<Worker>,
    question: Question,
    /// The trust `admits` decided, which every Codex process for the folder gets.
    trust: Option<(PathBuf, Trust)>,
    launched: Option<Launched>,
}

impl Driver {
    /// `program`, with its profile at `home`, serving TJ's tools from `tj`, keeping the trust
    /// answers in the store `worker` holds and asking for them with `question`.
    pub fn new(
        program: Program,
        home: PathBuf,
        tj: PathBuf,
        worker: Arc<Worker>,
        question: Question,
    ) -> Self {
        Self {
            program,
            home,
            tj,
            worker,
            question,
            trust: None,
            launched: None,
        }
    }

    /// Where the folder's trust is asked and recorded: its worktree's root, which Codex records
    /// when trusted, or the folder outside Git. And the folders whose record Codex takes, nearest
    /// first: the folder, its worktree's root and the main worktree's.
    fn places(folder: &Path) -> Result<(PathBuf, Vec<PathBuf>), Error> {
        let Ok(worktree) = Worktree::discover(folder) else {
            return Ok((folder.to_path_buf(), vec![folder.to_path_buf()]));
        };
        let main = worktree.main_root().map_err(|source| Error::Repository {
            folder: folder.to_path_buf(),
            source,
        })?;
        let root = worktree.root().to_path_buf();
        let candidates = [Some(folder.to_path_buf()), Some(root.clone()), main]
            .into_iter()
            .flatten()
            .collect();
        Ok((root, candidates))
    }

    /// The answer the user last gave TJ for `place` in the profile `profile`.
    async fn answered(&self, profile: String, place: String) -> Result<Option<bool>, Error> {
        self.worker
            .run(move |store| store.trust(&profile, &place))
            .await
            .map_err(|stopped| Error::Store(Box::new(stopped)))?
            .map_err(|error| Error::Store(Box::new(error)))
    }

    /// Record the user's `answer` for `place` in the profile `profile`.
    async fn answer(&self, profile: String, place: String, answer: bool) -> Result<(), Error> {
        let at = Utc::now();
        self.worker
            .run(move |store| store.record_trust(&profile, &place, answer, at))
            .await
            .map_err(|stopped| Error::Store(Box::new(stopped)))?
            .map_err(|error| Error::Store(Box::new(error)))
    }

    /// Start an app-server that loads what `loading` says.
    fn server(&self, loading: &Loading) -> Result<Server, Error> {
        let mut command = self.program.command();
        command.args(settings::arguments(&loading.settings()?));
        Ok(Server::start(command, env!("CARGO_PKG_VERSION"))?)
    }

    /// Refuse to resume `thread` while another process writes it: an app-server takes the
    /// thread's writer, which Codex refuses while another holds it, and lets it go on closing.
    fn check_free(&self, loading: &Loading, thread: Uuid, folder: &Path) -> Result<(), Error> {
        let mut server = self.server(loading)?;
        let resumed = match server.call(&ThreadResume {
            thread_id: thread.to_string(),
            cwd: folder.to_path_buf(),
            exclude_turns: true,
        }) {
            Err(server::Error::Rejected { message, .. }) if message.contains("active writer") => {
                return Err(Error::Held(thread));
            }
            answer => answer?,
        };
        server.close();
        let same = Uuid::parse_str(&resumed.thread.id).ok() == Some(thread)
            && std::fs::canonicalize(&resumed.thread.cwd).ok()
                == std::fs::canonicalize(folder).ok();
        if same {
            Ok(())
        } else {
            Err(Error::Resumed {
                thread,
                folder: folder.to_path_buf(),
                found: resumed.thread.id,
                found_folder: resumed.thread.cwd,
            })
        }
    }
}

impl Port for Driver {
    const CLIENT: Client = Client::Codex;
    type Error = Error;

    fn place(&self) -> Place {
        Place::Codex(self.home.clone())
    }

    /// Whether Codex loads the folder's repository's selection: when Codex's own settings trust
    /// it, or the user told TJ to; otherwise TJ asks, records the answer and keeps asking each
    /// start until the answer is yes ([R14]). A folder TJ didn't get a yes for is passed to
    /// Codex as untrusted, so Codex doesn't ask again.
    async fn admits(&mut self, folder: &Path) -> Result<bool, Error> {
        let (asked, candidates) = Self::places(folder)?;
        if trust::recorded(&self.home, &candidates)? == Some(Trust::Trusted) {
            self.trust = None;
            return Ok(true);
        }
        let profile = settings::text(&self.home)?.to_owned();
        let place = settings::text(&asked)?.to_owned();
        let trusted = if self.answered(profile.clone(), place.clone()).await? == Some(true) {
            true
        } else if let Some(answer) = (self.question)(&asked) {
            self.answer(profile, place, answer).await?;
            answer
        } else {
            false
        };
        let trust = if trusted {
            Trust::Trusted
        } else {
            Trust::Untrusted
        };
        self.trust = Some((folder.to_path_buf(), trust));
        Ok(trusted)
    }

    /// Codex's screen: TJ's copies on and every other copy of theirs off, their hooks trusted,
    /// TJ's tools, and the user's developer instructions joined with the launch's label and the
    /// conventions, read from an app-server loading the same plugins. A resume is refused while
    /// another process writes the thread.
    fn start(&mut self, start: &Start) -> impl Future<Output = Result<Screen, Error>> {
        std::future::ready(self.screen(start))
    }

    /// The thread the last new launch started, found by its instructions among the threads
    /// the CLI started in its folder since.
    fn bind(&mut self) -> impl Future<Output = Result<Option<Handle>, Error>> {
        std::future::ready(self.bound())
    }
}

impl Driver {
    /// Codex's screen for `start`, as [`Port::start`] gives it.
    fn screen(&mut self, start: &Start) -> Result<Screen, Error> {
        let since = Utc::now().timestamp();
        let first = Loading::new(self.trust.clone(), &start.plugins, &BTreeMap::new());
        if let Conversation::Resume(handle) = start.conversation {
            self.check_free(&first, handle.native_id(), &start.folder)?;
        }
        let mut server = self.server(&first)?;
        let config = server.call(&ConfigRead {
            cwd: start.folder.clone(),
        })?;
        let hooks = server.call(&HooksList {
            cwds: vec![start.folder.clone()],
        })?;
        server.close();
        let mut loading = Loading::new(self.trust.clone(), &start.plugins, &config.config.plugins);
        loading.trust_hooks(&hooks);
        let instructions = instructions::compose(
            config.config.developer_instructions.as_deref(),
            start.launch,
            &start.conventions,
        );
        let screen = Settings {
            tj: self.tj.clone(),
            instructions: instructions.clone(),
        };
        let mut arguments: Vec<OsString> = vec!["--no-daemon".into()];
        arguments.extend(settings::arguments(&loading.settings()?));
        arguments.extend(settings::arguments(&screen.settings()?));
        let conversation = match start.conversation {
            Conversation::New => {
                arguments.extend(["--cd".into(), start.folder.clone().into_os_string()]);
                self.launched = Some(Launched {
                    folder: start.folder.clone(),
                    instructions,
                    since,
                });
                None
            }
            Conversation::Resume(handle) => {
                arguments.extend([
                    "resume".into(),
                    "--cd".into(),
                    start.folder.clone().into_os_string(),
                    handle.native_id().to_string().into(),
                ]);
                Some(handle)
            }
        };
        instructions::fits(&self.program.path().as_os_str().to_owned(), &arguments)?;
        Ok(Screen {
            program: self.program.path().to_path_buf(),
            arguments,
            environment: Vec::new(),
            conversation,
        })
    }

    /// The thread the last new launch started, as [`Port::bind`] gives it.
    fn bound(&mut self) -> Result<Option<Handle>, Error> {
        let Some(launched) = self.launched.take() else {
            return Ok(None);
        };
        // A process that only reads history takes no plugins.
        let mut server = Server::start(self.program.command(), env!("CARGO_PKG_VERSION"))?;
        let found = binding::search(
            &mut server,
            &launched.folder,
            launched.since,
            &launched.instructions,
        )?;
        server.close();
        match found {
            Found::One(thread) => Ok(Some(Handle::new(Client::Codex, thread))),
            Found::Nothing | Found::Several => Err(Error::Unbound(found)),
        }
    }
}
