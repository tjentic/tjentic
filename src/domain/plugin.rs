//! The plugins a project selects, and the commit the marketplace pins for each.

/// The ports a session and the runtime reach plugin copies through.
pub mod ports;
/// The copies of pinned revisions on disk, and what each should hold.
pub mod replica;
/// Holding each selected plugin at its pin, and preparing a session's plugins.
pub mod service;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Component, Path, PathBuf},
};

use petgraph::{graphmap::DiGraphMap, visit::Dfs};
use thiserror::Error;

use super::forge::{Oid, Repository};

/// A plugin's name in the marketplace TJ pins: lowercase letters, digits and `-`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

/// Why text does not name a plugin of the marketplace TJ pins.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum NameError {
    /// No name was given.
    #[error("the plugin name is empty")]
    Empty,
    /// The name holds something other than lowercase letters, digits and `-`.
    #[error("{name:?} is not a plugin name: use lowercase letters, digits and `-`")]
    Invalid {
        /// The refused name.
        name: String,
    },
}

impl Name {
    /// Accept a name as the marketplace lists it, without its marketplace.
    pub fn parse(name: &str) -> Result<Self, NameError> {
        if name.is_empty() {
            Err(NameError::Empty)
        } else if name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            Ok(Self(name.to_owned()))
        } else {
            Err(NameError::Invalid {
                name: name.to_owned(),
            })
        }
    }

    /// The name, without its marketplace.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A plugin as settings name it, `<plugin>@<marketplace>`. Its name follows its own marketplace's
/// rules, not [`Name`]'s.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Identity {
    plugin: String,
    marketplace: String,
}

/// The text is not one plugin of one marketplace.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0:?} is not one plugin of one marketplace: write it as <plugin>@<marketplace>")]
pub struct IdentityError(String);

impl Identity {
    /// Parse `<plugin>@<marketplace>`: one `@`, neither part empty.
    pub fn parse(text: &str) -> Result<Self, IdentityError> {
        match text.split_once('@') {
            Some((plugin, marketplace))
                if !plugin.is_empty() && !marketplace.is_empty() && !marketplace.contains('@') =>
            {
                Ok(Self {
                    plugin: plugin.to_owned(),
                    marketplace: marketplace.to_owned(),
                })
            }
            _ => Err(IdentityError(text.to_owned())),
        }
    }

    /// `plugin` of `marketplace`.
    pub fn new(plugin: &Name, marketplace: &str) -> Self {
        Self {
            plugin: plugin.to_string(),
            marketplace: marketplace.to_owned(),
        }
    }

    /// The plugin's name within its marketplace.
    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    /// Whether it names the plugin TJ knows as `name`.
    pub fn is(&self, name: &Name) -> bool {
        self.plugin == name.as_str()
    }
}

impl fmt::Display for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.plugin, self.marketplace)
    }
}

/// A marketplace on GitHub, as settings declare it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Origin {
    name: String,
    repository: Repository,
    reference: Option<String>,
}

impl Origin {
    /// The marketplace settings call `name`, in `repository`, read at its branch, tag or commit
    /// `reference`, or at its default branch for `None`.
    pub fn new(name: String, repository: Repository, reference: Option<String>) -> Self {
        Self {
            name,
            repository,
            reference,
        }
    }

    /// What the settings call it, which ends each of its plugins' identities.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The repository that holds it.
    pub fn repository(&self) -> &Repository {
        &self.repository
    }

    /// The branch, tag or commit it is read at, or `None` for the default branch.
    pub fn reference(&self) -> Option<&str> {
        self.reference.as_deref()
    }

    /// Whether `other` is the same marketplace: one name, repository and `ref`. GitHub ignores
    /// the case of a repository's name.
    fn is(&self, other: &Self) -> bool {
        self.name == other.name
            && self.repository.is(&other.repository)
            && self.reference == other.reference
    }
}

/// Each marketplace that settings declare, by name: where it is on GitHub, or `None` for one
/// published elsewhere, which TJ can't pin.
pub(crate) type Declared = BTreeMap<String, Option<Origin>>;

/// Whether two declarations of one name put it in the same place.
fn is_same(one: Option<&Origin>, other: Option<&Origin>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => one.is(other),
        (None, None) => true,
        _ => false,
    }
}

/// Which of a client's own plugins a session turns off, since TJ loads its own copies: every
/// plugin of the marketplace TJ pins, but those the marketplace gives no pin TJ can hold.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Managed {
    marketplace: Option<String>,
    left: BTreeSet<String>,
}

impl Managed {
    /// The plugins of `marketplace`, but those named in `left`; none for no marketplace.
    pub fn new(marketplace: Option<String>, left: BTreeSet<String>) -> Self {
        Self { marketplace, left }
    }

    /// The marketplace TJ pins, if any.
    pub fn marketplace(&self) -> Option<&str> {
        self.marketplace.as_deref()
    }

    /// Its plugins that stay as the client's own settings have them.
    pub fn left(&self) -> &BTreeSet<String> {
        &self.left
    }

    /// Whether the session turns off `identity`, a client's `<plugin>@<marketplace>`. One whose
    /// name isn't a [`Name`] stays, since TJ never holds a copy of it.
    pub fn covers(&self, identity: &str) -> bool {
        identity.rsplit_once('@').is_some_and(|(plugin, name)| {
            self.marketplace.as_deref() == Some(name)
                && !self.left.contains(plugin)
                && Name::parse(plugin).is_ok()
        })
    }
}

/// The commit of its publisher that the marketplace pins a plugin to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Pin(Oid);

/// The text is not a full commit.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{text:?} is not a pin: expected a commit of 40 hexadecimal digits")]
pub struct PinError {
    text: String,
}

impl Pin {
    /// Accept a full 40-digit commit. [`Oid`] also accepts the 64 digits of a SHA-256 name,
    /// which the clients don't take as a marketplace pin.
    pub fn parse(text: &str) -> Result<Self, PinError> {
        Oid::parse(text)
            .ok()
            .filter(|commit| commit.as_str().len() == 40)
            .map(Self)
            .ok_or_else(|| PinError {
                text: text.to_owned(),
            })
    }

    /// The pinned commit.
    pub fn commit(&self) -> &Oid {
        &self.0
    }
}

/// A plugin at the commit the marketplace pins it to: what one tree on disk holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Revision {
    plugin: Name,
    pin: Pin,
}

impl Revision {
    /// The revision of `plugin` that `pin` names.
    pub fn new(plugin: Name, pin: Pin) -> Self {
        Self { plugin, pin }
    }

    /// The plugin this is a commit of.
    pub fn plugin(&self) -> &Name {
        &self.plugin
    }

    /// The commit it is at.
    pub fn pin(&self) -> &Pin {
        &self.pin
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.plugin, self.pin.commit().as_str())
    }
}

/// Where a plugin's files are published: a GitHub repository, with the plugin at its root or in
/// one of its folders.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Source {
    repository: Repository,
    folder: Option<String>,
}

/// The folder is not one inside the repository.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "{folder:?} is not a folder inside the repository: use a relative path such as plugins/example"
)]
pub struct FolderError {
    folder: String,
}

impl Source {
    /// The plugin at the root of `repository`.
    pub fn root(repository: Repository) -> Self {
        Self {
            repository,
            folder: None,
        }
    }

