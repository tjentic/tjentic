use std::{
    collections::HashMap,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context as _, Result, bail};
use chrono::DateTime;
use clap::Args;
use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use serde::Serialize;
use serde_json::json;
use tj_listener::{
    clock::System,
    domain::session::{
        Handle, Launch, LaunchState, Session,
        ending::{Stop, Tab},
        ports::{CheckError, Repositories as _, Worktrees as _},
        service::{
            FindError, Form, Group, NotOpened, Outcome, Patience, Project, Reopener, Report, Skip,
            Visit, find, group,
        },
    },
    escape::StrExt as _,
    history::{Conversation, Query},
    processes::Table,
    sqlite::Store,
    terminal::Kitty,
    worktree::repository::Places,
};
use uuid::Uuid;

use super::sessions::Profiles;

/// The options that shape a list. Neither reopens a session.
#[derive(Args)]
struct Listing {
    /// Print structured results.
    #[arg(long, conflicts_with_all = ["open", "resolve"])]
    json: bool,
    /// List the unfinished work in this folder and below, and reopen nothing.
    #[arg(long, conflicts_with_all = ["open", "search", "resolve"])]
    list: bool,
}

#[derive(Args)]
pub(crate) struct Recover {
    /// Search the text of conversations in this folder and below.
    #[arg(long, value_name = "TEXT", conflicts_with_all = ["open", "resolve"])]
    search: Option<String>,
    #[arg(long, default_value_t = 20)]
    limit: usize,
    #[command(flatten)]
    listing: Listing,
    /// Print the saved conversation of the session with this ID, or else this name, as JSON. It
    /// fails, listing them, when several sessions have the name.
    #[arg(long, value_name = "SESSION", conflicts_with_all = ["search", "open"])]
    resolve: Option<String>,
    /// Reopen every session in this folder and below whose tab stopped while open, as at a
    /// shutdown, a crash or a terminal that quit, each in a tab of the current Kitty window.
    #[arg(long, conflicts_with_all = ["search", "resolve"])]
    open: bool,
    /// The installed `tj`, which each reopened tab runs to resume its session.
    #[arg(long, required_unless_present_any = ["list", "search", "resolve"], conflicts_with_all = ["list", "search", "resolve"])]
    launcher: Option<String>,
    /// Seconds to wait for each reopened tab's client to start.
    #[arg(long, default_value_t = 30, hide = true)]
    start_timeout: u64,
    #[command(flatten)]
    profiles: Profiles,
}

/// Text shown on a terminal.
#[ext(StrExt)]
impl str {
    /// The text with control characters replaced by spaces, so it cannot move the cursor.
    fn printable(&self) -> String {
        self.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    }

    /// The text as one printable line of at most 120 characters.
    fn one_line(&self) -> String {
        let printable = self.printable();
        let joined = printable.split_whitespace().collect::<Vec<_>>().join(" ");
        joined.chars().take(120).collect()
    }
}

#[derive(Serialize)]
struct Link {
    item: String,
    role: String,
}

/// A saved conversation `tj recover` offers, with what TJ recorded about it.
#[derive(Serialize)]
struct Candidate {
    provider: &'static str,
    id: Uuid,
    cwd: PathBuf,
    title: String,
    updated_at: i64,
    directory_exists: bool,
    /// Its last TJ terminal stopped without recording its end, as after a shutdown.
    interrupted: bool,
    links: Vec<Link>,
}

impl Candidate {
    fn new(conversation: &Conversation, session: Option<&Session>, interrupted: bool) -> Self {
        let handle = conversation.handle();
        Self {
            provider: handle.host().as_str(),
            id: handle.native_id(),
            cwd: conversation.directory().to_path_buf(),
            title: conversation.title().to_owned(),
            updated_at: conversation.updated_at().timestamp(),
            directory_exists: conversation.directory().is_dir(),
            interrupted,
            links: session.map_or_else(Vec::new, |s| {
                s.links()
                    .iter()
                    .map(|link| Link {
                        item: link.item().to_string(),
                        role: link.role().as_str().to_owned(),
                    })
                    .collect()
            }),
        }
    }

