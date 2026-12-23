//! The plugins a project selects, and the commit the marketplace pins for each.

/// The ports a session and the runtime reach plugin copies through.
pub mod ports;
/// The copies of pinned revisions on disk, and what each should hold.
pub mod replica;
/// Holding each selected plugin at its pin, and preparing a session's plugins.
pub mod service;

use std::{
    collections::{BTreeMap, BTreeSet, btree_map},
    fmt,
    path::{Component, Path, PathBuf},
};

use petgraph::{graphmap::DiGraphMap, visit::Dfs};
use thiserror::Error;

use super::{
    client::Client,
    forge::{Oid, Repository},
};

/// A plugin's name in the marketplace TJ pins: ASCII letters, digits, `-`, `_` and `.`, starting
/// and ending with a letter or digit, so it names a folder on every system. Both clients load a
/// plugin by any such name, which the native cases check for a name with a `.`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

/// Why text does not name a plugin of the marketplace TJ pins.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum NameError {
    /// No name was given.
    #[error("the plugin name is empty")]
    Empty,
    /// The name holds something else, or starts or ends with a mark.
    #[error(
        "{name:?} is not a plugin name: use letters, digits, `-`, `_` and `.`, starting and ending with a letter or digit"
    )]
    Invalid {
        /// The refused name.
        name: String,
    },
    /// The text says no marketplace.
    #[error("{name:?} names no marketplace: write it as <plugin>@<marketplace>")]
    Unqualified {
        /// The refused text.
        name: String,
    },
    /// The text names another marketplace than the one TJ pins.
    #[error("{name:?} is from the marketplace {marketplace:?}, whose pins TJ doesn't hold")]
    OtherMarketplace {
        /// The refused text, as written.
        name: String,
        /// The marketplace it names.
        marketplace: String,
    },
}

impl Name {
    /// Accept a name as the marketplace lists it, without its marketplace.
    pub fn parse(name: &str) -> Result<Self, NameError> {
        if name.is_empty() {
            return Err(NameError::Empty);
        }
        let ends = [name.as_bytes().first(), name.as_bytes().last()];
        if name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
            && ends.into_iter().flatten().all(u8::is_ascii_alphanumeric)
        {
            Ok(Self(name.to_owned()))
        } else {
            Err(NameError::Invalid {
                name: name.to_owned(),
            })
        }
    }

    /// Accept a name as settings write it, `<plugin>@<pinned>`, where `pinned` is the
    /// marketplace TJ pins.
    pub(crate) fn parse_qualified(text: &str, pinned: &str) -> Result<Self, NameError> {
        let Some((name, marketplace)) = text.split_once('@') else {
            return Err(NameError::Unqualified {
                name: text.to_owned(),
            });
        };
        if marketplace != pinned {
            return Err(NameError::OtherMarketplace {
                name: text.to_owned(),
                marketplace: marketplace.to_owned(),
            });
        }
        Self::parse(name)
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

/// A plugin as a client's settings enable it, `plugin@marketplace`, from a marketplace whose
/// pins TJ doesn't hold, so its name follows that marketplace's rules, not [`Name`]'s.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Identity {
    plugin: String,
    marketplace: String,
}

/// The text is not a plugin's `plugin@marketplace`.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0:?} is not a plugin's plugin@marketplace")]
pub struct IdentityError(String);

impl Identity {
    /// Parse `plugin@marketplace`: one `@`, neither part empty.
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

    /// The plugin's name within its marketplace.
    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    /// Its marketplace's name.
    pub fn marketplace(&self) -> &str {
        &self.marketplace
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
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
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

/// The marketplace TJ pins for a repository, as its Claude settings declare it under
/// `extraKnownMarketplaces`: the name that ends its plugins' identities, and the GitHub
/// repository that holds its manifest.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Origin {
    name: String,
    repository: Repository,
    reference: Option<String>,
}

impl Origin {
    /// The marketplace `name`, published on `repository`'s default branch.
    pub fn new(name: String, repository: Repository) -> Self {
        Self {
            name,
            repository,
            reference: None,
        }
    }

    /// The marketplace as published at `reference`, a branch, tag or commit of its repository.
    #[must_use]
    pub fn at(self, reference: String) -> Self {
        Self {
            reference: Some(reference),
            ..self
        }
    }

    /// Its name, which ends each of its plugins' `plugin@marketplace`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The repository that holds its manifest.
    pub fn repository(&self) -> &Repository {
        &self.repository
    }

    /// The branch, tag or commit it is read at: `HEAD`, the default branch, where the settings
    /// name none.
    pub fn reference(&self) -> &str {
        self.reference.as_deref().unwrap_or("HEAD")
    }
}

/// Where settings say a marketplace is published.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Declaration {
    /// In a repository on GitHub, whose pins TJ reads.
    GitHub {
        repository: Repository,
        /// The branch, tag or commit to read it at, when the settings name one.
        reference: Option<String>,
    },
    /// Somewhere that holds no pins TJ reads, such as a folder.
    Elsewhere,
    /// Nowhere TJ can tell, as the settings write it.
    Unclear(String),
}

impl Declaration {
    /// Whether both name the same repository on GitHub, at whatever `ref`.
    fn is_at(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::GitHub { repository, .. },
                Self::GitHub {
                    repository: theirs, ..
                },
            ) => repository.is(theirs),
            _ => false,
        }
    }

    /// Whether this is where `origin` is read, at the same `ref`.
    fn publishes(&self, origin: &Origin) -> bool {
        match self {
            Self::GitHub {
                repository,
                reference,
            } => repository.is(&origin.repository) && *reference == origin.reference,
            Self::Elsewhere | Self::Unclear(_) => false,
        }
    }
}

/// The marketplaces settings declare, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Declarations(BTreeMap<String, Declaration>);

impl FromIterator<(String, Declaration)> for Declarations {
    fn from_iter<T: IntoIterator<Item = (String, Declaration)>>(declared: T) -> Self {
        Self(declared.into_iter().collect())
    }
}

/// The marketplaces some settings use, each with the first file that enables a plugin of it.
type Used = BTreeMap<String, Location>;

impl Declarations {
    /// Each of these marketplaces that `entries` enable a plugin of, but those published where
    /// TJ reads no pins.
    fn used<'a>(&self, entries: impl Iterator<Item = (&'a String, &'a Location)>) -> Used {
        let mut used = Used::new();
        for (identity, location) in entries {
            let Some((_, name)) = identity.rsplit_once('@') else {
                continue;
            };
            if matches!(
                self.0.get(name),
                Some(Declaration::GitHub { .. } | Declaration::Unclear(_))
            ) {
                used.entry(name.to_owned())
                    .or_insert_with(|| location.clone());
            }
        }
        used
    }

    /// The marketplace `name`, which `location` enables a plugin of, as it is declared.
    fn origin(&self, name: String, location: Location) -> Result<Option<Origin>, SelectError> {
        match self.0.get(&name) {
            Some(Declaration::GitHub {
                repository,
                reference,
            }) => {
                let origin = Origin::new(name, repository.clone());
                Ok(Some(match reference {
                    Some(reference) => origin.at(reference.clone()),
                    None => origin,
                }))
            }
            Some(Declaration::Unclear(declared)) => Err(SelectError::Unclear {
                location,
                marketplace: name,
                declared: declared.clone(),
            }),
            Some(Declaration::Elsewhere) | None => Ok(None),
        }
    }
}

/// Why TJ can't hold a plugin at a commit, so each client loads it as its own settings say.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Error)]
pub enum Unpinned {
    /// Its entry gives no commit.
    #[error("the marketplace names no commit for it")]
    Commit,
    /// It is published in a way TJ doesn't download.
    #[error("TJ doesn't download plugins from the source kind {0:?}")]
    Kind(String),
    /// Its repository isn't on GitHub, where TJ downloads revisions from.
    #[error("it is published at {0:?}, which isn't a GitHub repository")]
    Host(String),
    /// The marketplace's entry, not the plugin's own files, defines part of it.
    #[error("the marketplace's entry defines its {0}, which its own files lack")]
    Inline(String),
    /// It needs a plugin of another marketplace.
    #[error("it needs {0}, from another marketplace")]
    Dependency(String),
    /// It comes from another marketplace, and only the manifest of this plugin, which TJ pins,
    /// needs it.
    #[error("it comes from another marketplace, and {0} needs it")]
    Elsewhere(Name),
    /// Another plugin TJ leaves to the client needs it, from the client too.
    #[error("{0} needs it, which TJ doesn't pin either")]
    NeededBy(Name),
    /// Its own manifest gives it no name or another one, and a client names TJ's copy by that.
    #[error("its own .claude-plugin/plugin.json doesn't name it {0}")]
    Unnamed(Name),
    /// Its own manifest can't be read, so neither its name nor its needs are known.
    #[error("its own .claude-plugin/plugin.json can't be read: {0}")]
    Unread(String),
}

/// What reads TJ's copies of a selection's plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Loader {
    /// Claude, through `--plugin-dir`, which names a copy by its own manifest and turns off one
    /// that needs a plugin of another marketplace.
    Claude,
    /// Codex, which loads a copy by the name TJ enables it under, whatever its manifest says.
    Codex,
    /// A review, for which TJ reads the conventions itself.
    Review,
}

impl From<Client> for Loader {
    fn from(client: Client) -> Self {
        match client {
            Client::Claude => Self::Claude,
            Client::Codex => Self::Codex,
        }
    }
}

/// What a plugin's own manifest says that its marketplace entry may not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Declared {
    /// The name it gives, if any.
    pub name: Option<String>,
    /// What it needs.
    pub dependencies: Vec<Dependency>,
    /// Why the manifest couldn't be read, if so.
    pub fault: Option<String>,
}

/// A plugin another needs, as a manifest writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// The plugin's name.
    pub name: String,
    /// Its marketplace, when that isn't the one of the plugin that needs it.
    pub marketplace: Option<String>,
}

/// A plugin's entry in the marketplace, as far as TJ can use it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Entry {
    /// TJ holds the plugin at its pin.
    Pinned(Plugin),
    /// TJ leaves it to the client, with the plugins it needs.
    Unpinned {
        reason: Unpinned,
        dependencies: BTreeSet<Name>,
    },
    /// The entry is malformed, so only a project that selects the plugin is refused, with this
    /// reason.
    Refused(String),
}

impl Entry {
    /// The plugins of the same marketplace it needs.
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

/// A plugin the selection names or needs that TJ leaves to the client, and why.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Unheld {
    plugin: Identity,
    reason: Unpinned,
    private: bool,
    /// A plugin TJ pins that needs it.
    needed_by: Option<Name>,
}

impl fmt::Display for Unheld {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { plugin, reason, .. } = self;
        write!(
            f,
            "TJ doesn't pin {plugin}, so the client loads it as its own settings say: {reason}"
        )?;
        // Claude finds it among the client's own plugins, which a native case checks.
        match &self.needed_by {
            Some(needing) => write!(
                f,
                ". {needing} needs it, and Claude loads neither unless it is installed and on"
            ),
            None => Ok(()),
        }
    }
}

impl Unheld {
    /// The plugin.
    pub fn plugin(&self) -> &Identity {
        &self.plugin
    }

    /// Whether only the clone's personal layer selects it, so nothing public may name it.
    pub fn is_private(&self) -> bool {
        self.private
    }
}

/// The clients' own copies of plugins that a session turns off: every one of the marketplace TJ
/// pins but those it leaves to the client, and those only an old branch still enables that the
/// default branch no longer does. Plugins of any other marketplace stay as each client's own
/// settings have them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Displaced {
    pinned: Option<String>,
    dropped: BTreeSet<String>,
    left: BTreeSet<String>,
}

impl Displaced {
    /// Those of the marketplace named `pinned`, if TJ pins one, and each of `dropped`, a
    /// `plugin@marketplace` the default branch no longer enables.
    pub fn new(pinned: Option<String>, dropped: BTreeSet<String>) -> Self {
        Self {
            pinned,
            dropped,
            left: BTreeSet::new(),
        }
    }

    /// These, leaving on each of `left`, which TJ leaves to the client.
    #[must_use]
    pub fn leaving(mut self, left: &BTreeSet<Identity>) -> Self {
        self.left.extend(left.iter().map(ToString::to_string));
        self
    }

    /// These, leaving on each dropped plugin in `own`, those the user's own settings enable.
    #[must_use]
    pub fn keeping(mut self, own: &BTreeSet<String>) -> Self {
        self.dropped.retain(|identity| !own.contains(identity));
        self
    }

