//! `tj fork`: a copy of a conversation, made for one task, in a tab of its own or as a subagent.

use std::{ops::ControlFlow, path::Path, process::ExitCode};

use anyhow::{Context as _, Result, bail};
use clap::Args;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use tj::{
    agents::records::Last,
    domain::{
        item::handoff::TabTitle,
        lane::{
            Lane, Reason, Stated,
            judgement::{Answer, Call, Context, Door, Place, Work},
        },
        session::Handle,
    },
    ipc::runtime::Runtime,
    session::open::Session,
    sqlite::Store,
    terminal::recover,
    update::gate,
    worktree::Worktree,
};
use uuid::Uuid;

use super::{
    Invocation,
    handoff::{Assignment, Opener, Terms, lane_help, title_help},
    lane::SessionExt as _,
};

/// Why a person's copy has the lane they gave it, when they don't say.
const BY_HAND: &str = "chosen by hand";

/// `tj fork`'s arguments.
#[derive(Args)]
pub(crate) struct Arguments {
    /// The task, or with --next a tracked item's name, or several in one quoted argument.
    #[arg(value_name = "TASK")]
    task: String,
    /// The copy's next action, when TASK is an item's name: its tab then owns the item.
    #[arg(long, value_name = "ACTION", conflicts_with = "subagent")]
    next: Option<String>,
    #[arg(
        long,
        help = title_help(),
        required_unless_present = "subagent",
        conflicts_with = "subagent"
    )]
    title: Option<String>,
    /// Have the copy do the task without a tab, and report back to the session that asks.
    #[arg(long)]
    subagent: bool,
    /// The session to copy, by its ID, from outside it. An agent names none: it copies its own
    /// conversation.
    #[arg(long, value_name = "SESSION_ID")]
    from: Option<Uuid>,
    /// The copy's lane, from L1, the most capable, to L6; TJ sets the model and effort. Without
    /// one, yours runs on the model and effort of the session it copies.
    #[arg(long, long_help = lane_help())]
    lane: Option<String>,
    /// Why the copy has that lane.
    #[arg(long)]
    reason: Option<String>,
    /// The judgement --lane and --reason answer. In a session, the first call copies nothing: it
    /// prints this, and what to judge the task by.
    #[arg(long, value_name = "ID")]
    judgement: Option<Uuid>,
}

impl Arguments {
    pub(crate) fn run(self, invocation: &Invocation) -> Result<ExitCode> {
        if self.task.trim().is_empty() {
            bail!("say what the copy's task is");
        }
        let folders = &invocation.folders;
        if let ControlFlow::Break(code) =
            gate::require_current(&invocation.caller, folders, "fork", ExitCode::FAILURE)
        {
            return Ok(code);
        }
        let mut store = Runtime::of(folders.state()?).store()?;
        let said = match invocation.caller.conversation() {
            Some(named) => {
                let session = Session::calling(named, folders, &mut store)?;
                self.asked_by(&session, invocation, &mut store)?
            }
            None if invocation.caller.client().is_some() => {
                bail!("this session's ID is missing, so TJ can't tell which conversation to copy")
            }
            None => self.by_hand(invocation, &mut store)?,
        };
        println!("{said}");
        Ok(ExitCode::SUCCESS)
    }

