//! Codex's side of a session TJ starts: the screen's command line, and the thread a new launch
//! started.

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
    binding::{self, Found, SearchError},
    instructions::{self, TooLongError},
    server::{self, Server},
    settings::{self, Hook, Loading, Screen as Settings},
    wire::{ConfigRead, HooksList, ListedSkill, Model, ModelList, SkillsList, ThreadResume},
};
use crate::{
    agents::hook::{self, Launch},
    domain::{
        client::{Client, Family},
        plugin::{Identity, replica::Place},
        report::{Failure, ports::Reports as _},
        session::{Conversation, Handle, Screen, Start, ports::Driver as Port},
        standards::{
            self, SkillNameError, TagName, TwiceError,
            coverage::{Covered, SliceExt as _},
        },
    },
    escape::StrExt as _,
    folders::NotUnicodeError,
    plugins::revisions::{Skills, SkillsError},
    sqlite::worker::Worker,
};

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
    /// What the selected skills cover couldn't be written for TJ's hook to read.
    #[error(transparent)]
    Hook(#[from] hook::WriteError),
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

/// Codex won't run TJ's hook, and says so only here.
#[derive(Debug, Error)]
#[error(
    "Codex doesn't list the hook TJ gave it, so this session's agents aren't told which skills \
     cover a step"
)]
pub(super) struct UnhookedError;

/// What a Codex conversation gets of the project it opens in.
pub(super) struct Project {
    pub(super) loading: Loading,
    pub(super) instructions: String,
    /// The always-on skills, which the instructions hold too.
    pub(super) skills: standards::Skills,
    pub(super) unhooked: Option<UnhookedError>,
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
    launched: Option<Launched>,
}

impl Driver {
    /// `program`, with its profile at `home`, serving TJ's tools from `tj`, recording a start it
    /// refuses in the store `worker` holds.
    pub fn new(program: Program, home: PathBuf, tj: PathBuf, worker: Arc<Worker>) -> Self {
        Self {
            program,
            home,
            tj,
            worker,
            launched: None,
        }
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
    type StartError = StartError;
    type BindError = BindError;

    fn place(&self) -> Place {
        Place::Codex(self.home.clone())
    }

    /// Codex's screen: TJ's copies on and every other copy of theirs off, their hooks trusted,
    /// TJ's tools, and the user's developer instructions joined with the launch's label, the
    /// handoff hint and the always-on skills, read from an app-server loading the same plugins. A
    /// resume is refused while another process writes the thread.
    async fn start(&mut self, start: &Start) -> Result<Screen, StartError> {
        let screen = self.screen(start);
        // A command line the system can't start is refused before any launch is recorded, and a
        // hook Codex leaves out is told to nobody, so each is recorded here, for `tj report`.
        let failed = match &screen {
            Err(refused @ StartError::TooLong(_)) => Some(refused.to_string()),
            Ok((_, Some(unhooked))) => Some(unhooked.to_string()),
            _ => None,
        };
        if let Some(output) = failed {
            let failure = Failure {
                at: Utc::now(),
                session: match start.conversation {
                    Conversation::Resume(handle) => Some(handle),
                    Conversation::New => None,
                },
                tj_version: env!("CARGO_PKG_VERSION").to_owned(),
                client_version: None,
                command: "tj codex".to_owned(),
                output,
            };
            // The user reads the refusal returned, and works on without the hook, so a report
            // that can't be recorded changes nothing they see.
            let _ = self.worker.record(&failure).await;
        }
        screen.map(|(screen, _)| screen)
    }

    /// The thread the last new launch started, found by its instructions among the threads
    /// the CLI started in its folder since.
    fn bind(&mut self) -> impl Future<Output = Result<Option<Handle>, BindError>> {
        std::future::ready(self.bound())
    }
}

impl Driver {
    /// The selected always-on skills and the skills that say what they cover, with those of each
    /// personal plugin from another marketplace among the `listed` skills Codex loads, read from
    /// where Codex loads them. A plugin Codex doesn't load gives none, as Codex lists none of its
    /// skills. Every skill but the always-on ones reaches the thread, and its child threads, in
    /// Codex's skill list.
    fn skills(
        start: &Start,
        listed: &[ListedSkill],
    ) -> Result<(standards::Skills, Vec<Covered>), StartError> {
        let mut always_on = start.always_on.clone();
        let mut covered = start.covered.clone();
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
            covered.check_names(&found.covered)?;
            covered.extend(found.covered);
            always_on.add(found.always_on)?;
        }
        Ok((always_on, covered))
    }

    /// What Codex loads for `start` before it says what else it has, from `tj`. TJ's hook is in it
    /// wherever a skill may cover something, as any of a personal plugin's may.
    pub(super) fn first(tj: &Path, start: &Start) -> Result<Loading, StartError> {
        let mut first = Loading::new(
            start.folder.clone(),
            &start.plugins,
            &start.managed,
            &BTreeMap::new(),
        );
        if !(start.covered.is_empty() && start.personal.is_empty()) {
            first.hook = Some(Hook::new(tj, &start.scratch)?);
        }
        Ok(first)
    }

    /// What a conversation of `start` gets, as `server`, which loads what `first` says, lists it.
    pub(super) fn project(
        start: &Start,
        server: &mut Server,
        first: Loading,
    ) -> Result<Project, StartError> {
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
        let mut loading = Loading::new(
            start.folder.clone(),
            &start.plugins,
            &start.managed,
            &config.config.plugins,
        );
        let (skills, covered) = Self::skills(start, &listed)?;
        if !covered.is_empty() {
            let launch = Launch {
                client: Client::Codex,
                folder: start.folder.clone(),
                skills: covered,
            };
            launch.write(&start.scratch)?;
            loading.hook = first.hook;
        }
        loading.trust_hooks(&hooks, start.vouched);
        let unhooked = (!loading.runs_hook(&hooks)).then_some(UnhookedError);
        let instructions = instructions::compose(
            config.config.developer_instructions.as_deref(),
            start.launch,
            start.notes.as_ref(),
            &skills,
        );
        Ok(Project {
            loading,
            instructions,
            skills,
            unhooked,
        })
    }

    /// Codex's screen for `start`, as [`Port::start`] gives it, and whether Codex leaves out the
    /// hook its skills need.
    fn screen(&mut self, start: &Start) -> Result<(Screen, Option<UnhookedError>), StartError> {
        let since = Utc::now().timestamp();
        let first = Self::first(&self.tj, start)?;
        if let Conversation::Resume(handle) = start.conversation {
            self.check_free(&first, handle.native_id(), &start.folder)?;
        }
        let mut server = self.server(&first)?;
        let Project {
            loading,
            instructions,
            unhooked,
            ..
        } = Self::project(start, &mut server, first)?;
        let model = match &start.setting {
            Some(setting) => Some((
                newest(&mut server, setting.family())?,
                setting.effort().as_str(),
            )),
            None => None,
        };
        server.close();
        let screen = Settings {
            tj: self.tj.clone(),
            instructions: instructions.clone(),
        };
        let mut arguments: Vec<OsString> = vec!["--no-daemon".into()];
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
        if let Some(prompt) = &start.prompt {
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
        let screen = Screen {
            program: self.program.path().to_path_buf(),
            arguments,
            environment: Vec::new(),
            conversation,
        };
        Ok((screen, unhooked))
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
            &launched.instructions,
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
