//! The `review` command: review a pull request's exact head, post the findings as a comment and
//! set the head's `review` status.

use std::{
    fs,
    io::Write,
    path::Path,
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
use tj::{
    azure::{self, servers::Approvals},
    config,
    domain::{
        client::Client,
        forge::Repository,
        plugin::{self, Identity, Selection},
        review::{
            Part, Procedure, Procedures, Skill, Standards, Status,
            record::{Cap, Ledger, Next, Record, Settled},
            service::{self, Concluded, Ports, ReviewError},
            subject::Subjects,
        },
        standards::Conventions,
    },
    escape::StrExt,
    folders,
    github::{
        issues::Issues,
        pull::{
            self, Named, Pull,
            filing::{Filing, Target},
        },
    },
    headless::{
        Pass,
        claude::{self, Claude},
    },
    project::{self, selection::Checkout},
    revisions::Tree,
    sqlite::Store,
    worktree::{Detached, Worktree},
};

use super::{
    Invocation,
    plugins::{self, GitHubApi, Upstream},
};

#[derive(Args)]
pub(super) struct Review {
    /// The pull request: a number, #N, OWNER/REPO#N or its address
    #[arg(value_name = "PR")]
    pull_request: String,
    /// The client that reviews, which only a plain shell must name. Claude reviews, from
    /// either client's session, until Codex can be confined to the checkout.
    #[arg(long, value_parser = Client::parse)]
    host: Option<Client>,
    /// How many seconds each pass may run
    #[arg(long, hide = true, default_value_t = 30 * 60)]
    pass_seconds: u64,
    #[command(flatten)]
    api: GitHubApi,
}

impl Review {
    /// The exit code of a review that didn't finish.
    pub(super) fn unfinished() -> ExitCode {
        ExitCode::from(Status::Error.exit_code())
    }

    /// Reviews the pull request. Anything that stops the review exits 2, as a review that
    /// didn't finish does, so 1 always means a finding blocks the merge.
    pub(super) fn run(&self, invocation: &Invocation, credential: azure::Credential) -> ExitCode {
        self.review(invocation, credential).unwrap_or_else(|error| {
            // A failed write is ignored, because nothing is left to report it to.
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                format!("tj: {error:#}").for_terminal()
            );
            Self::unfinished()
        })
    }

    fn review(&self, invocation: &Invocation, credential: azure::Credential) -> Result<ExitCode> {
        match (self.host, invocation.caller.client()) {
            (Some(Client::Codex), _) => bail!(
                "tj review can't review with Codex yet: its read-only sandbox can read every file \
                 on this machine, your credentials included. Pass --host claude."
            ),
            (None, None) => bail!(
                "no client's session runs tj, so pass --host claude to name the client that \
                 reviews"
            ),
            (Some(Client::Claude), _) | (None, Some(_)) => {}
        }
        let interrupted = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&interrupted);
        ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst))
            .context("cannot handle Ctrl-C")?;
        let directory = invocation.directory()?;
        let clone = Worktree::discover(directory)
            .with_context(|| format!("{} is not in a Git clone", directory.display()))?;
        let named = Named::parse(&self.pull_request)?;
        let pull = Pull::read(&named, clone.root(), &interrupted)?;
        let state = invocation.folders.state()?;
        // One review of a pull request at a time on this machine, from reading its record to
        // posting the next.
        let (_turn, waited) = turn(state, &pull, &interrupted)?;
        // The head and the base branch may have moved while another review ran.
        let pull = if waited {
            Pull::read(&named, clone.root(), &interrupted)?
        } else {
            pull
        };
        let (posted, skipped) = pull
            .newest()
            .context("cannot read the review record on the pull request")?;
        let scratch = Scratch::make(invocation.folders.cache()?, &interrupted)?;
        let home = std::env::home_dir();
        // The checkout's folder before the review's, which holds it.
        let hide = |pull: Pull| {
            let pull = pull.hiding(scratch.path(), "<review folder>");
            match &home {
                Some(home) => pull.hiding(home, "~"),
                None => pull,
            }
        };
        let (candidate, checkout) = Detached::fetch(
            &pull.clone_url(),
            pull.reference(),
            pull.base(),
            pull.head(),
            &scratch.path().join("checkout"),
            Path::new(claude::DIFF),
            &interrupted,
        )?;
        // After the fetch, so the checkout's folder exists in both spellings, as written and
        // with links resolved.
        let pull = hide(pull.hiding(checkout.root(), pull::CHECKOUT));
        // Where findings are filed, and TJ's record of what it files there, which the item
        // service needs. Nowhere doesn't stop the review.
        let (target, requests) = match Store::open(state) {
            Ok(store) => (
                Self::backlog(
                    checkout.repository(),
                    &pull,
                    credential,
                    invocation.folders.config(),
                    &interrupted,
                ),
                Some(store),
            ),
            Err(error) => (
                Target::unavailable("TJ's state can't record what it files", Some(&error)),
                None,
            ),
        };
        let backlog = pull.filing(
            target,
            requests,
            state.join("review-filing.lock"),
            Utc::now,
            Arc::clone(&interrupted),
        );
        // The boxes ticked come first, whether or not anything new was pushed.
        let mut ledger = match posted {
            Some(posted) => service::decide(&backlog, posted),
            None => Ledger::first(
                Record::new(pull.number(), Cap::default(), &candidate),
                skipped,
            ),
        };
        // A stop while a ticked finding was filed posts nothing, so the boxes stay ticked for
        // the next run, which finds an item filed before the stop by its marker.
        if interrupted.load(Ordering::SeqCst) {
            bail!("the review was interrupted while it applied the boxes ticked");
        }
        // A fetch first even with nothing ticked: "nothing new" needs the merge base too.
        let settled = match ledger.next(&candidate) {
            Next::Wait => Some(Settled::Wait),
            Next::Again => Some(Settled::Again),
            Next::Recount => Some(Settled::Recount),
            Next::Proceed => None,
        };
        if let Some(settled) = settled {
            let concluded = if settled == Settled::Recount {
                service::conclude(&pull, &backlog, settled, &mut ledger, candidate.head())
            } else {
                service::restate(&pull, settled, &ledger, candidate.head())
            };
            return Ok(report(concluded, Some(&backlog), &pull, candidate.head()));
        }
        let mut candidate = candidate;
        if ledger.record().round() > 0 {
            match checkout.since(ledger.record(), &candidate, Path::new(claude::SINCE_DIFF))? {
                Some(since) if since.is_empty() => {
                    ledger.carry(&candidate);
                    let concluded = service::conclude(
                        &pull,
                        &backlog,
                        Settled::Carry,
                        &mut ledger,
                        candidate.head(),
                    );
                    return Ok(report(concluded, Some(&backlog), &pull, candidate.head()));
                }
                Some(since) => candidate = candidate.with_since(since),
                None => {}
            }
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
        // The base's, so the pull request can't choose its own review.
        let settings = project::review::settings(checkout.repository(), pull.base_head())?;
        let subjects = change.subjects(&settings.critical);
        let lead = subjects
            .lead()
            .context("the pull request's change has no paths to review")?;
        let selection = Checkout::new(clone.clone())
            .proposed(
                checkout.repository(),
                pull.base_head(),
                candidate.merge_base(),
                candidate.head(),
            )
            .context("can't read which plugins this review applies")?;
        let upstream = self.api.upstream(&interrupted)?;
        let plugins = Plugins::hold(selection, state, &upstream, &interrupted)?;
        let standards = plugins.standards(&subjects, &settings.procedures)?;
        // The subjects choose the lane, so the reviewed agent never picks its reviewer's model.
        let lane = lead.lane();
        let ladder = config::File::new(invocation.folders.config()?).ladder()?;
        let setting = ladder.setting(lane, Client::Claude);
        if interrupted.load(Ordering::SeqCst) {
            bail!("the review was interrupted before it started");
        }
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
            lane,
        )?;
        let concluded = service::review(
            &Ports {
                forge: &pull,
                passes: &passes,
                checkout: &checkout,
                backlog: &backlog,
            },
            &candidate,
            &change,
            &standards,
            ledger,
        );
        let code = report(concluded, Some(&backlog), &pull, candidate.head());
        // The checkout goes before its folder.
        drop(checkout);
        drop(scratch);
        Ok(code)
    }

    /// The tracker `repository` selects at `pull`'s base, as `tj item create` would use it, or
    /// `pull`'s own repository when it selects none. The base, so the pull request can't choose
    /// where its findings go. Where TJ can't file, the review goes on and files nothing, so the
    /// pull request that repairs the selection can be reviewed and pass.
    fn backlog(
        repository: &Worktree,
        pull: &Pull,
        credential: azure::Credential,
        settings: Result<&Path, folders::UnknownError>,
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
        let config = match settings {
            Ok(config) => config,
            Err(error) => return Target::unavailable(error.to_string(), None),
        };
        match super::items::adapter(destination.tracker, credential, &Approvals::new(config)) {
            Ok(tracker) => Target::Tracker(tracker),
            Err(error) => Target::unavailable(
                format!("TJ can't use the tracker {selection} selects from this machine"),
                Some(error.as_ref()),
            ),
        }
    }
}

