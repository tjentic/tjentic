//! Opening a client's own screen, the session service every launcher runs: `tj claude`,
//! `tj codex`, `tj recover <id>` and a handoff's recipient, through the same [`Driver`] port.

use std::{
    cell::RefCell,
    fs,
    io::{self, Write as _},
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus},
    sync::Arc,
};

use anyhow::{Context, Result, anyhow, bail};
use chrono::Utc;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use tj::{
    domain::{
        client::Client,
        delivery::{Failure as Undelivered, Receipt, Submission},
        item::handoff::{State, TabTitle, Transfer},
        lane,
        owner::Owner,
        plugin::{
            Selection,
            service::{Ports, Prepared, prepare},
        },
        report::{Failure, ports::Reports as _},
        session::{
            Caller, Conversation, EndReason, Handle, Launch, Placement, Screen, Start, Title,
            Wrapper, ports::Driver,
        },
        standards::Conventions,
    },
    github,
    ipc::link::{Copies, Link},
    marketplace::remote::Followed,
    processes::{
        Table,
        child::{Child, Seat},
        ending,
        signals::Endings,
    },
    project::selection::Checkout,
    revisions::Tree,
    sqlite::{Store, waits::Claim, worker::Worker},
    worktree::Worktree,
};

use super::handoff::RecipientClaim;
use super::{Invocation, Service, plugins::GitHubApi, selection, tokio, update};

/// The exit code of a session TJ was asked to end: the client was ended with `SIGTERM`, so
/// 128 plus its number, as a shell gives it.
const ENDED: u8 = 128 + 15;

/// `tj claude`'s and `tj codex`'s arguments.
#[derive(clap::Args)]
pub(super) struct Arguments {
    #[command(flatten)]
    pub(super) api: GitHubApi,
    /// Open as the recipient of this transfer, as the tab `tj handoff` opens does.
    #[arg(long, hide = true, value_name = "TRANSFER_ID")]
    handoff: Option<uuid::Uuid>,
}

impl Arguments {
    /// What these arguments open: a new conversation in the current folder, or a handoff's.
    pub(super) fn opening(&self, invocation: &Invocation) -> Result<Opening> {
        match self.handoff {
            Some(id) => Opening::handoff(invocation, TypedUuid::from_untyped_uuid(id)),
            None => Opening::new(invocation),
        }
    }
}

/// What a launch opens: which conversation, in which folder, and how the tab is named.
pub(super) struct Opening {
    /// The conversation.
    pub(super) conversation: Conversation,
    /// The folder the client starts in.
    pub(super) folder: PathBuf,
    /// The tab's title, if TJ named it.
    pub(super) title: Option<Title>,
    /// The model family and effort of the lane a handoff chose; `None` keeps the client's own.
    pub(super) setting: Option<lane::Setting>,
    /// The first prompt, as a handoff's assignment.
    pub(super) prompt: Option<String>,
    /// The handoff this launch is the recipient of, which fills in the rest from the store.
    pub(super) transfer: Option<TypedUuid<Transfer>>,
}

impl Opening {
    /// A new conversation in the current folder.
    pub(super) fn new(invocation: &Invocation) -> Result<Self> {
        Ok(Self {
            conversation: Conversation::New,
            folder: invocation.directory()?.to_path_buf(),
            title: None,
            setting: None,
            prompt: None,
            transfer: None,
        })
    }

    /// The recipient of the transfer `id`, opened in the item's worktree on the lane's model
    /// and effort with the assignment, once [`Self::resolve`] reads the offer from the store.
    pub(super) fn handoff(invocation: &Invocation, id: TypedUuid<Transfer>) -> Result<Self> {
        Ok(Self {
            transfer: Some(id),
            ..Self::new(invocation)?
        })
    }

    /// Claim the review notices waiting for the Codex thread this opening resumes in `client`, and
    /// add them to its first prompt. TJ can't yet wake a Codex thread, so a Codex session's notices
    /// wait until it is next opened through TJ. Claude's sessions receive theirs through `tj watch`.
    fn hold_notices(
        &mut self,
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        invocation: &Invocation,
        client: Client,
    ) -> Result<Vec<Claim>> {
        let (Client::Codex, Conversation::Resume(handle)) = (client, self.conversation) else {
            return Ok(Vec::new());
        };
        let owner = Owner::new(
            Client::Codex,
            invocation.folders.codex()?.to_path_buf(),
            handle.native_id(),
        )?;
        let (claims, texts) = runtime.block_on(worker.run(move |store| -> Result<_> {
            let mut claims = Vec::new();
            let mut texts = Vec::new();
            for notice in store.notices(Client::Codex, Some(&owner))? {
                if let Some(claim) = store.begin_submission(&notice)? {
                    claims.push(claim);
                    texts.push(notice.to_string());
                }
            }
            Ok((claims, texts))
        }))??;
        if !texts.is_empty() {
            let notices = texts.join("\n\n");
            self.prompt = Some(match self.prompt.take() {
                Some(first) => format!("{first}\n\n{notices}"),
                None => notices,
            });
        }
        Ok(claims)
    }