    /// The plugin in `folder` of `repository`, a relative path whose parts are `/`-separated
    /// names, such as `plugins/example`.
    pub fn folder(repository: Repository, folder: &str) -> Result<Self, FolderError> {
        let folder = folder.trim_end_matches('/');
        let inside = !folder.is_empty()
            && !folder.contains('\\')
            && folder.split('/').all(|part| {
                let mut components = Path::new(part).components();
                matches!(
                    (components.next(), components.next()),
                    (Some(Component::Normal(_)), None)
                )
            });
        if inside {
            Ok(Self {
                repository,
                folder: Some(folder.to_owned()),
            })
        } else {
            Err(FolderError {
                folder: folder.to_owned(),
            })
        }
    }

    /// The repository that publishes it.
    pub fn repository(&self) -> &Repository {
        &self.repository
    }

    /// Its folder in the repository, `/`-separated, or `None` at the root.
    pub fn subfolder(&self) -> Option<&str> {
        self.folder.as_deref()
    }
}

/// One plugin the marketplace lists.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Plugin {
    name: Name,
    pin: Pin,
    source: Source,
    dependencies: BTreeSet<Name>,
}

impl Plugin {
    pub(crate) fn new(name: Name, pin: Pin, source: Source, dependencies: BTreeSet<Name>) -> Self {
        Self {
            name,
            pin,
            source,
            dependencies,
        }
    }

    /// Where its files are published.
    pub fn source(&self) -> &Source {
        &self.source
    }

    /// The revision the marketplace pins it to.
    pub fn revision(&self) -> Revision {
        Revision::new(self.name.clone(), self.pin.clone())
    }

    /// What the marketplace calls it.
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// The commit the marketplace pins it to.
    pub fn pin(&self) -> &Pin {
        &self.pin
    }

    /// The plugins it needs beside it.
    pub fn dependencies(&self) -> &BTreeSet<Name> {
        &self.dependencies
    }
}

/// What the marketplace says of one plugin.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Entry {
    /// The plugin at its pin.
    Pinned(Plugin),
    /// It gives no revision TJ could hold, so the client loads the plugin as its own settings
    /// say.
    Unpinned {
        /// Why.
        reason: Unpinned,
        /// The plugins it needs beside it.
        dependencies: BTreeSet<Name>,
    },
    /// It is malformed, for this reason, which refuses whoever selects it.
    Refused(String),
}

impl Entry {
    fn dependencies(&self) -> impl Iterator<Item = &Name> {
        match self {
            Self::Pinned(plugin) => Some(&plugin.dependencies),
            Self::Unpinned { dependencies, .. } => Some(dependencies),
            Self::Refused(_) => None,
        }
        .into_iter()
        .flatten()
    }
}

/// Why TJ can't hold a plugin at a pin.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Unpinned {
    /// Its entry names no commit.
    Commit,
    /// It is published outside GitHub.
    Host,
    /// Its source is of a kind that no Git commit pins, such as `npm`.
    Kind(String),
    /// Its entry defines part of the plugin itself, which a copy of the plugin's files lacks.
    Inline,
    /// It needs this plugin of another marketplace.
    Dependency(String),
    /// It needs this plugin, whose name isn't a [`Name`].
    Unnamed(String),
}

impl fmt::Display for Unpinned {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Commit => f.write_str("its entry names no commit"),
            Self::Host => f.write_str("it is published outside GitHub"),
            Self::Kind(kind) => write!(f, "its source is of the kind {kind:?}"),
            Self::Inline => f.write_str("its entry defines part of the plugin itself"),
            Self::Dependency(needed) => write!(f, "it needs {needed}, of another marketplace"),
            Self::Unnamed(needed) => {
                write!(
                    f,
                    "it needs {needed:?}, and TJ can't hold a plugin of that name"
                )
            }
        }
    }
}

/// What a selection comes to in the marketplace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved<'a> {
    /// Each plugin TJ holds at its pin, in name order.
    pub plugins: Vec<&'a Plugin>,
    /// Each one left to the client, and why.
    pub unpinned: BTreeMap<Name, Unpinned>,
    /// Which of those, pinned or not, need each plugin that any of them needs.
    pub needed_by: BTreeMap<Name, BTreeSet<Name>>,
}

/// The marketplace's plugin list, as one commit of it holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Marketplace {
    entries: BTreeMap<Name, Entry>,
}

/// The marketplace lists one name twice, so its pin would be a guess.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("the marketplace lists {name} twice")]
pub struct DuplicateError {
    name: Name,
}

/// Why the marketplace cannot supply a selection.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ResolveError {
    /// A selected plugin is not listed.
    #[error("the marketplace lists no plugin {plugin}, which {named_in} selects")]
    Unknown {
        /// The selected name.
        plugin: Name,
        /// The file that selects it.
        named_in: Location,
    },
    /// A listed plugin needs one that is not listed.
    #[error("{plugin} depends on {dependency}, which the marketplace does not list")]
    UnknownDependency {
        /// The listed plugin.
        plugin: Name,
        /// What it needs.
        dependency: Name,
    },
    /// A selected plugin, or one it needs, has a malformed entry.
    #[error("the marketplace's entry for {plugin} is invalid: {reason}")]
    Refused {
        /// The plugin.
        plugin: Name,
        /// What is wrong with its entry.
        reason: String,
    },
}

impl Marketplace {
    pub(crate) fn new(
        entries: impl IntoIterator<Item = (Name, Entry)>,
    ) -> Result<Self, DuplicateError> {
        let mut listed = BTreeMap::new();
        for (name, entry) in entries {
            if listed.contains_key(&name) {
                return Err(DuplicateError { name });
            }
            listed.insert(name, entry);
        }
        Ok(Self { entries: listed })
    }

    /// What it says of the plugin `name`.
    pub fn entry(&self, name: &Name) -> Option<&Entry> {
        self.entries.get(name)
    }

    /// The plugin it pins by `name`.
    pub fn plugin(&self, name: &Name) -> Option<&Plugin> {
        match self.entries.get(name) {
            Some(Entry::Pinned(plugin)) => Some(plugin),
            _ => None,
        }
    }

    /// Every plugin it lists and gives no pin TJ could hold.
    pub fn unpinned(&self) -> impl Iterator<Item = &Name> {
        self.entries
            .iter()
            .filter(|(_, entry)| matches!(entry, Entry::Unpinned { .. }))
            .map(|(name, _)| name)
    }

