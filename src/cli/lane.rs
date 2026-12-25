//! `tj lane` and the `lane` tool: an agent judges a piece of work before it starts, and TJ acts
//! on its answer; and what every other way of starting work shares with them.

use anyhow::{Context as _, Result, bail};
use chrono::Utc;
use clap::Args;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde::Deserialize;
use serde_json::json;
use tj::{
    agents::prepare,
    config,
    domain::{
        client::Client,
        item::handoff::{Decision, TabTitle},
        lane::{
            self,
            judgement::{Answer, Call, Context, Judgement, Outcome, Place, Reason, Work},
            service::{self, Asked, Given},
        },
        session::{Handle, Launch},
    },
    folders::Folders,
    history::claude::Profile as ClaudeProfile,
    ipc::runtime::Runtime,
    processes::{Ancestor, Table},
    project::lanes::Guide,
    sqlite::Store,
    worktree::Worktree,
};
use uuid::Uuid;

use super::{
    Invocation,
    handoff::{Assignment, Opener},
};

/// The session that calls TJ, as it is now.
pub(super) struct Session {
    /// The conversation its client has open.
    pub(super) conversation: Handle,
    /// The launch it runs under, unless it was opened without TJ.
    launch: Option<Launch>,
}

impl Session {
    /// The session that calls. Its client named the conversation `named` when it started this
    /// process, which `/clear` leaves behind in a tool server it started before.
    pub(super) fn calling(named: Handle, folders: &Folders, store: &mut Store) -> Result<Self> {
        let ancestors: Vec<u32> = Ancestor::all().iter().map(|process| process.pid).collect();
        let conversation = match named.client() {
            Client::Claude => ClaudeProfile::new(folders.claude()?.to_path_buf())
                .conversation_of(&ancestors, &Table)
                .map_or(named, |id| Handle::new(Client::Claude, id)),
            Client::Codex => named,
        };
        let launches = store.open_launches()?;
        let launch = ancestors.iter().find_map(|pid| {
            launches.iter().find(|launch| {
                launch.wrapper().pid() == *pid
                    && launch.wrapper().is_running(&Table).unwrap_or(false)
            })
        });
        Ok(Self {
            conversation,
            launch: launch.cloned(),
        })
    }

    /// Have its agent judge `work`, which `call` would start, and start nothing: what the agent
    /// reads, ending with what `next` says to call with the judgement.
    pub(super) fn judge(
        &self,
        folders: &Folders,
        store: &mut Store,
        work: Work,
        call: Call,
        next: impl FnOnce(TypedUuid<Judgement>) -> String,
    ) -> Result<String> {
        let state = folders.state()?;
        let launch = self.launch.as_ref();
        let guide = Guide::new(launch.map(|launch| prepare::folder(state, launch.id())));
        let Asked { judgement, skill } =
            service::ask(store, &guide, self.conversation, work, call, Utc::now())?;
        Ok(json!({
            "judgement": judgement.to_string(),
            "skill": skill,
            "next": next(judgement),
        })
        .to_string())
    }

    /// Take its agent's `answer` to `judgement`, given with `call`: the judged work, and what to
    /// do with it.
    pub(super) fn answer(
        &self,
        folders: &Folders,
        store: &mut Store,
        judgement: TypedUuid<Judgement>,
        call: Call,
        answer: Answer,
    ) -> Result<(Judgement, Outcome)> {
        let ladder = config::File::new(folders.config()?).ladder()?;
        let given = Given {
            by: self.conversation,
            running: None,
            call,
            answer,
        };
        Ok(service::answer(
            store,
            &ladder,
            judgement,
            &given,
            Utc::now(),
        )?)
    }
}

/// The lane `name` names.
pub(super) fn parse(name: &str) -> Result<lane::Lane> {
    <lane::Lane as strum::VariantArray>::VARIANTS
        .iter()
        .copied()
        .find(|lane| lane.to_string() == name)
        .with_context(|| format!("unknown lane {name:?}: expected one of L1 to L6"))
}

