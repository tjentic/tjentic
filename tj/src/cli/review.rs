//! The `review` command: review a pull request's exact head, post the findings as a comment and
//! set the head's `review` status.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use clap::Args;
use tj_listener::{
    azure::{self, servers::Approvals},
    config,
    domain::{
        client::Client,
        forge::Repository,
        lane::Lane,
        plugin::{Name, Pin, Revision},
        review::{
            Procedure, Skill, Standards, Status,
            service::{self, ReviewError},
        },
        standards::Conventions,
    },
    escape::StrExt,
    github::{
        issues::Issues,
        pull::{self, Named, Pull, filing::Target},
    },
    headless::{Pass, claude::Claude},
    processes::Table,
    project,
    revisions::Tree,
    sqlite::Store,
    worktree::{Detached, Worktree},
};

/// A review is ordinary review, and the reviewed agent never picks its reviewer's model.
const LANE: Lane = Lane::L4;

#[derive(Args)]
pub(super) struct Review {
    /// The pull request: a number, #N, OWNER/REPO#N or its address
    #[arg(value_name = "PR")]
    pull_request: String,
    /// The client that reviews
    #[arg(long, value_parser = Client::parse)]
    host: Client,
    /// A plugin a session in this clone loads, as NAME=COMMIT=FOLDER. Until the Rust tj reads
    /// its own trees (core step 2h), the launcher passes each plugin it checked.
    #[arg(long = "plugin", value_name = "NAME=COMMIT=FOLDER", value_parser = parse_tree)]
    plugins: Vec<Tree>,
    /// How many seconds each pass may run
    #[arg(long, hide = true, default_value_t = 30 * 60)]
    pass_seconds: u64,
    /// TJ's configuration folder, holding the approved Azure DevOps servers in `azure.toml`
    /// for filing findings outside the change (`tj` passes it).
    #[arg(long)]
    config: PathBuf,
}

/// `name=commit=folder`: a plugin revision and where its tree is.
fn parse_tree(text: &str) -> Result<Tree> {
    let mut parts = text.splitn(3, '=');
    let (Some(name), Some(commit), Some(folder)) = (parts.next(), parts.next(), parts.next())
    else {
        bail!("expected NAME=COMMIT=FOLDER");
    };
    let revision = Revision::new(Name::parse(name)?, Pin::parse(commit)?);
    Ok(Tree::new(revision, &PathBuf::from(folder)))
}