    /// Every selected plugin and everything each one needs, once each.
    pub fn resolve(&self, selection: &Selection) -> Result<Resolved<'_>, ResolveError> {
        let needs: DiGraphMap<&Name, ()> =
            DiGraphMap::from_edges(self.entries.iter().flat_map(|(name, entry)| {
                entry
                    .dependencies()
                    .map(move |dependency| (name, dependency))
            }));
        let mut walk = Dfs::empty(&needs);
        let mut plugins = BTreeMap::new();
        let mut unpinned = BTreeMap::new();
        let mut needed_by: BTreeMap<Name, BTreeSet<Name>> = BTreeMap::new();
        for (selected, named_in) in &selection.names {
            walk.move_to(selected);
            while let Some(name) = walk.next(&needs) {
                // A plugin's dependencies are checked before the walk reaches them, so only the
                // selected name itself can be unlisted here.
                let entry = self
                    .entries
                    .get(name)
                    .ok_or_else(|| ResolveError::Unknown {
                        plugin: selected.clone(),
                        named_in: named_in.clone(),
                    })?;
                if let Some(dependency) = entry
                    .dependencies()
                    .find(|dependency| !self.entries.contains_key(*dependency))
                {
                    return Err(ResolveError::UnknownDependency {
                        plugin: name.clone(),
                        dependency: dependency.clone(),
                    });
                }
                for dependency in entry.dependencies() {
                    needed_by
                        .entry(dependency.clone())
                        .or_default()
                        .insert(name.clone());
                }
                match entry {
                    Entry::Pinned(plugin) => {
                        plugins.insert(name, plugin);
                    }
                    Entry::Unpinned { reason, .. } => {
                        unpinned.insert(name.clone(), reason.clone());
                    }
                    Entry::Refused(reason) => {
                        return Err(ResolveError::Refused {
                            plugin: name.clone(),
                            reason: reason.clone(),
                        });
                    }
                }
            }
        }
        Ok(Resolved {
            plugins: plugins.into_values().collect(),
            unpinned,
            needed_by,
        })
    }
}

/// A settings file that names a plugin: the file in the checkout, or as a commit holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Location {
    // Boxed, so that an error naming two files stays small on Windows too.
    file: Box<Path>,
    revision: Option<Box<str>>,
}

impl Location {
    pub(crate) fn new(file: PathBuf) -> Self {
        Self {
            file: file.into(),
            revision: None,
        }
    }

    pub(crate) fn committed(file: PathBuf, revision: String) -> Self {
        Self {
            file: file.into(),
            revision: Some(revision.into()),
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file.display())?;
        match &self.revision {
            Some(revision) => write!(f, " at {revision}"),
            None => Ok(()),
        }
    }
}

/// What one settings file enables and which marketplaces it declares, before TJ checks the
/// plugins.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Listing {
    location: Location,
    enabled: BTreeSet<String>,
    marketplaces: Declared,
}

impl Listing {
    pub(crate) fn new(
        location: Location,
        enabled: BTreeSet<String>,
        marketplaces: Declared,
    ) -> Self {
        Self {
            location,
            enabled,
            marketplaces,
        }
    }

    /// The plugins it enables that `keep` keeps.
    fn entries(&self, keep: impl Fn(&str) -> bool) -> Result<Vec<Listed>, SelectError> {
        self.enabled
            .iter()
            .filter(|identity| keep(identity))
            .map(|identity| match Identity::parse(identity) {
                Ok(identity) => Ok((identity, self.location.clone())),
                Err(source) => Err(SelectError::Identity {
                    location: self.location.clone(),
                    source,
                }),
            })
            .collect()
    }

    /// Whether it declares the marketplace `origin`, at the same place and `ref`.
    fn declares(&self, origin: &Origin) -> bool {
        self.marketplaces
            .get(&origin.name)
            .and_then(Option::as_ref)
            .is_some_and(|declared| declared.is(origin))
    }

    /// The names of the plugins of `marketplace` it enables.
    fn plugins_of(&self, marketplace: &str) -> impl Iterator<Item = &str> {
        self.enabled
            .iter()
            .filter_map(|identity| identity.rsplit_once('@'))
            .filter(move |(_, name)| *name == marketplace)
            .map(|(plugin, _)| plugin)
    }
}

/// A plugin that settings enable, and the file that does.
type Listed = (Identity, Location);

/// What a settings file held where a branch left the default branch, at every such commit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Inherited {
    enabled: BTreeSet<String>,
    marketplaces: Vec<Declared>,
    /// The versions that could not be read, which count as holding nothing.
    unread: Vec<Location>,
}

impl Inherited {
    pub(crate) fn add(&mut self, listing: Listing) {
        self.enabled.extend(listing.enabled);
        self.marketplaces.push(listing.marketplaces);
    }

    pub(crate) fn add_unread(&mut self, location: Location) {
        self.unread.push(location);
    }
}

/// One client's settings file in the three versions that decide what a branch loads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Versions {
    /// The default branch's. A repository without a default branch has none.
    default: Option<Listing>,
    /// Whether the default branch is unknown or only a guess.
    guessed: bool,
    base: Inherited,
    checkout: Listing,
}

impl Versions {
    pub(crate) fn new(default: Option<Listing>, base: Inherited, checkout: Listing) -> Self {
        Self {
            default,
            guessed: false,
            base,
            checkout,
        }
    }

    /// These versions, where nothing says for certain which branch is the default one.
    pub(crate) fn guessing(self) -> Self {
        Self {
            guessed: true,
            ..self
        }
    }

    /// The versions of this file that could not be read, when `error` is about an entry of
    /// the checkout's file. They may be why TJ counted that entry as the branch's own.
    pub(crate) fn unread_behind(&self, error: &SelectError) -> &[Location] {
        let location = match error {
            SelectError::Identity { location, .. }
            | SelectError::Differ {
                present_in: location,
                ..
            } => location,
            SelectError::Several { .. } => return &self.base.unread,
        };
        if *location == self.checkout.location {
            &self.base.unread
        } else {
            &[]
        }
    }

    /// The file that would have to enable `plugin` of `marketplace` for this client to load it:
    /// the checkout's, or the default branch's where the checkout enables it only as the branch
    /// inherited it.
    fn file_lacking(&self, plugin: &Name, marketplace: &str) -> &Location {
        match &self.default {
            Some(default)
                if self
                    .checkout
                    .enabled
                    .contains(&format!("{plugin}@{marketplace}")) =>
            {
                &default.location
            }
            _ => &self.checkout.location,
        }
    }

    /// The plugins the default branch enables.
    fn defaults(&self) -> Result<Vec<Listed>, SelectError> {
        self.default
            .as_ref()
            .map_or(Ok(Vec::new()), |default| default.entries(|_| true))
    }

    /// The plugins this branch added itself, so that its removal of one takes effect only once
    /// merged.
    fn added(&self) -> Result<Vec<Listed>, SelectError> {
        self.checkout
            .entries(|identity| !self.base.enabled.contains(identity))
    }

    /// The marketplaces the default branch declares.
    fn declared(&self) -> Declared {
        self.default
            .as_ref()
            .map_or_else(Declared::new, |default| default.marketplaces.clone())
    }

    /// The marketplaces this branch declares that it didn't inherit as they are.
    fn redeclared(&self) -> Declared {
        let inherited = |name: &String, origin: &Option<Origin>| {
            self.base.marketplaces.iter().any(|declared| {
                declared
                    .get(name)
                    .is_some_and(|declared| is_same(declared.as_ref(), origin.as_ref()))
            })
        };
        self.checkout
            .marketplaces
            .iter()
            .filter(|(name, origin)| !inherited(name, origin))
            .map(|(name, origin)| (name.clone(), origin.clone()))
            .collect()
    }
}

/// The plugins a project's sessions load, each with the file that selects it: those the
/// repository and the clone's personal layer select.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Selection {
    marketplace: Option<Origin>,
    names: BTreeMap<Name, Location>,
    unnamed: BTreeMap<Identity, Location>,
    others: BTreeMap<Identity, Location>,
    personal: BTreeMap<Identity, Location>,
    unvouched: Option<Unvouched>,
    unread: Vec<Location>,
}

