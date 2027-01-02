//! TJ's hook, `tj hook`, which a client runs before each call of a tool that may write a file or
//! run a command, and after it compacts a conversation. It puts the text of the selected skills
//! that cover a step in front of the agent before that step, as the `[gates.skills.unread]` gate
//! says, and has a session's agent judge the lane of code before it writes any, as the
//! `[gates.lanes.code]` gate says. After a compaction it gives back the text of the skills the
//! agent opened that cover no step.
//!
//! Before a step that ships files, it asks the `[gates.skills.unchecked]` gate what the agent lacks,
//! and then records what the agent held.
//!
//! Each client's driver writes the [`Launch`] file and gives its client the hook at launch, only
//! where the session has a skill or the repository refuses code nobody judged.
//!
//! WORKAROUND(Claude Code 2.1.358, <https://code.claude.com/docs/en/hooks>, and Codex 0.172.0,
//! <https://learn.chatgpt.com/docs/hooks>): only a hook is shown a call before it runs and can
//! stop it, so TJ runs inside the clients. Remove when both ask the program that started them
//! about each call, in their own screens and whatever the permission mode.

mod code;
mod commit;

use std::{
    collections::{BTreeSet, HashSet},
    error::Error as StdError,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    mem,
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, SystemTime},
};

use chrono::Utc;
use display_full_error::DisplayFullErrorExt as _;
use easy_ext::ext;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use strum::{Display, EnumString};
use thiserror::Error;
use uuid::Uuid;

use self::code::Told;
use crate::{
    domain::{
        client::{Client, ParseError},
        report::{Failure, ports::Reports as _},
        session::Handle,
        standards::{
            SkillNameError, Skills, TagName, TwiceError,
            content::Content,
            coverage::{self, Coverage, Listed},
            step::{Command, Step},
        },
    },
    folders::Folders,
    gates::{
        Mode, ModeError, Settings,
        skills::{
            unchecked::{
                self, Applied, Unchecked,
                records::{RecordError, Records},
                shipping::{self, Unready},
            },
            unread::{Refusal, Unread, Warning},
        },
    },
    ipc::runtime::{Runtime, tokio},
    plugins::revisions::{self, TextError},
    shell::{Reading, Run},
    sqlite::worker::Worker,
    worktree::{AheadError, DiscoverError, GitError, PathExt as _, Worktree},
};

/// TJ's own tools that stand for a command, as both clients name them, with that command.
pub const TOOLS: [(&str, &[&str]); 2] = [
    ("mcp__tj__create_item", &["tj", "item", "create"]),
    ("mcp__tj__watch_pull_request", &["tj", "register"]),
];

/// How long the client waits for the hook, in seconds, before it lets the call through itself.
pub const TIMEOUT: u32 = 60;

/// How long the hook works on an answer before it lets the call through, and then on recording a
/// failure. Both fit in [`TIMEOUT`], since a client that stops the hook drops what it printed.
const PATIENCE: Duration = Duration::from_secs(20);

/// What marks, among the skills an agent has had, that it was warned of code nobody judged.
const WARNED: &str = "[gates.lanes.code]";

/// The stack an answer gets, since a command nested thousands deep is read recursively.
const STACK: usize = 64 * 1024 * 1024;

/// The most bytes of a script an agent saved that are read.
const SCRIPT: u64 = 1024 * 1024;

/// How much of the skills an agent opened goes in one answer after a compaction, in UTF-16 units.
/// Claude [cuts](https://code.claude.com/docs/en/hooks#json-output) what a hook adds at 10,000, and
/// [`GIVEN_BACK`] goes with it.
const PART: usize = 9_500;

/// What the agent is told with the skills it gets back.
const GIVEN_BACK: &str = "This conversation was compacted, which dropped the text of skills you had \
                          opened. They still apply, and here is their text again";

/// How long a conversation's skills are remembered once it opens no more.
const REMEMBERED: Duration = Duration::from_hours(90 * 24);

/// Which field of the hook's answer carries the skills' text whole to the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString)]
#[strum(serialize_all = "kebab-case")]
pub enum Carrier {
    /// The refusal's reason.
    Reason,
    /// The context added beside it.
    Context,
}

/// What a launch tells its hook: a file in the launch's scratch folder, beside which the hook
/// keeps what each agent has had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The client it runs in.
    pub client: Client,
    /// The folder the session was launched in, whose repository sets the gate.
    pub folder: PathBuf,
    /// The names of the skills that are always on.
    pub always_on: BTreeSet<String>,
    /// The selected skills that aren't always on.
    pub skills: Vec<Listed>,
    /// The conversation it opens a copy of.
    pub copy_of: Option<Handle>,
}

/// [`Launch`] as its file holds it.
#[derive(Serialize, Deserialize)]
struct SavedLaunch {
    client: String,
    folder: PathBuf,
    /// None in a file an earlier `tj` wrote.
    #[serde(default)]
    always_on: BTreeSet<String>,
    skills: Vec<SavedSkill>,
    copy_of: Option<Uuid>,
}

/// [`Listed`] as a launch's file holds it.
#[derive(Serialize, Deserialize)]
struct SavedSkill {
    plugin: String,
    name: String,
    file: PathBuf,
    files: Vec<String>,
    commands: Vec<String>,
}

/// A launch's file can't be written.
#[derive(Debug, Error)]
#[error("cannot write which skills cover what to {}", .path.display())]
pub struct WriteError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