impl Review {
    /// Reviews the pull request. Anything that stops the review exits 2, as a review that
    /// didn't finish does, so 1 always means a finding blocks the merge.
    pub(super) fn run(&self, state: Option<&Path>, credential: azure::Credential) -> ExitCode {
        self.review(state, credential).unwrap_or_else(|error| {
            // A failed write is ignored, because nothing is left to report it to.
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                format!("{error:#}").for_terminal()
            );
            ExitCode::from(Status::Error.exit_code())
        })
    }

    fn review(&self, state: Option<&Path>, credential: azure::Credential) -> Result<ExitCode> {
        if self.host == Client::Codex {
            bail!(
                "tj review can't review with Codex yet: its read-only sandbox can read every file \
                 on this machine, your credentials included. Pass --host claude."
            );
        }
        let interrupted = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&interrupted);
        ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst))
            .context("cannot handle Ctrl-C")?;
        let directory = std::env::current_dir().context("cannot read the current directory")?;
        let clone = Worktree::discover(&directory)
            .with_context(|| format!("{} is not in a Git clone", directory.display()))?;
        let named = Named::parse(&self.pull_request)?;
        let pull = Pull::read(&named, clone.root(), &interrupted)?;
        let state = state.context("--state is required for tj review")?;
        let scratch = Scratch::make(&interrupted)?;
        let (candidate, checkout) = Detached::fetch(
            &pull.clone_url(),
            pull.reference(),
            pull.base_head(),
            pull.head(),
            &scratch.path().join("checkout"),
            &interrupted,
        )?;
        // After the fetch, so the checkout's folder exists in both spellings, as written and
        // with links resolved.
        let mut pull = pull
            .hiding(checkout.root(), pull::CHECKOUT)
            .hiding(scratch.path(), "<review folder>");
        if let Some(home) = std::env::home_dir() {
            pull = pull.hiding(&home, "~");
        }
        let change = checkout
            .change(&candidate)
            .context("cannot list the paths the pull request changes")?;
        let change = checkout.render(&candidate, change)?;
        // An empty range would pass with nothing reviewed, and its status would mark a head
        // another pull request may share.
        ensure!(
            !change.is_empty(),
            "pull request {} changes nothing against its base branch's tip {}: there is \
             nothing to review",
            pull.reference(),
            pull.base_head().as_str()
        );
        let procedures = project::review::procedures(checkout.repository(), pull.base_head())?;
        // Where findings outside the change go, and TJ's record of what it files there, which
        // the item service needs. Nowhere doesn't stop the review.
        let (target, requests) = match Store::open(state, &Table) {
            Ok(store) => (
                self.backlog(checkout.repository(), &pull, credential, &interrupted),
                Some(store),
            ),
            Err(error) => (
                Target::unavailable("TJ's state can't record what it files", Some(&error)),
                None,
            ),
        };
        let standards = self.standards(procedures.for_change(&change))?;
        let ladder = config::File::locate(
            std::env::var_os(config::File::VARIABLE),
            std::env::home_dir(),
        )?
        .ladder()?;
        let setting = ladder.setting(LANE, self.host);
        if interrupted.load(Ordering::SeqCst) {
            bail!("the review was interrupted before it started");
        }
        let backlog = pull.filing(
            target,
            requests,
            state.join("review-filing.lock"),
            Utc::now,
            Arc::clone(&interrupted),
        );
        let pass = Pass::new(
            checkout.root(),
            scratch.path(),
            Duration::from_secs(self.pass_seconds),
            interrupted,
        );
        let passes = Claude::new(
            pass,
            setting.family().to_string(),
            setting.effort().clone(),
            LANE,
        )?;
        let concluded = service::review(
            &pull, &passes, &checkout, &backlog, &candidate, &change, &standards,
        );
        // Even when posting failed, since only the terminal says why filing stopped.
        if let Some(detail) = backlog.detail() {
            let _ = writeln!(
                std::io::stderr().lock(),
                "tj review filed no more findings outside the change: {}",
                detail.for_terminal()
            );
        }
        let places = backlog.places();
        if concluded.is_err() && !places.is_empty() {
            let _ = writeln!(
                std::io::stderr().lock(),
                "tj review filed or linked, for findings outside the change: {}",
                places.join(", ").for_terminal()
            );
        }
        // The comment didn't reach GitHub, so the terminal is the only place left for its
        // findings.
        if let Err(ReviewError::Finish(error)) = &concluded
            && let Some(report) = error.report()
        {
            let _ = writeln!(
                std::io::stderr().lock(),
                "tj review could not post its comment, which said:\n\n{}\n",
                report.for_terminal()
            );
        }
        let concluded = concluded?;
        // The checkout goes before its folder.
        drop(checkout);
        drop(scratch);
        // The status is set, so the exit code is its; a closed output can't change that.
        let _ = writeln!(
            std::io::stdout().lock(),
            "{}\n{}",
            concluded.verdict.for_terminal(),
            concluded.comment.for_terminal()
        );
        if let Some(now) = pull.moved_on(candidate.head()) {
            let _ = writeln!(
                std::io::stdout().lock(),
                "The pull request moved on to {} during the review. This status is for {} \
                 only: the new head needs a new review.",
                now.as_str(),
                candidate.head().as_str()
            );
        }
        Ok(ExitCode::from(concluded.status.exit_code()))
    }

    /// The tracker `repository` selects at `pull`'s base, as `tj item create` would use it, or
    /// `pull`'s own repository when it selects none. The base, so the pull request can't choose
    /// where its findings go. Where TJ can't file, the review goes on and files nothing, so the
    /// pull request that repairs the selection can be reviewed and pass.
    fn backlog(
        &self,
        repository: &Worktree,
        pull: &Pull,
        credential: azure::Credential,
        interrupted: &Arc<AtomicBool>,
    ) -> Target {
        let selection = format!("{} on the base branch", project::FILE);
        let destination = match project::Destination::select_at(repository, pull.base_head(), None)
        {
            Ok(destination) => destination,
            Err(project::SelectError::Missing { .. }) => {
                return issues(
                    pull.repository(),
                    &format!(", and {selection} selects no tracker"),
                    interrupted,
                );
            }
            Err(project::SelectError::Ambiguous { names }) => {
                return Target::unavailable(
                    format!(
                        "{selection} lists several trackers ({}) and no default: name one as \
                         its default",
                        names.join(", ")
                    ),
                    None,
                );
            }
            Err(error) => {
                return Target::unavailable(
                    format!("{selection} selects no tracker TJ can use"),
                    Some(&error),
                );
            }
        };
        if let project::Tracker::GitHub { repository } = &destination.tracker {
            return issues(repository, "", interrupted);
        }
        match super::items::adapter(
            destination.tracker,
            credential,
            &Approvals::new(&self.config),
        ) {
            Ok(tracker) => Target::Tracker(tracker),
            Err(error) => Target::unavailable(
                format!("TJ can't use the tracker {selection} selects from this machine"),
                Some(error.as_ref()),
            ),
        }
    }

    /// The selected plugins, their conventions and the procedure `skill` names.
    fn standards(&self, skill: Option<&Skill>) -> Result<Standards> {
        let mut trees: Vec<&Tree> = self.plugins.iter().collect();
        trees.sort_by(|left, right| {
            left.revision()
                .plugin()
                .as_str()
                .cmp(right.revision().plugin().as_str())
        });
        // Until the core reads its own trees (step 2h), the launcher passes plugins by name
        // alone, so two marketplaces' plugins of one name can't be told apart.
        if let Some(pair) = trees
            .windows(2)
            .find(|pair| pair[0].revision().plugin() == pair[1].revision().plugin())
        {
            bail!(
                "this clone selects two plugins named {}, from different marketplaces; tj \
                 review can't tell their conventions apart yet",
                pair[0].revision().plugin()
            );
        }
        let mut conventions = Vec::new();
        for tree in &trees {
            conventions.extend(tree.conventions()?);
        }
        let procedure = skill
            .map(|skill| {
                let Some(tree) = trees
                    .iter()
                    .find(|tree| tree.revision().plugin() == skill.plugin())
                else {
                    bail!(
                        "{} names the review procedure {skill}, but this repository doesn't select the {} plugin",
                        project::review::FILE,
                        skill.plugin()
                    );
                };
                let text = tree.task(skill.name()).with_context(|| {
                    format!(
                        "{} names the review procedure {skill}",
                        project::review::FILE
                    )
                })?;
                Ok(Procedure::new(skill.clone(), text))
            })
            .transpose()?;
        Ok(Standards::new(
            trees.iter().map(|tree| tree.revision().clone()).collect(),
            Conventions::new(conventions),
            procedure,
        ))
    }
}

