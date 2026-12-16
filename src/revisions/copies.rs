use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    error::Error,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};
use easy_ext::ext;
use flate2::read::GzDecoder;
use thiserror::Error;
use ureq::{
    Agent,
    config::RedirectAuthHeaders,
    tls::{RootCerts, TlsConfig},
};
use url::Url;

use super::tree::{LinksError, Tree};
use crate::{
    domain::{
        plugin::{
            Plugin, Source,
            ports::{FetchError, Shelf},
            replica::{Contents, Difference, Digest, File, Generation, Place, Replica},
        },
        session::{Wrapper, ports::ProcessTableError},
    },
    folders::PathExt as _,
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
            // GitHub redirects a renamed or moved repository's address to its new one.
            .redirect_auth_headers(RedirectAuthHeaders::SameHost)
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
    /// Whether a holder still runs couldn't be told.
    #[error(transparent)]
    Processes(#[from] ProcessTableError),
}

/// Why a tarball couldn't be unpacked.
#[derive(Debug, Error)]
enum UnpackError {
    #[error("the tarball can't be read: {0}")]
    Tarball(io::Error),
    #[error("the tarball has no files in {0}")]
    Empty(String),
    #[error(transparent)]
    Links(#[from] LinksError),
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

    /// The highest generation a folder in `place` already has, or 0. A reset of the store
    /// forgets every copy, so a folder a sweep couldn't remove keeps a number no new copy may
    /// take.
    fn highest_on_disk(&self, place: &Place) -> Result<u64, ShelfError> {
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
                let prefix = self.prefix();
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

    /// The marketplace Codex knows the copy numbered `generation` by.
    fn marketplace(&self, generation: Generation) -> String {
        format!("{}{generation}", self.prefix())
    }

    fn replica(&self, record: SavedCopy) -> Replica {
        let (place, marketplace) = match record.codex_home {
            None => (Place::Own, None),
            Some(home) => {
                // The name its folder was written under, which a moved state folder keeps.
                let written = record
                    .folder
                    .parent()
                    .and_then(Path::parent)
                    .and_then(Path::file_name)
                    .and_then(|name| name.to_str())
                    .map(str::to_owned);
                (
                    Place::Codex(home),
                    Some(written.unwrap_or_else(|| self.marketplace(record.generation))),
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

    /// Remove what a crash or a reset left behind, then every copy no process holds that isn't
    /// the newest of its plugin from its repository in its place. `homes` are Codex profiles to sweep besides those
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
        // Each profile by its real path, so one reached through a link is listed once.
        let codex: BTreeSet<PathBuf> = homes
            .iter()
            .chain(saved.iter().filter_map(|each| each.codex_home.as_ref()))
            .map(|home| home.resolved().unwrap_or_else(|| home.clone()))
            .collect();
        let mut note = |result: Result<(), ShelfError>| {
            if let Err(error) = result {
                problems.push(error);
            }
        };
        note(self.own_staging().remove_folder());
        for home in &codex {
            note(self.codex_staging(home).remove_folder());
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
                        known_marketplaces.extend(
                            folder
                                .parent()
                                .and_then(Path::parent)
                                .map(Path::to_path_buf),
                        );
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
                                note(folder.remove_folder());
                            }
                        }
                        Err(error) => note(Err(error)),
                    }
                }
            }
            Err(error) => note(Err(error)),
        }
        let prefix = self.prefix();
        for home in &codex {
            match Self::cache(home).child_folders() {
                Ok(marketplaces) => {
                    for marketplace in marketplaces {
                        let ours = marketplace
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.starts_with(&prefix));
                        if ours && unknown(&marketplace, &known_marketplaces) {
                            note(marketplace.remove_folder());
                        }
                    }
                }
                Err(error) => note(Err(error)),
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
                note(Err(error.into()));
                return problems;
            }
        };
        // The newest copy of each publisher's plugin in each place stays, for the next session:
        // repositories may pin plugins of one name from different publishers.
        let place = |copy: &SavedCopy| {
            let home = copy
                .codex_home
                .as_ref()
                .map(|home| home.resolved().unwrap_or_else(|| home.clone()));
            (
                copy.revision.plugin().to_string(),
                copy.source.clone(),
                home,
            )
        };
        let mut newest: BTreeMap<(String, Source, Option<PathBuf>), Generation> = BTreeMap::new();
        for copy in &kept {
            let slot = newest.entry(place(copy)).or_insert(copy.generation);
            *slot = (*slot).max(copy.generation);
        }
        for copy in kept {
            let place = place(&copy);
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
                folder
                    .remove_folder()
                    .and_then(|()| self.store.forget_copy(copy.generation).map_err(Into::into)),
            );
        }
        problems
    }

    /// Drop the holds of processes that have gone, each holder on its own. A process the table
    /// can't be read for keeps its holds: unknown is never gone. Returns what couldn't be done.
    fn release_gone(&mut self) -> Vec<ShelfError> {
        let holders: HashSet<Wrapper> = match self.store.holds() {
            Ok(holds) => holds.into_iter().map(|hold| hold.holder).collect(),
            Err(error) => return vec![error.into()],
        };
        let mut problems = Vec::new();
        for holder in holders {
            let released = match holder.is_running(&Table) {
                Ok(true) => Ok(()),
                Ok(false) => self.store.release_holds(holder).map_err(Into::into),
                Err(error) => Err(error.into()),
            };
            if let Err(error) = released {
                problems.push(error);
            }
        }
        problems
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
        let scratch = staging.new_stage().map_err(UnpackError::Copies)?;
        let tree = scratch.path().join("tree");
        let contents = unpack(tarball, plugin.source().subfolder(), &tree)?;
        let own = self.own().join(plugin.name().as_str());
        let above = self
            .highest_on_disk(&Place::Own)
            .map_err(UnpackError::Copies)?;
        let record = self
            .store
            .record_copy(
                plugin,
                None,
                &contents,
                above,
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

/// Whether a file of this Unix mode may be run, which only Unix records.
fn executable(mode: u32) -> bool {
    cfg!(unix) && mode & 0o111 != 0
}

/// Unpack the gzipped tarball `tarball` into the new folder `into`: only the files under
/// `folder` of its one top folder, as GitHub writes it, or all of them, with each link there
/// copied as [`Tree::copied`] says. Only files whose path's every part is a plain name are kept.
/// Returns what it unpacked.
fn unpack(
    mut tarball: impl Read,
    folder: Option<&str>,
    into: &Path,
) -> Result<Contents, UnpackError> {
    let write = |path: &Path, source| {
        UnpackError::Copies(ShelfError::Write {
            path: path.to_path_buf(),
            source,
        })
    };
    // Read twice, since a link may come before what it points to.
    let mut packed = Vec::new();
    tarball
        .read_to_end(&mut packed)
        .map_err(UnpackError::Tarball)?;
    let mut tree = Tree::default();
    let mut archive = tar::Archive::new(GzDecoder::new(&packed[..]));
    for entry in archive.entries().map_err(UnpackError::Tarball)? {
        let entry = entry.map_err(UnpackError::Tarball)?;
        let Some(path) = entry.path().map_err(UnpackError::Tarball)?.repository() else {
            continue;
        };
        let kind = entry.header().entry_type();
        if kind.is_file() {
            tree.file(path);
        } else if kind.is_symlink()
            && let Some(target) = entry.link_name().map_err(UnpackError::Tarball)?
            && let Some(target) = target.to_str()
        {
            tree.link(path, target.to_owned());
        }
    }
    let copied = tree.copied(folder.unwrap_or_default())?;
    let mut contents = Contents::default();
    fs::create_dir(into).map_err(|source| write(into, source))?;
    let mut archive = tar::Archive::new(GzDecoder::new(&packed[..]));
    for entry in archive.entries().map_err(UnpackError::Tarball)? {
        let mut entry = entry.map_err(UnpackError::Tarball)?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().map_err(UnpackError::Tarball)?.repository();
        let Some(places) = path.and_then(|path| copied.get(path.as_str())) else {
            continue;
        };
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(UnpackError::Tarball)?;
        let runs = executable(entry.header().mode().map_err(UnpackError::Tarball)?);
        for relative in places {
            let target = relative
                .split('/')
                .fold(into.to_path_buf(), |path, part| path.join(part));
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|source| write(parent, source))?;
            }
            fs::write(&target, &bytes).map_err(|source| write(&target, source))?;
            #[cfg(unix)]
            if runs {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&target, fs::Permissions::from_mode(0o755))
                    .map_err(|source| write(&target, source))?;
            }
            contents.insert(relative.clone(), File::new(Digest::of(&bytes), runs));
        }
    }
    if contents.files().next().is_none() {
        return Err(UnpackError::Empty(folder.unwrap_or("its root").to_owned()));
    }
    Ok(contents)
}