    /// The marketplace TJ pins, or `None` when it pins none.
    pub fn pinned(&self) -> Option<&str> {
        self.pinned.as_deref()
    }

    /// Whether `identity`, a client's `plugin@marketplace`, is one of them.
    pub fn covers(&self, identity: &str) -> bool {
        let ours = identity
            .rsplit_once('@')
            .is_some_and(|(_, marketplace)| self.pinned.as_deref() == Some(marketplace));
        (ours || self.dropped.contains(identity)) && !self.left.contains(identity)
    }
}

/// The marketplace's plugin list, as one commit of it holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Marketplace {
    entries: BTreeMap<Name, Entry>,
    /// Each plugin it pins whose own manifest needs a plugin of another marketplace, with that
    /// one.
    elsewhere: BTreeSet<(Name, Identity)>,
}

/// What a selection takes from the marketplace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolution<'a> {
    /// Every selected plugin TJ can pin and everything each one needs, once each, in name order.
    pub plugins: Vec<&'a Plugin>,
    /// Those of them here only for the clone's personal layer, so nothing public may name them.
    pub private: BTreeSet<Name>,
    /// Those selected or needed that TJ has no way to pin, in name order, then those of other
    /// marketplaces that only a pinned plugin's own manifest needs.
    pub unheld: Vec<Unheld>,
    /// Every plugin left to the client should its own settings enable it, selected or not: each
    /// the marketplace gives no pin, and each its entry needs that isn't one of `plugins`.
    pub left: BTreeSet<Identity>,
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
    /// The entry of a selected plugin, or of one it needs, is malformed.
    #[error("the marketplace's entry for {plugin} is refused: {reason}")]
    Entry {
        /// The plugin.
        plugin: Name,
        /// Why.
        reason: String,
    },
    /// A listed plugin needs one that is not listed.
    #[error("{plugin} depends on {dependency}, which the marketplace does not list")]
    UnknownDependency {
        /// The listed plugin.
        plugin: Name,
        /// What it needs.
        dependency: Name,
    },
}

impl Marketplace {
    /// The marketplace that lists `entries` by name. A name listed twice is refused where it is
    /// selected, since its pin would be a guess.
    pub(crate) fn new(entries: impl IntoIterator<Item = (Name, Entry)>) -> Self {
        let mut listed = BTreeMap::new();
        for (name, entry) in entries {
            match listed.entry(name) {
                btree_map::Entry::Vacant(place) => {
                    place.insert(entry);
                }
                btree_map::Entry::Occupied(mut place) => {
                    place.insert(Entry::Refused("it is listed twice".to_owned()));
                }
            }
        }
        Self {
            entries: listed,
            elsewhere: BTreeSet::new(),
        }
    }

    /// Take in what `plugin`'s own manifest, in a copy at its pin, says beyond its entry in this
    /// marketplace, which the settings name `marketplace`. For `Loader::Claude`, one that can't be
    /// read, doesn't name itself as its entry does, or needs another marketplace's plugin, is
    /// left to the client. For the others, one that can't be read is refused, since what it needs
    /// would go missing unsaid, and one that needs another marketplace's plugin keeps its pin, and
    /// [`Self::resolve`] names that plugin. Returns whether anything changed.
    pub(crate) fn amend(
        &mut self,
        plugin: &Name,
        declared: &Declared,
        marketplace: &str,
        loader: Loader,
    ) -> bool {
        let Some(entry) = self.entries.get_mut(plugin) else {
            return false;
        };
        let Entry::Pinned(pinned) = entry else {
            return false;
        };
        // Claude takes a `--plugin-dir` copy as the plugin of its name that a manifest needs,
        // whether or not the manifest names a marketplace and though the client's own is off. A
        // native case checks this.
        let mut dependencies = pinned.dependencies.clone();
        let claude = loader == Loader::Claude;
        if let Some(fault) = declared.fault.as_ref().filter(|_| !claude) {
            *entry = Entry::Refused(format!("its own manifest can't be read: {fault}"));
            return true;
        }
        let mut reason = declared.fault.clone().map(Unpinned::Unread).or_else(|| {
            (declared.name.as_deref() != Some(plugin.as_str()))
                .then(|| Unpinned::Unnamed(plugin.clone()))
        });
        let mut named = false;
        for Dependency {
            name,
            marketplace: from,
        } in &declared.dependencies
        {
            if let Some(from) = from.as_deref().filter(|from| *from != marketplace) {
                let needed = Identity {
                    plugin: name.clone(),
                    marketplace: from.to_owned(),
                };
                if claude {
                    reason.get_or_insert_with(|| Unpinned::Dependency(needed.to_string()));
                } else {
                    named |= self.elsewhere.insert((plugin.clone(), needed));
                }
                continue;
            }
            match Name::parse(name) {
                Ok(name) => {
                    dependencies.insert(name);
                }
                Err(error) => {
                    *entry = Entry::Refused(format!("its own manifest needs {name:?}: {error}"));
                    return true;
                }
            }
        }
        if let Some(reason) = reason.filter(|_| claude) {
            *entry = Entry::Unpinned {
                reason,
                dependencies,
            };
            return true;
        }
        let grown = dependencies != pinned.dependencies;
        pinned.dependencies = dependencies;
        grown || named
    }

    /// Each plugin whose entry is `followed`, with each plugin it needs.
    fn needs(&self, followed: impl Fn(&Entry) -> bool) -> impl Iterator<Item = (&Name, &Name)> {
        self.entries
            .iter()
            .filter(move |(_, entry)| followed(entry))
            .flat_map(|(name, entry)| entry.dependencies().map(move |needed| (name, needed)))
    }

    /// Every plugin it pins, in name order.
    pub fn pinned(&self) -> impl Iterator<Item = &Plugin> {
        self.entries.values().filter_map(|entry| match entry {
            Entry::Pinned(plugin) => Some(plugin),
            _ => None,
        })
    }

    /// The plugin it pins by `name`.
    pub fn plugin(&self, name: &Name) -> Option<&Plugin> {
        match self.entries.get(name) {
            Some(Entry::Pinned(plugin)) => Some(plugin),
            _ => None,
        }
    }

    /// Every selected plugin and everything each one needs, pinned or left to the client. What
    /// a plugin left to the client needs is left to it too, unless a pinned plugin needs it or
    /// the selection names it.
    pub fn resolve(&self, selection: &Selection) -> Result<Resolution<'_>, ResolveError> {
        // A plugin left to the client takes nothing it needs along.
        let held: DiGraphMap<&Name, ()> = self
            .needs(|entry| matches!(entry, Entry::Pinned(_)))
            .collect();
        let mut walk = Dfs::empty(&held);
        let mut pinned = BTreeMap::new();
        let mut unpinned = BTreeMap::new();
        // The project's first, so what both select counts as the project's.
        let (private, public): (Vec<_>, Vec<_>) = selection
            .names
            .iter()
            .partition(|(name, _)| selection.private.contains(*name));
        let selected = public
            .into_iter()
            .map(|entry| (entry, false))
            .chain(private.into_iter().map(|entry| (entry, true)));
        let mut left = Vec::new();
        let mut own = BTreeSet::new();
        for ((selected, named_in), private) in selected {
            walk.move_to(selected);
            while let Some(name) = walk.next(&held) {
                // A plugin's dependencies are checked before the walk reaches them, so only the
                // selected name itself can be unlisted here.
                let entry = self
                    .entries
                    .get(name)
                    .ok_or_else(|| ResolveError::Unknown {
                        plugin: selected.clone(),
                        named_in: named_in.clone(),
                    })?;
                match entry {
                    Entry::Pinned(plugin) => {
                        if let Some(dependency) = plugin
                            .dependencies
                            .iter()
                            .find(|dependency| !self.entries.contains_key(*dependency))
                        {
                            return Err(ResolveError::UnknownDependency {
                                plugin: name.clone(),
                                dependency: dependency.clone(),
                            });
                        }
                        pinned.insert(name, plugin);
                        // The project's plugins were walked first, so nothing of its needs this.
                        if private {
                            own.insert(name.clone());
                        }
                    }
                    Entry::Unpinned { reason, .. } => {
                        unpinned.insert(name, (reason.clone(), private));
                        left.push((name, private));
                    }
                    Entry::Refused(reason) => {
                        return Err(ResolveError::Entry {
                            plugin: name.clone(),
                            reason: reason.clone(),
                        });
                    }
                }
            }
        }
        let needed: DiGraphMap<&Name, ()> = self.needs(|_| true).collect();
        let mut walk = Dfs::empty(&needed);
        for (name, private) in left {
            walk.move_to(name);
            while let Some(needed) = walk.next(&needed) {
                if !pinned.contains_key(needed) {
                    unpinned
                        .entry(needed)
                        .or_insert_with(|| (Unpinned::NeededBy(name.clone()), private));
                }
            }
        }
        let marketplace = selection.origin().map_or("", Origin::name);
        let mut left = BTreeSet::new();
        for (name, entry) in &self.entries {
            if matches!(entry, Entry::Unpinned { .. }) {
                left.insert(name);
                let mut walk = Dfs::new(&needed, name);
                while let Some(needed) = walk.next(&needed) {
                    left.insert(needed);
                }
            }
        }
        left.retain(|name| !pinned.contains_key(name));
        let needing = |needed: &Name| {
            pinned
                .iter()
                .find(|(_, plugin)| plugin.dependencies.contains(needed))
                .map(|(name, _)| (*name).clone())
        };
        // One a project's plugin needs may be named in public, though a personal one needs it too.
        let mut elsewhere: BTreeMap<&Identity, (&Name, bool)> = BTreeMap::new();
        for (needing, needed) in &self.elsewhere {
            if pinned.contains_key(needing) {
                let found = (needing, own.contains(needing));
                let kept = elsewhere.entry(needed).or_insert(found);
                if kept.1 && !found.1 {
                    *kept = found;
                }
            }
        }
        let elsewhere = elsewhere
            .into_iter()
            .map(|(needed, (needing, private))| Unheld {
                plugin: needed.clone(),
                reason: Unpinned::Elsewhere(needing.clone()),
                private,
                needed_by: None,
            });
        Ok(Resolution {
            left: left
                .into_iter()
                .map(|name| Identity {
                    plugin: name.to_string(),
                    marketplace: marketplace.to_owned(),
                })
                .collect(),
            unheld: unpinned
                .into_iter()
                .map(|(name, (reason, private))| Unheld {
                    needed_by: needing(name),
                    plugin: Identity {
                        plugin: name.to_string(),
                        marketplace: marketplace.to_owned(),
                    },
                    reason,
                    private,
                })
                .chain(elsewhere)
                .collect(),
            plugins: pinned.into_values().collect(),
            private: own,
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

/// What one settings file enables, as written, before TJ checks any of it, and the
/// marketplaces it declares.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Listing {
    location: Location,
    enabled: BTreeSet<String>,
    /// The plugins it names only to turn them off.
    off: BTreeSet<String>,
    declared: Declarations,
    /// Whether there is no such file, so the client has no list of plugins to compare.
    missing: bool,
}

impl Listing {
    pub(crate) fn new(location: Location, enabled: BTreeSet<String>) -> Self {
        Self {
            location,
            enabled,
            off: BTreeSet::new(),
            declared: Declarations::default(),
            missing: false,
        }
    }

    /// The listing of a file that isn't there.
    pub(crate) fn missing(location: Location) -> Self {
        Self {
            missing: true,
            ..Self::new(location, BTreeSet::new())
        }
    }

    /// The listing, naming each of `off` only to turn it off.
    pub(crate) fn turning_off(mut self, off: BTreeSet<String>) -> Self {
        self.off = off;
        self
    }

    /// The listing, declaring each of `declared`.
    pub(crate) fn declaring(mut self, declared: Declarations) -> Self {
        self.declared = declared;
        self
    }

    fn entries(&self) -> impl Iterator<Item = (&String, &Location)> {
        self.enabled
            .iter()
            .map(|identity| (identity, &self.location))
    }
}

/// What a settings file enabled and declared where a branch left the default branch, at any of
/// the commits where it did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Inherited {
    enabled: BTreeSet<String>,
    off: BTreeSet<String>,
    declared: BTreeSet<(String, Declaration)>,
    /// Whether the file was there at any of them.
    present: bool,
}

impl Inherited {
    /// Add what `listing`, the file at one of those commits, held.
    pub(crate) fn add(&mut self, listing: Listing) {
        self.present |= !listing.missing;
        self.enabled.extend(listing.enabled);
        self.off.extend(listing.off);
        self.declared.extend(listing.declared.0);
    }

