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

/// A plugin's name in the `tjentic` marketplace: lowercase letters, digits and `-`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

/// Why text does not name a plugin of the `tjentic` marketplace.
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
    /// The text says no marketplace.
    #[error("{name:?} names no marketplace: write it as <plugin>@tjentic")]
    Unqualified {
        /// The refused text.
        name: String,
    },
    /// The text names another marketplace.
    #[error("{name:?} is from the marketplace {marketplace:?}: TJ loads only <plugin>@tjentic")]
    OtherMarketplace {
        /// The refused text, as written.
        name: String,
        /// The marketplace it names.
        marketplace: String,
    },
}

impl Name {
    /// Accept a name as the marketplace lists it, such as `rust`.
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

    /// Accept a name as settings write it, such as `rust@tjentic`.
    pub(crate) fn parse_qualified(text: &str) -> Result<Self, NameError> {
        let Some((name, marketplace)) = text.split_once('@') else {
            return Err(NameError::Unqualified {
                name: text.to_owned(),
            });
        };
        if marketplace != Marketplace::NAME {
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
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Source {
    repository: Repository,
    folder: Option<String>,
}

/// The folder is not one inside the repository.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "{folder:?} is not a folder inside the repository: use a relative path such as plugins/rust"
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
    /// names, such as `plugins/rust`.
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

/// The marketplace's plugin list, as one commit of it holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Marketplace {
    plugins: BTreeMap<Name, Plugin>,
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
        /// What selects it.
        named_in: Origin,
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
    /// Its name in both clients' manifests, which ends every plugin's identity.
    pub(crate) const NAME: &str = "tjentic";

    /// The marketplaces it replaced. Branches cut before then still select their plugins.
    const REPLACED: [&str; 4] = [
        "tjentic-project",
        "tjentic-rust",
        "tjentic-python",
        "tjentic-learning",
    ];

    /// Whether `identity`, a client's `plugin@marketplace`, is a plugin of this marketplace or of
    /// one it replaced: one whose own copy a TJ session turns off.
    pub(crate) fn covers(identity: &str) -> bool {
        identity.rsplit_once('@').is_some_and(|(_, marketplace)| {
            marketplace == Self::NAME || Self::REPLACED.contains(&marketplace)
        })
    }

    pub(crate) fn new(plugins: impl IntoIterator<Item = Plugin>) -> Result<Self, DuplicateError> {
        let mut listed = BTreeMap::new();
        for plugin in plugins {
            if let Some(plugin) = listed.insert(plugin.name.clone(), plugin) {
                return Err(DuplicateError { name: plugin.name });
            }
        }
        Ok(Self { plugins: listed })
    }

    /// The plugin it lists by `name`.
    pub fn plugin(&self, name: &Name) -> Option<&Plugin> {
        self.plugins.get(name)
    }

    /// Every selected plugin and everything each one needs, once each, in name order.
    pub fn resolve(&self, selection: &Selection) -> Result<Vec<&Plugin>, ResolveError> {
        let needs: DiGraphMap<&Name, ()> =
            DiGraphMap::from_edges(self.plugins.values().flat_map(|plugin| {
                plugin
                    .dependencies
                    .iter()
                    .map(|dependency| (&plugin.name, dependency))
            }));
        let mut walk = Dfs::empty(&needs);
        let mut resolved = BTreeMap::new();
        for (selected, named_in) in &selection.names {
            walk.move_to(selected);
            while let Some(name) = walk.next(&needs) {
                // A plugin's dependencies are checked before the walk reaches them, so only the
                // selected name itself can be unlisted here.
                let plugin = self
                    .plugins
                    .get(name)
                    .ok_or_else(|| ResolveError::Unknown {
                        plugin: selected.clone(),
                        named_in: named_in.clone(),
                    })?;
                if let Some(dependency) = plugin
                    .dependencies
                    .iter()
                    .find(|dependency| !self.plugins.contains_key(*dependency))
                {
                    return Err(ResolveError::UnknownDependency {
                        plugin: plugin.name.clone(),
                        dependency: dependency.clone(),
                    });
                }
                resolved.insert(name, plugin);
            }
        }
        Ok(resolved.into_values().collect())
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

/// What one settings file enables, as written, before TJ checks any of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Listing {
    location: Location,
    enabled: BTreeSet<String>,
}

impl Listing {
    pub(crate) fn new(location: Location, enabled: BTreeSet<String>) -> Self {
        Self { location, enabled }
    }

    pub(crate) fn into_enabled(self) -> BTreeSet<String> {
        self.enabled
    }

    fn entries(&self) -> impl Iterator<Item = (&String, &Location)> {
        self.enabled
            .iter()
            .map(|identity| (identity, &self.location))
    }
}

/// One client's settings file in the three versions that decide what a branch loads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Versions {
    /// The default branch's. A repository without a default branch has none.
    default: Option<Listing>,
    /// What the file enabled where this branch left the default branch.
    base: BTreeSet<String>,
    /// The versions there that could not be read, which count as enabling nothing.
    unread: Vec<Location>,
    checkout: Listing,
}

impl Versions {
    pub(crate) fn new(
        default: Option<Listing>,
        base: BTreeSet<String>,
        unread: Vec<Location>,
        checkout: Listing,
    ) -> Self {
        Self {
            default,
            base,
            unread,
            checkout,
        }
    }

    /// The versions of this file that could not be read, when `error` is about an entry of
    /// the checkout's file. They may be why TJ counted that entry as the branch's own.
    pub(crate) fn unread_behind(&self, error: &SelectError) -> &[Location] {
        let location = match error {
            SelectError::Name { location, .. }
            | SelectError::Identity { location, .. }
            | SelectError::Differ {
                present_in: location,
                ..
            } => location,
            SelectError::Personal { .. } => return &[],
        };
        if *location == self.checkout.location {
            &self.unread
        } else {
            &[]
        }
    }

    /// The file that would have to enable `plugin` for this client to load it: the checkout's,
    /// or the default branch's where the checkout enables it only as the branch inherited it.
    fn file_lacking(&self, plugin: &Name) -> &Location {
        match &self.default {
            Some(default)
                if self
                    .checkout
                    .enabled
                    .contains(&format!("{plugin}@{}", Marketplace::NAME)) =>
            {
                &default.location
            }
            _ => &self.checkout.location,
        }
    }

    /// The default branch's plugins and the ones this branch added itself, so that a branch's
    /// removal takes effect only once merged. The plugins of replaced marketplaces go into
    /// `replaced`, and those of other marketplaces into `others`.
    fn selection(
        &self,
        replaced: &mut BTreeMap<String, Location>,
        others: &mut BTreeMap<Identity, Location>,
    ) -> Result<Selection, SelectError> {
        let added = self
            .checkout
            .entries()
            .filter(|(identity, _)| !self.base.contains(*identity));
        let mut names = Vec::new();
        for (identity, location) in self.default.iter().flat_map(Listing::entries).chain(added) {
            match Name::parse_qualified(identity) {
                Ok(name) => names.push((name, location.clone())),
                Err(NameError::OtherMarketplace { marketplace, .. })
                    if Marketplace::REPLACED.contains(&marketplace.as_str()) =>
                {
                    replaced
                        .entry(identity.clone())
                        .or_insert_with(|| location.clone());
                }
                Err(NameError::OtherMarketplace { .. }) => {
                    let identity =
                        Identity::parse(identity).map_err(|source| SelectError::Identity {
                            location: location.clone(),
                            source,
                        })?;
                    others.entry(identity).or_insert_with(|| location.clone());
                }
                Err(source) => {
                    return Err(SelectError::Name {
                        location: location.clone(),
                        source,
                    });
                }
            }
        }
        Ok(Selection::new(names))
    }
}

/// What selects a plugin.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Origin {
    /// A settings file names it.
    File(Location),
    /// TJ loads it in every session, whatever the project selects.
    Required,
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(location) => location.fmt(f),
            Self::Required => f.write_str("TJ"),
        }
    }
}

