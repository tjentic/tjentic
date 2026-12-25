//! `tj lane` and the `lane` tool: an agent judges a piece of work before it starts, and TJ acts
//! on its answer; and what every other way of starting work shares with them.

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use chrono::Utc;
use clap::Args;
use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde::Deserialize;
use serde_json::json;
use tj::{
    agents::{
        open::{FindError, Last, Session},
        prepare,
        usage::Accounts,
    },
    config,
    domain::{
        item::handoff::{Decision, TabTitle},
        lane::{
            self, Lane,
            judgement::{Answer, Call, Context, Judgement, Outcome, Place, Reason, State, Work},
            ports::Judgements,
            service::{self, Asked, Given},
        },
        session::{
            Handle,
            restart::{self, Restart, ports::Restarts as _},
        },
        subagent::{Subagent, ports::Subagents},
        usage,
    },
    folders::Folders,
    ipc::runtime::Runtime,
    project::lanes::Guide,
    sqlite::Store,
    worktree::Worktree,
};
use uuid::Uuid;

use super::{
    Invocation,
    handoff::{Assignment, Opener, Terms},
};

/// What every way of starting work does with the session that starts it.
#[easy_ext::ext(SessionExt)]
pub(super) impl Session {
    /// Have its agent judge `work`, which `call` would start, and start nothing: what the agent
    /// reads, ending with what `next` says to call with the judgement.
    fn judge(
        &self,
        folders: &Folders,
        store: &mut Store,
        work: Work,
        call: Call,
        next: impl FnOnce(TypedUuid<Judgement>) -> String,
    ) -> Result<String> {
        self.refuse_subagent()?;
        self.refuse_while_due(store)?;
        let state = folders.state()?;
        let launch = self.launch_id();
        let guide = Guide::new(launch.map(|launch| prepare::folder(state, launch)));
        let Asked { judgement, skill } =
            service::ask(store, &guide, self.conversation(), work, call, Utc::now())?;
        let mut asked = json!({
            "judgement": judgement.to_string(),
            "skill": skill,
            "next": next(judgement),
        });
        if let Some(launch) = launch
            && let Some(why) = store.take_failure(launch)?
        {
            asked["restart"] = format!("This session didn't restart, as it was to: {why}").into();
        }
        Ok(asked.to_string())
    }

    /// Refuse a subagent: only the session that a person sees starts work.
    fn refuse_subagent(&self) -> Result<()> {
        if self.is_subagent() {
            bail!(
                "a subagent starts no other work: do your task yourself, and say in your last \
                 message what else should be started"
            );
        }
        Ok(())
    }

    /// Refuse new work while a restart waits for the turn to end: it belongs after it.
    fn refuse_while_due(&self, store: &mut Store) -> Result<()> {
        let Some(launch) = self.launch_id() else {
            return Ok(());
        };
        if store.due(launch)?.is_some() {
            bail!(
                "this session restarts once your turn ends, so nothing new starts before it: end \
                 your turn, and go on after the restart"
            );
        }
        Ok(())
    }

    /// Take its agent's `answer` to `judgement`, given with `call`.
    fn answer(
        &self,
        invocation: &Invocation,
        store: &mut Store,
        judgement: TypedUuid<Judgement>,
        call: Call,
        answer: Answer,
    ) -> Result<Taken> {
        self.refuse_subagent()?;
        let folders = &invocation.folders;
        // The same answer given again starts nothing new.
        let found = Judgements::find(store, judgement)?;
        let new = found.is_some_and(|found| matches!(found.state(), State::Asked { .. }));
        if new {
            self.refuse_while_due(store)?;
        }
        let client = self.conversation().client();
        let ladder = config::File::new(folders.config()?).ladder()?;
        let mut setting = ladder.setting(answer.lane, client).clone();
        let (running, moves) = match answer.place {
            Place::Here => {
                let running = self.running(folders)?;
                let moves = running.as_ref() != Some(&setting);
                (running, moves)
            }
            Place::Subagent { .. } => (None, true),
            // An offer chooses its own, on either client.
            Place::Tab { .. } => (None, false),
        };
        let mut notice = None;
        if new && moves {
            let asked = usage::Asked {
                client,
                lane: answer.lane,
                own_model: false,
                own_client: true,
            };
            let place = asked.place_now(folders, invocation.directory()?)?;
            notice = place.notice();
            setting = place.setting;
        }
        if moves && running.as_ref() != Some(&setting) {
            // Refused before the answer is saved, so it can still be another.
            self.tab(store)?;
        }
        let given = Given {
            by: self.conversation(),
            running: running.as_ref(),
            setting: &setting,
            call,
            answer,
        };
        let (judged, outcome) = service::answer(store, judgement, &given, Utc::now())?;
        Ok(Taken {
            judged,
            outcome,
            notice,
        })
    }

