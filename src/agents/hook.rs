//! TJ's hook, `tj hook`, which a client runs before each call of a tool that may write a file, run
//! a command or stand for one, with each message of its user, and after it compacts a
//! conversation. It puts the text of the selected skills an agent needs in front of it before that
//! work, as the `[gates.skills.unread]` gate says, and has a session's agent judge the lane of code
//! before it writes any, as the `[gates.lanes.code]` gate says. Before a step that ships files, it
//! asks the `[gates.skills.unchecked]` gate what the agent lacks, and then records what it held.
//! [`skills`](crate::skills) says which skills those are and which of them the agent has.
//!
//! Each client's driver writes the [`Launch`] file and gives its client the hook at launch, only
//! where the session has a skill or the repository refuses code nobody judged.
//!
//! WORKAROUND(Claude Code 2.1.358, <https://code.claude.com/docs/en/hooks>, and Codex 0.172.0,
//! <https://learn.chatgpt.com/docs/hooks>): only a hook is shown a call before it runs and can
//! stop it, so TJ runs inside the clients. Remove when both ask the program that started them
//! about each call, in their own screens and whatever the permission mode.
//!
//! WORKAROUND(Claude Code 2.1.358, <https://code.claude.com/docs/en/hooks#userpromptsubmit>, and
//! Codex 0.172.0, <https://learn.chatgpt.com/docs/hooks>): in their own screens only a hook is
//! shown a message before the agent reads it and can add to it. Remove that event when both show
//! the program that started them each message first.
//!
//! WORKAROUND(Claude Code 2.1.358, <https://code.claude.com/docs/en/hooks#posttoolbatch>): only a
//! hook is told that every call of a reply is answered. Remove that event when Claude tells the
//! program that started it.

mod call;
mod code;
mod commit;
mod kept;
mod ship;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    error::Error as StdError,
    ffi::OsString,
    fs::{self, File},
    io,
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

use self::{
    call::{Call, Event, StepError, Taken},
    code::Told,
    kept::{Answered, KeptError, Saved},
    ship::{ShipError, Shipment},
};
use crate::{
    domain::{
        client::{Client, ParseError},
        report::{Failure, ports::Reports as _},
        session::Handle,
        standards::{
            SkillNameError, Skills, TagName,
            coverage::{self, Coverage, Keys, Listed, Work},
            step::Step,
        },
    },
    escape::StrExt as _,
    folders::Folders,
    gates::{
        Mode, ModeError,
        skills::{
            unchecked::{
                Applied,
                records::Records,
                shipping::{self, Unready},
            },
            unread::{self, Heard, Refusal, Text, Unread, Warning},
        },
    },
    ipc::runtime::{Runtime, tokio},
    plugins::revisions::{self, TextError},
    skills::{
        Need, Selected,
        held::{AccessError, Agent, Answers, Held, With},
    },
    sqlite::worker::Worker,
};

/// How long the client waits for the hook, in seconds, before it lets the call through itself.
pub const TIMEOUT: u32 = 60;

/// How long the hook works on an answer, and then on recording its failures. Both, with
/// [`FAULT_PATIENCE`], fit in [`TIMEOUT`], since a client that stops the hook drops what it
/// printed.
const PATIENCE: Duration = Duration::from_secs(20);

/// How long the hook works on what to say of a failure.
const FAULT_PATIENCE: Duration = Duration::from_secs(10);

/// What marks, among the skills an agent has had, that it was warned of code nobody judged.
const WARNED: &str = "[gates.lanes.code]";

/// The stack an answer gets, since a command nested thousands deep is read recursively.
const STACK: usize = 64 * 1024 * 1024;

/// How much of skills' text goes in one answer that isn't about a call, in UTF-16 units. Claude
/// [cuts](https://code.claude.com/docs/en/hooks#json-output) what a hook adds at 10,000, and
/// [`GIVEN_BACK`] or [`HEARD`] goes with it.
const PART: usize = 9_500;

/// What the agent is told with the skills it gets back.
const GIVEN_BACK: &str = "This conversation was compacted, which dropped the text of skills you had \
                          read. They still apply, and here is their text again";

/// What the agent is told with the skills that come with a message.
const HEARD: &str = "These skills cover this message, so apply them to what you do about it";

/// Who writes the messages a client would give its hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Messages {
    /// A person, in a client only its hook sees them in first.
    Typed,
    /// A Codex app, whose messages TJ's relay sees first, or another agent, as it does a
    /// subagent's.
    Given,
}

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
    pub skills: Selected,
    /// Whether the hook, or TJ's relay, is told when the steps of a reply are answered.
    pub answers: Answers,
    /// The conversation it opens a copy of.
    pub copy_of: Option<Handle>,
}