/// The plugins a project's sessions load, each with what selected it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Selection {
    names: BTreeMap<Name, Origin>,
    replaced: BTreeMap<String, Location>,
    others: BTreeMap<Identity, Location>,
    personal: BTreeMap<Identity, Location>,
    unread: Vec<Location>,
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
        "{plugin}@tjentic is enabled in {present_in} but not in {missing_from}: enable it for both clients or for neither"
    )]
    Differ {
        /// The plugin one client lacks.
        plugin: Name,
        /// The file that enables it.
        present_in: Location,
        /// The other client's file.
        missing_from: Location,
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
    /// The entry names a replaced marketplace.
    #[error(
        "{entry:?} is from the replaced marketplace {marketplace:?}: name the plugin from the tjentic marketplace instead"
    )]
    Replaced {
        /// The refused entry.
        entry: String,
        /// The marketplace it names.
        marketplace: String,
    },
}

impl Selection {
    /// The plugins TJ loads in every session, whatever the project selects: `design`, whose
    /// rules for requirements and design hold wherever TJ runs, and `personal`, the user's own
    /// rules (Tommy, 2 and 4 Dec 2026).
    pub const REQUIRED: [&str; 2] = ["design", "personal"];

    /// Keeps the first file that names each plugin.
    fn new(entries: impl IntoIterator<Item = (Name, Location)>) -> Self {
        let mut names = BTreeMap::new();
        for (name, location) in entries {
            names.entry(name).or_insert(Origin::File(location));
        }
        Self {
            names,
            replaced: BTreeMap::new(),
            others: BTreeMap::new(),
            personal: BTreeMap::new(),
            unread: Vec::new(),
        }
    }