    /// Whether it enabled a plugin of `marketplace`.
    fn uses(&self, marketplace: &str) -> bool {
        self.enabled
            .iter()
            .filter_map(|identity| identity.rsplit_once('@'))
            .any(|(_, name)| name == marketplace)
    }
}

/// One client's settings file in the three versions that decide what a branch loads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Versions {
    /// The default branch's. A repository without a default branch has none.
    default: Option<Listing>,
    /// What the file held where this branch left the default branch.
    base: Inherited,
    /// The versions there that could not be read, which count as holding nothing.
    unread: Vec<Location>,
    checkout: Listing,
    /// Whether `default` is only a guess, as in a clone whose remotes don't name their default
    /// branch, so it may be whatever branch is checked out.
    guessed: bool,
}

impl Versions {
    pub(crate) fn new(
        default: Option<Listing>,
        base: Inherited,
        unread: Vec<Location>,
        checkout: Listing,
    ) -> Self {
        Self {
            default,
            base,
            unread,
            checkout,
            guessed: false,
        }
    }

    /// These, whose default branch is only a guess.
    #[must_use]
    pub(crate) fn guessing(mut self) -> Self {
        self.guessed = true;
        self
    }

    /// The versions of this file that could not be read, when `error` is about an entry of
    /// the checkout's file. They may be why TJ counted that entry as the branch's own.
    pub(crate) fn unread_behind(&self, error: &SelectError) -> &[Location] {
        let ours = |location: &Location| *location == self.checkout.location;
        let about = match error {
            SelectError::Name { location, .. }
            | SelectError::Identity { location, .. }
            | SelectError::Unclear { location, .. }
            | SelectError::Differ {
                present_in: location,
                ..
            } => ours(location),
            SelectError::Marketplaces { used } => used.values().any(ours),
            SelectError::Personal { .. } | SelectError::PersonalMarketplace { .. } => false,
        };
        if about { &self.unread } else { &[] }
    }

    /// The file that would have to enable `plugin` for this client to load it: the checkout's,
    /// or the default branch's where the checkout enables it only as the branch inherited it.
    fn file_lacking(&self, plugin: &Name, pinned: &str) -> &Location {
        match &self.default {
            Some(default)
                if self
                    .checkout
                    .enabled
                    .contains(&format!("{plugin}@{pinned}")) =>
            {
                &default.location
            }
            _ => &self.checkout.location,
        }
    }

    /// The default branch's plugins and the ones this branch added itself, so that a branch's
    /// removal takes effect only once merged. Those of `pinned`, the marketplace TJ pins, are
    /// selected, and those of other marketplaces go into `others`. So do those of `pinned` that
    /// come from where it was `moved` to.
    fn selection(
        &self,
        pinned: Option<&str>,
        moved: Moved,
        others: &mut BTreeMap<Identity, Location>,
    ) -> Result<Selection, SelectError> {
        let mut names = Vec::new();
        let accepted = self.default.iter().flat_map(Listing::entries);
        let added = self.added().filter(|(identity, _)| {
            let listed = |default: &Listing| default.enabled.contains(*identity);
            !self.default.as_ref().is_some_and(listed)
        });
        let entries = accepted
            .map(|entry| (entry, pinned.filter(|_| !moved.accepted)))
            .chain(added.map(|entry| (entry, pinned.filter(|_| !moved.change))));
        for ((identity, location), pinned) in entries {
            match pinned.map(|pinned| Name::parse_qualified(identity, pinned)) {
                Some(Ok(name)) => names.push((name, location.clone())),
                None | Some(Err(NameError::OtherMarketplace { .. })) => {
                    let identity =
                        Identity::parse(identity).map_err(|source| SelectError::Identity {
                            location: location.clone(),
                            source,
                        })?;
                    others.entry(identity).or_insert_with(|| location.clone());
                }
                Some(Err(source)) => {
                    return Err(SelectError::Name {
                        location: location.clone(),
                        source,
                    });
                }
            }
        }
        Ok(Selection::new(names))
    }

    /// The default branch's entries, then those this branch added itself.
    fn entries(&self) -> impl Iterator<Item = (&String, &Location)> {
        self.default
            .iter()
            .flat_map(Listing::entries)
            .chain(self.added())
    }

    /// The entries this branch added itself.
    fn added(&self) -> impl Iterator<Item = (&String, &Location)> {
        self.checkout
            .entries()
            .filter(|(identity, _)| !self.base.enabled.contains(*identity))
    }

    /// [`Self::entries`] without those this branch removed: what its merge would leave.
    fn merged(&self) -> impl Iterator<Item = (&String, &Location)> {
        self.entries().filter(|(identity, _)| {
            !self.base.enabled.contains(*identity) || self.checkout.enabled.contains(*identity)
        })
    }

    /// [`Self::merged`] without those of a marketplace this branch left altogether, whose plugins
    /// the default branch may have added to since. They tell the marketplace a branch moved its
    /// plugins to from the one it left.
    fn kept(&self) -> impl Iterator<Item = (&String, &Location)> {
        let names = |enabled: &BTreeSet<String>| -> BTreeSet<String> {
            enabled
                .iter()
                .filter_map(|identity| identity.rsplit_once('@'))
                .map(|(_, marketplace)| marketplace.to_owned())
                .collect()
        };
        let here = names(&self.checkout.enabled);
        let mut left = names(&self.base.enabled);
        left.retain(|marketplace| !here.contains(marketplace));
        self.merged().filter(move |(identity, _)| {
            !identity
                .rsplit_once('@')
                .is_some_and(|(_, marketplace)| left.contains(marketplace))
        })
    }

    /// Whether the file is gone once this branch merges: gone here where the branch added or
    /// deleted it, and otherwise gone from the default branch.
    fn missing(&self) -> bool {
        let gone = self.checkout.missing;
        if gone == self.base.present {
            gone
        } else {
            self.default
                .as_ref()
                .map_or(gone, |default| default.missing)
        }
    }

    /// Whether the file names a plugin of `marketplace`, on or off, once this branch merges: one
    /// the default branch's names and this branch didn't remove, or one this branch added.
    fn names(&self, marketplace: &str) -> bool {
        let (checkout, base) = (&self.checkout, &self.base);
        let left =
            |default: &BTreeSet<String>, base: &BTreeSet<String>, here: &BTreeSet<String>| {
                let removed: BTreeSet<_> = base.difference(here).collect();
                let default = default
                    .iter()
                    .filter(|identity| !removed.contains(identity));
                default
                    .chain(here.difference(base))
                    .cloned()
                    .collect::<Vec<_>>()
            };
        let none = BTreeSet::new();
        let (enabled, off) = self
            .default
            .as_ref()
            .map_or((&none, &none), |default| (&default.enabled, &default.off));
        left(enabled, &base.enabled, &checkout.enabled)
            .iter()
            .chain(&left(off, &base.off, &checkout.off))
            .filter_map(|identity| identity.rsplit_once('@'))
            .any(|(_, name)| name == marketplace)
    }

    /// What the checkout enables only because the branch inherited it, and the default branch
    /// no longer does.
    fn dropped(&self) -> impl Iterator<Item = &String> {
        let default = self.default.as_ref();
        self.checkout.enabled.iter().filter(move |identity| {
            self.base.enabled.contains(*identity)
                && default.is_some_and(|default| !default.enabled.contains(*identity))
        })
    }

    /// Whether this branch deleted the declaration of `marketplace` it inherited, so its merge
    /// leaves the marketplace undeclared.
    fn deletes(&self, marketplace: &str) -> bool {
        self.base
            .declared
            .iter()
            .any(|(name, _)| name == marketplace)
            && !self.checkout.declared.0.contains_key(marketplace)
    }

    /// The default branch's declarations, under those this branch added or changed itself.
    fn declared(&self) -> Declarations {
        let mut declared = self
            .default
            .as_ref()
            .map_or_else(Declarations::default, |default| default.declared.clone());
        let own = self.checkout.declared.clone().0.into_iter();
        declared
            .0
            .extend(own.filter(|declaration| !self.base.declared.contains(declaration)));
        declared
    }
}

/// The plugins a project's sessions load, each with the file that selects it: those the
/// repository and the clone's personal layer select.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Selection {
    origin: Option<Origin>,
    names: BTreeMap<Name, Location>,
    others: BTreeMap<Identity, Location>,
    personal: BTreeMap<Identity, Location>,
    /// The names only the personal layer selects.
    private: BTreeSet<Name>,
    /// What an old branch still enables that nothing else selects.
    dropped: BTreeSet<String>,
    /// Why nothing accepted onto the default branch vouches for the marketplace, if so.
    unvouched: Option<Unvouched>,
    unread: Vec<Location>,
}

/// Why nobody who merges to the default branch is known to have accepted the marketplace TJ pins.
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
    /// A settings file enables something that is not a plugin of the marketplace.
    #[error("invalid plugin in {location}")]
    Name {
        /// The file.
        location: Location,
        /// Why its entry is refused.
        #[source]
        source: NameError,
    },
    /// A settings file enables a plugin of another marketplace by no plugin name.
    #[error("invalid plugin in {location}")]
    Identity {
        /// The file.
        location: Location,
        /// Why its entry is refused.
        #[source]
        source: IdentityError,
    },
    /// The clone's personal layer names something that is not a plugin it can load.
    #[error("invalid plugin in {location}")]
    Personal {
        /// The file.
        location: Location,
        /// Why its entry is refused.
        #[source]
        source: PersonalError,
    },
    /// The two clients would load different plugins.
    #[error(
        "{plugin}@{marketplace} is enabled in {present_in} but not in {missing_from}: enable it for both clients or for neither"
    )]
    Differ {
        /// The plugin one client lacks.
        plugin: Name,
        /// The marketplace TJ pins, which lists it.
        marketplace: String,
        /// The file that enables it.
        present_in: Location,
        /// The other client's file.
        missing_from: Location,
    },
    /// The repository enables plugins of several marketplaces it declares on GitHub, and TJ pins
    /// one.
    #[error(
        "TJ pins one marketplace per repository, and {}: enable plugins of one, or choose one for this clone's sessions by declaring it alone, as <name> = \"<owner>/<repository>\", under [marketplaces] in tjentic/config.toml in the clone's Git folder",
        .used.iter().map(|(name, location)| format!("{location} enables plugins of {name}")).collect::<Vec<_>>().join(" and ")
    )]
    Marketplaces {
        /// Each marketplace, with the first file that enables a plugin of it.
        used: BTreeMap<String, Location>,
    },
    /// The personal layer enables plugins of a declared marketplace beside the one TJ pins.
    #[error(
        "{location} enables plugins of {marketplace}, but TJ pins {pinned}, and pins one marketplace per repository: remove {marketplace} from its [marketplaces], so the client loads those plugins unpinned, or remove them"
    )]
    PersonalMarketplace {
        /// The personal layer's file.
        location: Location,
        /// The other marketplace.
        marketplace: String,
        /// The one TJ pins.
        pinned: String,
    },
    /// A marketplace whose plugins are enabled is declared by something that names no repository.
    #[error(
        "{location} enables plugins of the marketplace {marketplace}, which is declared at {declared:?}, which isn't a GitHub repository: declare it as <owner>/<repository>"
    )]
    Unclear {
        /// The file that enables a plugin of it.
        location: Location,
        /// The marketplace.
        marketplace: String,
        /// Its source, as the settings write it.
        declared: String,
    },
}

/// Why an entry of the clone's personal layer is refused.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PersonalError {
    /// The entry is not one plugin of one marketplace.
    #[error("{entry:?} is not one plugin of one marketplace: write it as <plugin>@<marketplace>")]
    Malformed {
        /// The refused entry.
        entry: String,
    },
}

/// Which settings publish the marketplace a review applies somewhere else, under the same name.
#[derive(Debug, Clone, Copy, Default)]
struct Moved {
    /// The change under review does.
    change: bool,
    /// The default branch's plugins come from there too: on the branch a session runs on, they
    /// come from where the branch moved the marketplace, while a review takes them from where
    /// the default branch declares it.
    accepted: bool,
    /// The clone's personal layer does.
    personal: bool,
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

