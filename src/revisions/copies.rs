use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};
use flate2::read::GzDecoder;
use sha2::{Digest as _, Sha256};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use thiserror::Error;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};
use url::Url;

use crate::{
    domain::plugin::{
        Plugin, Source,
        ports::{FetchError, Shelf},
        replica::{Contents, Difference, Digest, File, Generation, Place, Replica},
    },
    folders::PathExt as _,
    sqlite::{
        ReadError, StorageError, Store,
        plugins::{Hold, SavedCopy},
    },
};

/// Where revisions are downloaded from: GitHub's REST API, which sends a repository's tarball
/// at a commit, with your token when there is one.
#[derive(Debug, Clone)]
pub struct Archives {
    api: Url,
    token: Option<String>,
    agent: Agent,
}

/// The largest tarball TJ unpacks.
const LIMIT: u64 = 256 * 1024 * 1024;

impl Archives {
    /// GitHub's API.
    pub const GITHUB: &str = "https://api.github.com/";

    /// Download from the API at `api`, such as [`Self::GITHUB`], sending `token` when given.
    pub fn new(api: Url, token: Option<String>) -> Self {
        // The platform's roots, as `gh` uses, so a proxy's or a company's root is trusted too.
        let config = Agent::config_builder()
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .timeout_global(Some(Duration::from_mins(5)))
            .http_status_as_error(false)
            .build();
        Self {
            api,
            token,
            agent: Agent::new_with_config(config),
        }
    }

    /// The API this downloads from.
    pub fn api(&self) -> &Url {
        &self.api
    }

    /// The token this sends, if any.
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// The tarball of `source`'s repository at `commit`.
    fn download(&self, source: &Source, commit: &str) -> Result<impl Read + use<>, String> {
        let repository = source.repository();
        let url = self
            .api
            .join(&format!(
                "repos/{}/{}/tarball/{commit}",
                repository.owner(),
                repository.name()
            ))
            .map_err(|error| error.to_string())?;
        let mut request = self
            .agent
            .get(url.as_str())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "tjentic");
        if let Some(token) = &self.token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let response = request.call().map_err(|error| format!("{url}: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("{url} answered {}", response.status()));
        }
        Ok(response
            .into_body()
            .into_with_config()
            .limit(LIMIT)
            .reader())
    }
}

/// Why the copies couldn't be read or written.
#[derive(Debug, Error)]
pub enum ShelfError {
    /// A file or folder couldn't be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// It.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A file or folder couldn't be written, moved or removed.
    #[error("cannot write {}", .path.display())]
    Write {
        /// It.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The store couldn't be read.
    #[error(transparent)]
    Stored(#[from] ReadError),
    /// The store couldn't be written.
    #[error(transparent)]
    Store(#[from] StorageError),
}

/// Why a tarball couldn't be unpacked.
#[derive(Debug, Error)]
enum UnpackError {
    #[error("the tarball can't be read: {0}")]
    Tarball(io::Error),
    #[error("the tarball has no files in {0}")]
    Empty(String),
    #[error(transparent)]
    Copies(ShelfError),
}

/// The plugin copies the runtime writes for one state folder, and the process that holds the
/// ones it is given. Only the runtime makes one, one at a time.
pub struct Copies<'a> {
    store: &'a mut Store,
    state: PathBuf,
    key: String,
    archives: &'a Archives,
    holder: Holder,
    now: fn() -> DateTime<Utc>,
}

/// A running process, by its ID and when it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder {
    process: u32,
    started: u64,
}

impl Holder {
    /// The running process `process`, or `None` when none runs with that ID.
    pub fn running(process: u32) -> Option<Self> {
        let pid = Pid::from_u32(process);
        let mut system = System::new().ok()?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            false,
            ProcessRefreshKind::nothing(),
        );
        let started = system.process(pid)?.start_time();
        Some(Self { process, started })
    }

    /// Whether this process still runs: its ID names a process that started when it did.
    fn alive(self) -> bool {
        Self::running(self.process) == Some(self)
    }
}

/// The copies of one state folder's runtime.
impl<'a> Copies<'a> {
    /// The copies of the state folder `state`, whose runtime is named by `key`, recorded in
    /// `store`, downloaded from `archives` and held for `holder`.
    pub fn new(
        store: &'a mut Store,
        state: &Path,
        key: &str,
        archives: &'a Archives,
        holder: Holder,
        now: fn() -> DateTime<Utc>,
    ) -> Self {
        Self {
            store,
            state: state.to_path_buf(),
            key: key.to_owned(),
            archives,
            holder,
            now,
        }
    }