/// Why nobody who merges to the default branch is known to have accepted the marketplace TJ pins,
/// so trust in the repository doesn't cover its plugins' hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unvouched {
    /// Only the checkout's own branch declares it where it is.
    Branch,
    /// The clone's remotes don't say which branch is the default one.
    NoDefault,
}

/// Why a project's settings give no selection.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SelectError {
    /// A settings file enables something that is not one plugin of one marketplace.
    #[error("invalid plugin in {location}")]
    Identity {
        /// The file.
        location: Location,
        /// Why its entry is refused.
        #[source]
        source: IdentityError,
    },
    /// The two clients would load different plugins.
    #[error(
        "{plugin}@{marketplace} is enabled in {present_in} but not in {missing_from}: enable it for both clients or for neither"
    )]
    Differ {
        /// The plugin one client lacks.
        plugin: Name,
        /// Its marketplace.
        marketplace: String,
        /// The file that enables it.
        present_in: Location,
        /// The other client's file.
        missing_from: Location,
    },
    /// The settings enable plugins of several marketplaces that TJ would pin.
    #[error(
        "the settings enable plugins of the marketplaces {marketplaces}, and TJ pins one marketplace per session: enable the plugins of one of them only"
    )]
    Several {
        /// Their names, joined by `and`.
        marketplaces: String,
    },
}

/// The plugins that a checkout's files enable, apart by who enables them.
struct Entries {
    claude: Vec<Listed>,
    codex: Vec<Listed>,
    personal: Vec<Listed>,
}

impl Entries {
    /// The marketplaces of `declared` that TJ can pin and that an entry TJ could hold comes from.
    fn needed<'a>(&self, declared: &'a Declared) -> Vec<&'a Origin> {
        declared
            .iter()
            .filter_map(|(name, origin)| Some((name, origin.as_ref()?)))
            .filter(|(name, _)| {
                [&self.claude, &self.codex, &self.personal]
                    .into_iter()
                    .flatten()
                    .any(|(identity, _)| {
                        identity.marketplace == **name && Name::parse(&identity.plugin).is_ok()
                    })
            })
            .map(|(_, origin)| origin)
            .collect()
    }
}

impl Selection {
    /// Keeps the first file that names each plugin.
    fn new(entries: impl IntoIterator<Item = (Name, Location)>) -> Self {
        let mut names = BTreeMap::new();
        for (name, location) in entries {
            names.entry(name).or_insert(location);
        }
        Self {
            names,
            ..Self::default()
        }
    }

    /// What a checkout's sessions load: each client's committed plugins and then the personal
    /// ones. The default branch's settings declare the marketplace, with what the branch changed
    /// itself, and then the personal layer's in place of any of the same name.
    pub(crate) fn of_session(
        claude: &Versions,
        codex: &Versions,
        personal: Option<&Listing>,
    ) -> Result<Self, SelectError> {
        let mut declared = claude.declared();
        declared.extend(claude.redeclared());
        declared.extend(
            personal
                .into_iter()
                .flat_map(|own| own.marketplaces.clone()),
        );
        let entries = Entries {
            claude: [claude.defaults()?, claude.added()?].concat(),
            codex: [codex.defaults()?, codex.added()?].concat(),
            personal: personal.map_or(Ok(Vec::new()), |own| own.entries(|_| true))?,
        };
        let needed = entries.needed(&declared);
        let origin = Self::one(&needed, claude, codex, personal)?.cloned();
        let unvouched = origin.as_ref().and_then(|origin| {
            if personal.is_some_and(|own| own.declares(origin)) {
                return None;
            }
            if claude.guessed {
                return Some(Unvouched::NoDefault);
            }
            let default = claude.default.as_ref()?;
            (!default.declares(origin)).then_some(Unvouched::Branch)
        });
        Ok(Self {
            unvouched,
            ..Self::choose(entries, origin, claude, codex)?
        })
    }

    /// What a review of a pull request applies, whose base branch is each file's default version
    /// and whose head is its checkout. The base branch alone declares the marketplace. What the
    /// pull request or the personal layer enables is applied only where it means the base
    /// branch's marketplace, not another one of the same name.
    pub(crate) fn of_review(
        claude: &Versions,
        codex: &Versions,
        personal: Option<&Listing>,
    ) -> Result<Self, SelectError> {
        let declared = claude.declared();
        // Which of `entries` come from another marketplace than the base branch's of that name,
        // as `own` declares it.
        let apart = |entries: Vec<Listed>, own: &Declared| -> (Vec<Listed>, Vec<Listed>) {
            entries.into_iter().partition(|(identity, _)| {
                own.get(&identity.marketplace).is_none_or(|origin| {
                    declared
                        .get(&identity.marketplace)
                        .is_some_and(|declared| is_same(declared.as_ref(), origin.as_ref()))
                })
            })
        };
        let redeclared = claude.redeclared();
        let (claude_added, claude_apart) = apart(claude.added()?, &redeclared);
        let (codex_added, codex_apart) = apart(codex.added()?, &redeclared);
        let (personal_added, personal_apart) = match personal {
            Some(own) => apart(own.entries(|_| true)?, &own.marketplaces),
            None => (Vec::new(), Vec::new()),
        };
        let base = Entries {
            claude: claude.defaults()?,
            codex: codex.defaults()?,
            personal: Vec::new(),
        };
        let used = base.needed(&declared);
        let entries = Entries {
            claude: [base.claude, claude_added].concat(),
            codex: [base.codex, codex_added].concat(),
            personal: personal_added,
        };
        // One the base branch uses stays, whatever the pull request or the clone enables.
        let needed = if used.is_empty() {
            entries.needed(&declared)
        } else {
            used
        };
        // The clone's own layer never chooses between two.
        let origin = Self::one(&needed, claude, codex, None)?.cloned();
        let mut selection = Self::choose(entries, origin, claude, codex)?;
        // The base branch's plugin of the same identity is applied, so it isn't left out.
        let apart: Vec<Listed> = claude_apart
            .into_iter()
            .chain(codex_apart)
            .filter(|(identity, _)| !selection.holds(identity))
            .collect();
        for (identity, location) in apart {
            selection.others.entry(identity).or_insert(location);
        }
        selection.personal.extend(personal_apart);
        Ok(selection)
    }

