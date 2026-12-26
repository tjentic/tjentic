//! Codex's side of a session TJ starts: whether a folder's selection may load, the screen's
//! command line, and the thread a new launch started.

use easy_ext::ext;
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
    binding::{self, Found, Mark, SearchError},
    instructions::{self, TooLongError},
    permissions::Permissions,
    rollout::Rollout,
    server::{self, Server},
    settings::{self, Loading, Screen as Settings, Trust},
    trust::{self, ReadError},
    wire::{ConfigRead, HooksList, ListedSkill, Model, ModelList, SkillsList, ThreadResume},
};
use crate::{
    domain::{
        client::{Client, Family},
        item::handoff,
        plugin::{Identity, replica::Place},
        report::{Failure, ports::Reports as _},
        session::{
            Conversation, Handle, Screen, Start,
            ports::{Driver as Port, Running},
            restart::{self, Activity, ELSEWHERE},
        },
        standards::{self, SkillNameError, TagName, TwiceError},
        subagent,
    },
    escape::StrExt as _,
    folders::{NotUnicodeError, PathExt as _},
    plugins::revisions::{Skills, SkillsError},
    sqlite::{Store, worker::Worker},
    worktree::{GitError, Worktree},
};

/// Asks the user whether Codex may trust a folder, as Codex's own screen would: `Some` with the
/// answer, or `None` when no one can be asked, as when standard input isn't a terminal.
pub type Question = Box<dyn FnMut(&Path) -> Option<bool>>;