    fn show(&self) {
        let when = DateTime::from_timestamp(self.updated_at, 0)
            .map(|t| t.format("%Y-%m-%d %H:%MZ").to_string())
            .unwrap_or_default();
        let title = self.title.one_line();
        let mut notes = String::new();
        if !self.directory_exists {
            notes.push_str(" [directory missing]");
        }
        if self.interrupted {
            notes.push_str(" [interrupted]");
        }
        if !self.links.is_empty() {
            let items: Vec<&str> = self.links.iter().map(|link| link.item.as_str()).collect();
            notes.push_str(" [");
            notes.push_str(&items.join(", "));
            notes.push(']');
        }
        println!(
            "{:<6} {}  {when}  {}\n  {}{notes}",
            self.provider,
            self.id,
            if title.is_empty() {
                "(untitled)"
            } else {
                &title
            },
            self.cwd.to_string_lossy().printable(),
        );
    }
}

/// How often to look for a reopened tab's launch.
const POLL: Duration = Duration::from_millis(200);

/// Why a session's tab stopped while open, as the end of a line, or nothing for a session whose
/// tab did not.
fn stopped(stop: Option<Stop>) -> String {
    stop.map_or_else(String::new, |stop| format!("  stopped while open: {stop}"))
}

/// What `tj recover` prints about one session.
#[ext(OutcomeExt)]
impl Outcome {
    /// The lines this outcome prints.
    fn lines(&self) -> Vec<String> {
        let who = format!("{}  {}", self.session, self.folder.display());
        let head = match (&self.result, self.changes.restored) {
            (Ok(()), false) => format!("Reopened       {who}{}", stopped(self.stop)),
            (Ok(()), true) => format!("Restored       {who}"),
            (Err(error), _) => format!("Not opened     {who}  {}", error.to_string_full()),
        };
        let mut lines = vec![head];
        // What was done to the folder holds, however its tab fared.
        if self.changes.restored {
            lines.push(
                "               its worktree was written again where Git still registers it, from its own index, on what it held; changes not staged before it was deleted are gone"
                    .to_owned(),
            );
        }
        if let Some(switched) = &self.changes.switched {
            lines.push(format!(
                "               its branch was {}; it holds {} now",
                switched.recorded,
                switched.now.as_deref().unwrap_or("a detached HEAD")
            ));
        }
        if self.changes.branch_not_recorded {
            lines.push(
                "               no branch was recorded for it, so its worktree was taken as it is"
                    .to_owned(),
            );
        }
        lines
    }
}

/// What `tj recover` prints about one project.
#[ext(ReportExt)]
impl Report {
    /// How many sessions were not opened, of how many the command tried. A session with nothing
    /// to resume is not a failure to open it, but one whose host could not be asked is.
    fn counts(&self) -> (usize, usize) {
        let unreadable = self
            .skipped
            .iter()
            .filter(|skipped| matches!(skipped.why, Skip::Unreadable(_)))
            .count();
        let failed = self
            .outcomes
            .iter()
            .filter(|o| o.result.as_ref().is_err_and(NotOpened::is_failure))
            .count()
            + unreadable;
        (failed, self.outcomes.len() + unreadable)
    }

    /// What to print about the project's sessions.
    fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.outcomes.iter().flat_map(OutcomeExt::lines).collect();
        for found in &self.stopped {
            lines.push(format!(
                "{}{}  {}{}",
                if found.stop.is_some() {
                    "Stopped        "
                } else {
                    "Found          "
                },
                found.session,
                found.folder.display(),
                stopped(found.stop)
            ));
        }
        for running in &self.running {
            lines.push(format!(
                "Already open   {}  {}",
                running.session,
                running.folder.display()
            ));
        }
        for skipped in &self.skipped {
            lines.push(format!(
                "Not opened     {}  {}  {}",
                skipped.session,
                skipped.folder.display(),
                skipped.why.to_string_full()
            ));
        }
        lines
    }
}