/// The file a review holds locked in its folder while it runs, and in the folder of all reviews
/// while it removes ended reviews' folders and makes its own.
const LOCK: &str = "lock";

/// This review's folder, for its checkout, files and TJ state, removed when dropped. It is in
/// the user's cache, since a checkout can be large. It holds a locked file while the review
/// runs, so a later review can tell a folder that a killed review left behind.
struct Scratch {
    /// Closed before the folder is removed, which Windows needs.
    _lock: fs::File,
    folder: tempfile::TempDir,
}

impl Scratch {
    /// A new folder, after removing each one an ended review left. Waiting for another review
    /// to make its folder ends once `interrupted` is set.
    fn make(interrupted: &AtomicBool) -> Result<Self> {
        let reviews = dirs::cache_dir()
            .context("cannot find your cache folder")?
            .join("tjentic")
            .join("reviews");
        fs::create_dir_all(&reviews)
            .with_context(|| format!("cannot make {}", reviews.display()))?;
        // One review at a time clears and makes its folder, so none removes a folder another
        // has made but not yet locked.
        let all = reviews.join(LOCK);
        let claim =
            fs::File::create(&all).with_context(|| format!("cannot make {}", all.display()))?;
        loop {
            match claim.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) => {
                    if interrupted.load(Ordering::SeqCst) {
                        bail!("the review was interrupted before it started");
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(fs::TryLockError::Error(error)) => {
                    return Err(error).with_context(|| format!("cannot lock {}", all.display()));
                }
            }
        }
        Self::clear(&reviews, interrupted);
        if interrupted.load(Ordering::SeqCst) {
            bail!("the review was interrupted before it started");
        }
        let folder = tempfile::Builder::new()
            .prefix("")
            .tempdir_in(&reviews)
            .with_context(|| format!("cannot make a folder in {}", reviews.display()))?;
        let lock = fs::File::create(folder.path().join(LOCK))
            .and_then(|lock| lock.lock().map(|()| lock))
            .context("cannot lock the review's folder")?;
        fs::create_dir(folder.path().join("state"))
            .context("cannot make the review's state folder")?;
        Ok(Self {
            _lock: lock,
            folder,
        })
    }

