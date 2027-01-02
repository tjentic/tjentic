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
    agents::{
        self, relay,
        trust::{Subject, Trust},
    },
    app,
    command::Group,
    domain::{
        client::Client,
        plugin::Selection,
        standards::{Skills, coverage::Listed},
    },
    folders::Folders,
    notes::session as notes,
    plugins::{
        revisions::Tree,
        upstream::{self, Upstream},
    },
    project::{pinned, selection::Checkout},
    update::program,
    worktree::{CommandExt as _, Worktree},
};

/// What setup says of a `tj` that runs from the folder Cargo built it in.
const DEVELOPMENT: &str = "Development build. Run the installed tj setup to configure apps";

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
    ) -> Result<Vec<Client>, Failure> {
        let installed = file_id::get_file_id(tj)?;
        let found = which::which("tj")
            .ok()
            .and_then(|path| file_id::get_file_id(&path).ok());
        if found != Some(installed) {
            if crate::development::is_running()? {
                if found.is_none() {
                    self.problem("No installed tj on PATH. Install TJ to configure apps");
                }
                self.note(DEVELOPMENT);
                return Ok(Vec::new());
            }
            self.problem(format!(
                "Put {} first on PATH and reopen your terminal",
                tj.parent()
                    .expect("an installed program has a folder")
                    .display()
            ));
            return Ok(Vec::new());
        }
        let relays = relay::ensure(tj)?;
        // Windows installs distinct copies, so check every name, including the source.
        let mut own = vec![installed, file_id::get_file_id(relay::source(tj))?];
        for relay in &relays {
            own.push(file_id::get_file_id(relay)?);
        }
        let mut programs = Vec::new();
        for (&client, relay) in Client::VARIANTS.iter().zip(relays) {
            match probe(client, &relay, directory, &own) {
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
            self.note(DEVELOPMENT);
        } else {
            app::setup(home, &programs, self);
        }
        Ok(programs.into_iter().map(|(client, _)| client).collect())
    }

    fn standards(
        &mut self,
        folders: &Folders,
        clients: &[Client],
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
        pinned::note(&selection, &mut notes::aloud)?;
        let personal: Vec<_> = selection.personal().map(|(id, _)| id.clone()).collect();
        let (pinned, listed) = self.pins(selection, folders.state()?, api)?;
        if !personal.is_empty() {
            let names = personal
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            for &client in clients {
                let product = client.product();
                match agents::check_personal(client, folders, directory, &personal, &pinned, &listed) {
                    Ok(true) => self.note(format!("Verified {names} in the terminal's {product} profile")),
                    Ok(false) => self.note(format!("{product} personal plugins unchecked ({names}). Only a running client can list the skills it loads")),
                    Err(error) => self.problem(format!("Cannot verify {product} personal plugins. {}", error.display_full())),
                }
            }
            self.note("Other profiles, including app-specific homes, are unchecked");
        }
        Ok(())
    }

    /// The skills of the selected pins that are always on, and those that say what they cover.
    fn pins(
        &mut self,
        selection: Selection,
        state: &Path,
        api: Option<&Url>,
    ) -> Result<(Skills, Vec<Listed>), Failure> {
        let mut pinned = Skills::new([]);
        let mut listed = Vec::new();
        if selection.is_empty() {
            self.note("This project selects no pinned plugins");
            return Ok((pinned, listed));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let upstream = Upstream::new(api, &selection, &stop)?;
        let prepared = upstream::prepare(selection, state, &upstream, &stop)?;
        if let Some(stale) = prepared.stale {
            self.note(format!(
                "Using the {} marketplace at {}, as last read, because {}",
                stale.marketplace,
                stale.commit.as_str(),
                stale.reason
            ));
        }
        pinned::note_unpinned(
            prepared.managed.marketplace(),
            &prepared.unpinned,
            &mut notes::aloud,
        )?;
        for copy in prepared.replicas {
            let skills = Tree::new(copy.revision().clone(), copy.folder()).skills()?;
            self.note(format!(
                "Verified {} ({} always-on skills)",
                copy.revision(),
                skills.always_on.len()
            ));
            for skill in &skills.unusable {
                self.note(skill.to_string());
            }
            pinned.add(skills.always_on)?;
            listed.extend(skills.listed);
        }
        Ok((pinned, listed))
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
    let never = AtomicBool::new(false);
    match trust.offer(&never) {
        Ok(true) => {
            let all = Subject::computer();
            report.note(format!(
                "You trust {all}. To take that back, answer \"No\" to this in a terminal{}",
                all.advice()
            ));
        }
        Ok(false) => {}
        Err(error) => {
            report.problem(error.display_full().to_string());
            return report;
        }
    }
    if let Err(error) = trust.admit(directory, &never) {
        report.problem(error.display_full().to_string());
        return report;
    }
    let clients = match program::installed()
        .map_err(Failure::from)
        .and_then(|tj| report.commands(&tj, directory, folders.home()))
    {
        Ok(clients) => clients,
        Err(error) => {
            report.problem(format!(
                "Check that tj-agent is installed beside tj or rerun the TJ installer. {}",
                error.display_full()
            ));
            Vec::new()
        }
    };
    if let Err(error) = trust.require(directory) {
        report.problem(error.display_full().to_string());
        return report;
    }
    match which::which("git") {
        Ok(git) => {
            report.note(format!("Git found at {}", git.display()));
            if let Err(error) = report.standards(folders, &clients, directory, api) {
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
    own: &[file_id::FileId],
) -> Result<Option<(PathBuf, &'static str)>, Failure> {
    let Some((path, login)) = agents::native(client)? else {
        return Ok(None);
    };
    if !path.is_absolute() {
        return Err("put the native CLI on PATH using an absolute directory".into());
    }
    if own.contains(&file_id::get_file_id(&path)?) {
        return Err("the native command points back to TJ".into());
    }
    let mut command = Command::new(relay);
    command
        .without_repository()
        .current_dir(directory)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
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
    // Wrappers can add diagnostics or forward the native banner on either stream.
    // Never echo their output, which can include profile or credential details.
    if ![output.stdout, output.stderr].iter().any(|bytes| {
        String::from_utf8_lossy(bytes)
            .lines()
            .any(|line| agents::version_banner(client, line))
    }) {
        return Err(format!("{client} --version returned no recognizable {client} version").into());
    }
    Ok(Some((path, login)))
}