/// [`Launch`] as its file holds it. A file an older `tj` wrote lacks the fields with a default.
#[derive(Serialize, Deserialize)]
struct SavedLaunch {
    client: String,
    folder: PathBuf,
    #[serde(default)]
    always_on: BTreeSet<String>,
    skills: Vec<SavedSkill>,
    #[serde(default)]
    told_answered: bool,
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
    #[serde(default)]
    new_files: Vec<String>,
    #[serde(default)]
    text: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    moments: Vec<String>,
    #[serde(default)]
    phrases: Vec<String>,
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
            skills: self.skills.iter().map(SavedSkill::of).collect(),
            told_answered: self.answers == Answers::Told,
            copy_of: self.copy_of.map(Handle::native_id),
        };
        let path = scratch.join(Self::FILE);
        // A path that isn't Unicode can't be written as JSON.
        serde_json::to_vec(&saved)
            .map_err(io::Error::from)
            .and_then(|bytes| fs::write(&path, bytes))
            .map_err(|source| WriteError { path, source })
    }

    /// What each of its skills applies to.
    fn applied(&self) -> Applied<'_> {
        Applied {
            always_on: &self.always_on,
            selected: &self.skills,
        }
    }

    /// How many answers it takes, of [`PART`] each, to give back every skill a compaction may drop
    /// for good.
    pub fn back_parts(&self) -> usize {
        Self::most_parts(self.skills.lost())
    }

    /// How many it takes to give every skill a message can bring.
    pub fn message_parts(&self) -> usize {
        Self::most_parts(self.skills.heard())
    }

    fn most_parts<'a>(skills: impl Iterator<Item = &'a Listed>) -> usize {
        let texts = skills.filter_map(|skill| skill.tagged().ok());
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
                none.skills = Selected::default();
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
        let client = Client::parse(&saved.client).map_err(LaunchError::Client)?;
        let skills = saved.skills.into_iter().map(SavedSkill::listed);
        Ok(Self {
            client,
            folder: saved.folder,
            always_on: saved.always_on,
            skills: Selected::new(skills.collect::<Result<_, _>>()?),
            answers: if saved.told_answered {
                Answers::Told
            } else {
                Answers::Untold
            },
            copy_of: saved.copy_of.map(|original| Handle::new(client, original)),
        })
    }
}

impl SavedSkill {
    fn of(skill: &Listed) -> Self {
        let keys = skill.coverage().keys().clone();
        Self {
            plugin: skill.plugin().to_string(),
            name: skill.name().to_owned(),
            file: skill.file().to_path_buf(),
            files: keys.files,
            commands: keys.commands,
            new_files: keys.new_files,
            text: keys.text,
            tools: keys.tools,
            moments: keys.moments,
            phrases: keys.phrases,
        }
    }

    fn listed(self) -> Result<Listed, LaunchError> {
        let coverage = Coverage::parse(Keys {
            files: self.files,
            new_files: self.new_files,
            text: self.text,
            commands: self.commands,
            tools: self.tools,
            moments: self.moments,
            phrases: self.phrases,
        })?;
        let plugin = TagName::parse(&self.plugin)?;
        Ok(Listed::new(plugin, self.name, self.file, coverage)?)
    }
}

/// The tools whose calls a client gives its hook, as the pattern both clients take: its `own`,
/// those that stand for a command, and every server's where one of `skills` covers some.
pub(super) fn tools(own: &[&str], skills: &Selected) -> String {
    call::tools(own, skills)
}

/// The arguments that run `tj` as the hook of the launch whose scratch folder is `scratch`.
pub fn arguments(carrier: Carrier, scratch: &Path) -> [OsString; 3] {
    let launch = scratch.join(Launch::FILE);
    ["hook".into(), carrier.to_string().into(), launch.into()]
}

/// As [`arguments`], for the answer that gives part `part`, from 0, of the skills that come after a
/// compaction or with a message, for a client that takes them only in parts.
pub fn part_arguments(carrier: Carrier, scratch: &Path, part: usize) -> Vec<OsString> {
    let mut words = arguments(carrier, scratch).to_vec();
    words.push(part.to_string().into());
    words
}

