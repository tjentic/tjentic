mod arguments;
mod handoff;
mod items;
mod lanes;
mod mcp;
mod recover;
mod report;
mod review;
mod runtime;
mod selection;
mod sessions;
mod trust;

use anyhow::{Context, Result, bail};
use clap::{ArgMatches, Args, FromArgMatches, Parser, Subcommand};
use comfy_table::{Table, presets};
use easy_ext::ext;
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use tj::{
    agents::{Agents, notices::Notices, part::Part},
    domain::{agent::NativeId, owner::Owner, session::Caller},
    folders::Folders,
    ipc::runtime::Runtime,
    sqlite::{Store, lock},
};

// `tj`'s arguments: no doc comment, which clap would show as `tj --help`'s description.
#[derive(Parser)]
#[command(name = "tj", version = concat!(env!("CARGO_PKG_VERSION"), " ", env!("TJ_COMMIT")))]
pub(crate) struct Cli {
    #[command(subcommand)]
    command: Action,
}

/// What every command runs with, which `main` resolves once.
pub(crate) struct Invocation {
    /// The agents TJ drives, the only list a command finds one in.
    pub(crate) agents: Agents,
    /// Who runs the command.
    pub(crate) caller: Caller,
    /// TJ's folders and the agents' profiles.
    pub(crate) folders: Folders,
    /// The folder the command runs from, which a command that doesn't use it may run without.
    pub(crate) directory: std::io::Result<PathBuf>,
}

impl Invocation {
    /// The folder the command runs from, for the commands that use it.
    pub(crate) fn directory(&self) -> Result<&Path> {
        self.directory
            .as_deref()
            .map_err(|error| anyhow::anyhow!("cannot read the current folder: {error}"))
    }

    /// The agent a command acts for: the caller's, or the one `named` from a plain shell.
    pub(crate) fn agent(&self, named: Option<&str>) -> Result<&'static dyn Part> {
        let named = named.map(|name| self.agents.find(name)).transpose()?;
        let calling = self.caller.agent().map(|agent| self.agents.of(agent));
        match (calling.transpose()?, named) {
            (Some(calling), Some(named)) if calling.agent() != named.agent() => bail!(
                "tj runs in a {} session, so --host {} names another agent",
                calling.product(),
                named.agent()
            ),
            (Some(part), _) | (None, Some(part)) => Ok(part),
            (None, None) => bail!("no agent's session runs tj, so pass --host"),
        }
    }
}

/// The session a wait or a watch is for: the caller's own, unless a plain shell names one.
#[derive(Args)]
struct Address {
    /// The session's agent [default: the agent whose session runs tj]
    #[arg(long)]
    host: Option<String>,
    /// The session's conversation ID [default: the conversation that runs tj]
    #[arg(long)]
    thread: Option<NativeId>,
}

impl Address {
    /// The session these arguments and the caller name, in its agent's profile.
    fn owner(self, invocation: &Invocation) -> Result<Owner> {
        let part = invocation.agent(self.host.as_deref())?;
        let agent = part.agent();
        let calling = invocation
            .caller
            .conversation()
            .filter(|conversation| conversation.agent() == agent)
            .map(|conversation| conversation.native_id().clone());
        let named = self
            .thread
            .map(|thread| part.known().id(thread.as_str()))
            .transpose()?;
        let thread = match (calling, named) {
            (Some(calling), Some(named)) if calling != named => bail!(
                "tj runs in {agent} conversation {calling}, so --thread {named} names another"
            ),
            (Some(thread), _) | (None, Some(thread)) => thread,
            (None, None) => {
                bail!("no {agent} conversation runs tj, so pass --thread with the session's ID")
            }
        };
        Ok(part.owner(thread, &invocation.folders)?)
    }
}

/// The tables that commands print.
#[ext(TableExt)]
impl Table {
    /// The rows as aligned columns two spaces apart, without borders or trailing spaces.
    fn aligned(&self) -> String {
        let mut table = self.clone();
        table.load_style(presets::NOTHING);
        for column in table.column_iter_mut() {
            column.set_padding((0, 2));
        }
        table.trim_fmt()
    }
}

