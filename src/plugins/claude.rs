//! Claude's plugins: the settings that turn them on in a repository, and its own record of the
//! ones it installed, which holds the plugins of other
//! marketplaces that the clone's personal layer selects: TJ doesn't pin those, so a session's
//! instructions take their always-on skills from where Claude keeps them.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use serde::{Deserialize, de::IgnoredAny};
use thiserror::Error;

use crate::{
    domain::plugin::Identity,
    project::selection::{ParseError, SettingsFile},
    worktree::Worktree,
};

/// Where a repository says which plugins Claude turns on.
pub(crate) const SETTINGS: SettingsFile = SettingsFile {
    folder: ".claude",
    name: "settings.json",
    enabled: Settings::enabled,
};

/// The parts of `.claude/settings.json` read here.
#[derive(Deserialize)]
struct Settings {
    #[serde(default, rename = "enabledPlugins")]
    plugins: BTreeMap<String, Switch>,
}

/// Claude turns a plugin on only for `true`; it accepts a list of versions and leaves it off.
#[derive(Deserialize)]
#[serde(untagged)]
enum Switch {
    Flag(bool),
    Other(IgnoredAny),
}

/// Claude's record, `plugins/installed_plugins.json` in its profile: each plugin's installs,
/// in the order Claude lists them.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Installs {
    #[serde(default)]
    plugins: BTreeMap<String, Vec<Record>>,
}

/// One install of a plugin.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    scope: Scope,
    install_path: PathBuf,
    /// The folder a project or local install was made in.
    project_path: Option<PathBuf>,
}

/// Where an install applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    /// Set by an administrator, ahead of every other.
    Managed,
    /// Every folder.
    User,
    /// The repository it was made in, from its committed settings.
    Project,
    /// The repository it was made in, for this user alone.
    Local,
    /// A scope this version of TJ doesn't know, whose install it leaves alone.
    #[serde(other)]
    Unknown,
}

impl Settings {
    fn enabled(text: &str) -> Result<BTreeSet<String>, ParseError> {
        // An empty file is no settings.
        if text.trim().is_empty() {
            return Ok(BTreeSet::new());
        }
        let settings: Self = serde_json::from_str(text).map_err(ParseError::Json)?;
        Ok(settings
            .plugins
            .into_iter()
            .filter(|(_, switch)| matches!(switch, Switch::Flag(true)))
            .map(|(identity, _)| identity)
            .collect())
    }
}

/// Claude's record of its installs can't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The file can't be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The file isn't the record Claude writes.
    #[error("{} is not Claude's record of its installs", .path.display())]
    Parse {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: serde_json::Error,
    },
}

impl Installs {
    /// Claude's record in its `profile`, empty when Claude has installed nothing.
    pub(crate) fn read(profile: &Path) -> Result<Self, ReadError> {
        let path = profile.join("plugins").join("installed_plugins.json");
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => return Err(ReadError::Read { path, source }),
        };
        serde_json::from_str(&text).map_err(|source| ReadError::Parse { path, source })
    }

    /// The folder of the install of `plugin` that Claude loads in `folder`: a managed one, or
    /// else the first that applies there, at user scope or made in the same repository. A
    /// project or local install applies throughout the repository it was made in, every
    /// worktree included, and not at all once its folder is gone.
    pub(crate) fn find(&self, plugin: &Identity, folder: &Path) -> Option<&Path> {
        let records = self.plugins.get(&plugin.to_string())?;
        let repository = folder.repository();
        let applies = |record: &&Record| match record.scope {
            Scope::Managed | Scope::User => true,
            Scope::Project | Scope::Local => {
                repository.is_some()
                    && record.project_path.as_deref().and_then(Path::repository) == repository
            }
            Scope::Unknown => false,
        };
        records
            .iter()
            .find(|record| record.scope == Scope::Managed)
            .or_else(|| records.iter().find(applies))
            .map(|record| record.install_path.as_path())
    }
}

#[ext(PathExt)]
impl Path {
    /// The Git folder shared by every worktree of the repository holding this folder, if any.
    fn repository(&self) -> Option<PathBuf> {
        let common = Worktree::discover(self).ok()?.common_dir().ok()?;
        Some(fs::canonicalize(&common).unwrap_or(common))
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    fn git_init(folder: &Path) {
        fs::create_dir_all(folder).unwrap();
        let status = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn installs(records: &serde_json::Value) -> Installs {
        serde_json::from_value(serde_json::json!({ "version": 2, "plugins": records })).unwrap()
    }

    fn notes() -> Identity {
        Identity::parse("notes@journal").unwrap()
    }

    fn identities(enabled: &[&str]) -> BTreeSet<String> {
        enabled
            .iter()
            .map(|&identity| identity.to_owned())
            .collect()
    }

    #[test]
    fn claude_turns_a_plugin_on_only_for_true() {
        let enabled = Settings::enabled(
            r#"{"permissions": {}, "enabledPlugins": {
                "example@tommystandards": true, "alpha@tommystandards": false, "omega@tommystandards": ["1.0.0"]}}"#,
        )
        .unwrap();

        assert_eq!(enabled, identities(&["example@tommystandards"]));
    }

    #[test]
    fn claude_settings_without_plugins_enable_none() {
        for text in ["", " \n", "{}", r#"{"model": "opus"}"#] {
            assert_eq!(Settings::enabled(text).unwrap(), identities(&[]));
        }
    }

    #[test]
    fn a_local_install_applies_in_its_repository_and_no_other() {
        let root = tempfile::tempdir().unwrap();
        let (mine, other) = (root.path().join("mine"), root.path().join("other"));
        git_init(&mine);
        git_init(&other);
        let record = installs(&serde_json::json!({
            "notes@journal": [
                {"scope": "local", "projectPath": mine, "installPath": "/cache/notes/1"}
            ]
        }));
        let below = mine.join("src");
        fs::create_dir_all(&below).unwrap();

        assert_eq!(
            record.find(&notes(), &below),
            Some(Path::new("/cache/notes/1"))
        );
        assert_eq!(record.find(&notes(), &other), None);
    }

    #[test]
    fn a_managed_install_comes_first_and_a_user_install_applies_everywhere() {
        let root = tempfile::tempdir().unwrap();
        let record = installs(&serde_json::json!({
            "notes@journal": [
                {"scope": "user", "installPath": "/cache/notes/user"},
                {"scope": "managed", "installPath": "/cache/notes/managed"}
            ],
            "voice@journal": [
                {"scope": "someday", "installPath": "/cache/voice/new"},
                {"scope": "user", "installPath": "/cache/voice/user"}
            ]
        }));

        assert_eq!(
            record.find(&notes(), root.path()),
            Some(Path::new("/cache/notes/managed"))
        );
        assert_eq!(
            record.find(&Identity::parse("voice@journal").unwrap(), root.path()),
            Some(Path::new("/cache/voice/user"))
        );
        assert_eq!(
            record.find(&Identity::parse("notes@elsewhere").unwrap(), root.path()),
            None
        );
    }

    #[test]
    fn a_profile_without_a_record_has_no_installs_and_a_broken_one_is_refused() {
        let profile = tempfile::tempdir().unwrap();
        assert!(Installs::read(profile.path()).unwrap().plugins.is_empty());

        let file = profile
            .path()
            .join("plugins")
            .join("installed_plugins.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "{\"plugins\": []}").unwrap();

        assert!(matches!(
            Installs::read(profile.path()),
            Err(ReadError::Parse { path, .. }) if path == file
        ));
    }
}