    /// TJ's own folder of copies.
    fn own(&self) -> PathBuf {
        self.state.join("revisions")
    }

    /// Where TJ's own copies are unpacked before they are moved into place.
    fn own_staging(&self) -> PathBuf {
        self.state.join("revisions-staging")
    }

    /// The Codex profile `home`'s plugin cache.
    fn cache(home: &Path) -> PathBuf {
        home.join("plugins").join("cache")
    }

    /// Where this state folder's copies for the Codex profile `home` are written before they
    /// are moved into its cache.
    fn codex_staging(&self, home: &Path) -> PathBuf {
        home.join("plugins")
            .join(format!("tj-staging-{}", self.key))
    }

    /// The marketplace name prefix of this state folder's Codex copies.
    fn prefix(&self) -> String {
        format!("tj-{}-", self.key)
    }

    /// The marketplace Codex knows the copy numbered `generation` by.
    fn marketplace(&self, generation: Generation) -> String {
        format!("{}{generation}", self.prefix())
    }

    fn replica(&self, record: SavedCopy) -> Replica {
        let (place, marketplace) = match record.codex_home {
            None => (Place::Own, None),
            Some(home) => (
                Place::Codex(home),
                Some(self.marketplace(record.generation)),
            ),
        };
        Replica::new(
            record.generation,
            record.revision,
            place,
            record.folder,
            marketplace,
        )
    }

