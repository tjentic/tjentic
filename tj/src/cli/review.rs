//! The `review` command: review a pull request's exact head, post the findings as a comment and
//! set the head's `review` status.

use std::{
    ffi::OsString,
    fs,
    io::Write,
    path::PathBuf,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail};
use clap::Args;
use tj_listener::{
    config,
    domain::{
        client::Client,
        lane::{Lane, Setting},
        plugin::{Name, Pin, Revision},
        review::{Procedure, Reviewer, Skill, Standards, Status, service},
        standards::Conventions,
    },
    escape::StrExt,
    github::pull::{Named, Pull},
    headless::{Pass, claude::Claude, codex::Codex},
    history::codex::AppServer,
    project,
    revisions::Tree,
    worktree::Worktree,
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
    pub(super) fn run(&self) -> ExitCode {
        self.review().unwrap_or_else(|error| {
            // A failed write is ignored, because nothing is left to report it to.
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                format!("{error:#}").for_terminal()
            );
            ExitCode::from(Status::Error.exit_code())
        })
    }

    fn review(&self) -> Result<ExitCode> {
        let interrupted = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&interrupted);
        ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst))
            .context("cannot handle Ctrl-C")?;
        let directory = std::env::current_dir().context("cannot read the current directory")?;
        let clone = Worktree::discover(&directory)
            .with_context(|| format!("{} is not in a Git clone", directory.display()))?;
        let named = Named::parse(&self.pull_request)?;
        let pull = Pull::read(&named, clone.root())?;
        let candidate = clone.fetch_pull(
            &pull.clone_url(),
            pull.number(),
            pull.base_head(),
            pull.head(),
        )?;
        let change = clone
            .change(&candidate)
            .context("cannot list the paths the pull request changes")?;
        let procedures = project::review::procedures(&clone, pull.base_head())?;
        let standards = self.standards(procedures.for_change(&change))?;
        let ladder = config::File::locate(
            std::env::var_os(config::File::VARIABLE),
            std::env::home_dir(),
        )?
        .ladder()?;
        let setting = ladder.setting(LANE, self.host);
        let scratch = scratch()?;
        let checkout = clone.detach(candidate.head(), &scratch.path().join("checkout"))?;
        if interrupted.load(Ordering::SeqCst) {
            bail!("the review was interrupted before it started");
        }
        let pass = Pass::new(
            checkout.root(),
            scratch.path(),
            Duration::from_secs(self.pass_seconds),
            interrupted,
        );
        let concluded = match self.host {
            Client::Claude => {
                let model = setting.family().to_string();
                let reviewer =
                    Reviewer::new(self.host, LANE, model.clone(), setting.effort().clone());
                let passes = Claude::new(pass, model, setting.effort().clone());
                service::review(&pull, &passes, &checkout, &candidate, &reviewer, &standards)?
            }
            Client::Codex => {
                let model = codex_release(setting)?;
                let reviewer =
                    Reviewer::new(self.host, LANE, model.clone(), setting.effort().clone());
                let passes = Codex::new(pass, model, setting.effort().clone());
                service::review(&pull, &passes, &checkout, &candidate, &reviewer, &standards)?
            }
        };
        // The checkout goes before its folder.
        drop(checkout);
        drop(scratch);
        writeln!(
            std::io::stdout().lock(),
            "{}\n{}",
            concluded.verdict.for_terminal(),
            concluded.comment.for_terminal()
        )
        .context("cannot print the result")?;
        Ok(ExitCode::from(concluded.status.exit_code()))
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

/// The newest release Codex offers of the lane's model family.
fn codex_release(setting: &Setting) -> Result<String> {
    let command = [OsString::from("codex")];
    let models = AppServer::start(&command, env!("CARGO_PKG_VERSION"))
        .and_then(|mut server| server.models())
        .context("cannot read Codex's models")?;
    Ok(setting
        .family()
        .newest(models.iter().map(String::as_str))?
        .to_owned())
}

/// A new folder for this review's checkout, files and TJ state, removed when dropped. It is in
/// the user's cache, since a checkout can be large.
fn scratch() -> Result<tempfile::TempDir> {
    let reviews = dirs::cache_dir()
        .context("cannot find your cache folder")?
        .join("tjentic")
        .join("reviews");
    fs::create_dir_all(&reviews).with_context(|| format!("cannot make {}", reviews.display()))?;
    let scratch = tempfile::Builder::new()
        .prefix("")
        .tempdir_in(&reviews)
        .with_context(|| format!("cannot make a folder in {}", reviews.display()))?;
    fs::create_dir(scratch.path().join("state"))
        .context("cannot make the review's state folder")?;
    Ok(scratch)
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