    /// What a checkout's sessions load, from the marketplace the checkout and the personal layer
    /// choose.
    pub(crate) fn from_settings(
        claude: &Versions,
        codex: &Versions,
        personal: Option<&Listing>,
    ) -> Result<Self, SelectError> {
        let origin = Self::session_origin(claude, codex, personal)?;
        let unvouched = origin.as_ref().and_then(|origin| {
            // Its `ref` counts too: GitHub serves a fork's commits through the repository.
            let declares = |listing: &Listing| {
                let declared = listing.declared.0.get(&origin.name);
                declared.is_some_and(|declared| declared.publishes(origin))
            };
            if personal.is_some_and(declares) {
                None
            } else if claude.guessed {
                Some(Unvouched::NoDefault)
            } else {
                // A repository without a default branch has no other declaration to compare.
                claude
                    .default
                    .as_ref()
                    .filter(|default| !declares(default))
                    .map(|_| Unvouched::Branch)
            }
        });
        // Where only personal plugins choose the marketplace, the branch may declare its name
        // elsewhere, which every plugin of it the branch enables then comes from.
        let change = origin.as_ref().is_some_and(|origin| {
            let personal = personal.and_then(|own| own.declared.0.get(&origin.name));
            let declared = claude.declared();
            let declared = declared.0.get(&origin.name);
            personal.is_none() && declared.is_some_and(|declared| !declared.publishes(origin))
        });
        let moved = Moved {
            change,
            accepted: change,
            personal: false,
        };
        Ok(Self {
            unvouched,
            ..Self::of(origin, moved, claude, codex, personal)?
        })
    }

    /// What a review of the checkout's change applies, from the marketplace the default branch
    /// declares, whatever the change and the personal layer say of it, so neither can choose the
    /// rules the change is held to.
    pub(crate) fn for_review(
        claude: &Versions,
        codex: &Versions,
        personal: Option<&Listing>,
    ) -> Result<Self, SelectError> {
        let origin = Self::review_origin(claude, codex, personal)?;
        let moved = origin.as_ref().map_or_else(Moved::default, |origin| Moved {
            // Unless the base declares the marketplace where the review reads it and the merge
            // leaves it there, the change's plugins of that name come from elsewhere, such as
            // from where only the reviewer's personal layer declares it, which nothing public
            // may name, even where the change declares it there too.
            change: {
                let publishes = |declared: &Declarations| {
                    declared
                        .0
                        .get(&origin.name)
                        .is_some_and(|declared| declared.publishes(origin))
                };
                let base = claude
                    .default
                    .as_ref()
                    .is_some_and(|default| publishes(&default.declared));
                !base || !publishes(&claude.declared())
            },
            // The default branch's plugins are held to where it declares the marketplace.
            accepted: false,
            // The personal layer can't write a `ref`, so only its repository counts.
            personal: personal
                .and_then(|personal| personal.declared.0.get(&origin.name))
                .is_some_and(|declared| match declared {
                    Declaration::GitHub { repository, .. } => !repository.is(&origin.repository),
                    Declaration::Elsewhere | Declaration::Unclear(_) => true,
                }),
        });
        Ok(Self {
            // A review turns nothing off.
            dropped: BTreeSet::new(),
            ..Self::of(origin, moved, claude, codex, personal)?
        })
    }

    /// The marketplace TJ pins for a session: the one declared on GitHub whose plugins the
    /// repository enables, or else the personal layer. For a name declared twice, the personal
    /// layer's declaration wins, then the branch's own, then the default branch's. `None` when
    /// there is none.
    fn session_origin(
        claude: &Versions,
        codex: &Versions,
        personal: Option<&Listing>,
    ) -> Result<Option<Origin>, SelectError> {
        let mut declared = claude.declared();
        for (name, declaration) in personal.into_iter().flat_map(|own| own.declared.clone().0) {
            // The personal layer can't write a `ref`, so naming the same repository keeps the
            // one the project declares.
            if !declared
                .0
                .get(&name)
                .is_some_and(|ours| ours.is_at(&declaration))
            {
                declared.0.insert(name, declaration);
            }
        }
        let mut project = declared.used(claude.kept().chain(codex.kept()));
        let moved = |name: &str| {
            declared.0.contains_key(name) && !claude.base.uses(name) && !codex.base.uses(name)
        };
        if project.is_empty()
            && !claude
                .added()
                .chain(codex.added())
                .filter_map(|(identity, _)| identity.rsplit_once('@'))
                .any(|(_, name)| moved(name))
        {
            // A branch that only removes plugins still loads them until it merges, unlike one
            // that moved to a marketplace it declares off GitHub.
            project = declared.used(claude.entries().chain(codex.entries()));
        }
        if project.len() > 1 {
            // A branch that deletes the declaration of one repairs the repository already, but
            // not of one the personal layer declares, and not of every one.
            let personal = |name: &str| {
                personal.is_some_and(|personal| personal.declared.0.contains_key(name))
            };
            let left: Used = project
                .iter()
                .filter(|(name, _)| !claude.deletes(name) || personal(name))
                .map(|(name, location)| (name.clone(), location.clone()))
                .collect();
            if !left.is_empty() {
                project = left;
            }
        }
        if project.len() > 1 {
            let chosen: Used = project
                .iter()
                .filter(|(name, _)| {
                    personal.is_some_and(|personal| personal.declared.0.contains_key(*name))
                })
                .map(|(name, location)| (name.clone(), location.clone()))
                .collect();
            if chosen.len() != 1 {
                return Err(SelectError::Marketplaces { used: project });
            }
            project = chosen;
        }
        if project.is_empty()
            && let Some(default) = &claude.default
        {
            // Nothing committed chooses, so the personal plugins do, and no branch can redirect
            // them, its `ref` included: only what the default branch or the personal layer
            // declares counts, and a guessed default may be the branch itself.
            declared = if claude.guessed {
                Declarations::default()
            } else {
                default.declared.clone()
            };
            for (name, own) in personal.into_iter().flat_map(|own| &own.declared.0) {
                if !declared.0.get(name).is_some_and(|ours| ours.is_at(own)) {
                    declared.0.insert(name.clone(), own.clone());
                }
            }
        }
        Self::with_personal(project.pop_first(), &declared, personal)
    }

    /// The marketplace `project` names, or, when it names none, the one of `declared` whose
    /// plugins the personal layer enables, its own before the repository's. A second marketplace
    /// the personal layer declares itself is refused; the plugins of one only the repository
    /// declares are left to the client.
    fn with_personal(
        project: Option<(String, Location)>,
        declared: &Declarations,
        personal: Option<&Listing>,
    ) -> Result<Option<Origin>, SelectError> {
        let used = declared.used(personal.into_iter().flat_map(Listing::entries));
        let (mut own, mut repositorys): (Used, Used) = used.into_iter().partition(|(name, _)| {
            personal.is_some_and(|personal| personal.declared.0.contains_key(name))
        });
        let (name, location) = match project.or_else(|| own.pop_first()) {
            Some(chosen) => chosen,
            None if repositorys.len() > 1 => {
                return Err(SelectError::Marketplaces { used: repositorys });
            }
            None => match repositorys.pop_first() {
                Some(chosen) => chosen,
                None => return Ok(None),
            },
        };
        own.remove(&name);
        if let Some((marketplace, location)) = own.pop_first() {
            return Err(SelectError::PersonalMarketplace {
                location,
                marketplace,
                pinned: name,
            });
        }
        declared.origin(name, location)
    }

    /// The marketplace TJ pins for a review: the one the default branch declares on GitHub and
    /// enables plugins of. Where it enables plugins of several, the change must leave at most one
    /// of them, so the change that repairs such a repository can be reviewed, and one that leaves
    /// none pins none. A declaration there that names no repository pins nothing, for the same
    /// reason. Where it enables none, the one whose plugins the personal layer enables, which a
    /// declaration of the default branch decides before the personal layer's own, so a change
    /// can't put another in its place. Failing that, the one the default branch declares whose
    /// first plugins the change enables.
    fn review_origin(
        claude: &Versions,
        codex: &Versions,
        personal: Option<&Listing>,
    ) -> Result<Option<Origin>, SelectError> {
        let base = || {
            [claude, codex]
                .into_iter()
                .filter_map(|versions| versions.default.as_ref())
                .flat_map(Listing::entries)
        };
        let mut declared = claude
            .default
            .as_ref()
            .map_or_else(Declarations::default, |default| default.declared.clone());
        for declaration in declared.0.values_mut() {
            if matches!(declaration, Declaration::Unclear(_)) {
                *declaration = Declaration::Elsewhere;
            }
        }
        let mut project = declared.used(base());
        if project.len() > 1 {
            // As the merge would leave them: a branch older than a plugin didn't remove it.
            let kept = claude
                .declared()
                .used(claude.merged().chain(codex.merged()));
            let settled: Used = project
                .iter()
                .filter(|(name, _)| kept.contains_key(*name) && !claude.deletes(name))
                .map(|(name, location)| (name.clone(), location.clone()))
                .collect();
            if settled.len() > 1 {
                return Err(SelectError::Marketplaces { used: project });
            }
            if settled.is_empty() {
                // The base uses them, so neither the change nor the personal layer chooses.
                return Ok(None);
            }
            project = settled;
        }
        if let Some((name, location)) = project.pop_first() {
            return declared.origin(name, location);
        }
        let mut first = declared.used(claude.added().chain(codex.added()));
        let committed = declared.clone();
        if let Some(personal) = personal {
            let named: BTreeSet<&str> = base()
                .filter_map(|(identity, _)| identity.rsplit_once('@'))
                .map(|(_, name)| name)
                .collect();
            for (name, declaration) in personal.declared.clone().0 {
                if !named.contains(name.as_str()) {
                    declared.0.entry(name).or_insert(declaration);
                }
            }
        }
        if let Some(origin) = Self::with_personal(None, &declared, personal)? {
            return Ok(Some(origin));
        }
        if first.len() > 1 {
            return Err(SelectError::Marketplaces { used: first });
        }
        match first.pop_first() {
            Some((name, location)) => committed.origin(name, location),
            None => Ok(None),
        }
    }

    /// Each client's committed plugins of `origin`, the marketplace TJ pins, which must be the
    /// same for both, and then the personal ones. A personal plugin may come from any
    /// marketplace, and one that comes from where that marketplace was `moved` to isn't
    /// `origin`'s.
    fn of(
        origin: Option<Origin>,
        moved: Moved,
        claude: &Versions,
        codex: &Versions,
        personal: Option<&Listing>,
    ) -> Result<Self, SelectError> {
        let pinned = origin.as_ref().map(Origin::name);
        let mut others = BTreeMap::new();
        let ours = claude.selection(pinned, moved, &mut others)?;
        let theirs = codex.selection(pinned, moved, &mut others)?;
        // A repository whose Codex file is missing or names none of them has one list, which both
        // clients follow.
        if let Some(pinned) = pinned.filter(|pinned| !codex.missing() && codex.names(pinned)) {
            ours.check_within(&theirs, codex, pinned)?;
            theirs.check_within(&ours, claude, pinned)?;
        }
        let mut mine = Vec::new();
        let mut elsewhere = BTreeMap::new();
        let pinned = pinned.filter(|_| !moved.personal);
        for (identity, location) in personal.into_iter().flat_map(Listing::entries) {
            // Its shape first, so a malformed entry gets advice for the personal layer.
            let Ok(parsed) = Identity::parse(identity) else {
                return Err(SelectError::Personal {
                    location: location.clone(),
                    source: PersonalError::Malformed {
                        entry: identity.clone(),
                    },
                });
            };
            match pinned.map(|pinned| Name::parse_qualified(identity, pinned)) {
                Some(Ok(name)) => mine.push((name, location.clone())),
                None | Some(Err(NameError::OtherMarketplace { .. })) => {
                    elsewhere.entry(parsed).or_insert_with(|| location.clone());
                }
                Some(Err(source)) => {
                    return Err(SelectError::Name {
                        location: location.clone(),
                        source,
                    });
                }
            }
        }
        let private = mine
            .iter()
            .map(|(name, _)| name)
            .filter(|name| !ours.names.contains_key(*name))
            .cloned()
            .collect();
        let mut selection = Self::new(ours.names.into_iter().chain(mine));
        selection.private = private;
        selection.origin = origin;
        selection.others = others;
        selection.personal = elsewhere;
        let selected: BTreeSet<&String> = claude
            .entries()
            .chain(codex.entries())
            .chain(personal.into_iter().flat_map(Listing::entries))
            .map(|(identity, _)| identity)
            .collect();
        // A guessed default branch may be any worktree's, so it dropped nothing TJ can tell of.
        selection.dropped = claude
            .dropped()
            .chain(codex.dropped())
            .filter(|identity| !claude.guessed && !selected.contains(identity))
            .cloned()
            .collect();
        selection.unread = [&claude.unread[..], &codex.unread[..]].concat();
        Ok(selection)
    }

