//! Prepares Claude Code sessions with the project's plugins and connects app conversations to
//! the shared relay.

/// The model and effort a launch runs with, whatever the environment says.
pub(crate) mod model;
/// The monitor plugin, which shows a session's pull-request notices in Claude's screen.
mod monitor;
pub(super) mod protocol;
/// What would stop a session nobody watches from opening.
pub mod questions;
/// What Claude's profile says of its conversations.
pub(super) mod records;
/// A subagent on Claude, without a screen.
mod subagent;
/// What Claude's account has left.
pub mod usage;
/// A session's notices and messages as events of its monitor.
pub mod watch;

use std::{
    collections::{BTreeMap, BTreeSet},
    convert::Infallible,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};
use thiserror::Error;
use uuid::Uuid;

use super::hook::{self, Carrier, Launch, Messages};
use crate::{
    agents::mcp::Host,
    config::ErrorExt as _,
    domain::{
        client::Client,
        item::handoff,
        plugin::{Identity, Managed, replica::Place},
        session::{
            Conversation, Handle, Screen, Start, ports,
            restart::{self, Activity, ELSEWHERE},
        },
        standards::{SkillNameError, Skills, TagName, TwiceError, coverage::Listed},
        subagent as subagents,
    },
    escape::StrExt as _,
    folders::{NotUnicodeError, PathExt as _},
    history::{self, claude::Profile},
    notes::claude as memory,
    plugins::{
        claude::{self as installs, Installs},
        revisions::{self, Install},
    },
    skills::{Selected, held::Answers},
};
use model::Variables;
use monitor::Monitor;
use questions::consent::Consent;

/// The tools a TJ session never offers. The `=` form keeps each variadic flag from taking the next
/// argument, and the shell's patterns are guardrails, not locks: the shell holds your `gh` login
/// and can start any program.
const DISALLOWED: [&str; 14] = [
    // Claude's feedback to its vendor, since TJ's `report` takes errors.
    "--disallowedTools=SendFeedback",
    // Setting a commit's status, which only `tj review` does.
    "--disallowedTools=Bash(gh api *statuses*)",
    // Every way to start another agent but TJ's own, which has the work judged first and sets its
    // model from the lane.
    "--disallowedTools=Agent",
    "--disallowedTools=Workflow",
    "--disallowedTools=Bash(claude -p *)",
    "--disallowedTools=Bash(claude * -p *)",
    "--disallowedTools=Bash(claude --print *)",
    "--disallowedTools=Bash(claude * --print *)",
    "--disallowedTools=Bash(codex exec *)",
    "--disallowedTools=Bash(codex * exec *)",
    "--disallowedTools=Bash(codex e *)",
    "--disallowedTools=Bash(codex * e *)",
    "--disallowedTools=Bash(codex review *)",
    "--disallowedTools=Bash(codex * review *)",
];

/// Claude's own tools whose calls TJ's hook is given: those that write a file or run a command, the
/// one that opens a skill and the one that puts a plan to its user.
const HOOKED: [&str; 6] = [
    "Edit",
    "Write",
    "NotebookEdit",
    "Bash",
    "Skill",
    "ExitPlanMode",
];

/// The settings files whose `enabledPlugins` Claude reads in a folder, under `.claude/`.
const PROJECT_SETTINGS: [&str; 2] = ["settings.json", "settings.local.json"];