    /// Remove what a crash or a reset left behind, then every copy no process holds that isn't
    /// the newest of its plugin in its place. `homes` are Codex profiles to sweep besides those
    /// the store names. A staging folder is removed only here, while no copy is being written.
    ///
    /// Clearing is best effort: what can't be removed is left for the next sweep and returned,
    /// so one stuck folder never stops a session getting its plugins.
    pub fn sweep(&mut self, homes: &[PathBuf]) -> Vec<ShelfError> {
        let mut problems = Vec::new();
        let saved = match self.store.copies() {
            Ok(saved) => saved,
            Err(error) => return vec![error.into()],
        };
        let mut codex: BTreeSet<PathBuf> = homes.iter().cloned().collect();
        codex.extend(saved.iter().filter_map(|each| each.codex_home.clone()));
        let mut note = |result: Result<(), ShelfError>| {
            if let Err(error) = result {
                problems.push(error);
            }
        };
        note(remove(&self.own_staging()));
        for home in &codex {
            note(remove(&self.codex_staging(home)));
        }
        // Rows whose folder is gone.
        let mut kept = Vec::new();
        for copy in saved {
            match fs::metadata(&copy.folder) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    note(self.store.forget_copy(copy.generation).map_err(Into::into));
                }
                // A folder TJ can't look at now may still be in use, so its row stays.
                Err(source) => {
                    note(Err(ShelfError::Read {
                        path: copy.folder.clone(),
                        source,
                    }));
                    kept.push(copy);
                }
                Ok(_) => kept.push(copy),
            }
        }
        // Folders without a row, which TJ can't vouch for.
        let known: BTreeSet<&Path> = kept.iter().map(|each| each.folder.as_path()).collect();
        match children(&self.own()) {
            Ok(plugins) => {
                for plugin in plugins {
                    match children(&plugin) {
                        Ok(folders) => {
                            for folder in folders
                                .iter()
                                .filter(|each| !known.contains(each.as_path()))
                            {
                                note(remove(folder));
                            }
                        }
                        Err(error) => note(Err(error)),
                    }
                }
            }
            Err(error) => note(Err(error)),
        }
        let prefix = self.prefix();
        let known_marketplaces: BTreeSet<&Path> = kept
            .iter()
            .filter(|each| each.codex_home.is_some())
            .filter_map(|each| each.folder.parent()?.parent())
            .collect();
        for home in &codex {
            match children(&Self::cache(home)) {
                Ok(marketplaces) => {
                    for marketplace in marketplaces {
                        let ours = marketplace
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.starts_with(&prefix));
                        if ours && !known_marketplaces.contains(marketplace.as_path()) {
                            note(remove(&marketplace));
                        }
                    }
                }
                Err(error) => note(Err(error)),
            }
        }
        note(self.release_gone());
        let held: BTreeSet<Generation> = match self.store.holds() {
            Ok(holds) => holds
                .iter()
                .map(|Hold { generation, .. }| *generation)
                .collect(),
            Err(error) => {
                note(Err(error.into()));
                return problems;
            }
        };
        // The newest copy of each plugin in each place stays, for the next session.
        let mut newest: BTreeMap<(String, Option<PathBuf>), Generation> = BTreeMap::new();
        for copy in &kept {
            let slot = newest
                .entry((copy.revision.plugin().to_string(), copy.codex_home.clone()))
                .or_insert(copy.generation);
            *slot = (*slot).max(copy.generation);
        }
        for copy in kept {
            let place = (copy.revision.plugin().to_string(), copy.codex_home.clone());
            if held.contains(&copy.generation) || newest.get(&place) == Some(&copy.generation) {
                continue;
            }
            let folder = match &copy.codex_home {
                // The copy's own marketplace folder, which holds only it.
                Some(_) => copy
                    .folder
                    .parent()
                    .and_then(Path::parent)
                    .map_or_else(|| copy.folder.clone(), Path::to_path_buf),
                None => copy.folder.clone(),
            };
            // A row goes only with its folder, so a folder left behind stays vouched for.
            note(
                remove(&folder)
                    .and_then(|()| self.store.forget_copy(copy.generation).map_err(Into::into)),
            );
        }
        problems
    }

    /// Drop the holds of processes that have gone.
    fn release_gone(&mut self) -> Result<(), ShelfError> {
        let mut seen = BTreeSet::new();
        for hold in self.store.holds()? {
            let holder = Holder {
                process: hold.process,
                started: hold.started,
            };
            if seen.insert((hold.process, hold.started)) && !holder.alive() {
                self.store.release_holds(hold.process, hold.started)?;
            }
        }
        Ok(())
    }

    /// Unpack `plugin`'s tarball into a new staging folder, then record it and move it into
    /// TJ's own folder.
    fn unpack(&mut self, plugin: &Plugin) -> Result<Replica, UnpackError> {
        let revision = plugin.revision();
        let commit = revision.pin().commit().as_str().to_owned();
        let tarball = self
            .archives
            .download(plugin.source(), &commit)
            .map_err(|cause| UnpackError::Tarball(io::Error::other(cause)))?;
        let staging = self.own_staging();
        let scratch = staged(&staging).map_err(UnpackError::Copies)?;
        let tree = scratch.path().join("tree");
        let contents = unpack(tarball, plugin.source().subfolder(), &tree)?;
        let own = self.own().join(plugin.name().as_str());
        let record = self
            .store
            .record_copy(
                &revision,
                plugin.source(),
                None,
                &contents,
                |generation| own.join(generation.folder(revision.pin().commit())),
                (self.now)(),
            )
            .map_err(|error| UnpackError::Copies(error.into()))?;
        own.create_private().map_err(|source| {
            UnpackError::Copies(ShelfError::Write {
                path: own.clone(),
                source,
            })
        })?;
        fs::rename(&tree, &record.folder).map_err(|source| {
            UnpackError::Copies(ShelfError::Write {
                path: record.folder.clone(),
                source,
            })
        })?;
        Ok(self.replica(record))
    }
}

/// A new folder in `staging`, removed when dropped.
fn staged(staging: &Path) -> Result<tempfile::TempDir, ShelfError> {
    let write = |source| ShelfError::Write {
        path: staging.to_path_buf(),
        source,
    };
    staging.create_private().map_err(write)?;
    tempfile::Builder::new()
        .prefix("copy-")
        .tempdir_in(staging)
        .map_err(write)
}

/// Each folder directly in `folder`, none when it doesn't exist.
fn children(folder: &Path) -> Result<Vec<PathBuf>, ShelfError> {
    let read = |source| ShelfError::Read {
        path: folder.to_path_buf(),
        source,
    };
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(read(error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(read)?;
        if entry.file_type().map_err(read)?.is_dir() {
            found.push(entry.path());
        }
    }
    Ok(found)
}

/// Remove the folder at `path` and everything in it, if it is there.
fn remove(path: &Path) -> Result<(), ShelfError> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(ShelfError::Write {
            path: path.to_path_buf(),
            source: error,
        }),
        _ => Ok(()),
    }
}

