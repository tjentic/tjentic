//! A subagent from the outside: the hidden `tj subagent`, which a tab's `tj` starts to run one to
//! its end, and the `wait` and `stop` tools of the session that asked for it.

use std::{
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use chrono::Utc;
use clap::Args;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde::Deserialize;
use tj::{
    agents::codex::Program,
    domain::{
        client::Client,
        session::{Handle, Launch, Wrapper},
        subagent::{Finished, State, Subagent, ports::Subagents as _},
    },
    ipc::runtime::Runtime,
    processes::Table,
    session::{open::Session, startup::headless},
    sqlite::Store,
    update::program,
};
use uuid::Uuid;

use super::{Invocation, arguments::GitHubApi, claude_driver};

/// How often `wait` looks at how a subagent is.
const POLL: Duration = Duration::from_millis(500);

/// `tj subagent`'s arguments.
#[derive(Args)]
pub(crate) struct Arguments {
    /// The subagent, which the store holds.
    id: Uuid,
    /// The process of the app whose chat asked for it, which it ends with.
    #[arg(long, value_name = "PID")]
    app: Option<u32>,
    #[command(flatten)]
    api: GitHubApi,
}

impl Arguments {
    /// Run it to its end, and save what came of it.
    pub(crate) fn run(&self, invocation: &Invocation) -> Result<ExitCode> {
        let folders = &invocation.folders;
        let id = TypedUuid::from_untyped_uuid(self.id);
        let found = Runtime::of(folders.state()?).store()?.find(id)?;
        let subagent = found.with_context(|| format!("no subagent {id}"))?;
        let app = self.app.map(|pid| -> Result<_> {
            Wrapper::running(pid, &Table)?.context("the app whose chat asked for it has closed")
        });
        let app = app.transpose()?;
        let api = self.api.url();
        match subagent.asker().client() {
            Client::Claude => {
                headless::subagent(|_| claude_driver(invocation), id, app, folders, api)?;
            }
            Client::Codex => {
                let make = |worker| -> Result<_> {
                    Ok(tj::agents::codex::driver::Driver::new(
                        Program::find()?,
                        folders.codex()?.to_path_buf(),
                        program::installed()?,
                        worker,
                    ))
                };
                headless::subagent(make, id, app, folders, api)?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// `wait`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Wait {
    agent: Uuid,
    seconds: Option<u64>,
}

/// `stop`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stop {
    agent: Uuid,
}

impl Wait {
    /// How long a call waits when it doesn't say.
    pub(super) const SECONDS: u64 = 600;
    /// The longest it may, a minute less than Codex lets a tool take.
    pub(super) const LONGEST: u64 = 3540;

    /// Wait until the subagent ends, for the session its client names `named`: what it said. Once
    /// its client stopped listening, which `gone` says, that stays unread.
    pub(super) fn call(
        &self,
        invocation: &Invocation,
        named: Handle,
        gone: impl Fn() -> bool,
    ) -> Result<String> {
        let seconds = self.seconds.unwrap_or(Self::SECONDS);
        if seconds > Self::LONGEST {
            bail!("a call waits at most {} seconds", Self::LONGEST);
        }
        let (mut store, session, found) = asked(invocation, named, self.agent)?;
        let id = found.id();
        store.report_to(id, session.conversation())?;
        let until = Instant::now() + Duration::from_secs(seconds);
        loop {
            let subagent = store.find(id)?.unwrap_or_else(|| found.clone());
            if subagent.state().ended() {
                if !gone() {
                    store.read(id)?;
                }
                return subagent.said();
            }
            // Whoever runs it records how it ends, unless that was killed itself or crashed.
            if !subagent.tab().is_running(&Table).unwrap_or(true) {
                let left = headless::last_words(invocation.folders.state()?, id);
                let state = left.map_or(State::Stopped, State::Failed);
                store.end(id, &state, Utc::now())?;
                continue;
            }
            if gone() || Instant::now() >= until {
                return Ok(format!("Subagent {id} still works. Call `wait` again."));
            }
            thread::sleep(POLL);
        }
    }
}

impl Stop {
    /// Stop the subagent, for the session its client names `named`.
    pub(super) fn call(&self, invocation: &Invocation, named: Handle) -> Result<String> {
        let (mut store, _, subagent) = asked(invocation, named, self.agent)?;
        let id = subagent.id();
        store.end(id, &State::Stopped, Utc::now())?;
        let state = store.find(id)?.map(|now| now.state().clone());
        Ok(match state {
            Some(State::Stopped) => format!("Stopped subagent {id}."),
            _ => format!("Subagent {id} had ended by itself: call `wait` to read what it said."),
        })
    }
}

/// The subagent `agent` and the session its client names `named`, which it answers to.
fn asked(
    invocation: &Invocation,
    named: Handle,
    agent: Uuid,
) -> Result<(Store, Session, Subagent)> {
    let folders = &invocation.folders;
    let mut store = Runtime::of(folders.state()?).store()?;
    let session = Session::calling(named, folders, &mut store)?;
    let id = TypedUuid::from_untyped_uuid(agent);
    let tab = session.launch().map(Launch::wrapper);
    let found = store.find(id)?;
    let Some(subagent) = found.filter(|found| found.answers_to(session.conversation(), tab)) else {
        bail!("this session has no subagent {id}");
    };
    Ok((store, session, subagent))
}

/// What a subagent that ended tells its session.
#[easy_ext::ext(SubagentExt)]
impl Subagent {
    /// What it said, or why it said nothing.
    fn said(&self) -> Result<String> {
        match self.state() {
            State::Finished(Finished { message, refused }) if refused.is_empty() => {
                Ok(message.clone())
            }
            State::Finished(Finished { message, refused }) => Ok(format!(
                "{message}\n\nThese calls of the subagent needed the user's yes, so they were \
                 refused:\n- {}",
                refused.join("\n- ")
            )),
            State::Failed(why) => bail!("the subagent failed: {why}"),
            State::Stopped => bail!("the subagent was stopped before it finished"),
            State::Waiting | State::Running => bail!("the subagent still works"),
        }
    }
}