    /// For a handoff's recipient, the conversation, folder, title, lane and first prompt its
    /// offer recorded; any other opening as it is.
    fn resolve(
        self,
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        client: Client,
    ) -> Result<Self> {
        let Some(id) = self.transfer else {
            return Ok(self);
        };
        let handoff = runtime
            .block_on(worker.run(move |store| store.handoff(id)))??
            .with_context(|| format!("no transfer {id}"))?;
        if handoff.transfer.state() != State::Offered {
            bail!(
                "transfer {id} is {}, not waiting for a recipient",
                handoff.transfer.state()
            );
        }
        if handoff.item.client() != client {
            bail!(
                "transfer {id} is for a {} session",
                handoff.item.client().product()
            );
        }
        Ok(Self {
            conversation: handoff
                .transfer
                .requested()
                .map_or(Conversation::New, Conversation::Resume),
            folder: handoff.item.worktree().to_path_buf(),
            title: handoff.item.title().map(TabTitle::to_session_title),
            setting: handoff.decision.map(|decision| decision.setting),
            prompt: handoff.prompt,
            transfer: Some(id),
        })
    }
}

/// Open `opening` in the client of the driver `make` builds on the launch's store, from the
/// command `command` (`tj <command>`): make sure this build is current, reach the runtime,
/// hold the selected plugins at their pins, record the launch, and run the client's own screen
/// in the foreground until it exits, ending everything it started. Returns the client's exit
/// code, or 128 plus the signal that ended it.
pub(super) fn open<D: Driver>(
    make: impl FnOnce(Arc<Worker>) -> Result<D>,
    opening: Opening,
    command: &str,
    invocation: &Invocation,
    api: &GitHubApi,
) -> Result<ExitCode> {
    let state = invocation.folders.state()?;
    if let ControlFlow::Break(code) =
        update::require_current(invocation, command, ExitCode::FAILURE)
    {
        return Ok(code);
    }
    if !opening.folder.is_dir() {
        bail!(
            "cannot start {} in {}, which is not a folder",
            D::CLIENT.product(),
            opening.folder.display()
        );
    }
    // Taken before anything starts, so a closed tab still ends what this launch started.
    let endings = Endings::take()?;
    let service = Service {
        state: state.to_path_buf(),
        github: github::Client,
    };
    let runtime = tokio()?;
    // Held while the session runs, so the runtime polls its waits, and sweeps whatever it leaves
    // when this process is killed. It is reached first, so an older build's runtime has retired
    // before the store is opened.
    let link: Link = runtime
        .block_on(service.connector()?.connect(None))
        .context("cannot reach TJ's background runtime")?;
    let worker = Arc::new(Worker::spawn(Store::open(state)?)?);
    // One recipient opens a transfer at a time, and its sender can't cancel it meanwhile.
    let claim = opening
        .transfer
        .map(|id| {
            RecipientClaim::take(state, id)?
                .with_context(|| format!("transfer {id} already has a recipient opening it"))
        })
        .transpose()?;
    let opening = opening.resolve(&runtime, &worker, D::CLIENT)?;
    if !opening.folder.is_dir() {
        bail!(
            "cannot start {} in {}, which is not a folder",
            D::CLIENT.product(),
            opening.folder.display()
        );
    }
    let mut driver = make(Arc::clone(&worker))?;
    let worktree = Worktree::discover(&opening.folder).ok();
    let admitted = runtime.block_on(driver.admits(&opening.folder))?;
    let selection = match &worktree {
        Some(tree) if admitted => Checkout::new(tree.clone()).selection()?,
        // Outside Git, or where the client won't load the repository's own selection, a session
        // loads only the plugins TJ requires.
        _ => Selection::required(),
    };
    selection::print_notes(&selection)?;
    let upstream = api.upstream(endings.flag())?;
    let copies = Copies::new(service.connector()?, upstream.archives())?;
    let pins = Followed::new(upstream.remote(), &worker);
    let prepared: Prepared = runtime.block_on(prepare(
        selection,
        &driver.place(),
        Ports {
            pins: &pins,
            revisions: &copies,
            reports: &*worker,
        },
        Utc::now,
        env!("CARGO_PKG_VERSION"),
    ))?;
    if let Some(stale) = &prepared.stale {
        writeln!(
            io::stderr().lock(),
            "tj: used the tjentic marketplace at {}, as last read, because GitHub couldn't be asked: {stale}",
            prepared.commit.as_str()
        )?;
    }
    let conventions = Conventions::new(
        prepared
            .replicas
            .iter()
            .map(|replica| Tree::new(replica.revision().clone(), replica.folder()).conventions())
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten(),
    );
    let launch = TypedUuid::<Launch>::new_v4();
    let scratch = state.join("launches").join(launch.to_string());
    fs::create_dir_all(&scratch).with_context(|| format!("cannot create {}", scratch.display()))?;
    let mut opening = opening;
    let held = opening.hold_notices(&runtime, &worker, invocation, D::CLIENT)?;
    let opened = Opened {
        launch,
        scratch,
        worker,
        transfer: opening.transfer,
        held: RefCell::new(held),
        _claim: claim,
    };
    let ran = opened.run(
        &runtime,
        &mut driver,
        &Start {
            launch,
            conversation: opening.conversation,
            folder: opening.folder,
            plugins: prepared.replicas,
            conventions,
            setting: opening.setting,
            title: opening.title,
            prompt: opening.prompt,
            scratch: opened.scratch.clone(),
        },
        worktree.map(|tree| tree.root().to_path_buf()),
        &endings,
    );
    drop(link);
    opened.settle_held(&runtime, false);
    ran
}

