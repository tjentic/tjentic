//! What the hook does before a call writes code: it asks the `[gates.lanes.code]` gate, and has
//! the agent judge the code where that is the next stage of its work.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use chrono::Utc;
use thiserror::Error;
use uuid::Uuid;

use super::call::PathExt as _;
use crate::{
    domain::{
        client::Client,
        lane::{
            judgement::{Call, Work},
            service,
        },
        review::subject::Paths,
        session::{
            Handle,
            restart::{
                Reason,
                ports::{FindError, Restarts as _, SaveError},
            },
        },
    },
    folders::{Folders, UnknownError},
    gates::{
        Mode, ModeError,
        lanes::code::{self, ANSWER, Early, Why},
    },
    ipc::runtime::Runtime,
    project::{
        lanes::Guide,
        review::{self, ProceduresError},
    },
    session::open::{self, InsideError},
    sqlite::{OpenError, ReadError, Store},
    worktree::{DefaultBranchError, DiscoverError, GitError, Worktree},
};

/// Whether the agent's code is its to write couldn't be told.
#[derive(Debug, Error)]
pub(super) enum CodeError {
    #[error("the call names no conversation TJ can read")]
    Conversation(#[source] uuid::Error),
    #[error(transparent)]
    Folder(#[from] UnknownError),
    #[error("cannot open TJ's store to tell what the session's work was judged")]
    Store(#[from] OpenError),
    #[error("cannot tell what the session's work was judged")]
    Stage(#[from] open::FindError),
    #[error("cannot tell whether the session restarts")]
    Restart(#[from] FindError),
    #[error("cannot tell whether the session was to restart and didn't")]
    Failed(#[from] SaveError),
    #[error("cannot tell whether TJ opened the conversation")]
    Inside(#[from] InsideError),
    #[error("cannot tell whether the code was already to be judged")]
    Asked(#[from] ReadError),
    #[error("cannot have the code judged")]
    Ask(#[from] service::AskError),
    #[error("cannot tell which files Git ignores")]
    Repository(#[from] DiscoverError),
    #[error("cannot tell whether Git ignores a file")]
    Ignored(#[from] GitError),
    #[error("cannot find the repository's main branch to tell which files are designs")]
    Branch(#[from] DefaultBranchError),
    #[error("cannot tell which files are designs")]
    Designs(#[from] ProceduresError),
    #[error(transparent)]
    Gate(#[from] ModeError),
}

/// What the agent is told before a call that writes code.
pub(super) enum Told {
    /// The call is stopped, for this reason, with the text to judge the code by where it hasn't
    /// had that yet.
    Stopped {
        reason: String,
        skill: Option<String>,
    },
    /// The call goes ahead.
    Warned(String),
}

/// A call that may write code.
pub(super) struct Writing<'a> {
    pub(super) client: Client,
    /// The conversation that makes it, as its client names it.
    pub(super) conversation: &'a str,
    /// The folder the session was launched in, whose repository sets the gate.
    pub(super) launched: &'a Path,
    /// The launch's own folder, which holds what its agents judge by.
    pub(super) scratch: Option<&'a Path>,
    /// What the call writes itself, apart from what a commit in it holds.
    pub(super) writes: &'a [PathBuf],
    /// Each file it writes or can commit, from its repository's root.
    pub(super) files: &'a BTreeSet<String>,
    /// Whether a subagent of the client's own makes it, which shares the conversation's ID.
    pub(super) is_subagent: bool,
}

impl Writing<'_> {
    /// What its agent is told, if anything, and what went wrong where the call goes ahead for it.
    pub(super) fn hold(
        &self,
        folders: &Folders,
    ) -> Result<(Option<Told>, Option<ModeError>), CodeError> {
        // Most calls write no code, and those needn't wait for TJ's store.
        if self.files.iter().all(|file| code::is_page(file)) {
            return Ok((None, None));
        }
        let (mode, failure) = code::mode(self.launched);
        if mode == Mode::Off {
            return Ok((None, None));
        }
        let id = Uuid::parse_str(self.conversation).map_err(CodeError::Conversation)?;
        let named = Handle::new(self.client, id);
        let mut store = Runtime::of(folders.state()?).store()?;
        let session = open::Session::calling(named, folders, &mut store)?;
        let due = match session.launch_id() {
            Some(launch) => store.due(launch)?,
            None => None,
        };
        let restarts = due.and_then(|due| match due.reason() {
            Reason::Lane(setting) => Some(setting.clone()),
            Reason::Agent | Reason::Person => None,
        });
        let Some(why) = Early::why(session.stage(folders, &mut store)?, restarts) else {
            return Ok((None, None));
        };
        let ignored = self.ignored()?;
        let files = self.files.iter().filter(|file| !ignored.contains(file));
        let Some(early) = Early::find(why, files.map(String::as_str), &self.designs()?) else {
            return Ok((None, None));
        };
        let told = match mode.hold(early) {
            Ok(None) => None,
            Ok(Some(early)) => Some(Told::Warned(format!(
                "TJ let this call through, but {early}{}",
                match early.reason() {
                    Why::Unjudged(_) if !self.is_subagent && !session.is_subagent() =>
                        " Before you write more, call `lane` with the code as the work, so that it \
                         runs on its own lane's model.",
                    _ => "",
                }
            ))),
            Err(early) => Some(self.stop(&early, &session, folders, &mut store)?),
        };
        Ok((told, failure))
    }

    /// What its agent is told of `early`, which stops the call.
    fn stop(
        &self,
        early: &Early,
        session: &open::Session,
        folders: &Folders,
        store: &mut Store,
    ) -> Result<Told, CodeError> {
        let stopped = format!("TJ stopped this call before it ran: {early}");
        if matches!(early.reason(), Why::Restarts(_)) {
            return Ok(Told::Stopped {
                reason: stopped,
                skill: None,
            });
        }
        if self.is_subagent || session.is_subagent() {
            return Ok(Told::Stopped {
                reason: format!(
                    "{stopped} A subagent on this lane writes none: finish your task without it, \
                     and say in your last message what code it needs. Trial code goes in a folder \
                     outside any repository."
                ),
                skill: None,
            });
        }
        match session.refuse_inside(folders) {
            Err(inside @ InsideError::Inside { .. }) => {
                return Ok(Told::Stopped {
                    reason: format!("{stopped} Its lane can't be judged here: {inside}."),
                    skill: None,
                });
            }
            judged => judged?,
        }
        let (by, now) = (session.conversation(), Utc::now());
        // Calls made at once, or again, are about one judgement.
        let (then, skill) = if let Some(judgement) = store.asked_of_code(by, now)? {
            let then = format!(
                "Judgement {judgement} waits for its lane. {ANSWER} `lane` with only the \
                 judgement returns `skill` again."
            );
            (then, None)
        } else {
            let guide = Guide::new(self.scratch.map(Path::to_path_buf));
            let work = Work::Code(early.work());
            let asked = service::ask(store, &guide, by, work, Call::lane(), now)?;
            let then = format!(
                "Its lane is judged first, as judgement {}. `skill` comes with this message. \
                 {ANSWER} TJ then moves this conversation to that lane's model, and the same call \
                 goes through there.",
                asked.judgement
            );
            (then, Some(asked.skill))
        };
        // Taken last, since it is told only once.
        let failed = match session.launch_id() {
            Some(launch) => store.take_failure(launch)?,
            None => None,
        };
        let failed = failed.map_or_else(String::new, |why| {
            format!("\n\nThis session didn't restart, as it was to: {why}")
        });
        Ok(Told::Stopped {
            reason: format!("{stopped}{failed}\n\n{then}"),
            skill,
        })
    }

    /// The files it writes itself that Git ignores, such as a build's output, by each name the
    /// step has for them.
    fn ignored(&self) -> Result<Vec<String>, CodeError> {
        let mut ignored = Vec::new();
        // A link's target is another file, which Git may track.
        let written = self.writes.iter().cloned();
        for file in written.chain(self.writes.iter().filter_map(|file| file.linked())) {
            let place = file.in_repository();
            let (Some(name), Some(folder)) = (place.map(|place| place.path), file.existing())
            else {
                continue;
            };
            if let Some(worktree) = Worktree::discover_if_in_git(&folder)?
                && worktree.ignores(&name)?
            {
                let named = file.as_named().map(|place| place.path);
                ignored.extend([Some(name), named].into_iter().flatten());
            }
        }
        Ok(ignored)
    }

    /// Which paths are designs, as the repository's `[review]` table on the main branch says.
    fn designs(&self) -> Result<Paths, CodeError> {
        let Some(worktree) = Worktree::discover_if_in_git(self.launched)? else {
            return Ok(Paths::default());
        };
        let Some(branch) = worktree.default_branch()? else {
            return Ok(Paths::default());
        };
        Ok(review::settings(&worktree, branch.commit())?.paths)
    }
}
