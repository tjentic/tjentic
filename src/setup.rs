//! Prepare the local commands and verify the current project's standards without starting a chat.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use display_full_error::DisplayFullErrorExt as _;
use strum::VariantArray as _;
use url::Url;

use crate::{
    agents::{self, relay, trust::Trust},
    app,
    command::Group,
    domain::client::Client,
    folders::Folders,
    plugins::{
        revisions::Tree,
        upstream::{self, Upstream},
    },
    project::{pinned, selection::Checkout},
    update::program,
    worktree::{CommandExt as _, Worktree},
};

type Failure = Box<dyn std::error::Error + Send + Sync>;

/// Results for the machine and the project, including independent failures.
#[derive(Default)]
pub struct Report {
    lines: Vec<String>,
    failed: bool,
}

impl Report {
    /// User-facing checks and next steps, in the order attempted.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Whether all required steps succeeded.
    pub fn complete(&self) -> bool {
        !self.failed
    }

    pub(crate) fn note(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
    }

    pub(crate) fn problem(&mut self, line: impl Into<String>) {
        self.failed = true;
        self.note(line);
    }

    fn commands(
        &mut self,
        tj: &Path,
        directory: &Path,
        home: Option<&Path>,
    ) -> Result<(), Failure> {
        if which::which("tj")
            .ok()
            .and_then(|path| file_id::get_file_id(&path).ok())
            != Some(file_id::get_file_id(tj)?)
        {
            self.problem(format!(
                "Put {} first on PATH and reopen your terminal",
                tj.parent()
                    .expect("an installed program has a folder")
                    .display()
            ));
            return Ok(());
        }
        let relays = relay::ensure(tj)?;
        let mut programs = Vec::new();
        for (&client, relay) in Client::VARIANTS.iter().zip(relays) {
            match probe(client, &relay, directory) {
                Ok(Some((path, login))) => {
                    self.note(format!(
                        "tj {client} found {} through {}. If signed out, run {login}",
                        path.display(),
                        relay.display()
                    ));
                    programs.push((client, relay));
                }
                Ok(None) => self.note(format!(
                    "To use {}, install its native CLI and put {client} on PATH",
                    client.product()
                )),
                Err(error) => self.problem(format!(
                    "Cannot verify {client}. Check {client} --version and PATH. {}",
                    error.display_full()
                )),
            }
        }
        if programs.is_empty() {
            self.problem("No usable native CLI found. Install at least one and rerun tj setup");
        } else if crate::development::is_running()? {
            self.note("Development build. Run the installed tj setup to configure apps");
        } else {
            app::setup(home, &programs, self);
        }
        Ok(())
    }

    fn standards(
        &mut self,
        state: &Path,
        directory: &Path,
        api: Option<&Url>,
    ) -> Result<(), Failure> {
        let Some(worktree) = Worktree::discover_if_in_git(directory)? else {
            self.note("Outside Git. Run tj setup in a project to check its standards");
            return Ok(());
        };
        self.note(format!(
            "Checking standards for {}",
            worktree.root().display()
        ));
        let selection = Checkout::new(worktree).selection()?;
        pinned::print_notes(&selection)?;
        if selection.is_empty() {
            self.note("This project selects no pinned plugins");
            return Ok(());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let upstream = Upstream::new(api, &selection, &stop)?;
        let prepared = upstream::prepare(selection, state, &upstream, &stop)?;
        if let Some(stale) = prepared.stale {
            self.note(format!(
                "Using cached marketplace {} because {}",
                stale.commit.as_str(),
                stale.reason
            ));
        }
        for copy in prepared.replicas {
            let skills = Tree::new(copy.revision().clone(), copy.folder()).skills()?;
            self.note(format!(
                "Verified {} ({} always-on skills)",
                copy.revision(),
                skills.always_on.len()
            ));
        }
        Ok(())
    }
}

/// Ask only for outstanding trust decisions, then check commands and pins independently.
pub fn run(folders: &Folders, directory: &Path, api: Option<&Url>) -> Report {
    let mut report = Report::default();
    let state = match folders.state() {
        Ok(state) => state,
        Err(error) => {
            report.problem(error.to_string());
            return report;
        }
    };
    let trust = Trust::new(state, folders.home(), agents::files());
    if let Err(error) = trust.admit(directory, &AtomicBool::new(false)) {
        report.problem(error.display_full().to_string());
        return report;
    }
    if let Err(error) = program::installed()
        .map_err(Failure::from)
        .and_then(|tj| report.commands(&tj, directory, folders.home()))
    {
        report.problem(format!(
            "Check that tj-agent is installed beside tj or rerun the TJ installer. {}",
            error.display_full()
        ));
    }
    if let Err(error) = trust.require(directory) {
        report.problem(error.display_full().to_string());
        return report;
    }
    match which::which("git") {
        Ok(git) => {
            report.note(format!("Git found at {}", git.display()));
            if let Err(error) = report.standards(state, directory, api) {
                report.problem(format!("Could not verify standards. Check tj selection and access to the selected plugins. {}", error.display_full()));
            }
        }
        Err(_) => report.problem("Install Git and put git on PATH, then rerun tj setup"),
    }
    report.note(
        "Setup checks configuration only. Sign-in and first-request delivery remain untested",
    );
    report
}

fn probe(
    client: Client,
    relay: &Path,
    directory: &Path,
) -> Result<Option<(PathBuf, &'static str)>, Failure> {
    let Some((path, login)) = agents::native(client)? else {
        return Ok(None);
    };
    if !path.is_absolute() {
        return Err("put the native CLI on PATH using an absolute directory".into());
    }
    if file_id::get_file_id(&path)? == file_id::get_file_id(relay)? {
        return Err("the native command points back to TJ".into());
    }
    let mut command = Command::new(relay);
    command
        .without_repository()
        .current_dir(directory)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let output = Group::new(command)
        .spawn()?
        .output_until(Duration::from_secs(15), &AtomicBool::new(false))?
        .ok_or("the version check timed out")?;
    if !output.status.success() {
        return Err(format!(
            "{} --version exited with {}",
            relay.display(),
            output.status
        )
        .into());
    }
    Ok(Some((path, login)))
}