#[derive(Subcommand)]
enum Action {
    /// Say whether you trust a repository or folder, for every agent TJ starts.
    ///
    /// TJ starts no agent in a repository you haven't trusted, because what it holds can run
    /// commands as you. `tj claude` and `tj codex` ask as they start; an app can't, so run this
    /// first. It asks each time, and a no takes back an earlier yes. Conversations already open
    /// go on until they next start.
    Trust(trust::Trusting),
    /// List saved Claude and Codex conversations, or search their text.
    Recover(recover::Recover),
    /// Give a task, or an item no session owns, to a new session in a terminal tab of its own.
    ///
    /// The recipient runs on the sender's agent, in the item's worktree, on the model and
    /// effort TJ sets from --lane, with the assignment as its first prompt. It takes the item
    /// once its agent records the session. An item a session owns stays in that session's tab.
    ///
    /// It works in any terminal, on Linux, macOS and Windows: the tab opens beside yours where the
    /// terminal lets TJ open one, and otherwise in a window of your default terminal. To open it
    /// another way, set `command` in the [terminal] table of your config.toml.
    Handoff(handoff::Handoff),
    /// Query recorded sessions, their tracker links and worktree claims.
    #[command(subcommand)]
    Sessions(sessions::Command),
    /// Create tracker items once, in the tracker the project selects.
    #[command(name = "item")]
    Items(items::Items),
    /// Print each lane's model and effort for each agent, after the [lanes] table of your
    /// config.toml.
    ///
    /// Only the [lanes] table of tjentic/config.toml in your settings folder is read here. Its
    /// [claude] table, which sets the permission mode TJ opens Claude Code in, is read by
    /// `tj claude`, `tj recover` and a handoff's recipient, and its [terminal] table, which sets
    /// how a tab opens, by `tj handoff`.
    Lanes,
    /// Print the plugins this project's sessions load, and the commit the marketplace pins each
    /// to.
    ///
    /// The project is the Git worktree of the current folder. Its selection is read from
    /// .claude/settings.json and .codex/config.toml, which must enable the same plugins: those of
    /// the default branch, and those this branch adds. Plugins of marketplaces that tommystandards
    /// replaced, and of other marketplaces, are left out and named. The plugins listed in
    /// tjentic/config.toml in the repository's Git folder are added. The pins are the
    /// tommystandards marketplace's on GitHub now, or as TJ last read them when GitHub can't be asked.
    Selection(arguments::GitHubApi),
    /// Print every error TJ recorded, by number, with its session, the tj and agent versions,
    /// the command and its output.
    Report,
    /// Review a pull request's head and set its review status.
    ///
    /// The first review reads the whole pull request, from its merge base to its head, in a new
    /// detached checkout. A later one reads only what changed since the last review, and the
    /// whole pull request again after a rebase, a retarget or a conflicted merge. It posts the
    /// findings as a comment, which tracks them by ID until they're fixed, waived or filed, and
    /// sets the head's `review` status. Run it from a clone of the pull request's repository.
    /// Exits 0 when nothing blocks, 1 when a finding does, and 2 when the review didn't finish.
    Review(review::Review),
    /// Serve TJ's tools to the agent that starts it, over MCP on standard input and output.
    #[command(hide = true)]
    Mcp(mcp::Mcp),
    #[command(flatten)]
    Workflow(Workflow),
    #[command(flatten)]
    Launch(Launching),
}

/// Opening an agent's screen: `tj <agent>`, one command for each agent TJ drives.
struct Launching {
    agent: String,
    arguments: arguments::Launch,
}

impl Launching {
    /// `tj <agent>`, for the agent of `part`.
    fn command(part: &'static dyn Part) -> clap::Command {
        let product = part.product();
        let about = format!(
            "Open {product} in the current folder, with the project's plugins at their pins and \
             TJ's tools"
        );
        let more = format!(
            "The plugins are the ones the project and the clone's personal layer select, the \
             tommystandards marketplace's at the commits it pins; TJ adds no standards plugin of \
             its own. TJ asks once whether you trust the repository, for every agent, and starts \
             nothing until you do. A plugin that can't be had at its pin stops the start, naming \
             it. Exits with {product}'s own exit code. Resume a session with `tj recover`."
        );
        arguments::Launch::augment_args(clap::Command::new(part.agent().as_str()))
            .long_about(format!("{about}.\n\n{more}"))
            .about(about)
    }
}