/// The SHA-256 of `bytes`.
fn digest(bytes: &[u8]) -> Digest {
    Digest::new(Sha256::digest(bytes).into())
}

/// Whether a file of this Unix mode may be run, which only Unix records.
fn executable(mode: u32) -> bool {
    cfg!(unix) && mode & 0o111 != 0
}

/// Unpack the gzipped tarball `tarball` into the new folder `into`: only the files under
/// `folder` of its one top folder, as GitHub writes it, or all of them. Only regular files and
/// folders whose every part is a plain name are kept; links and anything outside go. Returns
/// what it unpacked.
fn unpack(tarball: impl Read, folder: Option<&str>, into: &Path) -> Result<Contents, UnpackError> {
    let write = |path: &Path, source| {
        UnpackError::Copies(ShelfError::Write {
            path: path.to_path_buf(),
            source,
        })
    };
    let prefix: Vec<&str> = folder
        .map(|folder| folder.split('/').collect())
        .unwrap_or_default();
    let mut archive = tar::Archive::new(GzDecoder::new(tarball));
    let mut contents = Contents::default();
    fs::create_dir(into).map_err(|source| write(into, source))?;
    for entry in archive.entries().map_err(UnpackError::Tarball)? {
        let mut entry = entry.map_err(UnpackError::Tarball)?;
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        let path = entry.path().map_err(UnpackError::Tarball)?.into_owned();
        let mut parts = Vec::new();
        let mut inside = true;
        // The first part is GitHub's top folder, `<owner>-<name>-<commit>`.
        for component in path.components().skip(1) {
            match component {
                Component::Normal(part) => match part.to_str().filter(|part| plain(part)) {
                    Some(part) => parts.push(part.to_owned()),
                    None => inside = false,
                },
                _ => inside = false,
            }
        }
        if !inside || parts.len() <= prefix.len() || parts[..prefix.len()] != prefix[..] {
            continue;
        }
        let relative = &parts[prefix.len()..];
        let target = relative
            .iter()
            .fold(into.to_path_buf(), |path, part| path.join(part));
        if kind.is_dir() {
            fs::create_dir_all(&target).map_err(|source| write(&target, source))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|source| write(parent, source))?;
        }
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(UnpackError::Tarball)?;
        fs::write(&target, &bytes).map_err(|source| write(&target, source))?;
        let runs = executable(entry.header().mode().map_err(UnpackError::Tarball)?);
        #[cfg(unix)]
        if runs {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o755))
                .map_err(|source| write(&target, source))?;
        }
        contents.insert(relative.join("/"), File::new(digest(&bytes), runs));
    }
    if contents.files().next().is_none() {
        return Err(UnpackError::Empty(folder.unwrap_or("its root").to_owned()));
    }
    Ok(contents)
}

/// Whether `part` is one plain file name on every system: on Windows, a name such as
/// `C:store` would name another drive's folder, and a backslash would split it.
fn plain(part: &str) -> bool {
    !part.contains([':', '\\'])
        && matches!(
            Path::new(part).components().collect::<Vec<_>>()[..],
            [Component::Normal(name)] if name == part
        )
}

/// What the folder `root` holds now.
fn read_contents(root: &Path) -> Result<Contents, ShelfError> {
    let mut contents = Contents::default();
    let mut pending = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = pending.pop() {
        let read = |source| ShelfError::Read {
            path: folder.clone(),
            source,
        };
        for entry in fs::read_dir(&folder).map_err(read)? {
            let entry = entry.map_err(read)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let kind = entry.file_type().map_err(read)?;
            if kind.is_dir() {
                pending.push((entry.path(), relative));
            } else if kind.is_file() {
                let path = entry.path();
                let bytes = fs::read(&path).map_err(|source| ShelfError::Read {
                    path: path.clone(),
                    source,
                })?;
                #[cfg(unix)]
                let mode = {
                    use std::os::unix::fs::PermissionsExt;
                    entry.metadata().map_err(read)?.permissions().mode()
                };
                #[cfg(not(unix))]
                let mode = 0;
                contents.insert(relative, File::new(digest(&bytes), executable(mode)));
            } else {
                contents.insert_other(relative);
            }
        }
    }
    Ok(contents)
}