    /// What a checkout's sessions load: each client's committed plugins, which must be the same
    /// for both, and then the personal ones. A personal plugin may come from any marketplace
    /// but a replaced one.
    pub(crate) fn from_settings(
        claude: &Versions,
        codex: &Versions,
        personal: Option<&Listing>,
    ) -> Result<Self, SelectError> {
        let mut replaced = BTreeMap::new();
        let mut others = BTreeMap::new();
        let ours = claude.selection(&mut replaced, &mut others)?;
        let theirs = codex.selection(&mut replaced, &mut others)?;
        ours.check_within(&theirs, codex)?;
        theirs.check_within(&ours, claude)?;
        let mut mine = Vec::new();
        let mut elsewhere = BTreeMap::new();
        for (identity, location) in personal.into_iter().flat_map(Listing::entries) {
            let refuse = |source| SelectError::Personal {
                location: location.clone(),
                source,
            };
            // Its shape first, so a malformed entry gets advice for the personal layer.
            let Ok(parsed) = Identity::parse(identity) else {
                return Err(refuse(PersonalError::Malformed {
                    entry: identity.clone(),
                }));
            };
            match Name::parse_qualified(identity) {
                Ok(name) => mine.push((name, location.clone())),
                Err(NameError::OtherMarketplace { marketplace, .. })
                    if Marketplace::REPLACED.contains(&marketplace.as_str()) =>
                {
                    return Err(refuse(PersonalError::Replaced {
                        entry: identity.clone(),
                        marketplace,
                    }));
                }
                Err(NameError::OtherMarketplace { .. }) => {
                    elsewhere.entry(parsed).or_insert_with(|| location.clone());
                }
                Err(source) => {
                    return Err(SelectError::Name {
                        location: location.clone(),
                        source,
                    });
                }
            }
        }
        let mut selection = Self::new(ours.into_files().chain(mine));
        selection.replaced = replaced;
        selection.others = others;
        selection.personal = elsewhere;
        selection.unread = [&claude.unread[..], &codex.unread[..]].concat();
        Ok(selection)
    }

    /// The plugins and the files that select them, before TJ adds the ones it requires.
    fn into_files(self) -> impl Iterator<Item = (Name, Location)> {
        self.names
            .into_iter()
            .filter_map(|(name, origin)| match origin {
                Origin::File(location) => Some((name, location)),
                Origin::Required => None,
            })
    }