/// What the hook can't tell or do.
#[derive(Debug, Error)]
enum HookError {
    /// An older or newer `tj` gave the client others.
    #[error("TJ can't read the arguments its hook was given")]
    Arguments,
    #[error("TJ can't read which skills this session has")]
    Launch(#[source] LaunchError),
    /// What the client sent isn't what it says it sends.
    #[error("TJ can't read what the client told its hook")]
    Call(#[source] serde_json::Error),
    #[error(transparent)]
    Held(#[from] AccessError),
    #[error("TJ can't give the text of {skill}")]
    Text {
        skill: String,
        #[source]
        source: Box<TextError>,
    },
    #[error(transparent)]
    Step(#[from] StepError),
    #[error(transparent)]
    Kept(#[from] KeptError),
    #[error(transparent)]
    Ship(#[from] ShipError),
    #[error(transparent)]
    Gate(ModeError),
    #[error("TJ can't tell whether this session is to write code")]
    Code(#[source] code::CodeError),
    #[error("TJ's hook wasn't done in {} seconds", .0.as_secs())]
    Slow(Duration),
    #[error("TJ's hook panicked")]
    Panicked,
    #[error("TJ can't start its hook's thread")]
    Thread(#[source] io::Error),
}

impl HookError {
    /// How an agent goes on after a step stopped for this.
    fn way_on(&self) -> &'static str {
        match self {
            Self::Arguments | Self::Launch(_) => {
                "Run `tj restart`, which opens this conversation again with its skills. Until then \
                 TJ stops every step but a `tj` command, a tool of TJ's and opening a skill. A \
                 person can also open `claude` or `codex` itself, where TJ's hook doesn't run."
            }
            Self::Held(_) => {
                "Make room on that disk, or make the file one TJ can write, then make the same call \
                 again. Until then TJ stops each step that needs a skill."
            }
            Self::Step(StepError::Unread) => {
                "Write it as plain Bash, so that TJ can check it. Made again as it is, the same \
                 call goes through."
            }
            Self::Text { .. } => {
                "Make the same call again, and it goes through without that text. `tj restart` \
                 brings the file back."
            }
            Self::Call(_)
            | Self::Step(_)
            | Self::Kept(_)
            | Self::Ship(_)
            | Self::Gate(_)
            | Self::Code(_)
            | Self::Slow(_)
            | Self::Panicked
            | Self::Thread(_) => "Make the same call again, and it goes through.",
        }
    }

    /// Whether the same step fails for it each time until someone repairs it.
    fn lasts(&self) -> bool {
        matches!(self, Self::Arguments | Self::Launch(_) | Self::Held(_))
    }

    /// It and its causes, in one line, since it may name a file or folder anyone named.
    fn told(&self) -> String {
        self.display_full().to_string().visible()
    }
}

/// What the hook says to its client, and what went wrong, for `tj report`.
#[derive(Default)]
struct Answer {
    printed: Option<Value>,
    failures: Vec<HookError>,
}

impl Answer {
    /// It, where `failures` went wrong too.
    fn with(mut self, failures: Vec<HookError>) -> Self {
        self.failures.extend(failures);
        self
    }
}

/// Why a step is stopped: once, for everything its agent lacks.
struct Stop<'a> {
    /// The skills the step itself needs.
    unread: Option<Unread<'a>>,
    /// What is lacking to ship each checkout.
    unready: Vec<Unready<'a>>,
}

/// What an agent lacks to ship a checkout, with that.
type Lacked<'a> = (&'a Shipment, Unready<'a>);

/// A Codex chat open in an app, for TJ's relay, which sees each message before Codex does and is
/// told when the steps of a reply are answered. Both are as if Codex had told the hook.
pub(super) struct Chat<'a> {
    /// The folder of the launch it opened with.
    pub(super) scratch: &'a Path,
    /// TJ's state.
    pub(super) state: &'a Path,
    /// The conversation.
    pub(super) conversation: Uuid,
}

impl Chat<'_> {
    /// The text of the skills that `message` needs and its agent hasn't had, to go with it. They
    /// count as had once it is [`Self::heard`].
    pub(super) fn hear(&self, message: &str) -> Option<String> {
        let printed = self.tell(Call::message(self.conversation, message), Arrival::Offered)?;
        let added = &printed["hookSpecificOutput"]["additionalContext"];
        added.as_str().map(str::to_owned)
    }

    /// Codex took `message` with the text [`Self::hear`] gave for it.
    pub(super) fn heard(&self, message: &str) {
        self.tell(Call::message(self.conversation, message), Arrival::Taken);
    }

    /// Every step of a reply is answered.
    pub(super) fn answered(&self) {
        self.tell(Call::answered(self.conversation), Arrival::Starts);
    }

    fn tell(&self, call: Call, arrival: Arrival) -> Option<Value> {
        let path = self.scratch.join(Launch::FILE);
        if !path.exists() {
            // It opened without the hook, as one does that has no skills.
            return None;
        }
        let state = Some(self.state.to_path_buf());
        let run = Run {
            arrival,
            ..Run::new(Carrier::Context, Some(&path), None, call, state)
        };
        let client = run.launch().map(|launch| launch.client);
        let Answer { printed, failures } = run.answer(None);
        if !failures.is_empty() {
            let session = client.map(|client| Handle::new(client, self.conversation));
            let state = self.state.to_path_buf();
            // The chat's messages don't wait for it, and nothing is left to tell of one that can't
            // be recorded.
            let _ = thread::Builder::new().spawn(move || record(&path, &state, session, &failures));
        }
        printed
    }
}

/// How far a message is on its way to its agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arrival {
    /// It starts a reply, so the one before it is over.
    Starts,
    /// The client is asked to take it, and may refuse. What it brings isn't had yet.
    Offered,
    /// The client took it, maybe while a reply still runs.
    Taken,
}

/// One run of the hook.
struct Run<'a> {
    carrier: Carrier,
    /// The launch's file, where the client named one.
    path: Option<&'a Path>,
    launch: Result<Launch, HookError>,
    /// Which part of an answer given in parts this run gives.
    part: Option<usize>,
    call: Call,
    /// How far the message it answers is, if it answers one.
    arrival: Arrival,
    home: Option<PathBuf>,
    /// TJ's state, where there is one.
    state: Option<PathBuf>,
    folders: Option<Folders>,
}

/// What a step needs, as far as it was worked out in time.
struct Looked {
    /// The skills its agent hasn't had.
    lacking: Selected,
    /// Why that can't be told, where every skill counts as lacking.
    unheld: Option<AccessError>,
    step: Step,
    unclear: Vec<StepError>,
    /// How the gate on skills is set, where the step needs one or is unclear.
    mode: Mode,
    /// The skills it opens or reads itself, which its agent has only if it goes ahead.
    opens: Selected,
    /// The files it writes itself, which its agents have saved once it goes ahead.
    saves: Vec<PathBuf>,
    /// Those and the ones it commits, which its agent answers for once it goes ahead.
    answers_for: Vec<PathBuf>,
    /// What it ships that no record covers.
    shipments: Vec<Shipment>,
    code: Option<Told>,
    failures: Vec<HookError>,
}

/// Answer what the client put on the hook's standard input, `input`, by giving `say` what to
/// print, if anything. `arguments` are those of [`arguments`] or [`part_arguments`]. `home` is the
/// user's home. `folders` hold TJ's state, which remembers the skills each conversation had, and
/// its store, which is opened only for a call that writes code and to record a failure.
pub fn answer(
    arguments: &[OsString],
    input: &[u8],
    home: Option<PathBuf>,
    folders: Option<&Folders>,
    say: impl FnOnce(&Value),
) {
    let (carrier, path, part) = match arguments {
        [carrier, path, part @ ..] => (
            carrier.to_str().and_then(|carrier| carrier.parse().ok()),
            Some(Path::new(path)),
            part.first().and_then(|part| part.to_str()?.parse().ok()),
        ),
        _ => (None, None, None),
    };
    let path = path.filter(|_| carrier.is_some());
    let scratch = path.and_then(Path::parent);
    if scratch.is_some_and(|scratch| matches!(scratch.try_exists(), Ok(false))) {
        // Its launch ended, as one does when an app closes a chat whose turn goes on. Nothing says
        // any more what the agent has had, and nothing it could do would bring that back.
        return;
    }
    let read = Call::read(input);
    let call = match &read {
        Ok(call) => call.clone(),
        Err(_) => Call::guess(input),
    };
    let conversation = Uuid::parse_str(&call.session_id).ok();
    let state = folders.and_then(|folders| folders.state().ok());
    let run = Run {
        home,
        folders: folders.cloned(),
        ..Run::new(
            carrier.unwrap_or(Carrier::Reason),
            path,
            part,
            call,
            state.map(Path::to_path_buf),
        )
    };
    let client = run.launch.as_ref().ok().map(|launch| launch.client);
    let answer = run.answer(read.err().map(HookError::Call));
    if let Some(printed) = &answer.printed {
        say(printed);
    }
    if let (Some(path), Some(state)) = (path, state) {
        let session = client.zip(conversation);
        let session = session.map(|(client, conversation)| Handle::new(client, conversation));
        // Nothing is left to tell of a failure that can't be recorded.
        let _ = record(path, state, session, &answer.failures);
    }
}

/// What `work` gives, in a thread of its own, unless it takes longer than `patience`.
fn in_time<T: Send + 'static>(
    patience: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, HookError> {
    let (sender, given) = mpsc::channel();
    thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            // Nobody waits for it once it is late.
            let _ = sender.send(work());
        })
        .map_err(HookError::Thread)?;
    given.recv_timeout(patience).map_err(|error| match error {
        RecvTimeoutError::Timeout => HookError::Slow(patience),
        RecvTimeoutError::Disconnected => HookError::Panicked,
    })
}

