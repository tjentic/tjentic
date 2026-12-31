//! What would stop Claude Code from opening a session that nobody watches: the questions it asks
//! first, and a personal plugin it hasn't installed.

/// Claude's own trust question, answered with your yes to TJ.
pub mod consent;

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use icu_normalizer::ComposingNormalizerBorrowed;
use serde_json::Value;

use super::SettingsFile;
use crate::{
    domain::{client::Client, plugin::Identity, usage::ports::OpenError},
    plugins::claude::{Installs, ReadError},
    worktree::{DiscoverError, GitError, Worktree},
};

/// The field of a project in Claude's record that says the user trusts it.
const TRUSTED: &str = "hasTrustDialogAccepted";

/// The permission mode Claude asks the user to accept once.
const BYPASS: &str = "bypassPermissions";

/// Whether a stop could be told.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Claude's settings, or its record of the user's answers, couldn't be read.
    #[error("cannot read {}", .path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The folder's worktree couldn't be told.
    #[error(transparent)]
    Worktree(#[from] DiscoverError),
    /// The repository's main worktree couldn't be told.
    #[error(transparent)]
    Repository(#[from] GitError),
    /// Claude's record of its installed plugins couldn't be read.
    #[error(transparent)]
    Installs(#[from] ReadError),
}

/// A Claude session to open in a folder.
#[derive(Debug, Clone, Copy)]
pub struct Session<'a> {
    /// Claude's profile.
    pub profile: &'a Path,
    /// The file where Claude records the user's answers.
    pub record: &'a Path,
    /// The folder it opens in.
    pub folder: &'a Path,
    /// The permission mode TJ starts it in, or `None` for the one Claude's settings give.
    pub permission_mode: Option<&'a str>,
}

/// What the settings file `path` holds, or null without one.
fn read(path: PathBuf) -> Result<Value, Error> {
    SettingsFile(path.clone())
        .value()
        .map_err(|source| Error::File { path, source })
}

/// `folder` as its links lead, which is how Claude names the one it starts in.
fn without_links(folder: &Path) -> Result<PathBuf, Error> {
    dunce::canonicalize(folder).map_err(|source| Error::File {
        path: folder.to_path_buf(),
        source,
    })
}

/// Where Claude keeps the user's answer for `folder`, a path without links that `worktree` holds:
/// the repository's main worktree, or for a bare one its Git folder, or the folder that holds that
/// as `.git`. Outside Git, the folder itself.
fn root(folder: &Path, worktree: Option<&Worktree>) -> Result<PathBuf, Error> {
    let Some(worktree) = worktree else {
        return Ok(folder.to_path_buf());
    };
    let common = worktree.common_dir()?;
    // A submodule's Git folder is inside another repository's, but Claude goes by its own root.
    if worktree.git_dir() == common {
        return Ok(worktree.root().to_path_buf());
    }
    Ok(worktree.main_root()?.unwrap_or(common))
}

/// Whether `git`, a Git folder that worktrees share, is one whose own path every Claude keeps the
/// answer under. Claude Code 2.1.358 puts `worktrees:` before any other, and 2.1.332 doesn't.
fn is_named_for_git(git: &Path) -> bool {
    let name = git.file_name().unwrap_or_default();
    let is_submodule = || git.iter().any(|part| part == ".git");
    name == ".bare" || name.as_encoded_bytes().ends_with(b".git") || is_submodule()
}

/// How Claude names `folder` in its file: with `/` on every platform, and in composed characters.
///
/// `None` where it can't be told: the name isn't text, or composing changes it on a system where
/// that names another folder. Claude 2.1.332 on Linux then asks, even with the composed name there.
fn key(folder: &Path) -> Option<String> {
    let text = folder.to_str()?;
    let composed = ComposingNormalizerBorrowed::new_nfc().normalize(text);
    if composed != text && !cfg!(target_os = "macos") {
        return None;
    }
    Some(if cfg!(windows) {
        composed.replace('\\', "/")
    } else {
        composed.into_owned()
    })
}

/// The older file in `profile` that Claude reads in place of its record while it holds anything.
fn older(profile: &Path) -> Option<PathBuf> {
    let file = profile.join(".config.json");
    fs::metadata(&file)
        .is_ok_and(|found| found.is_file() && found.len() > 0)
        .then_some(file)
}

impl Session<'_> {
    /// What stops it, once its clone's personal layer selects the plugins `personal`.
    ///
    /// # Errors
    ///
    /// [`Error`] when that can't be told.
    pub fn stop<'a>(
        &self,
        personal: impl IntoIterator<Item = &'a Identity>,
    ) -> Result<Option<OpenError>, Error> {
        let answers = read(older(self.profile).unwrap_or_else(|| self.record.to_path_buf()))?;
        if !self.trusted(&answers)? {
            return Ok(Some(OpenError::Untrusted {
                client: Client::Claude,
                folder: self.folder.to_path_buf(),
            }));
        }
        if self.asks_to_bypass(&answers)? {
            return Ok(Some(OpenError::Bypass));
        }
        let installs = Installs::read(self.profile)?;
        Ok(personal
            .into_iter()
            .find(|plugin| installs.find(plugin, self.folder).is_none())
            .map(|plugin| OpenError::NotInstalled {
                plugin: plugin.clone(),
                profile: self.profile.to_path_buf(),
            }))
    }

    /// Whether the user trusted the folder before, as Claude 2.1.332 takes their answers: for
    /// where it keeps the folder's, as [`root`] says, or for the folder or one above it, in a
    /// repository up to its own worktree's root.
    fn trusted(&self, answers: &Value) -> Result<bool, Error> {
        let Some(projects) = answers.get("projects").and_then(Value::as_object) else {
            return Ok(false);
        };
        let folder = without_links(self.folder)?;
        let worktree = Worktree::discover_if_in_git(&folder)?;
        let root = root(&folder, worktree.as_ref())?;
        let candidates: Vec<PathBuf> = folder
            .ancestors()
            .take_while(|folder| {
                worktree
                    .as_ref()
                    .is_none_or(|worktree| folder.starts_with(worktree.root()))
            })
            .chain([root.as_path()])
            .filter_map(|folder| key(folder).map(PathBuf::from))
            .collect();
        Ok(projects
            .iter()
            .filter(|(_, project)| project[TRUSTED] == true)
            .any(|(trusted, _)| candidates.iter().any(|folder| folder == Path::new(trusted))))
    }

    /// Whether it opens in the mode that skips every permission, which the user hasn't accepted.
    ///
    /// A repository's own settings can choose another mode, but Claude ignores that one there.
    fn asks_to_bypass(&self, answers: &Value) -> Result<bool, Error> {
        let given = |settings: &Value| {
            settings["permissions"]["defaultMode"]
                .as_str()
                .map(str::to_owned)
        };
        let settings = read(self.profile.join("settings.json"))?;
        let mut mode = self.permission_mode.map(str::to_owned);
        for name in ["settings.local.json", "settings.json"] {
            if mode.is_none() {
                let own = read(self.folder.join(".claude").join(name))?;
                mode = given(&own).filter(|mode| mode != BYPASS);
            }
        }
        let mode = mode.or_else(|| given(&settings));
        Ok(mode.as_deref() == Some(BYPASS)
            && settings["skipDangerousModePermissionPrompt"] != true
            // Where Claude kept the answer before its settings did.
            && answers["bypassPermissionsModeAccepted"] != true)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use serde_json::json;

    use super::*;

    /// A profile with the settings `settings`, whose user trusts `trusted`.
    struct Profile {
        folder: tempfile::TempDir,
    }

    impl Profile {
        fn new(trusted: Option<&Path>, settings: &Value) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let mut projects = serde_json::Map::new();
            if let Some(trusted) = trusted {
                projects.insert(
                    trusted.to_str().unwrap().to_owned(),
                    json!({"hasTrustDialogAccepted": true}),
                );
            }
            let answers = json!({"projects": projects});
            fs::write(folder.path().join("answers.json"), answers.to_string()).unwrap();
            fs::write(folder.path().join("settings.json"), settings.to_string()).unwrap();
            Self { folder }
        }

        /// What stops a session in `folder`, opened in the mode `mode`.
        fn stop(&self, folder: &Path, mode: Option<&str>, plugins: &[Identity]) -> String {
            Session {
                profile: self.folder.path(),
                record: &self.folder.path().join("answers.json"),
                folder,
                permission_mode: mode,
            }
            .stop(plugins)
            .unwrap()
            .map_or_default(|stop| stop.to_string())
        }
    }

    fn git(folder: &Path, arguments: &[&str]) {
        let user = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
        let status = Command::new("git")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .arg("-C")
            .arg(folder)
            .args(user)
            .args(arguments)
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn a_repository_is_trusted_by_its_main_worktree_and_never_by_a_folder_above_it() {
        let root = tempfile::tempdir().unwrap();
        let above: PathBuf = dunce::canonicalize(root.path()).unwrap();
        let (main, linked, plain) = (
            above.join("main"),
            above.join("linked"),
            above.join("plain"),
        );
        fs::create_dir_all(&plain).unwrap();
        fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-q"]);
        git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git(&main, &["worktree", "add", "-q", linked.to_str().unwrap()]);
        // A bare repository has no main worktree, so Claude takes its Git folder.
        let (bare, of_bare) = (above.join("app.git"), above.join("feature"));
        let from = main.to_str().unwrap();
        git(
            &above,
            &["clone", "-q", "--bare", from, bare.to_str().unwrap()],
        );
        let added = [
            "worktree",
            "add",
            "-q",
            "-b",
            "feature",
            of_bare.to_str().unwrap(),
        ];
        git(&bare, &added);
        for (trusted, folder, opens) in [
            (&bare, &of_bare, true),
            (&main, &of_bare, false),
            (&main, &main, true),
            (&main, &linked, true),
            (&linked, &linked, true),
            (&linked, &main, false),
            (&above, &main, false),
            (&above, &linked, false),
            (&above, &plain, true),
            (&plain, &above, false),
        ] {
            let stop = Profile::new(Some(trusted), &json!({})).stop(folder, None, &[]);

            assert_eq!(stop.is_empty(), opens, "{trusted:?} {folder:?}: {stop}");
        }
        let stop = Profile::new(None, &json!({})).stop(&plain, None, &[]);
        assert_ne!(stop, "");
    }

    #[test]
    fn a_mode_the_user_never_accepted_and_a_plugin_claude_lacks_stop_it() {
        let folder = tempfile::tempdir().unwrap();
        let folder = dunce::canonicalize(folder.path()).unwrap();
        let accepted = json!({"skipDangerousModePermissionPrompt": true});
        let own = json!({"permissions": {"defaultMode": BYPASS}});
        for (settings, mode, asks) in [
            (json!({}), Some(BYPASS), true),
            (accepted, Some(BYPASS), false),
            (own.clone(), None, true),
            (own.clone(), Some("plan"), false),
        ] {
            let stop = Profile::new(Some(&folder), &settings).stop(&folder, mode, &[]);

            assert_eq!(
                stop.contains("bypassPermissions"),
                asks,
                "{settings}: {stop}"
            );
        }
        // The repository's settings choose another mode, but never this one.
        fs::create_dir(folder.join(".claude")).unwrap();
        for (mode, asks) in [(BYPASS, true), ("plan", false)] {
            let project = json!({"permissions": {"defaultMode": mode}});
            fs::write(folder.join(".claude/settings.json"), project.to_string()).unwrap();
            let users = [(&own, asks), (&json!({}), false)];
            for (settings, asks) in users {
                let stop = Profile::new(Some(&folder), settings).stop(&folder, None, &[]);

                assert_eq!(
                    stop.contains("bypassPermissions"),
                    asks,
                    "{mode} {settings}: {stop}"
                );
            }
        }
        let plugin = [Identity::parse("notes@elsewhere").unwrap()];
        let stop = Profile::new(Some(&folder), &json!({})).stop(&folder, None, &plugin);
        assert!(
            stop.contains("claude plugin install notes@elsewhere"),
            "{stop}"
        );
    }
}