    /// Take its agent's `answer` to `judgement`, given with `call`, and do what it says, once: what
    /// the agent reads. A tab gets `given`, or else the work that was judged.
    fn act(
        &self,
        invocation: &Invocation,
        store: &mut Store,
        judgement: TypedUuid<Judgement>,
        call: Call,
        answer: Answer,
        given: Option<Assignment>,
    ) -> Result<String> {
        let folders = &invocation.folders;
        let conversation = self.conversation();
        let (lane, reason) = (answer.lane, answer.reason.clone());
        let decided = |setting| Decision {
            lane,
            setting,
            reason: reason.as_str().to_owned(),
        };
        // What can't open a tab here is found before the answer is taken.
        let opener = matches!(answer.place, Place::Tab { .. })
            .then(|| Opener::find(invocation, store, Some(conversation)))
            .transpose()?;
        let Taken {
            judged,
            outcome,
            notice,
        } = self.answer(invocation, store, judgement, call, answer)?;
        let copied = |context| match context {
            Context::Conversation => {
                let permissions = Last::of(conversation, folders)?.permissions;
                Ok::<_, FindError>(format!(
                    " It may do without asking what this one may: {permissions}."
                ))
            }
            Context::Task => Ok(String::new()),
        };
        let said = match outcome {
            Outcome::Tab { title, context, .. } => {
                let Work::Task(task) = judged.work();
                let assignment = match given {
                    Some(given) => given,
                    None => Assignment {
                        item: task.clone(),
                        next: None,
                        to: None,
                        copy_of: (context == Context::Conversation).then_some(conversation),
                        folder: None,
                        title: Some(title),
                        client: conversation.client(),
                        sender: Some(conversation),
                        tree: Worktree::discover(invocation.directory()?)?,
                    },
                };
                let opener = opener.expect("only an answer of a tab has a tab's outcome");
                let terms = Terms {
                    lane,
                    reason,
                    own_model: false,
                };
                let opened = opener.offer_judged(folders, store, assignment, judgement, &terms)?;
                format!("{opened}{}", copied(context)?)
            }
            Outcome::Stay(setting) => format!(
                "Go on: this conversation is already on {}",
                decided(setting)
            ),
            Outcome::Move(setting) => self.move_onto(store, judgement, &decided(setting))?,
            Outcome::Subagent { setting, context } => {
                let tab = self.tab(store)?.wrapper();
                let folder = invocation.directory()?.to_path_buf();
                let subagent = Subagent::new(&judged, tab, folder);
                let subagent = Subagents::add(store, &subagent, Utc::now())?;
                let copy = match context {
                    Context::Conversation => ", as a copy of this conversation",
                    Context::Task => "",
                };
                format!(
                    "Started {} on {setting}{copy}: subagent {}. Go on with your own work, or \
                     call `wait` with it for what it says. `stop` ends it.",
                    lane.subagent(),
                    subagent.id()
                )
            }
        };
        Ok(match notice {
            Some(notice) => format!("{said}\nTJ chose {notice}."),
            None => said,
        })
    }

    /// Have it go on with the work of `judgement` on `decision`'s model, once its turn ends:
    /// what its agent is told.
    fn move_onto(
        &self,
        store: &mut Store,
        judgement: TypedUuid<Judgement>,
        decision: &Decision,
    ) -> Result<String> {
        let launch = self.tab(store)?.id();
        let setting = decision.setting.clone();
        let restart = Restart::judged(judgement, launch, self.conversation(), setting);
        let restart = store.ask(&restart, Utc::now())?;
        Ok(match store.state(restart.id())? {
            Some(restart::State::Failed(why)) => {
                format!("This conversation didn't restart on {decision}: {why}")
            }
            Some(restart::State::Done | restart::State::Replaced) => {
                format!("This conversation restarted on {decision}")
            }
            Some(restart::State::Due) | None => {
                format!("End your turn: this conversation restarts on {decision}")
            }
        })
    }
}

