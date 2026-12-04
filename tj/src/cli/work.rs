//! `tj-listener finish` and `tj-listener status`: a session's work declared finished, and what
//! is finished, unfinished and left open. Both look at the repository first.

use std::{
    fmt::Write as _,
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use super::log;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use clap::Args;
use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use itertools::Itertools as _;
use tj_listener::{
    domain::forge::{PullRef, ports::Hosted},
    domain::session::{
        Handle, Session,
        work::{
            FinishError, Left, Lineage, Link, Outcome, Pull, State, Summary,
            ports::Store as _,
            service::{
                Declaration, DeclareError, Look, LookError, Report, Waiting, declare, running_in,
            },
        },
    },
    domain::tracker::Reference,
    escape::StrExt as _,
    github::pulls::Forge,
    processes::Table,
    sqlite::Store,
    worktree::git::Git,
};

/// Record a session's work finished, declared by you, once a look finds nothing left.
#[derive(Args)]
pub(crate) struct Finish {
    /// The session, as `host:session-id`: by default, the one this runs in.
    session: Option<String>,
    /// One line saying what was done.
    #[arg(long)]
    summary: Option<String>,
    /// Finish the named session with whatever is left: only from a shell outside every TJ
    /// session.
    #[arg(long, requires = "session")]
    abandon: bool,
}

/// `error`, with how to finish the session anyway.
fn abandon_hint(error: DeclareError) -> anyhow::Error {
    let handle = match &error {
        DeclareError::Finish(FinishError::Left(handle, _))
        | DeclareError::Unchecked(handle)
        | DeclareError::SubagentRuns(handle, _) => Some(*handle),
        _ => None,
    };
    match handle {
        Some(handle) => anyhow::Error::from(error).context(format!(
            "session {handle}'s work isn't finished; to finish it with work left, run \
             `tj finish {handle} --abandon` from a shell outside every TJ session"
        )),
        None => error.into(),
    }
}

/// The installed adapters for a look, each stopped, with the look, by Ctrl-C, `SIGTERM` or
/// `SIGHUP`, which kill the Git and GitHub CLI processes it runs.
struct Adapters {
    git: Git,
    forge: Forge,
    stop: Arc<AtomicBool>,
}

impl Adapters {
    /// The adapters, with Ctrl-C, `SIGTERM` and `SIGHUP` setting their stop flag.
    fn stoppable() -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst))
            .context("cannot handle Ctrl-C")?;
        Ok(Self {
            git: Git::stopped_by(Arc::clone(&stop)),
            forge: Forge::stopped_by(Arc::clone(&stop)),
            stop,
        })
    }

    /// A look with them.
    fn look(&self) -> Look<'_, Git, Forge, Table> {
        Look {
            git: &self.git,
            forge: &self.forge,
            processes: &Table,
            stop: &self.stop,
        }
    }

    /// Whether Ctrl-C, `SIGTERM` or `SIGHUP` stopped the command.
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