/// A launch's file can't be read.
#[derive(Debug, Error)]
pub(super) enum LaunchError {
    /// The system refused it.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// It isn't what a launch writes.
    #[error("{} isn't a launch's skills", .path.display())]
    Decode {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: serde_json::Error,
    },
    /// It names no client TJ knows.
    #[error("the launch's client isn't one TJ knows")]
    Client(#[source] ParseError),
    /// It names a skill as no tag could.
    #[error(transparent)]
    Name(#[from] SkillNameError),
    /// It holds a pattern that isn't one.
    #[error(transparent)]
    Coverage(#[from] coverage::ParseError),
}

/// An open launch can't have the skills of the one prepared to resume its conversation.
#[derive(Debug, Error)]
pub(super) enum RenewError {
    /// Its client loaded no hook, and loads none while the conversation is open.
    #[error(
        "this chat opened without TJ's hook, so its agents aren't told which skills cover a step \
         until it is closed and opened again"
    )]
    Unhooked,
    /// The skills it has can't be read.
    #[error(transparent)]
    Read(LaunchError),
    /// No skills can't be written in their place.
    #[error(transparent)]
    Write(WriteError),
    /// The new skills can't take the place of its own.
    #[error("cannot bring {} up to date", .path.display())]
    Replace {
        /// The launch's file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
}

impl Launch {
    /// The file's name in the launch's scratch folder.
    const FILE: &str = "skills.json";

    /// Write the file in the launch's folder `scratch`.
    pub fn write(&self, scratch: &Path) -> Result<(), WriteError> {
        let saved = SavedLaunch {
            client: self.client.to_string(),
            folder: self.folder.clone(),
            always_on: self.always_on.clone(),
            skills: self
                .skills
                .iter()
                .map(|skill| SavedSkill {
                    plugin: skill.plugin().to_string(),
                    name: skill.name().to_owned(),
                    file: skill.file().to_path_buf(),
                    files: skill.coverage().files().map(str::to_owned).collect(),
                    commands: skill.coverage().commands().map(str::to_owned).collect(),
                })
                .collect(),
            copy_of: self.copy_of.map(Handle::native_id),
        };
        let path = scratch.join(Self::FILE);
        // A path that isn't Unicode can't be written as JSON.
        serde_json::to_vec(&saved)
            .map_err(io::Error::from)
            .and_then(|bytes| fs::write(&path, bytes))
            .map_err(|source| WriteError { path, source })
    }

    /// How many answers it takes, of [`PART`] each, to give back every skill that covers no step.
    pub fn parts(&self) -> usize {
        let skills = self.skills.iter();
        let texts = skills
            .filter(|skill| skill.coverage().is_empty())
            .filter_map(|skill| skill.tagged().ok());
        texts.collect::<Vec<_>>().parts().len()
    }

    /// Give the launch whose scratch folder is `open` the skills of the one whose folder is
    /// `prepared`. Codex keeps the hook, and so the folder, that an open thread started with.
    pub(super) fn renew(open: &Path, prepared: &Path) -> Result<(), RenewError> {
        let (own, new) = (open.join(Self::FILE), prepared.join(Self::FILE));
        match (own.exists(), new.exists()) {
            (false, false) => return Ok(()),
            (false, true) => return Err(RenewError::Unhooked),
            (true, true) => {}
            (true, false) => {
                let mut none = Self::read(&own).map_err(RenewError::Read)?;
                none.skills.clear();
                none.always_on.clear();
                none.write(prepared).map_err(RenewError::Write)?;
            }
        }
        // In one step, since a hook may be reading it.
        fs::rename(new, &own).map_err(|source| RenewError::Replace { path: own, source })
    }

    /// The launch whose file is `path`.
    fn read(path: &Path) -> Result<Self, LaunchError> {
        let bytes = fs::read(path).map_err(|source| LaunchError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let saved: SavedLaunch =
            serde_json::from_slice(&bytes).map_err(|source| LaunchError::Decode {
                path: path.to_path_buf(),
                source,
            })?;
        let skill = |skill: SavedSkill| -> Result<Listed, LaunchError> {
            let coverage = Coverage::parse(
                skill.files.iter().map(String::as_str),
                skill.commands.iter().map(String::as_str),
            )?;
            let plugin = TagName::parse(&skill.plugin)?;
            Ok(Listed::new(plugin, skill.name, skill.file, coverage)?)
        };
        let client = Client::parse(&saved.client).map_err(LaunchError::Client)?;
        Ok(Self {
            client,
            folder: saved.folder,
            always_on: saved.always_on,
            skills: saved
                .skills
                .into_iter()
                .map(skill)
                .collect::<Result<_, _>>()?,
            copy_of: saved.copy_of.map(|original| Handle::new(client, original)),
        })
    }
}

/// The arguments that run `tj` as the hook of the launch whose scratch folder is `scratch`.
pub fn arguments(carrier: Carrier, scratch: &Path) -> [OsString; 3] {
    let launch = scratch.join(Launch::FILE);
    ["hook".into(), carrier.to_string().into(), launch.into()]
}

/// As [`arguments`], for the answer that gives back part `part`, from 0, of the skills an agent
/// opened, for a client that takes them only in parts.
pub fn part_arguments(carrier: Carrier, scratch: &Path, part: usize) -> Vec<OsString> {
    let mut words = arguments(carrier, scratch).to_vec();
    words.push(part.to_string().into());
    words
}

/// What the client tells its hook, as far as TJ reads it. Both clients name these alike.
#[derive(Deserialize)]
struct Call {
    session_id: String,
    /// The subagent that makes the call, absent for the main conversation.
    agent_id: Option<String>,
    cwd: PathBuf,
    hook_event_name: String,
    /// How the conversation started, on `SessionStart`.
    source: Option<Source>,
    tool_name: Option<String>,
    #[serde(default)]
    tool_input: Value,
}

/// How a conversation started, of the ways the hook is given.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    /// It goes on after a compaction.
    Compact,
    /// It is a copy of another.
    Fork,
    #[serde(other)]
    Other,
}

/// The arguments of the tools whose calls the hook is given, each of which has some of them.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Input {
    /// `Edit` and `Write`.
    file_path: Option<PathBuf>,
    /// `NotebookEdit`.
    notebook_path: Option<PathBuf>,
    /// `Bash`, Claude's `Monitor`, which its `Bash` hooks also get, and the patch of
    /// `apply_patch`.
    command: Option<String>,
    /// `Skill`.
    skill: Option<String>,
}

/// TJ couldn't tell what to answer, so the call goes ahead.
#[derive(Debug, Error)]
enum HookError {
    /// What the client sent isn't what it says it sends.
    #[error("cannot read what the client told the hook")]
    Call(#[source] serde_json::Error),
    #[error("cannot tell which skills cover what")]
    Launch(#[source] LaunchError),
    #[error("cannot read which skills the agent has had")]
    Had(#[source] io::Error),
    #[error("cannot record what the agent has had or written")]
    Record(#[source] io::Error),
    #[error("cannot tell which files agents have saved")]
    Saved(#[source] io::Error),
    #[error("cannot tell which files the agent has written")]
    Written(#[source] io::Error),
    #[error("cannot tell which files {} ships", .folder.display())]
    Ahead {
        folder: PathBuf,
        #[source]
        source: AheadError,
    },
    #[error("cannot record which skills the agent held when it shipped its files")]
    Shipment(#[source] RecordError),
    #[error("cannot give the text of {skill}")]
    Text {
        skill: String,
        #[source]
        source: Box<TextError>,
    },
    #[error(transparent)]
    Twice(#[from] TwiceError),
    #[error(transparent)]
    Gate(ModeError),
    #[error("cannot tell whether this session is to write code")]
    Code(#[source] code::CodeError),
    /// The command isn't in the message, since a user files it and it may hold anything.
    #[error("a command isn't Bash that TJ can read, so what it does wasn't checked")]
    Unread,
    #[error("cannot tell which repository the --git-dir or --work-tree of a commit or push names")]
    Unplaced,
    #[error("cannot tell which repository {} is in", .folder.display())]
    Repository {
        folder: PathBuf,
        #[source]
        source: DiscoverError,
    },
    #[error("cannot tell what the commit in {} may hold", .folder.display())]
    Changed {
        folder: PathBuf,
        #[source]
        source: GitError,
    },
    #[error("the hook wasn't done in {} seconds", PATIENCE.as_secs())]
    Slow,
    #[error("the hook panicked")]
    Panicked,
    #[error("cannot start the hook's thread")]
    Thread(#[source] io::Error),
}

/// What the hook says to its client, and what goes with that.
#[derive(Default)]
struct Answer {
    printed: Option<Value>,
    /// What the files the call ships were shipped with, if it goes ahead.
    shipment: Option<Shipment>,
    /// What each of the launch's records gains once the agent gets this.
    gains: Vec<(Record, Vec<String>)>,
    /// The skills it has had by then that only a compaction gives back, with the conversation's own
    /// record.
    opened: Option<(Record, Vec<String>)>,
    /// The first thing that went wrong, for `tj report`.
    failure: Option<Box<dyn StdError + Send + Sync>>,
}

/// Answer the call `input`, as the client gave it to the hook of the launch whose file is
/// `launch`, by giving `say` what to print, if anything. `part` is the one of [`part_arguments`].
/// `home` is the user's home. `folders` hold TJ's state, which remembers the skills each
/// conversation opened, and its store, which is opened only for a call that writes code and to
/// record a failure. Whatever fails, the call goes ahead.
pub fn answer(
    carrier: Carrier,
    launch: &Path,
    part: Option<usize>,
    input: Vec<u8>,
    home: Option<PathBuf>,
    folders: Option<&Folders>,
    say: impl FnOnce(&Value),
) {
    let conversation = serde_json::from_slice(&input)
        .ok()
        .and_then(|call: Call| Uuid::parse_str(&call.session_id).ok());
    let (path, own) = (launch.to_path_buf(), folders.cloned());
    let answer =
        in_time(move || decide(carrier, &path, part, &input, home.as_deref(), own.as_ref()))
            .flatten()
            .and_then(|mut answer| {
                // First, since a file the same call writes again is the agent's to answer for after
                // this.
                if let Some(Err(error)) = answer.shipment.as_ref().map(Shipment::record) {
                    answer.failure.get_or_insert(Box::new(error));
                }
                // Only now that it is in time, and before the call is stopped: one that couldn't be
                // recorded would be stopped for ever.
                for (record, names) in &answer.gains {
                    record.add(names).map_err(HookError::Record)?;
                }
                if let Some((opened, skills)) = &answer.opened {
                    opened.remember(skills).map_err(HookError::Record)?;
                }
                Ok(answer)
            })
            .unwrap_or_else(|error| Answer {
                failure: Some(Box::new(error)),
                ..Answer::default()
            });
    if let Some(printed) = &answer.printed {
        say(printed);
    }
    let state = folders.and_then(|folders| folders.state().ok());
    if let (Some(failure), Some(state)) = (answer.failure, state) {
        // Nothing is left to tell of a failure that can't be recorded.
        let _ = record(launch, state, conversation, &*failure);
    }
}

/// What `work` gives, in a thread of its own, unless it takes longer than [`PATIENCE`].
fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, HookError> {
    let (sender, given) = mpsc::channel();
    thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            // Nobody waits for it once it is late.
            let _ = sender.send(work());
        })
        .map_err(HookError::Thread)?;
    given.recv_timeout(PATIENCE).map_err(|error| match error {
        RecvTimeoutError::Timeout => HookError::Slow,
        RecvTimeoutError::Disconnected => HookError::Panicked,
    })
}

/// Record `failure` for `tj report`, unless this launch's hook recorded one before.
fn record(
    launch: &Path,
    state: &Path,
    conversation: Option<Uuid>,
    failure: &(dyn StdError + Send + Sync),
) -> Result<(), Box<dyn StdError + Send + Sync>> {
    let marker = launch.with_extension("failed");
    // One already there, or no folder since the launch ended: nothing more to record.
    File::create_new(&marker)?;
    let client = Launch::read(launch).ok().map(|launch| launch.client);
    let failure = Failure {
        at: Utc::now(),
        session: client
            .zip(conversation)
            .map(|(client, conversation)| Handle::new(client, conversation)),
        tj_version: env!("CARGO_PKG_VERSION").to_owned(),
        client_version: None,
        command: "tj hook".to_owned(),
        output: failure.display_full().to_string(),
    };
    let runtime = Runtime::of(state);
    let recorded = in_time(move || {
        let worker = Worker::spawn(runtime.store()?)?;
        tokio()?.block_on(worker.record(&failure))?;
        Ok(())
    })
    .unwrap_or_else(|late| Err(late.into()));
    if recorded.is_err() {
        // The next failure tries again.
        let _ = fs::remove_file(marker);
    }
    recorded
}

fn decide(
    carrier: Carrier,
    launch: &Path,
    part: Option<usize>,
    input: &[u8],
    home: Option<&Path>,
    folders: Option<&Folders>,
) -> Result<Answer, HookError> {
    let call: Call = serde_json::from_slice(input).map_err(HookError::Call)?;
    let (agent, saved) = (Agent::of(launch, &call), Record::saved(launch));
    // On either event, since a client may lose one.
    if call.hook_event_name == "PostCompact" || call.source == Some(Source::Compact) {
        agent.forget().map_err(HookError::Record)?;
    }
    let scratch = launch.parent();
    if call.hook_event_name == "PostCompact" {
        return Ok(Answer::default());
    }
    let launch = Launch::read(launch).map_err(HookError::Launch)?;
    let state = folders.and_then(|folders| folders.state().ok());
    // No client tells its hook that a subagent goes on after a compaction.
    let opened = state
        .filter(|_| call.agent_id.is_none())
        .map(|state| Record::opened(state, &call.session_id));
    if call.hook_event_name == "SessionStart" {
        return match (call.source, opened, state) {
            (Some(Source::Compact), Some(opened), _) => launch.give_back(&opened, part),
            (Some(Source::Fork), Some(opened), Some(state)) => launch.take_over(opened, state),
            _ => Ok(Answer::default()),
        };
    }
    let remembered = |given: &[String]| {
        let lost = launch
            .skills
            .iter()
            .filter(|skill| skill.coverage().is_empty())
            .map(ToString::to_string)
            .filter(|skill| given.contains(skill))
            .collect();
        opened.map(|opened| (opened, lost))
    };
    let arguments: Input = match call.tool_name.as_deref() {
        // TJ's own tools take other arguments, which may go by the same names.
        Some(tool) if !tool.starts_with("mcp__") => {
            serde_json::from_value(call.tool_input.clone()).map_err(HookError::Call)?
        }
        _ => Input::default(),
    };
    if let Some(named) = &arguments.skill {
        let named: Vec<String> = launch
            .skills
            .iter()
            .map(ToString::to_string)
            .filter(|skill| skill == named)
            .collect();
        return Ok(Answer {
            opened: remembered(&named),
            gains: vec![(agent.had, named)],
            ..Answer::default()
        });
    }
    let command = arguments.command.as_deref().unwrap_or_default();
    let files = saved.read().map_err(HookError::Saved)?;
    let mut reading = call.reading(&arguments, home, &|script| script.saved(&files));
    // Those it reads itself, which the agent has had only if it runs.
    let given: Vec<String> = launch
        .skills
        .iter()
        .filter(|skill| reading.names(command, skill.file()))
        .map(ToString::to_string)
        .collect();
    let writes = reading.writes.clone();
    let new: Vec<String> = writes
        .iter()
        .filter_map(|file| file.to_str())
        .filter(|file| !files.contains(*file) && !file.contains('\n'))
        .map(str::to_owned)
        .collect();
    let mut failures = Vec::new();
    let ships: BTreeSet<PathBuf> = mem::take(&mut reading.ships).into_iter().collect();
    let (step, Reach { coming, written }) = step(reading, &mut failures);
    let knows = agent.knows()?;
    let mut warnings = Vec::new();
    let mut named = Vec::new();
    let mut stop = None;
    let writing = code::Writing {
        client: launch.client,
        conversation: &call.session_id,
        launched: &launch.folder,
        scratch,
        writes: &writes,
        files: &coming,
        is_subagent: call.agent_id.is_some(),
    };
    // Before the skills, whose text the restart this leads to would have the agent read again.
    match folders.map(|folders| writing.hold(folders)).transpose() {
        Ok(None) => {}
        Ok(Some((told, failure))) => {
            failures.extend(failure.map(HookError::Gate));
            match told {
                Some(Told::Stopped { reason, skill }) => {
                    return Ok(Answer {
                        printed: Some(printed(carrier.refuse(&reason, skill.as_deref()))),
                        ..Answer::default()
                    });
                }
                Some(Told::Warned(warning)) if !knows.named.contains(WARNED) => {
                    named.push(WARNED.to_owned());
                    warnings.push(warning);
                }
                Some(Told::Warned(_)) | None => {}
            }
        }
        Err(error) => failures.push(HookError::Code(error)),
    }
    let unread = Unread::find(&launch.skills, &step, |skill| knows.had(skill));
    if let Some(unread) = unread {
        let (held, failure) = unread.hold(&launch.folder);
        failures.extend(failure.map(HookError::Gate));
        match held {
            Ok(None) => {}
            Ok(Some(Warning(unread))) => {
                let unread = unread.only(|skill| !knows.named.contains(&skill.to_string()));
                if let Some(unread) = unread {
                    named.extend(unread.skills().map(ToString::to_string));
                    warnings.push(Warning(unread).to_string());
                }
            }
            Err(Refusal(unread)) => {
                let mut texts = Skills::new([]);
                // One whose text can't be given would stop the call for nothing.
                let unread = unread.only(|skill| {
                    let text = texts.give(skill);
                    text.map_err(|error| failures.push(error)).is_ok()
                });
                stop = unread.map(|unread| Stop {
                    given: unread.skills().map(ToString::to_string).collect(),
                    asked: Vec::new(),
                    reasons: vec![Refusal(unread).to_string()],
                    texts: vec![texts.to_string()],
                });
            }
        }
    }
    let mut held = knows.had.clone();
    // Claude doesn't give a subagent it starts itself the always-on skills in every session.
    if call.agent_id.is_none() {
        held.extend(launch.always_on.iter().cloned());
    }
    let mut shipment = state.map(|state| Shipment {
        records: Records::of(state),
        contents: Vec::new(),
        skills: held,
        written: agent.written.clone(),
        answers: Vec::new(),
        worktrees: BTreeSet::new(),
    });
    if let Some(shipment) = &mut shipment {
        for folder in ships {
            match launch.ship(&folder, &knows, shipment, &mut stop, &mut failures) {
                Ok(Some((warning, new))) => {
                    warnings.push(warning);
                    named.extend(new);
                }
                Ok(None) => {}
                Err(error) => failures.push(error),
            }
        }
    }
    if let Some(stop) = stop {
        let said = stop.said(carrier);
        let Stop { given, asked, .. } = stop;
        // The same call comes again and tells of the failures then, so this one needn't keep the
        // client waiting on TJ's store.
        return Ok(Answer {
            printed: Some(printed(said)),
            opened: remembered(&given),
            gains: vec![(agent.had, given), (agent.written, asked)],
            ..Answer::default()
        });
    }
    let told =
        (!warnings.is_empty()).then(|| json!({ "additionalContext": warnings.join("\n\n") }));
    Ok(Answer {
        printed: told.map(printed),
        shipment,
        opened: remembered(&given),
        gains: vec![
            (saved, new),
            (agent.had, given),
            (agent.named, named),
            (
                agent.written,
                written.iter().map(|file| file.answered()).collect(),
            ),
        ],
        failure: failures.into_iter().next().map(Into::into),
    })
}

/// A call that is stopped, once for everything its agent lacks.
#[derive(Default)]
struct Stop {
    /// What each gate that stops it says.
    reasons: Vec<String>,
    /// What the agent needs in full: the skills' texts and the lists of files to check.
    texts: Vec<String>,
    /// The skills whose texts those give.
    given: Vec<String>,
    /// The files it asks the agent to check, as [`Agent::written`] holds them.
    asked: Vec<String>,
}

impl Stop {
    fn said(&self, carrier: Carrier) -> Value {
        let text = (!self.texts.is_empty()).then(|| self.texts.join("\n\n"));
        carrier.refuse(&self.reasons.join("\n\n"), text.as_deref())
    }
}

/// The files a call ships that had no record, and what its agent held.
struct Shipment {
    records: Records,
    contents: Vec<Content>,
    skills: BTreeSet<String>,
    written: Record,
    /// What the agent answers for since, as [`Agent::written`] holds it.
    answers: Vec<String>,
    /// The roots of the worktrees asked about.
    worktrees: BTreeSet<PathBuf>,
}

impl Shipment {
    fn record(&self) -> Result<(), HookError> {
        self.records
            .add(&self.contents, &self.skills)
            .map_err(HookError::Shipment)?;
        self.written.add(&self.answers).map_err(HookError::Record)
    }
}

impl Launch {
    /// Hold shipping what the branch checked out in `folder` changes to the
    /// `[gates.skills.unchecked]` gate, and add to `shipment` each file that had no record and that
    /// the agent, which `knows` what it does, answers for. What it lacks adds to `stop`, or is the
    /// answer: a warning, with what that names as [`Agent::named`] holds it.
    fn ship(
        &self,
        folder: &Path,
        knows: &Knows,
        shipment: &mut Shipment,
        stop: &mut Option<Stop>,
        failures: &mut Vec<HookError>,
    ) -> Result<Option<(String, Vec<String>)>, HookError> {
        let Some(worktree) = folder.worktree()? else {
            return Ok(None);
        };
        if !shipment.worktrees.insert(worktree.root().to_path_buf()) {
            return Ok(None);
        }
        let settings = Settings::read(&worktree);
        let mode = settings
            .as_ref()
            .map_or(Mode::Warn, |settings| settings.unchecked_skills());
        if mode == Mode::Off {
            return Ok(None);
        }
        let ahead = worktree.ahead().map_err(|source| HookError::Ahead {
            folder: folder.to_path_buf(),
            source,
        })?;
        // Before anything that could be wrong, so that the gate can always be turned down.
        if let Some((base, head)) = &ahead.range
            && unchecked::only_sets_itself(&worktree, &ahead.paths, base, head)
        {
            return Ok(None);
        }
        if let Err(error) = settings {
            failures.push(HookError::Gate(ModeError::Settings(error)));
        }
        let applied = Applied {
            always_on: &self.always_on,
            listed: &self.skills,
        };
        let records = &shipment.records;
        let unchecked = Unchecked::find(applied, &ahead.contents, |file| records.shipments(file));
        let Some(unchecked) = unchecked else {
            return Ok(None);
        };
        let path = |content: &Content| worktree.root().join(content.path());
        // The file as it is now, apart from what it may become.
        let version = |content: &Content| path(content).join(content.blob().as_str());
        let answers = |content: &Content| {
            [path(content), version(content)]
                .iter()
                .any(|file| knows.written.contains(&file.key()))
        };
        let given = stop.iter().flat_map(|stop| stop.given.iter().cloned());
        let given: BTreeSet<String> = given.collect();
        let step = shipping::step(&unchecked);
        let unready = Unready::find(
            &unchecked,
            &step,
            applied,
            |skill| knows.had(skill) || given.contains(&skill.to_string()),
            answers,
        );
        let mut warning = None;
        match unready.map_or(Ok(None), |unready| unready.hold(mode)) {
            Ok(None) => {}
            Ok(Some(shipping::Warning(unready))) => {
                // By its content too, since another's later change to the file is another matter.
                let named = |content: &Content| version(content).key();
                let unready = unready.only(
                    |skill| !knows.named.contains(&skill.to_string()),
                    |content| !knows.named.contains(&named(content)),
                );
                if let Some(unready) = unready {
                    let skills = unready.skills().map(ToString::to_string);
                    let new = skills.chain(unready.named().map(named)).collect();
                    warning = Some((shipping::Warning(unready).to_string(), new));
                }
            }
            Err(shipping::Refusal(unready)) => {
                let mut texts = Skills::new([]);
                let unready = unready.only(
                    |skill| {
                        let text = texts.give(skill);
                        text.map_err(|error| failures.push(error)).is_ok()
                    },
                    |_| true,
                );
                if let Some(unready) = unready {
                    let stop = stop.get_or_insert_default();
                    stop.given.extend(unready.skills().map(ToString::to_string));
                    let asked = unready.named().map(|file| path(file).answered());
                    stop.asked.extend(asked);
                    let texts = Some(texts.to_string()).filter(|texts| !texts.is_empty());
                    let files = unready.listed(worktree.root());
                    stop.texts.extend(files.into_iter().chain(texts));
                    stop.reasons.push(shipping::Refusal(unready).to_string());
                }
            }
        }
        for content in unchecked.contents().filter(|content| answers(content)) {
            // While it lacks a skill, it answers for the file as it is, to ship that again with it.
            let mut covering = applied.covering(content.path());
            let version = version(content);
            shipment.answers.extend([
                path(content).unanswered(),
                if covering.all(|skill| knows.had(skill)) {
                    version.unanswered()
                } else {
                    version.answered()
                },
            ]);
            shipment.contents.push(content.clone());
        }
        Ok(warning)
    }
}

/// What the hook prints to say `said` of a call.
fn printed(mut said: Value) -> Value {
    said["hookEventName"] = json!("PreToolUse");
    json!({ "hookSpecificOutput": said })
}

impl Launch {
    /// The answer after a compaction: the text of its skills that cover no step and are in
    /// `opened`, or only its part `part`.
    fn give_back(&self, opened: &Record, part: Option<usize>) -> Result<Answer, HookError> {
        let opened = opened.read().map_err(HookError::Had)?;
        let mut failures = Vec::new();
        let texts: Vec<String> = self
            .skills
            .iter()
            .filter(|skill| skill.coverage().is_empty() && opened.contains(&skill.to_string()))
            .filter_map(|skill| skill.tagged().map_err(|error| failures.push(error)).ok())
            .collect();
        let given = match part {
            None => (!texts.is_empty()).then(|| format!("{GIVEN_BACK}:\n\n{}", texts.join("\n"))),
            Some(part) => {
                let parts = texts.parts();
                let (number, all) = (part + 1, parts.len());
                let text = parts.get(part);
                text.map(|text| format!("{GIVEN_BACK}, part {number} of {all}:\n\n{text}"))
            }
        };
        Ok(Answer {
            printed: given.map(|text| {
                json!({ "hookSpecificOutput": {
                    "hookEventName": "SessionStart",
                    "additionalContext": text,
                } })
            }),
            failure: failures.into_iter().next().map(Into::into),
            ..Answer::default()
        })
    }

    /// The answer as a copy of a conversation starts, which has the text of what the original
    /// opened: `opened`, the copy's own record in `state`, takes the original's in.
    fn take_over(&self, opened: Record, state: &Path) -> Result<Answer, HookError> {
        let Some(original) = self.copy_of else {
            return Ok(Answer::default());
        };
        let original = Record::opened(state, &original.native_id().to_string());
        let skills = original.read().map_err(HookError::Had)?;
        Ok(Answer {
            opened: Some((opened, skills.into_iter().collect())),
            ..Answer::default()
        })
    }
}

impl Listed {
    /// Its text in its tag, read from its file.
    fn tagged(&self) -> Result<String, HookError> {
        let mut text = Skills::new([]);
        text.give(self)?;
        Ok(text.to_string())
    }
}

/// Skills' texts, each in its tag.
#[ext(SliceExt)]
impl [String] {
    /// They in order, in as few parts of at most [`PART`] as keep each whole where it fits one.
    fn parts(&self) -> Vec<String> {
        let mut parts: Vec<(usize, String)> = Vec::new();
        for (size, piece) in self.iter().flat_map(|text| text.pieces(PART)) {
            match parts.last_mut() {
                Some((used, part)) if *used + 1 + size <= PART => {
                    *used += 1 + size;
                    part.push('\n');
                    part.push_str(&piece);
                }
                _ => parts.push((size, piece)),
            }
        }
        parts.into_iter().map(|(_, part)| part).collect()
    }
}

#[ext(StrExt)]
impl str {
    /// It in pieces of at most `most` UTF-16 units, each with its size, cut between lines where a
    /// line fits one.
    fn pieces(&self, most: usize) -> Vec<(usize, String)> {
        let mut pieces = vec![(0, String::new())];
        for line in self.split_inclusive('\n') {
            let mut left = line.encode_utf16().count();
            for char in line.chars() {
                let (used, _) = pieces.last().expect("it starts with one");
                let line_starts_late = left <= most && *used + left > most;
                if line_starts_late || *used + char.len_utf16() > most {
                    pieces.push((0, String::new()));
                }
                let (used, piece) = pieces.last_mut().expect("it starts with one");
                *used += char.len_utf16();
                left -= char.len_utf16();
                piece.push(char);
            }
        }
        pieces
    }
}

impl Carrier {
    /// The answer that stops a call as `refusal` says, with the `text` the agent needs for it.
    fn refuse(self, refusal: &str, text: Option<&str>) -> Value {
        let mut said = json!({
            "permissionDecision": "deny",
            "permissionDecisionReason": refusal,
        });
        match (self, text) {
            (_, None) => {}
            (Self::Reason, Some(text)) => {
                said["permissionDecisionReason"] = json!(format!("{refusal}\n\n{text}"));
            }
            (Self::Context, Some(text)) => said["additionalContext"] = json!(text),
        }
        said
    }
}

impl Skills {
    /// Add the text of `skill`, read from its file.
    fn give(&mut self, skill: &Listed) -> Result<(), HookError> {
        let text = revisions::text(skill).map_err(|source| HookError::Text {
            skill: skill.to_string(),
            source: Box::new(source),
        })?;
        Ok(self.add([text])?)
    }
}

impl Call {
    /// What the call writes and runs, with the `scripts` it runs by name, as [`Reading::of`] has them.
    fn reading(
        &self,
        arguments: &Input,
        home: Option<&Path>,
        scripts: &dyn Fn(&Path) -> Option<String>,
    ) -> Reading {
        let tool = self.tool_name.as_deref().unwrap_or_default();
        let command = arguments.command.as_deref().unwrap_or_default();
        match tool {
            "apply_patch" => Reading::of_patch(command, &self.cwd),
            _ if arguments.command.is_some() => Reading::of(command, &self.cwd, home, scripts),
            _ => {
                let file = arguments.file_path.iter().chain(&arguments.notebook_path);
                let run = TOOLS.iter().filter(|(name, _)| *name == tool);
                Reading {
                    writes: file.map(|file| self.cwd.join(file)).collect(),
                    runs: run
                        .map(|(_, words)| Run {
                            folder: Some(self.cwd.clone()),
                            words: words.iter().map(|word| Some((*word).to_owned())).collect(),
                        })
                        .collect(),
                    ..Reading::default()
                }
            }
        }
    }
}

impl Reading {
    /// Whether `command`, which this reads, names `file`, however it spells it.
    fn names(&self, command: &str, file: &Path) -> bool {
        file.to_str().is_some_and(|file| command.contains(file))
            || self.runs.iter().any(|run| {
                let mut words = run.words.iter().flatten();
                words.any(|word| run.path(word).is_some_and(|path| path == file))
            })
    }
}

/// The files a call reaches, beside its step.
struct Reach {
    /// Those it writes itself or its commit can hold, from their repository's root, without the rest
    /// of what the repository has changed.
    coming: BTreeSet<String>,
    /// Where each of those is.
    written: Vec<PathBuf>,
}

/// The step `reading` makes, and the files it reaches. A commit writes every file its repository has
/// changed, so that nothing is committed before its skills were read, whatever wrote it. What can't
/// be read adds to `failures`, and the rest still counts.
fn step(reading: Reading, failures: &mut Vec<HookError>) -> (Step, Reach) {
    if reading.unread {
        failures.push(HookError::Unread);
    }
    if reading.unplaced {
        failures.push(HookError::Unplaced);
    }
    let linked = reading.writes.iter().filter_map(|file| file.linked());
    let mut written: Vec<PathBuf> = linked
        .chain(reading.writes.iter().cloned())
        .filter_map(|file| file.placed())
        .collect();
    let mut files: BTreeSet<String> = reading
        .writes
        .iter()
        .flat_map(|file| {
            let linked = file.linked().and_then(|file| file.in_repository());
            [file.as_named(), file.in_repository(), linked]
        })
        .flatten()
        .collect();
    let mut coming = files.clone();
    let named = commit::Named::of(&reading.runs);
    for folder in BTreeSet::from_iter(reading.commits) {
        match folder.uncommitted(named.as_ref()) {
            Ok(Some(uncommitted)) => {
                let Uncommitted {
                    root,
                    changed,
                    committed,
                } = uncommitted;
                written.extend(committed.iter().map(|file| root.join(file)));
                files.extend(changed);
                coming.extend(committed);
            }
            Ok(None) => {}
            Err(error) => failures.push(error),
        }
    }
    let commands = reading.runs.into_iter().map(|run| Command::new(run.words));
    (Step::new(files, commands), Reach { coming, written })
}

/// A path that may not exist yet.
#[ext(PathExt)]
impl Path {
    /// The text of the file, if it is one of `files`, however its folders are spelled, and no longer
    /// than [`SCRIPT`].
    fn saved(&self, files: &HashSet<String>) -> Option<String> {
        let real = dunce::canonicalize(self).ok()?;
        let named = |file: &String| {
            let file = Path::new(file);
            file == self
                || file.file_name() == self.file_name()
                    && dunce::canonicalize(file).is_ok_and(|file| file == real)
        };
        let size = fs::metadata(&real).ok()?.len();
        (files.iter().any(named) && size <= SCRIPT)
            .then(|| fs::read_to_string(&real).ok())
            .flatten()
    }

    /// It from the root of the repository whose checkout holds it, with `/` between its folders.
    /// `None` for one outside any, or in Git's own folder.
    fn in_repository(&self) -> Option<String> {
        self.placed()?.as_named()
    }

    /// It with the folders that exist followed through their links, as writing the file does.
    fn placed(&self) -> Option<PathBuf> {
        let (real, rest) = self.parent()?.ancestors().find_map(|folder| {
            let real = dunce::canonicalize(folder).ok()?;
            Some((real, self.strip_prefix(folder).ok()?))
        })?;
        Some(real.join(rest))
    }

    /// A name for it that holds no line break, whatever its own does.
    fn key(&self) -> String {
        // Git writes `/` between folders, where Windows writes `\`.
        let path: PathBuf = self.components().collect();
        let path = path.to_string_lossy();
        Uuid::new_v5(&Uuid::NAMESPACE_OID, path.as_bytes()).to_string()
    }

    /// The line that adds it to the files an agent answers for.
    fn answered(&self) -> String {
        format!("+{}", self.key())
    }

    /// The line that takes it out of them.
    fn unanswered(&self) -> String {
        format!("-{}", self.key())
    }

    /// The worktree that holds it. `None` for a folder outside any, or one that doesn't exist, such
    /// as one the command makes itself.
    fn worktree(&self) -> Result<Option<Worktree>, HookError> {
        if matches!(self.try_exists(), Ok(false)) {
            return Ok(None);
        }
        Worktree::discover_if_in_git(self).map_err(|source| HookError::Repository {
            folder: self.to_path_buf(),
            source,
        })
    }

    /// As [`Self::in_repository`], with the names of the links that lead to it instead of theirs.
    fn as_named(&self) -> Option<String> {
        let parts = self
            .strip_prefix(self.parent()?.repository()?)
            .ok()?
            .components()
            .map(|part| match part {
                std::path::Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        (parts.first() != Some(&".git")).then(|| parts.join("/"))
    }

    /// The nearest folder above it that exists.
    fn existing(&self) -> Option<PathBuf> {
        let folder = self.parent()?.ancestors().find(|folder| folder.is_dir())?;
        Some(folder.to_path_buf())
    }

    /// The file it is a link to, which writing it writes, whether or not that exists yet.
    fn linked(&self) -> Option<PathBuf> {
        let target = self.parent()?.join(fs::read_link(self).ok()?);
        Some(dunce::canonicalize(&target).unwrap_or(target))
    }

    /// Whether staging it stages the whole repository `worktree` is a checkout of or, by its name
    /// from the root, `file`. One in another repository stages nothing of this one's.
    fn stages(&self, file: &str, worktree: &Worktree) -> bool {
        let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let root = real(worktree.root());
        let Some(placed) = self.placed() else {
            return true;
        };
        if root.starts_with(&placed) || root.starts_with(real(self)) {
            return true;
        }
        placed.parent().and_then(Path::repository) == Some(&root)
            && placed.as_named().is_some_and(|named| {
                file.strip_prefix(&named)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
    }

    /// What its repository has changed since the last commit, and what of that a command's commits
    /// hold, which is all of it where `named` is `None`. `None` for a folder outside any repository.
    fn uncommitted(&self, named: Option<&commit::Named>) -> Result<Option<Uncommitted>, HookError> {
        let Some(worktree) = self.worktree()? else {
            return Ok(None);
        };
        let failed = |source| HookError::Changed {
            folder: self.to_path_buf(),
            source,
        };
        let changed = worktree.changed().map_err(failed)?;
        let committed = match named {
            None => changed.clone(),
            Some(named) => {
                let mut committed = if named.takes_staged {
                    worktree.staged().map_err(failed)?
                } else {
                    Vec::new()
                };
                let stages =
                    |file: &String| named.paths.iter().any(|path| path.stages(file, &worktree));
                committed.extend(changed.iter().filter(|file| stages(file)).cloned());
                committed
            }
        };
        Ok(Some(Uncommitted {
            root: worktree.root().to_path_buf(),
            changed,
            committed,
        }))
    }
}

/// A repository's files that aren't committed yet, from its root.
struct Uncommitted {
    root: PathBuf,
    changed: Vec<String>,
    /// Those a command's commits hold.
    committed: Vec<String>,
}

/// What the hook keeps for one agent of a launch, beside the launch's file. A subagent starts
/// without what its parent read, so it has its own.
struct Agent {
    /// The skills whose text it was given or opened.
    had: Record,
    /// What a warning named, so that it is told once: skills, and files by their key.
    named: Record,
    /// The files it answers for: a line adds each it wrote, committed or was asked to check, or
    /// one version of it that it shipped without a skill, and one takes it out once it shipped it.
    written: Record,
}

impl Agent {
    /// The agent that makes `call`.
    fn of(launch: &Path, call: &Call) -> Self {
        // Clients choose these names, so the files' are made from them.
        let agent = format!(
            "{}\n{}",
            call.session_id,
            call.agent_id.as_deref().unwrap_or_default()
        );
        let name = Uuid::new_v5(&Uuid::NAMESPACE_OID, agent.as_bytes());
        let record = |kind| Record(launch.with_file_name(format!("{kind}-{name}")));
        Self {
            had: record("had"),
            named: record("named"),
            written: record("written"),
        }
    }

    /// Forget what it read, since compacting a conversation drops that from it.
    fn forget(&self) -> io::Result<()> {
        self.had.forget()?;
        self.named.forget()
    }

    fn knows(&self) -> Result<Knows, HookError> {
        let mut written = HashSet::new();
        for line in self.written.lines().map_err(HookError::Written)? {
            match line.split_at_checked(1) {
                Some(("+", file)) => written.insert(file.to_owned()),
                Some((_, file)) => written.remove(file),
                None => false,
            };
        }
        Ok(Knows {
            had: self
                .had
                .read()
                .map_err(HookError::Had)?
                .into_iter()
                .collect(),
            named: self.named.read().map_err(HookError::Had)?,
            written,
        })
    }
}

/// An agent's records as they are before a call.
struct Knows {
    had: BTreeSet<String>,
    named: HashSet<String>,
    written: HashSet<String>,
}

impl Knows {
    fn had(&self, skill: &Listed) -> bool {
        self.had.contains(&skill.to_string())
    }
}

/// What the hook remembers from one call to the next: names, a line each in a file of their own.
#[derive(Clone)]
struct Record(PathBuf);

impl Record {
    /// The skills the main agent of the conversation `session_id` opened in any launch, kept in TJ's
    /// `state` folder, since a conversation keeps their text when it is closed and resumed.
    fn opened(state: &Path, session_id: &str) -> Self {
        let name = Uuid::new_v5(&Uuid::NAMESPACE_OID, session_id.as_bytes());
        Self(state.join("opened-skills").join(name.to_string()))
    }

    /// The files agents of this launch saved, by path, kept beside `launch`.
    fn saved(launch: &Path) -> Self {
        Self(launch.with_file_name("saved"))
    }

    fn read(&self) -> io::Result<HashSet<String>> {
        Ok(self.lines()?.into_iter().collect())
    }

    /// The names in the order they were added.
    fn lines(&self) -> io::Result<Vec<String>> {
        match fs::read_to_string(&self.0) {
            Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// Add `names` in one write, since an agent's calls can run together.
    fn add(&self, names: &[String]) -> io::Result<()> {
        if names.is_empty() {
            return Ok(());
        }
        let lines = names.join("\n") + "\n";
        let mut file = OpenOptions::new().create(true).append(true).open(&self.0)?;
        file.write_all(lines.as_bytes())
    }

    /// As [`Self::add`], in a folder that holds every conversation's. The first of a conversation's
    /// removes those of conversations that opened none for [`REMEMBERED`].
    fn remember(&self, skills: &[String]) -> io::Result<()> {
        if let (false, false, Some(folder)) = (skills.is_empty(), self.0.exists(), self.0.parent())
        {
            fs::create_dir_all(folder)?;
            let now = SystemTime::now();
            for other in fs::read_dir(folder)?.flatten() {
                let changed = other.metadata().and_then(|file| file.modified()).ok();
                let age = changed.and_then(|changed| now.duration_since(changed).ok());
                if age.is_some_and(|age| age > REMEMBERED) {
                    // Another conversation's hook may have removed it.
                    let _ = fs::remove_file(other.path());
                }
            }
        }
        self.add(skills)
    }

    /// Forget them.
    fn forget(&self) -> io::Result<()> {
        match fs::remove_file(&self.0) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}