/// Claude Code's program could not be found.
#[derive(Debug, Error)]
#[error("Claude Code's `claude` is not on PATH: install Claude Code")]
pub struct MissingError(#[source] which::Error);

/// What Claude Code loads by itself from the folder it starts in or one above it.
pub const FILES: &[&str] = &[".claude", ".mcp.json", "CLAUDE.md", "CLAUDE.local.md"];

/// Claude's screen can't be made ready.
#[derive(Debug, Error)]
pub enum StartError {
    /// TJ's instructions couldn't be written for Claude to read.
    #[error("cannot write TJ's instructions to {}", .path.display())]
    Instructions {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// What the selected skills cover couldn't be written for TJ's hook to read.
    #[error(transparent)]
    Hook(#[from] hook::WriteError),
    /// The monitor plugin couldn't be written.
    #[error("cannot write TJ's monitor plugin in {}", .folder.display())]
    Monitor {
        /// Its folder.
        folder: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The memory notes' folder can't be named in Claude's settings.
    #[error("cannot give Claude the memory notes")]
    Notes(#[source] NotUnicodeError),
    /// The launch's folder can't be named in Claude's settings.
    #[error("cannot give Claude TJ's hook")]
    HookFolder(#[source] NotUnicodeError),
    /// A settings file that enables plugins couldn't be read.
    #[error("cannot read {}", .path.display())]
    Settings {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// Claude's record of its installs couldn't be read.
    #[error(transparent)]
    Installs(#[from] installs::ReadError),
    /// Claude has no install of a personal plugin for this repository, so it won't load it.
    #[error(
        "{plugin}, which this clone's personal layer selects, isn't installed for this repository in the Claude profile {}: run `claude plugin install {plugin} --scope local` in the repository with CLAUDE_CONFIG_DIR naming that profile, or remove it from the personal layer",
        .profile.display()
    )]
    NotInstalled {
        /// The plugin.
        plugin: Identity,
        /// The profile.
        profile: PathBuf,
    },
    /// A personal plugin's name can't name its skills in their tags.
    #[error("{plugin} has no plugin name TJ can name its skills by")]
    PluginName {
        /// The plugin.
        plugin: Identity,
        /// Why.
        #[source]
        source: SkillNameError,
    },
    /// A personal plugin's skills can't be used: its install couldn't be read, or its skills
    /// are refused.
    #[error("cannot use the skills of {plugin}")]
    Skills {
        /// The plugin.
        plugin: Identity,
        /// Why, boxed because a Windows path makes it large.
        #[source]
        source: Box<revisions::SkillsError>,
    },
    /// A personal plugin has an always-on skill a selected plugin of the same name has.
    #[error(transparent)]
    Twice(#[from] TwiceError),
}

/// What Claude does couldn't be told.
#[derive(Debug, Error)]
pub enum ActivityError {
    /// Claude's own record of the process says nothing of what it does.
    #[error("Claude's record of process {0} doesn't say what it does")]
    Unrecorded(u32),
    /// The conversation couldn't be read.
    #[error(transparent)]
    History(#[from] history::claude::ReadError),
}

/// Claude's option for the permission mode a session opens in. The `=` keeps a mode that starts
/// with `-` a value.
const PERMISSION_MODE: &str = "--permission-mode=";

/// Claude's strictest permission mode, in which it changes nothing.
pub(super) const STRICTEST: &str = "plan";

/// Starts Claude Code's own screen with TJ's plugins at their pins, instructions and tools.
#[derive(Debug, Clone)]
pub struct Driver {
    /// Claude Code's program.
    program: PathBuf,
    /// The running `tj`, which serves TJ's tools and the monitor's notices.
    tj: PathBuf,
    /// Claude's profile, whose user settings may enable plugins.
    profile: PathBuf,
    /// TJ's cache folder, where the monitor plugin is written.
    cache: PathBuf,
    /// The permission mode sessions open in, from the `[claude]` table of the user's
    /// `config.toml`; `None` keeps Claude's own.
    permission_mode: Option<String>,
    /// The variables TJ was started with that name Claude's models.
    variables: Variables,
    /// Your yes to TJ, which answers Claude's own trust question; `None` leaves Claude to ask.
    consent: Option<Consent>,
}

impl Driver {
    /// Claude Code's program on `PATH`, started with `tj` for TJ's tools and the monitor, with
    /// its profile at `profile` and the monitor plugin written under `cache`.
    pub fn locate(tj: &Path, profile: &Path, cache: &Path) -> Result<Self, MissingError> {
        let program = which::which("claude").map_err(MissingError)?;
        let mut driver = Self::new(program, tj, profile, cache);
        driver.variables = Variables::read(|name| std::env::var(name).ok());
        Ok(driver)
    }

    /// Claude Code's `program`, otherwise as [`Self::locate`].
    pub fn new(program: PathBuf, tj: &Path, profile: &Path, cache: &Path) -> Self {
        Self {
            program,
            tj: tj.to_path_buf(),
            profile: profile.to_path_buf(),
            cache: cache.to_path_buf(),
            permission_mode: None,
            variables: Variables::default(),
            consent: None,
        }
    }

    /// This driver, opening each session in `mode`, as Claude's `--permission-mode` takes it.
    /// It is an argument of this launch alone, so Claude started without TJ keeps its own.
    #[must_use]
    pub fn with_permission_mode(mut self, mode: Option<String>) -> Self {
        self.permission_mode = mode;
        self
    }

    /// This driver, passing `consent` on to Claude before each session.
    #[must_use]
    pub fn with_consent(mut self, consent: Consent) -> Self {
        self.consent = Some(consent);
        self
    }

    /// `--settings`, turning off Claude's own copy of each plugin TJ loads at its pin, and of
    /// every other plugin of its marketplace that [`Start::managed`] covers, that the profile's
    /// settings or a project's settings enable, in the folder or above it up to its repository's
    /// root. TJ's copies load through `--plugin-dir` as `<plugin>@inline` (R4). It also gives
    /// Claude's skill list room for `listing` characters with every description, as
    /// [`listing_fraction`] says, on top of the share those files give it, or Claude's default
    /// where none does, which the skills TJ doesn't read keep, as without TJ. And it gives Claude
    /// the memory notes, as [`memory::add`] says. And it keeps a lane's model and effort from being
    /// changed, as [`Variables::fix`] says.
    fn settings(&self, start: &Start, listing: usize) -> Result<Value, StartError> {
        let mut files = vec![SettingsFile(self.profile.join("settings.json"))];
        files.extend(SettingsFile::of_project(&start.folder));
        let mut off = BTreeMap::new();
        if let Some(marketplace) = start.managed.marketplace() {
            off.extend(start.plugins.iter().map(|plugin| {
                let identity = format!("{}@{marketplace}", plugin.revision().plugin());
                (identity, false)
            }));
        }
        let mut own: Option<f64> = None;
        for file in files {
            let settings = file.read()?;
            off.extend(ours(&settings, &start.managed).map(|identity| (identity.clone(), false)));
            // `--settings` outranks the files, so the largest share one of them sets is kept.
            if let Some(theirs) = settings.get(LISTING_SHARE).and_then(Value::as_f64) {
                own = Some(own.map_or(theirs, |own| own.max(theirs)));
            }
        }
        let mut settings = json!({ "enabledPlugins": off });
        if start.setting.is_some() {
            let own = SettingsFile(self.profile.join("settings.json")).read()?;
            settings["env"] = self.variables.fix(own.get("env"));
        }
        if let Some(notes) = &start.notes {
            memory::add(&mut settings, notes).map_err(StartError::Notes)?;
        }
        // With no skill to make room for, Claude's own share stands.
        if listing > 0 {
            let share =
                (own.unwrap_or(DEFAULT_SHARE).clamp(0.0, 1.0) + listing_fraction(listing)).min(1.0);
            settings[LISTING_SHARE] = json!(share);
        }
        Ok(settings)
    }

    /// The selected always-on skills' text and the skills that say what they cover, with those of
    /// each personal plugin from another marketplace read from Claude's own install of it, and how
    /// many characters Claude's skill list spends on every skill, theirs included. Every skill but
    /// the always-on ones reaches the session, and its subagents, in that list.
    fn skills(&self, start: &Start) -> Result<(Skills, Vec<Listed>, usize), StartError> {
        let mut always_on = start.always_on.clone();
        let mut listed = start.listed.clone();
        let listing = start.listing
            + Self::add_personal(
                &self.profile,
                &start.folder,
                &start.personal,
                &mut always_on,
                &mut listed,
            )?;
        Ok((always_on, listed, listing))
    }

    /// Give `settings`, those of `--settings`, TJ's hook when the session has any skill, one of
    /// `always_on` or of `listed`, those that aren't, or the repository refuses code nobody judged.
    /// Claude runs it beside the user's own on each tool in [`HOOKED`] and each that stands for a
    /// command, once the calls of a reply are answered, after a compaction, as a copy of a
    /// conversation starts and, where a person types them, with each of the `messages`.
    fn add_hook(
        &self,
        start: &Start,
        always_on: &Skills,
        listed: Vec<Listed>,
        messages: Messages,
        settings: &mut Value,
    ) -> Result<(), StartError> {
        let always_on: BTreeSet<String> = always_on.names().collect();
        if listed.is_empty() && always_on.is_empty() && !start.judges_code {
            return Ok(());
        }
        let launch = Launch {
            client: Client::Claude,
            folder: start.folder.clone(),
            always_on,
            skills: Selected::new(listed),
            answers: Answers::Told,
            copy_of: start.conversation.original(),
        };
        launch.write(&start.scratch)?;
        let run = |words: Vec<OsString>| -> Result<Value, StartError> {
            let mut arguments = Vec::new();
            for word in words {
                let word = Path::new(&word).text().map_err(StartError::HookFolder)?;
                arguments.push(word.to_owned());
            }
            Ok(json!({
                "type": "command",
                "command": self.tj,
                "args": arguments,
                "timeout": hook::TIMEOUT,
            }))
        };
        // Claude takes too little from one hook to hold every skill, so each gives a part.
        let parts = |count| {
            (0..count)
                .map(|part| run(hook::part_arguments(Carrier::Reason, &start.scratch, part)))
                .collect::<Result<Vec<_>, _>>()
        };
        let one = [run(hook::arguments(Carrier::Reason, &start.scratch).into())?];
        let back = parts(launch.back_parts())?;
        let starts = [
            json!({ "matcher": "fork", "hooks": one }),
            json!({ "matcher": "compact", "hooks": if back.is_empty() { &one[..] } else { &back } }),
        ];
        settings["hooks"] = json!({
            "PreToolUse": [{ "matcher": hook::tools(&HOOKED, &launch.skills), "hooks": one }],
            "PostToolBatch": [{ "hooks": one }],
            "PostCompact": [{ "hooks": one }],
            "SessionStart": starts,
        });
        let heard = parts(launch.message_parts())?;
        if messages == Messages::Typed && !heard.is_empty() {
            settings["hooks"]["UserPromptSubmit"] = json!([{ "hooks": heard }]);
        }
        Ok(())
    }

    fn add_personal(
        profile: &Path,
        folder: &Path,
        personal: &[Identity],
        always_on: &mut Skills,
        listed: &mut Vec<Listed>,
    ) -> Result<usize, StartError> {
        if personal.is_empty() {
            return Ok(0);
        }
        let mut listing = 0;
        let installs = Installs::read(profile)?;
        for plugin in personal {
            let path = installs
                .find(plugin, folder)
                .ok_or_else(|| StartError::NotInstalled {
                    plugin: plugin.clone(),
                    profile: profile.to_owned(),
                })?;
            let name =
                TagName::parse(plugin.plugin()).map_err(|source| StartError::PluginName {
                    plugin: plugin.clone(),
                    source,
                })?;
            let found = Install::new(name, path)
                .skills()
                .map_err(|source| StartError::Skills {
                    plugin: plugin.clone(),
                    source: Box::new(source),
                })?;
            listing += found.listing;
            always_on.join(listed, found.always_on, found.listed)?;
        }
        Ok(listing)
    }

    /// `--mcp-config`, naming `tj mcp` as the server of TJ's tools, loaded with the session.
    fn tools(&self, host: Host) -> Value {
        json!({
            "mcpServers": {
                "tj": {
                    "command": self.tj,
                    // Claude passes its session markers to the server.
                    "args": host.arguments(None),
                    "alwaysLoad": true,
                }
            }
        })
    }
}

impl ports::Driver for Driver {
    const CLIENT: Client = Client::Claude;

    type StartError = StartError;
    type BindError = Infallible;
    type ActivityError = ActivityError;

    /// TJ's own folder of revisions, which `--plugin-dir` reads.
    fn place(&self) -> Place {
        Place::Own
    }

    fn start(&mut self, start: &Start) -> impl Future<Output = Result<Screen, StartError>> {
        std::future::ready(self.launch(start, Seen::Screen))
    }

    /// Claude takes the conversation's ID TJ gives it, so there is nothing to find.
    fn bind(&mut self) -> impl Future<Output = Result<Option<Handle>, Infallible>> {
        std::future::ready(Ok(None))
    }

    fn activity(
        &mut self,
        client: ports::Running<'_>,
        conversation: Handle,
    ) -> impl Future<Output = Result<Activity, ActivityError>> {
        std::future::ready(self.does(client, conversation.native_id()))
    }

    /// Nothing holds a conversation Claude has open, so its screen is made as for any start.
    fn ready(&mut self, start: &Start) -> impl Future<Output = Result<Screen, StartError>> {
        std::future::ready(self.launch(start, Seen::Screen))
    }

    /// Claude saves a mode switched to at rest as it closes, and `--resume` alone opens a
    /// conversation in the user's default mode.
    fn take_over(&self, screen: &mut Screen, closed: bool) -> Option<String> {
        let last = screen.conversation.filter(|_| closed).and_then(|handle| {
            let last = self.history().last(handle.native_id()).ok()??;
            last.permission_mode
        });
        let said = last.is_none().then(|| {
            "Claude opens in plan mode, because TJ can't tell which permission mode it was in"
                .to_owned()
        });
        let mode = last.unwrap_or_else(|| STRICTEST.to_owned());
        screen.arguments.retain(|argument| {
            !argument
                .to_str()
                .is_some_and(|argument| argument.starts_with(PERMISSION_MODE))
        });
        // First, since the prompt comes after every option.
        screen
            .arguments
            .insert(0, format!("{PERMISSION_MODE}{mode}").into());
        said
    }
}

impl Driver {
    /// What TJ tells an agent whose session a person sees.
    fn hints() -> String {
        format!("{}\n\n{}", handoff::hint(), restart::HINT)
    }

    fn instructions(hints: &str, start: &Start, always_on: &str) -> String {
        let mut hint = format!("{hints}\n");
        if let Some(notes) = &start.notes {
            hint = format!("{hint}\n{}\n", notes.rule(str::visible));
        }
        if always_on.is_empty() {
            hint
        } else {
            format!("{hint}\n{always_on}")
        }
    }

    /// Claude's history in this profile.
    fn history(&self) -> Profile {
        Profile::new(self.profile.clone())
    }

    /// The permission mode `conversation` last recorded, or the strictest where that can't be read.
    fn mode(&self, conversation: Handle) -> String {
        let last = self.history().last(conversation.native_id()).ok().flatten();
        last.and_then(|last| last.permission_mode)
            .unwrap_or_else(|| STRICTEST.to_owned())
    }

    /// What `client` does with `conversation`, as [`ports::Driver::activity`] gives it.
    fn does(
        &self,
        client: ports::Running<'_>,
        conversation: Uuid,
    ) -> Result<Activity, ActivityError> {
        let history = self.history();
        let now = history
            .activity(client.process, client.since)
            .ok_or(ActivityError::Unrecorded(client.process))?;
        if now.conversation != conversation {
            return Ok(Activity::Unfit(ELSEWHERE));
        }
        if !now.resting {
            return Ok(Activity::Working);
        }
        Ok(match history.last(conversation)? {
            Some(last) => Activity::Resting(last.setting),
            None => Activity::Unfit("nothing was said in it yet"),
        })
    }

    /// Claude for `start`, `seen` as it says: its own screen, as [`ports::Driver::start`] gives it,
    /// or a subagent without one.
    fn launch(&self, start: &Start, seen: Seen<'_>) -> Result<Screen, StartError> {
        if let (Seen::Screen, Some(consent)) = (seen, &self.consent) {
            // Without its answer Claude asks the user itself, so a failure stops nothing.
            let _ = consent.pass_on(&start.folder);
        }
        let new = || Handle::new(Client::Claude, Uuid::new_v4());
        let (original, flag, conversation) = match start.conversation {
            Conversation::New => (None, "--session-id", new()),
            Conversation::Resume(handle) => (None, "--resume", handle),
            Conversation::Fork(original) => (Some(original), "--session-id", new()),
        };
        let (mut arguments, mode, hints) = match seen {
            Seen::Screen => (
                Vec::new(),
                match original {
                    Some(original) => Some(self.mode(original)),
                    None => self.permission_mode.clone(),
                },
                Self::hints(),
            ),
            Seen::Headless { mode } => (
                HEADLESS.iter().map(OsString::from).collect(),
                Some(mode.to_owned()),
                subagents::HINT.to_owned(),
            ),
        };
        if let Some(original) = original {
            arguments.extend([
                "--resume".into(),
                original.native_id().to_string().into(),
                "--fork-session".into(),
            ]);
        }
        arguments.extend([
            flag.into(),
            conversation.native_id().to_string().into(),
            // Rebuild the system prompt on every launch, so a resume gets this launch's
            // always-on skills.
            "--system-prompt-snapshot".into(),
            "off".into(),
        ]);
        arguments.extend(DISALLOWED.map(OsString::from));
        if let Some(mode) = mode {
            arguments.push(format!("{PERMISSION_MODE}{mode}").into());
        }
        let mut environment = Vec::new();
        if let Some(title) = &start.title {
            // The session list and cross-session messages show the tab's name. The `=` form
            // keeps a title that starts with `-` a value.
            arguments.push(format!("--name={}", title.as_str()).into());
        }
        if start.tab_named {
            // The tab keeps the title TJ gave it.
            environment.push(("CLAUDE_CODE_DISABLE_TERMINAL_TITLE".into(), "1".into()));
        }
        // The session's instructions are TJ's own, then the always-on skills; a subagent's are
        // the always-on skills alone. Each goes in a file of the launch's, as an argument.
        let write = |name: &str, text: &str| {
            let file = start.scratch.join(name);
            fs::write(&file, text).map_err(|source| StartError::Instructions {
                path: file.clone(),
                source,
            })?;
            Ok::<_, StartError>(file.into_os_string())
        };
        let (skills, listed, listing) = self.skills(start)?;
        let always_on = skills.to_string();
        let instructions = Self::instructions(&hints, start, &always_on);
        arguments.push("--append-system-prompt-file".into());
        arguments.push(write("instructions.md", &instructions)?);
        if !always_on.is_empty() {
            // Hidden from `claude --help` in 2.1.332, which the native cases check.
            arguments.push("--append-subagent-system-prompt-file".into());
            arguments.push(write("subagents.md", &always_on)?);
        }
        for plugin in &start.plugins {
            arguments.push("--plugin-dir".into());
            arguments.push(plugin.folder().into());
        }
        // Notices are for a session somebody has open.
        if let Seen::Screen = seen {
            let monitor = Monitor::new(&self.tj).write(&self.cache)?;
            arguments.push("--plugin-dir".into());
            arguments.push(monitor.into_os_string());
        }
        let mut settings = self.settings(start, listing)?;
        let messages = match seen {
            Seen::Screen => Messages::Typed,
            Seen::Headless { .. } => Messages::Given,
        };
        self.add_hook(start, &skills, listed, messages, &mut settings)?;
        arguments.push("--settings".into());
        arguments.push(settings.to_string().into());
        arguments.push("--mcp-config".into());
        arguments.push(self.tools(Host::Terminal).to_string().into());
        if let Some(setting) = &start.setting {
            arguments.push("--model".into());
            arguments.push(setting.family().to_string().into());
            arguments.push("--effort".into());
            arguments.push(setting.effort().as_str().into());
        }
        if let Some(prompt) = &start.prompt {
            // After `--`, since an option before it may take several values.
            arguments.push("--".into());
            arguments.push(prompt.into());
        }
        Ok(Screen {
            program: self.program.clone(),
            arguments,
            environment,
            conversation: Some(conversation),
        })
    }
}

/// How a launch of Claude is seen.
#[derive(Debug, Clone, Copy)]
enum Seen<'a> {
    /// In its own screen.
    Screen,
    /// Not at all: it does its first prompt and prints the result, in the permission mode `mode`.
    Headless { mode: &'a str },
}

/// What has Claude run without a screen and print its result as JSON.
const HEADLESS: [&str; 3] = ["-p", "--output-format", "json"];

/// Claude's setting for the share of a context window its skill list may take.
const LISTING_SHARE: &str = "skillListingBudgetFraction";

/// The share Claude gives its skill list when no settings file sets one.
const DEFAULT_SHARE: f64 = 0.01;

/// The fewest tokens a context window of Claude's models holds.
const SMALLEST_WINDOW: u32 = 200_000;

/// The characters per token Claude counts its skill list's budget in.
const CHARACTERS_PER_TOKEN: u32 = 4;

/// The share of the context window, in Claude's `skillListingBudgetFraction`, that `listing`
/// characters take in the smallest window, so that no model drops their descriptions for want of
/// room. A larger window has room to spare, which only a longer list would use.
fn listing_fraction(listing: usize) -> f64 {
    let listing = u32::try_from(listing).unwrap_or(u32::MAX);
    f64::from(listing) / f64::from(SMALLEST_WINDOW * CHARACTERS_PER_TOKEN)
}

/// The plugins that `settings` turns on or off and `managed` covers.
fn ours<'a>(settings: &'a Value, managed: &'a Managed) -> impl Iterator<Item = &'a String> {
    let named = settings.get("enabledPlugins").and_then(Value::as_object);
    named
        .into_iter()
        .flat_map(serde_json::Map::keys)
        .filter(|identity| managed.covers(identity))
}

/// A Claude settings file, which may enable plugins.
pub(crate) struct SettingsFile(pub(crate) PathBuf);

impl SettingsFile {
    /// The settings files of `folder`, and of each folder above it up to its repository's root.
    fn of_project(folder: &Path) -> impl Iterator<Item = Self> {
        let project = folder
            .ancestors()
            .position(|folder| folder.join(".git").exists())
            .map_or(1, |root| root + 1);
        folder.ancestors().take(project).flat_map(|folder| {
            PROJECT_SETTINGS
                .iter()
                .map(|name| Self(folder.join(".claude").join(name)))
        })
    }

    /// Its settings; `null` when there is no such file, or it isn't settings Claude would read.
    fn read(&self) -> Result<Value, StartError> {
        self.value().map_err(|source| StartError::Settings {
            path: self.0.clone(),
            source,
        })
    }

    /// Its settings, as [`Self::read`] gives them.
    pub(crate) fn value(&self) -> io::Result<Value> {
        let text = match fs::read_to_string(&self.0) {
            Ok(text) => text,
            Err(error) if error.is_absent() => return Ok(Value::Null),
            Err(error) => return Err(error),
        };
        // Claude refuses settings it can't read, and so starts without what they enable.
        Ok(serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or(Value::Null))
    }
}

#[cfg(test)]
mod tests {

    use newtype_uuid::TypedUuid;

    use super::*;
    use crate::domain::{
        client::{Effort, Family},
        lane::Setting,
        note::Briefing,
        plugin::{
            Name, Pin, Revision,
            replica::{Generation, Replica},
        },
        session::Title,
        standards::{
            Skill, Skills,
            coverage::{Coverage, Keys},
        },
    };

    const PIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    /// A user whose project folder enables `enabled` in its Claude settings.
    struct Rig {
        root: tempfile::TempDir,
    }

    impl Rig {
        fn new(enabled: &str) -> Self {
            let root = tempfile::tempdir().unwrap();
            let settings = root.path().join("project").join(".claude");
            fs::create_dir_all(&settings).unwrap();
            fs::write(
                settings.join("settings.json"),
                format!(r#"{{"enabledPlugins": {{{enabled}}}}}"#),
            )
            .unwrap();
            fs::create_dir_all(root.path().join("scratch")).unwrap();
            Self { root }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.root.path().join(name)
        }

        fn start(&self, conversation: Conversation) -> Start {
            Start {
                launch: TypedUuid::new_v4(),
                conversation,
                folder: self.path("project"),
                plugins: vec![Replica::new(
                    Generation::new(3).unwrap(),
                    Revision::new(Name::parse("example").unwrap(), Pin::parse(PIN).unwrap()),
                    Place::Own,
                    self.path("revisions/example/0000000003-aaaaaaa"),
                    None,
                )],
                managed: Managed::new(Some("acme".to_owned()), BTreeSet::from(["left".to_owned()])),
                vouched: true,
                always_on: Skills::new([]),
                listed: Vec::new(),
                judges_code: false,
                listing: 12_000,
                personal: Vec::new(),
                notes: Some(Briefing {
                    root: self.path("memory"),
                    notes: self.path("memory/notes"),
                    ..Briefing::default()
                }),
                setting: None,
                title: None,
                tab_named: false,
                prompt: None,
                scratch: self.path("scratch"),
            }
        }

        fn screen(&self, start: &Start) -> Screen {
            let mut driver = Driver::new(
                PathBuf::from("/usr/bin/claude"),
                Path::new("/usr/bin/tj"),
                &self.path("profile"),
                &self.path("cache"),
            );
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(ports::Driver::start(&mut driver, start))
                .unwrap()
        }
    }

    fn texts(screen: &Screen) -> Vec<String> {
        screen
            .arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
    }

    fn after<'a>(arguments: &'a [String], flag: &str) -> &'a str {
        let at = arguments
            .iter()
            .position(|argument| argument == flag)
            .unwrap();
        &arguments[at + 1]
    }

    #[test]
    fn a_permission_mode_from_the_config_is_passed_and_none_leaves_claude_s_own() {
        let rig = Rig::new("");
        let start = rig.start(Conversation::New);

        let plain = texts(&rig.screen(&start));
        assert!(
            !plain
                .iter()
                .any(|argument| argument.starts_with("--permission-mode")),
            "{plain:?}"
        );

        let mut driver = Driver::new(
            PathBuf::from("/usr/bin/claude"),
            Path::new("/usr/bin/tj"),
            &rig.path("profile"),
            &rig.path("cache"),
        )
        .with_permission_mode(Some("bypassPermissions".into()));
        let screen = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(ports::Driver::start(&mut driver, &start))
            .unwrap();
        let arguments = texts(&screen);
        assert_eq!(
            arguments
                .iter()
                .filter(|argument| argument.starts_with("--permission-mode"))
                .collect::<Vec<_>>(),
            ["--permission-mode=bypassPermissions"]
        );
    }

    #[test]
    fn a_new_conversation_gets_its_id_and_tj_s_plugins_instructions_and_tools() {
        let rig = Rig::new(
            r#""example@acme": true, "old@acme": true, "left@acme": true, "own@elsewhere": true"#,
        );

        let screen = rig.screen(&rig.start(Conversation::New));

        let arguments = texts(&screen);
        let id = after(&arguments, "--session-id");
        assert_eq!(
            screen
                .conversation
                .map(|handle| handle.native_id().to_string()),
            Some(id.to_owned())
        );
        assert_eq!(after(&arguments, "--system-prompt-snapshot"), "off");
        assert_eq!(
            after(&arguments, "--plugin-dir"),
            rig.path("revisions/example/0000000003-aaaaaaa")
                .to_string_lossy()
        );
        let settings: Value = serde_json::from_str(after(&arguments, "--settings")).unwrap();
        assert_eq!(
            settings,
            json!({
                "enabledPlugins": {"example@acme": false, "old@acme": false},
                // Claude's default 1%, and room for the 12,000 characters the start's skills
                // take in a 200,000-token window.
                "skillListingBudgetFraction": 0.025,
                "autoMemoryDirectory": rig.path("memory/notes"),
                "permissions": {
                    "deny": [format!("Edit({})", memory::pattern(&rig.path("memory").to_string_lossy()))],
                    "allow": ["mcp__tj__write_note"],
                },
            })
        );
        let tools: Value = serde_json::from_str(after(&arguments, "--mcp-config")).unwrap();
        assert_eq!(
            tools,
            json!({"mcpServers": {"tj": {"command": "/usr/bin/tj", "args": ["mcp"], "alwaysLoad": true}}})
        );
        let instructions =
            fs::read_to_string(after(&arguments, "--append-system-prompt-file")).unwrap();
        assert!(instructions.starts_with("tj handoff"), "{instructions}");
        assert!(instructions.contains("write_note"), "{instructions}");
        assert!(arguments.contains(&"--disallowedTools=SendFeedback".to_owned()));
        assert!(
            !arguments
                .iter()
                .any(|argument| argument == "--model" || argument.starts_with("--name"))
        );
    }

    #[test]
    fn a_session_with_a_skill_of_either_kind_gets_tj_s_hook_and_one_with_none_does_not() {
        let rig = Rig::new("");
        let mut start = rig.start(Conversation::New);
        let hooks = |start: &Start| {
            let arguments = texts(&rig.screen(start));
            let settings: Value = serde_json::from_str(after(&arguments, "--settings")).unwrap();
            settings.get("hooks").cloned()
        };
        assert_eq!(hooks(&start), None);
        let notes = TagName::parse("notes").unwrap();
        let house = Skill::new(notes.clone(), "house".to_owned(), "x".to_owned());
        start.always_on = Skills::new([house.unwrap()]);
        let with_always_on = hooks(&start).expect("a hook");
        start.always_on = Skills::new([]);
        let page = rig.path("pages/SKILL.md");
        fs::create_dir_all(page.parent().unwrap()).unwrap();
        fs::write(&page, "The text of pages.").unwrap();
        start.listed = vec![
            Listed::new(
                notes,
                "pages".to_owned(),
                page,
                Coverage::parse(Keys {
                    files: vec!["docs/**".to_owned()],
                    tools: vec!["tide-tables/read_*".to_owned()],
                    phrases: vec!["why did".to_owned()],
                    ..Keys::default()
                })
                .unwrap(),
            )
            .unwrap(),
        ];

        let hooks = hooks(&start).unwrap();

        assert_eq!(with_always_on["PostCompact"], hooks["PostCompact"]);
        let file = rig.path("scratch").join("skills.json");
        let run = |part: Option<&str>| {
            let mut arguments = vec![json!("hook"), json!("reason"), json!(file)];
            arguments.extend(part.map(|part| json!(part)));
            json!([{
                "type": "command",
                "command": "/usr/bin/tj",
                "args": arguments,
                "timeout": 60,
            }])
        };
        assert_eq!(
            hooks,
            json!({
                "PreToolUse": [{
                    // A skill covers a tool of some server, so every server's calls are looked at.
                    "matcher": "^(Edit|Write|NotebookEdit|Bash|Skill|ExitPlanMode|mcp__.*)$",
                    "hooks": run(None),
                }],
                "PostToolBatch": [{ "hooks": run(None) }],
                "PostCompact": [{ "hooks": run(None) }],
                "SessionStart": [
                    { "matcher": "fork", "hooks": run(None) },
                    { "matcher": "compact", "hooks": run(Some("0")) },
                ],
                "UserPromptSubmit": [{ "hooks": run(Some("0")) }],
            })
        );
        assert!(file.exists());
    }

    #[test]
    fn a_step_s_tools_run_the_hook_and_other_servers_only_where_a_skill_covers_one() {
        let listed = |keys| {
            Listed::new(
                TagName::parse("notes").unwrap(),
                "pages".to_owned(),
                "pages/SKILL.md".into(),
                Coverage::parse(keys).unwrap(),
            )
            .unwrap()
        };
        let files = listed(Keys {
            files: vec!["docs/**".to_owned()],
            ..Keys::default()
        });

        let matcher = hook::tools(&HOOKED, &Selected::new(vec![files]));

        let tools: Vec<&str> = matcher
            .trim_start_matches("^(")
            .trim_end_matches(")$")
            .split('|')
            .collect();
        for tool in [
            "Edit",
            "ExitPlanMode",
            "mcp__tj__create_item",
            "mcp__t3-code__pull_request_merge",
        ] {
            assert!(tools.contains(&tool), "{tool} in {matcher}");
        }
        assert!(!matcher.contains('*'), "{matcher}");
    }

    #[test]
    fn a_lane_s_model_and_effort_and_a_tab_s_title_reach_claude() {
        let rig = Rig::new("");
        let mut start = rig.start(Conversation::New);
        start.setting = Some(Setting::new(
            Family::Opus,
            Effort::new("high".to_owned()).unwrap(),
        ));
        start.title = Some(Title::parse("-fix the tabs").unwrap());
        // As on Windows, where a recovered session's tab keeps the title Claude gives it.
        let titles = |screen: &Screen| {
            let set = ("CLAUDE_CODE_DISABLE_TERMINAL_TITLE".into(), "1".into());
            !screen.environment.contains(&set)
        };
        assert!(titles(&rig.screen(&start)));
        start.tab_named = true;

        let screen = rig.screen(&start);

        let arguments = texts(&screen);
        assert_eq!(after(&arguments, "--model"), "opus");
        assert_eq!(after(&arguments, "--effort"), "high");
        assert!(arguments.contains(&"--name=-fix the tabs".to_owned()));
        assert!(!titles(&screen));
    }

    #[test]
    fn the_selected_skills_get_room_above_the_share_claude_would_give_its_list() {
        // The rig's start takes 12,000 characters, 0.015 of a 200,000-token window.
        for (theirs, listing, share) in [
            (None, 12_000, Some(0.025)),
            (Some(0.5), 12_000, Some(0.515)),
            (Some(0.02), 12_000, Some(0.035)),
            (Some(0.005), 12_000, Some(0.02)),
            (Some(0.02), usize::MAX, Some(1.0)),
            // Nothing to make room for: Claude's own share stands.
            (None, 0, None),
            (Some(0.005), 0, None),
        ] {
            let rig = Rig::new("");
            fs::create_dir_all(rig.path("profile")).unwrap();
            if let Some(theirs) = theirs {
                fs::write(
                    rig.path("profile/settings.json"),
                    json!({ "skillListingBudgetFraction": theirs }).to_string(),
                )
                .unwrap();
            }
            let mut start = rig.start(Conversation::New);
            start.listing = listing;

            let arguments = rig.screen(&start).arguments;

            let arguments: Vec<String> = arguments
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect();
            let settings: Value = serde_json::from_str(after(&arguments, "--settings")).unwrap();
            let given = settings
                .get("skillListingBudgetFraction")
                .map(Value::as_f64);
            match (given, share) {
                (Some(Some(given)), Some(share)) => {
                    assert!((given - share).abs() < 1e-9, "{theirs:?}: {given}");
                }
                (given, share) => assert_eq!(given, share.map(Some), "{theirs:?} {listing}"),
            }
        }
    }

    /// What `driver` does with the screen that opens a conversation again whose transcript last
    /// said it was in `mode`: the permission modes on its command line, and what the user reads.
    fn taken_over(driver: &Driver, rig: &Rig, mode: &str, closed: bool) -> (Vec<String>, bool) {
        let id = Uuid::new_v4();
        let saved = json!({"type": "permission-mode", "sessionId": id, "permissionMode": mode});
        let transcripts = rig.path("profile/projects/-project");
        fs::create_dir_all(&transcripts).unwrap();
        fs::write(
            transcripts.join(format!("{id}.jsonl")),
            format!("{saved}\n"),
        )
        .unwrap();
        let mut start = rig.start(Conversation::Resume(Handle::new(Client::Claude, id)));
        start.prompt = Some("go on".to_owned());
        let mut screen = driver.launch(&start, Seen::Screen).unwrap();

        let said = ports::Driver::take_over(driver, &mut screen, closed);

        assert_eq!(screen.arguments.last().unwrap(), "go on");
        let modes = screen
            .arguments
            .iter()
            .filter_map(|argument| argument.to_str()?.strip_prefix(PERMISSION_MODE))
            .map(str::to_owned)
            .collect();
        (modes, said.is_some())
    }

    #[test]
    fn a_restart_keeps_the_permission_mode_and_never_widens_one_it_can_t_tell() {
        let rig = Rig::new("");
        let driver = Driver::new(
            rig.path("claude"),
            &rig.path("tj"),
            &rig.path("profile"),
            &rig.path("cache"),
        );
        let bypassing = driver
            .clone()
            .with_permission_mode(Some("bypassPermissions".to_owned()));

        for driver in [&driver, &bypassing] {
            let kept = |mode: &str| (vec![mode.to_owned()], false);
            assert_eq!(
                taken_over(driver, &rig, "acceptEdits", true),
                kept("acceptEdits")
            );
            assert_eq!(taken_over(driver, &rig, "plan", true), kept("plan"));
            // It was killed, so a switch at rest may not be saved.
            let strictest = (vec!["plan".to_owned()], true);
            assert_eq!(
                taken_over(driver, &rig, "bypassPermissions", false),
                strictest
            );
        }
    }
}
