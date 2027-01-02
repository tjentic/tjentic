//! The `review` command: review a pull request's exact head, post the findings as a comment and
//! set the head's `review` status.

use std::{
    fmt, fs,
    io::{IsTerminal as _, Write},
    ops::ControlFlow,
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
use display_full_error::DisplayFullErrorExt as _;
use strum::IntoEnumIterator as _;
use tj::{
    awake::{self, Awake, Sleeps},
    azure::{self, servers::Approvals},
    config,
    domain::{
        forge::{Oid, Repository},
        item::PriorityPlace,
        lane::{Lane, Reason, Stated},
        part::Parts,
        plugin::{self, Identity, Selection},
        review::{
            Candidate, Part, Procedure, Procedures, Skill, Standards, Status,
            ports::Keep as _,
            record::{Cap, Ledger, Next, Record, Settled, Since},
            service::{self, Concluded, Ports, ReviewError},
            subject::{Paths, Subject, Subjects},
        },
        standards,
    },
    escape::StrExt,
    folders::{self, PathExt as _},
    gates::{
        Mode,
        skills::unchecked::{self, Unchecked, merging, records::Records},
    },
    github::{
        issues::Issues,
        pull::{
            self, Named, Pull,
            filing::{Filing, Target},
            patience::Patience,
        },
    },
    ipc::runtime::Runtime,
    lessons::{Offer, Offered},
    plugins::{
        revisions::Tree,
        upstream::{self, Upstream},
    },
    processes::signals::{Endings, Work},
    project::{self, parts, selection::Checkout},
    review::{DIFF, Pass, SINCE_DIFF, adapter, selection::Request, unposted},
    sqlite::Store,
    update::gate,
    worktree::{Detached, Worktree},
};

use super::{Invocation, arguments::GitHubApi};

#[derive(Args)]
pub(super) struct Review {
    /// The pull request: a number, #N, OWNER/REPO#N or its address
    #[arg(value_name = "PR")]
    pull_request: String,
    /// The registered review agent. Required in a plain shell.
    #[arg(long)]
    host: Option<String>,
    /// The review's lane, from L1, the most capable, to L6; TJ sets the model and effort.
    #[arg(long, value_parser = Lane::parse, long_help = super::handoff::lane_help())]
    lane: Lane,
    /// Why the review has that lane: the judgement the change needs. The comment shows it.
    #[arg(long, value_parser = Reason::new)]
    reason: Reason,
    /// How many seconds each pass may run
    #[arg(long, hide = true, default_value_t = 30 * 60)]
    pass_seconds: u64,
    /// How many seconds TJ waits for the computer to hold off sleep
    #[arg(long, hide = true, default_value_t = 15)]
    hold_seconds: u64,
    /// How many seconds the computer must stay awake before a review that a sleep broke runs
    /// again, doubled each time
    #[arg(long, hide = true, default_value_t = awake::SETTLE.as_secs())]
    settle_seconds: u64,
    /// How many milliseconds TJ pauses before asking GitHub again after the connection failed,
    /// doubled each time
    #[arg(long, hide = true, default_value_t = 1000)]
    pause_milliseconds: u64,
    /// Let the computer sleep as soon as the review ends, and start no runtime
    #[arg(long, hide = true)]
    no_handover: bool,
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
    pub(super) fn run(&self, invocation: &Invocation, credential: &azure::Credential) -> ExitCode {
        self.review_awake(invocation, credential)
            .unwrap_or_else(|error| Self::refused(&error))
    }

    /// Say why the review stopped before it concluded.
    fn refused(error: &anyhow::Error) -> ExitCode {
        // A failed write is ignored, because nothing is left to report it to.
        let _ = writeln!(
            std::io::stderr().lock(),
            "{}",
            format!("tj: {error:#}").for_terminal()
        );
        Self::unfinished()
    }

    /// Reviews the pull request with the computer kept from idle-sleeping, and again from the
    /// start when the computer slept all the same and the review didn't finish. Nothing of a
    /// broken run is kept but its status, which the next replaces, and a review that finished
    /// but couldn't be posted, which the next posts with no reviewer.
    fn review_awake(
        &self,
        invocation: &Invocation,
        credential: &azure::Credential,
    ) -> Result<ExitCode> {
        // Before the handler, since an update handles Ctrl-C itself.
        if let ControlFlow::Break(code) = gate::require_current(
            &invocation.caller,
            &invocation.folders,
            "tj review",
            Self::unfinished(),
        ) {
            return Ok(code);
        }
        let state = invocation.folders.state()?;
        let interrupted = Endings::take(Work::Command, Store::refusing(state))?.shared_flag();
        // Held until the review ends, so the computer can't idle-sleep under the fetches, the
        // passes or the posting. After the handler, so a Ctrl-C while taking it is a stop.
        let awake = Awake::hold(
            awake::System {
                reason: "tj review is running",
            },
            Duration::from_secs(self.hold_seconds),
            &interrupted,
            &mut std::io::stderr(),
        );
        let sleeps = Sleeps::watch();
        let mut settle = Duration::from_secs(self.settle_seconds);
        let code = loop {
            let code = self
                .review(invocation, credential, &interrupted)
                .unwrap_or_else(|error| Self::refused(&error));
            if code != Self::unfinished() || interrupted.load(Ordering::SeqCst) || !sleeps.slept() {
                break code;
            }
            // A failed write is ignored, because nothing is left to report it to.
            let _ = writeln!(
                std::io::stderr(),
                "tj review: the computer slept while the review ran, so the review starts again \
                 once the computer has been awake for {} seconds",
                settle.as_secs()
            );
            sleeps.wait_awake(settle, &interrupted);
            if interrupted.load(Ordering::SeqCst) {
                break code;
            }
            settle = (settle * 2).min(awake::LONGEST_SETTLE);
        };
        // An agent that waits for this review starts its next turn after `tj` has exited. Any agent
        // may, so all that rules one out is a person's terminal.
        let waited_for = invocation.caller.client().is_some() || !std::io::stdout().is_terminal();
        if awake.is_held() && waited_for && !self.no_handover && !interrupted.load(Ordering::SeqCst)
        {
            Runtime::of(invocation.folders.state()?).linger();
        }
        Ok(code)
    }

    /// Reviews the pull request, stopped when `interrupted` is set: again from the start when it
    /// changed just as a kept review was to be posted.
    fn review(
        &self,
        invocation: &Invocation,
        credential: &azure::Credential,
        interrupted: &Arc<AtomicBool>,
    ) -> Result<ExitCode> {
        loop {
            if let Some(code) = self.attempt(invocation, credential.clone(), interrupted)? {
                return Ok(code);
            }
        }
    }

    /// Reviews the pull request once, as it is now, or posts the review kept for it. `None` when
    /// that no longer fits because the pull request changed since this run read it.
    fn attempt(
        &self,
        invocation: &Invocation,
        credential: azure::Credential,
        interrupted: &Arc<AtomicBool>,
    ) -> Result<Option<ExitCode>> {
        let adapters = adapter::adapters();
        let request = Request::new(&adapters, self.host.as_deref(), &invocation.caller)
            .map_err(anyhow::Error::from_boxed)?;
        let interrupted = Arc::clone(interrupted);
        let directory = invocation.directory()?;
        let clone =
            Worktree::discover_until(directory, Arc::clone(&interrupted)).with_context(|| {
                if interrupted.load(Ordering::SeqCst) {
                    "the review was stopped before it started".to_owned()
                } else {
                    format!("{} is not in a Git clone", directory.display())
                }
            })?;
        let named = Named::parse(&self.pull_request)?;
        let patience = Patience::new(
            Duration::from_millis(self.pause_milliseconds),
            Arc::clone(&interrupted),
        );
        let pull = Pull::read(&named, clone.root(), &patience)?;
        let state = invocation.folders.state()?;
        // One review of a pull request at a time on this machine, from reading its record to
        // posting the next.
        let (_turn, waited) = turn(state, &pull, &interrupted)?;
        // The head and the base branch may have moved while another review ran.
        let pull = if waited {
            Pull::read(&named, clone.root(), &patience)?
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
        let folder = scratch.path().join("checkout");
        // GitHub updates a pull request's reported head and its `refs/pull/N/head` apart, so
        // the two can differ for a moment, after a push or without one: read both again
        // before refusing. A fetch whose connection failed starts again too.
        let mut waits = MOVED_WAITS.iter();
        let mut pull = pull;
        let (candidate, checkout) = loop {
            match Detached::fetch(
                &pull.clone_url(),
                pull.reference(),
                pull.base(),
                pull.head(),
                &folder,
                Path::new(DIFF),
                &interrupted,
            ) {
                Ok(fetched) => break fetched,
                Err(error) if error.is_moved() || error.is_dropped() => {
                    let Some(&wait) = waits.next() else {
                        let moved = error.is_moved();
                        let error = anyhow::Error::new(error);
                        return Err(if moved {
                            error.context(
                                "GitHub's reported head and the fetched one still differed after \
                                 15 seconds of reading them again",
                            )
                        } else {
                            error
                        });
                    };
                    pause(wait, &interrupted)?;
                    fs::remove_dir_all(&folder).with_context(|| {
                        format!("cannot empty {} to fetch again", folder.display())
                    })?;
                    pull = Pull::read(&named, clone.root(), &patience)?;
                }
                Err(error) => return Err(error.into()),
            }
        };
        // After the fetch, so the checkout's folder exists in both spellings, as written and
        // with links resolved.
        let pull = hide(pull.hiding(checkout.root(), pull::CHECKOUT));
        let change = checkout
            .change(&candidate)
            .context("cannot list the paths the pull request changes")?;
        // Before any status: an empty range would pass with nothing reviewed, or carry a record
        // to a head no reviewer read, and its status would mark a head another pull request
        // may share.
        ensure!(
            !change.is_empty(),
            "pull request {} changes nothing against its base branch's tip {}: there is \
             nothing to review",
            pull.reference(),
            pull.base_head().as_str()
        );
        let hold = |candidate: &Candidate| {
            let selection = Checkout::new(clone.clone())
                .proposed(
                    checkout.repository(),
                    pull.base_head(),
                    candidate.merge_base(),
                    candidate.head(),
                )
                .context("can't read which plugins this review applies")?;
            let upstream = Upstream::new(self.api.url(), &selection, &interrupted)?;
            Plugins::hold(selection, state, &upstream, &interrupted)
        };
        // Before a kept review, a ticked box or any status, each of which a merge could rest on.
        let unheld = pull.targets_default()
            && unchecked::only_sets_itself(
                checkout.repository(),
                change.paths(),
                candidate.merge_base(),
                candidate.head(),
            );
        let candidate = candidate.with_unheld(unheld);
        let plugins = if unheld {
            say("this pull request only sets [gates.skills.unchecked], so it isn't held to it");
            None
        } else {
            let main = (!pull.targets_default()).then_some(&clone);
            let (mode, failures) = merging::mode(checkout.repository(), pull.base_head(), main);
            for error in failures {
                say(&format!(
                    "can't hold this pull request to [gates.skills.unchecked]: {}",
                    error.display_full()
                ));
            }
            (mode != Mode::Off).then(|| (mode, hold(&candidate)))
        };
        if interrupted.load(Ordering::SeqCst) {
            bail!("the review was interrupted before it started");
        }
        let plugins = match plugins {
            None => None,
            Some((mode, Ok(plugins))) => {
                plugins
                    .check(mode, &checkout, &candidate, pull.base_head(), state)
                    .with_context(|| {
                        format!("pull request {} can't be reviewed yet", pull.reference())
                    })?;
                Some(Ok(plugins))
            }
            Some((_, Err(error))) => {
                say(&format!(
                    "can't tell whether this pull request's files were checked against their \
                     skills: {error:#}"
                ));
                Some(Err(error))
            }
        };
        // Before the change is rendered, which takes it.
        let teaches = change
            .subjects(&Paths::default())
            .iter()
            .any(|(subject, _)| subject != Subject::Documents);
        let reviewed = candidate.head().clone();
        let offering = |code| {
            if teaches && code == ExitCode::SUCCESS && pull.moved_on(&reviewed).is_none() {
                offer_lesson(checkout.repository(), &pull, state);
            }
            code
        };
        // The parts the base branch lists, one of which each finding names, so a work item
        // filed for it affects one.
        let parts = project::parts::Settings::read_at(
            checkout.repository(),
            pull.base_head(),
            "the base branch",
        );
        let listed = parts
            .as_ref()
            .map_or_default(|settings| settings.parts().clone());
        // Where findings are filed, and TJ's record of what it files there, which the item
        // service needs. Nowhere doesn't stop the review.
        let (target, requests) = match Runtime::of(state).store() {
            Ok(store) => (
                Self::backlog(
                    checkout.repository(),
                    &pull,
                    parts.as_ref().map(project::parts::Settings::parts),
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
            listed.clone(),
            target,
            requests,
            state.join("review-filing.lock"),
            Utc::now,
            Arc::clone(&interrupted),
        );
        if interrupted.load(Ordering::SeqCst) {
            bail!("the review was interrupted before it started");
        }
        let keep = unposted::File::new(state, pull.repository(), pull.number());
        match keep.read() {
            Ok(Some(unposted)) if unposted.fits(candidate.head(), pull.base(), posted.as_ref()) => {
                // Settings a new review would refuse refuse a kept one too.
                let settings = project::review::settings(checkout.repository(), pull.base_head())?;
                let _ = writeln!(
                    std::io::stderr().lock(),
                    "tj review: posting the review an earlier run finished, on the lane stated for \
                     it, not the one stated now. Run it again to use a more capable one"
                );
                return Ok(service::deliver(&pull, &keep, &unposted).transpose().map(
                    |concluded| {
                        offering(conclude(concluded, &backlog, &pull, &candidate, &settings))
                    },
                ));
            }
            Ok(Some(_)) => keep.discard(),
            Ok(None) => {}
            Err(error) => {
                let _ = writeln!(
                    std::io::stderr().lock(),
                    "{}",
                    format!(
                        "tj review can't use the review it kept: {}",
                        error.to_string_full()
                    )
                    .for_terminal()
                );
            }
        }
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
        // A fetch first even with nothing ticked: "nothing new" needs the merge base too. What
        // the author changed since the record is what a round reads, and what earns one after
        // the limit.
        let record = ledger.record();
        let moved = record.round() > 0
            && (candidate.head() != record.head() || candidate.merge_base() != record.merge_base());
        let since = if moved {
            checkout.since(record, &candidate, Path::new(SINCE_DIFF))?
        } else {
            None
        };
        let next = ledger.next(&candidate, since.as_ref(), self.lane);
        let settled = match next {
            Next::Wait => Some(Settled::Wait),
            Next::Again => Some(Settled::Again),
            Next::Recount => Some(Settled::Recount),
            Next::Reread | Next::Proceed => None,
        };
        let candidate = match since {
            Some(since) if next != Next::Reread => candidate.with_since(since),
            _ => candidate,
        };
        if next == Next::Reread {
            // Whatever was merged in, the author changed nothing since.
            ledger.carry(&candidate);
            let before = ledger.record().reviewed_on().map_or_else(
                || "before TJ recorded a review's lane".to_owned(),
                |lanes| format!("on {lanes}"),
            );
            let _ = writeln!(
                std::io::stderr().lock(),
                "tj review: this change was reviewed {before}, so lane {} reviews the whole pull \
                 request again",
                self.lane
            );
        }
        if let Some(settled) = settled {
            self.say_unused(settled, ledger.record());
            let concluded = if settled == Settled::Recount {
                service::conclude(&pull, &backlog, settled, &mut ledger, &candidate)
            } else {
                service::restate(&pull, settled, &ledger, &candidate)
            };
            return Ok(Some(offering(report(
                concluded,
                Some(&backlog),
                &pull,
                candidate.head(),
            ))));
        }
        if candidate.since().is_some_and(Since::is_empty) {
            self.say_unused(Settled::Carry, ledger.record());
            ledger.carry(&candidate);
            let concluded =
                service::conclude(&pull, &backlog, Settled::Carry, &mut ledger, &candidate);
            return Ok(Some(offering(report(
                concluded,
                Some(&backlog),
                &pull,
                candidate.head(),
            ))));
        }
        let change = checkout.render(&candidate, change)?;
        // The base's, so the pull request can't choose its own review.
        let settings = project::review::settings(checkout.repository(), pull.base_head())?;
        let subjects = change.subjects(&settings.paths);
        let plugins = plugins.unwrap_or_else(|| hold(&candidate))?;
        let standards = plugins.standards(&subjects, &settings.procedures)?;
        let ladder = config::File::new(invocation.folders.config()?).ladder()?;
        if interrupted.load(Ordering::SeqCst) {
            bail!("the review was interrupted before it started");
        }
        let pass = Pass::new(
            checkout.root(),
            scratch.path(),
            Duration::from_secs(self.pass_seconds),
            interrupted,
            &change,
        )
        .listing(listed);
        let stated = Stated {
            lane: self.lane,
            reason: self.reason.clone(),
        };
        let passes = request
            .prepare(stated, &ladder, &pass)
            .map_err(anyhow::Error::from_boxed)?;
        if let Some(reason) = passes.reason() {
            let reviewer = passes.reviewer();
            let notice = format!(
                "tj review: {} {} at {} ({}), {reason}",
                reviewer.agent(),
                reviewer.model(),
                reviewer.effort().as_str(),
                reviewer.lane()
            );
            let _ = writeln!(std::io::stderr().lock(), "{}", notice.for_terminal());
        }
        let concluded = service::review(
            &Ports {
                forge: &pull,
                passes: &passes,
                checkout: &checkout,
                backlog: &backlog,
                keep: &keep,
            },
            &candidate,
            &change,
            &standards,
            ledger,
        );
        let code = offering(conclude(concluded, &backlog, &pull, &candidate, &settings));
        // A confined process may still hold files in the checkout.
        drop(passes);
        drop(checkout);
        drop(scratch);
        Ok(Some(code))
    }

    /// Say on the terminal that a run which `settled` on `record` used no reviewer, when its
    /// result only repeats an earlier review's or it leaves a more capable lane unused.
    fn say_unused(&self, settled: Settled, record: &Record) {
        let lane = self.lane;
        let why = match settled {
            Settled::Again => {
                let on = record.reviewed_on().map_or_else(String::new, |lanes| {
                    format!(", and all of it was read on {lanes}")
                });
                let more = match record.lane() {
                    None | Some(Lane::L1) => String::new(),
                    Some(lane) => format!(
                        ". State a lane more capable than {lane} to have the whole pull request \
                         reviewed again"
                    ),
                };
                format!(
                    "nothing has changed since round {}{on}, so this repeats that result{more}",
                    record.round()
                )
            }
            _ if !record.is_outranked_by(lane) => return,
            _ if record.handover() => format!(
                "the pull request waits for fixes or a decision, which lane {lane} doesn't change"
            ),
            Settled::Wait | Settled::Recount | Settled::Carry => {
                format!("this run only applied the boxes ticked. Run it again to use lane {lane}")
            }
        };
        let _ = writeln!(
            std::io::stderr().lock(),
            "tj review: no reviewer ran, because {why}"
        );
    }

    /// The tracker `repository` selects at `pull`'s base, as `tj item create` would use it, or
    /// `pull`'s own repository when it selects none. The base, so the pull request can't choose
    /// where its findings go. Where TJ can't file, the review goes on and files nothing, so the
    /// pull request that repairs the selection can be reviewed and pass. Every work item names
    /// a part it affects, so where the base branch lists no `parts`, or they can't be read, TJ
    /// files nothing.
    fn backlog(
        repository: &Worktree,
        pull: &Pull,
        parts: Result<&Parts, &parts::ReadError>,
        credential: azure::Credential,
        settings: Result<&Path, folders::UnknownError>,
        interrupted: &Arc<AtomicBool>,
    ) -> Target {
        match parts {
            Err(error) => {
                return Target::unavailable(
                    format!(
                        "the parts {} lists on the base branch can't be read",
                        project::review::FILE
                    ),
                    Some(error),
                );
            }
            Ok(parts) if parts.is_empty() => {
                return Target::unavailable(
                    format!(
                        "{} on the base branch lists no parts, and each work item TJ files \
                         names the part it affects",
                        project::review::FILE
                    ),
                    None,
                );
            }
            Ok(_) => {}
        }
        let selection = format!("{} on the base branch", project::FILE);
        let destination = match project::Destination::select_at(repository, pull.base_head(), None)
        {
            Ok(destination) => destination,
            Err(project::SelectError::Missing { .. }) => {
                return issues(
                    pull.repository(),
                    PriorityPlace::default(),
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
        if let project::Tracker::GitHub {
            repository,
            priority,
        } = &destination.tracker
        {
            return issues(repository, *priority, "", interrupted);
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

/// What the author runs on their fixes to the failed `head` before the next round: the review
/// skill `settings` name for each kind of file, and the client's built-in review where they name
/// none.
struct Recheck<'a> {
    head: &'a Oid,
    settings: &'a project::review::Settings,
}

impl fmt::Display for Recheck<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { head, settings } = self;
        let head = &head.as_str()[..12];
        if settings.procedures == Procedures::default() {
            return write!(
                f,
                "Before the next tj review, run your client's built-in review of {head}..HEAD, \
                 your fixes alone, and fix what it finds: a new blocker in a fix costs another \
                 round."
            );
        }
        write!(
            f,
            "Before the next tj review, check {head}..HEAD, your fixes alone, and fix what that \
             finds: a new blocker in a fix costs another round. Check each kind of file the \
             fixes change as follows, and run your client's built-in review too where a skill \
             doesn't run it:"
        )?;
        for subject in Subject::iter().filter(|subject| settings.paths.hold(*subject)) {
            match settings.procedures.of(subject) {
                Some(skill) => write!(f, "\n- {subject}: {skill}")?,
                None => write!(f, "\n- {subject}: your client's built-in review")?,
            }
        }
        Ok(())
    }
}

/// Say `text` on the terminal.
fn say(text: &str) {
    let _ = writeln!(
        std::io::stderr().lock(),
        "{}",
        format!("tj review: {text}").for_terminal()
    );
}

/// The plugins the review applies, each as TJ's own copy at its pin, and the selected plugins TJ
/// doesn't pin, which the review names as not reviewed against.
struct Plugins {
    trees: Vec<Tree>,
    others: Vec<Identity>,
    /// Whether the personal layer selects a plugin of another marketplace.
    private: bool,
}

impl Plugins {
    /// `selection` and everything each plugin needs, held at its pin in TJ's copies under
    /// `state`, through `upstream`, until the review ends. Refused, before any status, when the
    /// marketplace can't be read, doesn't list a plugin, or a copy can't be made to hold exactly
    /// its pin's files: the review would miss their conventions.
    fn hold(
        selection: Selection,
        state: &Path,
        upstream: &Upstream,
        interrupted: &AtomicBool,
    ) -> Result<Self> {
        let mut others: Vec<Identity> = selection
            .others()
            .chain(selection.unnamed())
            .map(|(identity, _)| identity.clone())
            .collect();
        let private = selection.personal().next().is_some();
        let prepared = upstream::prepare(selection, state, upstream, interrupted)
            .context("can't hold the plugins this review applies at their pins")?;
        if let Some(stale) = &prepared.stale {
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                format!(
                    "tj review used the {} marketplace at {}, as TJ last read it: {}",
                    stale.marketplace,
                    stale.commit.as_str(),
                    stale.reason
                )
                .for_terminal()
            );
        }
        let trees = prepared
            .replicas
            .iter()
            .map(|replica| Tree::new(replica.revision().clone(), replica.folder()))
            .collect();
        if let Some(marketplace) = prepared.managed.marketplace() {
            others.extend(
                prepared
                    .unpinned
                    .keys()
                    .map(|plugin| Identity::new(plugin, marketplace)),
            );
        }
        others.sort();
        others.dedup();
        Ok(Self {
            trees,
            others,
            private,
        })
    }

    /// Hold `candidate`, whose base branch is at `tip`, to the gate at `mode`: refused while it
    /// holds a file that no agent recorded in TJ's `state` shipped with the plugins' skills that
    /// apply to it. What can't be read refuses nothing, and is said.
    fn check(
        &self,
        mode: Mode,
        checkout: &Detached,
        candidate: &Candidate,
        tip: &Oid,
        state: &Path,
    ) -> Result<()> {
        let skills = merging::Skills::of(&self.trees);
        for error in skills.failures() {
            say(&format!(
                "can't ask whether files were checked against a skill: {}",
                error.display_full()
            ));
        }
        let asks = |path: &str| skills.asks_for_text(path);
        let change = match checkout.contents(candidate, tip, asks) {
            Ok(change) => change,
            Err(error) => {
                say(&format!(
                    "can't tell whether this pull request's files were checked against their \
                     skills: {}",
                    error.display_full()
                ));
                return Ok(());
            }
        };
        let records = Records::of(state);
        let unchecked = Unchecked::find(skills.applied(), &change, |file| records.shipments(file));
        let Some(unchecked) = unchecked else {
            return Ok(());
        };
        match unchecked.hold(mode, candidate.head()) {
            Ok(None) => Ok(()),
            Ok(Some(warning)) => {
                say(&warning.to_string());
                Ok(())
            }
            Err(refusal) => bail!("{refusal}"),
        }
    }

    /// The plugins' conventions, and each of `subjects` with the procedure `procedures` gives
    /// it, read from its plugin's copy.
    fn standards(self, subjects: &Subjects, procedures: &Procedures) -> Result<Standards> {
        let Self {
            trees,
            others,
            private,
        } = self;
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
            standards::Skills::new(conventions),
            parts,
        )
        .with_skipped(others)
        .with_private(private))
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

/// How long TJ waits before reading a pull request's head again, each time its two reads differ:
/// 15 seconds in all, then it refuses the run.
const MOVED_WAITS: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];

/// Wait `wait`, ending early with an error when `interrupted` is set.
fn pause(wait: Duration, interrupted: &AtomicBool) -> Result<()> {
    let step = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    while waited < wait {
        ensure!(
            !interrupted.load(Ordering::SeqCst),
            "the review was stopped before it started"
        );
        std::thread::sleep(step);
        waited += step;
    }
    Ok(())
}

/// This review's folder, for its checkout, files and TJ state, removed when dropped, its lock
/// file last. It is in TJ's cache folder, since a checkout can be large. It holds a locked file
/// while the review runs, so a later review can tell a folder that a killed review left behind.
struct Scratch {
    /// Taken and closed before its file is removed, which Windows needs.
    lock: Option<fs::File>,
    folder: PathBuf,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        Self::remove(&self.folder, self.lock.take());
    }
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
        // From here the folder goes as [`Self::remove`] removes it, not all at once.
        Ok(Self {
            lock: Some(lock),
            folder: folder.keep(),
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
            Self::remove(&folder, None);
        }
    }

    /// Remove `folder`'s contents, then its lock file and the folder, so a folder only partly
    /// removed keeps its lock file and is still taken for an ended review's. `held`, the lock
    /// on that file, is closed before the file is removed.
    fn remove(folder: &Path, held: Option<fs::File>) {
        let lock = folder.join(LOCK);
        let Ok(contents) = fs::read_dir(folder) else {
            return;
        };
        let mut removed = true;
        for entry in contents.flatten().map(|entry| entry.path()) {
            if entry != lock {
                removed &= fs::remove_dir_all(&entry)
                    .or_else(|_| fs::remove_file(&entry))
                    .is_ok();
            }
        }
        drop(held);
        if removed {
            let _ = fs::remove_file(&lock).and_then(|()| fs::remove_dir(folder));
        }
    }

    fn path(&self) -> &Path {
        &self.folder
    }
}

/// The issues of `repository`, keeping priorities in `priority`, whose requests stop once
/// `interrupted` is set, or nowhere when it has Issues turned off, saying so with `more`.
fn issues(
    repository: &Repository,
    priority: PriorityPlace,
    more: &str,
    interrupted: &Arc<AtomicBool>,
) -> Target {
    Target::Issues {
        issues: Issues::new(repository.clone(), priority).stopped_by(Arc::clone(interrupted)),
        more: more.to_owned(),
    }
}

/// Say on the terminal how a review of `candidate` ended, as [`report`] does, and after a failing
/// one, how to check the fixes with what `settings` name.
fn conclude<R: tj::domain::item::ports::Requests>(
    concluded: Result<Concluded, ReviewError>,
    backlog: &Filing<'_, R>,
    pull: &Pull,
    candidate: &Candidate,
    settings: &project::review::Settings,
) -> ExitCode {
    let failed = concluded
        .as_ref()
        .is_ok_and(|concluded| concluded.status == Status::Failure);
    let head = candidate.head();
    let code = report(concluded, Some(backlog), pull, head);
    if failed {
        // A closed output can't change how the review ended.
        let _ = writeln!(std::io::stdout(), "{}", Recheck { head, settings });
    }
    code
}

/// Say on the terminal how a run at `head` ended, and what only the terminal may hear: why
/// `backlog`, when it filed, stopped, what went wrong while it filed, and a comment `pull` couldn't post. The exit code is the
/// status's.
fn report<R: tj::domain::item::ports::Requests>(
    concluded: Result<Concluded, ReviewError>,
    backlog: Option<&Filing<'_, R>>,
    pull: &Pull,
    head: &Oid,
) -> ExitCode {
    let mut stderr = std::io::stderr().lock();
    if let Some(backlog) = backlog {
        // Even when posting failed, since only the terminal says why filing stopped.
        for stop in backlog.stops() {
            let _ = writeln!(
                stderr,
                "tj review filed no more findings outside the change, ticked to file or that can \
                 wait: {}",
                stop.for_terminal()
            );
        }
        // What went wrong without stopping the filing, or what a filed item lacks.
        for note in backlog.notes() {
            let _ = writeln!(stderr, "tj review: {}", note.for_terminal());
        }
        let places = backlog.places();
        // The comment names them otherwise.
        let unsaid = concluded
            .as_ref()
            .map_or(true, |concluded| concluded.stale.is_some());
        if unsaid && !places.is_empty() {
            let _ = writeln!(
                stderr,
                "tj review filed or linked, for findings outside the change, ticked to file or that \
                 can wait: {}",
                places.join(", ").for_terminal()
            );
        }
    }
    // GitHub didn't confirm the comment, so the terminal may be the only place left for its
    // findings.
    if let Err(ReviewError::Finish { source, .. }) = &concluded
        && let Some(report) = source.report()
    {
        let what = if source.maybe_posted() {
            "may not have posted its comment; GitHub didn't confirm it. It said"
        } else {
            "could not post its comment, which said"
        };
        let _ = writeln!(stderr, "tj review {what}:\n\n{}\n", report.for_terminal());
    }
    match concluded.as_ref().err().and_then(ReviewError::kept) {
        Some(Ok(())) => {
            let _ = writeln!(
                stderr,
                "tj review kept this finished review. Run it again to post the review without \
                 running a reviewer, as long as the head, the base branch and the ticked boxes \
                 stay as they are."
            );
        }
        Some(Err(error)) => {
            let _ = writeln!(
                stderr,
                "tj review couldn't keep this finished review, so the next run reviews again: {}",
                error.to_string_full().for_terminal()
            );
        }
        None => {}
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
    if let Some(why) = &concluded.stale {
        let _ = writeln!(
            stderr,
            "tj review's comment may not say what TJ filed after posting it: {}",
            why.for_terminal()
        );
    }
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

/// Offer the lesson on `pull`, whose review passed, once on this computer, where `repository`
/// names a skill that teaches it at the base branch. What goes wrong is said and leaves the
/// review's result alone.
fn offer_lesson(repository: &Worktree, pull: &Pull, state: &Path) {
    let offer = || -> Result<()> {
        let Some(skill) = project::lessons::skill(repository, pull.base_head())? else {
            return Ok(());
        };
        let reference = pull.reference();
        let offered = Offered::new(state, reference);
        if offered.is_set().context("cannot read whether it was")? {
            return Ok(());
        }
        let offer = Offer {
            skill: &skill,
            pull: reference,
        };
        writeln!(std::io::stdout(), "\n{}", offer.to_string().for_terminal())?;
        offered.set().context("cannot keep that it was")
    };
    if let Err(error) = offer() {
        let _ = writeln!(
            std::io::stderr(),
            "{}",
            format!("tj review couldn't offer a lesson once: {error:#}").for_terminal()
        );
    }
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
    state
        .create_private()
        .with_context(|| format!("cannot make {}", state.display()))?;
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

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_folder_only_partly_removed_keeps_its_lock_file() {
        let folder = tempfile::tempdir().unwrap();
        let stuck = folder.path().join("checkout/sub");
        fs::create_dir_all(&stuck).unwrap();
        fs::write(stuck.join("file"), "").unwrap();
        fs::write(folder.path().join(LOCK), "").unwrap();
        fs::set_permissions(&stuck, fs::Permissions::from_mode(0o555)).unwrap();
        // Root writes into a read-only folder, so it can't hold a file in place.
        if fs::write(stuck.join("probe"), "").is_ok() {
            fs::set_permissions(&stuck, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }

        Scratch::remove(folder.path(), None);
        let kept = folder.path().join(LOCK).exists();
        fs::set_permissions(&stuck, fs::Permissions::from_mode(0o755)).unwrap();
        Scratch::remove(folder.path(), None);

        assert!(kept);
        assert!(!folder.path().exists());
    }
}