    /// Remove each folder in `reviews` whose lock no review holds. One without a lock file is
    /// left, since a review by an older TJ may be using it. A folder that can't be removed is
    /// left for the next review.
    /// The lock file goes last, so a folder only partly removed is still taken for an ended
    /// review's. Removing stops once `interrupted` is set.
    fn clear(reviews: &Path, interrupted: &AtomicBool) {
        let Ok(entries) = fs::read_dir(reviews) else {
            return;
        };
        for folder in entries.flatten().map(|entry| entry.path()) {
            if interrupted.load(Ordering::SeqCst) {
                return;
            }
            let lock = folder.join(LOCK);
            let Ok(held) = fs::File::open(&lock) else {
                continue;
            };
            if held.try_lock().is_err() {
                continue;
            }
            drop(held);
            let Ok(contents) = fs::read_dir(&folder) else {
                continue;
            };
            for entry in contents.flatten().map(|entry| entry.path()) {
                if entry != lock {
                    let _ = fs::remove_dir_all(&entry).or_else(|_| fs::remove_file(&entry));
                }
            }
            let _ = fs::remove_file(&lock).and_then(|()| fs::remove_dir(&folder));
        }
    }

    fn path(&self) -> &Path {
        self.folder.path()
    }
}

/// The issues of `repository`, whose requests stop once `interrupted` is set, or nowhere when it
/// has Issues turned off, saying so with `more`.
fn issues(repository: &Repository, more: &str, interrupted: &Arc<AtomicBool>) -> Target {
    Target::Issues {
        issues: Issues::new(repository.clone()).stopped_by(Arc::clone(interrupted)),
        more: more.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use tj_listener::domain::forge::Oid;

    use super::*;

    #[test]
    fn a_plugin_is_a_name_a_commit_and_a_folder() {
        let commit = "a".repeat(40);
        let tree = parse_tree(&format!("dev={commit}=/x/y=z")).unwrap();
        assert_eq!(tree.revision().plugin().as_str(), "dev");
        assert_eq!(
            tree.revision().pin().commit(),
            &Oid::parse(&commit).unwrap()
        );
        for text in [
            "dev",
            &format!("dev={commit}"),
            "dev=abc=/x",
            &format!("Dev={commit}=/x"),
        ] {
            assert!(parse_tree(text).is_err(), "{text}");
        }
    }
}