/// An answer that was taken.
pub(super) struct Taken {
    /// The judgement, with it.
    judged: Judgement,
    /// What TJ does.
    outcome: Outcome,
    /// The model it chose and why, where that isn't the lane's own.
    notice: Option<String>,
}

/// Where work opens as the accounts are now.
#[easy_ext::ext(AskedExt)]
pub(super) impl usage::Asked {
    /// Where this opens in `folder`, telling the user when that isn't its lane's own model or a
    /// client can't be chosen.
    fn place_now(&self, folders: &Folders, folder: &Path) -> Result<usage::Place> {
        let ladder = config::File::new(folders.config()?).ladder()?;
        let accounts = Accounts {
            claude: folders.claude()?.to_path_buf(),
            codex: folders.codex()?.to_path_buf(),
            state: folders.state()?.to_path_buf(),
            folder: folder.to_path_buf(),
        };
        let place = self.place(&ladder, &accounts)?;
        if let Some(unusable) = &place.unusable {
            eprintln!("tj: {}", unusable.display_full());
        }
        if let Some(notice) = place.notice() {
            eprintln!("tj: opening on {notice}");
        }
        Ok(place)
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
    /// Who does the work: `here`, this conversation, `agents:l1` to `agents:l6`, a subagent on
    /// that lane, or `tab`, a new tab.
    #[arg(long, requires = "judgement")]
    place: Option<String>,
    /// The capability the work needs, from L1, the most capable, to L6. A subagent's name says it.
    #[arg(long, requires = "judgement")]
    lane: Option<String>,
    /// Why the work has that place and lane.
    #[arg(long, requires = "judgement")]
    reason: Option<String>,
    /// What the work is, to name its tab.
    #[arg(long, value_name = "TITLE", requires = "judgement")]
    tab_title: Option<String>,
    /// Start the subagent or the tab as a copy of this conversation, which knows what was said.
    #[arg(long, requires = "judgement")]
    #[serde(default)]
    fork: bool,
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
                 judgement, a place, a lane unless the place is a subagent, a reason, for `tab` a \
                 tab_title, and `fork` if it needs what was said here."
                    .to_owned()
            });
        };
        let answer = Self::answered(
            self.place.as_deref(),
            self.lane.as_deref(),
            self.reason.as_deref(),
            self.tab_title.as_deref(),
            self.fork,
        )?;
        let judgement = TypedUuid::from_untyped_uuid(judgement);
        session.act(
            invocation,
            &mut store,
            judgement,
            Call::lane(),
            answer,
            None,
        )
    }

    /// The answer these fields give.
    fn answered(
        place: Option<&str>,
        lane: Option<&str>,
        reason: Option<&str>,
        tab_title: Option<&str>,
        fork: bool,
    ) -> Result<Answer> {
        let (Some(place), Some(reason)) = (place, reason) else {
            bail!("an answer needs a place and a reason");
        };
        let lane = lane.map(parse).transpose()?;
        let context = if fork {
            Context::Conversation
        } else {
            Context::Task
        };
        if let Some(own) = Lane::of_subagent(place) {
            if lane.is_some_and(|lane| lane != own) {
                bail!("`{place}` is on {own}: leave the lane out");
            }
            return Ok(Answer {
                place: Place::Subagent { context },
                lane: own,
                reason: Reason::new(reason)?,
            });
        }
        let who = match place {
            "here" if fork => bail!("`here` is this conversation itself, so it takes no fork"),
            "here" => Place::Here,
            "tab" => Place::Tab {
                title: TabTitle::new(tab_title.context("`tab` needs a tab_title")?)?,
                context,
            },
            other => bail!(
                "unknown place {other:?}: expected here, {} to {}, or tab",
                Lane::L1.subagent(),
                Lane::L6.subagent()
            ),
        };
        Ok(Answer {
            place: who,
            lane: lane.with_context(|| format!("`{place}` needs a lane"))?,
            reason: Reason::new(reason)?,
        })
    }
}