#[ext(EntryPathExt)]
impl Path {
    /// This path of a tarball's entry, as the repository names it: without GitHub's top folder,
    /// `<owner>-<name>-<commit>`, its parts joined by `/`. `None` for that folder itself and for
    /// a path with a part that isn't a plain name.
    fn repository(&self) -> Option<String> {
        let parts = self
            .components()
            .skip(1)
            .map(|component| match component {
                Component::Normal(part) => part.to_str().filter(|part| part.is_plain_name()),
                _ => None,
            })
            .collect::<Option<Vec<&str>>>()?;
        (!parts.is_empty()).then(|| parts.join("/"))
    }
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
        // Codex loads whatever its copy's marketplace folder holds, such as a `<plugin>/local/`
        // it prefers, so anything there beside the copy is a change too.
        if let Place::Codex(_) = replica.place() {
            let beside = replica.folder().beside()?;
            if !beside.is_empty() {
                return Ok(Some(Difference::new(Vec::new(), Vec::new(), beside)));
            }
        }
        let recorded = self.store.contents(replica.generation())?;
        match replica.folder().contents() {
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
        let scratch = staging.new_stage()?;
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
        let above = self.highest_on_disk(place)?;
        let record = self.store.record_copy(
            plugin,
            Some(home),
            &contents,
            above,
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
    fn new_stage(&self) -> Result<tempfile::TempDir, ShelfError> {
        let write = |source| ShelfError::Write {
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
    fn child_folders(&self) -> Result<Vec<PathBuf>, ShelfError> {
        let read = |source| ShelfError::Read {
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
    fn remove_folder(&self) -> Result<(), ShelfError> {
        match fs::remove_dir_all(self) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(ShelfError::Write {
                path: self.to_path_buf(),
                source: error,
            }),
            _ => Ok(()),
        }
    }

    /// What a Codex copy's marketplace folder, `<marketplace>/<plugin>/<short commit>`, holds
    /// besides the copy at this path: each other entry, as a path from the marketplace folder.
    fn beside(&self) -> Result<Vec<String>, ShelfError> {
        let (Some(plugin), Some(marketplace)) =
            (self.parent(), self.parent().and_then(Path::parent))
        else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for (parent, keep) in [(marketplace, plugin), (plugin, self)] {
            let read = |source| ShelfError::Read {
                path: parent.to_path_buf(),
                source,
            };
            for entry in fs::read_dir(parent).map_err(read)? {
                let entry = entry.map_err(read)?.path();
                if entry != keep {
                    let name = entry.strip_prefix(marketplace).unwrap_or(&entry);
                    found.push(name.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        Ok(found)
    }

    /// What the folder at this path holds now.
    fn contents(&self) -> Result<Contents, ShelfError> {
        let mut contents = Contents::default();
        let mut pending = vec![(self.to_path_buf(), String::new())];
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
    use super::*;

    #[test]
    fn only_a_plain_name_on_every_system_is_unpacked() {
        assert!("SKILL.md".is_plain_name());
        assert!(".claude-plugin".is_plain_name());
        for name in ["C:store.sqlite3", "a\\b", "..", ".", "", "a:b"] {
            assert!(!name.is_plain_name(), "{name:?}");
        }
    }
}
