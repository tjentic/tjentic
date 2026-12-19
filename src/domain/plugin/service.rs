use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use display_full_error::DisplayFullErrorExt;
use thiserror::Error;

use super::{
    Identity, Loader, Marketplace, Name, Plugin, Resolution, ResolveError, Revision, Selection,
    Unheld,
    ports::{FetchError, HoldError, Pins, PinsError, Revisions, Shelf},
    replica::{Place, Replica},
};
use crate::domain::{
    forge::{Oid, Repository},
    report::{Failure, ports::Reports},
};

/// A copy at `place` of each of `plugins` at its pin, held for the shelf's process. Each copy
/// is checked against what it should hold; one that fails is replaced from the pin, once, and
/// a replacement that fails too refuses. A Codex copy is copied from TJ's own, checked first,
/// so each revision is downloaded once.
pub fn hold(
    shelf: &mut impl Shelf,
    place: &Place,
    plugins: &[Plugin],
) -> Result<Vec<Replica>, HoldError> {
    let mut held = Vec::with_capacity(plugins.len());
    for plugin in plugins {
        let own = settle(shelf, &Place::Own, plugin, None)?;
        held.push(match place {
            Place::Own => own,
            Place::Codex(_) => settle(shelf, place, plugin, Some(&own))?,
        });
    }
    shelf.hold(&held).map_err(HoldError::Unavailable)?;
    Ok(held)
}

/// The newest copy of `plugin` at `place` that holds exactly its pin's files, written anew from
/// `from`, or downloaded when there is none, if the newest doesn't.
fn settle(
    shelf: &mut impl Shelf,
    place: &Place,
    plugin: &Plugin,
    from: Option<&Replica>,
) -> Result<Replica, HoldError> {
    if let Some(found) = shelf
        .newest(place, plugin)
        .map_err(HoldError::Unavailable)?
        && shelf
            .check(&found)
            .map_err(HoldError::Unavailable)?
            .is_none()
    {
        return Ok(found);
    }
    let written = match from {
        None => shelf.fetch(plugin).map_err(|error| match error {
            FetchError::Download(cause) => HoldError::Download {
                plugin: plugin.name().clone(),
                pinned: plugin.pin().commit().clone(),
                cause,
            },
            FetchError::Unavailable(source) => HoldError::Unavailable(source),
        })?,
        Some(from) => shelf
            .copy(plugin, from, place)
            .map_err(HoldError::Unavailable)?,
    };
    match shelf.check(&written).map_err(HoldError::Unavailable)? {
        None => Ok(written),
        Some(found) => Err(HoldError::Mismatch {
            plugin: plugin.name().clone(),
            pinned: plugin.pin().commit().clone(),
            found,
        }),
    }
}

/// A session's plugins, each held at its pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// One copy of each plugin the session loads, in name order.
    pub replicas: Vec<Replica>,
    /// Each of those plugins with what it needs, its own manifest's word included.
    pub plugins: Vec<Plugin>,
    /// Those of them here only for the clone's personal layer, so nothing public may name them.
    pub private: BTreeSet<Name>,
    /// The plugins selected or needed that the marketplace gives TJ no way to pin, left to the
    /// client.
    pub unheld: Vec<Unheld>,
    /// Every plugin left to the client should its own settings enable it, selected or not.
    pub left: BTreeSet<Identity>,
    /// The marketplace as read before, when GitHub couldn't be asked.
    pub stale: Option<Stale>,
}

/// The marketplace as TJ last read it, used because GitHub couldn't be asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    /// The marketplace's repository.
    pub repository: Repository,
    /// The marketplace commit whose pins were used.
    pub commit: Oid,
    /// Why GitHub couldn't be asked.
    pub reason: String,
}

/// A session can't start on its plugins.
#[derive(Debug, Error)]
pub enum PrepareError {
    /// The marketplace couldn't be read.
    #[error(transparent)]
    Pins(PinsError),
    /// The marketplace doesn't list a selected plugin or one it needs.
    #[error(transparent)]
    Resolve(ResolveError),
    /// A plugin couldn't be held at its pin.
    #[error(transparent)]
    Hold(HoldError),
}

/// What a session needs to prepare its plugins.
pub struct Ports<'a, P, R, S> {
    /// The marketplace's pins.
    pub pins: &'a P,
    /// The runtime's copies.
    pub revisions: &'a R,
    /// Where a stale marketplace or a refusal is recorded.
    pub reports: &'a S,
}