impl Shelf for Copies<'_> {
    fn newest(
        &mut self,
        place: &Place,
        plugin: &Plugin,
    ) -> Result<Option<Replica>, Box<dyn Error + Send + Sync>> {
        let home = match place {
            Place::Own => None,
            Place::Codex(home) => Some(home.as_path()),
        };
        Ok(self
            .store
            .newest_copy(&plugin.revision(), plugin.source(), home)?
            .map(|record| self.replica(record)))
    }

    fn check(
        &mut self,
        replica: &Replica,
    ) -> Result<Option<Difference>, Box<dyn Error + Send + Sync>> {
        if !replica.folder().is_dir() {
            return Ok(Some(Difference::gone()));
        }
        let recorded = self.store.contents(replica.generation())?;
        match read_contents(replica.folder()) {
            Ok(found) => Ok(recorded.difference(&found)),
            // What can't be read can't be vouched for, so the copy is replaced.
            Err(ShelfError::Read { path, .. }) => {
                let inside = match path.strip_prefix(replica.folder()) {
                    Ok(inside) if !inside.as_os_str().is_empty() => inside.display().to_string(),
                    Ok(_) => ".".to_owned(),
                    Err(_) => path.display().to_string(),
                };
                Ok(Some(Difference::new(vec![inside], Vec::new(), Vec::new())))
            }
            Err(error) => Err(error.into()),
        }
    }

    fn fetch(&mut self, plugin: &Plugin) -> Result<Replica, FetchError> {
        self.unpack(plugin).map_err(|error| match error {
            UnpackError::Copies(error) => FetchError::Unavailable(Box::new(error)),
            other => FetchError::Download(other.to_string()),
        })
    }

    fn copy(
        &mut self,
        plugin: &Plugin,
        from: &Replica,
        place: &Place,
    ) -> Result<Replica, Box<dyn Error + Send + Sync>> {
        let Place::Codex(home) = place else {
            return Err("a copy is copied only into Codex's cache".into());
        };
        let contents = self.store.contents(from.generation())?;
        let staging = self.codex_staging(home);
        let scratch = staged(&staging)?;
        let tree = scratch.path().join("tree");
        for (path, _) in contents.files() {
            let source = path
                .split('/')
                .fold(from.folder().to_path_buf(), |at, part| at.join(part));
            let target = path.split('/').fold(tree.clone(), |at, part| at.join(part));
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|source| ShelfError::Write {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
            fs::copy(&source, &target).map_err(|error| ShelfError::Read {
                path: source.clone(),
                source: error,
            })?;
        }
        let cache = Self::cache(home);
        let prefix = self.prefix();
        let revision = from.revision().clone();
        let short = revision.pin().commit().as_str()[..7].to_owned();
        let record = self.store.record_copy(
            &revision,
            plugin.source(),
            Some(home),
            &contents,
            |generation| {
                cache
                    .join(format!("{prefix}{generation}"))
                    .join(revision.plugin().as_str())
                    .join(&short)
            },
            (self.now)(),
        )?;
        // The copy's whole marketplace folder is built in staging and moved into the cache at
        // once, so the cache never holds part of it.
        let marketplace = scratch.path().join("marketplace");
        let plugin = marketplace.join(revision.plugin().as_str());
        let write = |path: &Path| {
            let path = path.to_path_buf();
            move |source| ShelfError::Write { path, source }
        };
        fs::create_dir_all(&plugin).map_err(write(&plugin))?;
        fs::rename(&tree, plugin.join(&short)).map_err(write(&plugin))?;
        cache.create_private().map_err(write(&cache))?;
        let destination = record
            .folder
            .parent()
            .and_then(Path::parent)
            .ok_or("a copy's folder has no marketplace folder")?
            .to_path_buf();
        fs::rename(&marketplace, &destination).map_err(write(&destination))?;
        Ok(self.replica(record))
    }

    fn hold(&mut self, replicas: &[Replica]) -> Result<(), Box<dyn Error + Send + Sync>> {
        let generations: Vec<Generation> = replicas.iter().map(Replica::generation).collect();
        self.store.hold(
            &generations,
            self.holder.process,
            self.holder.started,
            (self.now)(),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_name_on_every_system_is_unpacked() {
        assert!(plain("SKILL.md"));
        assert!(plain(".claude-plugin"));
        for name in ["C:store.sqlite3", "a\\b", "..", ".", "", "a:b"] {
            assert!(!plain(name), "{name:?}");
        }
    }
}
