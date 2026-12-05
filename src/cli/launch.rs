//! Opening a client's own screen, the session service every launcher runs: `tj claude` now,
//! and `tj codex` and `tj recover <id>` through the same [`Driver`] port.

use std::{
    fs,
    io::{self, Write as _},
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus},
};

use anyhow::{Context, Result, anyhow, bail};
use chrono::Utc;
use easy_ext::ext;
use newtype_uuid::TypedUuid;
use tj::{
    domain::{
        plugin::{
            Selection,
            service::{Ports, Prepared, prepare},
        },
        report::{Failure, ports::Reports as _},
        session::{
            Caller, Conversation, EndReason, Launch, Placement, Screen, Start, Title, Wrapper,
            ports::Driver,
        },
        standards::Conventions,
    },
    github,
    ipc::link::{Copies, Link},
    marketplace::remote::{Followed, Remote},
    processes::{
        Table,
        child::{Child, Seat},
        ending,
        signals::Endings,
    },
    project::selection::Checkout,
    revisions::{Tree, copies::Archives},
    sqlite::{Store, worker::Worker},
    worktree::Worktree,
};
use url::Url;

use super::{Invocation, Service, selection, tokio, update};

/// The exit code of a session TJ was asked to end: the client was ended with `SIGTERM`, so
/// 128 plus its number, as a shell gives it.
const ENDED: u8 = 128 + 15;

/// The variable naming the GitHub API TJ reads the marketplace and the plugins' tarballs from,
/// in place of github.com's, as for a test's local GitHub or a mirror.
const GITHUB_API: &str = "TJ_GITHUB_API";

/// The GitHub API to read the marketplace and the tarballs from: [`GITHUB_API`]'s, or
/// github.com's.
fn github_api() -> Result<Url> {
    let api = std::env::var(GITHUB_API).unwrap_or_else(|_| Remote::GITHUB.to_owned());
    Url::parse(&api).with_context(|| format!("{api:?} is not the URL of a GitHub API"))
}

/// What a launch opens: which conversation, in which folder, and how the tab is named.
pub(super) struct Opening {
    /// The conversation.
    pub(super) conversation: Conversation,
    /// The folder the client starts in.
    pub(super) folder: PathBuf,
    /// The tab's title, if TJ named it.
    pub(super) title: Option<Title>,
}

/// Open `opening` in `driver`'s client, from the command `command` (`tj <command>`): make sure
/// this build is current, reach the runtime, hold the selected plugins at their pins, record the
/// launch, and run the client's own screen in the foreground until it exits, ending everything
/// it started. Returns the client's exit code, or 128 plus the signal that ended it.
pub(super) fn open<D: Driver>(
    mut driver: D,
    opening: Opening,
    command: &str,
    invocation: &Invocation,
) -> Result<ExitCode> {
    let state = invocation.folders.state()?;
    if let ControlFlow::Break(code) =
        update::require_current(Some(state), command, ExitCode::FAILURE)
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
    let worker = Worker::spawn(Store::open(state)?)?;
    let worktree = Worktree::discover(&opening.folder).ok();
    let admitted = runtime.block_on(driver.admits(&opening.folder))?;
    let selection = match &worktree {
        Some(tree) if admitted => Checkout::new(tree.clone()).selection()?,
        // Outside Git, or where the client won't load the repository's own selection, a session
        // loads only the plugins TJ requires.
        _ => Selection::required(),
    };
    selection::print_notes(&selection)?;
    let token = github::Client.token();
    let api = github_api()?;
    let copies = Copies::new(
        service.connector()?,
        Archives::new(api.clone(), token.clone()),
    );
    let pins = Followed::new(Remote::new(api, token), &worker);
    let prepared: Prepared = runtime.block_on(prepare(
        selection,
        &driver.place(),
        Ports {
            pins: &pins,
            revisions: &copies,
            reports: &worker,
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
    let opened = Opened {
        launch,
        scratch,
        worker,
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
            setting: None,
            title: opening.title,
            scratch: opened.scratch.clone(),
        },
        worktree.map(|tree| tree.root().to_path_buf()),
        &endings,
    );
    drop(link);
    ran
}

/// A launch from the moment it has a scratch folder, which it removes however it ends.
struct Opened {
    launch: TypedUuid<Launch>,
    scratch: PathBuf,
    worker: Worker,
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
        let ran = self.foreground(runtime, &screen, &start.folder, wrapper, endings);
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
        if let Err(error) = ended.settled() {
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
            Ok(Some(handle)) => runtime
                .block_on(
                    self.worker
                        .run(move |store| store.bind_launch(launch, handle, &Table)),
                )
                .settled()
                .map(drop),
            Ok(None) => Err(anyhow!("no one conversation could be told for it")),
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

    /// Run `screen` in `folder`, in the foreground in a process group of its own, recorded under
    /// `wrapper` so the runtime ends it if this process dies, until it exits or this process is
    /// asked to end; then end everything it started.
    fn foreground(
        &self,
        runtime: &tokio::runtime::Runtime,
        screen: &Screen,
        folder: &Path,
        wrapper: Wrapper,
        endings: &Endings,
    ) -> Result<ExitCode> {
        let mut command = Command::new(&screen.program);
        command.args(&screen.arguments).current_dir(folder);
        // No parent session's markers: the client marks its own session.
        for marker in Caller::MARKERS {
            command.env_remove(marker);
        }
        command.envs(screen.environment.iter().map(|(name, value)| (name, value)));
        let mut child = Child::start(command, Seat::Terminal)?;
        let group = child.group();
        let recorded =
            runtime.block_on(self.worker.run(move |store| store.record_group(wrapper, group)));
        if let Err(error) = recorded.settled() {
            report(&error.context("recording the client's process group"));
        }
        let waited = child.wait_unless(endings);
        if let Err(error) = ending::end(vec![child]) {
            report(&anyhow::Error::new(error).context("ending what the client started"));
        }
        let forgot = runtime.block_on(self.worker.run(move |store| store.forget_group(group)));
        if let Err(error) = forgot.settled() {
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

/// The result of work run on the store's worker: the work's own, or the worker's failure.
#[ext(WorkedExt)]
impl<T, E, W> Result<Result<T, E>, W>
where
    E: std::error::Error + Send + Sync + 'static,
    W: std::error::Error + Send + Sync + 'static,
{
    /// The work's value, or why the work or the worker failed.
    fn settled(self) -> Result<T> {
        self?.map_err(anyhow::Error::new)
    }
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