/// The plugins `loader` reads at `place`: `selection` and everything each needs, held at the
/// marketplace's pins, on the branch its declaration names or else its default one. A selection of nothing needs no pin, so the
/// marketplace isn't read. A marketplace read as before, because GitHub couldn't be asked, and
/// a refusal are each recorded as a report, at `now`, by this `tj_version`; a read stopped by
/// the process's ending is not.
pub async fn prepare(
    selection: Selection,
    place: &Place,
    loader: Loader,
    ports: Ports<'_, impl Pins, impl Revisions, impl Reports>,
    now: impl Fn() -> DateTime<Utc>,
    tj_version: &str,
) -> Result<Prepared, PrepareError> {
    let report = async |output: String| {
        let failure = Failure {
            at: now(),
            session: None,
            tj_version: tj_version.to_owned(),
            client_version: None,
            command: "tj: hold the plugins at their pins".to_owned(),
            output,
        };
        // The start goes on, or is refused, either way; the terminal still says why.
        let _ = ports.reports.record(&failure).await;
    };
    let pinned = selection.origin().filter(|_| !selection.is_empty());
    let prepared = if let Some(origin) = pinned {
        let mut reading = match ports.pins.read(origin).await {
            Ok(reading) => reading,
            // A stop is no failure, so it has nothing to record.
            Err(error @ PinsError::Stopped) => return Err(PrepareError::Pins(error)),
            Err(error) => {
                report(error.display_full().to_string()).await;
                return Err(PrepareError::Pins(error));
            }
        };
        let stale = reading.stale.clone().map(|reason| Stale {
            repository: origin.repository().clone(),
            commit: reading.commit.clone(),
            reason,
        });
        if let Some(stale) = &stale {
            report(format!(
                "used the marketplace {} at {}, as last read: {}",
                stale.repository,
                stale.commit.as_str(),
                stale.reason
            ))
            .await;
        }
        // A copy's own manifest may need more plugins than the marketplace says, or show that a
        // client can't load the copy, so what to hold is decided again until nothing changes.
        // Each turn adds a plugin's needs or leaves a plugin out, so there is a last one.
        loop {
            let Resolution {
                plugins,
                private,
                unheld,
                left,
            } = match reading.marketplace.resolve(&selection) {
                Ok(found) => found,
                Err(error) => {
                    report(error.display_full().to_string()).await;
                    return Err(PrepareError::Resolve(error));
                }
            };
            let plugins: Vec<Plugin> = plugins.into_iter().cloned().collect();
            let held = match ports.revisions.hold(place, &plugins).await {
                Ok(replicas) => amended(
                    &mut reading.marketplace,
                    &replicas,
                    ports.revisions,
                    origin.name(),
                    loader,
                )
                .map(|changed| (!changed).then_some(replicas)),
                Err(error) => Err(error),
            };
            match held {
                Ok(Some(replicas)) => {
                    break Prepared {
                        replicas,
                        plugins,
                        private,
                        unheld,
                        left,
                        stale,
                    };
                }
                Ok(None) => {}
                Err(error) => {
                    report(error.display_full().to_string()).await;
                    return Err(PrepareError::Hold(error));
                }
            }
        }
    } else {
        // Held though empty, so the copies no session needs are cleared as usual.
        match ports.revisions.hold(place, &[]).await {
            Ok(replicas) => Prepared {
                replicas,
                plugins: Vec::new(),
                private: BTreeSet::new(),
                unheld: Vec::new(),
                left: BTreeSet::new(),
                stale: None,
            },
            Err(error) => {
                report(error.display_full().to_string()).await;
                return Err(PrepareError::Hold(error));
            }
        }
    };
    Ok(prepared)
}

/// Take what the own manifest of each of `replicas` says into `marketplace`, which the settings
/// name `name`, for `loader`. Returns whether anything changed.
fn amended(
    marketplace: &mut Marketplace,
    replicas: &[Replica],
    revisions: &impl Revisions,
    name: &str,
    loader: Loader,
) -> Result<bool, HoldError> {
    let mut changed = false;
    for replica in replicas {
        let declared = revisions.declared(replica)?;
        changed |= marketplace.amend(replica.revision().plugin(), &declared, name, loader);
    }
    Ok(changed)
}