    /// Refuse a plugin that `other`, the selection `theirs` gave, lacks.
    fn check_within(&self, other: &Self, theirs: &Versions) -> Result<(), SelectError> {
        // Neither client's files select what TJ requires, so only a file's plugin can differ.
        let missing = self.names.iter().find_map(|(name, origin)| match origin {
            Origin::File(present_in) if !other.names.contains_key(name) => Some((name, present_in)),
            _ => None,
        });
        match missing {
            None => Ok(()),
            Some((plugin, present_in)) => Err(SelectError::Differ {
                plugin: plugin.clone(),
                present_in: present_in.clone(),
                missing_from: theirs.file_lacking(plugin).clone(),
            }),
        }
    }

    /// What a session outside any project loads: only the plugins TJ requires.
    pub fn required() -> Self {
        Self::new([]).with_required()
    }

    /// This selection with the plugins TJ requires in every session, each kept as the file
    /// that selects it names it, if one does.
    #[must_use]
    pub fn with_required(mut self) -> Self {
        for required in Self::REQUIRED {
            let name = Name(required.to_owned());
            self.names.entry(name).or_insert(Origin::Required);
        }
        self
    }

    /// The selected plugins, by name.
    pub fn names(&self) -> impl Iterator<Item = &Name> {
        self.names.keys()
    }

    /// What selects the plugin, or `None` for a plugin that is not selected itself.
    pub fn origin(&self, name: &Name) -> Option<&Origin> {
        self.names.get(name)
    }

    /// The file that selects the plugin, or `None` for one TJ requires or that is not selected
    /// itself.
    pub fn location(&self, name: &Name) -> Option<&Location> {
        match self.names.get(name)? {
            Origin::File(location) => Some(location),
            Origin::Required => None,
        }
    }

    /// The files that could not be read where the branch left the default branch, so that what
    /// the checkout enables in them counts as the branch's own.
    pub fn unread(&self) -> &[Location] {
        &self.unread
    }

    /// The personal plugins from another marketplace: each `plugin@marketplace` and the file
    /// that names it. The client loads them; TJ neither pins nor reviews against them.
    pub fn personal(&self) -> impl Iterator<Item = (&Identity, &Location)> {
        self.personal.iter()
    }