    /// Refuse a plugin that `other`, the selection `theirs` gave, lacks.
    fn check_within(
        &self,
        other: &Self,
        theirs: &Versions,
        pinned: &str,
    ) -> Result<(), SelectError> {
        let missing = self
            .names
            .iter()
            .find(|(name, _)| !other.names.contains_key(*name));
        match missing {
            None => Ok(()),
            Some((plugin, present_in)) => Err(SelectError::Differ {
                plugin: plugin.clone(),
                marketplace: pinned.to_owned(),
                present_in: present_in.clone(),
                missing_from: theirs.file_lacking(plugin, pinned).clone(),
            }),
        }
    }

    /// The marketplace TJ pins, which lists the selected plugins; `None` when the repository
    /// enables none from a marketplace it declares on GitHub.
    pub fn origin(&self) -> Option<&Origin> {
        self.origin.as_ref()
    }

    /// The clients' own copies a session of this selection turns off. Those it left out under
    /// the pinned marketplace's name, which come from where the branch moved it, stay on.
    pub fn displaced(&self) -> Displaced {
        let pinned = self.origin.as_ref().map(|origin| origin.name.clone());
        let moved: BTreeSet<Identity> = self
            .others
            .keys()
            .filter(|identity| pinned.as_deref() == Some(identity.marketplace()))
            .cloned()
            .collect();
        Displaced::new(pinned, self.dropped.clone()).leaving(&moved)
    }