impl Finish {
    pub(crate) fn run(&self, state: &Path, now: DateTime<Utc>) -> Result<()> {
        let summary = self.summary.as_deref().map(Summary::parse).transpose()?;
        let mut store = Store::open(state, &Table)?;
        // With none named, the session whose TJ launcher this runs under, as `! tj finish`
        // in its tab does.
        let handle = match &self.session {
            Some(session) => Handle::parse(session)?,
            None => running_in(&mut store, &Table, std::process::id())?,
        };
        let session = store
            .session(handle)?
            .with_context(|| format!("session {handle} is not recorded"))?;
        // A subagent's work is its main session's: nothing is looked at or written for it.
        let main = Lineage::of(&store.records()?.sessions).main(handle);
        if main != handle {
            bail!(DeclareError::Subagent(handle, main));
        }
        let finished_before = matches!(session.work(), State::Finished { .. });
        // Record what is new in its checkouts first, so its commits are its own before it
        // finishes. What the look finds left holds a checked finish; with none, it can't run.
        let adapters = Adapters::stoppable()?;
        let folder = session.worktree().unwrap_or(session.cwd()).to_path_buf();
        let report = look_first(&adapters, &mut store, &folder, handle, now)?;
        if adapters.stopped() {
            bail!(LookError::Interrupted);
        }
        if let Some(report) = &report {
            log_unrecorded(state, now, &report.unrecorded);
        }
        let shown = Shown(report.as_ref().and_then(|r| r.repository.as_ref()));
        let left = report
            .as_ref()
            .and_then(|r| r.sessions.iter().find(|v| v.session.id() == handle))
            .and_then(|v| v.left.as_ref());
        let declaration = if self.abandon {
            Declaration::Abandoned {
                caller: std::process::id(),
            }
        } else {
            Declaration::Checked(left)
        };
        let finished = match declare(
            &mut store,
            &Table,
            handle,
            declaration,
            summary.as_ref(),
            now,
        ) {
            Ok(finished) => {
                let how = if self.abandon { ", abandoned" } else { "" };
                println!("Finished {}: declared by you{how}", finished.id());
                // What it leaves that doesn't hold a declaration, such as changes in a checkout
                // outside `.worktrees/`, or all that is left of abandoned work.
                let lines = left.map(|left| shown.left(left)).unwrap_or_default();
                if !lines.is_empty() {
                    println!("Left of it");
                    for line in lines {
                        println!("{}", format!("  {line}").for_terminal());
                    }
                }
                finished
            }
            // Ending a finished session held open comes with step 3b: until then, nothing to do.
            Err(DeclareError::Finish(FinishError::AlreadyFinished(_))) if finished_before => {
                println!("{handle} is already finished, so nothing was recorded.");
                return Ok(());
            }
            // The look just made finished it, by its merge or its item: what you asked for.
            Err(DeclareError::Finish(FinishError::AlreadyFinished(_))) if !finished_before => {
                let found = store
                    .session(handle)?
                    .with_context(|| format!("session {handle} is not recorded"))?;
                if let State::Finished { outcome, .. } = found.work() {
                    println!(
                        "{}",
                        format!(
                            "Finished {}: {}",
                            found.id(),
                            shown.outcome(outcome, found.pulls())
                        )
                        .for_terminal()
                    );
                }
                if self.summary.is_some() {
                    println!("It had already finished, so the summary wasn't recorded.");
                }
                found
            }
            Err(DeclareError::Finish(FinishError::Left(_, left))) => {
                eprintln!("What is left of {handle}");
                for line in shown.left(&left) {
                    eprintln!("{}", format!("  {line}").for_terminal());
                }
                return Err(abandon_hint(DeclareError::Finish(FinishError::Left(
                    handle, left,
                ))));
            }
            Err(error @ (DeclareError::Unchecked(_) | DeclareError::SubagentRuns(..))) => {
                return Err(abandon_hint(error));
            }
            Err(error) => return Err(error.into()),
        };
        // Without GitHub's answer, the items not recorded closed.
        let sessions = store.records()?.sessions;
        let everyone: Vec<&Session> = sessions.iter().collect();
        let items = match report.as_ref().filter(|r| r.offline.is_none()) {
            Some(report) => report.open_after(&finished, &everyone),
            None => finished.recorded_open(&everyone),
        };
        if !items.is_empty() {
            println!("Open items whose sessions have all finished");
            for item in items {
                println!("{}", format!("  {item}").for_terminal());
            }
        }
        Ok(())
    }
}

/// Look over the repository of `folder` before declaring `session` finished, through the
/// common Git folder TJ recorded for the checkout it last read there when `folder` is gone,
/// asking about `session`'s items whether or not it launched there. Says why when no look ran,
/// since a look that can't run doesn't stop the declaration.
fn look_first(
    adapters: &Adapters,
    store: &mut Store,
    folder: &Path,
    session: Handle,
    now: DateTime<Utc>,
) -> Result<Option<Report>> {
    let look = adapters.look();
    let looked = if folder.is_dir() {
        look.run(store, folder, Some(session), now)
    } else {
        let common_dir = store
            .records()?
            .worktrees
            .iter()
            .filter(|tree| tree.path() == folder)
            .max_by_key(|tree| tree.seen_at())
            .map(|tree| tree.folder().common_dir().to_path_buf());
        let Some(common_dir) = common_dir else {
            eprintln!(
                "{}",
                format!(
                    "No look ran first: {} is gone and TJ never read a checkout there.",
                    folder.display()
                )
                .for_terminal()
            );
            return Ok(None);
        };
        look.run_in(store, &common_dir, Some(session), now)
    };
    if let Ok(Report {
        offline: Some(reason),
        ..
    }) = &looked
    {
        eprintln!(
            "{}",
            format!(
                "Couldn't ask GitHub first, so the look finished nothing: {}",
                reason.to_string_full()
            )
            .for_terminal()
        );
    }
    Ok(looked
        .inspect_err(|error| {
            eprintln!(
                "{}",
                format!(
                    "No look ran first at {}: {}",
                    folder.display(),
                    error.to_string_full()
                )
                .for_terminal()
            );
        })
        .ok())
}