/// A launch from the moment it has a scratch folder, which it removes however it ends.
struct Opened {
    launch: TypedUuid<Launch>,
    scratch: PathBuf,
    worker: Arc<Worker>,
    /// The handoff whose item becomes the conversation's once the conversation is known.
    transfer: Option<TypedUuid<Transfer>>,
    /// The review notices claimed for a resumed Codex session's first prompt, until what became
    /// of them is recorded.
    held: RefCell<Vec<Claim>>,
    /// The hold on the transfer this launch is the recipient of, for as long as it runs.
    _claim: Option<RecipientClaim>,
}

impl Opened {
    /// Start the screen `driver` gives for `start`, record the launch, run the client until it
    /// exits or this process is asked to end, then end what it started and record the end.
    fn run<D: Driver>(
        &self,
        runtime: &tokio::runtime::Runtime,
        driver: &mut D,
        start: &Start,
        worktree: Option<PathBuf>,
        endings: &Endings,
    ) -> Result<ExitCode> {
        let screen = runtime.block_on(driver.start(start))?;
        let wrapper = Wrapper::running(std::process::id(), &Table)?
            .ok_or_else(|| anyhow!("cannot find tj's own process"))?;
        let placement = Placement {
            client: D::CLIENT,
            cwd: start.folder.clone(),
            worktree,
            terminal: None,
            title: start.title.clone(),
            item: None,
            parent: None,
        };
        let record = Launch::start(self.launch, placement, wrapper, Utc::now());
        let conversation = screen.conversation;
        runtime.block_on(
            self.worker
                .run(move |store| store.open_launch(record, conversation, &Table, Utc::now())),
        )??;
        let unnamed = conversation.is_none();
        let ran = self.foreground(
            runtime,
            &screen,
            &start.folder,
            wrapper,
            endings,
            conversation,
        );
        if unnamed && ran.is_ok() {
            self.bind(runtime, driver);
        }
        let reason = EndReason::parse(match &ran {
            Ok(_) => "closed",
            Err(_) => "not-started",
        })?;
        let launch = self.launch;
        let ended = runtime.block_on(
            self.worker
                .run(move |store| store.end_launch(launch, &reason, Utc::now())),
        );
        if let Err(error) = settled(ended) {
            report(&error.context("recording the launch's end"));
        }
        ran
    }

    /// Bind the launch to the conversation its client opened without naming it first, as a new
    /// Codex thread, once `driver` can tell which; a launch that can't be bound records a
    /// report, and still ends.
    fn bind<D: Driver>(&self, runtime: &tokio::runtime::Runtime, driver: &mut D) {
        let launch = self.launch;
        let bound = match runtime.block_on(driver.bind()) {
            Ok(Some(handle)) => {
                let bound = settled(
                    runtime.block_on(
                        self.worker
                            .run(move |store| store.bind_launch(launch, handle, &Table)),
                    ),
                )
                .map(drop);
                if bound.is_ok() {
                    self.accept(runtime, handle);
                }
                bound
            }
            // The client was closed before it opened any conversation.
            Ok(None) => Ok(()),
            Err(error) => Err(anyhow::Error::new(error)),
        };
        if let Err(error) = bound {
            let error = error.context(format!(
                "the launch {launch} couldn't be bound to its {} conversation",
                D::CLIENT.product()
            ));
            report(&error);
            let failure = Failure {
                at: Utc::now(),
                session: None,
                tj_version: env!("CARGO_PKG_VERSION").to_owned(),
                client_version: None,
                command: format!("tj {}", D::CLIENT.as_str()),
                output: format!("{error:#}"),
            };
            if let Err(error) = runtime.block_on(self.worker.record(&failure)) {
                report(&anyhow::Error::new(error).context("recording the failure"));
            }
        }
    }