/// Record each of `failures` for `tj report` that the hook of the launch whose file is `launch`
/// hasn't recorded before.
fn record(
    launch: &Path,
    state: &Path,
    session: Option<Handle>,
    failures: &[HookError],
) -> Result<(), Box<dyn StdError + Send + Sync>> {
    let mut markers = Vec::new();
    let mut new = Vec::new();
    for failure in failures {
        let output = failure.display_full().to_string();
        let name = Uuid::new_v5(&Uuid::NAMESPACE_OID, output.as_bytes());
        let marker = launch.with_file_name(format!("failed-{name}"));
        // One already there, or no folder since the launch ended: nothing more to record.
        if File::create_new(&marker).is_ok() {
            markers.push(marker);
            new.push(Failure {
                at: Utc::now(),
                session,
                tj_version: env!("CARGO_PKG_VERSION").to_owned(),
                client_version: None,
                command: "tj hook".to_owned(),
                output,
            });
        }
    }
    if new.is_empty() {
        return Ok(());
    }
    let runtime = Runtime::of(state);
    let recorded = in_time(PATIENCE, move || {
        let worker = Worker::spawn(runtime.store()?)?;
        let tokio = tokio()?;
        for failure in &new {
            tokio.block_on(worker.record(failure))?;
        }
        Ok(())
    })
    .unwrap_or_else(|late| Err(late.into()));
    if recorded.is_err() {
        // The next run tries again.
        for marker in markers {
            let _ = fs::remove_file(marker);
        }
    }
    recorded
}

impl<'a> Run<'a> {
    fn new(
        carrier: Carrier,
        path: Option<&'a Path>,
        part: Option<usize>,
        call: Call,
        state: Option<PathBuf>,
    ) -> Self {
        Self {
            carrier,
            path,
            launch: path
                .ok_or(HookError::Arguments)
                .and_then(|path| Launch::read(path).map_err(HookError::Launch)),
            part,
            call,
            arrival: Arrival::Starts,
            home: None,
            state,
            folders: None,
        }
    }

    /// The answer, where `unread` is why the client's input can't be read, if it can't.
    fn answer(self, unread: Option<HookError>) -> Answer {
        let event = self.call.event();
        if event == Event::Step {
            return match self.look(unread) {
                Ok(looked) => self.step(looked),
                Err(fault) => self.faulted(fault),
            };
        }
        // Nothing but a step can be stopped, so the next one tells the agent of a failure that
        // lasts.
        let answer = match unread {
            Some(unread) => Err(unread),
            None => match event {
                Event::Message => self.message(),
                Event::GoesOn => self.give_back(),
                Event::Copied => self.take_over(),
                Event::Answered => self.held(Held::answered),
                Event::Compacted => {
                    self.held(|held| held.compacted(&Selected::default()).map(drop))
                }
                Event::Step | Event::Other => Ok(Answer::default()),
            },
        };
        answer.unwrap_or_else(|failure| Answer {
            printed: None,
            failures: vec![failure],
        })
    }

    /// What `agent` has had, or `None` where the client didn't say which launch this is.
    fn held_by(&self, agent: Agent<'_>) -> Option<Held> {
        let launch = self.launch.as_ref().ok();
        Some(Held::new(
            self.path?.parent()?,
            self.state.as_deref(),
            agent,
            launch.map_or(Answers::Untold, |launch| launch.answers),
            SystemTime::now(),
        ))
    }