/// `tj lane`'s arguments, which the `lane` tool takes too.
#[derive(Args, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Arguments {
    /// The work to judge, in a few words: starts nothing, and prints what to judge it by.
    #[arg(value_name = "WORK", required_unless_present = "judgement")]
    work: Option<String>,
    /// The judgement this answers, which the first call printed.
    #[arg(long, value_name = "ID", conflicts_with = "work")]
    judgement: Option<Uuid>,
    /// Who does the work: `tab`, a new tab.
    #[arg(long, requires = "judgement")]
    place: Option<String>,
    /// The capability the work needs, from L1, the most capable, to L6.
    #[arg(long, requires = "judgement")]
    lane: Option<String>,
    /// Why the work has that place and lane.
    #[arg(long, requires = "judgement")]
    reason: Option<String>,
    /// What the work is, to name its tab.
    #[arg(long, value_name = "TITLE", requires = "judgement")]
    tab_title: Option<String>,
}

impl Arguments {
    /// `tj lane`, for the session that runs it.
    pub(crate) fn run(self, invocation: &Invocation) -> Result<()> {
        let Some(named) = invocation.caller.conversation() else {
            bail!("tj lane runs inside a session, whose agent judges the work it would start");
        };
        println!("{}", self.call(invocation, named)?);
        Ok(())
    }

    /// Ask for a judgement, or act on its answer, for the session its client names `named`:
    /// what its agent reads.
    pub(super) fn call(self, invocation: &Invocation, named: Handle) -> Result<String> {
        let folders = &invocation.folders;
        let mut store = Runtime::of(folders.state()?).store()?;
        let session = Session::calling(named, folders, &mut store)?;
        let Some(judgement) = self.judgement else {
            let work = self.work.unwrap_or_default();
            if work.trim().is_empty() {
                bail!("say what the work is, in a few words");
            }
            return session.judge(folders, &mut store, Work::Task(work), Call::lane(), |_| {
                "Nothing has started. Judge the work by `skill`, then call `lane` again with this \
                 judgement, place, lane and reason, and for `tab` a tab_title."
                    .to_owned()
            });
        };
        let answer = Self::answered(
            self.place.as_deref(),
            self.lane.as_deref(),
            self.reason.as_deref(),
            self.tab_title.as_deref(),
        )?;
        let (lane, reason) = (answer.lane, answer.reason.clone());
        let judgement = TypedUuid::from_untyped_uuid(judgement);
        let opener = Opener::find(invocation, &mut store, Some(session.conversation))?;
        let (judged, outcome) =
            session.answer(folders, &mut store, judgement, Call::lane(), answer)?;
        match outcome {
            Outcome::Tab { setting, title, .. } => {
                let Work::Task(task) = judged.work();
                let assignment = Assignment {
                    item: task.clone(),
                    next: None,
                    to: None,
                    title: Some(title),
                    client: session.conversation.client(),
                    sender: Some(session.conversation),
                    tree: Worktree::discover(invocation.directory()?)?,
                };
                let decision = Decision {
                    lane,
                    setting,
                    reason: reason.as_str().to_owned(),
                };
                let opened =
                    opener.offer_judged(folders, &mut store, assignment, judgement, &decision)?;
                Ok(opened.to_string())
            }
            Outcome::Stay(_) | Outcome::Move(_) | Outcome::Subagent { .. } => {
                bail!("`tab` is the only place yet")
            }
        }
    }

    /// The answer these fields give.
    fn answered(
        place: Option<&str>,
        lane: Option<&str>,
        reason: Option<&str>,
        tab_title: Option<&str>,
    ) -> Result<Answer> {
        let (Some(place), Some(lane), Some(reason)) = (place, lane, reason) else {
            bail!("an answer needs place, lane and reason");
        };
        let place = match place {
            "tab" => Place::Tab {
                title: TabTitle::new(tab_title.context("`tab` needs a tab_title")?)?,
                context: Context::Task,
            },
            other => bail!("unknown place {other:?}: expected tab"),
        };
        Ok(Answer {
            place,
            lane: parse(lane)?,
            reason: Reason::new(reason)?,
        })
    }
}