/// What a project is called above its lines.
fn heading(checkout: Option<&Path>) -> String {
    checkout.map_or_else(
        || "Other folders".to_owned(),
        |checkout| checkout.display().to_string(),
    )
}

/// What `tj recover` did in all, project by project.
struct Reopened {
    /// What to print, each project under its own heading.
    lines: Vec<String>,
    /// Sessions that were not opened, of how many it tried.
    failed: usize,
    tried: usize,
    /// Projects left to another run, or not visited.
    left: usize,
    /// Whether TJ was interrupted.
    interrupted: bool,
    /// Why the terminal can't be driven, when it can't.
    terminal: Option<CheckError>,
}

impl Reopened {
    fn new(projects: Vec<Project>) -> Self {
        let mut all = Self {
            lines: Vec::new(),
            failed: 0,
            tried: 0,
            left: 0,
            interrupted: false,
            terminal: None,
        };
        for Project { checkout, visit } in projects {
            let name = heading(checkout.as_deref());
            let lines = match visit {
                Visit::Done(report) => {
                    let (failed, tried) = report.counts();
                    all.failed += failed;
                    all.tried += tried;
                    all.interrupted |= report.interrupted;
                    let lines = report.lines();
                    if all.terminal.is_none() {
                        all.terminal = report.terminal;
                    }
                    lines
                }
                Visit::Locked(error) => {
                    all.left += 1;
                    vec![format!("Left to another run  {}", error.to_string_full())]
                }
                Visit::Interrupted => {
                    all.left += 1;
                    all.interrupted = true;
                    vec!["Not visited, TJ was interrupted first".to_owned()]
                }
            };
            if !lines.is_empty() {
                all.lines.push(name);
                all.lines
                    .extend(lines.into_iter().map(|line| format!("  {line}")));
            }
        }
        all
    }
}

/// The saved conversation of the session `text` names, as `tj recover <session>` resumes it:
/// by its ID, which a conversation the host saved and TJ never recorded has too, and else by its
/// name, among the sessions TJ recorded.
fn resolve(state: &Path, profiles: &Profiles, text: &str) -> Result<Conversation> {
    if let Ok(id) = Uuid::parse_str(text)
        && let Some(conversation) = profiles.locate(id)?
    {
        return Ok(conversation);
    }
    let mut store = Store::open(state, &Table)?;
    let sessions = store.sessions()?;
    match find(&sessions, text) {
        Ok(handle) => profiles.find(handle)?.with_context(|| {
            format!(
                "No saved {} conversation matches {}.",
                handle.host().provider(),
                handle.native_id()
            )
        }),
        Err(FindError::Several {
            name,
            sessions: ids,
        }) => {
            let mut lines = vec![format!(
                "{} sessions are named {name}. Reopen one by its ID:",
                ids.len()
            )];
            for id in &ids {
                if let Some(session) = sessions.iter().find(|session| session.id() == *id) {
                    lines.push(format!(
                        "  {:<6} {}  {}",
                        id.host().as_str(),
                        id.native_id(),
                        session.cwd().to_string_lossy().printable()
                    ));
                }
            }
            bail!("{}", lines.join("\n"))
        }
        Err(error @ FindError::NoMatch(_)) => Err(error.into()),
    }
}

