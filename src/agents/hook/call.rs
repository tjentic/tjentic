//! What a client tells its hook of a call or a message, and what that comes to.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Component, Path, PathBuf},
};

use easy_ext::ext;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json, value::RawValue};
use thiserror::Error;
use uuid::Uuid;

use super::commit::Named;
use crate::{
    app,
    domain::{
        item::handoff::Transfer,
        standards::{
            moment::Moment,
            step::{Command, Step, StrExt as _, Tool, Written},
        },
    },
    shell::{Reading, Run},
    skills::{Selected, held::Agent},
    tools,
    worktree::{ContentsError, DiscoverError, NewError, PathExt as _, Worktree},
};

/// How both clients start the name of a server's tool. The server's name, `__` and the tool's own
/// follow.
const SERVER: &str = "mcp__";

/// Claude's own reviews, which its user starts with a `/` before the name and its agent by opening
/// the skill of that name.
const REVIEWS: [&str; 3] = ["code-review", "review", "security-review"];

/// The commands that only move, read or print, as an agent opens a skill's file or cuts what a
/// command prints.
const READERS: [&str; 9] = [
    "cat", "cd", "echo", "grep", "head", "nl", "sed", "tail", "wc",
];

/// What the client tells its hook, as far as TJ reads it. Both clients name these alike.
#[derive(Debug, Clone, Default, Deserialize)]
pub(super) struct Call {
    pub(super) session_id: String,
    /// The subagent that makes the call, absent for the main conversation.
    agent_id: Option<String>,
    pub(super) cwd: PathBuf,
    hook_event_name: String,
    /// How the conversation started, on `SessionStart`.
    source: Option<String>,
    tool_name: Option<String>,
    #[serde(default)]
    tool_input: Value,
    /// The message, on `UserPromptSubmit`.
    prompt: Option<String>,
    /// What it gives its tool as the client sent that, where TJ can't read it.
    #[serde(skip)]
    unread_input: Option<String>,
}

/// What the client runs its hook for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Event {
    /// An agent is about to take a step.
    Step,
    /// Every step of a reply is answered.
    Answered,
    /// A message is on its way to the agent.
    Message,
    /// A conversation compacted.
    Compacted,
    /// A conversation goes on after a compaction.
    GoesOn,
    /// A conversation starts as a copy of another.
    Copied,
    /// Nothing TJ answers.
    Other,
}

/// What a call to a tool counts as besides itself.
#[derive(Default)]
struct Stands {
    commands: Vec<&'static [&'static str]>,
    moment: Option<Moment>,
}

/// The arguments of the clients' own tools whose calls the hook is given, each of which has some
/// of them.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Input {
    /// `Edit` and `Write`.
    file_path: Option<PathBuf>,
    /// `NotebookEdit`.
    notebook_path: Option<PathBuf>,
    /// `Write`.
    content: Option<String>,
    /// `Edit`.
    old_string: Option<String>,
    new_string: Option<String>,
    /// `NotebookEdit`.
    new_source: Option<String>,
    /// `Bash`, Claude's `Monitor`, which its `Bash` hooks also get, and the patch of
    /// `apply_patch`.
    command: Option<String>,
    /// `Skill`.
    skill: Option<String>,
}

/// What a call does, before anything is asked of the repository.
pub(super) struct Doing {
    reading: Reading,
    /// What each file the call changes itself gains, where the call tells.
    added: HashMap<PathBuf, String>,
    tool: Option<Tool>,
    moment: Option<Moment>,
    opens: Option<String>,
    /// The command it runs, as it came.
    command: String,
}

/// A step a call makes, as far as that can be told.
pub(super) struct Taken {
    pub(super) step: Step,
    /// Each file it writes itself or that its commit can hold, without the rest of what the
    /// repository has changed.
    pub(super) files: Vec<PathBuf>,
    /// Those from their repository's root.
    pub(super) coming: BTreeSet<String>,
    /// What can't be told, beside which the rest still counts.
    pub(super) unclear: Vec<StepError>,
}