/// The plugins the review applies, each as TJ's own copy at its pin, and the selected plugins
/// of other marketplaces, which the review names as not reviewed against.
struct Plugins {
    trees: Vec<Tree>,
    others: Vec<Identity>,
}

impl Plugins {
    /// `selection`, with the plugins TJ requires and everything each needs, held at its pin
    /// in TJ's copies under `state`, through `upstream`, until the review ends. Refused, before
    /// any status, when the marketplace can't be read, doesn't list a plugin, or a copy can't
    /// be made to hold exactly its pin's files: the review would miss their conventions.
    fn hold(
        selection: Selection,
        state: &Path,
        upstream: &Upstream,
        interrupted: &AtomicBool,
    ) -> Result<Self> {
        let mut others: Vec<Identity> = selection
            .others()
            .map(|(identity, _)| identity.clone())
            .collect();
        others.sort();
        others.dedup();
        let prepared = plugins::prepare(selection, state, upstream, interrupted)
            .context("can't hold the plugins this review applies at their pins")?;
        if let Some(stale) = &prepared.stale {
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                format!(
                    "tj review used the tjentic marketplace at {}, as TJ last read it: {stale}",
                    prepared.commit.as_str()
                )
                .for_terminal()
            );
        }
        let trees = prepared
            .replicas
            .iter()
            .map(|replica| Tree::new(replica.revision().clone(), replica.folder()))
            .collect();
        Ok(Self { trees, others })
    }

    /// The plugins' conventions, and each of `subjects` with the procedure `procedures` gives
    /// it, read from its plugin's copy.
    fn standards(self, subjects: &Subjects, procedures: &Procedures) -> Result<Standards> {
        let Self { trees, others } = self;
        let mut conventions = Vec::new();
        for tree in &trees {
            conventions.extend(tree.conventions()?);
        }
        let mut parts = Vec::new();
        for (subject, paths) in subjects.iter() {
            let procedure = procedures
                .of(subject)
                .map(|skill| Self::procedure(&trees, &others, skill))
                .transpose()
                .with_context(|| {
                    format!(
                        "{}'s [review] table names the procedure for its {subject}",
                        project::review::FILE
                    )
                })?;
            parts.push(Part::new(subject, paths.to_vec(), procedure));
        }
        Ok(Standards::new(
            trees.iter().map(|tree| tree.revision().clone()).collect(),
            Conventions::new(conventions),
            parts,
        )
        .with_skipped(others))
    }

    /// The task `skill` names, from its plugin's copy, which the review must apply.
    fn procedure(trees: &[Tree], others: &[Identity], skill: &Skill) -> Result<Procedure> {
        let revision =
            plugin::service::applied(trees.iter().map(Tree::revision), others, skill.plugin())
                .with_context(|| format!("TJ can't apply {skill}"))?;
        let tree = trees
            .iter()
            .find(|tree| tree.revision() == revision)
            .expect("the revision is one of the trees'");
        let text = tree
            .task(skill.name())
            .with_context(|| format!("{skill} can't be read"))?;
        Ok(Procedure::new(skill.clone(), text))
    }
}