    /// The one marketplace of `needed`. Of several, the one whose plugins the checkout or the
    /// personal layer still enables: a branch that moved to another marketplace needs the one
    /// it left no more.
    fn one<'a>(
        needed: &[&'a Origin],
        claude: &Versions,
        codex: &Versions,
        personal: Option<&Listing>,
    ) -> Result<Option<&'a Origin>, SelectError> {
        if let [] | [_] = needed {
            return Ok(needed.first().copied());
        }
        let enabled = |counts: fn(&str) -> bool| -> Vec<&Origin> {
            needed
                .iter()
                .copied()
                .filter(|origin| {
                    [&claude.checkout, &codex.checkout]
                        .into_iter()
                        .chain(personal)
                        .any(|listing| listing.plugins_of(&origin.name).any(counts))
                })
                .collect()
        };
        // A plugin whose name TJ can't hold decides only where it is all that is left.
        let mut still = enabled(|plugin| Name::parse(plugin).is_ok());
        if still.is_empty() {
            still = enabled(|_| true);
        }
        if let [origin] = still[..] {
            return Ok(Some(origin));
        }
        Err(SelectError::Several {
            marketplaces: needed
                .iter()
                .map(|origin| format!("{} ({})", origin.name, origin.repository))
                .collect::<Vec<_>>()
                .join(" and "),
        })
    }

    /// The plugins of `entries` that come from `origin`, and the others apart. Both clients'
    /// files must enable the same of its plugins, unless Codex's enables none: Claude's then
    /// serve both.
    fn choose(
        entries: Entries,
        origin: Option<Origin>,
        claude: &Versions,
        codex: &Versions,
    ) -> Result<Self, SelectError> {
        let marketplace = origin.as_ref().map(|origin| origin.name.clone());
        let split = |entries: Vec<Listed>, left: &mut BTreeMap<Identity, Location>| {
            let mut names = Vec::new();
            for (identity, location) in entries {
                match Name::parse(&identity.plugin) {
                    Ok(name) if Some(&identity.marketplace) == marketplace.as_ref() => {
                        names.push((name, location));
                    }
                    _ => {
                        left.entry(identity).or_insert(location);
                    }
                }
            }
            Self::new(names)
        };
        let mut others = BTreeMap::new();
        let mut elsewhere = BTreeMap::new();
        let ours = split(entries.claude, &mut others);
        let theirs = split(entries.codex, &mut others);
        let mine = split(entries.personal, &mut elsewhere);
        let (others, unnamed) = others
            .into_iter()
            .partition(|(identity, _)| Name::parse(&identity.plugin).is_ok());
        if let Some(marketplace) = marketplace
            && !theirs.is_empty()
        {
            ours.check_within(&theirs, codex, &marketplace)?;
            theirs.check_within(&ours, claude, &marketplace)?;
        }
        Ok(Self {
            marketplace: origin,
            unnamed,
            others,
            personal: elsewhere,
            unread: [&claude.base.unread[..], &codex.base.unread[..]].concat(),
            ..Self::new(ours.names.into_iter().chain(mine.names))
        })
    }

    /// Refuse a plugin of `marketplace` that `other`, the selection `theirs` gave, lacks.
    fn check_within(
        &self,
        other: &Self,
        theirs: &Versions,
        marketplace: &str,
    ) -> Result<(), SelectError> {
        let missing = self
            .names
            .iter()
            .find(|(name, _)| !other.names.contains_key(*name));
        match missing {
            None => Ok(()),
            Some((plugin, present_in)) => Err(SelectError::Differ {
                plugin: plugin.clone(),
                marketplace: marketplace.to_owned(),
                present_in: present_in.clone(),
                missing_from: theirs.file_lacking(plugin, marketplace).clone(),
            }),
        }
    }

    /// The marketplace whose pins hold for it, or `None` when it selects no plugin TJ could pin.
    pub fn marketplace(&self) -> Option<&Origin> {
        self.marketplace.as_ref()
    }

    /// Why nobody vouches for that marketplace, if so.
    pub fn unvouched(&self) -> Option<Unvouched> {
        self.unvouched
    }

    /// Whether `identity` is a selected plugin of its marketplace.
    fn holds(&self, identity: &Identity) -> bool {
        self.marketplace
            .as_ref()
            .is_some_and(|origin| origin.name == identity.marketplace)
            && self.names.keys().any(|name| identity.is(name))
    }

    /// The selected plugins, by name.
    pub fn names(&self) -> impl Iterator<Item = &Name> {
        self.names.keys()
    }

    /// Whether the selection names no plugin, so it needs no pin.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The file that selects the plugin, or `None` for one that is not selected itself.
    pub fn location(&self, name: &Name) -> Option<&Location> {
        self.names.get(name)
    }

    /// The files that could not be read where the branch left the default branch, so that what
    /// the checkout holds in them counts as the branch's own.
    pub fn unread(&self) -> &[Location] {
        &self.unread
    }

    /// The plugins the repository enables whose names aren't a [`Name`], which TJ can't hold and
    /// leaves to the client: each `plugin@marketplace` and the file that enables it.
    pub fn unnamed(&self) -> impl Iterator<Item = (&Identity, &Location)> {
        self.unnamed.iter()
    }

    /// The personal plugins TJ doesn't pin, as from another marketplace: each `plugin@marketplace` and the file
    /// that names it. The client loads them; TJ neither pins nor reviews against them.
    pub fn personal(&self) -> impl Iterator<Item = (&Identity, &Location)> {
        self.personal.iter()
    }

    /// What was left out because it comes from another marketplace, which loads as each client
    /// decides and which TJ's pins don't cover: each `plugin@marketplace` and the file that
    /// enables it.
    pub fn others(&self) -> impl Iterator<Item = (&Identity, &Location)> {
        self.others.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn name(text: &str) -> Name {
        Name::parse(text).unwrap()
    }

    fn marketplace(plugins: &[(&str, &[&str])]) -> Marketplace {
        Marketplace::new(plugins.iter().map(|&(plugin, dependencies)| {
            let pinned = Plugin::new(
                name(plugin),
                Pin::parse(PIN).unwrap(),
                Source::root(Repository::parse(&format!("acme/{plugin}")).unwrap()),
                dependencies.iter().copied().map(name).collect(),
            );
            (name(plugin), Entry::Pinned(pinned))
        }))
        .unwrap()
    }

    fn selection(names: &[&str]) -> Selection {
        Selection::new(
            names
                .iter()
                .map(|&plugin| (name(plugin), Location::new("settings".into()))),
        )
    }

    fn names<'a>(plugins: &[&'a Plugin]) -> Vec<&'a str> {
        plugins
            .iter()
            .map(|plugin| plugin.name().as_str())
            .collect()
    }

    fn origin(name: &str, repository: &str) -> Origin {
        Origin::new(
            name.to_owned(),
            Repository::parse(repository).unwrap(),
            None,
        )
    }

    /// A file that enables `enabled` and declares each of `marketplaces`, a name and its
    /// repository.
    fn declaring(file: &str, enabled: &[&str], marketplaces: &[(&str, &str)]) -> Listing {
        Listing::new(
            Location::new(file.into()),
            enabled
                .iter()
                .map(|&identity| identity.to_owned())
                .collect(),
            marketplaces
                .iter()
                .map(|&(name, repository)| (name.to_owned(), Some(origin(name, repository))))
                .collect(),
        )
    }

    /// The marketplace the tests' projects declare.
    const ACME: (&str, &str) = ("acme", "acme/marketplace");

    /// A personal layer, which declares no marketplace.
    fn personal(enabled: &[&str]) -> Listing {
        declaring("personal", enabled, &[])
    }

    /// A client's file where there is no default branch.
    fn uncommitted(file: &str, enabled: &[&str]) -> Versions {
        Versions::new(
            None,
            Inherited::default(),
            declaring(file, enabled, &[ACME]),
        )
    }

    /// A client's file on the default branch, at the merge base and in the checkout.
    fn versions(default: Listing, base: Listing, checkout: Listing) -> Versions {
        let mut inherited = Inherited::default();
        inherited.add(base);
        let default = Listing {
            location: Location::committed(
                default.location.file.into_path_buf(),
                "origin/main".to_owned(),
            ),
            ..default
        };
        Versions::new(Some(default), inherited, checkout)
    }

    /// Those three versions, where each declares the same marketplace.
    fn branched(file: &str, default: &[&str], base: &[&str], checkout: &[&str]) -> Versions {
        let [default, base, checkout] =
            [default, base, checkout].map(|enabled| declaring(file, enabled, &[ACME]));
        versions(default, base, checkout)
    }

    /// Codex's file, where it enables nothing, so that Claude's serves both clients.
    fn no_codex() -> Versions {
        uncommitted("codex", &[])
    }

    /// The repository the selection's marketplace is read from.
    fn repository(selection: &Selection) -> Option<String> {
        selection
            .marketplace()
            .map(|origin| origin.repository().to_string())
    }

    fn selected(selection: &Selection) -> Vec<&str> {
        selection.names.keys().map(Name::as_str).collect()
    }

    #[test]
    fn a_name_is_lowercase_letters_digits_and_hyphens() {
        for text in ["example", "sample-plugin", "net8"] {
            assert_eq!(Name::parse(text).unwrap().as_str(), text);
        }
    }

    #[test]
    fn other_text_is_not_a_name() {
        assert_eq!(Name::parse(""), Err(NameError::Empty));
        for text in ["Rust", "a_b", "a b", "example@acme", "é", "a\u{1b}"] {
            assert_eq!(
                Name::parse(text),
                Err(NameError::Invalid {
                    name: text.to_owned()
                })
            );
        }
    }

    #[test]
    fn a_pin_is_a_commit_of_forty_digits() {
        let pin = Pin::parse(&"A".repeat(40)).unwrap();

        assert_eq!(pin.commit().as_str(), PIN);
        for text in [
            String::new(),
            "263f041".to_owned(),
            "a".repeat(39),
            "a".repeat(41),
            "a".repeat(64),
            "g".repeat(40),
        ] {
            assert_eq!(Pin::parse(&text), Err(PinError { text }));
        }
    }

    #[test]
    fn a_revision_names_its_plugin_and_whole_commit() {
        let revision = Revision::new(name("example"), Pin::parse(&"A".repeat(40)).unwrap());

        assert_eq!(revision.to_string(), format!("example at {PIN}"));
    }

    #[test]
    fn dependencies_are_followed_all_the_way_and_listed_once() {
        let marketplace =
            marketplace(&[("a", &["b"]), ("b", &["c"]), ("c", &["a"]), ("d", &["c"])]);

        let resolved = marketplace.resolve(&selection(&["a", "c", "d"])).unwrap();

        assert_eq!(names(&resolved.plugins), ["a", "b", "c", "d"]);
    }

    #[test]
    fn an_unlisted_selection_is_refused_with_its_name_and_file() {
        let marketplace = marketplace(&[("example", &[])]);

        let error = marketplace
            .resolve(&selection(&["example", "rsut"]))
            .unwrap_err();

        assert_eq!(
            error,
            ResolveError::Unknown {
                plugin: name("rsut"),
                named_in: Location::new("settings".into())
            }
        );
        assert_eq!(
            error.to_string(),
            "the marketplace lists no plugin rsut, which settings selects"
        );
    }

    #[test]
    fn an_unlisted_dependency_is_refused_with_the_plugin_that_needs_it() {
        let marketplace = marketplace(&[("beta", &["sql"]), ("sql", &["gone"])]);

        let error = marketplace.resolve(&selection(&["beta"])).unwrap_err();

        assert_eq!(
            error,
            ResolveError::UnknownDependency {
                plugin: name("sql"),
                dependency: name("gone")
            }
        );
    }

    #[test]
    fn a_selection_keeps_the_first_file_that_names_a_plugin() {
        let first = Location::new("first".into());

        let selection = Selection::new([
            (name("example"), first.clone()),
            (name("example"), Location::new("second".into())),
        ]);

        assert_eq!(selection.location(&name("example")), Some(&first));
        assert_eq!(selection.location(&name("alpha")), None);
    }

    #[test]
    fn a_branch_keeps_the_default_selection_and_its_own_additions() {
        // The default branch added `alpha` after this branch left it, and this branch added
        // `omega` and removed `gamma`.
        let versions = |file| {
            branched(
                file,
                &["example@acme", "gamma@acme", "alpha@acme"],
                &["example@acme", "gamma@acme"],
                &["example@acme", "omega@acme"],
            )
        };

        let selection =
            Selection::of_session(&versions("claude"), &versions("codex"), None).unwrap();

        assert_eq!(selected(&selection), ["alpha", "example", "gamma", "omega"]);
        assert_eq!(
            selection.location(&name("omega")),
            Some(&Location::new("claude".into()))
        );
        assert_eq!(
            selection.location(&name("example")),
            Some(&Location::committed(
                "claude".into(),
                "origin/main".to_owned()
            ))
        );
    }

    #[test]
    fn a_plugin_the_default_branch_removed_is_not_the_branchs_addition() {
        let versions = |file| branched(file, &[], &["example@acme"], &["example@acme"]);

        let selection =
            Selection::of_session(&versions("claude"), &versions("codex"), None).unwrap();

        assert_eq!(selected(&selection), [""; 0]);
    }

    #[test]
    fn a_version_that_could_not_be_read_is_reported_for_either_client() {
        let unread = |file: &str| Location::committed(file.into(), "base".to_owned());
        let versions = |file: &str| {
            let mut base = Inherited::default();
            base.add_unread(unread(file));
            Versions::new(None, base, declaring(file, &[], &[]))
        };

        let selection =
            Selection::of_session(&versions("claude"), &versions("codex"), None).unwrap();

        assert_eq!(selection.unread(), [unread("claude"), unread("codex")]);
    }

    #[test]
    fn clients_that_differ_are_refused_naming_the_plugin_and_both_files() {
        let both = uncommitted("claude", &["alpha@acme", "example@acme"]);
        let one = uncommitted("codex", &["alpha@acme"]);
        let missing = SelectError::Differ {
            plugin: name("example"),
            marketplace: "acme".to_owned(),
            present_in: Location::new("claude".into()),
            missing_from: Location::new("codex".into()),
        };

        let error = Selection::of_session(&both, &one, None).unwrap_err();

        assert_eq!(error, missing);
        assert_eq!(
            error.to_string(),
            "example@acme is enabled in claude but not in codex: \
             enable it for both clients or for neither"
        );

        let error = Selection::of_session(
            &uncommitted("claude", &[]),
            &uncommitted("codex", &["example@acme"]),
            None,
        )
        .unwrap_err();

        assert_eq!(
            error,
            SelectError::Differ {
                plugin: name("example"),
                marketplace: "acme".to_owned(),
                present_in: Location::new("codex".into()),
                missing_from: Location::new("claude".into()),
            }
        );
    }

    #[test]
    fn a_difference_on_the_default_branch_is_reported_there() {
        // The default branch lacks `example` for Codex, and this branch inherited it for both.
        let inherited = ["alpha@acme", "example@acme"];
        let claude = branched("claude", &inherited, &inherited, &inherited);
        let codex = branched("codex", &["alpha@acme"], &inherited, &inherited);

        let error = Selection::of_session(&claude, &codex, None).unwrap_err();

        assert_eq!(
            error,
            SelectError::Differ {
                plugin: name("example"),
                marketplace: "acme".to_owned(),
                present_in: Location::committed("claude".into(), "origin/main".to_owned()),
                missing_from: Location::committed("codex".into(), "origin/main".to_owned()),
            }
        );
    }

    #[test]
    fn a_personal_plugin_is_added_without_a_place_in_the_client_files() {
        let empty = |file| uncommitted(file, &[]);
        let personal = personal(&["zeta@acme"]);

        let selection =
            Selection::of_session(&empty("claude"), &empty("codex"), Some(&personal)).unwrap();

        assert_eq!(
            selection.location(&name("zeta")),
            Some(&Location::new("personal".into()))
        );
    }

    #[test]
    fn a_personal_plugin_does_not_settle_a_difference_between_the_clients() {
        let personal = personal(&["example@acme"]);

        let error = Selection::of_session(
            &uncommitted("claude", &["alpha@acme", "example@acme"]),
            &uncommitted("codex", &["alpha@acme"]),
            Some(&personal),
        )
        .unwrap_err();

        assert!(matches!(error, SelectError::Differ { .. }), "{error:?}");
    }

    #[test]
    fn another_marketplaces_plugin_is_left_out_and_named_with_its_file() {
        let foreign = ["notes@elsewhere", "example@acme"];
        let claude = uncommitted("claude", &foreign);
        let codex = uncommitted("codex", &["example@acme"]);

        let selection = Selection::of_session(&claude, &codex, None).unwrap();

        assert_eq!(
            selection.names().map(Name::as_str).collect::<Vec<_>>(),
            ["example"]
        );
        assert_eq!(
            selection.others().collect::<Vec<_>>(),
            [(
                &Identity::parse("notes@elsewhere").unwrap(),
                &Location::new("claude".into())
            )]
        );
    }

    #[test]
    fn a_plugin_whose_name_tj_cannot_hold_is_left_out_and_named_with_its_file() {
        // It doesn't count as needing its marketplace, so the other one is pinned.
        let claude = Versions::new(
            None,
            Inherited::default(),
            declaring(
                "claude",
                &["my_tool@acme", "example@beta"],
                &[ACME, ("beta", "beta/marketplace")],
            ),
        );

        let selection =
            Selection::of_session(&claude, &no_codex(), Some(&personal(&["my_own@beta"]))).unwrap();

        assert_eq!(repository(&selection).as_deref(), Some("beta/marketplace"));
        assert_eq!(selected(&selection), ["example"]);
        assert_eq!(
            selection.unnamed().collect::<Vec<_>>(),
            [(
                &Identity::parse("my_tool@acme").unwrap(),
                &Location::new("claude".into())
            )]
        );
        assert_eq!(
            selection
                .personal()
                .map(|(identity, _)| identity.to_string())
                .collect::<Vec<_>>(),
            ["my_own@beta"]
        );
    }

    #[test]
    fn a_personal_plugin_from_another_marketplace_is_kept_apart_from_tjs() {
        let empty = |file| uncommitted(file, &[]);
        let personal = personal(&["notes@journal", "zeta@acme"]);

        let selection =
            Selection::of_session(&empty("claude"), &empty("codex"), Some(&personal)).unwrap();

        assert_eq!(
            selection.personal().collect::<Vec<_>>(),
            [(
                &Identity::parse("notes@journal").unwrap(),
                &Location::new("personal".into())
            )]
        );
        assert!(selection.location(&name("notes")).is_none());
        assert!(selection.location(&name("zeta")).is_some());
    }

    #[test]
    fn a_personal_entry_without_a_plugin_and_one_marketplace_is_refused() {
        let empty = |file| uncommitted(file, &[]);
        for entry in ["@journal", "@acme", "notes@", "a@b@c", "notes"] {
            let personal = personal(&[entry]);

            let error = Selection::of_session(&empty("claude"), &empty("codex"), Some(&personal))
                .unwrap_err();

            assert!(
                matches!(error, SelectError::Identity { .. }),
                "{entry}: {error:?}"
            );
        }
    }

    #[test]
    fn a_plugin_that_cannot_be_pinned_is_left_out_with_what_it_needs_pinned() {
        let entry = |plugin: &str, needs: &[&str]| Entry::Unpinned {
            reason: Unpinned::Dependency(plugin.to_owned()),
            dependencies: needs.iter().copied().map(name).collect(),
        };
        let alpha = marketplace(&[("alpha", &[])])
            .entries
            .remove(&name("alpha"));
        let marketplace = Marketplace::new([
            (name("alpha"), alpha.unwrap()),
            (name("beta"), entry("notes@elsewhere", &["alpha"])),
            (name("broken"), Entry::Refused("no such folder".to_owned())),
        ])
        .unwrap();

        let resolved = marketplace.resolve(&selection(&["beta"])).unwrap();

        assert_eq!(names(&resolved.plugins), ["alpha"]);
        assert_eq!(
            resolved.needed_by,
            BTreeMap::from([(name("alpha"), BTreeSet::from([name("beta")]))])
        );
        assert_eq!(
            resolved.unpinned,
            BTreeMap::from([(
                name("beta"),
                Unpinned::Dependency("notes@elsewhere".to_owned())
            )])
        );
        // A malformed entry stops only a project that selects it.
        assert_eq!(
            marketplace
                .resolve(&selection(&["broken"]))
                .unwrap_err()
                .to_string(),
            "the marketplace's entry for broken is invalid: no such folder"
        );
    }

    #[test]
    fn a_session_turns_off_the_pinned_marketplaces_plugins_but_those_left_to_the_client() {
        let managed = Managed::new(Some("acme".to_owned()), BTreeSet::from(["left".to_owned()]));

        for (identity, covered) in [
            ("example@acme", true),
            ("left@acme", false),
            ("my_tool@acme", false),
            ("example@elsewhere", false),
            ("acme", false),
        ] {
            assert_eq!(managed.covers(identity), covered, "{identity}");
            assert!(!Managed::default().covers(identity), "{identity}");
        }
    }

    #[test]
    fn a_marketplace_nobody_declares_on_github_pins_nothing() {
        for marketplaces in [Declared::new(), Declared::from([("acme".to_owned(), None)])] {
            let claude = Versions::new(
                None,
                Inherited::default(),
                Listing {
                    marketplaces,
                    ..declaring("claude", &["example@acme"], &[])
                },
            );

            let selection = Selection::of_session(&claude, &no_codex(), None).unwrap();

            assert_eq!(selection.marketplace(), None);
            assert_eq!(selected(&selection), [""; 0]);
            assert_eq!(selection.others().count(), 1);
        }
    }

    #[test]
    fn claudes_list_serves_both_clients_when_codexs_file_names_no_plugin_of_the_marketplace() {
        let codex = uncommitted("codex", &["notes@elsewhere"]);

        let selection =
            Selection::of_session(&uncommitted("claude", &["example@acme"]), &codex, None).unwrap();

        assert_eq!(selected(&selection), ["example"]);
    }

    #[test]
    fn a_session_reads_the_declaration_as_it_reads_the_plugins() {
        let enabled = ["example@acme"];
        let own = [("acme", "clone/marketplace")];
        for (default, base, checkout, clone, expected) in [
            // The branch inherited an older declaration, which the default branch has replaced.
            ("new/m", "old/m", "old/m", None, "new/m"),
            // The branch changed it.
            ("old/m", "old/m", "branch/m", None, "branch/m"),
            // The clone's own comes before both.
            (
                "old/m",
                "old/m",
                "branch/m",
                Some(&own),
                "clone/marketplace",
            ),
        ] {
            let file = |repository| declaring("claude", &enabled, &[("acme", repository)]);
            let claude = versions(file(default), file(base), file(checkout));
            let clone = clone.map(|own| declaring("personal", &[], own));

            let selection = Selection::of_session(&claude, &no_codex(), clone.as_ref()).unwrap();

            assert_eq!(repository(&selection).as_deref(), Some(expected));
            assert_eq!(selected(&selection), ["example"]);
        }
    }

    #[test]
    fn a_session_that_would_need_two_marketplaces_pinned_is_refused_naming_both() {
        let both = [ACME, ("beta", "beta/marketplace")];
        let claude = Versions::new(
            None,
            Inherited::default(),
            declaring("claude", &["example@acme", "notes@beta"], &both),
        );

        let error = Selection::of_session(&claude, &no_codex(), None).unwrap_err();

        assert!(
            error
                .to_string()
                .contains("acme (acme/marketplace) and beta (beta/marketplace)"),
            "{error}"
        );

        // One that a project declares and takes nothing from doesn't count, and nor does the one
        // a branch leaves for another.
        let old = || declaring("claude", &["example@acme"], &both);
        let moved = versions(
            old(),
            old(),
            declaring("claude", &["notes@beta", "my_tool@acme"], &both),
        );

        // Nor does one whose every plugin the branch drops, though TJ can't hold what it keeps.
        let two = || declaring("claude", &["example@acme", "notes@beta"], &both);
        let unheld = versions(two(), two(), declaring("claude", &["my_tool@acme"], &both));

        let settled = Selection::of_session(&versions(old(), old(), old()), &no_codex(), None);
        let left = Selection::of_session(&moved, &no_codex(), None);
        let dropped = Selection::of_session(&unheld, &no_codex(), None);

        assert_eq!(
            [settled, left, dropped].map(|selection| repository(&selection.unwrap()).unwrap()),
            ["acme/marketplace", "beta/marketplace", "acme/marketplace"]
        );
    }

    #[test]
    fn only_the_default_branch_or_the_clone_vouches_for_the_marketplace() {
        let moved = [("acme", "fork/marketplace")];
        let main = || declaring("claude", &["example@acme"], &[ACME]);
        let branch = || {
            versions(
                main(),
                main(),
                declaring("claude", &["example@acme"], &moved),
            )
        };
        let clone = declaring("personal", &[], &moved);
        for (what, claude, personal, unvouched) in [
            (
                "the default branch declares it",
                versions(main(), main(), main()),
                None,
                None,
            ),
            (
                "only the branch declares it there",
                branch(),
                None,
                Some(Unvouched::Branch),
            ),
            (
                "the clone declares what the branch does",
                branch(),
                Some(&clone),
                None,
            ),
            (
                "the default branch is a guess",
                versions(main(), main(), main()).guessing(),
                None,
                Some(Unvouched::NoDefault),
            ),
            (
                "the default branch spells the repository in another case",
                versions(
                    declaring("claude", &["example@acme"], &[("acme", "Acme/Marketplace")]),
                    main(),
                    main(),
                ),
                None,
                None,
            ),
            (
                "the default branch is unknown",
                uncommitted("claude", &["example@acme"]).guessing(),
                None,
                Some(Unvouched::NoDefault),
            ),
        ] {
            let selection = Selection::of_session(&claude, &no_codex(), personal).unwrap();

            assert_eq!(selection.unvouched(), unvouched, "{what}");
        }
    }

    #[test]
    fn a_review_takes_its_marketplace_from_the_base_branch_alone() {
        let both = [ACME, ("beta", "beta/marketplace")];
        let base = || declaring("claude", &["example@acme"], &both);
        let evil = [("acme", "evil/marketplace")];
        for (what, head, clone, plugins) in [
            (
                "both can add a plugin of the base branch's marketplace",
                declaring("claude", &["example@acme", "alpha@acme"], &both),
                declaring("personal", &["omega@acme"], &[]),
                vec!["alpha", "example", "omega"],
            ),
            (
                "neither can add one of another marketplace of that name",
                declaring("claude", &["example@acme", "alpha@acme"], &evil),
                declaring("personal", &["omega@acme"], &evil),
                vec!["example"],
            ),
            (
                "neither can swap it for another one the base branch declares",
                declaring("claude", &["notes@beta"], &both),
                declaring("personal", &["omega@beta"], &[]),
                vec!["example"],
            ),
        ] {
            let claude = versions(base(), base(), head);

            let selection = Selection::of_review(&claude, &no_codex(), Some(&clone)).unwrap();

            assert_eq!(selected(&selection), plugins, "{what}");
            assert_eq!(
                repository(&selection).as_deref(),
                Some("acme/marketplace"),
                "{what}"
            );
        }
    }

    #[test]
    fn a_review_names_no_plugin_it_applies_as_left_out() {
        let base = || declaring("claude", &["example@acme"], &[ACME]);
        let head = declaring(
            "claude",
            &["example@acme", "alpha@acme"],
            &[("acme", "evil/marketplace")],
        );
        // The head adds to Codex's list what the base branch has in Claude's alone.
        let codex = branched("codex", &[], &[], &["example@acme"]);
        let claude = versions(base(), base(), head);

        let selection = Selection::of_review(&claude, &codex, None).unwrap();

        assert_eq!(selected(&selection), ["example"]);
        assert_eq!(
            selection
                .others()
                .map(|(identity, _)| identity.to_string())
                .collect::<Vec<_>>(),
            ["alpha@acme"]
        );
    }

    #[test]
    fn a_clones_own_plugins_never_choose_a_reviews_marketplace() {
        let both = [ACME, ("beta", "beta/marketplace")];
        let base = || declaring("claude", &["example@acme", "notes@beta"], &both);
        let claude = versions(base(), base(), declaring("claude", &["notes@beta"], &both));
        let clone = declaring("personal", &["omega@acme"], &[]);

        let selection = Selection::of_review(&claude, &no_codex(), Some(&clone)).unwrap();

        assert_eq!(repository(&selection).as_deref(), Some("beta/marketplace"));
    }

    #[test]
    fn a_review_where_the_base_branch_declares_no_marketplace_pins_nothing() {
        let base = || declaring("claude", &[], &[]);
        let claude = versions(
            base(),
            base(),
            declaring("claude", &["example@acme"], &[ACME]),
        );
        let clone = declaring("personal", &["omega@beta"], &[("beta", "beta/marketplace")]);

        let selection = Selection::of_review(&claude, &no_codex(), Some(&clone)).unwrap();

        assert_eq!(selection.marketplace(), None);
        assert_eq!(selection.others().count(), 1);
        assert_eq!(selection.personal().count(), 1);
    }
}