/// Some of what a step does can't be told.
#[derive(Debug, Error)]
pub(super) enum StepError {
    /// The command isn't in the message, since a user files it and it may hold anything.
    #[error("the command isn't Bash that TJ can read")]
    Unread,
    #[error("the --git-dir or --work-tree of a commit or push names no repository TJ can find")]
    Unplaced,
    #[error("TJ can't tell which repository {} commits to", .folder.display())]
    Repository {
        folder: PathBuf,
        #[source]
        source: DiscoverError,
    },
    #[error("TJ can't tell what the commit in {} may hold", .folder.display())]
    Changed {
        folder: PathBuf,
        #[source]
        source: ContentsError,
    },
    #[error("TJ can't tell which files in {} are new", .folder.display())]
    New {
        folder: PathBuf,
        #[source]
        source: NewError,
    },
}

impl Call {
    /// What a client would tell of `message`, written in `conversation`.
    pub(super) fn message(conversation: Uuid, message: &str) -> Self {
        Self {
            session_id: conversation.to_string(),
            hook_event_name: "UserPromptSubmit".to_owned(),
            prompt: Some(message.to_owned()),
            ..Self::default()
        }
    }

    /// What a client would tell once the steps of a reply in `conversation` are answered.
    pub(super) fn answered(conversation: Uuid) -> Self {
        Self {
            session_id: conversation.to_string(),
            hook_event_name: "PostToolBatch".to_owned(),
            ..Self::default()
        }
    }

    /// What the client sent as `input`.
    pub(super) fn read(input: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(input)
    }

    /// As [`Self::read`], for an `input` that isn't what the client says it sends: each part that
    /// is as it should be, and nothing for each that isn't.
    pub(super) fn guess(input: &[u8]) -> Self {
        let input = String::from_utf8_lossy(input);
        // One bad field, such as a text no string can hold, leaves the others to be read.
        let told: HashMap<String, &RawValue> = serde_json::from_str(&input).unwrap_or_default();
        let unread = told.get("tool_input").map(|raw| raw.get());
        let unread = unread.filter(|raw| serde_json::from_str::<Value>(raw).is_err());
        let tool_name: Option<String> = told.field("tool_name");
        let is_servers = |name: &String| name.starts_with(SERVER);
        // A server's tool may take a `command` that is only part of what it does.
        let whole = unread.filter(|_| !tool_name.as_ref().is_some_and(is_servers));
        let arguments: HashMap<String, &RawValue> = whole
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_default();
        let command: Option<String> = arguments.field("command");
        let unread = arguments.get("command").map(|raw| raw.get()).or(unread);
        Self {
            session_id: told.field("session_id"),
            agent_id: told.field("agent_id"),
            cwd: told.field("cwd"),
            hook_event_name: told.field("hook_event_name"),
            source: told.field("source"),
            tool_name,
            unread_input: unread.filter(|_| command.is_none()).map(str::to_owned),
            tool_input: match command {
                Some(command) => json!({ "command": command }),
                None => told.field("tool_input"),
            },
            prompt: told.field("prompt"),
        }
    }

    pub(super) fn event(&self) -> Event {
        match (&*self.hook_event_name, self.source.as_deref()) {
            // One whose event can't be read may be a call about to run.
            ("PreToolUse" | "", _) => Event::Step,
            ("PostToolBatch", _) => Event::Answered,
            ("UserPromptSubmit", _) => Event::Message,
            ("PostCompact", _) => Event::Compacted,
            ("SessionStart", Some("compact")) => Event::GoesOn,
            ("SessionStart", Some("fork")) => Event::Copied,
            _ => Event::Other,
        }
    }