    /// The answer, which is none, once `then` is done with what the agent has had.
    fn held(
        &self,
        then: impl FnOnce(&Held) -> Result<(), AccessError>,
    ) -> Result<Answer, HookError> {
        let held = self.held_by(self.call.agent());
        held.map_or(Ok(()), |held| then(&held))?;
        Ok(Answer::default())
    }

    /// The launch, whose error is told by the steps it stops.
    fn launch(&self) -> Option<&Launch> {
        self.launch.as_ref().ok()
    }

    /// What the step needs. `unread` is why the client's input can't be read, if it can't.
    fn look(&self, unread: Option<HookError>) -> Result<Looked, HookError> {
        if let Some(unread) = unread {
            return Err(unread);
        }
        let Some(launch) = self.launch().cloned() else {
            // Read again, since an error can't be copied.
            let path = self.path.ok_or(HookError::Arguments)?;
            return Err(match Launch::read(path) {
                Err(error) => HookError::Launch(error),
                Ok(_) => HookError::Panicked,
            });
        };
        let held = self
            .held_by(self.call.agent())
            .ok_or(HookError::Arguments)?;
        let scratch = self.path.and_then(Path::parent).map(Path::to_path_buf);
        let (call, home, folders) = (self.call.clone(), self.home.clone(), self.folders.clone());
        let records = self.records();
        in_time(PATIENCE, move || {
            launch.look(
                &held,
                &call,
                home.as_deref(),
                folders.as_ref(),
                scratch.as_deref(),
                records.as_ref(),
            )
        })?
    }

    /// The answer to a step that needs what `looked` says.
    fn step(&self, looked: Looked) -> Answer {
        let Looked {
            lacking,
            unheld,
            step,
            unclear,
            mode,
            opens,
            saves,
            answers_for,
            mut shipments,
            code,
            mut failures,
        } = looked;
        let (Some(held), Some(launch), Some(scratch)) = (
            self.held_by(self.call.agent()),
            self.launch(),
            self.path.and_then(Path::parent),
        ) else {
            return Answer {
                printed: None,
                failures,
            };
        };
        let warning = match code {
            Some(Told::Stopped { reason, skill }) => {
                return Answer {
                    printed: Some(self.stops(&reason, skill.as_deref())),
                    failures,
                };
            }
            Some(Told::Warned(warning)) => Some(warning),
            None => None,
        };
        let mut unread = Unread::new(lacking.needed(&Work::Step(&step)));
        let unclear = unclear.into_iter().map(HookError::from).collect::<Vec<_>>();
        if let Some(unheld) = unheld {
            if mode == Mode::Refuse && unread.is_some() {
                return self.faulted(HookError::Held(unheld)).with(failures);
            }
            failures.push(HookError::Held(unheld));
            // What the agent held can't be told, so no record says that it did.
            shipments.clear();
        }
        let answered = Answered::read(scratch, self.call.agent());
        let answered = answered.map_err(|error| failures.push(error.into())).ok();
        let (stop, warned) = match &answered {
            Some(answered) => launch.unready(&shipments, &lacking, answered),
            None => (Vec::new(), Vec::new()),
        };
        let asked: Vec<PathBuf> = stop
            .iter()
            .flat_map(|(shipment, unready)| unready.named().map(|file| shipment.path(file)))
            .collect();
        // First, since an agent asked about a file that isn't recorded as its own is asked for ever.
        let asked = match &answered {
            Some(answered) => answered.add(&asked),
            None => Ok(()),
        };
        let asks = asked.map_err(|error| failures.push(error.into())).is_ok();
        let stop = Stop {
            unread: unread.take_if(|_| mode == Mode::Refuse),
            unready: stop
                .into_iter()
                .filter(|_| asks)
                .map(|(_, unready)| unready)
                .collect(),
        };
        if stop.unread.is_some() || !stop.unready.is_empty() {
            // Where the gate before a step doesn't stop it, what is unclear is said once it runs.
            let besides = if mode == Mode::Refuse {
                &unclear[..]
            } else {
                &[]
            };
            return match self.give(&held, stop, besides) {
                Ok((printed, more)) => {
                    failures.extend(more);
                    failures.extend(unclear);
                    Answer {
                        printed: Some(printed),
                        failures,
                    }
                }
                Err(unheld) => self.faulted(HookError::Held(unheld)).with(failures),
            };
        }
        if mode == Mode::Refuse
            && let Some(first) = unclear.first()
            && self.is_first(Some(&held))
        {
            // The next same call tells no more of it, and goes through.
            let printed = Some(self.stops(&stopped_for(first), None));
            failures.extend(unclear);
            return Answer { printed, failures };
        }
        // Once nothing stops the step, which would leave the warning unsaid.
        let warning = warning.filter(|_| !matches!(held.marked(WARNED), Ok(true)));
        let mut said: Vec<String> = warning.into_iter().collect();
        if mode == Mode::Warn {
            said.extend(
                unclear
                    .iter()
                    .filter_map(|fault| Self::warns(fault, Some(&held))),
            );
        } else {
            unread = None;
        }
        failures.extend(unclear);
        said.extend(warnings(&held, unread, warned, &mut failures));
        if !opens.is_empty() {
            let opens: Vec<&Listed> = opens.iter().collect();
            let given = held.give(&opens, With::Step(self.call.name()));
            let remembered = given.and_then(|fresh| held.remember(&fresh));
            failures.extend(remembered.err().map(HookError::Held));
        }
        if let (Some(answered), Some(records), true) = (&answered, self.records(), asks) {
            if !shipments.is_empty() {
                match held.read(&launch.skills, &lacking) {
                    Ok(read) => failures.extend(shipments.iter().filter_map(|shipment| {
                        let applied = launch.applied();
                        let recorded = shipment.record(applied, &read, answered, &records);
                        recorded.err().map(HookError::from)
                    })),
                    Err(error) => failures.push(HookError::Held(error)),
                }
            }
            // After those, since a file the same call writes again is the agent's to answer for.
            failures.extend(answered.add(&answers_for).err().map(HookError::from));
        }
        if !saves.is_empty() {
            let saved = Saved::read(scratch).and_then(|saved| saved.add(&saves));
            failures.extend(saved.err().map(HookError::from));
        }
        let said = (!said.is_empty()).then(|| said.join("\n\n"));
        Answer {
            printed: said.map(|said| printed("PreToolUse", json!({ "additionalContext": said }))),
            failures,
        }
    }

