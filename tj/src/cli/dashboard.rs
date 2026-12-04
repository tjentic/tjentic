//! `tj dashboard`: one live screen of every agent tab, in a Kitty tab of its own.

/// Drawing the screen and handling keys and clicks.
mod view;

use std::{
    ffi::OsStr,
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use clap::Args;
use tj_listener::{
    status::{DASHBOARD_VAR, Gatherer, Open},
    terminal::kitty::Kitty,
};

/// How often the tabs are read from Kitty and Claude.
const LOCAL_INTERVAL: Duration = Duration::from_secs(2);
/// How often GitHub is asked about the tabs' items.
const GITHUB_INTERVAL: Duration = Duration::from_secs(30);

/// Show every agent tab: what it's doing, its pull requests and what it needs from you.
///
/// Opens the dashboard as the first tab of this Kitty window, or switches to it when it is open.
#[derive(Args)]
pub(crate) struct Dashboard {
    /// Draw the dashboard in this terminal instead of opening its tab.
    #[arg(long)]
    here: bool,
    /// Open the dashboard's tab only if none is open, and don't switch to it.
    #[arg(long, conflicts_with = "here")]
    ensure: bool,
    /// Show the sessions under this folder. Defaults to the current folder.
    #[arg(long)]
    scope: Option<PathBuf>,
    /// The Claude Code profile folder. Defaults to `CLAUDE_CONFIG_DIR`, or `~/.claude`.
    #[arg(long)]
    claude_profile: Option<PathBuf>,
}

/// What the screen shows after one round.
pub(crate) struct Snapshot {
    pub(crate) tabs: Vec<Open>,
    pub(crate) local_error: Option<String>,
    pub(crate) github_at: Option<DateTime<Utc>>,
    pub(crate) github_error: Option<String>,
    pub(crate) taken_at: DateTime<Utc>,
}

impl Dashboard {
    pub(crate) fn run(self) -> Result<()> {
        let scope = match self.scope {
            Some(scope) => scope,
            None => std::env::current_dir()?,
        };
        let scope = scope
            .canonicalize()
            .with_context(|| format!("cannot resolve {}", scope.display()))?;
        let profile = match self.claude_profile {
            Some(profile) => profile,
            None => match std::env::var_os("CLAUDE_CONFIG_DIR") {
                Some(folder) => PathBuf::from(folder),
                None => dirs::home_dir().context("no home folder")?.join(".claude"),
            },
        };
        if self.here || !Kitty::reachable() {
            return draw(Gatherer::new(scope, profile));
        }
        let tabs = Kitty.tabs()?;
        if let Some(open) = tabs.iter().find(|t| {
            t.windows
                .iter()
                .any(|w| w.user_vars.contains_key(DASHBOARD_VAR))
        }) {
            if !self.ensure {
                Kitty.focus(open.id)?;
            }
            return Ok(());
        }
        let program = std::env::current_exe().context("cannot find tj-listener")?;
        let var = format!("{DASHBOARD_VAR}=1");
        let command = [
            program.as_os_str(),
            OsStr::new("dashboard"),
            OsStr::new("--here"),
            OsStr::new("--scope"),
            scope.as_os_str(),
            OsStr::new("--claude-profile"),
            profile.as_os_str(),
        ];
        Kitty.open_first("dashboard", &var, !self.ensure, &command)?;
        Ok(())
    }
}

/// Gather in the background and draw until the developer quits.
fn draw(mut gatherer: Gatherer) -> Result<()> {
    let (snapshots, received) = mpsc::channel();
    let (asks, asked) = mpsc::channel::<()>();
    let scope = gatherer.scope().to_path_buf();
    thread::spawn(move || {
        let mut github_due = Instant::now();
        loop {
            let now = Utc::now();
            let mut round = gatherer.local(now);
            if Instant::now() >= github_due {
                gatherer.refresh_github(now);
                round = gatherer.local(now);
                github_due = Instant::now() + GITHUB_INTERVAL;
            }
            let snapshot = Snapshot {
                tabs: round.tabs,
                local_error: round.local_error,
                github_at: gatherer.github_at,
                github_error: gatherer.github_error.clone(),
                taken_at: now,
            };
            if snapshots.send(snapshot).is_err() {
                return;
            }
            match asked.recv_timeout(LOCAL_INTERVAL) {
                // Asked to refresh now: GitHub too.
                Ok(()) => github_due = Instant::now(),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    view::run(&scope, &received, &asks)
}