    /// What was left out because the marketplace replaced its own: each `plugin@marketplace`
    /// and the file that still enables it.
    pub fn replaced(&self) -> impl Iterator<Item = (&str, &Location)> {
        self.replaced
            .iter()
            .map(|(identity, location)| (identity.as_str(), location))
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
            Plugin::new(
                name(plugin),
                Pin::parse(PIN).unwrap(),
                Source::root(Repository::parse(&format!("tjentic/{plugin}")).unwrap()),
                dependencies.iter().copied().map(name).collect(),
            )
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

    fn listing(file: &str, enabled: &[&str]) -> Listing {
        Listing::new(
            Location::new(file.into()),
            enabled
                .iter()
                .map(|&identity| identity.to_owned())
                .collect(),
        )
    }

    /// A client's file where the branch changed nothing and there is no default branch.
    fn uncommitted(file: &str, enabled: &[&str]) -> Versions {
        Versions::new(None, BTreeSet::new(), Vec::new(), listing(file, enabled))
    }

    /// A client's file on the default branch, at the merge base and in the checkout.
    fn branched(file: &str, default: &[&str], base: &[&str], checkout: &[&str]) -> Versions {
        let committed = Listing::new(
            Location::committed(file.into(), "origin/main".to_owned()),
            listing(file, default).into_enabled(),
        );
        Versions::new(
            Some(committed),
            listing(file, base).into_enabled(),
            Vec::new(),
            listing(file, checkout),
        )
    }

    fn selected(selection: &Selection) -> Vec<&str> {
        selection.names.keys().map(Name::as_str).collect()
    }

    #[test]
    fn tj_requires_design_and_personal_beside_what_files_select() {
        let selection = selection(&["rust", "personal"]).with_required();

        assert_eq!(selected(&selection), ["design", "personal", "rust"]);
        assert_eq!(selection.origin(&name("design")), Some(&Origin::Required));
        assert_eq!(
            selection.location(&name("personal")),
            Some(&Location::new("settings".into())),
            "a file that selects a required plugin is still named"
        );
        assert_eq!(selected(&Selection::required()), ["design", "personal"]);
    }

    #[test]
    fn a_name_is_lowercase_letters_digits_and_hyphens() {
        for text in ["rust", "github-actions", "net8"] {
            assert_eq!(Name::parse(text).unwrap().as_str(), text);
            assert_eq!(
                Name::parse_qualified(&format!("{text}@tjentic")),
                Name::parse(text)
            );
        }
    }

    #[test]
    fn other_text_is_not_a_name() {
        assert_eq!(Name::parse(""), Err(NameError::Empty));
        assert_eq!(Name::parse_qualified("@tjentic"), Err(NameError::Empty));
        for text in ["Rust", "a_b", "a b", "rust@tjentic", "é", "a\u{1b}"] {
            assert_eq!(
                Name::parse(text),
                Err(NameError::Invalid {
                    name: text.to_owned()
                })
            );
        }
        assert_eq!(
            Name::parse_qualified("rust"),
            Err(NameError::Unqualified {
                name: "rust".to_owned()
            })
        );
    }

    #[test]
    fn an_old_identity_is_refused_by_name_and_never_read_as_the_plugin() {
        let error = Name::parse_qualified("rust@tjentic-rust").unwrap_err();

        assert_eq!(
            error,
            NameError::OtherMarketplace {
                name: "rust@tjentic-rust".to_owned(),
                marketplace: "tjentic-rust".to_owned()
            }
        );
        assert!(error.to_string().contains("\"rust@tjentic-rust\""));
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
        let revision = Revision::new(name("rust"), Pin::parse(&"A".repeat(40)).unwrap());

        assert_eq!(revision.to_string(), format!("rust at {PIN}"));
    }

    #[test]
    fn selecting_a_plugin_brings_what_it_depends_on() {
        let marketplace = marketplace(&[("diesel", &["rust"]), ("python", &[]), ("rust", &[])]);

        let resolved = marketplace.resolve(&selection(&["diesel"])).unwrap();

        assert_eq!(names(&resolved), ["diesel", "rust"]);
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
        let marketplace = marketplace(&[("rust", &[])]);

        assert_eq!(marketplace.resolve(&selection(&[])), Ok(Vec::new()));
    }

    #[test]
    fn an_unlisted_selection_is_refused_with_its_name_and_file() {
        let marketplace = marketplace(&[("rust", &[])]);

        let error = marketplace
            .resolve(&selection(&["rust", "rsut"]))
            .unwrap_err();

        assert_eq!(
            error,
            ResolveError::Unknown {
                plugin: name("rsut"),
                named_in: Origin::File(Location::new("settings".into()))
            }
        );
        assert_eq!(
            error.to_string(),
            "the marketplace lists no plugin rsut, which settings selects"
        );
    }

    #[test]
    fn an_unlisted_dependency_is_refused_with_the_plugin_that_needs_it() {
        let marketplace = marketplace(&[("diesel", &["sql"]), ("sql", &["gone"])]);

        let error = marketplace.resolve(&selection(&["diesel"])).unwrap_err();

        assert_eq!(
            error,
            ResolveError::UnknownDependency {
                plugin: name("sql"),
                dependency: name("gone")
            }
        );
    }

    #[test]
    fn a_marketplace_listing_a_name_twice_is_refused() {
        let plugin = Plugin::new(
            name("rust"),
            Pin::parse(PIN).unwrap(),
            Source::root(Repository::parse("tjentic/rust").unwrap()),
            BTreeSet::new(),
        );

        let error = Marketplace::new([plugin.clone(), plugin]).unwrap_err();

        assert_eq!(error, DuplicateError { name: name("rust") });
    }

    #[test]
    fn a_selection_keeps_the_first_file_that_names_a_plugin() {
        let first = Location::new("first".into());

        let selection = Selection::new([
            (name("rust"), first.clone()),
            (name("rust"), Location::new("second".into())),
        ]);

        assert_eq!(selection.location(&name("rust")), Some(&first));
        assert_eq!(selection.location(&name("dev")), None);
    }

    #[test]
    fn a_location_says_which_commit_it_was_read_at() {
        let location = Location::committed("settings".into(), "origin/main".to_owned());

        assert_eq!(location.to_string(), "settings at origin/main");
    }

    #[test]
    fn without_a_default_branch_the_checkout_is_the_selection() {
        let selection = Selection::from_settings(
            &uncommitted("claude", &["rust@tjentic"]),
            &uncommitted("codex", &["rust@tjentic"]),
            None,
        )
        .unwrap();

        assert_eq!(selected(&selection), ["rust"]);
        assert_eq!(
            selection.location(&name("rust")),
            Some(&Location::new("claude".into()))
        );
    }

    #[test]
    fn a_branch_keeps_the_default_selection_and_its_own_additions() {
        // The default branch added `dev` after this branch left it, and this branch added
        // `python` and removed `github`.
        let versions = |file| {
            branched(
                file,
                &["rust@tjentic", "github@tjentic", "dev@tjentic"],
                &["rust@tjentic", "github@tjentic"],
                &["rust@tjentic", "python@tjentic"],
            )
        };

        let selection =
            Selection::from_settings(&versions("claude"), &versions("codex"), None).unwrap();

        assert_eq!(selected(&selection), ["dev", "github", "python", "rust"]);
        assert_eq!(
            selection.location(&name("python")),
            Some(&Location::new("claude".into()))
        );
        assert_eq!(
            selection.location(&name("rust")),
            Some(&Location::committed(
                "claude".into(),
                "origin/main".to_owned()
            ))
        );
    }

    #[test]
    fn a_plugin_the_default_branch_removed_is_not_the_branchs_addition() {
        let versions = |file| branched(file, &[], &["rust@tjentic"], &["rust@tjentic"]);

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
                BTreeSet::new(),
                vec![unread(file)],
                listing(file, &[]),
            )
        };