    /// The records of what agents held, where there is a place for them.
    fn records(&self) -> Option<Records> {
        self.state.as_deref().map(Records::of)
    }

    /// Stop the step for what `stop` says, giving the agent the text of each skill in it and the
    /// list of files to check, and for what is `unclear` of it, if anything. Gives what to print
    /// and what went wrong.
    fn give(
        &self,
        held: &Held,
        stop: Stop<'_>,
        unclear: &[HookError],
    ) -> Result<(Value, Vec<HookError>), AccessError> {
        let Stop { unread, unready } = stop;
        let mut skills: Vec<&Listed> = unread.iter().flat_map(Unread::skills).collect();
        for skill in unready.iter().flat_map(Unready::skills) {
            if !skills.contains(&skill) {
                skills.push(skill);
            }
        }
        let fresh = held.give(&skills, With::Step(self.call.name()))?;
        let Texts { texts, untold } = Texts::read(&fresh);
        let mut failures = Vec::new();
        failures.extend(settle(held, &fresh, &untold)?.map(HookError::Held));
        let untold: Vec<HookError> = untold.into_iter().map(|(_, error)| error).collect();
        let text = match (texts.len(), skills.len() - fresh.len()) {
            (0, 0) => Text::Missing,
            (_, 0) => Text::Here,
            (0, _) => Text::Elsewhere,
            _ => Text::Partly,
        };
        let lists = unready.iter().filter_map(Unready::listed);
        let texts = (!texts.is_empty()).then(|| texts.join("\n"));
        let texts: Vec<String> = lists.chain(texts).collect();
        let besides = untold.iter().chain(unclear);
        let besides = besides.map(|fault| format!("Besides, {}. {}", fault.told(), fault.way_on()));
        let unread = unread.map(|unread| Refusal { unread, text }.to_string());
        let unready = unready
            .into_iter()
            .map(|unready| shipping::Refusal { unready, text }.to_string());
        let reasons: Vec<String> = unread.into_iter().chain(unready).chain(besides).collect();
        if !unclear.is_empty() {
            // It is told with this, so the same call isn't stopped for it again. One that can't be
            // recorded is told once more.
            let _ = held.stopped(self.call.name());
        }
        failures.extend(untold);
        let texts = (!texts.is_empty()).then(|| texts.join("\n\n"));
        let printed = self.stops(&reasons.join("\n\n"), texts.as_deref());
        Ok((printed, failures))
    }

    /// The answer to a step of which TJ can't tell what it needs, because of `fault`.
    fn faulted(&self, fault: HookError) -> Answer {
        let launched = self.launch().map(|launch| launch.folder.clone());
        let folder = launched.unwrap_or_else(|| self.call.cwd.clone());
        let (call, lasts) = (self.call.clone(), fault.lasts());
        let told = in_time(FAULT_PATIENCE, move || {
            // It may be the way to repair what fails.
            let goes_on = lasts && call.helps_go_on();
            (goes_on, unread::mode(&folder).0)
        });
        let (goes_on, mode) = told.unwrap_or((false, Mode::Refuse));
        let held = self.held_by(self.call.agent());
        let printed = match mode {
            _ if goes_on => None,
            Mode::Refuse => (lasts || self.is_first(held.as_ref()))
                .then(|| self.stops(&stopped_for(&fault), None)),
            Mode::Warn => {
                let said = Self::warns(&fault, held.as_ref());
                said.map(|said| printed("PreToolUse", json!({ "additionalContext": said })))
            }
            Mode::Off => None,
        };
        Answer {
            printed,
            failures: vec![fault],
        }
    }

    /// Whether this call is stopped for the first time, which from now on it isn't. One whose stop
    /// can't be recorded goes ahead, since it would be stopped for ever.
    fn is_first(&self, held: Option<&Held>) -> bool {
        held.is_some_and(|held| matches!(held.stopped(self.call.name()), Ok(false)))
    }

    /// What the agent is told of `fault`, once, where the gate only warns.
    fn warns(fault: &HookError, held: Option<&Held>) -> Option<String> {
        let told = fault.told();
        let mark = Uuid::new_v5(&Uuid::NAMESPACE_OID, told.as_bytes());
        let before = held.map(|held| held.marked(&format!("[{mark}]")));
        (!matches!(before, Some(Ok(true)))).then(|| {
            format!(
                "TJ let this call through, but can't tell which skills it needs: {told}. Open any \
                 skill you have listed that covers it."
            )
        })
    }

    /// What stops a call as `refusal` says, with the `text` the agent needs for it.
    fn stops(&self, refusal: &str, text: Option<&str>) -> Value {
        printed("PreToolUse", self.carrier.refuse(refusal, text))
    }