    /// The agent it is about.
    pub(super) fn agent(&self) -> Agent<'_> {
        Agent {
            conversation: &self.session_id,
            subagent: self.agent_id.as_deref(),
        }
    }

    /// The name of this call or message, which the same one made again has too. An agent words a
    /// command's description anew each time, so only the command counts, but for a server's tool.
    pub(super) fn name(&self) -> Uuid {
        let command = &self.tool_input["command"];
        let input = if command.is_string() && self.server_tool().is_none() {
            command
        } else {
            &self.tool_input
        };
        let unread = &self.unread_input;
        let call = json!([self.tool_name, input, self.cwd, self.prompt, unread]);
        Uuid::new_v5(&Uuid::NAMESPACE_OID, call.to_string().as_bytes())
    }

    /// The server and the name of the tool it calls, where a tool server has that.
    fn server_tool(&self) -> Option<(&str, &str)> {
        let name = self.tool_name.as_deref()?.strip_prefix(SERVER)?;
        name.split_once("__")
    }

    /// What the call counts as besides itself, by its tool and what it gives that.
    fn stands_for(&self, opens: Option<&str>) -> Stands {
        let name = self.tool_name.as_deref().unwrap_or_default();
        let commands = self.server_tool().map_or(Vec::new(), |(server, tool)| {
            tools::stands_for(server, tool, &self.tool_input)
        });
        let moment = match name {
            "ExitPlanMode" => Some(Moment::Plan),
            "Skill" if opens.is_some_and(|skill| REVIEWS.contains(&skill)) => Some(Moment::Review),
            _ => None,
        };
        Stands { commands, moment }
    }

    /// What the call writes, runs and uses, for the user whose home is `home`. A script it runs by
    /// name is read too, where `scripts` gives its text.
    pub(super) fn doing(
        &self,
        home: Option<&Path>,
        scripts: &dyn Fn(&Path) -> Option<String>,
    ) -> Result<Doing, serde_json::Error> {
        let server_tool = self.server_tool();
        // A server's tools take other arguments, which may go by the same names.
        let input = match server_tool {
            None if !self.tool_input.is_null() => Input::deserialize(&self.tool_input)?,
            _ => Input::default(),
        };
        let command = input.command.clone().unwrap_or_default();
        let patches = self.tool_name.as_deref() == Some("apply_patch");
        let mut reading = if patches {
            Reading::of_patch(&command, &self.cwd)
        } else if input.command.is_some() {
            Reading::of(&command, &self.cwd, home, scripts)
        } else {
            let file = input.file_path.iter().chain(&input.notebook_path);
            Reading {
                writes: file.map(|file| self.cwd.join(file)).collect(),
                ..Reading::default()
            }
        };
        let mut added = HashMap::new();
        if patches {
            added = Reading::patched(&command, &self.cwd);
        } else if let [file] = reading.writes.as_slice()
            && let Some(text) = input.gives(file)
        {
            added.insert(file.clone(), text);
        }
        let Stands { commands, moment } = self.stands_for(input.skill.as_deref());
        reading.runs.extend(commands.into_iter().map(|words| Run {
            folder: Some(self.cwd.clone()),
            words: words.iter().map(|word| Some((*word).to_owned())).collect(),
        }));
        let tool = server_tool.map(|(server, tool)| {
            // Claude names a plugin's server `plugin_<plugin>_<server>`, and plugins `in-kebab-case`.
            let of_plugin = server.strip_prefix("plugin_");
            let named = of_plugin.and_then(|named| named.split_once('_'));
            let server = named.map_or(server, |(_, server)| server);
            Tool::parse(&format!("{server}/{tool}"))
        });
        Ok(Doing {
            reading,
            added,
            tool: tool.and_then(Result::ok),
            moment,
            opens: input.skill,
            command,
        })
    }

    /// Whether it does nothing but run `tj`, call a tool of TJ's or open a skill, each of which
    /// helps its agent go on where TJ can't tell which skills a step needs.
    pub(super) fn helps_go_on(&self) -> bool {
        let tj_s = self.server_tool().is_some_and(|(server, _)| server == "tj");
        if tj_s || self.tool_name.as_deref() == Some("Skill") {
            return true;
        }
        let Ok(Doing { reading, .. }) = self.doing(None, &|_| None) else {
            return false;
        };
        let runs: Vec<Command> = reading
            .runs
            .into_iter()
            .map(|run| Command::new(run.words))
            .collect();
        let is_tj = |run: &Command| run.starts_with("tj");
        let opens = |run: &Command| run.words().any(|word| word.ends_with("SKILL.md"));
        let reads = |run: &Command| READERS.iter().any(|reader| run.starts_with(reader));
        !reading.unread
            && reading.writes.is_empty()
            && runs.iter().any(|run| is_tj(run) || opens(run))
            && runs.iter().all(|run| is_tj(run) || reads(run))
    }

    /// The message as its user typed it, without what they pasted, or `None` for one that no user
    /// typed: a handoff's task, another agent's message or what the client says itself.
    pub(super) fn typed(&self) -> Option<String> {
        self.prompt.as_deref()?.trim_start().typed()
    }

    /// The step its user has the client take by typing the message, such as a review.
    pub(super) fn asked(&self) -> Option<Step> {
        let words = self.prompt.as_deref()?.trim_start().strip_prefix('/')?;
        let name = words.split_whitespace().next()?;
        let reviews = REVIEWS.contains(&name);
        reviews.then(|| Step::default().with_moment(Moment::Review))
    }
}