/// `tj recover` and `tj recover --open`: reopen sessions in new tabs.
fn reopen(
    state: &Path,
    args: &Recover,
    launcher: &str,
    wait: Duration,
    directory: &Path,
) -> Result<()> {
    let mut store = Store::open(state, &Table)?;
    let form = if args.open {
        Form::Open
    } else {
        if args.listing.json {
            bail!("--json shapes a list: use it with --list or --search");
        }
        Form::Unfinished
    };
    let kitty = Kitty::from_environment();
    let places = Places::new(state);
    let patience = Patience {
        timeout: wait,
        poll: POLL,
    };
    let mut hosts = args.profiles.hosts()?;
    // Ctrl-C while it waits for the tabs still reports what was done: the folders written
    // again, the tabs opened and the sessions left alone.
    let interrupted = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&interrupted);
    ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst))
        .context("cannot handle Ctrl-C")?;
    let projects = Reopener::new(&mut store, &places, &kitty, &Table, &System, &mut hosts)
        .interruptible(&interrupted)
        .reopen(form, directory, launcher, patience)?;
    let done = Reopened::new(projects);
    for line in &done.lines {
        println!("{}", line.for_terminal());
    }
    if done.lines.is_empty() {
        match form {
            Form::Open => println!("No session here stopped while open."),
            Form::Unfinished => println!("No session here has unfinished work."),
        }
    }
    // What was found is shown first, so the sessions can be resumed by hand.
    if let Some(terminal) = done.terminal {
        return Err(terminal.into());
    }
    if done.interrupted {
        // The conventional status of a process that Ctrl-C ended.
        let _ = std::io::stdout().flush();
        std::process::exit(130);
    }
    if done.failed > 0 || done.left > 0 {
        bail!(
            "{} of {} sessions were not opened, and {} projects were left to other runs",
            done.failed,
            done.tried,
            done.left
        );
    }
    Ok(())
}

/// What `tj recover --list` shows of one recorded session.
#[derive(Serialize)]
struct Row {
    provider: &'static str,
    id: Uuid,
    title: String,
    cwd: PathBuf,
    /// How its tab last ended: the name of the ending its last started launch recorded, `open`
    /// while that launch runs, `lost` when it ended without one, and `none` when no launch started.
    tab: String,
    work: &'static str,
}

impl Row {
    fn new(session: &Session, launches: &[Launch]) -> Result<Self> {
        let handle = session.id();
        let mut tab = "none".to_owned();
        for launch in launches {
            // A launch that never started leaves the tab to the one before it.
            let Some(state) = launch.tab(&Table)? else {
                continue;
            };
            tab = match (launch.state(), state) {
                (LaunchState::Ended { ending, .. }, _) => ending.as_str().to_owned(),
                (_, Tab::Open) => "open".to_owned(),
                _ => "lost".to_owned(),
            };
            break;
        }
        Ok(Self {
            provider: handle.host().as_str(),
            id: handle.native_id(),
            title: session
                .title()
                .map_or_else(String::new, |title| title.as_str().to_owned()),
            cwd: session.cwd().to_path_buf(),
            tab,
            work: session.work().name(),
        })
    }

    fn show(&self) {
        let title = self.title.one_line();
        println!(
            "  {:<6} {}  {:<10}  {:<10}  {}\n    {}",
            self.provider,
            self.id,
            self.work,
            self.tab,
            if title.is_empty() {
                "(untitled)"
            } else {
                &title
            },
            self.cwd.to_string_lossy().printable(),
        );
    }
}

/// One project's sessions in `tj recover --list --json`.
#[derive(Serialize)]
struct Listed {
    /// A checkout of the repository, or `null` for the folders no repository holds.
    project: Option<PathBuf>,
    sessions: Vec<Row>,
}

/// `tj recover --list`: the sessions with unfinished work in `directory` and below, and all those
/// of a repository with a checkout there, by project. Nothing is reopened.
fn list(state: &Path, args: &Recover, directory: &Path) -> Result<()> {
    if args.limit == 0 {
        bail!("--limit must be positive");
    }
    let mut store = Store::open(state, &Table)?;
    let places = Places::new(state);
    let unfinished: Vec<Session> = store
        .sessions()?
        .into_iter()
        .filter(|session| Form::Unfinished.admits(session))
        .collect();
    let mut left = args.limit;
    let mut listed = Vec::new();
    for Group { place, mut items } in group(&places, unfinished, directory, |s| s) {
        items.sort_by_key(|session| std::cmp::Reverse(session.started_at()));
        items.truncate(left);
        left -= items.len();
        let mut rows = Vec::with_capacity(items.len());
        for session in &items {
            rows.push(Row::new(session, &store.launches_of(session.id())?)?);
        }
        if !rows.is_empty() {
            listed.push(Listed {
                project: place.checkout(),
                sessions: rows,
            });
        }
    }
    if args.listing.json {
        println!("{}", json!(listed));
    } else if listed.is_empty() {
        println!("No session here has unfinished work.");
    } else {
        for project in &listed {
            println!("{}", heading(project.project.as_deref()).for_terminal());
            for row in &project.sessions {
                row.show();
            }
        }
        println!("\nReopen one with: tj recover SESSION_ID");
    }
    Ok(())
}