        let selection =
            Selection::from_settings(&versions("claude"), &versions("codex"), None).unwrap();

        assert_eq!(selection.unread(), [unread("claude"), unread("codex")]);
    }

    #[test]
    fn replaced_marketplaces_are_left_out_and_reported_once() {
        let old = [
            "agent@tjentic-project",
            "rust@tjentic-rust",
            "python@tjentic-python",
            "learning@tjentic-learning",
        ];
        let versions = |file| branched(file, &old, &[], &["dev@tjentic", "rust@tjentic-rust"]);

        let selection =
            Selection::from_settings(&versions("claude"), &versions("codex"), None).unwrap();

        assert_eq!(selected(&selection), ["dev"]);
        let replaced: Vec<_> = selection.replaced().map(|(identity, _)| identity).collect();
        assert_eq!(
            replaced,
            [
                "agent@tjentic-project",
                "learning@tjentic-learning",
                "python@tjentic-python",
                "rust@tjentic-rust"
            ]
        );
    }

    #[test]
    fn clients_that_differ_are_refused_naming_the_plugin_and_both_files() {
        let both = uncommitted("claude", &["dev@tjentic", "rust@tjentic"]);
        let one = uncommitted("codex", &["dev@tjentic"]);
        let missing = SelectError::Differ {
            plugin: name("rust"),
            present_in: Location::new("claude".into()),
            missing_from: Location::new("codex".into()),
        };

        let error = Selection::from_settings(&both, &one, None).unwrap_err();

        assert_eq!(error, missing);
        assert_eq!(
            error.to_string(),
            "rust@tjentic is enabled in claude but not in codex: \
             enable it for both clients or for neither"
        );

        let error = Selection::from_settings(
            &uncommitted("claude", &[]),
            &uncommitted("codex", &["rust@tjentic"]),
            None,
        )
        .unwrap_err();

        assert_eq!(
            error,
            SelectError::Differ {
                plugin: name("rust"),
                present_in: Location::new("codex".into()),
                missing_from: Location::new("claude".into()),
            }
        );
    }

    #[test]
    fn a_difference_on_the_default_branch_is_reported_there() {
        // The default branch lacks `rust` for Codex, and this branch inherited it for both.
        let inherited = ["rust@tjentic"];
        let claude = branched("claude", &inherited, &inherited, &inherited);
        let codex = branched("codex", &[], &inherited, &inherited);

        let error = Selection::from_settings(&claude, &codex, None).unwrap_err();

        assert_eq!(
            error,
            SelectError::Differ {
                plugin: name("rust"),
                present_in: Location::committed("claude".into(), "origin/main".to_owned()),
                missing_from: Location::committed("codex".into(), "origin/main".to_owned()),
            }
        );
    }

    #[test]
    fn a_personal_plugin_is_added_without_a_place_in_the_client_files() {
        let empty = |file| uncommitted(file, &[]);
        let personal = listing("personal", &["work@tjentic"]);

        let selection =
            Selection::from_settings(&empty("claude"), &empty("codex"), Some(&personal)).unwrap();

        assert_eq!(
            selection.location(&name("work")),
            Some(&Location::new("personal".into()))
        );
    }

    #[test]
    fn a_personal_plugin_does_not_settle_a_difference_between_the_clients() {
        let personal = listing("personal", &["rust@tjentic"]);

        let error = Selection::from_settings(
            &uncommitted("claude", &["rust@tjentic"]),
            &uncommitted("codex", &[]),
            Some(&personal),
        )
        .unwrap_err();

        assert!(matches!(error, SelectError::Differ { .. }), "{error:?}");
    }

    #[test]
    fn another_marketplaces_plugin_is_left_out_and_named_with_its_file() {
        let foreign = ["design@claude-plugins-official", "rust@tjentic"];
        let claude = uncommitted("claude", &foreign);
        let codex = uncommitted("codex", &["rust@tjentic"]);

        let selection = Selection::from_settings(&claude, &codex, None).unwrap();

        assert_eq!(
            selection.names().map(Name::as_str).collect::<Vec<_>>(),
            ["rust"]
        );
        assert_eq!(
            selection.others().collect::<Vec<_>>(),
            [(
                &Identity::parse("design@claude-plugins-official").unwrap(),
                &Location::new("claude".into())
            )]
        );
    }

    #[test]
    fn the_marketplace_covers_its_plugins_and_those_of_the_marketplaces_it_replaced() {
        for identity in [
            "rust@tjentic",
            "rust@tjentic-rust",
            "learning@tjentic-learning",
        ] {
            assert!(Marketplace::covers(identity), "{identity}");
        }
        for identity in [
            "rust@elsewhere",
            "rust",
            "tjentic@other",
            "rust@tjentic-other",
        ] {
            assert!(!Marketplace::covers(identity), "{identity}");
        }
    }

    #[test]
    fn a_personal_plugin_from_another_marketplace_is_kept_apart_from_tjs() {
        let empty = |file| uncommitted(file, &[]);
        let personal = listing("personal", &["notes@journal", "work@tjentic"]);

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
        assert!(selection.location(&name("work")).is_some());
    }

    #[test]
    fn a_personal_entry_without_a_plugin_and_one_marketplace_is_refused() {
        let empty = |file| uncommitted(file, &[]);
        for entry in [
            "@journal",
            "@tjentic",
            "@tjentic-rust",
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

    #[test]
    fn a_personal_plugin_from_a_replaced_marketplace_is_refused_with_its_file() {
        let empty = |file| uncommitted(file, &[]);
        // A replaced marketplace is tolerated in committed history only.
        let personal = listing("personal", &["rust@tjentic-rust"]);

        let error = Selection::from_settings(&empty("claude"), &empty("codex"), Some(&personal))
            .unwrap_err();

        assert!(
            matches!(
                &error,
                SelectError::Personal { location, source: PersonalError::Replaced { .. } }
                    if *location == Location::new("personal".into())
            ),
            "{error:?}"
        );
    }
}