/// What the client sent, each field as it came.
#[ext(HashMapExt)]
impl HashMap<String, &RawValue> {
    /// Its field `name`, or the default where it isn't there or is something else.
    fn field<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let field = self.get(name);
        field
            .and_then(|raw| serde_json::from_str(raw.get()).ok())
            .unwrap_or_default()
    }
}

/// A message.
#[ext(StrExt)]
impl str {
    /// As [`Call::typed`].
    fn typed(&self) -> Option<String> {
        const PASTED: &str = "pasted_content";
        // The clients put what they say themselves, and what another session says, in a tag or a
        // note of their own.
        let tag = self.strip_prefix('<').is_some_and(|rest| {
            rest.starts_with(|char: char| char.is_ascii_lowercase()) && !rest.starts_with(PASTED)
        });
        let note = self.starts_with("[Cross-session");
        if tag || note || app::message(self) != self || Transfer::offered_by(self).is_some() {
            return None;
        }
        let (open, close) = (format!("<{PASTED}"), format!("</{PASTED}"));
        let mut typed = String::new();
        let mut rest = self;
        while let Some((before, after)) = rest.split_once(&open) {
            typed.push_str(before);
            typed.push('\n');
            let pasted = after.split_once(&close).map(|(_, after)| after);
            rest = pasted
                .and_then(|after| Some(after.split_once('>')?.1))
                .unwrap_or_default();
        }
        typed.push_str(rest);
        Some(typed)
    }
}

impl Input {
    /// What the call adds to `file`, which it writes.
    fn gives(&self, file: &Path) -> Option<String> {
        if let Some(content) = &self.content {
            return Some(content.added_to(&file.held()));
        }
        if let Some(new) = &self.new_string {
            return Some(new.added_to(self.old_string.as_deref().unwrap_or_default()));
        }
        self.new_source.clone()
    }
}

impl Doing {
    /// The skill it opens, as `<plugin>:<name>`.
    pub(super) fn opens(&self) -> Option<&str> {
        self.opens.as_deref()
    }

    /// What it writes itself, apart from what a commit in it holds.
    pub(super) fn writes(&self) -> &[PathBuf] {
        &self.reading.writes
    }

    /// The folder of each branch it pushes or has reviewed.
    pub(super) fn ships(&self) -> &[PathBuf] {
        &self.reading.ships
    }

    /// Whether its command names `file`, however it spells it.
    pub(super) fn names(&self, file: &Path) -> bool {
        file.to_str()
            .is_some_and(|file| self.command.contains(file))
            || self.reading.runs.iter().any(|run| {
                let mut words = run.words.iter().flatten();
                words.any(|word| run.path(word).is_some_and(|path| path == file))
            })
    }

