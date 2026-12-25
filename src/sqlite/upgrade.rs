//! Finding the store an earlier build left, and moving its records to this build's own: a copy
//! that runs the missing migrations, while the old store is sealed so nothing writes to it again.

use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, NaiveDateTime, Utc};
use diesel::{
    OptionalExtension as _, RunQueryDsl, connection::SimpleConnection as _, dsl::sql,
    result::Error as DieselError, sql_query, sql_types::Text, sqlite::SqliteConnection,
};
use thiserror::Error;

use super::{
    COPY_TIME, OpenError, PathExt as _, Recorded, SnapshotError, SqliteConnectionExt as _,
    StorageError, StoreFile, StrExt as _, Superseded,
    baseline::{self, MigrateError, Migrations, Version},
    items::REQUESTS_LOCK,
    sessions::Tables,
};

/// The store of every build before the ones that name it for its schema.
pub(super) const FIRST: &str = "store.sqlite3";

/// The baseline of the builds from 5 to 23 Dec 2026, which the 20 Dec one replaced rather than
/// followed.
const DECEMBER_5: &str = "20261205000000";

/// What turns a store of [`DECEMBER_5`] into one of the baseline that replaced it.
const FROM_DECEMBER_5: &str = include_str!("upgrade/20261205.sql");

/// How long a `tj` waits for another to finish updating the store.
const TURN: Duration = Duration::from_secs(60);

/// How long an update waits for what another `tj` is giving a session to be recorded as given. One
/// that stopped as it gave it never records that.
const SETTLE: Duration = Duration::from_secs(5);

/// How often it looks again meanwhile.
const POLL: Duration = Duration::from_millis(50);

/// How the name of a sealed store's backup ends.
const BACKUP: &str = ".bak";

/// How it ends until the store it was taken from is sealed.
const UNSEALED_BACKUP: &str = ".bak.partial";

/// The time a store was sealed, as `SQLite` writes it, with its fraction of a second when the
/// seal recorded one.
const SEALED_AT: &str = "%Y-%m-%d %H:%M:%S%.f";