/// `tj recover --search TEXT`: the saved conversations of Claude and Codex in `directory` and
/// below, and in a repository with a checkout there, that mention `text`.
fn search(state: &Path, args: &Recover, text: &str, directory: &Path) -> Result<()> {
    if args.limit == 0 {
        bail!("--limit must be positive");
    }
    // A blank phrase searches for nothing in particular, so it finds every conversation.
    let query = Query::parse(text).ok();
    let places = Places::new(state);
    // What each folder was asked about, since a repository takes a look at Git.
    let mut asked: HashMap<PathBuf, bool> = HashMap::new();
    let mut within = |conversation: &Conversation| {
        let folder = conversation.directory();
        if let Some(known) = asked.get(folder) {
            return *known;
        }
        let covered = places.is_under(folder, directory)
            || places.holding(folder).has_checkout_under(directory);
        asked.insert(folder.to_path_buf(), covered);
        covered
    };
    let mut conversations: Vec<Conversation> = args
        .profiles
        .claude()
        .conversations(query.as_ref())?
        .into_iter()
        .filter(|c| within(c))
        .collect();
    // Claude's results still help when Codex cannot answer.
    let codex = args.profiles.codex().and_then(|server| match server {
        Some(mut server) => Ok(Some(server.conversations(
            query.as_ref(),
            args.limit,
            &mut within,
        )?)),
        None => Ok(None),
    });
    match codex {
        Ok(Some(found)) => conversations.extend(found),
        Ok(None) => eprintln!("tj: Codex is not installed; searching Claude conversations only."),
        Err(error) => {
            eprintln!("tj: Codex history is unavailable ({error:#}); searching Claude only.");
        }
    }
    conversations.sort_by_key(|c| std::cmp::Reverse(c.updated_at()));
    conversations.truncate(args.limit);
    let mut store = Store::open(state, &Table)?;
    let recorded: HashMap<Handle, Session> = store
        .sessions()?
        .into_iter()
        .map(|session| (session.id(), session))
        .collect();
    let mut candidates = Vec::new();
    for conversation in &conversations {
        let session = recorded.get(&conversation.handle());
        let launch = match session.and_then(Session::launch) {
            Some(id) => store.launch(id)?,
            None => None,
        };
        let interrupted = match (session, &launch) {
            (Some(session), Some(launch)) => session.is_interrupted(launch, &Table)?,
            _ => false,
        };
        candidates.push(Candidate::new(conversation, session, interrupted));
    }
    if args.listing.json {
        println!("{}", json!(candidates));
    } else if candidates.is_empty() {
        println!("No matching Claude or Codex sessions.");
    } else {
        for candidate in &candidates {
            candidate.show();
        }
        println!("\nReopen one with: tj recover SESSION_ID");
    }
    Ok(())
}

pub(crate) fn run(state: &Path, args: &Recover, directory: &Path) -> Result<()> {
    if let Some(text) = &args.resolve {
        let conversation = resolve(state, &args.profiles, text)?;
        println!("{}", json!(Candidate::new(&conversation, None, false)));
        return Ok(());
    }
    if let Some(text) = &args.search {
        return search(state, args, text, directory);
    }
    if args.listing.list {
        return list(state, args, directory);
    }
    let launcher = args
        .launcher
        .as_deref()
        .expect("clap requires --launcher to reopen");
    reopen(
        state,
        args,
        launcher,
        Duration::from_secs(args.start_timeout),
        directory,
    )
}