    /// The step it makes, telling whether a file is new and what it gains only where one of
    /// `skills` asks. A commit writes every file its repository has changed, so that nothing is
    /// committed before its skills were read, whatever wrote it.
    pub(super) fn step(self, skills: &Selected) -> Taken {
        let mut failures = Vec::new();
        if self.reading.unread {
            failures.push(StepError::Unread);
        }
        if self.reading.unplaced {
            failures.push(StepError::Unplaced);
        }
        let mut changes = Changes::default();
        let mut coming = BTreeSet::new();
        for file in &self.reading.writes {
            let linked = file.linked().and_then(|file| file.in_repository());
            let named = [file.as_named(), file.in_repository(), linked];
            let added = self.added.get(file).map_or("", String::as_str);
            for place in named.into_iter().flatten() {
                coming.insert(place.clone());
                changes.add(place, added);
            }
        }
        let mut folders = self.reading.commits;
        folders.sort();
        folders.dedup();
        let named = Named::of(&self.reading.runs);
        for folder in folders {
            match folder.uncommitted(skills, named.as_ref()) {
                Ok((changed, committed)) => {
                    coming.extend(committed);
                    for (place, added) in changed {
                        changes.add(place, &added);
                    }
                }
                Err(error) => failures.push(error),
            }
        }
        let written = changes.written(skills, &mut failures);
        let commands = self.reading.runs.into_iter();
        let mut step = Step::new(written, commands.map(|run| Command::new(run.words)));
        if let Some(tool) = self.tool {
            step = step.with_tool(tool);
        }
        if let Some(moment) = self.moment {
            step = step.with_moment(moment);
        }
        Taken {
            step,
            files: coming.iter().map(Place::file).collect(),
            coming: coming.into_iter().map(|place| place.path).collect(),
            unclear: failures,
        }
    }
}

/// A file in a repository's checkout.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place {
    root: PathBuf,
    /// From the root, with `/` between its folders.
    pub(super) path: String,
}

impl Place {
    fn file(&self) -> PathBuf {
        self.root.join(&self.path)
    }
}

/// What a repository has changed, with what each file gained, and those of them a commit holds.
type Uncommitted = (Vec<(Place, String)>, Vec<Place>);

/// What a step adds to each file, by the checkout it is in.
#[derive(Default)]
struct Changes(BTreeMap<PathBuf, BTreeMap<String, String>>);

impl Changes {
    fn add(&mut self, place: Place, added: &str) {
        let files = self.0.entry(place.root).or_default();
        let known = files.entry(place.path).or_default();
        if known != added {
            known.push('\n');
            known.push_str(added);
        }
    }

    /// They, each told new or not where one of `skills` asks.
    fn written(self, skills: &Selected, failures: &mut Vec<StepError>) -> Vec<Written> {
        let mut written = Vec::new();
        for (root, files) in self.0 {
            let asked: Vec<&str> = files
                .keys()
                .map(String::as_str)
                .filter(|path| skills.asks_if_new(path))
                .collect();
            let new = root.new_files(&asked).unwrap_or_else(|source| {
                failures.push(StepError::New {
                    folder: root.clone(),
                    source,
                });
                Vec::new()
            });
            written.extend(files.into_iter().map(|(path, added)| {
                let new = new.contains(&path);
                Written::new(path, new, added)
            }));
        }
        written
    }
}

/// A path that may not exist yet.
#[ext(PathExt)]
pub(super) impl Path {
    /// It in the repository whose checkout holds it. `None` for one outside any, or in Git's own
    /// folder.
    fn in_repository(&self) -> Option<Place> {
        self.placed()?.as_named()
    }

    /// It with the links that lead to its folder followed.
    fn placed(&self) -> Option<PathBuf> {
        // The folders that exist are followed through their links, as writing the file does.
        let (real, rest) = self.parent()?.ancestors().find_map(|folder| {
            let real = dunce::canonicalize(folder).ok()?;
            Some((real, self.strip_prefix(folder).ok()?))
        })?;
        Some(real.join(rest))
    }