/// The store couldn't be updated from an earlier build's.
#[derive(Debug, Error)]
pub enum UpgradeError {
    /// It couldn't be copied.
    #[error("cannot copy it")]
    Copy(#[source] SnapshotError),
    /// A migration failed on the copy.
    #[error("cannot bring a copy of it to this build's schema")]
    Migrate(#[source] MigrateError),
    /// What was being given to a session couldn't be kept as uncertain.
    #[error("cannot keep what its copy was giving to a session")]
    Claims(#[source] StorageError),
    /// The migrated copy isn't a whole store of this build.
    #[error("its migrated copy isn't a store this build can use")]
    Check(#[source] CheckError),
    /// Its write lock couldn't be taken, or the seal written.
    #[error("cannot lock or seal it")]
    Seal(#[source] StorageError),
    /// The copies couldn't be given their names, which the next `tj` does.
    #[error("cannot give its copies their names")]
    Rename(#[source] io::Error),
}

/// A file named as a store couldn't be read as one.
#[derive(Debug, Error)]
#[error("cannot read {file}")]
struct UnreadError {
    file: String,
    source: StorageError,
}

/// Why a migrated copy isn't a whole store of this build.
#[derive(Debug, Error)]
pub enum CheckError {
    /// It couldn't be read.
    #[error("cannot read it")]
    Read(#[source] StorageError),
    /// Its tables, columns, indexes or triggers differ from a new store's.
    #[error("its {0} differs from a new store's")]
    Schema(String),
    /// It records other migrations than this build has.
    #[error("it doesn't record this build's migrations")]
    Migrations,
    /// `SQLite` found it damaged.
    #[error("SQLite found it damaged: {0}")]
    Damaged(String),
    /// A row names a row of another table that isn't there.
    #[error("a row of its table {0} names a row that isn't there")]
    Reference(String),
}

impl From<StorageError> for CheckError {
    fn from(error: StorageError) -> Self {
        Self::Read(error)
    }
}

/// What a build finds before it has a store of its own.
enum Found {
    Nothing,
    Older(StoreFile),
    /// Sealed for `successor`, whose finished draft from it still has its draft name.
    Unfinished {
        sealed: Kept,
        successor: StoreFile,
    },
    /// Sealed, and its successor is gone.
    Orphaned {
        backup: Option<PathBuf>,
    },
}

/// This build's store, and whether this call made it from an older one.
pub(super) struct Current {
    pub(super) path: PathBuf,
    pub(super) updated: bool,
    /// The earlier builds' stores that weren't the one it was made from, and still hold records.
    pub(super) left: Vec<PathBuf>,
}

/// One store file, and the migrations it records.
struct Kept {
    file: StoreFile,
    /// Newest first.
    applied: Vec<Version>,
}

impl Kept {
    /// The name of the store that replaced this one, once it is sealed.
    fn successor(&self) -> Option<&str> {
        self.applied.iter().find_map(Version::successor)
    }

    /// The schema it holds.
    fn recorded(&self) -> Recorded {
        let schema = self
            .applied
            .iter()
            .find(|version| version.successor().is_none());
        Recorded(schema.cloned())
    }
}

/// What an update leaves beside the store it copies until it has sealed it.
impl StoreFile {
    /// Whether `name` is a store file's: the first one's, or one named for its schema.
    fn is_named(name: &str) -> bool {
        let schema = || {
            let (version, digest) = name
                .strip_prefix("store-")?
                .strip_suffix(".sqlite3")?
                .split_once('-')?;
            Some(
                version.bytes().all(|byte| byte.is_ascii_digit())
                    && digest.bytes().all(|byte| byte.is_ascii_hexdigit()),
            )
        };
        name == FIRST || schema() == Some(true)
    }

    /// What this file records, or `None` while it holds nothing.
    fn read(self) -> Result<Option<Kept>, StorageError> {
        let applied = || {
            let mut connection = self.0.existing()?;
            let applied = baseline::applied(&mut connection)?;
            // An older build makes the file before it makes its tables.
            let empty = applied.is_empty() && connection.schema()?.is_empty();
            Ok((!empty).then_some(applied))
        };
        match applied() {
            Ok(applied) => Ok(applied.map(|applied| Kept {
                file: self,
                applied,
            })),
            Err(source) => Err(StorageError::Database(Box::new(UnreadError {
                file: self.name(),
                source,
            }))),
        }
    }

    /// Whether it was sealed for `successor`.
    fn is_sealed_for(&self, successor: &Self) -> Result<bool, StorageError> {
        let applied = baseline::applied(&mut self.0.existing()?)?;
        let successor = successor.name();
        Ok(applied
            .iter()
            .any(|version| version.successor() == Some(&*successor)))
    }

    /// The copy of `source` an update migrates before it takes this store's name. It names
    /// `source`, so what an update of another store left is never taken for it.
    fn draft_of(&self, source: &Self) -> Self {
        Self(self.beside(&format!(".{}.draft", source.name())))
    }

    /// The files beside this store whose names are its own, a schema and a time, then `ending`:
    /// its backups, oldest first.
    fn backups(&self, ending: &str) -> io::Result<Vec<PathBuf>> {
        let prefix = self.name();
        let mut found = Vec::new();
        for entry in fs::read_dir(self.folder())? {
            let name = entry?.file_name();
            let time = name.to_str().and_then(|name| {
                let (_schema, time) = name
                    .strip_prefix(&prefix)?
                    .strip_prefix('.')?
                    .strip_suffix(ending)?
                    .split_once('.')?;
                NaiveDateTime::parse_from_str(time, COPY_TIME).ok()
            });
            found.extend(time.map(|time| (time, self.folder().join(name))));
        }
        found.sort();
        Ok(found.into_iter().map(|(_, path)| path).collect())
    }

    /// The store as it was before it was sealed.
    pub(super) fn backup(&self) -> io::Result<Option<PathBuf>> {
        Ok(self.backups(BACKUP)?.pop())
    }

    /// Remove this database and what `SQLite` keeps beside it, such as the journal of a migration
    /// cut short, which `SQLite` would otherwise play into the next file of this name.
    fn remove(&self) -> io::Result<()> {
        for suffix in ["", "-journal", "-wal", "-shm"] {
            match fs::remove_file(self.beside(suffix)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The store files in one state folder.
pub(super) struct Stores<'a> {
    state: &'a Path,
}

impl<'a> Stores<'a> {
    pub(super) fn new(state: &'a Path) -> Self {
        Self { state }
    }

    /// Where this build's store is, or will be.
    pub(super) fn own(&self) -> Result<PathBuf, StorageError> {
        Ok(self.state.join(Migrations::embedded()?.store_name()))
    }

    /// Whether this build's store is there and no later build has replaced it.
    pub(super) fn is_in_use(&self) -> Result<bool, StorageError> {
        let kept = StoreFile(self.own()?).read()?;
        Ok(kept.is_some_and(|kept| kept.successor().is_none()))
    }

    /// When the store this build's was made from was sealed, or `None` when it was made empty.
    pub(super) fn updated_at(&self) -> Result<Option<DateTime<Utc>>, StorageError> {
        let own = Migrations::embedded()?.store_name();
        let mut times = Vec::new();
        for file in self.files()? {
            // Nothing seals a store for itself, and this one is written to meanwhile.
            if file.name() == own {
                continue;
            }
            let Some(kept) = file.read()? else {
                continue;
            };
            if kept.successor() != Some(&*own) {
                continue;
            }
            let time: String =
                sql::<Text>("SELECT run_on FROM __diesel_schema_migrations WHERE version = ")
                    .bind::<Text, _>(Version::moved_to(&own).as_str())
                    .get_result(&mut kept.file.0.existing()?)?;
            times.extend(NaiveDateTime::parse_from_str(&time, SEALED_AT).ok());
        }
        Ok(times.into_iter().max().map(|time| time.and_utc()))
    }

    /// Refuse this build's own store, which records `applied`, once a later build has sealed it,
    /// or when it isn't a whole store of this build.
    pub(super) fn admit(&self, applied: Vec<Version>) -> Result<(), OpenError> {
        let build = Migrations::embedded()?;
        let own = Kept {
            file: StoreFile(self.state.join(build.store_name())),
            applied,
        };
        if let Some(successor) = self.missing_successor(&own).map_err(OpenError::Directory)?
            && !successor
                .draft_of(&own.file)
                .0
                .try_exists()
                .map_err(OpenError::Directory)?
        {
            return Err(OpenError::Orphaned {
                backup: own.file.backup().map_err(OpenError::Directory)?,
            });
        }
        if own.successor().is_some() {
            return Err(StorageError::Replaced(Superseded).into());
        }
        if let Some(version) = build.lacking(&own.applied) {
            return Err(OpenError::Newer(version.clone()));
        }
        if own.applied.len() != build.versions().len() {
            return Err(OpenError::Upgrade {
                from: own.recorded(),
                source: UpgradeError::Check(CheckError::Migrations),
            });
        }
        Ok(())
    }

    /// This build's store, updated from the newest one that isn't sealed if it isn't there yet.
    pub(super) fn current(&self) -> Result<Current, OpenError> {
        self.current_for(&Migrations::embedded()?)
    }

    /// [`Self::current`] for a build whose migrations are `build`.
    fn current_for(&self, build: &Migrations) -> Result<Current, OpenError> {
        let own = StoreFile(self.state.join(build.store_name()));
        let mut updated = false;
        let Some(_turn) = self.turn(&own.0)? else {
            return Ok(Current {
                path: own.0,
                updated,
                left: Vec::new(),
            });
        };
        while !own.0.try_exists().map_err(OpenError::Directory)? {
            match self.found()? {
                Found::Nothing => Self::create(build, &own)?,
                Found::Older(store) => {
                    self.update(build, &store, &own)?;
                    updated = true;
                }
                Found::Unfinished { sealed, successor } => {
                    Self::finish(&sealed.file, &successor).map_err(|source| {
                        OpenError::Upgrade {
                            from: sealed.recorded(),
                            source: UpgradeError::Rename(source),
                        }
                    })?;
                    updated = true;
                }
                Found::Orphaned { backup } => return Err(OpenError::Orphaned { backup }),
            }
        }
        let left = if updated {
            self.unsealed_beside(&own)?
        } else {
            Vec::new()
        };
        Ok(Current {
            path: own.0,
            updated,
            left,
        })
    }

    /// The lock one `tj` at a time holds while it makes a store, once it is this one's turn, or
    /// `None` as soon as the store `own` is there.
    fn turn(&self, own: &Path) -> Result<Option<File>, OpenError> {
        let deadline = Instant::now() + TURN;
        loop {
            if own.try_exists().map_err(OpenError::Directory)? {
                return Ok(None);
            }
            // Opened afresh each time, so a state folder moved aside and made again meanwhile is
            // locked where it now is.
            let lock = self.lock("store.update.lock")?;
            match lock.try_lock() {
                Ok(()) => return Ok(Some(lock)),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => thread::sleep(POLL),
                Err(TryLockError::WouldBlock) => return Err(OpenError::Updating),
                Err(TryLockError::Error(error)) => return Err(OpenError::Lock(error)),
            }
        }
    }

    fn lock(&self, name: &str) -> Result<File, OpenError> {
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.state.join(name))
            .map_err(OpenError::Lock)
    }

    /// The lock every build before this one holds, shared, while it has the first store open, and
    /// alone while it resets it. Held shared, it keeps such a build from resetting the store
    /// while it is copied; once the store is sealed, that build refuses it instead.
    fn hold_off_resets(&self) -> Result<File, OpenError> {
        self.held(
            &format!("{FIRST}.lock"),
            File::try_lock_shared,
            OpenError::Updating,
        )
    }

    /// The lock every build holds while it creates a tracker item, from before it asks the tracker
    /// until it has recorded the answer. A seal in between would lose the answer, and the item
    /// would be created again. What holds it has its own store open already, so it never waits for
    /// this update in turn.
    fn hold_off_requests(&self) -> Result<File, OpenError> {
        self.held(REQUESTS_LOCK, File::try_lock, OpenError::Creating)
    }

    /// The lock file `name` once `take` has it, or `busy` after a minute.
    fn held(
        &self,
        name: &str,
        take: fn(&File) -> Result<(), TryLockError>,
        busy: OpenError,
    ) -> Result<File, OpenError> {
        let deadline = Instant::now() + TURN;
        let lock = self.lock(name)?;
        loop {
            match take(&lock) {
                Ok(()) => return Ok(lock),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => thread::sleep(POLL),
                Err(TryLockError::WouldBlock) => return Err(busy),
                Err(TryLockError::Error(error)) => return Err(OpenError::Lock(error)),
            }
        }
    }

    /// Wait briefly for what is being given to a session now, so that it is recorded as given
    /// before `old` is sealed rather than kept as uncertain.
    fn let_claims_settle(old: &mut SqliteConnection) -> Result<(), StorageError> {
        let deadline = Instant::now() + SETTLE;
        while Tables(old).has_claims()? && Instant::now() < deadline {
            thread::sleep(POLL);
        }
        Ok(())
    }

    /// Every file in the state folder with a store's name.
    fn files(&self) -> Result<Vec<StoreFile>, StorageError> {
        let unread = |error| StorageError::Database(Box::new(error));
        let mut files = Vec::new();
        for entry in fs::read_dir(self.state).map_err(unread)? {
            let name = entry.map_err(unread)?.file_name();
            if name.to_str().is_some_and(StoreFile::is_named) {
                files.push(StoreFile(self.state.join(name)));
            }
        }
        Ok(files)
    }

    /// Every store file in the state folder that holds anything.
    fn kept(&self) -> Result<Vec<Kept>, StorageError> {
        self.files()?
            .into_iter()
            .filter_map(|file| file.read().transpose())
            .collect()
    }

    /// Every other store than `own` that holds anything and isn't sealed.
    fn unsealed_beside(&self, own: &StoreFile) -> Result<Vec<PathBuf>, StorageError> {
        Ok(self
            .kept()?
            .into_iter()
            .filter(|kept| kept.file.0 != own.0 && kept.successor().is_none())
            .map(|kept| kept.file.0)
            .collect())
    }

    /// The store `kept` was sealed for, when no file has its name.
    fn missing_successor(&self, kept: &Kept) -> io::Result<Option<StoreFile>> {
        let Some(successor) = kept.successor() else {
            return Ok(None);
        };
        let successor = StoreFile(self.state.join(successor));
        Ok((!successor.0.try_exists()?).then_some(successor))
    }

    fn found(&self) -> Result<Found, OpenError> {
        let mut kept = self.kept()?;
        // Oldest first, and the first store before any named for its schema: a build that knows
        // only that one makes it afresh beside a later store.
        kept.sort_by_cached_key(|kept| (kept.file.name() != FIRST, kept.recorded().0));
        let mut orphaned = None;
        let mut open = None;
        for kept in kept {
            if kept.successor().is_none() {
                open = Some(kept.file);
                continue;
            }
            let Some(successor) = self
                .missing_successor(&kept)
                .map_err(OpenError::Directory)?
            else {
                continue;
            };
            if successor
                .draft_of(&kept.file)
                .0
                .try_exists()
                .map_err(OpenError::Directory)?
            {
                return Ok(Found::Unfinished {
                    sealed: kept,
                    successor,
                });
            }
            orphaned = Some(kept.file);
        }
        Ok(match (open, orphaned) {
            (Some(open), _) => Found::Older(open),
            (None, Some(sealed)) => Found::Orphaned {
                backup: sealed.backup().map_err(OpenError::Directory)?,
            },
            (None, None) => Found::Nothing,
        })
    }

    /// Build a store with no records as `own`, whole before it has that name.
    fn create(build: &Migrations, own: &StoreFile) -> Result<(), OpenError> {
        let draft = StoreFile(own.beside(".draft"));
        draft.remove().map_err(OpenError::Directory)?;
        let built = || -> Result<(), OpenError> {
            let mut connection = draft.0.connect()?;
            // SQLite's rollback journal, deliberately, while no other connection can hold a lock.
            connection
                .batch_execute("PRAGMA journal_mode = DELETE")
                .map_err(StorageError::from)?;
            build
                .apply(&mut connection)
                .map_err(|error| StorageError::Database(Box::new(error)))?;
            // SQLite synced each migration as it committed.
            drop(connection);
            fs::rename(&draft.0, &own.0).map_err(OpenError::Directory)
        };
        built().inspect_err(|_| {
            let _ = draft.remove();
        })
    }

    /// Move the records of `store`, an earlier build's, to `successor`, and seal it.
    fn update(
        &self,
        build: &Migrations,
        store: &StoreFile,
        successor: &StoreFile,
    ) -> Result<(), OpenError> {
        let _resets = self.hold_off_resets()?;
        let _requests = self.hold_off_requests()?;
        let mut old = store.0.existing()?;
        let applied = baseline::applied(&mut old)?;
        let from = Recorded(applied.first().cloned());
        let december_5 = matches!(&*applied, [only] if only.as_str() == DECEMBER_5);
        if !december_5 {
            let lacking = build.lacking(&applied);
            let first = build.versions().into_iter().next();
            // A store that records nothing is from before `tj` recorded its migrations.
            if applied.is_empty()
                || lacking.is_some_and(|version| first.is_some_and(|first| *version < first))
            {
                return Err(OpenError::TooOld {
                    from,
                    store: store.0.clone(),
                });
            }
            if let Some(version) = lacking {
                return Err(OpenError::Newer(version.clone()));
            }
        }
        Self::let_claims_settle(&mut old)?;
        let failed = |source| OpenError::Upgrade {
            from: from.clone(),
            source,
        };
        let draft = successor.draft_of(store);
        let backup = store.beside(&format!(
            ".{from}.{}{UNSEALED_BACKUP}",
            Utc::now().format(COPY_TIME)
        ));
        let clear = || -> io::Result<()> {
            draft.remove()?;
            for left in store.backups(UNSEALED_BACKUP)? {
                StoreFile(left).remove()?;
            }
            Ok(())
        };
        clear().map_err(|error| failed(UpgradeError::Copy(SnapshotError::Clear(error))))?;
        // Held from before the copies until the seal commits, so no write falls between them.
        let sealed = old.write(
            |error| UpgradeError::Seal(error.into()),
            |tx| {
                for copy in [&draft.0, &backup] {
                    store.snapshot(copy, &from).map_err(UpgradeError::Copy)?;
                }
                Self::migrate(build, &draft.0, december_5.then_some(&from))?;
                Self::check(build, &draft.0).map_err(UpgradeError::Check)?;
                draft
                    .0
                    .sync()
                    .and_then(|()| self.state.sync_entries())
                    .map_err(|error| UpgradeError::Copy(SnapshotError::Sync(error)))?;
                Self::seal(tx, &successor.name()).map_err(|error| UpgradeError::Seal(error.into()))
            },
        );
        drop(old);
        if let Err(error) = sealed {
            // A commit can fail once it has taken effect, as when its last sync does. Then the
            // copies are the only store in use.
            match store.is_sealed_for(successor) {
                Ok(true) => {}
                Ok(false) => {
                    let _ = clear();
                    return Err(failed(error));
                }
                // The next `tj` reads the store, then clears the copies or finishes with them.
                Err(_) => return Err(failed(error)),
            }
        }
        Self::finish(store, successor).map_err(|error| failed(UpgradeError::Rename(error)))
    }

    /// Run the migrations `draft`, a copy of an earlier build's store, hasn't had.
    fn migrate(
        build: &Migrations,
        draft: &Path,
        december_5: Option<&Recorded>,
    ) -> Result<(), UpgradeError> {
        let read = |error| UpgradeError::Check(CheckError::Read(error));
        let mut connection = draft.existing().map_err(read)?;
        // A migration that rebuilds a table drops the old one, which would delete the rows that
        // name it. Every reference is checked afterwards.
        connection
            .set_foreign_keys_enabled(false)
            .map_err(|error| read(error.into()))?;
        if let Some(Recorded(Some(version))) = december_5 {
            connection
                .write(StorageError::from, |tx| {
                    Ok(tx.batch_execute(FROM_DECEMBER_5)?)
                })
                .map_err(|error| {
                    UpgradeError::Migrate(MigrateError {
                        version: version.clone(),
                        source: error,
                    })
                })?;
        }
        build
            .apply(&mut connection)
            .map_err(UpgradeError::Migrate)?;
        connection
            .write(StorageError::from, |tx| Ok(Tables(tx).doubt_claims()?))
            .map_err(UpgradeError::Claims)
    }

    /// Check that `draft` holds exactly what a new store of this build does, and that `SQLite`
    /// finds it whole.
    fn check(build: &Migrations, draft: &Path) -> Result<(), CheckError> {
        let mut connection = draft.existing()?;
        let mut fresh = super::open_connection(":memory:")?;
        build
            .apply(&mut fresh)
            .map_err(|error| StorageError::Database(Box::new(error)))?;
        if baseline::applied(&mut connection)? != baseline::applied(&mut fresh)? {
            return Err(CheckError::Migrations);
        }
        let (ours, expected) = (connection.schema()?, fresh.schema()?);
        if let Some((kind, name, _)) = ours
            .iter()
            .find(|object| !expected.contains(object))
            .or_else(|| expected.iter().find(|object| !ours.contains(object)))
        {
            return Err(CheckError::Schema(format!("{kind} {name}")));
        }
        let damage: String =
            sql::<Text>("SELECT integrity_check FROM pragma_integrity_check LIMIT 1")
                .get_result(&mut connection)
                .map_err(StorageError::from)?;
        if damage != "ok" {
            return Err(CheckError::Damaged(damage));
        }
        let dangling: Option<String> =
            sql::<Text>("SELECT \"table\" FROM pragma_foreign_key_check LIMIT 1")
                .get_result(&mut connection)
                .optional()
                .map_err(StorageError::from)?;
        dangling.map_or(Ok(()), |table| Err(CheckError::Reference(table)))
    }

    /// Refuse every later write to the store `tx` writes, and every read a session listening to it
    /// makes, naming `successor` for the next `tj` and in place of a schema an older one could
    /// open.
    fn seal(tx: &mut SqliteConnection, successor: &str) -> Result<(), DieselError> {
        let tables: Vec<String> = sql::<Text>(
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT GLOB 'sqlite_*' \
             AND name <> '__diesel_schema_migrations'",
        )
        .load(tx)?;
        for table in tables {
            for event in ["insert", "update", "delete"] {
                // Names can't be bound, so each is quoted as an identifier.
                tx.batch_execute(&format!(
                    "CREATE TRIGGER {} BEFORE {event} ON {} \
                     BEGIN SELECT RAISE(ABORT, '{Superseded}'); END",
                    format!("seal_{table}_{event}").quoted(),
                    table.quoted()
                ))?;
            }
        }
        // `tj watch` reads this table every second. The older ones print what SQLite can't find,
        // so the name of what is missing is the message.
        tx.batch_execute(&format!(
            "ALTER TABLE pr_waits RENAME TO sealed_pr_waits;
             CREATE VIEW pr_waits AS SELECT * FROM {}",
            Superseded.to_string().quoted()
        ))?;
        // With its fraction, so a launch recorded in the same second is told from a later one.
        sql_query(
            "INSERT INTO __diesel_schema_migrations(version, run_on) \
             VALUES(?, strftime('%Y-%m-%d %H:%M:%f', 'now'))",
        )
        .bind::<Text, _>(Version::moved_to(successor).as_str())
        .execute(tx)
        .map(drop)
    }

    /// Give the backup of `sealed` and then the draft of `successor` their names. In this order,
    /// a `tj` stopped between them leaves a draft, which the next one finishes from.
    fn finish(sealed: &StoreFile, successor: &StoreFile) -> io::Result<()> {
        for left in sealed.backups(UNSEALED_BACKUP)? {
            // Without its last extension, it ends as a backup does.
            fs::rename(&left, left.with_extension(""))?;
        }
        fs::rename(successor.draft_of(sealed).0, &successor.0)
    }
}

#[cfg(test)]
mod tests {
    use std::fmt;

    use diesel::{
        connection::BoxableConnection,
        migration::{self, Migration, MigrationMetadata, MigrationName, MigrationVersion},
        sql_types::BigInt,
        sqlite::Sqlite,
    };

    use super::*;

    const NEXT: &str = "20270101000000";

    /// The migration after this build's, which runs `sql` where `sessions` has a row and nothing
    /// in a new store.
    struct Next {
        sql: &'static str,
    }

    impl fmt::Display for Next {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(NEXT)
        }
    }

    impl MigrationName for Next {
        fn version(&self) -> MigrationVersion<'_> {
            MigrationVersion::from(NEXT)
        }
    }

    impl MigrationMetadata for Next {}

    impl Migration<Sqlite> for Next {
        fn run(&self, connection: &mut dyn BoxableConnection<Sqlite>) -> migration::Result<()> {
            let connection = connection
                .downcast_mut::<SqliteConnection>()
                .expect("SQLite's connection");
            let sessions: i64 =
                sql::<BigInt>("SELECT count(*) FROM sessions").get_result(connection)?;
            if sessions > 0 {
                connection.batch_execute(self.sql)?;
            }
            Ok(())
        }

        fn revert(&self, _: &mut dyn BoxableConnection<Sqlite>) -> migration::Result<()> {
            Ok(())
        }

        fn metadata(&self) -> &dyn MigrationMetadata {
            self
        }

        fn name(&self) -> &dyn MigrationName {
            self
        }
    }

    #[test]
    fn a_store_named_for_its_schema_is_brought_to_a_later_one_and_sealed() {
        let state = tempfile::tempdir().unwrap();
        let stores = Stores::new(state.path());
        let store = stores.current().unwrap().path;
        let mut old = store.connect().unwrap();
        old.batch_execute(
            "INSERT INTO sessions(id, host, native_id, cwd, started_at)
                 VALUES(1, 'claude', 'one', '/work', '2026-12-25T00:00:00Z')",
        )
        .unwrap();
        let mut later = Migrations::embedded().unwrap().0;
        later.push(Box::new(Next {
            sql: "UPDATE sessions SET title = 'migrated'",
        }));

        let next = stores.current_for(&Migrations(later)).unwrap();

        assert!(next.updated);
        assert_ne!(next.path, store);
        let title: String = sql::<Text>("SELECT title FROM sessions")
            .get_result(&mut next.path.existing().unwrap())
            .unwrap();
        assert_eq!(title, "migrated");
        let refused = old.batch_execute("DELETE FROM sessions").unwrap_err();
        assert!(matches!(
            StorageError::from(refused),
            StorageError::Replaced(_)
        ));
        let refused = stores.admit(baseline::applied(&mut old).unwrap());
        assert!(matches!(
            refused,
            Err(OpenError::Storage(StorageError::Replaced(_)))
        ));
        assert!(StoreFile(store).backup().unwrap().is_some());
    }

    #[test]
    fn a_file_that_is_no_store_is_named_in_the_refusal() {
        use std::error::Error as _;

        let state = tempfile::tempdir().unwrap();
        fs::write(
            state.path().join("store-1-ab.sqlite3"),
            "not a database, by its first bytes",
        )
        .unwrap();

        let refused = Stores::new(state.path()).current().err().unwrap();

        assert_eq!(
            refused.source().unwrap().to_string(),
            "cannot read store-1-ab.sqlite3"
        );
    }

    #[test]
    fn an_update_that_fails_or_loses_a_column_leaves_the_old_store_in_use_and_no_copy() {
        type Expected = fn(&UpgradeError) -> bool;
        let cases: [(&str, Expected); 3] = [
            (
                "CREATE TABLE half(value TEXT); INSERT INTO missing VALUES(1)",
                |error| matches!(error, UpgradeError::Migrate(_)),
            ),
            (
                "ALTER TABLE sessions DROP COLUMN title",
                |error| matches!(error, UpgradeError::Check(CheckError::Schema(object)) if object == "table sessions"),
            ),
            // Foreign keys are off while migrations run.
            (
                "DELETE FROM sessions",
                |error| matches!(error, UpgradeError::Check(CheckError::Reference(table)) if table == "launches"),
            ),
        ];
        for (sql, expected) in cases {
            let state = tempfile::tempdir().unwrap();
            let stores = Stores::new(state.path());
            let store = stores.current().unwrap().path;
            let mut old = store.connect().unwrap();
            old.batch_execute(
                "INSERT INTO sessions(id, host, native_id, cwd, started_at)
                     VALUES(1, 'claude', 'one', '/work', '2026-12-25T00:00:00Z');
                 INSERT INTO launches(launch_id, host, cwd, wrapper_pid, wrapper_started_at,
                         created_at, session)
                     VALUES('launch', 'claude', '/work', 1, '2026-12-25T00:00:00Z',
                         '2026-12-25T00:00:00Z', 1);",
            )
            .unwrap();
            let mut later = Migrations::embedded().unwrap().0;
            later.push(Box::new(Next { sql }));

            let refused = stores.current_for(&Migrations(later)).err().unwrap();

            assert!(
                matches!(&refused, OpenError::Upgrade { source, .. } if expected(source)),
                "{refused:?}"
            );
            old.batch_execute("UPDATE sessions SET title = 'still written'")
                .unwrap();
            let mut left: Vec<_> = fs::read_dir(state.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .filter(|name| name.contains(".sqlite3") && !name.contains(".lock"))
                .collect();
            left.sort();
            assert_eq!(left, [StoreFile(store).name()]);
        }
    }
}
