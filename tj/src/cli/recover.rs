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
        Handle, Recovery, Session,
        service::{NotOpened, Outcome, Patience, Reopener, Report, Skip},
    },
    escape::StrExt as _,
    history::{Conversation, Query},
    processes::Table,
    sqlite::Store,
    terminal::Kitty,
    workspace::Workspace,
    worktree::repository::{DiscoverError, Repository},
};
use uuid::Uuid;

use super::sessions::Profiles;

/// The options that list conversations. None of them reopens a session.
#[derive(Args)]
struct Listing {
    /// Search every project instead of the current one.
    #[arg(long)]
    all: bool,
    /// Print structured results.
    #[arg(long)]
    json: bool,
    /// List this project's conversations, which is also what the command does with no option
    /// that reopens sessions.
    #[arg(long, conflicts_with_all = ["open", "resolve"])]
    list: bool,
}

#[derive(Args)]
pub(crate) struct Recover {
    /// Text from the conversation.
    query: Option<String>,
    #[arg(long, default_value_t = 20)]
    limit: usize,
    #[command(flatten)]
    listing: Listing,
    /// Print the saved conversation with this exact id as JSON.
    #[arg(long, conflicts_with_all = ["query", "all", "json", "open"])]
    resolve: Option<Uuid>,
    /// Reopen every session of this repository whose tab stopped while open, as at a shutdown,
    /// a crash or a terminal that quit, each in a tab of the current Kitty window.
    #[arg(long, conflicts_with_all = ["query", "all", "json", "list"])]
    open: bool,
    /// The installed `tj`, which each reopened tab runs to resume its session.
    #[arg(long, requires = "open", required_if_eq("open", "true"))]
    launcher: Option<String>,
    /// Seconds to wait for each reopened tab's client to start.
    #[arg(long, requires = "open", default_value_t = 30, hide = true)]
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
        let title = self.title.printable();
        let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title: String = title.chars().take(120).collect();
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

/// What `tj recover --open` prints about one session.
#[ext(OutcomeExt)]
impl Outcome {
    /// The lines this outcome prints.
    fn lines(&self) -> Vec<String> {
        let who = format!("{}  {}", self.session, self.folder.display());
        let head = match (&self.result, self.changes.restored) {
            (Ok(()), false) => format!("Reopened       {who}  stopped while open: {}", self.stop),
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

/// What `tj recover --open` prints in all.
#[ext(ReportExt)]
impl Report {
    /// How many sessions were not opened, of how many the command tried. A session with nothing
    /// to resume is not a failure to open it, but one whose host could not be asked is.
    fn counts(&self) -> (usize, usize) {
        let unreadable = self
            .skipped
            .iter()
            .filter(|skipped| matches!(skipped.why, Skip::Unreadable(_) | Skip::Folder(_)))
            .count();
        let failed = self
            .outcomes
            .iter()
            .filter(|o| o.result.as_ref().is_err_and(NotOpened::is_failure))
            .count()
            + unreadable;
        (failed, self.outcomes.len() + unreadable)
    }

    /// What to print, and how many sessions were not opened.
    fn lines(&self) -> (Vec<String>, usize) {
        let mut lines: Vec<String> = self.outcomes.iter().flat_map(OutcomeExt::lines).collect();
        for stopped in &self.stopped {
            lines.push(format!(
                "Stopped        {}  {}  stopped while open: {}",
                stopped.session,
                stopped.folder.display(),
                stopped.stop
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
        if self.outcomes.is_empty()
            && self.stopped.is_empty()
            && self.skipped.is_empty()
            && self.running.is_empty()
        {
            lines.push("No session of this repository stopped while open.".to_owned());
        }
        for other in &self.elsewhere {
            lines.push(format!(
                "{} {} in {} may also reopen: run `tj recover --open` there.",
                other.sessions,
                if other.sessions == 1 {
                    "session"
                } else {
                    "sessions"
                },
                other.repository.display()
            ));
        }
        let (failed, _) = self.counts();
        (lines, failed)
    }
}

/// `tj recover --open`: reopen the repository's sessions whose tab stopped while open.
fn reopen(
    state: &Path,
    profiles: &Profiles,
    launcher: &str,
    wait: Duration,
    directory: &Path,
) -> Result<()> {
    // Ctrl-C, a terminate or a hangup asks it to stop, and it says what it knew: set before
    // anything that can wait, so one that comes while it waits for a lock or the database is
    // not lost.
    let interrupted = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&interrupted);
    ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst))
        .context("cannot handle Ctrl-C")?;
    let stop_if_asked = || {
        if interrupted.load(Ordering::SeqCst) {
            // The conventional status of a process that Ctrl-C ended.
            let _ = std::io::stdout().flush();
            std::process::exit(130);
        }
    };
    let repository = match Repository::discover(directory) {
        Ok(repository) => repository,
        Err(DiscoverError::Outside(_)) => bail!(
            "{} is not in a Git repository; `tj recover` lists this project's conversations",
            directory.display()
        ),
        Err(error) => return Err(error.into()),
    };
    // Two runs would write the same folders and open the same sessions twice.
    stop_if_asked();
    let _lock = repository.lock_open()?;
    stop_if_asked();
    let mut store = Store::open(state, &Table)?;
    stop_if_asked();
    let kitty = Kitty::from_environment();
    let patience = Patience {
        timeout: wait,
        poll: POLL,
    };
    let mut hosts = profiles.hosts()?;
    // Ctrl-C from here on still reports what was done: the folders written again, the tabs
    // opened and the sessions left alone.
    let report = Reopener::new(&mut store, &repository, &kitty, &Table, &System, &mut hosts)
        .interruptible(&interrupted)
        .reopen(Recovery::Open, launcher, patience)?;
    let (lines, failed) = report.lines();
    for line in lines {
        println!("{}", line.for_terminal());
    }
    if report.interrupted {
        stop_if_asked();
    }
    // What was found is shown first, so the sessions can be resumed by hand.
    if let Some(terminal) = report.terminal {
        return Err(terminal.into());
    }
    if failed > 0 {
        bail!("{failed} of {} sessions were not opened", report.counts().1);
    }
    Ok(())
}

pub(crate) fn run(state: &Path, args: &Recover, directory: &Path) -> Result<()> {
    if args.open {
        let launcher = args
            .launcher
            .as_deref()
            .expect("clap requires --launcher with --open");
        return reopen(
            state,
            &args.profiles,
            launcher,
            Duration::from_secs(args.start_timeout),
            directory,
        );
    }
    if let Some(id) = args.resolve {
        let conversation = args.profiles.resolve(id)?;
        println!("{}", json!(Candidate::new(&conversation, None, false)));
        return Ok(());
    }
    if args.limit == 0 {
        bail!("--limit must be positive");
    }
    // A blank phrase searches for nothing in particular, so it lists every conversation.
    let query = args
        .query
        .as_deref()
        .and_then(|text| Query::parse(text).ok());
    let scope = if args.listing.all {
        None
    } else {
        Some(Workspace::discover(directory)?)
    };
    let within = |conversation: &Conversation| {
        scope
            .as_ref()
            .is_none_or(|w| w.contains(conversation.directory()))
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
            within,
        )?)),
        None => Ok(None),
    });
    match codex {
        Ok(Some(found)) => conversations.extend(found),
        Ok(None) => eprintln!("tj: Codex is not installed; listing Claude conversations only."),
        Err(error) => {
            eprintln!("tj: Codex history is unavailable ({error:#}); listing Claude only.");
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
        println!("\nResume one with: tj recover --resume SESSION_ID");
    }
    Ok(())
}