    /// As [`Self::in_repository`], with the names of the links that lead to it instead of theirs.
    fn as_named(&self) -> Option<Place> {
        let root = self.parent()?.repository()?;
        let parts = self
            .strip_prefix(root)
            .ok()?
            .components()
            .map(|part| match part {
                Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        (parts.first() != Some(&".git")).then(|| Place {
            root: root.to_path_buf(),
            path: parts.join("/"),
        })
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

    /// The text it holds, nothing where that can't be read.
    fn held(&self) -> String {
        let bytes = fs::read(self).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Those of `files`, from the root of its checkout, that are new.
    fn new_files(&self, files: &[&str]) -> Result<Vec<String>, NewError> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        Worktree::discover(self)
            .map_err(NewError::Repository)?
            .new_files(files)
    }

    /// The worktree that holds it. `None` for a folder outside any, or one that doesn't exist, such
    /// as one the command makes itself.
    fn worktree(&self) -> Result<Option<Worktree>, DiscoverError> {
        if matches!(self.try_exists(), Ok(false)) {
            return Ok(None);
        }
        Worktree::discover_if_in_git(self)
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
        placed.as_named().is_some_and(|named| {
            named.root == root
                && file
                    .strip_prefix(&named.path)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }

    /// The files its repository has changed since the last commit, with what each gained where one
    /// of `skills` asks, and those of them that a command's commits hold, which are all of them
    /// where `named` is `None`. None for a folder that no worktree holds.
    fn uncommitted(
        &self,
        skills: &Selected,
        named: Option<&Named>,
    ) -> Result<Uncommitted, StepError> {
        let folder = || self.to_path_buf();
        let worktree = self.worktree().map_err(|source| StepError::Repository {
            folder: folder(),
            source,
        })?;
        let Some(worktree) = worktree else {
            return Ok(Uncommitted::default());
        };
        let failed = |source| StepError::Changed {
            folder: folder(),
            source,
        };
        let changed = worktree.changed().map_err(|error| failed(error.into()))?;
        let committed = match named {
            None => changed.clone(),
            Some(named) => {
                let stages =
                    |file: &&String| named.paths.iter().any(|path| path.stages(file, &worktree));
                let mut committed: Vec<String> = changed.iter().filter(stages).cloned().collect();
                if named.takes_staged {
                    committed.extend(worktree.staged().map_err(|error| failed(error.into()))?);
                }
                committed
            }
        };
        let place = |path: String| Place {
            root: worktree.root().to_path_buf(),
            path,
        };
        let asked = changed.iter().map(String::as_str);
        let asked: Vec<&str> = asked.filter(|path| skills.asks_for_text(path)).collect();
        let before = worktree.committed(&asked).map_err(failed)?;
        let gained = |path: String| {
            let added = if skills.asks_for_text(&path) {
                let now = worktree.root().join(&path).held();
                now.added_to(before.get(&path).map_or("", String::as_str))
            } else {
                String::new()
            };
            (place(path), added)
        };
        let committed = committed.into_iter().map(place).collect();
        Ok((changed.into_iter().map(gained).collect(), committed))
    }
}

/// The tools whose calls a client gives its hook, as the pattern both clients take: its `own`,
/// those that stand for a command, and every server's where one of `skills` covers some.
pub(super) fn tools(own: &[&str], skills: &Selected) -> String {
    let mut names: Vec<String> = own.iter().map(|name| (*name).to_owned()).collect();
    let mut covering = skills.iter().map(|skill| &skill.coverage().keys().tools);
    if covering.any(|tools| !tools.is_empty()) {
        names.push(format!("{SERVER}.*"));
    } else {
        names.extend(tools::standing().map(|(server, tool)| format!("{SERVER}{server}__{tool}")));
    }
    format!("^({})$", names.join("|"))
}

#[cfg(test)]
mod tests;
