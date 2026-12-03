use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU32,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{
    Commit, Declarer, FinishError, Folder, Left, Leftover, Link, Outcome, Presence, Pull, State,
    Summary, Tool, Visit, Worktree,
    ports::{
        Checkout, Made, Reading, Records, Repository, Store, StoreError, WorktreeError, Worktrees,
    },
};
use crate::domain::{
    forge::{
        Oid,
        ports::{Answer, Hosted, Observed, PullState, Pulls, PullsError, Question},
    },
    session::{Handle, Launch, LaunchState, Session, ports::Processes},
    tracker::Reference,
};

/// The look could not be made.
#[derive(Debug, Error)]
pub enum LookError {
    /// The folder is in no Git repository.
    #[error("{} is not in a Git repository", .0.display())]
    NoRepository(PathBuf),
    /// Git couldn't say which repository the folder is in.
    #[error("cannot find the repository of {}", .0.display())]
    Repository(PathBuf, #[source] WorktreeError),
    /// TJ's records couldn't be read or written.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// What one look found about one session.
#[derive(Debug)]
pub struct Verdict {
    /// The session, as now recorded.
    pub session: Session,
    /// What is left of its work, for work not finished; `None` for work it doesn't check.
    pub left: Option<Left>,
}

/// What one look over a repository found.
#[derive(Debug)]
pub struct Report {
    /// The repository as GitHub knows it, when GitHub answered.
    pub repository: Option<Hosted>,
    /// Why GitHub or the remote couldn't be asked, in which case nothing finished.
    pub offline: Option<String>,
    /// Each session of the repository TJ tracks, oldest first.
    pub sessions: Vec<Verdict>,
    /// Open items whose linked sessions have all finished.
    pub open_items: Vec<Reference>,
}

/// `tj finish` couldn't record the declaration.
#[derive(Debug, Error)]
pub enum DeclareError {
    /// No session has this handle.
    #[error("session {0} is not recorded")]
    NotRecorded(Handle),
    /// Its work can't be finished.
    #[error(transparent)]
    Finish(#[from] FinishError),
    /// TJ's records couldn't be read or written.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Record `session`'s work finished, declared by you: unchecked, because you decide yours.
pub fn declare(
    store: &mut impl Store,
    processes: &impl Processes,
    session: Handle,
    summary: Option<Summary>,
    now: DateTime<Utc>,
) -> Result<Session, DeclareError> {
    let records = store.records()?;
    let mut found = records
        .sessions
        .into_iter()
        .find(|s| s.id() == session)
        .ok_or(DeclareError::NotRecorded(session))?;
    let running = is_running(&found, &records.launches, processes);
    found.finish(
        Outcome::Declared {
            by: Declarer::You,
            summary,
        },
        &Left::default(),
        now,
    )?;
    store.save_work(&mut found, running, now)?;
    Ok(found)
}

/// The adapters one look uses.
pub struct Look<'a, G, F, P> {
    /// Git.
    pub git: &'a G,
    /// GitHub.
    pub forge: &'a F,
    /// The process table.
    pub processes: &'a P,
}

/// One checkout of the repository as this look read it.
struct Read {
    checkout: Checkout,
    visits: Vec<Visit>,
    /// The session that started it, if it is one of TJ's worktrees and TJ knows.
    starter: Option<Handle>,
}

/// What GitHub and the fetched remote said, once both answered.
struct Online {
    hosted: Hosted,
    answer: Answer,
    default: Option<Oid>,
}

impl<G: Worktrees, F: Pulls, P: Processes> Look<'_, G, F, P> {
    /// Look once over the repository `folder` is in: read each of its checkouts that a launch
    /// was in and record what is new, ask GitHub in one request, link and finish what the facts
    /// show, and make finished work that gained work unfinished again.
    pub fn run(
        &self,
        store: &mut impl Store,
        folder: &Path,
        now: DateTime<Utc>,
    ) -> Result<Report, LookError> {
        let repository = self
            .git
            .repository(folder)
            .map_err(|e| LookError::Repository(folder.to_path_buf(), e))?
            .ok_or_else(|| LookError::NoRepository(folder.to_path_buf()))?;
        let records = store.records()?;
        let (reads, unreadable) = self.read_checkouts(store, &repository, &records, now)?;
        let paths: HashSet<&Path> = reads
            .iter()
            .map(|r| r.checkout.root.as_path())
            .chain(
                records
                    .worktrees
                    .iter()
                    .filter(|w| w.folder().git_dir().starts_with(&repository.common_dir))
                    .map(Worktree::path),
            )
            .collect();
        let in_repository: HashSet<Handle> = records
            .launches
            .iter()
            .filter(|l| {
                l.placement()
                    .worktree
                    .as_deref()
                    .is_some_and(|w| paths.contains(w))
            })
            .filter_map(|l| l.placement().parent.or(l.session()))
            .collect();
        let mut sessions: Vec<Session> = records
            .sessions
            .into_iter()
            .filter(|s| in_repository.contains(&s.id()))
            .collect();
        let (online, offline) = match self.ask(store, &repository, &sessions, &reads) {
            Ok(online) => (Some(online), None),
            Err(reason) => (None, Some(reason)),
        };
        let mut verdicts = Vec::new();
        for mut session in sessions.drain(..) {
            let running = is_running(&session, &records.launches, self.processes);
            let left = self.settle(
                store,
                &repository,
                &mut session,
                &reads,
                &unreadable,
                online.as_ref(),
                offline.as_deref(),
                running,
                now,
            )?;
            verdicts.push(Verdict { session, left });
        }
        let open_items = online
            .as_ref()
            .map(|online| items_left_open(&verdicts, online))
            .unwrap_or_default();
        Ok(Report {
            repository: online.map(|o| o.hosted),
            offline,
            sessions: verdicts,
            open_items,
        })
    }

    /// Read each checkout of `repository` a launch was in, and record what is new in each.
    /// Returns those read, and the paths Git couldn't read.
    fn read_checkouts(
        &self,
        store: &mut impl Store,
        repository: &Repository,
        records: &Records,
        now: DateTime<Utc>,
    ) -> Result<(Vec<Read>, Vec<PathBuf>), LookError> {
        let mut paths: Vec<&Path> = records
            .launches
            .iter()
            .filter_map(|l| l.placement().worktree.as_deref())
            .collect();
        paths.sort();
        paths.dedup();
        let first_launches = first_launches(&records.launches);
        let (mut reads, mut unreadable) = (Vec::new(), Vec::new());
        for path in paths {
            let checkout = match self.git.checkout(path) {
                Ok(Some(checkout)) if checkout.common_dir == repository.common_dir => checkout,
                Ok(_) => continue,
                Err(_) => {
                    unreadable.push(path.to_path_buf());
                    continue;
                }
            };
            let visits = visits(&checkout.root, &records.launches);
            let mut worktree = records
                .worktrees
                .iter()
                .find(|w| *w.folder() == checkout.folder)
                .cloned()
                .unwrap_or_else(|| Worktree::found(checkout.root.clone(), checkout.folder.clone()));
            let unread = worktree.unread(&checkout.moves).to_vec();
            worktree.start(&visits, |visit| {
                visit
                    .session()
                    .is_some_and(|s| first_launches.get(&s) == Some(&visit.from()))
            });
            let changes = if worktree.is_tjs() {
                None
            } else {
                let Ok(changes) = self.git.changes(&checkout.root) else {
                    unreadable.push(checkout.root.clone());
                    continue;
                };
                Some((
                    changes,
                    dated(&worktree, &checkout, &visits, records, self.processes, now),
                ))
            };
            let reading = Reading {
                commits: worktree.commits(&unread, &visits),
                branches: worktree.branches(&unread, &visits),
                changes,
                worktree: {
                    worktree.read(checkout.branch.clone(), checkout.head.clone(), &unread, now);
                    worktree
                },
            };
            store.record(&reading)?;
            reads.push(Read {
                checkout,
                visits,
                starter: reading.worktree.starter(),
            });
        }
        Ok((reads, unreadable))
    }

    /// Ask GitHub, in one request, everything this look needs, after fetching the remote.
    /// Returns why it couldn't.
    fn ask(
        &self,
        store: &mut impl Store,
        repository: &Repository,
        sessions: &[Session],
        reads: &[Read],
    ) -> Result<Online, String> {
        let hosted = self
            .forge
            .identify(&repository.root)
            .map_err(|e| e.to_string())?;
        self.git
            .fetch(repository, &[])
            .map_err(|e| format!("cannot fetch the remote: {e}"))?;
        let default = self
            .git
            .default_head(repository)
            .map_err(|e| e.to_string())?;
        let mut question = Question::default();
        for session in sessions.iter().filter(|s| *s.work() != State::Unknown) {
            for pull in session
                .pulls()
                .iter()
                .filter(|p| *p.repository() == hosted.id)
            {
                question.numbers.push(pull.number());
            }
            for watched in store.watched(session.id()).map_err(|e| e.to_string())? {
                if watched.repository().is(&hosted.name)
                    && let Some(number) = NonZeroU32::new(watched.number())
                {
                    question.numbers.push(number);
                }
            }
            for link in session.links() {
                if let Some(number) = issue(link.item(), &hosted) {
                    question.issues.push(number);
                }
            }
            for made in store.commits(session.id()).map_err(|e| e.to_string())? {
                if !made.folder.git_dir().starts_with(&repository.common_dir) {
                    continue;
                }
                if Worktree::is_under_worktrees(&made.path) {
                    for branch in store
                        .branches(session.id(), &made.folder)
                        .map_err(|e| e.to_string())?
                    {
                        question.branches.push(branch);
                    }
                }
                let oid = made.commit.oid();
                let reached = self
                    .git
                    .reaches(repository, oid)
                    .map_err(|e| e.to_string())?;
                if reached.local && !in_head(self.git, repository, default.as_ref(), oid) {
                    question.commits.push(oid.clone());
                }
            }
        }
        for read in reads
            .iter()
            .filter(|r| Worktree::is_under_worktrees(&r.checkout.root))
        {
            if let Some(head) = &read.checkout.head
                && !in_head(self.git, repository, default.as_ref(), head)
            {
                question.commits.push(head.clone());
            }
        }
        dedup(&mut question.branches);
        dedup(&mut question.numbers);
        dedup(&mut question.issues);
        dedup(&mut question.commits);
        let answer = if question.is_empty() {
            Answer::default()
        } else {
            self.forge
                .ask(&hosted.name, &question)
                .map_err(|e: PullsError| e.to_string())?
        };
        let numbers: Vec<NonZeroU32> = answer.pulls().iter().map(|p| p.number).collect();
        if !numbers.is_empty() {
            self.git
                .fetch(repository, &numbers)
                .map_err(|e| format!("cannot fetch the pull requests' heads: {e}"))?;
        }
        Ok(Online {
            hosted,
            answer,
            default,
        })
    }

    /// Link, track, finish or reopen one session from what this look found, and record it.
    /// Returns what is left of its work, if it checks any.
    #[allow(clippy::too_many_arguments)]
    fn settle(
        &self,
        store: &mut impl Store,
        repository: &Repository,
        session: &mut Session,
        reads: &[Read],
        unreadable: &[PathBuf],
        online: Option<&Online>,
        offline: Option<&str>,
        running: bool,
        now: DateTime<Utc>,
    ) -> Result<Option<Left>, LookError> {
        if *session.work() == State::Unknown {
            return Ok(None);
        }
        let made: Vec<Made> = store
            .commits(session.id())?
            .into_iter()
            .filter(|m| m.folder.git_dir().starts_with(&repository.common_dir))
            .collect();
        if let Some(online) = online {
            self.link(store, repository, session, &made, online, now)?;
        }
        session.track_if_work();
        let starts = reads.iter().any(|r| r.starter == Some(session.id()));
        if starts || made.iter().any(|m| Worktree::is_under_worktrees(&m.path)) {
            session.track();
        }
        let since = match session.work() {
            State::Finished {
                outcome: Outcome::Merged { .. },
                ..
            } => None,
            State::Finished { at, .. } if running => Some(*at),
            State::Finished { .. } | State::Untracked => {
                store.save_work(session, running, now)?;
                return Ok(None);
            }
            _ => None,
        };
        let mut left = Left::default();
        for path in unreadable {
            left.unknown(format!("Git couldn't read {}", path.display()));
        }
        match (online, offline) {
            (Some(online), _) => {
                self.leftovers(
                    store, repository, session, &made, reads, online, since, &mut left,
                )?;
            }
            (None, reason) => left.unknown(reason.unwrap_or("GitHub wasn't asked").to_owned()),
        }
        if let State::Finished { .. } = session.work() {
            if !left.is_nothing() && online.is_some() {
                session
                    .reopen_work()
                    .expect("only finished work is read again");
            }
        } else if let Some(online) = online {
            decide(session, &left, online, now);
        }
        store.save_work(session, running, now)?;
        Ok(Some(left))
    }

    /// Link the pull requests `watch_pull_request` recorded, and those four sources
    /// corroborate: from the repository itself, from a branch the session had checked out in a
    /// worktree under `.worktrees/`, carrying an own commit it made there alone that the base
    /// didn't hold before the pull request merged, as the fetched head shows.
    fn link(
        &self,
        store: &mut impl Store,
        repository: &Repository,
        session: &mut Session,
        made: &[Made],
        online: &Online,
        now: DateTime<Utc>,
    ) -> Result<(), LookError> {
        for watched in store.watched(session.id())? {
            if watched.repository().is(&online.hosted.name)
                && let Some(number) = NonZeroU32::new(watched.number())
            {
                session.link_pull(Pull::new(
                    online.hosted.id.clone(),
                    number,
                    Link::Recorded(Tool::WatchPullRequest),
                    now,
                ));
            }
        }
        let mut folders: Vec<&Folder> = made
            .iter()
            .filter(|m| !m.commit.is_shared() && Worktree::is_under_worktrees(&m.path))
            .map(|m| &m.folder)
            .collect();
        folders.dedup();
        for folder in folders {
            let own: Vec<&Commit> = made
                .iter()
                .filter(|m| m.folder == *folder && !m.commit.is_shared())
                .map(|m| &m.commit)
                .collect();
            for branch in store.branches(session.id(), folder)? {
                let candidates = online.answer.branches.get(&branch).into_iter().flatten();
                for pull in candidates {
                    if pull.origin.as_ref() != Some(&online.hosted.id) || pull.branch != branch {
                        continue;
                    }
                    if let Some(commit) = self.brought(repository, pull, &own) {
                        session.link_pull(Pull::new(
                            online.hosted.id.clone(),
                            pull.number,
                            Link::Corroborated { commit },
                            now,
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// The first of `own` that `pull` brings: its fetched head holds it, and its base didn't
    /// before it merged. A merged pull request's base is the first parent of its merge commit,
    /// the base as it merged; an open or closed one's is its base now. Both hold at least what
    /// the base held when the pull request was opened. A fact Git can't read links nothing.
    fn brought(&self, repository: &Repository, pull: &Observed, own: &[&Commit]) -> Option<Oid> {
        let base = match &pull.state {
            PullState::Merged(merge) => self.git.first_parent(repository, merge).ok()??,
            PullState::Open | PullState::Closed => pull.base.clone(),
        };
        own.iter().find_map(|commit| {
            let carried = self
                .git
                .contains(repository, &pull.head, commit.oid())
                .ok()?;
            let held = self.git.contains(repository, &base, commit.oid()).ok()?;
            (carried && !held).then(|| commit.oid().clone())
        })
    }

    /// Add to `left` what `session` still has anywhere in the repository: open pull requests,
    /// commits not merged, worktrees it was last in with changes or an unmerged `HEAD`, and what
    /// it left alone in checkouts outside `.worktrees/`. With `since`, for finished work that
    /// runs again, only pull requests linked and commits made after it.
    #[allow(clippy::too_many_arguments)]
    fn leftovers(
        &self,
        store: &mut impl Store,
        repository: &Repository,
        session: &Session,
        made: &[Made],
        reads: &[Read],
        online: &Online,
        since: Option<DateTime<Utc>>,
        left: &mut Left,
    ) -> Result<(), LookError> {
        let after = |at: DateTime<Utc>| since.is_none_or(|since| at > since);
        for pull in session.pulls().iter().filter(|p| after(p.linked_at())) {
            if *pull.repository() != online.hosted.id {
                continue;
            }
            match online.observed(pull.number()).map(|p| &p.state) {
                Some(PullState::Open) => left.open(pull.number()),
                Some(_) => {}
                None => left.unknown(format!(
                    "GitHub didn't describe pull request {}",
                    pull.number()
                )),
            }
        }
        let merged = |oid: &Oid| self.merged(repository, online, oid);
        for m in made.iter().filter(|m| after(m.commit.committed_at())) {
            let oid = m.commit.oid();
            if Worktree::is_under_worktrees(&m.path) {
                match (self.git.reaches(repository, oid), merged(oid)) {
                    (Ok(reach), _) if !reach.local => {}
                    (Ok(_), Ok(true)) => {}
                    (Ok(_), Ok(false)) => left.commit(oid.clone()),
                    (Err(e), _) | (_, Err(e)) => left.unknown(e.to_string()),
                }
            }
        }
        for read in reads {
            let root = &read.checkout.root;
            let mine = read
                .visits
                .iter()
                .filter(|v| v.session() == Some(session.id()));
            let Some(latest) = mine.map(Visit::from).max() else {
                continue;
            };
            if Worktree::is_under_worktrees(root) {
                if read
                    .visits
                    .iter()
                    .any(|v| v.session() != Some(session.id()) && v.from() > latest)
                {
                    continue;
                }
                match self.git.changes(root) {
                    Ok(changes) if !changes.is_empty() => {
                        left.worktree(root.clone(), Leftover::Changes(changes.len()));
                    }
                    Ok(_) => {}
                    Err(e) => left.unknown(e.to_string()),
                }
                // A finished session running again leaves only what is new: its HEAD moves
                // only by commits, which are counted above.
                if let Some(head) = read.checkout.head.as_ref().filter(|_| since.is_none()) {
                    match merged(head) {
                        Ok(true) => {}
                        Ok(false) => left.worktree(root.clone(), Leftover::Head(head.clone())),
                        Err(e) => left.unknown(e.to_string()),
                    }
                }
            } else {
                let new: Vec<Made> = made
                    .iter()
                    .filter(|m| after(m.commit.committed_at()))
                    .cloned()
                    .collect();
                self.left_in_checkout(store, repository, session, &new, read, &merged, left)?;
            }
        }
        Ok(())
    }

    /// Add to `left` what `session` left alone in a checkout outside `.worktrees/`: commits
    /// still reached locally, on no remote and not merged, and changes dated to it still there.
    #[allow(clippy::too_many_arguments)]
    fn left_in_checkout(
        &self,
        store: &mut impl Store,
        repository: &Repository,
        session: &Session,
        made: &[Made],
        read: &Read,
        merged: &impl Fn(&Oid) -> Result<bool, WorktreeError>,
        left: &mut Left,
    ) -> Result<(), LookError> {
        let root = &read.checkout.root;
        let mut commits = Vec::new();
        for m in made
            .iter()
            .filter(|m| m.folder == read.checkout.folder && !m.commit.is_shared())
        {
            let oid = m.commit.oid();
            match self.git.reaches(repository, oid) {
                Ok(reach) if !reach.local || reach.remote => {}
                Ok(_) => match merged(oid) {
                    Ok(true) => {}
                    Ok(false) => commits.push(oid.clone()),
                    Err(e) => left.unknown(e.to_string()),
                },
                Err(e) => left.unknown(e.to_string()),
            }
        }
        if !commits.is_empty() {
            left.checkout(root.clone(), Leftover::Commits(commits));
        }
        let changes = store
            .changes(&read.checkout.folder)?
            .into_iter()
            .filter(|(_, by)| *by == Some(session.id()))
            .count();
        if changes > 0 {
            left.checkout(root.clone(), Leftover::Changes(changes));
        }
        Ok(())
    }

    /// Whether `oid` is merged: in the default branch just fetched, or in the fetched head of
    /// any merged pull request of the repository, whoever's.
    fn merged(
        &self,
        repository: &Repository,
        online: &Online,
        oid: &Oid,
    ) -> Result<bool, WorktreeError> {
        if let Some(default) = &online.default
            && self.git.contains(repository, default, oid)?
        {
            return Ok(true);
        }
        for pull in online.answer.pulls() {
            if matches!(pull.state, PullState::Merged(_))
                && self.git.contains(repository, &pull.head, oid)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Online {
    /// The pull request `number`, as the answer described it.
    fn observed(&self, number: NonZeroU32) -> Option<&Observed> {
        self.answer.pulls().into_iter().find(|p| p.number == number)
    }
}

/// Finish `session`'s work if an outcome holds: its pull requests all merged or closed, at
/// least one merged, or with none, each of its items closed after its link; either with
/// nothing left.
fn decide(session: &mut Session, left: &Left, online: &Online, now: DateTime<Utc>) {
    let states: Vec<(Reference, Option<bool>)> = session
        .links()
        .iter()
        .map(|link| {
            let open = issue(link.item(), &online.hosted)
                .and_then(|number| online.answer.issues.get(&number).copied());
            (link.item().clone(), open)
        })
        .collect();
    for (item, open) in &states {
        if let Some(open) = open {
            session.observe_item(item, *open);
        }
    }
    if *session.work() != State::Unfinished || !left.is_nothing() {
        return;
    }
    let outcome = if session.pulls().is_empty() {
        let all_closed = !states.is_empty()
            && session
                .links()
                .iter()
                .zip(&states)
                .all(|(link, (_, open))| link.was_open() == Some(true) && *open == Some(false));
        all_closed
            .then(|| {
                states
                    .last()
                    .map(|(item, _)| Outcome::ItemClosed { item: item.clone() })
            })
            .flatten()
    } else {
        let own: Option<Vec<&Observed>> = session
            .pulls()
            .iter()
            .map(|p| {
                (*p.repository() == online.hosted.id)
                    .then(|| online.observed(p.number()))
                    .flatten()
            })
            .collect();
        own.and_then(|states| {
            if states.iter().any(|s| s.state == PullState::Open) {
                return None;
            }
            states
                .iter()
                .filter(|s| matches!(s.state, PullState::Merged(_)))
                .max_by_key(|s| s.number)
                .map(|last| Outcome::Merged {
                    head: last.head.clone(),
                })
        })
    };
    if let Some(outcome) = outcome {
        session
            .finish(outcome, left, now)
            .expect("unfinished work with nothing left finishes");
    }
}

/// The issue number of `item`, when it is a GitHub issue of `hosted`.
fn issue(item: &Reference, hosted: &Hosted) -> Option<NonZeroU32> {
    let scope = format!("github.com/{}", hosted.name);
    (item.provider().as_str() == "github" && item.scope().as_str().eq_ignore_ascii_case(&scope))
        .then(|| item.native_id().as_str().parse().ok())
        .flatten()
}

/// Open items of the repository whose linked sessions have all finished.
fn items_left_open(verdicts: &[Verdict], online: &Online) -> Vec<Reference> {
    let mut items: Vec<&Reference> = Vec::new();
    for link in verdicts.iter().flat_map(|v| v.session.links()) {
        if !items.contains(&link.item()) {
            items.push(link.item());
        }
    }
    items
        .into_iter()
        .filter(|item| {
            issue(item, &online.hosted)
                .is_some_and(|number| online.answer.issues.get(&number) == Some(&true))
                && verdicts
                    .iter()
                    .filter(|v| v.session.links().iter().any(|l| l.item() == *item))
                    .all(|v| matches!(v.session.work(), State::Finished { .. }))
        })
        .cloned()
        .collect()
}

/// Whether `oid` is in `head`, counting a fact Git can't read as no.
fn in_head(git: &impl Worktrees, repository: &Repository, head: Option<&Oid>, oid: &Oid) -> bool {
    head.is_some_and(|head| git.contains(repository, head, oid).unwrap_or(false))
}

/// When each session's first launch began.
fn first_launches(launches: &[Launch]) -> HashMap<Handle, DateTime<Utc>> {
    let mut first: HashMap<Handle, DateTime<Utc>> = HashMap::new();
    for launch in launches {
        if let Some(session) = launch.session() {
            first
                .entry(session)
                .and_modify(|at| *at = (*at).min(launch.created_at()))
                .or_insert(launch.created_at());
        }
    }
    first
}

/// The visits of the launches in the checkout at `root`. A subagent counts as its parent. A
/// launch ends at its recorded end, or when a later launch took its session over; one whose
/// wrapper still runs, or that is gone with no ending, is counted as still there, so a stop TJ
/// didn't see never makes another session's commit look like its own.
fn visits(root: &Path, launches: &[Launch]) -> Vec<Visit> {
    let mut found: Vec<Visit> = launches
        .iter()
        .filter(|l| l.placement().worktree.as_deref() == Some(root))
        .map(|launch| {
            let ended = match launch.state() {
                LaunchState::Ended { at, .. } => Some(*at),
                _ => None,
            };
            let taken_over = launch.session().and_then(|session| {
                launches
                    .iter()
                    .filter(|later| {
                        later.session() == Some(session) && later.created_at() > launch.created_at()
                    })
                    .map(Launch::created_at)
                    .min()
            });
            let until = match (ended, taken_over) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            Visit::new(
                launch.placement().parent.or(launch.session()),
                launch.created_at(),
                until,
                launch.branch().map(str::to_owned),
            )
        })
        .collect();
    found.sort_by_key(Visit::from);
    found
}

/// The session alone in `checkout` since TJ last read it, to whom the changes first seen now
/// are dated: none on the first reading, when anyone else was there at any time since, or when
/// a launch there is gone with no ending, since TJ can't tell when a change appeared.
fn dated(
    worktree: &Worktree,
    checkout: &Checkout,
    visits: &[Visit],
    records: &Records,
    processes: &impl Processes,
    now: DateTime<Utc>,
) -> Option<Handle> {
    let since = worktree.seen_at()?;
    let lost = records.launches.iter().any(|l| {
        l.placement().worktree.as_deref() == Some(checkout.root.as_path())
            && !matches!(l.state(), LaunchState::Ended { .. })
            && !l.wrapper().is_running(processes).unwrap_or(true)
    });
    if lost {
        return None;
    }
    match Presence::throughout(visits, since, now) {
        Presence::Alone(session) => Some(session),
        Presence::Nobody | Presence::Several => None,
    }
}

/// Whether a launch of `session` runs now.
fn is_running(session: &Session, launches: &[Launch], processes: &impl Processes) -> bool {
    launches.iter().any(|l| {
        l.session() == Some(session.id())
            && !matches!(l.state(), LaunchState::Ended { .. })
            && l.wrapper().is_running(processes).unwrap_or(true)
    })
}

/// Remove repeats, keeping the first of each.
fn dedup<T: PartialEq + Clone>(values: &mut Vec<T>) {
    let mut seen: Vec<T> = Vec::with_capacity(values.len());
    values.retain(|value| {
        let new = !seen.contains(value);
        if new {
            seen.push(value.clone());
        }
        new
    });
}
