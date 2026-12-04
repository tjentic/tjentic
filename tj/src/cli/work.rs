//! `tj-listener finish` and `tj-listener status`: a session's work declared finished, and what
//! is finished, unfinished and left open. Both look at the repository first.

use std::{fmt::Write as _, num::NonZeroU32, path::Path};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use clap::Args;
use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use tj_listener::{
    domain::forge::{PullRef, ports::Hosted},
    domain::session::{
        Handle, Session,
        work::{
            FinishError, Left, Link, Outcome, Pull, State, Summary,
            ports::Store as _,
            service::{DeclareError, Look, Report, declare},
        },
    },
    domain::tracker::Reference,
    github::pulls::Forge,
    processes::Table,
    sqlite::Store,
    worktree::git::Git,
};

/// Record a session's work finished, declared by you.
#[derive(Args)]
pub(crate) struct Finish {
    /// The session, as `host:session-id`.
    session: String,
    /// One line saying what was done.
    #[arg(long)]
    summary: Option<String>,
}

/// A look with the installed adapters.
const LOOK: Look<'static, Git, Forge, Table> = Look {
    git: &Git,
    forge: &Forge,
    processes: &Table,
};

impl Finish {
    pub(crate) fn run(&self, state: &Path, now: DateTime<Utc>) -> Result<()> {
        let handle = Handle::parse(&self.session)?;
        let summary = self.summary.as_deref().map(Summary::parse).transpose()?;
        let mut store = Store::open(state, &Table)?;
        let session = store
            .session(handle)?
            .with_context(|| format!("session {handle} is not recorded"))?;
        let finished_before = matches!(session.work(), State::Finished { .. });
        // Record what is new in its checkouts first, so its commits are its own before it
        // finishes. A look that can't run doesn't stop your declaration.
        let folder = session.worktree().unwrap_or(session.cwd()).to_path_buf();
        let report = if folder.is_dir() {
            LOOK.run(&mut store, &folder, now)
                .inspect_err(|error| {
                    eprintln!("Couldn't look at {} first: {error:#}", folder.display());
                })
                .ok()
        } else {
            None
        };
        let finished = match declare(&mut store, &Table, handle, summary.as_ref(), now) {
            Ok(finished) => {
                println!("Finished {}: declared by you", finished.id());
                finished
            }
            // The look just made finished it, by its merge or its item: what you asked for.
            Err(DeclareError::Finish(FinishError::AlreadyFinished(_))) if !finished_before => {
                let found = store
                    .session(handle)?
                    .with_context(|| format!("session {handle} is not recorded"))?;
                if let State::Finished { outcome, .. } = found.work() {
                    let shown = Shown(report.as_ref().and_then(|r| r.repository.as_ref()));
                    println!(
                        "Finished {}: {}",
                        found.id(),
                        shown.outcome(outcome, found.pulls())
                    );
                }
                if self.summary.is_some() {
                    println!("It had already finished, so the summary wasn't recorded.");
                }
                found
            }
            Err(error) => return Err(error.into()),
        };
        if let Some(report) = &report {
            print!("{}", report.open_after(&mut store, &finished)?);
        }
        Ok(())
    }
}

/// Print what is finished, what is unfinished and what is left, and items left open, in the
/// repository of the current folder.
pub(crate) fn status(state: &Path, folder: &Path, now: DateTime<Utc>) -> Result<()> {
    let mut store = Store::open(state, &Table)?;
    let report = LOOK.run(&mut store, folder, now)?;
    print!("{}", report.render());
    Ok(())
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
    /// The items of `finished` that this look saw open and whose linked sessions have now all
    /// finished, as lines to print.
    fn open_after(&self, store: &mut Store, finished: &Session) -> Result<String> {
        let sessions = store.records()?.sessions;
        let everyone: Vec<&Session> = sessions.iter().collect();
        let mut text = String::new();
        let items: Vec<Reference> = self
            .left_open(&everyone)
            .into_iter()
            .filter(|item| finished.links().iter().any(|l| l.item() == item))
            .collect();
        if !items.is_empty() {
            text.push_str("Open items whose sessions have all finished\n");
            for item in items {
                let _ = writeln!(text, "  {item}");
            }
        }
        Ok(text)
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