    /// Record what became of the held review notices: `prompted` once the client has started
    /// with them, or pending again when it never started.
    fn settle_held(&self, runtime: &tokio::runtime::Runtime, started: bool) {
        let claims = self.held.take();
        if claims.is_empty() {
            return;
        }
        let finished = runtime.block_on(self.worker.run(move |store| {
            claims.into_iter().try_for_each(|claim| {
                let outcome: Submission<NotStarted> = if started {
                    Ok(Receipt::Prompted)
                } else {
                    Err(Undelivered::Unsubmitted(NotStarted))
                };
                store.finish(claim, &outcome)
            })
        }));
        if let Err(error) = settled(finished) {
            report(&error.context("recording what became of the held review notices"));
        }
    }

    /// The handoff's recipient, `handle`, takes the item. When it can't, that is reported but
    /// the session goes on, since it is open either way.
    fn accept(&self, runtime: &tokio::runtime::Runtime, handle: Handle) {
        let Some(id) = self.transfer else {
            return;
        };
        let accepted = runtime.block_on(
            self.worker
                .run(move |store| store.accept_transfer(id, handle)),
        );
        if let Err(error) = settled(accepted) {
            report(&error.context(format!("the recipient couldn't take transfer {id}")));
        }
    }

    /// Run `screen` in `folder`, in the foreground in a process group of its own, recorded under
    /// `wrapper` so the runtime ends it if this process dies, until it exits or this process is
    /// asked to end; then end everything it started. Once the client has started, a handoff's
    /// recipient whose conversation is already known, `conversation`, takes the item.
    fn foreground(
        &self,
        runtime: &tokio::runtime::Runtime,
        screen: &Screen,
        folder: &Path,
        wrapper: Wrapper,
        endings: &Endings,
        conversation: Option<Handle>,
    ) -> Result<ExitCode> {
        let mut command = Command::new(&screen.program);
        command.args(&screen.arguments).current_dir(folder);
        // No parent session's markers: the client marks its own session.
        for marker in Caller::MARKERS {
            command.env_remove(marker);
        }
        command.envs(screen.environment.iter().map(|(name, value)| (name, value)));
        let mut child = Child::start(command, Seat::Terminal)?;
        self.settle_held(runtime, true);
        if let Some(handle) = conversation {
            self.accept(runtime, handle);
        }
        let group = child.group();
        let recorded = runtime.block_on(
            self.worker
                .run(move |store| store.record_group(wrapper, group)),
        );
        if let Err(error) = settled(recorded) {
            report(&error.context("recording the client's process group"));
        }
        let waited = child.wait_unless(endings);
        if let Err(error) = ending::end(vec![child]) {
            report(&anyhow::Error::new(error).context("ending what the client started"));
        }
        let forgot = runtime.block_on(self.worker.run(move |store| store.forget_group(group)));
        if let Err(error) = settled(forgot) {
            report(&error.context("forgetting the client's process group"));
        }
        Ok(match waited? {
            Some(status) => exit_code(status),
            None => ExitCode::from(ENDED),
        })
    }
}

impl Drop for Opened {
    /// The launch's files go once it has ended.
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.scratch)
            && error.kind() != io::ErrorKind::NotFound
        {
            report(&anyhow::Error::new(error).context(format!(
                "cannot remove the launch's folder {}",
                self.scratch.display()
            )));
        }
    }
}

/// The client never started, so a held notice didn't reach it.
#[derive(Debug, thiserror::Error)]
#[error("the client never started")]
struct NotStarted;

/// The value of work run on the store's worker, or why the work or the worker failed.
fn settled<T, E, W>(worked: Result<Result<T, E>, W>) -> Result<T>
where
    E: std::error::Error + Send + Sync + 'static,
    W: std::error::Error + Send + Sync + 'static,
{
    worked?.map_err(anyhow::Error::new)
}

/// Tell the developer about a failure that doesn't change how the session ended.
fn report(error: &anyhow::Error) {
    // A failed write is ignored, because nothing is left to report it to.
    let _ = writeln!(io::stderr().lock(), "tj: {error:#}");
}

/// The exit code `tj` passes on for a client that exited with `status`: its own, or 128 plus the
/// signal that ended it.
fn exit_code(status: ExitStatus) -> ExitCode {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return u8::try_from(signal)
            .ok()
            .and_then(|signal| 128_u8.checked_add(signal))
            .map_or(ExitCode::FAILURE, ExitCode::from);
    }
    status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from)
}