/// Print what is finished, what is unfinished and what is left, and items left open, in the
/// repository of the current folder.
pub(crate) fn status(state: &Path, folder: &Path, now: DateTime<Utc>) -> Result<()> {
    let mut store = Store::open(state, &Table)?;
    let adapters = Adapters::stoppable()?;
    let report = adapters.look().run(&mut store, folder, None, now)?;
    log_unrecorded(state, now, &report.unrecorded);
    // Paths, Git's errors and GitHub's reasons are quoted in it: none may drive the terminal.
    print!("{}", report.render().for_terminal());
    Ok(())
}

/// Log each session TJ has no record of that a launch was credited to, whose visits were left
/// out.
pub(super) fn log_unrecorded(state: &Path, now: DateTime<Utc>, unrecorded: &[Handle]) {
    for handle in unrecorded {
        log(
            state,
            now,
            &format!("Left out launches credited to session {handle}, which TJ has no record of."),
        );
    }
}

/// How work is shown: its pull requests named in the repository GitHub named, if it did.
#[derive(Clone, Copy)]
struct Shown<'a>(Option<&'a Hosted>);

impl Shown<'_> {
    /// A pull request of the repository, by its full URL when GitHub named the repository.
    fn pull(self, number: NonZeroU32) -> String {
        self.0.map_or_else(
            || format!("pull request {number}"),
            |repository| PullRef::new(repository.name.clone(), number).to_string(),
        )
    }

    /// A session's pull request, by its full URL when it is of the repository GitHub named;
    /// one of another repository by the ID GitHub gave it, which is all TJ records.
    fn own_pull(self, own: &Pull) -> String {
        match self.0 {
            Some(hosted) if hosted.id == *own.repository() => self.pull(own.number()),
            _ => format!(
                "pull request {} of GitHub repository {}",
                own.number(),
                own.repository().as_str()
            ),
        }
    }

    /// How a finished session's outcome reads.
    fn outcome(self, outcome: &Outcome, pulls: &[Pull]) -> String {
        match outcome {
            Outcome::Merged { head } => {
                let linked = pulls
                    .iter()
                    .map(|own| match own.link() {
                        Link::Corroborated { commit } => format!(
                            "{} linked by its commit {}",
                            self.own_pull(own),
                            commit.short()
                        ),
                        Link::Recorded(_) => format!("{} recorded by TJ", self.own_pull(own)),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("Merged at {}: {linked}", head.short())
            }
            Outcome::ItemClosed { item } => format!("Item closed: {item}"),
            Outcome::Declared { by, summary } => {
                let mut text = format!("Declared by {}", by.as_str());
                if let Some(summary) = summary {
                    let _ = write!(text, ": \"{}\"", summary.as_str());
                }
                text
            }
        }
    }

    /// What is left, one line each.
    fn left(self, left: &Left) -> Vec<String> {
        let mut lines = Vec::new();
        for number in left.open_pulls() {
            lines.push(format!("{} is open", self.pull(*number)));
        }
        for commit in left.commits() {
            lines.push(format!("commit {} is not merged", commit.short()));
        }
        for (path, leftover) in left.worktrees().iter().chain(left.checkouts()) {
            lines.push(format!("{}: {leftover}", path.display()));
        }
        for fact in left.unknowns() {
            lines.push(format!("unknown: {fact}"));
        }
        lines
    }
}

/// Looks' reports as `status` and `finish` print them.
#[ext(ReportExt)]
impl Report {
    /// The items `finished` holds whose sessions of `everyone` have now all finished: those
    /// this look saw open, and those GitHub gave it no state of, such as another tracker's,
    /// not recorded closed.
    fn open_after(&self, finished: &Session, everyone: &[&Session]) -> Vec<Reference> {
        let crew = finished.crew(everyone);
        let held: Vec<&Reference> = finished
            .held_links(&crew)
            .map(tj_listener::domain::session::Link::item)
            .collect();
        self.left_open(everyone)
            .into_iter()
            .filter(|item| held.contains(&item))
            .chain(
                finished
                    .recorded_open(everyone)
                    .into_iter()
                    .filter(|item| !self.answered(item)),
            )
            .unique()
            .collect()
    }

    /// What is finished, what is unfinished and what is left, and items left open.
    fn render(&self) -> String {
        let shown = Shown(self.repository.as_ref());
        let mut text = String::new();
        if let Some(reason) = &self.offline {
            let _ = writeln!(
                text,
                "Couldn't ask GitHub, so nothing finished: {}",
                reason.to_string_full()
            );
        }
        let finished: Vec<_> = self
            .sessions
            .iter()
            .filter(|v| matches!(v.session.work(), State::Finished { .. }))
            .collect();
        if !finished.is_empty() {
            text.push_str("Finished\n");
            for verdict in finished {
                if let State::Finished { outcome, .. } = verdict.session.work() {
                    let _ = writeln!(
                        text,
                        "  {}  {}",
                        verdict.session.id(),
                        shown.outcome(outcome, verdict.session.pulls())
                    );
                }
            }
        }
        let unfinished: Vec<_> = self
            .sessions
            .iter()
            .filter(|v| *v.session.work() == State::Unfinished)
            .collect();
        if !unfinished.is_empty() {
            text.push_str("Unfinished\n");
            for verdict in unfinished {
                let _ = writeln!(text, "  {}", verdict.session.id());
                for line in verdict
                    .left
                    .as_ref()
                    .map(|l| shown.left(l))
                    .unwrap_or_default()
                    .into_iter()
                    .chain(
                        verdict
                            .waiting
                            .as_ref()
                            .map(|w| w.advice(verdict.session.id())),
                    )
                {
                    let _ = writeln!(text, "    {line}");
                }
            }
        }
        if !self.open_items.is_empty() {
            text.push_str("Open items whose sessions have all finished\n");
            for item in &self.open_items {
                let _ = writeln!(text, "  {item}");
            }
        }
        text
    }
}

/// Why unfinished work with nothing left didn't finish, as `status` prints it.
#[ext(WaitingExt)]
impl Waiting {
    /// Why `session`'s unfinished work with nothing left didn't finish, and what to do.
    fn advice(&self, session: Handle) -> String {
        let declare = format!("run `tj finish {session} --summary \"…\"` if its work is done");
        match self {
            Waiting::Unmerged => {
                format!("nothing is left, but its pull requests closed without merging: {declare}")
            }
            Waiting::Items {
                open,
                unseen,
                unchecked,
            } => {
                let mut reasons = Vec::new();
                if !open.is_empty() {
                    reasons.push(format!("{} not closed", names(open)));
                }
                if !unseen.is_empty() {
                    reasons.push(format!(
                        "{} closed before a look saw it open",
                        names(unseen)
                    ));
                }
                if !unchecked.is_empty() {
                    reasons.push(format!(
                        "{} can't be checked: not a GitHub issue of this repository",
                        names(unchecked)
                    ));
                }
                let next = if unchecked.is_empty() {
                    format!(
                        "it finishes once every item it links has been seen open and closed, or \
                     {declare}"
                    )
                } else {
                    declare
                };
                format!("nothing is left, but {}: {next}", reasons.join(", and "))
            }
            Waiting::Unlinked => format!(
                "nothing is left, but it links no pull request or item, so nothing finishes it: \
             {declare}"
            ),
        }
    }
}

/// Items, by name, joined.
fn names(items: &[Reference]) -> String {
    items.iter().join(", ")
}