    /// The answer to a message: the text of the skills it needs, or its part of that.
    fn message(&self) -> Result<Answer, HookError> {
        let (Some(launch), Some(held)) = (self.launch(), self.held_by(self.call.agent())) else {
            return Ok(Answer::default());
        };
        let keeps = self.arrival != Arrival::Offered;
        if self.arrival == Arrival::Starts {
            held.answered()?;
        }
        let with = With::Message(self.call.name());
        let (typed, asked) = (self.call.typed(), self.call.asked());
        let lacking = held.lacks(&launch.skills, with)?;
        let mut needs: Vec<Need> = typed
            .as_deref()
            .map_or(Vec::new(), |typed| lacking.needed(&Work::Message(typed)));
        if let Some(asked) = &asked {
            for need in lacking.needed(&Work::Step(asked)) {
                if !needs.iter().any(|known| known.skill == need.skill) {
                    needs.push(need);
                }
            }
        }
        let Some(unread) = Unread::new(needs) else {
            return Ok(Answer::default());
        };
        let folder = launch.folder.clone();
        let (mode, failure) = in_time(FAULT_PATIENCE, move || unread::mode(&folder))?;
        let mut failures: Vec<HookError> = failure.map(HookError::Gate).into_iter().collect();
        let skills: Vec<&Listed> = unread.skills().collect();
        let said = match mode {
            Mode::Refuse => {
                let Texts { texts, untold } = Texts::read(&skills);
                if keeps {
                    held.give(&skills, with)?;
                    failures.extend(settle(&held, &skills, &untold)?.map(HookError::Held));
                }
                failures.extend(untold.into_iter().map(|(_, error)| error));
                texts.part(HEARD, self.part)
            }
            // The first of the runs that give the parts says it for all.
            Mode::Warn if self.part.is_none_or(|part| part == 0) => {
                let told = held.told()?;
                let unread = unread.only(|skill| !told.contains(&skill.to_string()));
                if let Some(unread) = unread.as_ref().filter(|_| keeps) {
                    held.tell(unread.skills().map(ToString::to_string))?;
                }
                unread.map(|unread| Heard(unread).to_string())
            }
            Mode::Warn | Mode::Off => None,
        };
        Ok(Answer {
            printed: said
                .map(|said| printed("UserPromptSubmit", json!({ "additionalContext": said }))),
            failures,
        })
    }

    /// The answer after a compaction: the text of the skills the agent had that no later step is
    /// sure to bring, or its part of that.
    fn give_back(&self) -> Result<Answer, HookError> {
        let (Some(launch), Some(held)) = (self.launch(), self.held_by(self.call.agent())) else {
            return Ok(Answer::default());
        };
        let Texts { texts, untold } = Texts::read(&held.compacted(&launch.skills)?);
        let given = texts.part(GIVEN_BACK, self.part);
        Ok(Answer {
            printed: given
                .map(|given| printed("SessionStart", json!({ "additionalContext": given }))),
            failures: untold.into_iter().map(|(_, error)| error).collect(),
        })
    }

    /// The answer as a copy of a conversation starts, which has the text of what the original had.
    fn take_over(&self) -> Result<Answer, HookError> {
        let original = self.launch().and_then(|launch| launch.copy_of);
        let original = original.map(|original| original.native_id().to_string());
        let original = original.and_then(|original| {
            self.held_by(Agent {
                conversation: &original,
                subagent: None,
            })
        });
        match original {
            Some(original) => self.held(|held| held.copy(&original)),
            None => Ok(Answer::default()),
        }
    }
}

/// What the agent is told of a call stopped for `fault`.
fn stopped_for(fault: &HookError) -> String {
    format!(
        "TJ stopped this call before it ran, because it can't tell which skills the call needs: \
         {}. {}",
        fault.told(),
        fault.way_on()
    )
}

/// What the agent is told of what it lacks where the gates only warn: the skills in `unread`, and
/// what each of `warned` lacks to ship. Each skill and file is named once.
fn warnings(
    held: &Held,
    unread: Option<Unread<'_>>,
    warned: Vec<Lacked<'_>>,
    failures: &mut Vec<HookError>,
) -> Vec<String> {
    if unread.is_none() && warned.is_empty() {
        return Vec::new();
    }
    let mut told = held.told().unwrap_or_else(|error| {
        failures.push(HookError::Held(error));
        HashSet::new()
    });
    let mut said = Vec::new();
    let mut tells = Vec::new();
    if let Some(unread) =
        unread.and_then(|unread| unread.only(|skill| !told.contains(&skill.to_string())))
    {
        tells.extend(unread.skills().map(ToString::to_string));
        said.push(Warning(unread).to_string());
    }
    for (shipment, unready) in warned {
        told.extend(tells.iter().cloned());
        let unready = unready.only(
            |skill| !told.contains(&skill.to_string()),
            |file| !told.contains(&shipment.mark(file)),
        );
        if let Some(unready) = unready {
            tells.extend(unready.skills().map(ToString::to_string));
            tells.extend(unready.named().map(|file| shipment.mark(file)));
            said.push(shipping::Warning(unready).to_string());
        }
    }
    failures.extend(held.tell(tells).err().map(HookError::Held));
    said
}

/// The text of skills, each in its tag, and those whose text can't be read.
struct Texts<'a> {
    texts: Vec<String>,
    untold: Vec<(&'a Listed, HookError)>,
}