    /// Have `session`'s agent judge the task, or act on its answer: what the agent reads.
    fn asked_by(
        self,
        session: &Session,
        invocation: &Invocation,
        store: &mut Store,
    ) -> Result<String> {
        let own = session.conversation();
        if self.from.is_some_and(|id| id != own.native_id()) {
            bail!("a session copies only its own conversation: run tj fork without --from");
        }
        let (judgement, lane, reason) = (self.judgement, self.lane.clone(), self.reason.clone());
        let (task, next) = (self.task.clone(), self.next.clone());
        let folders = &invocation.folders;
        let context = Context::Conversation;
        // Every refusal comes before the question, since its answer couldn't help.
        let (place, call, given) = if self.subagent {
            session.tab(store)?;
            let folder = invocation.directory()?.to_string_lossy().into_owned();
            let call = Call::new(Door::Fork, [folder.as_str(), &task, "subagent"]);
            (Place::Subagent { context }, call, None)
        } else {
            let tree = Worktree::discover(invocation.directory()?)?;
            let assignment = Assignment {
                folder: session.copied_in().map(Path::to_path_buf),
                ..self.assignment(own, tree)?
            };
            let title = assignment.title.clone().context("a tab needs --title")?;
            (
                Place::Tab { title, context },
                assignment.call(),
                Some(assignment),
            )
        };
        let Some(judgement) = judgement else {
            if let Some(assignment) = &given {
                assignment.refuse(folders, store)?;
            }
            return session.judge(folders, store, Work::Task(task), call, |judgement| {
                format!(
                    "Nothing was copied. Judge the work by `skill`. If a copy of this \
                     conversation should do it, run the same command again with --judgement \
                     {judgement} --lane LANE --reason 'WHY'."
                )
            });
        };
        let (Some(lane), Some(reason)) = (lane, reason) else {
            bail!("an answer to a judgement needs --lane and --reason");
        };
        let answer = Answer {
            place,
            lane: Lane::parse(&lane)?,
            reason: Reason::new(&reason)?,
        };
        let judgement = TypedUuid::from_untyped_uuid(judgement);
        let taken = session.take(invocation, store, judgement, call, answer, given)?;
        taken.finish(session, invocation, store, task, next)
    }

    /// The tab this asks for in `tree`, from the session `own`, as a copy of it.
    fn assignment(self, own: Handle, tree: Worktree) -> Result<Assignment> {
        Ok(Assignment {
            item: self.task,
            next: self.next,
            to: None,
            copy_of: Some(own),
            folder: None,
            title: self.title.as_deref().map(TabTitle::new).transpose()?,
            client: own.client(),
            sender: Some(own),
            tree,
        })
    }

    /// Open the copy a person asks for: what they read.
    fn by_hand(self, invocation: &Invocation, store: &mut Store) -> Result<String> {
        if self.subagent {
            bail!(
                "a subagent reports back to the session that asks for it, so only a session's \
                 agent can start one: give --title for a copy in a tab"
            );
        }
        if self.judgement.is_some() {
            bail!("only the session TJ asked can answer a judgement");
        }
        let Some(from) = self.from else {
            bail!("name the session to copy with --from: tj recover lists each one's ID");
        };
        let folders = &invocation.folders;
        let terms = self
            .lane
            .as_deref()
            .map(|lane| {
                Ok::<_, anyhow::Error>(Terms {
                    stated: Stated {
                        lane: Lane::parse(lane)?,
                        reason: Reason::new(self.reason.as_deref().unwrap_or(BY_HAND))?,
                    },
                    own_model: false,
                })
            })
            .transpose()?;
        let original = recover::found(from, None, folders)?;
        let folder = original.directory().to_path_buf();
        let original = original.handle();
        let tree = Worktree::discover(&folder)?;
        let assignment = Assignment {
            sender: None,
            folder: Some(folder),
            ..self.assignment(original, tree)?
        };
        let opener = Opener::find(invocation, store, None)?;
        let permissions = Last::of(original, folders)?.permissions;
        let id = TypedUuid::new_v4();
        let checked = assignment.check(folders, store)?;
        let notes = checked.record(folders, store, id, terms.as_ref())?;
        let handoff = store
            .handoff(id)?
            .with_context(|| format!("no transfer {id}"))?;
        let opened = opener.open(folders, handoff, notes)?;
        let mut told = vec![format!(
            "{opened} It may do without asking what session {from} may: {permissions}."
        )];
        told.extend_from_slice(opened.notes());
        Ok(told.join("\n"))
    }
}