/// Whether a folder's repository selection may load couldn't be told.
#[derive(Debug, Error)]
pub enum AdmitError {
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
    /// A folder can't be recorded, since TJ's store holds paths as text.
    #[error("TJ can't record a folder that isn't Unicode text")]
    Text(#[from] NotUnicodeError),
}

/// Codex couldn't be started as TJ starts it.
#[derive(Debug, Error)]
pub enum StartError {
    /// A folder can't be passed to Codex, whose settings hold only text.
    #[error("Codex can't be given a folder that isn't Unicode text")]
    Text(#[from] NotUnicodeError),
    /// Codex's app-server failed.
    #[error(transparent)]
    Server(#[from] server::Error),
    /// Another process writes the thread.
    #[error(
        "Codex already has session {0} loaded, in another Codex terminal or in its app-server daemon after that terminal closed. Close the other terminal. If none is open, run codex app-server daemon stop once no other Codex work is running, then retry"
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
    /// The lane's model couldn't be chosen.
    #[error(transparent)]
    Model(#[from] ModelError),
    /// A personal plugin's name can't name its skills in their tags.
    #[error("{plugin} has no plugin name TJ can name its skills by")]
    PluginName {
        /// The plugin.
        plugin: Identity,
        /// Why.
        #[source]
        source: SkillNameError,
    },
    /// A personal plugin's skills can't be used: they couldn't be read where Codex loads them, or
    /// they are refused.
    #[error("cannot use the skills of {plugin}")]
    Skills {
        /// The plugin.
        plugin: Identity,
        /// Why, boxed because a Windows path makes it large.
        #[source]
        source: Box<SkillsError>,
    },
    /// A personal plugin has an always-on skill a selected plugin of the same name has.
    #[error(transparent)]
    Twice(#[from] TwiceError),
}

/// The newest model of a lane's family couldn't be chosen.
#[derive(Debug, Error)]
pub enum ModelError {
    /// Codex's app-server failed.
    #[error(transparent)]
    Server(#[from] server::Error),
    /// Codex offers no model of the lane's family.
    #[error("Codex offers no {0} model, by a name such as gpt-5.5-{lower}", lower = .0.to_string().to_lowercase())]
    NoModel(Family),
    /// Codex's model list repeated a page.
    #[error("Codex's model list repeated the page at {0}")]
    RepeatedPage(String),
}

/// The thread a new launch started couldn't be told.
#[derive(Debug, Error)]
pub enum BindError {
    /// Codex's app-server failed.
    #[error(transparent)]
    Server(#[from] server::Error),
    /// The threads couldn't be searched.
    #[error(transparent)]
    Search(#[from] SearchError),
    /// More than one thread carries the launch's instructions.
    #[error("more than one Codex thread carries this launch's instructions")]
    Several,
}

/// What Codex does couldn't be told.
#[derive(Debug, Error)]
pub enum ActivityError {
    /// Codex's app-server failed.
    #[error(transparent)]
    Server(#[from] server::Error),
    /// The threads couldn't be searched.
    #[error(transparent)]
    Search(#[from] SearchError),
    /// Codex has no such thread, or none with a rollout.
    #[error("Codex names no saved session {0}")]
    NoThread(Uuid),
    /// The thread's rollout couldn't be read.
    #[error("cannot read Codex's session {thread}")]
    Rollout {
        /// The thread.
        thread: Uuid,
        /// Why.
        source: std::io::Error,
    },
}

/// How a launch of Codex is seen.
#[derive(Debug, Clone)]
pub(super) enum Seen {
    /// In its own screen.
    Screen,
    /// Not at all: it does its first prompt with these permissions and prints what it does.
    Headless(Permissions),
}

/// What a new launch's screen needs to be found by after it exits.
#[derive(Debug)]
struct Launched {
    folder: PathBuf,
    mark: Mark,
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
    /// The rollout of the thread whose activity was last asked for.
    rollout: Option<(Uuid, Rollout)>,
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
            rollout: None,
        }
    }

    /// Where the folder's trust is asked and recorded: its worktree's root, which Codex records
    /// when trusted, or the folder outside Git. And the folders whose record Codex takes, nearest
    /// first: the folder, its worktree's root and the main worktree's.
    fn places(folder: &Path) -> Result<(PathBuf, Vec<PathBuf>), AdmitError> {
        let Ok(worktree) = Worktree::discover(folder) else {
            return Ok((folder.to_path_buf(), vec![folder.to_path_buf()]));
        };
        let main = worktree
            .main_root()
            .map_err(|source| AdmitError::Repository {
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

    /// Whether the profile `home` trusts `folder`, without asking: Codex's own settings do, or
    /// the user told TJ to, as [`Port::admits`] takes them.
    pub fn trusts(home: &Path, store: &mut Store, folder: &Path) -> Result<bool, AdmitError> {
        let (asked, candidates) = Self::places(folder)?;
        if trust::recorded(home, &candidates)? == Some(Trust::Trusted) {
            return Ok(true);
        }
        let answer = store
            .trust(home.text()?, asked.text()?)
            .map_err(|error| AdmitError::Store(Box::new(error)))?;
        Ok(answer == Some(true))
    }

    /// The answer the user last gave TJ for `place` in the profile `profile`.
    async fn answered(&self, profile: String, place: String) -> Result<Option<bool>, AdmitError> {
        self.worker
            .run(move |store| store.trust(&profile, &place))
            .await
            .map_err(|stopped| AdmitError::Store(Box::new(stopped)))?
            .map_err(|error| AdmitError::Store(Box::new(error)))
    }

    /// Record the user's `answer` for `place` in the profile `profile`.
    async fn answer(&self, profile: String, place: String, answer: bool) -> Result<(), AdmitError> {
        let at = Utc::now();
        self.worker
            .run(move |store| store.record_trust(&profile, &place, answer, at))
            .await
            .map_err(|stopped| AdmitError::Store(Box::new(stopped)))?
            .map_err(|error| AdmitError::Store(Box::new(error)))
    }

    /// Start an app-server that loads what `loading` says.
    fn server(&self, loading: &Loading) -> Result<Server, StartError> {
        let mut command = self.program.command();
        command.args(settings::arguments(&loading.settings()?));
        Ok(Server::start(command, env!("CARGO_PKG_VERSION"))?)
    }

    /// Refuse to resume `thread` while another process writes it: an app-server takes the
    /// thread's writer, which Codex refuses while another holds it, and lets it go on closing.
    fn check_free(&self, loading: &Loading, thread: Uuid, folder: &Path) -> Result<(), StartError> {
        let mut server = self.server(loading)?;
        let resumed = match server.call(&ThreadResume {
            thread_id: thread.to_string(),
            cwd: folder.to_path_buf(),
            exclude_turns: true,
        }) {
            Err(server::Error::Rejected { message, .. }) if message.contains("active writer") => {
                return Err(StartError::Held(thread));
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
            Err(StartError::Resumed {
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
    type AdmitError = AdmitError;
    type StartError = StartError;
    type BindError = BindError;
    type ActivityError = ActivityError;

    fn place(&self) -> Place {
        Place::Codex(self.home.clone())
    }

    /// Whether Codex loads the folder's repository's selection: when Codex's own settings trust
    /// it, or the user told TJ to; otherwise TJ asks, records the answer and keeps asking each
    /// start until the answer is yes ([R14]). A folder TJ didn't get a yes for is passed to
    /// Codex as untrusted, so Codex doesn't ask again.
    async fn admits(&mut self, folder: &Path) -> Result<bool, AdmitError> {
        let (asked, candidates) = Self::places(folder)?;
        if trust::recorded(&self.home, &candidates)? == Some(Trust::Trusted) {
            self.trust = None;
            return Ok(true);
        }
        let profile = self.home.text()?.to_owned();
        let place = asked.text()?.to_owned();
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
    /// TJ's tools, and the user's developer instructions joined with the launch's label, the
    /// handoff hint and the always-on skills, read from an app-server loading the same plugins. A
    /// resume is refused while another process writes the thread.
    async fn start(&mut self, start: &Start) -> Result<Screen, StartError> {
        if let Conversation::Resume(handle) = start.conversation {
            let loading = Loading::new(self.trust.clone(), &start.plugins, &BTreeMap::new());
            self.check_free(&loading, handle.native_id(), &start.folder)?;
        }
        self.ready(start).await
    }

    async fn ready(&mut self, start: &Start) -> Result<Screen, StartError> {
        let screen = self.launch(start, &Seen::Screen);
        // A command line the system can't start is refused before any launch is recorded, so it
        // is recorded here, for `tj report`.
        if let Err(refused @ StartError::TooLong(_)) = &screen {
            let failure = Failure {
                at: Utc::now(),
                session: match start.conversation {
                    Conversation::Resume(handle) => Some(handle),
                    Conversation::New | Conversation::Fork(_) => None,
                },
                tj_version: env!("CARGO_PKG_VERSION").to_owned(),
                client_version: None,
                command: "tj codex".to_owned(),
                output: refused.to_string(),
            };
            // The refusal returned is what the user reads, so a report that can't be recorded
            // changes nothing they see.
            let _ = self.worker.record(&failure).await;
        }
        screen
    }

    /// The thread the last new launch started, found by its instructions among the threads
    /// the CLI started in its folder since.
    fn bind(&mut self) -> impl Future<Output = Result<Option<Handle>, BindError>> {
        std::future::ready(self.bound())
    }

    fn activity(
        &mut self,
        client: Running<'_>,
        conversation: Handle,
    ) -> impl Future<Output = Result<Activity, ActivityError>> {
        std::future::ready(self.does(client, conversation.native_id()))
    }

    /// Codex saves each switch of a thread's permissions at once, and `codex resume` opens it
    /// with the last.
    fn take_over(&self, _: &mut Screen, _: bool) -> Option<String> {
        None
    }
}

impl Driver {
    /// The selected always-on skills, with those of each personal plugin from another
    /// marketplace among the `listed` skills Codex loads, read from where Codex loads them. A
    /// plugin Codex doesn't load gives none, as Codex lists none of its skills. Every other skill
    /// reaches the thread, and its child threads, in Codex's skill list.
    fn always_on(start: &Start, listed: &[ListedSkill]) -> Result<standards::Skills, StartError> {
        let mut always_on = start.always_on.clone();
        for plugin in &start.personal {
            let identity = plugin.to_string();
            let folders: Vec<PathBuf> = listed
                .iter()
                .filter(|skill| skill.enabled && skill.plugin_id.as_ref() == Some(&identity))
                .filter_map(|skill| skill.path.parent().map(Path::to_path_buf))
                .collect();
            if folders.is_empty() {
                continue;
            }
            let name =
                TagName::parse(plugin.plugin()).map_err(|source| StartError::PluginName {
                    plugin: plugin.clone(),
                    source,
                })?;
            let found = Skills::read(&name, folders).map_err(|source| StartError::Skills {
                plugin: plugin.clone(),
                source: Box::new(source),
            })?;
            always_on.add(found.always_on)?;
        }
        Ok(always_on)
    }

    /// Codex's program.
    pub(super) fn program(&self) -> &Program {
        &self.program
    }

    /// Codex for `start`, `seen` as it says: its own screen, as [`Port::start`] gives it, or a
    /// subagent without one.
    pub(super) fn launch(&mut self, start: &Start, seen: &Seen) -> Result<Screen, StartError> {
        let since = Utc::now().timestamp();
        let first = Loading::new(self.trust.clone(), &start.plugins, &BTreeMap::new());
        let mut server = self.server(&first)?;
        let config = server.call(&ConfigRead {
            cwd: start.folder.clone(),
        })?;
        let hooks = server.call(&HooksList {
            cwds: vec![start.folder.clone()],
        })?;
        let listed = if start.personal.is_empty() {
            Vec::new()
        } else {
            server
                .call(&SkillsList {
                    cwds: vec![start.folder.clone()],
                })?
                .data
                .into_iter()
                .flat_map(|entry| entry.skills)
                .collect()
        };
        let model = match &start.setting {
            Some(setting) => Some((
                newest(&mut server, setting.family())?,
                setting.effort().as_str(),
            )),
            None => None,
        };
        server.close();
        let mut loading = Loading::new(self.trust.clone(), &start.plugins, &config.config.plugins);
        loading.trust_hooks(&hooks);
        let hints = match seen {
            Seen::Screen => format!("{}\n\n{}", handoff::hint(), restart::HINT),
            Seen::Headless(_) => subagent::HINT.to_owned(),
        };
        let instructions = instructions::compose(
            config.config.developer_instructions.as_deref(),
            start.launch,
            &hints,
            start.notes.as_ref(),
            &Self::always_on(start, &listed)?,
        );
        let screen = Settings {
            tj: self.tj.clone(),
            instructions: instructions.clone(),
        };
        let mut arguments: Vec<OsString> = match seen {
            Seen::Screen => vec!["--no-daemon".into()],
            Seen::Headless(_) => vec!["exec".into(), "--json".into()],
        };
        if let Some((model, effort)) = model {
            arguments.extend([
                "-m".into(),
                model.into(),
                "-c".into(),
                format!("model_reasoning_effort=\"{effort}\"").into(),
            ]);
        }
        arguments.extend(settings::arguments(&loading.settings()?));
        arguments.extend(settings::arguments(&screen.settings()?));
        if let Seen::Headless(permissions) = seen {
            arguments.extend(settings::arguments(&permissions.unasked()));
            // Codex refuses to run without a screen in a folder outside Git otherwise.
            if Worktree::discover(&start.folder).is_err() {
                arguments.push("--skip-git-repo-check".into());
            }
        }
        let conversation = match start.conversation {
            Conversation::New => {
                arguments.extend(["--cd".into(), start.folder.clone().into_os_string()]);
                self.launched = Some(Launched {
                    folder: start.folder.clone(),
                    mark: Mark::Instructions(instructions),
                    since,
                });
                None
            }
            Conversation::Fork(original) => {
                // Codex opens a copy with the user's own permissions, not the original's.
                if matches!(seen, Seen::Screen) {
                    let permissions = self.permissions(original);
                    arguments.extend(settings::arguments(&permissions.asking()));
                }
                arguments.extend([
                    "--cd".into(),
                    start.folder.clone().into_os_string(),
                    "fork".into(),
                    original.native_id().to_string().into(),
                ]);
                self.launched = Some(Launched {
                    folder: start.folder.clone(),
                    mark: Mark::Copy(start.launch),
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
        if let Some(prompt) = &start.prompt {
            // A task could otherwise name one of `codex exec`'s own commands.
            if matches!(seen, Seen::Headless(_)) {
                arguments.push("--".into());
            }
            arguments.push(prompt.into());
        }
        instructions::fits(
            &self.program.path().as_os_str().to_owned(),
            &arguments,
            start
                .notes
                .as_ref()
                .map_or(0, |notes| notes.note_bytes(str::visible)),
        )?;
        Ok(Screen {
            program: self.program.path().to_path_buf(),
            arguments,
            environment: Vec::new(),
            conversation,
        })
    }

    /// What `client` does with `thread`, as [`Port::activity`] gives it.
    fn does(&mut self, client: Running<'_>, thread: Uuid) -> Result<Activity, ActivityError> {
        let rollout = match &mut self.rollout {
            Some((of, rollout)) if *of == thread => rollout,
            other => {
                let mut server = Server::start(self.program.command(), env!("CARGO_PKG_VERSION"))?;
                let found = Rollout::of(&mut server, thread)?;
                server.close();
                let rollout = found.ok_or(ActivityError::NoThread(thread))?;
                &mut other.insert((thread, rollout)).1
            }
        };
        let latest = rollout
            .latest()
            .map_err(|source| ActivityError::Rollout { thread, source })?;
        if latest.in_turn(client.since) {
            return Ok(Activity::Working);
        }
        if latest.planning {
            return Ok(Activity::Unfit(
                "Codex is in its Plan mode, which it might not come back in",
            ));
        }
        let setting = latest.setting.clone();
        // Codex has no record of which thread it shows, so one opened with `/new` tells.
        let mut server = Server::start(self.program.command(), env!("CARGO_PKG_VERSION"))?;
        let newest = binding::newest(
            &mut server,
            client.folder,
            client.since.timestamp(),
            client.launch,
        )?;
        server.close();
        Ok(match newest {
            Some(newest) if newest != thread => Activity::Unfit(ELSEWHERE),
            _ => Activity::Resting(setting),
        })
    }

    /// The thread the last new launch started, as [`Port::bind`] gives it.
    fn bound(&mut self) -> Result<Option<Handle>, BindError> {
        let Some(launched) = self.launched.take() else {
            return Ok(None);
        };
        // A process that only reads history takes no plugins.
        let mut server = Server::start(self.program.command(), env!("CARGO_PKG_VERSION"))?;
        let found = binding::search(
            &mut server,
            &launched.folder,
            launched.since,
            &launched.mark,
        )?;
        server.close();
        match found {
            Found::One(thread) => Ok(Some(Handle::new(Client::Codex, thread))),
            // Codex was closed before its first message, so it started no thread.
            Found::Nothing => Ok(None),
            Found::Several => Err(BindError::Several),
        }
    }
}

/// The newest model of `family` Codex offers, as `-m` takes it: `gpt-<release>-<family>`, the
/// highest release by its numbers.
fn newest(server: &mut Server, family: Family) -> Result<String, ModelError> {
    models(server)?
        .newest(family)
        .ok_or(ModelError::NoModel(family))
}

/// Every model Codex offers the account.
pub(super) fn models(server: &mut Server) -> Result<Vec<Model>, ModelError> {
    let mut models = Vec::new();
    let mut cursor = None;
    let mut seen = std::collections::HashSet::new();
    loop {
        let page = server.call(&ModelList {
            include_hidden: false,
            cursor: cursor.take(),
        })?;
        models.extend(page.data);
        match page.next_cursor {
            None => return Ok(models),
            Some(next) if !seen.insert(next.clone()) => return Err(ModelError::RepeatedPage(next)),
            Some(next) => cursor = Some(next),
        }
    }
}

/// The models Codex lists.
#[ext(SliceExt)]
impl [Model] {
    /// The name of the model of `family` with the highest release.
    fn newest(&self, family: Family) -> Option<String> {
        self.iter()
            .filter_map(|model| model.release(family).map(|numbers| (numbers, model)))
            .max_by(|(left, _), (right, _)| left.cmp(right))
            .map(|(_, model)| model.model.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models(names: &[&str]) -> Vec<Model> {
        names
            .iter()
            .map(|name| Model {
                model: (*name).to_owned(),
            })
            .collect()
    }

    #[test]
    fn the_newest_release_of_the_family_is_chosen_by_its_numbers() {
        let offered = models(&[
            "gpt-5.9-terra",
            "gpt-5.10-terra",
            "gpt-6-sol",
            "gpt-5.10-terra-mini",
        ]);

        assert_eq!(
            offered.newest(Family::Terra).as_deref(),
            Some("gpt-5.10-terra")
        );
        assert_eq!(offered.newest(Family::Sol).as_deref(), Some("gpt-6-sol"));
    }

    #[test]
    fn a_family_codex_doesnt_offer_has_no_model() {
        assert_eq!(
            models(&["gpt-5.5-terra", "gpt-x-luna"]).newest(Family::Luna),
            None
        );
    }
}
