use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    error::Error,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};
use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use flate2::read::GzDecoder;
use thiserror::Error;
use ureq::{Agent, http::StatusCode};
use url::Url;

use crate::{
    domain::{
        forge::Oid,
        plugin::{
            Plugin, Revision, Source,
            ports::{FetchError, Shelf},
            replica::{Changes, Contents, Difference, Digest, File, Generation, Place, Replica},
        },
        session::{Wrapper, ports::ProcessTableError},
    },
    folders::PathExt as _,
    github,
    processes::Table,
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

/// Why GitHub sent no tarball.
#[derive(Debug, Error)]
enum DownloadError {
    #[error("cannot name the tarball's address")]
    Url(#[source] url::ParseError),
    #[error("cannot ask {url}")]
    Request {
        url: String,
        #[source]
        source: ureq::Error,
    },
    #[error("{url} answered {status}")]
    Status { url: String, status: StatusCode },
}

/// The largest tarball TJ unpacks.
const LIMIT: u64 = 256 * 1024 * 1024;

impl Archives {
    /// Download from the API at `api`, such as [`github::API`], sending `token` when given.
    pub fn new(api: Url, token: Option<String>) -> Self {
        Self {
            api,
            token,
            agent: github::rest_agent(Duration::from_mins(5)),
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
    fn download(&self, source: &Source, commit: &Oid) -> Result<impl Read + use<>, DownloadError> {
        let repository = source.repository();
        let url = self
            .api
            .join(&format!(
                "repos/{}/{}/tarball/{}",
                repository.owner(),
                repository.name(),
                commit.as_str()
            ))
            .map_err(DownloadError::Url)?;
        let mut request = self
            .agent
            .get(url.as_str())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "tjentic");
        if let Some(token) = &self.token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let response = request.call().map_err(|source| DownloadError::Request {
            url: url.to_string(),
            source,
        })?;
        if !response.status().is_success() {
            return Err(DownloadError::Status {
                url: url.into(),
                status: response.status(),
            });
        }
        Ok(response
            .into_body()
            .into_with_config()
            .limit(LIMIT)
            .reader())
    }
}

/// A copy's folder, or something in it, couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read {}", .path.display())]
pub struct ReadFolderError {
    path: PathBuf,
    source: io::Error,
}

/// A copy's file or folder couldn't be written or moved into place.
#[derive(Debug, Error)]
#[error("cannot write {}", .path.display())]
struct WriteError {
    path: PathBuf,
    source: io::Error,
}

/// A folder no copy needs couldn't be removed whole.
#[derive(Debug, Error)]
#[error("cannot remove {}", .path.display())]
pub struct RemoveError {
    path: PathBuf,
    source: io::Error,
}

/// A file couldn't be copied, whichever of the two the system refused.
#[derive(Debug, Error)]
#[error("cannot copy {} to {}", .from.display(), .to.display())]
struct CopyFileError {
    from: PathBuf,
    to: PathBuf,
    source: io::Error,
}

/// What a sweep couldn't clear, or couldn't tell.
#[derive(Debug, Error)]
pub enum SweepError {
    /// The store didn't say which copies there are, so nothing was swept.
    #[error("cannot list the saved plugin copies")]
    Copies(#[source] ReadError),
    /// The store didn't say which copies processes hold, so every copy with a row stays.
    #[error("cannot list which plugin copies are in use")]
    Holds(#[source] ReadError),
    /// A folder that may hold copies couldn't be looked at.
    #[error(transparent)]
    Read(ReadFolderError),
    /// TJ can't rule out another chat still using this copy.
    #[error("cannot check whether a chat holds {}", .folder.display())]
    Lease {
        /// The copy or marketplace.
        folder: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A folder stays on disk.
    #[error(transparent)]
    Remove(RemoveError),
    /// The store still lists a copy whose folder is gone.
    #[error("cannot forget the plugin copy {generation}")]
    Forget {
        /// The copy's number.
        generation: Generation,
        /// Why the store kept its row.
        #[source]
        source: StorageError,
    },
    /// The store still lists the copies a process that has gone held.
    #[error("cannot release the plugin copies process {process} held")]
    Release {
        /// The ID the process had.
        process: u32,
        /// Why the store kept its holds.
        #[source]
        source: StorageError,
    },
    /// Whether a holder still runs couldn't be told, so it keeps its copies.
    #[error(transparent)]
    Processes(ProcessTableError),
}

/// Why a tarball couldn't be unpacked.
#[derive(Debug, Error)]
enum UnpackError {
    #[error("cannot read the tarball")]
    Tarball(#[source] io::Error),
    #[error("the tarball has no files in {0}")]
    Empty(String),
    #[error(transparent)]
    Write(WriteError),
}

impl From<UnpackError> for FetchError {
    fn from(error: UnpackError) -> Self {
        match error {
            UnpackError::Write(error) => Self::Unavailable(Box::new(error)),
            UnpackError::Tarball(_) | UnpackError::Empty(_) => {
                Self::Download(error.display_full().to_string())
            }
        }
    }
}

/// Why a new copy has no row in the store.
#[derive(Debug, Error)]
enum RecordError {
    /// The numbers its place already has on disk couldn't be read.
    #[error(transparent)]
    Folders(ReadFolderError),
    #[error("cannot record the new plugin copy")]
    Store(#[source] StorageError),
}

/// The runtime's name for its state folder, which keeps that folder's copies apart from others'
/// in a Codex profile they share.
struct Key(String);

impl Key {
    /// What the marketplace name of each of the state folder's Codex copies starts with.
    fn prefix(&self) -> String {
        format!("tj-{}-", self.0)
    }

    /// The marketplace Codex knows the copy numbered `generation` by.
    fn marketplace(&self, generation: Generation) -> String {
        format!("{}{generation}", self.prefix())
    }
}

/// A private marketplace for a TJ copy, including one from another state
/// folder that shares this Codex profile.
pub(crate) fn is_copy(marketplace: &str) -> bool {
    let Some((key, number)) = marketplace
        .strip_prefix("tj-")
        .and_then(|s| s.split_once('-'))
    else {
        return false;
    };
    key.len() == 16
        && key.bytes().all(|b| b.is_ascii_hexdigit())
        && number
            .parse()
            .ok()
            .and_then(|n| Generation::new(n).ok())
            .is_some_and(|generation| Key(key.to_owned()).marketplace(generation) == marketplace)
}

/// A Codex copy's folder, at `<marketplace>/<plugin>/<short commit>` where Codex looks for it in
/// its cache. The marketplace folder is the copy's own.
struct CodexFolder(PathBuf);

impl CodexFolder {
    /// The folder of `revision`'s copy under the marketplace named `marketplace` in `cache`.
    fn new(cache: &Path, marketplace: &str, revision: &Revision) -> Self {
        Self(
            cache
                .join(marketplace)
                .join(revision.plugin().as_str())
                .join(revision.pin().commit().short()),
        )
    }

    /// The marketplace's folder, or the copy's where a saved path has no such folder.
    fn marketplace(&self) -> &Path {
        self.0.ancestors().nth(2).unwrap_or(&self.0)
    }

    /// The marketplace's name.
    fn name(&self) -> Option<&str> {
        self.marketplace().file_name()?.to_str()
    }

    /// What the marketplace's folder holds besides the copy: each other entry, as a path from
    /// that folder, in name order.
    fn beside(&self) -> Result<Vec<String>, ReadFolderError> {
        let marketplace = self.marketplace();
        let mut found = Vec::new();
        for kept in self.0.ancestors().take(2) {
            let Some(parent) = kept.parent() else {
                continue;
            };
            let read = |source| ReadFolderError {
                path: parent.to_path_buf(),
                source,
            };
            for entry in fs::read_dir(parent).map_err(read)? {
                let entry = entry.map_err(read)?.path();
                if entry != kept {
                    let name = entry.strip_prefix(marketplace).unwrap_or(&entry);
                    found.push(name.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        found.sort();
        Ok(found)
    }
}

/// Lock the directory a sweep removes, outside the immutable plugin itself.
pub(crate) fn lease(state: &Path, folder: &Path) -> io::Result<fs::File> {
    let locks = state.join("revision-locks");
    fs::create_dir_all(&locks)?;
    let path = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let key = uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_OID,
        path.as_os_str().as_encoded_bytes(),
    );
    fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(locks.join(key.to_string()))
}

/// The plugin copies the runtime writes for one state folder, and the process that holds the
/// ones it is given. Only the runtime makes one, one at a time.
pub struct Copies<'a> {
    store: &'a mut Store,
    state: PathBuf,
    key: Key,
    archives: &'a Archives,
    holder: Wrapper,
    now: fn() -> DateTime<Utc>,
}

impl<'a> Copies<'a> {
    /// The copies of the state folder `state`, whose runtime is named by `key`, recorded in
    /// `store`, downloaded from `archives` and held for `holder`.
    pub fn new(
        store: &'a mut Store,
        state: &Path,
        key: &str,
        archives: &'a Archives,
        holder: Wrapper,
        now: fn() -> DateTime<Utc>,
    ) -> Self {
        Self {
            store,
            state: state.to_path_buf(),
            key: Key(key.to_owned()),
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
            .join(format!("tj-staging-{}", self.key.0))
    }

    /// The highest generation a folder in `place` already has, or 0. A store made anew
    /// knows of no copy, so a folder a sweep couldn't remove keeps a number no new copy may
    /// take.
    fn highest_on_disk(&self, place: &Place) -> Result<u64, ReadFolderError> {
        let names: Vec<String> = match place {
            Place::Own => {
                let mut names = Vec::new();
                for plugin in self.own().child_folders()? {
                    names.extend(plugin.child_folders()?.iter().filter_map(|folder| {
                        let name = folder.file_name()?.to_str()?;
                        Some(name.split_once('-')?.0.to_owned())
                    }));
                }
                names
            }
            Place::Codex(home) => {
                let prefix = self.key.prefix();
                Self::cache(home)
                    .child_folders()?
                    .iter()
                    .filter_map(|folder| {
                        let name = folder.file_name()?.to_str()?;
                        Some(name.strip_prefix(&prefix)?.to_owned())
                    })
                    .collect()
            }
        };
        Ok(names
            .iter()
            .filter_map(|number| number.parse::<u64>().ok())
            .max()
            .unwrap_or(0))
    }

    fn replica(&self, record: SavedCopy) -> Replica {
        let (place, marketplace) = match record.codex_home {
            None => (Place::Own, None),
            Some(home) => {
                // The name its folder was written under, which a moved state folder keeps.
                let written = CodexFolder(record.folder.clone()).name().map(str::to_owned);
                (
                    Place::Codex(home),
                    Some(written.unwrap_or_else(|| self.key.marketplace(record.generation))),
                )
            }
        };
        Replica::new(
            record.generation,
            record.revision,
            place,
            record.folder,
            marketplace,
        )
    }

    /// Remove what a crash left behind, then every copy no process holds that isn't
    /// the newest of its plugin in its place. `homes` are Codex profiles to sweep besides those
    /// the store names. A staging folder is removed only here, while no copy is being written.
    ///
    /// Clearing is best effort: what can't be removed is left for the next sweep and returned,
    /// so one stuck folder never stops a session getting its plugins.
    pub fn sweep(&mut self, homes: &[PathBuf]) -> Vec<SweepError> {
        let mut problems = Vec::new();
        let saved = match self.store.copies() {
            Ok(saved) => saved,
            Err(error) => return vec![SweepError::Copies(error)],
        };
        // Each profile by its real path, so one reached through a link is listed once.
        let codex: BTreeSet<PathBuf> = homes
            .iter()
            .chain(saved.iter().filter_map(|each| each.codex_home.as_ref()))
            .map(|home| home.resolved().unwrap_or_else(|| home.clone()))
            .collect();
        let mut note = |result: Result<(), SweepError>| {
            if let Err(error) = result {
                problems.push(error);
            }
        };
        let state = self.state.clone();
        let remove = |folder: &Path| {
            // A relay may still be using a copy from a store this runtime never opened.
            let failed = |source| SweepError::Lease {
                folder: folder.to_path_buf(),
                source,
            };
            let lock = lease(&state, folder).map_err(failed)?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(fs::TryLockError::WouldBlock) => return Ok(false),
                Err(fs::TryLockError::Error(error)) => return Err(failed(error)),
            }
            folder.remove_folder().map_err(SweepError::Remove)?;
            Ok(true)
        };
        note(remove(&self.own_staging()).map(drop));
        for home in &codex {
            note(remove(&self.codex_staging(home)).map(drop));
        }
        // Rows whose folder is gone.
        let mut kept = Vec::new();
        for copy in saved {
            match fs::metadata(&copy.folder) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    note(self.forget(copy.generation));
                }
                // A folder TJ can't look at now may still be in use, so its row stays.
                Err(source) => {
                    note(Err(SweepError::Read(ReadFolderError {
                        path: copy.folder.clone(),
                        source,
                    })));
                    kept.push(copy);
                }
                Ok(_) => kept.push(copy),
            }
        }
        // Folders without a row, which TJ can't vouch for. A row and a folder on disk are
        // matched by their real paths, so a folder moved behind a link is still its row's. While
        // any row's folder can't be resolved, nothing unknown is removed: it might be that one.
        let mut resolved = true;
        let mut known = BTreeSet::new();
        let mut known_marketplaces = BTreeSet::new();
        for copy in &kept {
            match copy.folder.resolved() {
                Some(folder) => {
                    if copy.codex_home.is_some() {
                        known_marketplaces
                            .insert(CodexFolder(folder.clone()).marketplace().to_path_buf());
                    }
                    known.insert(folder);
                }
                None => resolved = false,
            }
        }
        let unknown = |path: &Path, known: &BTreeSet<PathBuf>| {
            resolved && path.resolved().is_some_and(|path| !known.contains(&path))
        };
        match self.own().child_folders() {
            Ok(plugins) => {
                for plugin in plugins {
                    match plugin.child_folders() {
                        Ok(folders) => {
                            for folder in folders.iter().filter(|each| unknown(each, &known)) {
                                note(remove(folder).map(drop));
                            }
                        }
                        Err(error) => note(Err(SweepError::Read(error))),
                    }
                }
            }
            Err(error) => note(Err(SweepError::Read(error))),
        }
        let prefix = self.key.prefix();
        for home in &codex {
            match Self::cache(home).child_folders() {
                Ok(marketplaces) => {
                    for marketplace in marketplaces {
                        let ours = marketplace
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.starts_with(&prefix));
                        if ours && unknown(&marketplace, &known_marketplaces) {
                            note(remove(&marketplace).map(drop));
                        }
                    }
                }
                Err(error) => note(Err(SweepError::Read(error))),
            }
        }
        for problem in self.release_gone() {
            note(Err(problem));
        }
        let held: BTreeSet<Generation> = match self.store.holds() {
            Ok(holds) => holds
                .iter()
                .map(|Hold { generation, .. }| *generation)
                .collect(),
            Err(error) => {
                note(Err(SweepError::Holds(error)));
                return problems;
            }
        };
        // The newest copy of each plugin in each place stays, for the next session.
        let place = |copy: &SavedCopy| {
            let home = copy
                .codex_home
                .as_ref()
                .map(|home| home.resolved().unwrap_or_else(|| home.clone()));
            (copy.revision.plugin().to_string(), home)
        };
        let mut newest: BTreeMap<(String, Option<PathBuf>), Generation> = BTreeMap::new();
        for copy in &kept {
            let slot = newest.entry(place(copy)).or_insert(copy.generation);
            *slot = (*slot).max(copy.generation);
        }
        for copy in kept {
            let place = place(&copy);
            if held.contains(&copy.generation) || newest.get(&place) == Some(&copy.generation) {
                continue;
            }
            let folder = match copy.codex_home {
                Some(_) => CodexFolder(copy.folder).marketplace().to_path_buf(),
                None => copy.folder,
            };
            // A row goes only with its folder, so a folder left behind stays vouched for.
            note(remove(&folder).and_then(|removed| {
                if removed {
                    self.forget(copy.generation)
                } else {
                    Ok(())
                }
            }));
        }
        problems
    }

    fn forget(&mut self, generation: Generation) -> Result<(), SweepError> {
        self.store
            .forget_copy(generation)
            .map_err(|source| SweepError::Forget { generation, source })
    }

    /// Drop the holds of processes that have gone, each holder on its own. A process the table
    /// can't be read for keeps its holds: unknown is never gone. Returns what couldn't be done.
    fn release_gone(&mut self) -> Vec<SweepError> {
        let holders: HashSet<Wrapper> = match self.store.holds() {
            Ok(holds) => holds.into_iter().map(|hold| hold.holder).collect(),
            Err(error) => return vec![SweepError::Holds(error)],
        };
        let mut problems = Vec::new();
        for holder in holders {
            let released = match holder.is_running(&Table) {
                Ok(true) => Ok(()),
                Ok(false) => {
                    self.store
                        .release_holds(holder)
                        .map_err(|source| SweepError::Release {
                            process: holder.pid(),
                            source,
                        })
                }
                Err(error) => Err(SweepError::Processes(error)),
            };
            if let Err(error) = released {
                problems.push(error);
            }
        }
        problems
    }

    /// Record a new copy of `plugin` at `place` holding `contents`, numbered above every folder
    /// already there. Its folder isn't written yet.
    fn record(
        &mut self,
        plugin: &Plugin,
        place: &Place,
        contents: &Contents,
    ) -> Result<SavedCopy, RecordError> {
        let above = self.highest_on_disk(place).map_err(RecordError::Folders)?;
        let revision = plugin.revision();
        let own = self.own();
        let home = place.codex_home();
        let folder = |generation: Generation| match home {
            None => own
                .join(revision.plugin().as_str())
                .join(generation.folder(revision.pin().commit())),
            Some(home) => {
                let marketplace = self.key.marketplace(generation);
                CodexFolder::new(&Self::cache(home), &marketplace, &revision).0
            }
        };
        self.store
            .record_copy(plugin, home, contents, above, folder, (self.now)())
            .map_err(RecordError::Store)
    }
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
        UnpackError::Write(WriteError {
            path: path.to_path_buf(),
            source,
        })
    };
    let prefix: Vec<&str> = folder.map_or_default(|folder| folder.split('/').collect());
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
        // The first part is GitHub's top folder, `<owner>-<name>-<commit>`.
        let parts: Option<Vec<&str>> = path
            .components()
            .skip(1)
            .map(|part| {
                part.as_os_str()
                    .to_str()
                    .filter(|part| part.is_plain_name())
            })
            .collect();
        let Some(relative) = parts
            .as_deref()
            .and_then(|parts| parts.strip_prefix(&prefix[..]))
            .filter(|relative| !relative.is_empty())
        else {
            continue;
        };
        let target = into.join(relative.iter().collect::<PathBuf>());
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
        contents.insert(relative.join("/"), File::new(Digest::of(&bytes), runs));
    }
    if contents.files().next().is_none() {
        return Err(UnpackError::Empty(folder.unwrap_or("its root").to_owned()));
    }
    Ok(contents)
}

impl Shelf for Copies<'_> {
    fn newest(
        &mut self,
        place: &Place,
        plugin: &Plugin,
    ) -> Result<Option<Replica>, Box<dyn Error + Send + Sync>> {
        Ok(self
            .store
            .newest_copy(&plugin.revision(), plugin.source(), place.codex_home())?
            .map(|record| self.replica(record)))
    }

    fn check(
        &mut self,
        replica: &Replica,
    ) -> Result<Option<Difference>, Box<dyn Error + Send + Sync>> {
        if !replica.folder().is_dir() {
            return Ok(Some(Difference::Gone));
        }
        // Codex loads whatever its copy's marketplace folder holds, such as a `<plugin>/local/`
        // it prefers, so anything there beside the copy is a change too.
        if let Place::Codex(_) = replica.place() {
            let beside = CodexFolder(replica.folder().to_path_buf()).beside()?;
            if let Some(changes) = Changes::new(Vec::new(), Vec::new(), beside) {
                return Ok(Some(Difference::Files(changes)));
            }
        }
        let recorded = self.store.contents(replica.generation())?;
        match replica.folder().contents() {
            Ok(found) => Ok(recorded.difference(&found)),
            // What can't be read can't be vouched for, so the copy is replaced.
            Err(ReadFolderError { path, .. }) => {
                let inside = match path.strip_prefix(replica.folder()) {
                    Ok(inside) if !inside.as_os_str().is_empty() => inside.display().to_string(),
                    Ok(_) => ".".to_owned(),
                    Err(_) => path.display().to_string(),
                };
                Ok(Changes::new(vec![inside], Vec::new(), Vec::new()).map(Difference::Files))
            }
        }
    }

    /// Unpack `plugin`'s tarball into a new staging folder, then record it and move it into TJ's
    /// own folder.
    fn fetch(&mut self, plugin: &Plugin) -> Result<Replica, FetchError> {
        let unwritten = |error: WriteError| FetchError::Unavailable(Box::new(error));
        let tarball = self
            .archives
            .download(plugin.source(), plugin.pin().commit())
            .map_err(|error| FetchError::Download(error.display_full().to_string()))?;
        let scratch = self.own_staging().new_stage().map_err(unwritten)?;
        let tree = scratch.path().join("tree");
        let contents = unpack(tarball, plugin.source().subfolder(), &tree)?;
        let record = self
            .record(plugin, &Place::Own, &contents)
            .map_err(|error| FetchError::Unavailable(Box::new(error)))?;
        let write = |path: &Path, source| {
            unwritten(WriteError {
                path: path.to_path_buf(),
                source,
            })
        };
        let own = self.own().join(plugin.name().as_str());
        own.create_private().map_err(|source| write(&own, source))?;
        fs::rename(&tree, &record.folder).map_err(|source| write(&record.folder, source))?;
        Ok(self.replica(record))
    }

    fn copy(
        &mut self,
        plugin: &Plugin,
        from: &Replica,
        place: &Place,
    ) -> Result<Replica, Box<dyn Error + Send + Sync>> {
        let Place::Codex(home) = place else {
            unreachable!("TJ's own copies are fetched, never copied from another");
        };
        let write = |path: &Path| {
            let path = path.to_path_buf();
            move |source| WriteError { path, source }
        };
        let contents = self.store.contents(from.generation())?;
        let scratch = self.codex_staging(home).new_stage()?;
        // The copy's whole marketplace folder is built in staging and moved into the cache at
        // once, so the cache never holds part of it.
        let staged = CodexFolder::new(scratch.path(), "marketplace", from.revision());
        for (path, _) in contents.files() {
            let inside = |folder: &Path| {
                path.split('/')
                    .fold(folder.to_path_buf(), |at, part| at.join(part))
            };
            let (source, target) = (inside(from.folder()), inside(&staged.0));
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(write(parent))?;
            }
            fs::copy(&source, &target).map_err(|error| CopyFileError {
                from: source,
                to: target,
                source: error,
            })?;
        }
        let record = self.record(plugin, place, &contents)?;
        let cache = Self::cache(home);
        cache.create_private().map_err(write(&cache))?;
        let placed = CodexFolder(record.folder.clone());
        fs::rename(staged.marketplace(), placed.marketplace())
            .map_err(write(placed.marketplace()))?;
        Ok(self.replica(record))
    }

    fn hold(&mut self, replicas: &[Replica]) -> Result<(), Box<dyn Error + Send + Sync>> {
        let generations: Vec<Generation> = replicas.iter().map(Replica::generation).collect();
        self.store.hold(&generations, self.holder, (self.now)())?;
        Ok(())
    }
}

/// Folders as the copies module reads and writes them.
#[ext(PathExt)]
impl Path {
    /// This path with every link resolved, or `None` when it can't be.
    fn resolved(&self) -> Option<PathBuf> {
        fs::canonicalize(self).ok()
    }

    /// A new folder in this path, removed when dropped.
    fn new_stage(&self) -> Result<tempfile::TempDir, WriteError> {
        let write = |source| WriteError {
            path: self.to_path_buf(),
            source,
        };
        self.create_private().map_err(write)?;
        tempfile::Builder::new()
            .prefix("copy-")
            .tempdir_in(self)
            .map_err(write)
    }

    /// Each folder directly in this path, none when it doesn't exist.
    fn child_folders(&self) -> Result<Vec<PathBuf>, ReadFolderError> {
        let read = |source| ReadFolderError {
            path: self.to_path_buf(),
            source,
        };
        let entries = match fs::read_dir(self) {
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

    /// Remove the folder at this path and everything in it, if it is there.
    fn remove_folder(&self) -> Result<(), RemoveError> {
        match fs::remove_dir_all(self) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(RemoveError {
                path: self.to_path_buf(),
                source: error,
            }),
            _ => Ok(()),
        }
    }

    /// What the folder at this path holds now.
    fn contents(&self) -> Result<Contents, ReadFolderError> {
        let mut contents = Contents::default();
        let mut pending = vec![(self.to_path_buf(), String::new())];
        while let Some((folder, prefix)) = pending.pop() {
            let read = |source| ReadFolderError {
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
                    let bytes = fs::read(&path).map_err(|source| ReadFolderError {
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
                    contents.insert(relative, File::new(Digest::of(&bytes), executable(mode)));
                } else {
                    contents.insert_other(relative);
                }
            }
        }
        Ok(contents)
    }
}

/// Names in a plugin's tarball.
#[ext(StrExt)]
impl str {
    /// Whether this is one plain file name on every system: on Windows, a name such as
    /// `C:store` would name another drive's folder, and a backslash would split it.
    fn is_plain_name(&self) -> bool {
        !self.contains([':', '\\'])
            && matches!(
                Path::new(self).components().collect::<Vec<_>>()[..],
                [Component::Normal(name)] if name == self
            )
    }
}

#[cfg(test)]
mod tests {
    use flate2::{Compression, write::GzEncoder};

    use super::*;
    #[cfg(target_os = "linux")]
    use crate::domain::{
        forge::Repository,
        plugin::{Name, Pin},
    };

    #[test]
    fn a_new_store_sweeps_a_copy_only_after_its_last_relay_releases_it() {
        let state = tempfile::tempdir().unwrap();
        let folder = state.path().join("revisions/example/old");
        fs::create_dir_all(&folder).unwrap();
        let first = lease(state.path(), &folder).unwrap();
        let second = lease(state.path(), &folder).unwrap();
        first.lock_shared().unwrap();
        second.lock_shared().unwrap();
        let mut store = Store::open(state.path()).unwrap();
        let archives = Archives::new(github::API.parse().unwrap(), None);
        let holder = Wrapper::new(std::process::id(), Utc::now());
        let mut copies = Copies::new(
            &mut store,
            state.path(),
            "current",
            &archives,
            holder,
            Utc::now,
        );
        for lock in [first, second] {
            assert_eq!(copies.sweep(&[]).len(), 0);
            assert!(folder.is_dir());
            drop(lock);
        }
        assert_eq!(copies.sweep(&[]).len(), 0);
        assert!(!folder.exists());
    }

    #[test]
    fn only_a_plain_name_on_every_system_is_unpacked() {
        assert!("SKILL.md".is_plain_name());
        assert!(".claude-plugin".is_plain_name());
        for name in ["C:store.sqlite3", "a\\b", "..", ".", "", "a:b"] {
            assert!(!name.is_plain_name(), "{name:?}");
        }
    }

    #[test]
    fn a_path_that_leaves_the_tarball_s_folder_is_left_out() {
        let root = tempfile::tempdir().unwrap();
        let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for path in [
            "top/plugins/example/SKILL.md",
            "top/plugins/example/../../../out.md",
            "top/plugins/example/../other/out.md",
            "top/../out.md",
            // On Windows a path that climbs out, and elsewhere a name no copy may hold.
            "top/plugins/example/..\\..\\out.md",
        ] {
            // Its own setter refuses a path with `..`.
            let mut header = tar::Header::new_gnu();
            header.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
            header.set_size(4);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append(&header, &b"text"[..]).unwrap();
        }
        let tarball = builder.into_inner().unwrap().finish().unwrap();

        for (folder, kept) in [
            (Some("plugins/example"), "SKILL.md"),
            (None, "plugins/example/SKILL.md"),
        ] {
            let into = root.path().join("into");
            let contents = unpack(&tarball[..], folder, &into).unwrap();

            let files: Vec<&str> = contents.files().map(|(path, _)| path).collect();
            assert_eq!(files, [kept]);
            assert!(into.join(kept).is_file());
            fs::remove_dir_all(&into).unwrap();
            assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        }
    }

    /// Linux refuses a path of 4,096 bytes, so a deep profile takes the copy's folders and not
    /// its one file, whose name is long.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_codex_s_profile_can_t_take_is_named_with_the_one_it_is_copied_from() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        let plugin = Plugin::new(
            Name::parse("example").unwrap(),
            Pin::parse(&"a".repeat(40)).unwrap(),
            Source::root(Repository::parse("paper/example").unwrap()),
            BTreeSet::new(),
        );
        let name = "n".repeat(250);
        let own = root.path().join("own");
        fs::create_dir(&own).unwrap();
        fs::write(own.join(&name), "text").unwrap();
        let mut contents = Contents::default();
        contents.insert(name.clone(), File::new(Digest::of(b"text"), false));
        store
            .record_copy(&plugin, None, &contents, 0, |_| own.clone(), Utc::now())
            .unwrap();
        let mut home = root.path().to_path_buf();
        while home.as_os_str().len() < 3800 {
            home.push("d".repeat(200));
        }
        fs::create_dir_all(&home).unwrap();
        let archives = Archives::new(Url::parse(github::API).unwrap(), None);
        let holder = Wrapper::new(1, Utc::now());
        let mut copies = Copies::new(&mut store, root.path(), "k", &archives, holder, Utc::now);
        let from = copies.newest(&Place::Own, &plugin).unwrap().unwrap();

        let error = copies
            .copy(&plugin, &from, &Place::Codex(home.clone()))
            .unwrap_err()
            .to_string();

        let (source, target) = error
            .strip_prefix("cannot copy ")
            .and_then(|paths| paths.split_once(" to "))
            .unwrap_or_else(|| panic!("{error}"));
        assert_eq!(Path::new(source), own.join(&name));
        assert!(Path::new(target).starts_with(&home), "{target}");
    }
}