/// Why a plugin's task can't be read from the plugins TJ applies.
#[derive(Debug, Error)]
pub enum ApplyError {
    /// TJ doesn't pin the plugin: it comes from another marketplace, or its own gives no pin.
    #[error(
        "TJ doesn't pin the {0} plugin, and applies only plugins at the pins of the marketplace the base branch declares"
    )]
    Unpinned(Name),
    /// The repository doesn't select the plugin.
    #[error("this repository doesn't select the {0} plugin")]
    NotSelected(Name),
}

/// Which of the `applied` revisions is `plugin`'s, whose task TJ reads from its copy. Refused
/// for a plugin the selection enables but TJ doesn't pin, one of `others`, or one not selected.
pub fn applied<'a>(
    applied: impl IntoIterator<Item = &'a Revision>,
    others: &[Identity],
    plugin: &Name,
) -> Result<&'a Revision, ApplyError> {
    if let Some(revision) = applied
        .into_iter()
        .find(|revision| revision.plugin() == plugin)
    {
        return Ok(revision);
    }
    if others.iter().any(|identity| identity.is(plugin)) {
        Err(ApplyError::Unpinned(plugin.clone()))
    } else {
        Err(ApplyError::NotSelected(plugin.clone()))
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        collections::{BTreeMap, BTreeSet},
        error::Error,
        path::PathBuf,
    };

    use super::*;
    use crate::domain::{
        forge::Repository,
        id::Id,
        plugin::{
            Declared, Dependency, Entry, Name, Origin, Pin, Revision, Source,
            ports::Reading,
            replica::{Difference, Generation},
        },
        report::{
            Report,
            ports::{ListError, RecordError},
        },
    };

    const PIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn plugin(name: &str) -> Plugin {
        Plugin::new(
            Name::parse(name).unwrap(),
            Pin::parse(PIN).unwrap(),
            Source::root(Repository::parse(&format!("acme/{name}")).unwrap()),
            BTreeSet::new(),
        )
    }

    /// A shelf whose copies are each checked as `checks` says, in turn, and which counts what
    /// it writes.
    #[derive(Default)]
    struct Fake {
        existing: Vec<Replica>,
        checks: Vec<Option<Difference>>,
        fetched: Vec<String>,
        copied: Vec<String>,
        held: Vec<Replica>,
        next: u64,
    }

    impl Fake {
        fn replica(&mut self, revision: Revision, place: &Place) -> Replica {
            self.next += 1;
            Replica::new(
                Generation::new(100 + self.next).unwrap(),
                revision,
                place.clone(),
                PathBuf::from(format!("copy-{}", self.next)),
                None,
            )
        }
    }

    impl Shelf for Fake {
        fn newest(
            &mut self,
            place: &Place,
            plugin: &Plugin,
        ) -> Result<Option<Replica>, Box<dyn Error + Send + Sync>> {
            let revision = plugin.revision();
            Ok(self
                .existing
                .iter()
                .rfind(|each| each.place() == place && *each.revision() == revision)
                .cloned())
        }

        fn check(
            &mut self,
            _: &Replica,
        ) -> Result<Option<Difference>, Box<dyn Error + Send + Sync>> {
            Ok(if self.checks.is_empty() {
                None
            } else {
                self.checks.remove(0)
            })
        }

        fn fetch(&mut self, plugin: &Plugin) -> Result<Replica, FetchError> {
            self.fetched.push(plugin.name().to_string());
            let replica = self.replica(plugin.revision(), &Place::Own);
            self.existing.push(replica.clone());
            Ok(replica)
        }

        fn copy(
            &mut self,
            _: &Plugin,
            from: &Replica,
            place: &Place,
        ) -> Result<Replica, Box<dyn Error + Send + Sync>> {
            self.copied.push(from.revision().plugin().to_string());
            let replica = self.replica(from.revision().clone(), place);
            self.existing.push(replica.clone());
            Ok(replica)
        }

        fn hold(&mut self, replicas: &[Replica]) -> Result<(), Box<dyn Error + Send + Sync>> {
            self.held.extend_from_slice(replicas);
            Ok(())
        }
    }

    fn changed() -> Option<Difference> {
        let mut recorded = crate::domain::plugin::replica::Contents::default();
        recorded.insert(
            "a.md".to_owned(),
            crate::domain::plugin::replica::File::new(
                crate::domain::plugin::replica::Digest::new([1; 32]),
                false,
            ),
        );
        recorded.difference(&crate::domain::plugin::replica::Contents::default())
    }

    #[test]
    fn a_missing_revision_is_fetched_once_and_held() {
        let mut shelf = Fake::default();

        let held = hold(&mut shelf, &Place::Own, &[plugin("example")]).unwrap();

        assert_eq!(shelf.fetched, ["example"]);
        assert_eq!(shelf.held, held);
    }

    #[test]
    fn a_copy_that_holds_its_pin_is_used_as_it_is() {
        let mut shelf = Fake::default();
        hold(&mut shelf, &Place::Own, &[plugin("example")]).unwrap();

        hold(&mut shelf, &Place::Own, &[plugin("example")]).unwrap();

        assert_eq!(shelf.fetched, ["example"]);
        assert_eq!(shelf.held[0], shelf.held[1]);
    }

    #[test]
    fn a_copy_that_differs_is_replaced_from_the_pin_once() {
        let mut shelf = Fake::default();
        let first = hold(&mut shelf, &Place::Own, &[plugin("example")]).unwrap();
        shelf.checks = vec![changed(), None];

        let second = hold(&mut shelf, &Place::Own, &[plugin("example")]).unwrap();

        assert_eq!(shelf.fetched, ["example", "example"]);
        assert_ne!(first, second);
    }

    #[test]
    fn a_replacement_that_differs_too_is_refused_naming_the_plugin_and_pin() {
        let mut shelf = Fake::default();
        hold(&mut shelf, &Place::Own, &[plugin("example")]).unwrap();
        shelf.checks = vec![changed(), changed()];

        let error = hold(&mut shelf, &Place::Own, &[plugin("example")]).unwrap_err();

        assert_eq!(
            error.to_string(),
            format!("example's copy isn't its pin {PIN}: missing: a.md")
        );
        assert_eq!(shelf.held.len(), 1, "nothing more is held");
    }

    #[test]
    fn a_codex_copy_comes_from_a_checked_copy_of_tjs_own() {
        let mut shelf = Fake::default();
        let codex = Place::Codex(PathBuf::from("codex"));

        let held = hold(&mut shelf, &codex, &[plugin("example")]).unwrap();
        hold(&mut shelf, &codex, &[plugin("example")]).unwrap();

        assert_eq!(shelf.fetched, ["example"]);
        assert_eq!(shelf.copied, ["example"]);
        assert_eq!(held[0].place(), &codex);
    }

    /// `example`, of the marketplace TJ pins.
    fn selecting_example() -> Selection {
        let mut selection = Selection::new([(
            Name::parse("example").unwrap(),
            crate::domain::plugin::Location::new("settings".into()),
        )]);
        selection.origin = Some(Origin::new(
            "acme".to_owned(),
            Repository::parse("acme/marketplace").unwrap(),
        ));
        selection
    }

    struct Marketplaced(Option<String>, Vec<Plugin>);

    impl Pins for Marketplaced {
        fn read(&self, _: &Origin) -> impl Future<Output = Result<Reading, PinsError>> {
            std::future::ready(Ok(Reading {
                commit: crate::domain::forge::Oid::parse(&"b".repeat(40)).unwrap(),
                marketplace: Marketplace::new(
                    self.1
                        .iter()
                        .map(|plugin| (plugin.name().clone(), Entry::Pinned(plugin.clone()))),
                ),
                stale: self.0.clone(),
            }))
        }
    }

    struct Runtime {
        asked: RefCell<Vec<String>>,
        refuse: bool,
        /// What each plugin's own manifest says it needs.
        needs: BTreeMap<&'static str, &'static [&'static str]>,
        /// The plugins whose own manifest gives no name.
        nameless: Vec<&'static str>,
    }

    impl Revisions for Runtime {
        fn hold(
            &self,
            place: &Place,
            plugins: &[Plugin],
        ) -> impl Future<Output = Result<Vec<Replica>, HoldError>> {
            std::future::ready(self.held(place, plugins))
        }

        fn declared(&self, replica: &Replica) -> Result<Declared, HoldError> {
            let name = replica.revision().plugin().to_string();
            let needs = self.needs.get(name.as_str()).copied().unwrap_or_default();
            Ok(Declared {
                name: (!self.nameless.contains(&name.as_str())).then_some(name),
                dependencies: needs
                    .iter()
                    .map(|needed| match needed.split_once('@') {
                        Some((name, from)) => (name, Some(from.to_owned())),
                        None => (*needed, None),
                    })
                    .map(|(name, marketplace)| Dependency {
                        name: name.to_owned(),
                        marketplace,
                    })
                    .collect(),
                fault: None,
            })
        }
    }

    impl Runtime {
        fn held(&self, place: &Place, plugins: &[Plugin]) -> Result<Vec<Replica>, HoldError> {
            self.asked
                .borrow_mut()
                .extend(plugins.iter().map(|plugin| plugin.name().to_string()));
            if self.refuse {
                return Err(HoldError::Download {
                    plugin: plugins[0].name().clone(),
                    pinned: plugins[0].pin().commit().clone(),
                    cause: "the connection closed".to_owned(),
                });
            }
            let mut shelf = Fake::default();
            hold(&mut shelf, place, plugins)
        }
    }

    #[derive(Default)]
    struct Recorded(RefCell<Vec<Failure>>, Cell<u64>);

    impl Reports for Recorded {
        fn record(
            &self,
            failure: &Failure,
        ) -> impl Future<Output = Result<Id<Report>, RecordError>> {
            self.0.borrow_mut().push(failure.clone());
            self.1.set(self.1.get() + 1);
            std::future::ready(Ok(Id::new(self.1.get()).unwrap()))
        }

        fn list(&self) -> impl Future<Output = Result<Vec<Report>, ListError>> {
            std::future::ready(Ok(Vec::new()))
        }
    }

    fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    fn prepared(
        stale: Option<&str>,
        refuse: bool,
    ) -> (Result<Prepared, PrepareError>, Vec<String>, Vec<Failure>) {
        let pins = Marketplaced(
            stale.map(str::to_owned),
            ["example", "other", "sample"].map(plugin).to_vec(),
        );
        let revisions = Runtime {
            asked: RefCell::new(Vec::new()),
            refuse,
            needs: BTreeMap::new(),
            nameless: Vec::new(),
        };
        let reports = Recorded::default();
        let ports = Ports {
            pins: &pins,
            revisions: &revisions,
            reports: &reports,
        };
        let outcome = run(prepare(
            selecting_example(),
            &Place::Own,
            Loader::Claude,
            ports,
            Utc::now,
            "0.1.0",
        ));
        (
            outcome,
            revisions.asked.into_inner(),
            reports.0.into_inner(),
        )
    }

    #[test]
    fn a_session_holds_only_what_the_repository_selects() {
        let (prepared, asked, reports) = prepared(None, false);

        assert_eq!(asked, ["example"]);
        assert_eq!(prepared.unwrap().replicas.len(), 1);
        assert_eq!(reports, []);
    }

    #[test]
    fn a_marketplace_read_as_before_starts_with_one_report() {
        let (prepared, _, reports) = prepared(Some("GitHub can't be reached"), false);

        assert!(prepared.is_ok());
        assert_eq!(reports.len(), 1);
        assert!(reports[0].output.contains("GitHub can't be reached"));
    }

    #[test]
    fn a_refusal_is_recorded_naming_the_plugin() {
        let (prepared, _, reports) = prepared(None, true);

        assert!(matches!(prepared, Err(PrepareError::Hold(_))));
        assert_eq!(reports.len(), 1);
        assert!(reports[0].output.contains("example"));
    }

    /// The plugins held and those left to the client for `example`, whose copies' own manifests
    /// say `needs` and leave `nameless` unnamed.
    fn declaring(
        needs: &[(&'static str, &'static [&'static str])],
        nameless: &[&'static str],
        loader: Loader,
    ) -> (Vec<String>, Vec<String>) {
        let revisions = Runtime {
            asked: RefCell::new(Vec::new()),
            refuse: false,
            needs: needs.iter().copied().collect(),
            nameless: nameless.to_vec(),
        };
        let ports = Ports {
            pins: &Marketplaced(None, ["example", "other", "sample"].map(plugin).to_vec()),
            revisions: &revisions,
            reports: &Recorded::default(),
        };
        let prepared = run(prepare(
            selecting_example(),
            &Place::Own,
            loader,
            ports,
            Utc::now,
            "0.1.0",
        ))
        .unwrap();
        (
            prepared
                .replicas
                .iter()
                .map(|replica| replica.revision().plugin().to_string())
                .collect(),
            prepared.unheld.iter().map(ToString::to_string).collect(),
        )
    }

    #[test]
    fn what_a_plugins_own_manifest_needs_is_held_with_it() {
        let (held, unheld) = declaring(
            &[("example", &["other"]), ("other", &["sample@acme"])],
            &[],
            Loader::Claude,
        );

        assert_eq!(held, ["example", "other", "sample"]);
        assert_eq!(unheld, Vec::<String>::new());
    }

    #[test]
    fn a_plugin_whose_own_manifest_tj_cant_follow_is_left_to_the_client() {
        for (needs, nameless, reason, noted) in [
            (
                &[("example", &["tool@elsewhere"] as &[_])] as &[_],
                &[] as &[_],
                "tool@elsewhere",
                // What the copy lacks is still named.
                &[
                    "TJ doesn't pin tool@elsewhere, so the client loads it as its own settings say: it comes from another marketplace, and example needs it",
                ] as &[_],
            ),
            (&[], &["example"], "doesn't name it example", &[]),
        ] {
            // Only Claude can't load such a copy: Codex and a review use it at its pin.
            for loader in [Loader::Codex, Loader::Review] {
                let (held, unheld) = declaring(needs, nameless, loader);
                assert_eq!(held, ["example"], "{loader:?}");
                assert_eq!(unheld, noted, "{loader:?}");
            }
            let (held, unheld) = declaring(needs, nameless, Loader::Claude);

            assert_eq!(held, Vec::<String>::new());
            assert_eq!(unheld.len(), 1);
            assert!(unheld[0].contains(reason), "{unheld:?}");
        }
    }

    struct Offline;

    impl Pins for Offline {
        fn read(&self, _: &Origin) -> impl Future<Output = Result<Reading, PinsError>> {
            std::future::ready(Err(PinsError::Unavailable("GitHub answered 503".into())))
        }
    }

    /// `prepare` for a repository selecting `example`, against `pins`, and the reports it recorded.
    fn refused(pins: &impl Pins) -> (Result<Prepared, PrepareError>, Vec<Failure>) {
        let revisions = Runtime {
            asked: RefCell::new(Vec::new()),
            refuse: false,
            needs: BTreeMap::new(),
            nameless: Vec::new(),
        };
        let reports = Recorded::default();
        let ports = Ports {
            pins,
            revisions: &revisions,
            reports: &reports,
        };
        let outcome = run(prepare(
            selecting_example(),
            &Place::Own,
            Loader::Claude,
            ports,
            Utc::now,
            "0.1.0",
        ));
        (outcome, reports.0.into_inner())
    }

    struct Stopped;

    impl Pins for Stopped {
        fn read(&self, _: &Origin) -> impl Future<Output = Result<Reading, PinsError>> {
            std::future::ready(Err(PinsError::Stopped))
        }
    }

    #[test]
    fn a_marketplace_read_stopped_by_an_ending_records_nothing() {
        let (outcome, reports) = refused(&Stopped);

        assert!(matches!(
            outcome,
            Err(PrepareError::Pins(PinsError::Stopped))
        ));
        assert!(reports.is_empty(), "{reports:?}");
    }

    #[test]
    fn a_start_with_no_marketplace_to_use_is_refused_and_recorded() {
        let (outcome, reports) = refused(&Offline);

        assert!(matches!(outcome, Err(PrepareError::Pins(_))));
        assert_eq!(reports.len(), 1);
        assert!(reports[0].output.contains("503"), "{}", reports[0].output);
    }

    #[test]
    fn a_plugin_the_marketplace_does_not_list_is_refused_and_recorded() {
        // The marketplace doesn't list `example`, which the repository selects.
        let pins = Marketplaced(None, ["sample"].map(plugin).to_vec());

        let (outcome, reports) = refused(&pins);

        assert!(matches!(outcome, Err(PrepareError::Resolve(_))));
        assert_eq!(reports.len(), 1);
        assert!(
            reports[0].output.contains("example"),
            "{}",
            reports[0].output
        );
    }
}
