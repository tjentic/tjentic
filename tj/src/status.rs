//! What every open agent tab is doing: Kitty's tabs, joined to the Claude process in each, its
//! saved conversation, and its tracker item on GitHub.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
};

use chrono::{DateTime, Utc};

use crate::{
    domain::status::{Activity, Item, Tab},
    github::activity,
    history::claude::{Live, Profile},
    terminal::kitty::{self, Kitty, TabId},
};

/// The Kitty variable that marks the dashboard's own tab.
pub const DASHBOARD_VAR: &str = "tj_dashboard";

/// An agent tab and the Kitty tab that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    /// What its session is doing.
    pub tab: Tab,
    /// Its Kitty tab, to switch to.
    pub kitty: TabId,
}

/// A GitHub repository as `owner` and `name`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Repository {
    /// Its owner.
    pub owner: String,
    /// Its name.
    pub name: String,
}

impl Repository {
    /// The repository a GitHub remote URL names: `https://github.com/o/r(.git)` or
    /// `git@github.com:o/r(.git)`.
    pub fn from_remote(url: &str) -> Option<Self> {
        let path = url
            .trim()
            .strip_prefix("https://github.com/")
            .or_else(|| url.trim().strip_prefix("git@github.com:"))
            .or_else(|| url.trim().strip_prefix("ssh://git@github.com/"))?;
        let path = path.strip_suffix(".git").unwrap_or(path);
        let (owner, name) = path.split_once('/')?;
        let valid = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        (valid(owner) && valid(name)).then(|| Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    /// The `owner/name` text.
    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    /// The item a tab title names in this repository, as `<name>#<number>`, such as
    /// `tjentic#319 Dashboard` in `tjentic/tjentic`.
    pub fn item_in(&self, title: &str) -> Option<u64> {
        let mut rest = title;
        while let Some(at) = rest.find('#') {
            let before = &rest[..at];
            let word_start = before
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .map_or(0, |i| i + 1);
            let after = &rest[at + 1..];
            let digits_end = after
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(after.len());
            if before[word_start..].eq_ignore_ascii_case(&self.name)
                && let Ok(number) = after[..digits_end].parse()
            {
                return Some(number);
            }
            rest = after;
        }
        None
    }
}

/// The repository a folder's `origin` remote names on GitHub, if any.
fn repository_of(directory: &Path) -> Option<Repository> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(["remote", "get-url", "origin"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| Repository::from_remote(&String::from_utf8_lossy(&output.stdout)))
        .flatten()
}

/// A folder as the dashboard names it: under the home folder, with `~`.
fn folder_name(directory: &Path) -> String {
    match dirs::home_dir().and_then(|home| directory.strip_prefix(home).ok().map(Path::to_owned)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => directory.display().to_string(),
    }
}

/// A tab found in Kitty, before GitHub is asked about its item.
struct Found {
    tab: Tab,
    kitty: TabId,
    repository: Option<Repository>,
    number: Option<u64>,
}

/// Gathers the tabs under one folder, keeping what changes slowly between rounds.
pub struct Gatherer {
    scope: PathBuf,
    profile: Profile,
    repositories: HashMap<PathBuf, Option<Repository>>,
    items: HashMap<(Repository, u64), Item>,
    /// The items the last local read found, by repository.
    wanted: HashMap<Repository, Vec<u64>>,
    /// When GitHub last answered.
    pub github_at: Option<DateTime<Utc>>,
    /// Why the last GitHub read failed, if it did.
    pub github_error: Option<String>,
}

/// What a round found.
pub struct Round {
    /// The agent tabs under the scope.
    pub tabs: Vec<Open>,
    /// Kitty or Claude could not be read, and why.
    pub local_error: Option<String>,
}

impl Gatherer {
    /// Gather the tabs whose sessions work in `scope` or below, with Claude's profile at
    /// `profile`.
    pub fn new(scope: PathBuf, profile: PathBuf) -> Self {
        Self {
            scope,
            profile: Profile::new(profile),
            repositories: HashMap::new(),
            items: HashMap::new(),
            wanted: HashMap::new(),
            github_at: None,
            github_error: None,
        }
    }

    /// The folder whose sessions are shown.
    pub fn scope(&self) -> &Path {
        &self.scope
    }

    fn repository(&mut self, directory: &Path) -> Option<Repository> {
        self.repositories
            .entry(directory.to_path_buf())
            .or_insert_with(|| repository_of(directory))
            .clone()
    }

    /// Read the tabs from Kitty and Claude, with the items GitHub last reported.
    pub fn local(&mut self, now: DateTime<Utc>) -> Round {
        let tabs = match Kitty.tabs() {
            Ok(tabs) => tabs,
            Err(error) => {
                return Round {
                    tabs: Vec::new(),
                    local_error: Some(format!("Kitty: {error}")),
                };
            }
        };
        let (live, mut local_error) = match self.profile.live() {
            Ok(live) => (live, None),
            Err(error) => (Vec::new(), Some(format!("Claude: {error}"))),
        };
        let changes = self.profile.last_changes().unwrap_or_else(|error| {
            local_error.get_or_insert(format!("Claude: {error}"));
            HashMap::new()
        });
        let live: HashMap<u32, Live> = live.into_iter().map(|l| (l.pid, l)).collect();
        let mut found = Vec::new();
        self.wanted.clear();
        for tab in tabs {
            if let Some(one) = self.found(tab, &live, &changes, now) {
                if let (Some(repository), Some(number)) = (&one.repository, one.number) {
                    let numbers = self.wanted.entry(repository.clone()).or_default();
                    if !numbers.contains(&number) {
                        numbers.push(number);
                    }
                }
                found.push(one);
            }
        }
        Round {
            tabs: found
                .into_iter()
                .map(|f| {
                    let mut tab = f.tab;
                    if let (Some(repository), Some(number)) = (f.repository, f.number) {
                        tab.item = self.items.get(&(repository, number)).cloned();
                    }
                    Open {
                        tab,
                        kitty: f.kitty,
                    }
                })
                .collect(),
            local_error,
        }
    }

    /// The agent tab a Kitty tab holds, if it holds one under the scope.
    fn found(
        &mut self,
        tab: kitty::Tab,
        live: &HashMap<u32, Live>,
        changes: &HashMap<uuid::Uuid, DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Option<Found> {
        if tab
            .windows
            .iter()
            .any(|w| w.user_vars.contains_key(DASHBOARD_VAR))
        {
            return None;
        }
        let mut seen = None;
        for window in &tab.windows {
            let claude = window
                .foreground_processes
                .iter()
                .find_map(|p| live.get(&p.pid));
            let commands = || {
                window
                    .foreground_processes
                    .iter()
                    .map(|p| &p.cmdline)
                    .chain([&window.cmdline])
                    .flatten()
            };
            seen = match claude {
                Some(live) => Some((
                    live.activity,
                    Some(live.session),
                    live.cwd.clone().unwrap_or_else(|| window.cwd.clone()),
                    live.reported_at,
                )),
                None if commands().any(|c| c.ends_with("codex")) => {
                    Some((Activity::Unknown, None, window.cwd.clone(), None))
                }
                // TJ's launcher still holds the tab, but its client has exited.
                None if commands().any(|c| c.contains("tjentic")) => {
                    Some((Activity::Exited, None, window.cwd.clone(), None))
                }
                None => continue,
            };
            break;
        }
        let (activity, session, directory, reported_at) = seen?;
        if !directory.starts_with(&self.scope) {
            return None;
        }
        let repository = self.repository(&directory);
        let number = repository.as_ref().and_then(|r| r.item_in(&tab.title));
        let changed = session.and_then(|s| changes.get(&s).copied());
        Some(Found {
            tab: Tab {
                project: repository
                    .as_ref()
                    .map_or_else(|| folder_name(&directory), Repository::slug),
                moved_at: changed.or(reported_at).unwrap_or(now),
                title: tab.title,
                directory,
                session,
                activity,
                item: None,
            },
            kitty: tab.id,
            repository,
            number,
        })
    }

    /// Ask GitHub about every item the last local read found, one query per repository.
    pub fn refresh_github(&mut self, now: DateTime<Utc>) {
        let wanted = std::mem::take(&mut self.wanted);
        let mut failure = None;
        for (repository, numbers) in &wanted {
            match activity::items(&repository.owner, &repository.name, numbers) {
                Ok(items) => {
                    for (number, item) in items {
                        self.items.insert((repository.clone(), number), item);
                    }
                }
                Err(error) => failure = Some(error.to_string()),
            }
        }
        if failure.is_none() {
            self.github_at = Some(now);
        }
        self.github_error = failure;
        self.wanted = wanted;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tjentic() -> Repository {
        Repository::from_remote("https://github.com/tjentic/tjentic.git\n").unwrap()
    }

    #[test]
    fn reads_https_and_ssh_remotes_and_refuses_others() {
        assert_eq!(tjentic().slug(), "tjentic/tjentic");
        assert_eq!(
            Repository::from_remote("git@github.com:o/r-1.git").map(|r| r.slug()),
            Some("o/r-1".to_owned())
        );
        assert_eq!(Repository::from_remote("https://gitlab.com/o/r"), None);
        assert_eq!(Repository::from_remote("https://github.com/o"), None);
    }

    #[test]
    fn a_title_names_an_item_only_with_its_repository_name() {
        let repo = tjentic();
        assert_eq!(repo.item_in("tjentic#319 Dashboard"), Some(319));
        assert_eq!(repo.item_in("TJentic#42 DONE resume"), Some(42));
        assert_eq!(repo.item_in("fix tjentic#7"), Some(7));
        assert_eq!(repo.item_in("marketplace#3 pins"), None);
        assert_eq!(repo.item_in("tjentic audit fixes"), None);
        assert_eq!(repo.item_in("tjentic#"), None);
    }
}