/// The file a review holds locked in its folder while it runs, and in the folder of all reviews
/// while it removes ended reviews' folders and makes its own.
const LOCK: &str = "lock";

/// This review's folder, for its checkout, files and TJ state, removed when dropped. It is in
/// TJ's cache folder, since a checkout can be large. It holds a locked file while the review
/// runs, so a later review can tell a folder that a killed review left behind.
struct Scratch {
    /// Closed before the folder is removed, which Windows needs.
    _lock: fs::File,
    folder: tempfile::TempDir,
}

impl Scratch {
    /// A new folder in `cache`, TJ's cache folder, after removing each one an ended review
    /// left. Waiting for another review to make its folder ends once `interrupted` is set.
    fn make(cache: &Path, interrupted: &AtomicBool) -> Result<Self> {
        let reviews = cache.join("reviews");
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

/// Say on the terminal how a run at `head` ended, and what only the terminal may hear: why
/// `backlog`, when it filed, stopped, and a comment `pull` couldn't post. The exit code is the
/// status's.
fn report<R: tj::domain::item::ports::Requests>(
    concluded: Result<Concluded, ReviewError>,
    backlog: Option<&Filing<'_, R>>,
    pull: &Pull,
    head: &tj::domain::forge::Oid,
) -> ExitCode {
    let mut stderr = std::io::stderr().lock();
    if let Some(backlog) = backlog {
        // Even when posting failed, since only the terminal says why filing stopped.
        if let Some(detail) = backlog.detail() {
            let _ = writeln!(
                stderr,
                "tj review filed no more findings outside the change or ticked to file: {}",
                detail.for_terminal()
            );
        }
        let places = backlog.places();
        if concluded.is_err() && !places.is_empty() {
            let _ = writeln!(
                stderr,
                "tj review filed or linked, for findings outside the change or ticked to file: {}",
                places.join(", ").for_terminal()
            );
        }
    }
    // The comment didn't reach GitHub, so the terminal is the only place left for its
    // findings.
    if let Err(ReviewError::Finish { source, .. }) = &concluded
        && let Some(report) = source.report()
    {
        let _ = writeln!(
            stderr,
            "tj review could not post its comment, which said:\n\n{}\n",
            report.for_terminal()
        );
    }
    // Even when posting failed, since only the terminal says what the client said.
    let unfinished = match &concluded {
        Ok(concluded) => concluded.cause.as_deref(),
        Err(error) => error.unfinished(),
    };
    if let Some(cause) = unfinished {
        let _ = writeln!(stderr, "tj review did not finish: {}", cause.for_terminal());
    }
    let concluded = match concluded {
        Ok(concluded) => concluded,
        Err(error) => {
            let _ = writeln!(
                stderr,
                "{}",
                format!("tj: {:#}", anyhow::Error::from(error)).for_terminal()
            );
            return ExitCode::from(Status::Error.exit_code());
        }
    };
    drop(stderr);
    // The status is set, so the exit code is its; a closed output can't change that.
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(
        stdout,
        "{}\n{}",
        concluded.verdict.for_terminal(),
        concluded.comment.for_terminal()
    );
    if let Some(now) = pull.moved_on(head) {
        let _ = writeln!(
            stdout,
            "The pull request moved on to {} during the review. This status is for {} \
             only: the new head needs a new review.",
            now.as_str(),
            head.as_str()
        );
    }
    ExitCode::from(concluded.status.exit_code())
}

/// This machine's turn to review `pull`: a lock on a file of its own in TJ's state, held until
/// dropped, so two runs never read one record and both post the next, and whether it had to
/// wait for another review, which it says on the terminal. Waiting ends once `interrupted` is
/// set.
fn turn(state: &Path, pull: &Pull, interrupted: &AtomicBool) -> Result<(fs::File, bool)> {
    let repository = pull.repository();
    let file = state.join(format!(
        "review-{}+{}-{}.lock",
        repository.owner(),
        repository.name(),
        pull.number()
    ));
    // The state folder exists only once something of TJ's has needed it.
    fs::create_dir_all(state).with_context(|| format!("cannot make {}", state.display()))?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&file)
        .with_context(|| format!("cannot make {}", file.display()))?;
    let mut waited = false;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok((lock, waited)),
            Err(fs::TryLockError::WouldBlock) => {
                if !waited {
                    waited = true;
                    let _ = writeln!(
                        std::io::stderr().lock(),
                        "tj review is waiting for another review of {} to finish",
                        pull.reference().to_string().for_terminal()
                    );
                }
                if interrupted.load(Ordering::SeqCst) {
                    bail!(
                        "the review was interrupted while another review of this pull request ran"
                    );
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(fs::TryLockError::Error(error)) => {
                return Err(error).with_context(|| format!("cannot lock {}", file.display()));
            }
        }
    }
}