    /// Why nobody who merges to the default branch is known to have accepted the marketplace's
    /// publisher, or `None` when they have, or your own personal layer names it.
    pub fn unvouched(&self) -> Option<Unvouched> {
        self.unvouched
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
    /// the checkout enables in them counts as the branch's own.
    pub fn unread(&self) -> &[Location] {
        &self.unread
    }

    /// Each `plugin@marketplace` this branch still enables that the default branch no longer does,
    /// which a session turns off unless the user's own settings enable it.
    pub fn dropped(&self) -> impl Iterator<Item = &str> {
        self.dropped.iter().map(String::as_str)
    }

    /// The personal plugins from another marketplace: each `plugin@marketplace` and the file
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

    fn pinned(plugin: &str, dependencies: &[&str]) -> (Name, Entry) {
        let entry = Plugin::new(
            name(plugin),
            Pin::parse(PIN).unwrap(),
            Source::root(Repository::parse(&format!("acme/{plugin}")).unwrap()),
            dependencies.iter().copied().map(name).collect(),
        );
        (name(plugin), Entry::Pinned(entry))
    }

    fn unpinned(plugin: &str, dependencies: &[&str]) -> (Name, Entry) {
        let entry = Entry::Unpinned {
            reason: Unpinned::Commit,
            dependencies: dependencies.iter().copied().map(name).collect(),
        };
        (name(plugin), entry)
    }

    fn marketplace(plugins: &[(&str, &[&str])]) -> Marketplace {
        Marketplace::new(
            plugins
                .iter()
                .map(|&(plugin, dependencies)| pinned(plugin, dependencies)),
        )
    }

    fn selection(names: &[&str]) -> Selection {
        Selection::new(
            names
                .iter()
                .map(|&plugin| (name(plugin), Location::new("settings".into()))),
        )
    }

    fn names<'a>(resolved: &Resolution<'a>) -> Vec<&'a str> {
        resolved
            .plugins
            .iter()
            .map(|plugin| plugin.name().as_str())
            .collect()
    }

    fn listing(file: &str, enabled: &[&str]) -> Listing {
        let listing = Listing::new(
            Location::new(file.into()),
            enabled
                .iter()
                .map(|&identity| identity.to_owned())
                .collect(),
        );
        // Claude's settings declare the marketplace TJ pins.
        if file == "claude" {
            listing.declaring(declared(&[ACME]))
        } else {
            listing
        }
    }

    const ACME: (&str, &str) = ("acme", "acme/marketplace");

    const JOURNAL: (&str, &str) = ("journal", "acme/journal");

    /// Each of these marketplaces, declared at its repository on GitHub, or elsewhere for "".
    fn declared(marketplaces: &[(&str, &str)]) -> Declarations {
        marketplaces
            .iter()
            .map(|&(name, repository)| {
                let declaration = if repository.is_empty() {
                    Declaration::Elsewhere
                } else {
                    Declaration::GitHub {
                        repository: Repository::parse(repository).unwrap(),
                        reference: None,
                    }
                };
                (name.to_owned(), declaration)
            })
            .collect()
    }

    /// The marketplace `name`, published by `repository`.
    fn origin((name, repository): (&str, &str)) -> Origin {
        Origin::new(name.to_owned(), Repository::parse(repository).unwrap())
    }

    /// What a file that holds `listing` passes on to a branch.
    fn inherited(listing: Listing) -> Inherited {
        let mut inherited = Inherited::default();
        inherited.add(listing);
        inherited
    }

    /// A Claude file on the default branch, at the merge base and in the checkout, each
    /// enabling and declaring what it is given.
    fn moved(
        default: (&[&str], &[(&str, &str)]),
        base: (&[&str], &[(&str, &str)]),
        checkout: (&[&str], &[(&str, &str)]),
    ) -> Versions {
        let file = |(enabled, marketplaces): (&[&str], &[(&str, &str)])| {
            listing("claude", enabled).declaring(declared(marketplaces))
        };
        Versions::new(
            Some(file(default)),
            inherited(file(base)),
            Vec::new(),
            file(checkout),
        )
    }

    /// Codex's file beside [`moved`]'s, which enables the same.
    fn beside(claude: &Versions) -> Versions {
        let file = |listing: &Listing| {
            Listing::new(Location::new("codex".into()), listing.enabled.clone())
        };
        Versions::new(
            claude.default.as_ref().map(file),
            Inherited {
                enabled: claude.base.enabled.clone(),
                off: BTreeSet::new(),
                declared: BTreeSet::new(),
                present: claude.base.present,
            },
            Vec::new(),
            file(&claude.checkout),
        )
    }

    fn session(claude: &Versions, personal: Option<&Listing>) -> Result<Selection, SelectError> {
        Selection::from_settings(claude, &beside(claude), personal)
    }

    fn review(claude: &Versions, personal: Option<&Listing>) -> Result<Selection, SelectError> {
        Selection::for_review(claude, &beside(claude), personal)
    }

    fn acme() -> Origin {
        origin(ACME)
    }

    /// A client's file where the branch changed nothing and there is no default branch.
    fn uncommitted(file: &str, enabled: &[&str]) -> Versions {
        Versions::new(
            None,
            Inherited::default(),
            Vec::new(),
            listing(file, enabled),
        )
    }

    /// A client's file on the default branch, at the merge base and in the checkout.
    fn branched(file: &str, default: &[&str], base: &[&str], checkout: &[&str]) -> Versions {
        let committed = Listing::new(
            Location::committed(file.into(), "origin/main".to_owned()),
            listing(file, default).enabled,
        )
        .declaring(listing(file, &[]).declared);
        Versions::new(
            Some(committed),
            inherited(listing(file, base)),
            Vec::new(),
            listing(file, checkout),
        )
    }

    fn selected(selection: &Selection) -> Vec<&str> {
        selection.names.keys().map(Name::as_str).collect()
    }

    #[test]
    fn a_name_is_letters_digits_and_marks_between_them() {
        for text in ["example", "sample-plugin", "net8", "Rust", "my_tool", "a.b"] {
            assert_eq!(Name::parse(text).unwrap().as_str(), text);
            assert_eq!(
                Name::parse_qualified(&format!("{text}@acme"), "acme"),
                Name::parse(text)
            );
        }
    }

    #[test]
    fn other_text_is_not_a_name() {
        assert_eq!(Name::parse(""), Err(NameError::Empty));
        assert_eq!(
            Name::parse_qualified("@acme", "acme"),
            Err(NameError::Empty)
        );
        for text in [
            "-a",
            "a.",
            "..",
            "a b",
            "a/b",
            "example@acme",
            "é",
            "a\u{1b}",
        ] {
            assert_eq!(
                Name::parse(text),
                Err(NameError::Invalid {
                    name: text.to_owned()
                })
            );
        }
        assert_eq!(
            Name::parse_qualified("example", "acme"),
            Err(NameError::Unqualified {
                name: "example".to_owned()
            })
        );
    }

    #[test]
    fn another_marketplaces_identity_is_refused_by_name_and_never_read_as_the_plugin() {
        let error = Name::parse_qualified("example@acme-rust", "acme").unwrap_err();

        assert_eq!(
            error,
            NameError::OtherMarketplace {
                name: "example@acme-rust".to_owned(),
                marketplace: "acme-rust".to_owned()
            }
        );
        assert!(error.to_string().contains("\"example@acme-rust\""));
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
    fn selecting_a_plugin_brings_what_it_depends_on() {
        let marketplace = marketplace(&[("beta", &["example"]), ("omega", &[]), ("example", &[])]);

        let resolved = marketplace.resolve(&selection(&["beta"])).unwrap();

        assert_eq!(names(&resolved), ["beta", "example"]);
    }

    #[test]
    fn dependencies_are_followed_all_the_way_and_listed_once() {
        let marketplace =
            marketplace(&[("a", &["b"]), ("b", &["c"]), ("c", &["a"]), ("d", &["c"])]);

        let resolved = marketplace.resolve(&selection(&["a", "c", "d"])).unwrap();

        assert_eq!(names(&resolved), ["a", "b", "c", "d"]);
    }

    #[test]
    fn nothing_selected_resolves_to_nothing() {
        let marketplace = marketplace(&[("example", &[])]);

        assert_eq!(
            marketplace.resolve(&selection(&[])),
            Ok(Resolution::default())
        );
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
    fn a_location_says_which_commit_it_was_read_at() {
        let location = Location::committed("settings".into(), "origin/main".to_owned());

        assert_eq!(location.to_string(), "settings at origin/main");
    }

    #[test]
    fn without_a_default_branch_the_checkout_is_the_selection() {
        let selection = Selection::from_settings(
            &uncommitted("claude", &["example@acme"]),
            &uncommitted("codex", &["example@acme"]),
            None,
        )
        .unwrap();

        assert_eq!(selected(&selection), ["example"]);
        assert_eq!(
            selection.location(&name("example")),
            Some(&Location::new("claude".into()))
        );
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
            Selection::from_settings(&versions("claude"), &versions("codex"), None).unwrap();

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
            Selection::from_settings(&versions("claude"), &versions("codex"), None).unwrap();

        assert_eq!(selected(&selection), [""; 0]);
    }

    #[test]
    fn a_version_that_could_not_be_read_is_reported_for_either_client() {
        let unread = |file: &str| Location::committed(file.into(), "base".to_owned());
        let versions = |file: &str| {
            Versions::new(
                None,
                Inherited::default(),
                vec![unread(file)],
                listing(file, &[]),
            )
        };

        let selection =
            Selection::from_settings(&versions("claude"), &versions("codex"), None).unwrap();

        assert_eq!(selection.unread(), [unread("claude"), unread("codex")]);
    }

    #[test]
    fn the_declared_marketplace_whose_plugins_are_enabled_is_pinned() {
        let selection = Selection::from_settings(
            &uncommitted("claude", &["example@acme"]),
            &uncommitted("codex", &["example@acme"]),
            None,
        )
        .unwrap();

        assert_eq!(selection.origin(), Some(&acme()));
    }

    #[test]
    fn without_a_declared_marketplace_every_plugin_is_another_marketplaces() {
        let claude = Versions::new(
            None,
            Inherited::default(),
            Vec::new(),
            Listing::new(
                Location::new("claude".into()),
                ["example@acme".to_owned()].into(),
            ),
        );

        let selection =
            Selection::from_settings(&claude, &uncommitted("codex", &[]), None).unwrap();

        assert_eq!(selection.origin(), None);
        assert!(selection.is_empty());
        assert_eq!(
            selection
                .others()
                .map(|(identity, _)| identity.to_string())
                .collect::<Vec<_>>(),
            ["example@acme"]
        );
    }

    #[test]
    fn a_declared_marketplace_whose_plugins_none_enables_is_not_pinned() {
        let claude = Versions::new(
            None,
            Inherited::default(),
            Vec::new(),
            listing("claude", &["notes@journal"])
                .declaring(declared(&[ACME, ("journal-old", "acme/journal")])),
        );

        let selection =
            Selection::from_settings(&claude, &uncommitted("codex", &[]), None).unwrap();

        assert_eq!(selection.origin(), None);
    }

    #[test]
    fn the_checkouts_declaration_of_a_marketplace_wins_over_the_default_branchs() {
        let enabled = ["example@acme"];
        let mut claude = branched("claude", &enabled, &enabled, &enabled);
        claude.checkout = claude
            .checkout
            .declaring(declared(&[("acme", "acme/moved")]));

        let selection = Selection::from_settings(
            &claude,
            &branched("codex", &enabled, &enabled, &enabled),
            None,
        )
        .unwrap();

        assert_eq!(
            selection.origin(),
            Some(&Origin::new(
                "acme".to_owned(),
                Repository::parse("acme/moved").unwrap()
            ))
        );
    }

    #[test]
    fn plugins_of_two_declared_marketplaces_are_refused_until_the_clone_chooses_one() {
        let enabled: &[&str] = &["example@acme", "notes@journal"];
        let both = (enabled, &[ACME, JOURNAL][..]);
        let claude = moved(both, both, both);

        let error = session(&claude, None).unwrap_err();

        assert!(
            error.to_string().starts_with(
                "TJ pins one marketplace per repository, and claude enables plugins of acme and \
                 claude enables plugins of journal: enable plugins of one"
            ),
            "{error}"
        );
        let personal = listing("personal", &[]).declaring(declared(&[JOURNAL]));
        let chosen = session(&claude, Some(&personal)).unwrap();
        assert_eq!(chosen.origin(), Some(&origin(JOURNAL)));
        assert_eq!(selected(&chosen), ["notes"]);
        // The clone's uncommitted file can't choose the rules a review applies.
        assert!(matches!(
            review(&claude, Some(&personal)),
            Err(SelectError::Marketplaces { .. })
        ));
    }

    #[test]
    fn a_second_marketplace_of_the_personal_layer_is_refused_naming_its_file() {
        let enabled = (&["example@acme"][..], &[ACME][..]);
        let personal = listing("personal", &["notes@journal"]).declaring(declared(&[JOURNAL]));

        let error = session(&moved(enabled, enabled, enabled), Some(&personal)).unwrap_err();

        assert_eq!(
            error,
            SelectError::PersonalMarketplace {
                location: Location::new("personal".into()),
                marketplace: "journal".to_owned(),
                pinned: "acme".to_owned(),
            }
        );
    }

    #[test]
    fn a_branch_that_moves_to_another_marketplace_loads_that_one() {
        let old = (&["example@acme"][..], &[ACME][..]);
        let new = (&["notes@journal"][..], &[JOURNAL][..]);
        let claude = moved(old, old, new);

        let selection = session(&claude, None).unwrap();

        assert_eq!(selection.origin(), Some(&origin(JOURNAL)));
        assert_eq!(selected(&selection), ["notes"]);
        // Its review still applies the base's rules.
        let reviewed = review(&claude, None).unwrap();
        assert_eq!(reviewed.origin(), Some(&acme()));
        assert_eq!(selected(&reviewed), ["example"]);
    }

    #[test]
    fn a_branch_older_than_the_default_branchs_move_follows_it() {
        let old = (&["example@acme"][..], &[ACME][..]);
        for new in [
            (&["notes@journal"][..], JOURNAL),
            (&["example@acme"][..], ("acme", "acme/moved")),
        ] {
            let selection = session(&moved((new.0, &[new.1]), old, old), None).unwrap();

            assert_eq!(selection.origin(), Some(&origin(new.1)));
        }
    }

    #[test]
    fn a_branch_that_removes_every_plugin_keeps_them_until_it_merges() {
        let old = (&["example@acme"][..], &[ACME][..]);

        let selection = session(&moved(old, old, (&[], &[])), None).unwrap();

        assert_eq!(selected(&selection), ["example"]);
    }

    #[test]
    fn a_branch_that_moves_its_plugins_to_a_marketplace_off_github_leaves_the_old_one() {
        let old = (&["example@acme"][..], &[ACME][..]);
        let new = (&["notes@journal"][..], &[("journal", "")][..]);

        let selection = session(&moved(old, old, new), None).unwrap();

        assert_eq!(selection.origin(), None);
        assert_eq!(selected(&selection), [""; 0]);
        // A plugin of a marketplace nobody declares is no move.
        let removed = (&["tool@official"][..], &[ACME][..]);
        let selection = session(&moved(old, old, removed), None).unwrap();
        assert_eq!(selected(&selection), ["example"]);
    }

    #[test]
    fn a_marketplace_a_branch_moves_off_github_is_left_to_the_client() {
        let enabled: &[&str] = &["example@acme"];
        let old = (enabled, &[ACME][..]);
        let claude = moved(old, old, (enabled, &[("acme", "")]));

        let selection = session(&claude, None).unwrap();

        assert_eq!(selection.origin(), None);
        assert!(
            !selection.displaced().covers("example@acme"),
            "the branch's own copy stays on"
        );
        assert_eq!(review(&claude, None).unwrap().origin(), Some(&acme()));
    }

    #[test]
    fn a_marketplace_a_branch_moves_off_github_pins_only_the_personal_plugins_of_it() {
        let enabled: &[&str] = &["example@acme"];
        let old = (enabled, &[ACME][..]);
        let claude = moved(old, old, (enabled, &[("acme", "")]));
        let personal = listing("personal", &["zeta@acme"]);

        let selection = session(&claude, Some(&personal)).unwrap();

        assert_eq!(selection.origin(), Some(&acme()));
        assert_eq!(selected(&selection), ["zeta"]);
        let others: Vec<String> = selection
            .others()
            .map(|(each, _)| each.to_string())
            .collect();
        assert_eq!(others, ["example@acme"]);
        assert!(
            !selection.displaced().covers("example@acme"),
            "the branch's own copy stays on"
        );
        // Its review still applies the base's rules.
        let reviewed = review(&claude, Some(&personal)).unwrap();
        assert_eq!(reviewed.origin(), Some(&acme()));
        assert_eq!(selected(&reviewed), ["example", "zeta"]);
    }

    #[test]
    fn a_plugin_a_branch_adds_from_where_it_moved_the_marketplace_stays_on() {
        let old = (&["example@acme"][..], &[ACME][..]);
        let claude = moved(old, old, (&["example@acme", "x@acme"], &[("acme", "")]));
        let personal = listing("personal", &["zeta@acme"]);

        let selection = session(&claude, Some(&personal)).unwrap();

        assert_eq!(selection.origin(), Some(&acme()));
        let displaced = selection.displaced();
        assert!(!displaced.covers("x@acme"), "TJ holds no copy of it");
        assert!(displaced.covers("zeta@acme"), "TJ's own copy replaces it");
    }

    #[test]
    fn neither_the_change_nor_the_clone_moves_a_reviews_marketplace() {
        let enabled: &[&str] = &["example@acme"];
        let base = (enabled, &[ACME][..]);
        let claude = moved(base, base, (enabled, &[("acme", "mallory/marketplace")]));
        let personal = listing("personal", &["zeta@acme"])
            .declaring(declared(&[("acme", "mallory/marketplace")]));

        let selection = review(&claude, Some(&personal)).unwrap();

        assert_eq!(selection.origin(), Some(&acme()));
        assert_eq!(selected(&selection), ["example"]);
        // What the clone names by a marketplace it moved isn't the base's plugin of that name.
        let elsewhere: Vec<String> = selection
            .personal()
            .map(|(each, _)| each.to_string())
            .collect();
        assert_eq!(elsewhere, ["zeta@acme"]);
    }

    #[test]
    fn what_a_change_adds_from_where_it_moves_a_marketplace_is_not_looked_up_at_the_bases() {
        let base = (&["example@acme"][..], &[ACME][..]);
        let moves = moved(
            base,
            base,
            (
                &["example@acme", "zeta@acme"],
                &[("acme", "other/marketplace")],
            ),
        );

        let selection = review(&moves, None).unwrap();

        assert_eq!(selection.origin(), Some(&acme()));
        assert_eq!(selected(&selection), ["example"]);
        let others: Vec<String> = selection
            .others()
            .map(|(each, _)| each.to_string())
            .collect();
        assert_eq!(others, ["zeta@acme"]);
    }

    #[test]
    fn a_base_branch_whose_declaration_is_unclear_can_have_its_repair_reviewed() {
        let unclear: Declarations = [(
            "acme".to_owned(),
            Declaration::Unclear("\"acme\"".to_owned()),
        )]
        .into_iter()
        .collect();
        let broken = || listing("claude", &["example@acme"]).declaring(unclear.clone());
        let repair = Versions::new(
            Some(broken()),
            inherited(broken()),
            Vec::new(),
            listing("claude", &["example@acme"]),
        );

        let selection = review(&repair, None).unwrap();

        assert_eq!(selection.origin(), None);
        assert_eq!(selection.others().count(), 1);
    }

    #[test]
    fn a_marketplace_a_branch_left_stays_left_when_the_default_branch_adds_to_it() {
        let claude = moved(
            (&["example@acme", "later@acme"], &[ACME]),
            (&["example@acme"], &[ACME]),
            (&["notes@journal"], &[JOURNAL]),
        );

        let selection = session(&claude, None).unwrap();

        assert_eq!(selection.origin(), Some(&origin(JOURNAL)));
        assert_eq!(selected(&selection), ["notes"]);
    }

    #[test]
    fn a_clones_declaration_in_another_case_keeps_the_projects_ref() {
        let pinned = Declaration::GitHub {
            repository: Repository::parse("acme/marketplace").unwrap(),
            reference: Some("stable".to_owned()),
        };
        let claude = Versions::new(
            None,
            Inherited::default(),
            Vec::new(),
            listing("claude", &["example@acme"])
                .declaring([("acme".to_owned(), pinned)].into_iter().collect()),
        );
        let personal =
            listing("personal", &[]).declaring(declared(&[("acme", "Acme/Marketplace")]));

        let selection = session(&claude, Some(&personal)).unwrap();

        assert_eq!(selection.origin().unwrap().reference(), "stable");
    }

    #[test]
    fn a_review_takes_the_clones_marketplace_only_where_the_base_names_none() {
        let personal = listing("personal", &["zeta@acme"]).declaring(declared(&[ACME]));
        let none = (&[][..], &[][..]);
        let added = (&["example@journal"][..], &[JOURNAL][..]);

        let selection = review(&moved(none, none, added), Some(&personal)).unwrap();

        assert_eq!(selection.origin(), Some(&acme()));
        assert_eq!(selected(&selection), ["zeta"]);
        // A marketplace the base uses without declaring it stays unpinned.
        let used = (&["example@acme"][..], &[][..]);
        let selection = review(&moved(used, used, used), Some(&personal)).unwrap();
        assert_eq!(selection.origin(), None);
    }

    #[test]
    fn what_a_change_adds_under_the_name_of_the_clones_marketplace_is_never_looked_up_in_it() {
        let private = [("acme", "private-org/marketplace")];
        let personal = listing("personal", &["mine@acme"]).declaring(declared(&private));
        let none = (&[][..], &[][..]);
        let guesses = moved(none, none, (&["mine@acme", "guess@acme"], &[]));
        let listed = Marketplace::new([pinned("mine", &[])]);

        let selection = review(&guesses, Some(&personal)).unwrap();

        assert_eq!(selection.origin(), Some(&origin(private[0])));
        let others: Vec<String> = selection
            .others()
            .map(|(each, _)| each.to_string())
            .collect();
        assert_eq!(others, ["guess@acme", "mine@acme"]);
        let resolved = listed.resolve(&selection).unwrap();
        assert_eq!(names(&resolved), ["mine"]);
        assert_eq!(
            resolved.private,
            BTreeSet::from([name("mine")]),
            "the comment only counts it"
        );
        // Nor does a change that declares it at the same place, which the base doesn't.
        let declares = moved(none, none, (&["mine@acme"], &private));
        let selection = review(&declares, Some(&personal)).unwrap();
        let others: Vec<String> = selection
            .others()
            .map(|(each, _)| each.to_string())
            .collect();
        assert_eq!(others, ["mine@acme"]);
        let resolved = listed.resolve(&selection).unwrap();
        assert_eq!(resolved.private, BTreeSet::from([name("mine")]));
    }

    #[test]
    fn a_branchs_deleted_declarations_settle_marketplaces_only_where_one_is_left() {
        // The base's declarations, each with a plugin of it, those the branch keeps, the
        // personal layer's declarations and plugins, then what a session and a review pin.
        type Case<'a> = (
            &'a [(&'a str, &'a str)],
            &'a [(&'a str, &'a str)],
            (&'a [(&'a str, &'a str)], &'a [&'a str]),
            (&'a str, &'a str),
        );
        let private = ("acme", "private-org/marketplace");
        let plugin = |(marketplace, _): &(&str, &str)| match *marketplace {
            "acme" => "example@acme",
            _ => "notes@journal",
        };
        let outcome = |result: Result<Selection, SelectError>| match result {
            Ok(selection) => selection.origin().map_or("none", Origin::name).to_owned(),
            Err(SelectError::Marketplaces { .. }) => "refused".to_owned(),
            Err(error) => format!("{error:?}"),
        };
        let both = &[ACME, JOURNAL][..];
        let cases: &[Case] = &[
            (&[], &[], (&[], &[]), ("none", "none")),
            (&[], &[], (&[private], &["mine@acme"]), ("acme", "acme")),
            (&[ACME], &[ACME], (&[], &[]), ("acme", "acme")),
            (&[ACME], &[], (&[], &[]), ("acme", "acme")),
            (&[ACME], &[ACME], (&[ACME], &[]), ("acme", "acme")),
            (&[ACME], &[], (&[ACME], &[]), ("acme", "acme")),
            (both, both, (&[], &[]), ("refused", "refused")),
            (both, both, (&[JOURNAL], &[]), ("journal", "refused")),
            (both, &[ACME], (&[], &[]), ("acme", "acme")),
            (both, &[ACME], (&[ACME], &[]), ("acme", "acme")),
            (both, &[ACME], (&[JOURNAL], &[]), ("journal", "acme")),
            (
                both,
                &[ACME],
                (&[JOURNAL], &["extra@journal"]),
                ("journal", "acme"),
            ),
            (both, &[JOURNAL], (&[JOURNAL], &[]), ("journal", "journal")),
            (both, &[], (&[], &[]), ("refused", "none")),
            (both, &[], (&[JOURNAL], &[]), ("journal", "none")),
            (
                both,
                &[],
                (&[JOURNAL], &["extra@journal"]),
                ("journal", "none"),
            ),
        ];
        let mut wrong = Vec::new();
        for &(base, kept, (declares, enables), expected) in cases {
            let enabled: Vec<&str> = base.iter().map(plugin).collect();
            let claude = moved((&enabled, base), (&enabled, base), (&enabled, kept));
            let personal = listing("personal", enables).declaring(declared(declares));
            let personal = (!declares.is_empty()).then_some(&personal);

            let found = (
                outcome(session(&claude, personal)),
                outcome(review(&claude, personal)),
            );

            if (found.0.as_str(), found.1.as_str()) != expected {
                wrong.push(format!(
                    "base {base:?}, kept {kept:?}, personal {declares:?} {enables:?}: \
                     {found:?}, not {expected:?}"
                ));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn an_unclear_declaration_stops_only_a_project_that_uses_it() {
        let file = |enabled: &[&str]| {
            let unclear = (
                "journal".to_owned(),
                Declaration::Unclear("acme".to_owned()),
            );
            let mut marketplaces = declared(&[ACME]);
            marketplaces.0.extend([unclear]);
            Versions::new(
                None,
                Inherited::default(),
                Vec::new(),
                listing("claude", enabled).declaring(marketplaces),
            )
        };

        assert_eq!(
            session(&file(&["example@acme"]), None).unwrap().origin(),
            Some(&acme())
        );
        assert_eq!(
            session(&file(&["notes@journal"]), None)
                .unwrap_err()
                .to_string(),
            "claude enables plugins of the marketplace journal, which is declared at \"acme\", \
             which isn't a GitHub repository: declare it as <owner>/<repository>"
        );
    }

    #[test]
    fn a_plugin_whose_own_manifest_cant_be_read_is_refused_where_what_it_needs_would_go_missing() {
        let broken = Declared {
            fault: Some("expected a value".to_owned()),
            ..Declared::default()
        };
        let selection = session(&uncommitted("claude", &["example@acme"]), None).unwrap();
        for loader in [Loader::Codex, Loader::Review] {
            let mut marketplace = Marketplace::new([pinned("example", &[])]);

            assert!(marketplace.amend(&name("example"), &broken, "acme", loader));

            let refused = marketplace.resolve(&selection).unwrap_err().to_string();
            assert!(
                refused.contains("expected a value"),
                "{loader:?}: {refused}"
            );
        }
        let mut marketplace = Marketplace::new([pinned("example", &[])]);
        assert!(marketplace.amend(&name("example"), &broken, "acme", Loader::Claude));
        assert_eq!(marketplace.resolve(&selection).unwrap().unheld.len(), 1);
    }

    #[test]
    fn a_plugin_without_a_pin_is_left_to_the_client_with_what_needs_it_kept() {
        let marketplace = Marketplace::new([pinned("example", &["local"]), unpinned("local", &[])]);
        let claude = uncommitted("claude", &["example@acme"]);
        let selection = session(&claude, None).unwrap();

        let resolved = marketplace.resolve(&selection).unwrap();

        assert_eq!(names(&resolved), ["example"]);
        assert_eq!(
            resolved.unheld[0].to_string(),
            "TJ doesn't pin local@acme, so the client loads it as its own settings say: the \
             marketplace names no commit for it. example needs it, and Claude loads neither unless \
             it is installed and on"
        );
        let displaced = selection.displaced().leaving(&resolved.left);
        assert!(!displaced.covers("local@acme"));
        assert!(displaced.covers("example@acme"));
        // Even where only an old branch still enables it.
        let displaced = Displaced::new(Some("acme".to_owned()), ["local@acme".to_owned()].into());
        assert!(displaced.covers("local@acme"));
        assert!(!displaced.leaving(&resolved.left).covers("local@acme"));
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

        let error = Selection::from_settings(&both, &one, None).unwrap_err();

        assert_eq!(error, missing);
        assert_eq!(
            error.to_string(),
            "example@acme is enabled in claude but not in codex: \
             enable it for both clients or for neither"
        );

        let error = Selection::from_settings(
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

        let error = Selection::from_settings(&claude, &codex, None).unwrap_err();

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
        let personal = listing("personal", &["zeta@acme"]);

        let selection =
            Selection::from_settings(&empty("claude"), &empty("codex"), Some(&personal)).unwrap();

        assert_eq!(
            selection.location(&name("zeta")),
            Some(&Location::new("personal".into()))
        );
    }

    #[test]
    fn a_personal_plugin_does_not_settle_a_difference_between_the_clients() {
        let personal = listing("personal", &["example@acme"]);

        let error = Selection::from_settings(
            &uncommitted("claude", &["alpha@acme", "example@acme"]),
            &uncommitted("codex", &["alpha@acme"]),
            Some(&personal),
        )
        .unwrap_err();

        assert!(matches!(error, SelectError::Differ { .. }), "{error:?}");
    }

    #[test]
    fn another_marketplaces_plugin_is_left_out_and_named_with_its_file() {
        let foreign = ["acme@claude-plugins-official", "example@acme"];
        let claude = uncommitted("claude", &foreign);
        let codex = uncommitted("codex", &["example@acme"]);

        let selection = Selection::from_settings(&claude, &codex, None).unwrap();

        assert_eq!(
            selection.names().map(Name::as_str).collect::<Vec<_>>(),
            ["example"]
        );
        assert_eq!(
            selection.others().collect::<Vec<_>>(),
            [(
                &Identity::parse("acme@claude-plugins-official").unwrap(),
                &Location::new("claude".into())
            )]
        );
    }

    #[test]
    fn a_session_turns_off_the_pinned_marketplaces_copies_and_no_other_marketplaces() {
        let displaced = session(&uncommitted("claude", &["example@acme"]), None)
            .unwrap()
            .displaced();

        assert!(displaced.covers("example@acme"));
        assert!(displaced.covers("unselected@acme"));
        for identity in [
            "example@elsewhere",
            "example",
            "acme@other",
            "example@acme-other",
        ] {
            assert!(!displaced.covers(identity), "{identity}");
        }
    }

    #[test]
    fn what_an_old_branch_still_enables_after_the_default_branch_moved_on_is_turned_off() {
        let old = (
            &["example@old", "kept@other"][..],
            &[("old", "acme/old")][..],
        );
        let claude = moved((&["example@acme", "kept@other"], &[ACME]), old, old);

        let displaced = session(&claude, None).unwrap().displaced();

        assert!(displaced.covers("example@old"));
        assert!(!displaced.covers("kept@other"));
        // One the personal layer selects is the user's own choice.
        let personal = listing("personal", &["example@old"]).declaring(Declarations::default());
        let displaced = session(&claude, Some(&personal)).unwrap().displaced();
        assert!(!displaced.covers("example@old"));
    }

    #[test]
    fn what_a_plugin_left_to_the_client_needs_is_left_to_it_unless_a_pinned_one_needs_it() {
        let marketplace = Marketplace::new([
            unpinned("loose", &["deep", "shared"]),
            pinned("deep", &["deeper"]),
            pinned("deeper", &[]),
            pinned("shared", &[]),
            pinned("example", &["shared"]),
        ]);
        let claude = uncommitted("claude", &["loose@acme", "example@acme"]);

        let selection = session(&claude, None).unwrap();
        let resolved = marketplace.resolve(&selection).unwrap();

        assert_eq!(names(&resolved), ["example", "shared"]);
        let displaced = selection.displaced().leaving(&resolved.left);
        for left in ["loose@acme", "deep@acme", "deeper@acme"] {
            assert!(!displaced.covers(left), "{left}");
        }
        assert!(displaced.covers("shared@acme"));
    }

    #[test]
    fn an_unpinned_plugin_only_the_personal_layer_selects_is_private_with_what_it_needs() {
        let marketplace = Marketplace::new([
            unpinned("mine", &["needed"]),
            pinned("needed", &[]),
            unpinned("shared", &[]),
        ]);
        let claude = uncommitted("claude", &["shared@acme"]);
        let personal = listing("personal", &["mine@acme", "shared@acme"]);
        let selection = session(&claude, Some(&personal)).unwrap();

        let resolved = marketplace.resolve(&selection).unwrap();

        assert_eq!(
            resolved
                .unheld
                .iter()
                .map(|each| (each.plugin().plugin(), each.is_private()))
                .collect::<Vec<_>>(),
            [("mine", true), ("needed", true), ("shared", false)]
        );
    }

    #[test]
    fn a_malformed_entry_refuses_only_a_project_that_selects_it() {
        let marketplace = Marketplace::new([
            pinned("example", &[]),
            (name("broken"), Entry::Refused("no commit".to_owned())),
            pinned("twice", &[]),
            pinned("twice", &[]),
        ]);
        let resolve = |plugin: &str| marketplace.resolve(&selection(&[plugin])).map(|_| ());

        assert_eq!(resolve("example"), Ok(()));
        assert_eq!(
            resolve("broken").unwrap_err().to_string(),
            "the marketplace's entry for broken is refused: no commit"
        );
        assert_eq!(
            resolve("twice").unwrap_err().to_string(),
            "the marketplace's entry for twice is refused: it is listed twice"
        );
    }

    #[test]
    fn a_repository_without_codexs_file_has_one_list() {
        let missing = Versions::new(
            None,
            Inherited::default(),
            Vec::new(),
            Listing::missing(Location::new("codex".into())),
        );

        let selection =
            Selection::from_settings(&uncommitted("claude", &["example@acme"]), &missing, None)
                .unwrap();

        assert_eq!(selected(&selection), ["example"]);
    }

    #[test]
    fn a_personal_plugin_of_a_marketplace_only_the_repository_declares_is_left_to_the_client() {
        let claude = Versions::new(
            None,
            Inherited::default(),
            Vec::new(),
            listing("claude", &["example@acme"])
                .declaring(declared(&[ACME, ("journal", "acme/journal")])),
        );
        let personal = listing("personal", &["notes@journal"]).declaring(Declarations::default());

        let selection = session(&claude, Some(&personal)).unwrap();

        assert_eq!(selection.origin(), Some(&acme()));
        assert_eq!(selection.personal().count(), 1);
    }

    #[test]
    fn no_branch_declares_the_marketplace_only_a_personal_plugin_uses() {
        let none = (&[][..], &[][..]);
        let personal = listing("personal", &["notes@journal"]).declaring(Declarations::default());
        let branch = moved(none, none, (&[], &[JOURNAL]));
        assert_eq!(session(&branch, Some(&personal)).unwrap().origin(), None);

        let accepted = (&[][..], &[JOURNAL][..]);
        let same = moved(accepted, accepted, accepted);
        assert_eq!(
            session(&same, Some(&personal)).unwrap().origin(),
            Some(&origin(JOURNAL))
        );
        // A branch that declares it elsewhere leaves the default branch's in place.
        let elsewhere = [("journal", "mallory/journal")];
        let redirected = moved(accepted, accepted, (&[], &elsewhere));
        assert_eq!(
            session(&redirected, Some(&personal)).unwrap().origin(),
            Some(&origin(JOURNAL))
        );
        // A guessed default branch may be the branch itself.
        let guessed = same.guessing();
        assert_eq!(session(&guessed, Some(&personal)).unwrap().origin(), None);
    }

    #[test]
    fn no_branch_names_the_ref_a_personal_plugin_is_read_at() {
        let at = |reference: Option<&str>| {
            let mut declared = declared(&[JOURNAL]);
            for declaration in declared.0.values_mut() {
                if let Declaration::GitHub { reference: at, .. } = declaration {
                    *at = reference.map(str::to_owned);
                }
            }
            declared
        };
        let none = (&[][..], &[][..]);
        let mut claude = moved(none, none, none);
        claude.checkout = claude.checkout.declaring(at(Some("mallory")));
        let personal = listing("personal", &["notes@journal"]).declaring(at(None));
        assert_eq!(
            session(&claude, Some(&personal)).unwrap().origin(),
            Some(&origin(JOURNAL))
        );

        // The default branch's `ref` counts, though the personal layer can't write one.
        claude.default = claude
            .default
            .map(|default| default.declaring(at(Some("release"))));
        assert_eq!(
            session(&claude, Some(&personal)).unwrap().origin(),
            Some(&origin(JOURNAL).at("release".to_owned()))
        );
    }

    #[test]
    fn claudes_list_serves_both_clients_where_codexs_file_names_no_plugin() {
        let claude = uncommitted("claude", &["example@acme"]);
        let mut codex = uncommitted("codex", &["tool@other"]);

        let selection = Selection::from_settings(&claude, &codex, None).unwrap();
        assert_eq!(selected(&selection), ["example"]);

        // One it names only to turn off is a difference like any other.
        codex.checkout = codex
            .checkout
            .turning_off(["example@acme".to_owned()].into());
        let error = Selection::from_settings(&claude, &codex, None).unwrap_err();
        assert!(matches!(error, SelectError::Differ { .. }), "{error:?}");
    }

    #[test]
    fn a_change_cant_put_the_base_branchs_unused_marketplace_before_the_reviewers() {
        let unused = (&[][..], &[ACME][..]);
        let claude = moved(unused, unused, (&["example@acme"], &[ACME]));
        let personal = listing("personal", &["notes@journal"]).declaring(declared(&[JOURNAL]));

        let selection = review(&claude, Some(&personal)).unwrap();
        assert_eq!(selection.origin(), Some(&origin(JOURNAL)));
        assert_eq!(selected(&selection), ["notes"]);

        // With none of the reviewer's, the change's first plugins are reviewed against.
        assert_eq!(review(&claude, None).unwrap().origin(), Some(&acme()));
    }

    #[test]
    fn a_change_that_settles_on_one_of_the_base_branchs_marketplaces_can_be_reviewed() {
        let both = (
            &["example@acme", "notes@journal"][..],
            &[ACME, ("journal", "acme/journal")][..],
        );

        let repaired = moved(both, both, (&["example@acme"], &[ACME]));
        assert_eq!(review(&repaired, None).unwrap().origin(), Some(&acme()));

        // Moving one off GitHub settles it too, and so does deleting its declaration, for a
        // session on that branch as well.
        let folder = moved(both, both, (both.0, &[ACME, ("journal", "")]));
        assert_eq!(review(&folder, None).unwrap().origin(), Some(&acme()));
        let undeclared = moved(both, both, (both.0, &[ACME]));
        assert_eq!(review(&undeclared, None).unwrap().origin(), Some(&acme()));
        let on_branch = session(&undeclared, None).unwrap();
        assert_eq!(on_branch.origin(), Some(&acme()));
        assert_eq!(selected(&on_branch), ["example"]);
        // A branch older than one of them didn't remove it, so it settles nothing.
        let older = moved(
            both,
            (&["example@acme"], &[ACME]),
            (&["example@acme"], &[ACME]),
        );
        assert!(matches!(
            review(&older, None),
            Err(SelectError::Marketplaces { .. })
        ));
        // One that removed the only plugin of a marketplace it knew leaves those added since.
        let grown: &[&str] = &["example@acme", "added@acme", "notes@journal"];
        let part = moved(
            (grown, &[ACME, JOURNAL]),
            both,
            (&["notes@journal"], &[ACME, JOURNAL]),
        );
        assert!(matches!(
            review(&part, None),
            Err(SelectError::Marketplaces { .. })
        ));
        // One that leaves both pins neither, and names each plugin as not applied.
        let elsewhere = moved(both, both, (&["x@mallory"], &[("mallory", "mallory/m")]));
        let selection = review(&elsewhere, None).unwrap();
        assert_eq!(selection.origin(), None);
        assert_eq!(selection.others().count(), 3);

        let kept = moved(both, both, both);
        assert!(matches!(
            review(&kept, None),
            Err(SelectError::Marketplaces { .. })
        ));
    }

    #[test]
    fn a_change_that_enables_the_first_plugin_of_the_base_branchs_marketplace_is_held_to_it() {
        let none: (&[&str], &[(&str, &str)]) = (&[], &[ACME]);
        let adopts = moved(none, none, (&["example@acme"], &[ACME]));

        let selection = review(&adopts, None).unwrap();

        assert_eq!(selection.origin(), Some(&acme()));
        assert_eq!(selected(&selection), ["example"]);
        // One the change declares too is the change's own, which no review takes rules from.
        let declares = moved((&[], &[]), (&[], &[]), (&["example@acme"], &[ACME]));
        assert_eq!(review(&declares, None).unwrap().origin(), None);
    }

    #[test]
    fn a_guessed_default_branch_vouches_for_no_marketplace() {
        let enabled: &[&str] = &["example@acme"];
        let base = (enabled, &[ACME][..]);
        let guessed = moved(base, base, base).guessing();

        assert_eq!(
            session(&guessed, None).unwrap().unvouched(),
            Some(Unvouched::NoDefault)
        );
        let personal = listing("personal", &[]).declaring(declared(&[ACME]));
        let named = session(&guessed, Some(&personal)).unwrap();
        assert_eq!(named.unvouched(), None);
    }

    /// `acme`, as settings that read it at `reference` declare it.
    fn acme_at(reference: &str) -> Declarations {
        let (name, repository) = ACME;
        [(
            name.to_owned(),
            Declaration::GitHub {
                repository: Repository::parse(repository).unwrap(),
                reference: Some(reference.to_owned()),
            },
        )]
        .into_iter()
        .collect()
    }

    /// A Claude file enabling `example@acme`, which the default branch reads at `default` and
    /// the checkout at `checkout`.
    fn read_at(default: &str, checkout: &str) -> Versions {
        let file = |reference| listing("claude", &["example@acme"]).declaring(acme_at(reference));
        Versions::new(
            Some(file(default)),
            inherited(file(default)),
            Vec::new(),
            file(checkout),
        )
    }

    #[test]
    fn the_personal_layers_choice_of_the_projects_repository_keeps_its_ref() {
        let personal = listing("personal", &[]).declaring(declared(&[ACME]));

        let selection = session(&read_at("v1", "v1"), Some(&personal)).unwrap();

        assert_eq!(selection.origin(), Some(&acme().at("v1".to_owned())));
        assert_eq!(selection.unvouched(), None);
    }

    #[test]
    fn a_ref_only_the_branch_names_is_vouched_for_by_nobody() {
        let personal = listing("personal", &[]).declaring(declared(&[ACME]));

        for personal in [None, Some(&personal)] {
            let selection = session(&read_at("v1", "a-forks-commit"), personal).unwrap();

            assert_eq!(selection.unvouched(), Some(Unvouched::Branch));
        }
    }

    #[test]
    fn a_codex_file_the_default_branch_deleted_or_emptied_leaves_old_branches_one_list() {
        let here = |file: &str| listing(file, &["example@acme"]);
        let gone = || Listing::missing(Location::new("codex".into()));
        let claude = moved(
            (&["example@acme", "other@acme"], &[ACME]),
            (&["example@acme"], &[ACME]),
            (&["example@acme"], &[ACME]),
        );
        let versions = |default: Listing, base: Listing, checkout: Listing| {
            Versions::new(Some(default), inherited(base), Vec::new(), checkout)
        };
        let off = || listing("codex", &[]).turning_off(["example@acme".to_owned()].into());

        for one in [
            versions(gone(), here("codex"), here("codex")),
            versions(listing("codex", &[]), here("codex"), here("codex")),
            versions(listing("codex", &["tool@other"]), off(), off()),
            // The branch empties it itself, which its merge would do.
            versions(here("codex"), here("codex"), listing("codex", &[])),
            versions(off(), off(), listing("codex", &["tool@other"])),
        ] {
            let selection = Selection::from_settings(&claude, &one, None).unwrap();
            assert_eq!(selected(&selection), ["example", "other"]);
        }
        // A branch that adds the file, or keeps it, still has two lists to agree.
        for two in [
            versions(gone(), gone(), here("codex")),
            versions(listing("codex", &[]), listing("codex", &[]), off()),
            versions(listing("codex", &[]), here("codex"), off()),
            versions(here("codex"), here("codex"), here("codex")),
        ] {
            assert!(matches!(
                Selection::from_settings(&claude, &two, None),
                Err(SelectError::Differ { .. })
            ));
        }
    }

    #[test]
    fn a_guessed_default_branch_drops_no_plugin() {
        let inherited: &[&str] = &["example@acme", "tool@other"];
        let claude = branched("claude", &["example@acme"], inherited, inherited);
        let dropped = |claude: &Versions| -> Vec<String> {
            let selection = session(claude, None).unwrap();
            selection.dropped().map(str::to_owned).collect()
        };

        assert_eq!(dropped(&claude), ["tool@other"]);
        assert_eq!(dropped(&claude.guessing()), [""; 0]);
    }

    #[test]
    fn a_dropped_plugin_your_own_settings_enable_stays_on() {
        let dropped = ["tool@other".to_owned()];
        let displaced = Displaced::new(Some("acme".to_owned()), dropped.clone().into());

        assert!(displaced.covers("tool@other"));
        let kept = displaced.keeping(
            &dropped
                .into_iter()
                .chain(["example@acme".to_owned()])
                .collect(),
        );
        assert!(!kept.covers("tool@other"));
        assert!(
            kept.covers("example@acme"),
            "the pinned marketplace's go whoever enables them"
        );
    }

    #[test]
    fn a_marketplace_only_the_branch_declares_is_told_apart() {
        let enabled: &[&str] = &["example@acme"];
        let base = (enabled, &[ACME][..]);
        let moves = moved(base, base, (enabled, &[("acme", "mallory/marketplace")]));

        assert_eq!(
            session(&moves, None).unwrap().unvouched(),
            Some(Unvouched::Branch)
        );
        let same = moved(base, base, base);
        assert_eq!(session(&same, None).unwrap().unvouched(), None);
        let personal =
            listing("personal", &[]).declaring(declared(&[("acme", "mallory/marketplace")]));
        assert!(
            session(&moves, Some(&personal))
                .unwrap()
                .unvouched()
                .is_none()
        );
        assert!(
            session(&uncommitted("claude", enabled), None)
                .unwrap()
                .unvouched()
                .is_none()
        );
    }

    #[test]
    fn a_personal_plugin_from_another_marketplace_is_kept_apart_from_tjs() {
        let empty = |file| uncommitted(file, &[]);
        let personal = listing("personal", &["notes@journal", "zeta@acme"]);

        let selection =
            Selection::from_settings(&empty("claude"), &empty("codex"), Some(&personal)).unwrap();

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
        for entry in [
            "@journal",
            "@acme",
            "@acme-rust",
            "notes@",
            "a@b@c",
            "notes",
        ] {
            let personal = listing("personal", &[entry]);

            let error =
                Selection::from_settings(&empty("claude"), &empty("codex"), Some(&personal))
                    .unwrap_err();

            assert!(
                matches!(
                    error,
                    SelectError::Personal {
                        source: PersonalError::Malformed { .. },
                        ..
                    }
                ),
                "{entry}: {error:?}"
            );
        }
    }
}