impl<'a> Texts<'a> {
    fn read(skills: &[&'a Listed]) -> Self {
        let mut read = Self {
            texts: Vec::new(),
            untold: Vec::new(),
        };
        for skill in skills {
            match skill.tagged() {
                Ok(text) => read.texts.push(text),
                Err(error) => read.untold.push((*skill, error)),
            }
        }
        read
    }
}

/// Keep which of the skills `given` to the agent of `held` it has the text of, where it is
/// `untold` that of some. Gives why they won't be given again once the conversation compacts, if
/// that can't be kept.
fn settle(
    held: &Held,
    given: &[&Listed],
    untold: &[(&Listed, HookError)],
) -> Result<Option<AccessError>, AccessError> {
    let is_untold = |skill: &Listed| untold.iter().any(|(missed, _)| *missed == skill);
    if !untold.is_empty() {
        held.miss(untold.iter().map(|(skill, _)| skill.to_string()))?;
    }
    let read = given.iter().copied().filter(|skill| !is_untold(skill));
    Ok(held.remember(&read.collect::<Vec<_>>()).err())
}

/// What the hook prints to say `said` of `event`.
fn printed(event: &str, mut said: Value) -> Value {
    said["hookEventName"] = json!(event);
    json!({ "hookSpecificOutput": said })
}

impl Launch {
    /// What `call` needs of the skills its agent hasn't had, as `held` says.
    fn look(
        &self,
        held: &Held,
        call: &Call,
        home: Option<&Path>,
        folders: Option<&Folders>,
        scratch: Option<&Path>,
        records: Option<&Records>,
    ) -> Result<Looked, HookError> {
        let mut failures = Vec::new();
        let saved = scratch.and_then(|scratch| {
            let saved = Saved::read(scratch);
            saved.map_err(|error| failures.push(error.into())).ok()
        });
        let script = |file: &Path| saved.as_ref()?.text(file);
        let doing = call.doing(home, &script).map_err(HookError::Call)?;
        let opened =
            |skill: &Listed| doing.opens() == Some(&skill.to_string()) || doing.names(skill.file());
        let opens = self.skills.only(opened);
        let (lacking, unheld) = match held.lacks(&self.skills, With::Step(call.name())) {
            Ok(lacking) => (lacking, None),
            Err(error) => (self.skills.clone(), Some(error)),
        };
        let writes = doing.writes().to_vec();
        let mut unshipped = Vec::new();
        let shipments = records.map_or(Vec::new(), |records| {
            Shipment::of(doing.ships(), self, records, &mut unshipped)
        });
        failures.extend(unshipped.into_iter().map(HookError::Ship));
        let Taken {
            step,
            files,
            coming,
            unclear,
        } = doing.step(&lacking);
        // What can't be told matters only where the agent lacks a skill it could need for it.
        let lacks = lacking.iter().any(|skill| skill.coverage().is_for_steps());
        let unclear = if lacks {
            unclear
        } else {
            failures.extend(unclear.into_iter().map(HookError::from));
            Vec::new()
        };
        let writing = code::Writing {
            client: self.client,
            conversation: &call.session_id,
            launched: &self.folder,
            scratch,
            writes: &writes,
            files: &coming,
            is_subagent: call.agent().subagent.is_some(),
        };
        // Before the skills, whose text the restart this leads to would have the agent read again.
        let code = match folders.map(|folders| writing.hold(folders)).transpose() {
            Ok(told) => told.and_then(|(told, failure)| {
                failures.extend(failure.map(HookError::Gate));
                told
            }),
            Err(error) => {
                failures.push(HookError::Code(error));
                None
            }
        };
        let needs = !lacking.needed(&Work::Step(&step)).is_empty();
        let mode = if needs || !unclear.is_empty() {
            let (mode, failure) = unread::mode(&self.folder);
            failures.extend(failure.map(HookError::Gate));
            mode
        } else {
            Mode::Off
        };
        Ok(Looked {
            lacking,
            unheld,
            step,
            unclear,
            mode,
            opens,
            saves: writes,
            answers_for: files,
            shipments,
            code,
            failures,
        })
    }

    /// What its agent, which hasn't read the skills in `lacking`, lacks to ship each of `shipments`
    /// but for the files it `answered` for: what stops the step, and what it is only warned of.
    fn unready<'a>(
        &self,
        shipments: &'a [Shipment],
        lacking: &'a Selected,
        answered: &Answered,
    ) -> (Vec<Lacked<'a>>, Vec<Lacked<'a>>) {
        let (mut stops, mut warned) = (Vec::new(), Vec::new());
        for shipment in shipments {
            let unready = shipment.unready(self.applied(), lacking, answered);
            match unready.map_or(Ok(None), |unready| unready.hold(shipment.mode())) {
                Ok(warning) => warned.extend(warning.map(|warning| (shipment, warning.0))),
                Err(unready) => stops.push((shipment, unready)),
            }
        }
        (stops, warned)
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
/// Skills' texts, each in its tag.
#[ext(SliceExt)]
impl [String] {
    /// They after `intro`, or only their part `part`, which says so. `None` where there are none,
    /// or no such part.
    fn part(&self, intro: &str, part: Option<usize>) -> Option<String> {
        let Some(part) = part else {
            return (!self.is_empty()).then(|| format!("{intro}:\n\n{}", self.join("\n")));
        };
        let parts = self.parts();
        let (number, all) = (part + 1, parts.len());
        let text = parts.get(part)?;
        Some(format!("{intro}, part {number} of {all}:\n\n{text}"))
    }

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

impl Listed {
    /// Its text in its tag, read from its file.
    fn tagged(&self) -> Result<String, HookError> {
        let unread = |source| HookError::Text {
            skill: self.to_string(),
            source: Box::new(source),
        };
        Ok(Skills::new([revisions::text(self).map_err(unread)?]).to_string())
    }
}

#[cfg(test)]
mod tests;