impl FromArgMatches for Launching {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let (agent, matches) = matches
            .subcommand()
            .ok_or_else(|| clap::Error::new(clap::error::ErrorKind::MissingSubcommand))?;
        Ok(Self {
            agent: agent.to_owned(),
            arguments: arguments::Launch::from_arg_matches(matches)?,
        })
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl Subcommand for Launching {
    fn augment_subcommands(command: clap::Command) -> clap::Command {
        command.subcommands(Agents::built_in().iter().map(Self::command))
    }

    fn augment_subcommands_for_update(command: clap::Command) -> clap::Command {
        Self::augment_subcommands(command)
    }

    fn has_subcommand(name: &str) -> bool {
        Agents::built_in().find(name).is_ok()
    }
}

#[derive(Subcommand)]
enum Workflow {
    Init,
    /// Connect to the runtime for the state folder, starting it when none answers.
    Ensure,
    /// Run as the background runtime: the one process every session connects to.
    #[command(hide = true)]
    Runtime {
        /// Seconds to stay with no session and no wait before exiting.
        #[arg(long, default_value_t = 30)]
        grace: u64,
    },
    Reconcile,
    /// Wait for the pull request that closes an item, from the current folder's worktree.
    Register {
        #[command(flatten)]
        owner: Address,
        #[arg(long)]
        item: String,
        #[arg(long)]
        issue: String,
    },
    /// Print a session's review notices, and the items filed for it, as lines of JSON as they
    /// arrive: the calling session's, or the one a shell names.
    Watch {
        #[command(flatten)]
        owner: Address,
        /// Return after the first notice or message.
        #[arg(long)]
        once: bool,
    },
}

impl Workflow {
    fn run(self, notices: Notices, invocation: &Invocation) -> Result<()> {
        // The runtime is reached first, so an older build's runtime has retired before the store
        // is opened. Only `ensure` and `watch` fail without it: `register` saves its wait
        // either way and says so.
        let state = invocation.folders.state()?;
        let runtime = Runtime::of(state);
        let reached = match self {
            Workflow::Ensure | Workflow::Watch { .. } => runtime.ensure(),
            Workflow::Register { .. } => {
                runtime.reach_running();
                Ok(())
            }
            Workflow::Init | Workflow::Reconcile | Workflow::Runtime { .. } => Ok(()),
        };
        let mut db = match self {
            Workflow::Watch { .. } => {
                lock::outlast(None, || Store::open(state).map_err(anyhow::Error::from))?
            }
            _ => Store::open(state)?,
        };
        match self {
            Workflow::Init => Ok(()),
            Workflow::Ensure => Ok(reached?),
            Workflow::Runtime { grace } => {
                drop(db);
                runtime::serve_until_idle(notices, Duration::from_secs(grace))
            }
            Workflow::Reconcile => Ok(notices.reconcile(&mut db)?),
            Workflow::Register { owner, item, issue } => {
                let owner = owner.owner(invocation)?;
                let report = notices.register(
                    &mut db,
                    &owner,
                    &item,
                    &issue,
                    invocation.directory()?,
                    invocation.caller.agent().is_none(),
                )?;
                println!("{report}");
                Ok(())
            }
            Workflow::Watch { owner, once } => {
                let owner = owner.owner(invocation)?;
                // Only the runtime polls the waits whose notices this prints.
                // The runtime can't start while the store is locked, which it no longer is.
                reached
                    .or_else(|_| runtime.ensure())
                    .context("tj watch needs the background runtime, which it couldn't reach")?;
                Ok(notices.watch(&mut db, &owner, once)?)
            }
        }
    }
}

/// The Azure DevOps credential: a personal access token from the environment, or the Azure
/// CLI's sign-in.
fn credential() -> tj::azure::Credential {
    match std::env::var("AZURE_DEVOPS_EXT_PAT") {
        Ok(pat) if !pat.is_empty() => tj::azure::Credential::Pat(pat),
        _ => tj::azure::Credential::AzureCli,
    }
}

impl Cli {
    /// The exit code when what `main` resolves before the command fails: `tj review` keeps 1 for
    /// a finding that blocks the merge, so a review that never ran exits as an unfinished one.
    pub(crate) fn failure(&self) -> ExitCode {
        match self.command {
            Action::Review(_) => review::Review::unfinished(),
            _ => ExitCode::FAILURE,
        }
    }

    /// Run the command, with what `main` resolved.
    pub(crate) fn run(self, invocation: &Invocation) -> Result<ExitCode> {
        let state = || invocation.folders.state();
        let notices = || -> Result<Notices> { Ok(Notices::at(state()?, &invocation.agents)) };
        let done = |()| ExitCode::SUCCESS;
        match self.command {
            Action::Review(review) => Ok(review.run(invocation, &credential())),
            Action::Launch(Launching { agent, arguments }) => {
                let part = invocation.agents.find(&agent)?;
                let opening = arguments.opening(invocation)?;
                Ok(part.open(opening, arguments.api.from(invocation))?)
            }
            Action::Handoff(handoff) => handoff.run(invocation),
            Action::Lanes => lanes::run(invocation.folders.config()?, &invocation.agents).map(done),
            Action::Selection(api) => selection::run(invocation, &api).map(done),
            Action::Report => report::run(state()?).map(done),
            Action::Trust(trusting) => trusting.run(invocation).map(done),
            Action::Recover(recover) => recover::run(&recover, invocation),
            Action::Sessions(command) => {
                sessions::run(command, invocation, chrono::Utc::now()).map(done)
            }
            Action::Items(command) => command
                .run(invocation, credential(), chrono::Utc::now)
                .map(done),
            Action::Mcp(mcp) => mcp.run(notices()?, invocation).map(done),
            Action::Workflow(command) => command.run(notices()?, invocation).map(done),
        }
    }
}
