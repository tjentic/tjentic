use std::fmt::{self, Write as _};

use diesel::{
    RunQueryDsl,
    dsl::{select, sql},
    migration::{Migration, MigrationSource, MigrationVersion},
    sql_types::{Bool, Text},
    sqlite::{Sqlite, SqliteConnection},
};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use sha2::{Digest as _, Sha256};
use thiserror::Error;

use super::StorageError;

/// The migrations under `migrations/`.
const EMBEDDED: EmbeddedMigrations = embed_migrations!();

/// How many bytes of the digest of a build's migrations name its store.
const DIGEST: usize = 4;

/// What a sealed store records as its last version, around the name of the store that replaced
/// it. It sorts after every date, so an older build refuses the store as newer.
const MOVED: (&str, &str) = ("moved to ", " (restart this session)");

/// A migration's version, as Diesel records it once applied.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Version(String);

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&MigrationVersion<'_>> for Version {
    fn from(version: &MigrationVersion<'_>) -> Self {
        Self(version.to_string())
    }
}

impl Version {
    /// What a store sealed for the store file `successor` records.
    pub(super) fn moved_to(successor: &str) -> Self {
        Self(format!("{}{successor}{}", MOVED.0, MOVED.1))
    }

    /// The store file that replaced the store recording this, if it is a seal.
    pub(super) fn successor(&self) -> Option<&str> {
        self.0.strip_prefix(MOVED.0)?.strip_suffix(MOVED.1)
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

/// A migration that failed, which left the database as the one before it did.
#[derive(Debug, Error)]
#[error("migration {version} failed")]
pub struct MigrateError {
    /// The migration, or the schema it starts from.
    pub(super) version: Version,
    /// Why.
    pub(super) source: StorageError,
}

/// A build's migrations, in the order they run.
pub(super) struct Migrations(pub(super) Vec<Box<dyn Migration<Sqlite>>>);

impl Migrations {
    /// The migrations this build embeds.
    pub(super) fn embedded() -> Result<Self, StorageError> {
        Self::from_source(&EMBEDDED)
    }

    pub(super) fn from_source(source: &impl MigrationSource<Sqlite>) -> Result<Self, StorageError> {
        let mut migrations = source.migrations().map_err(StorageError::Database)?;
        migrations.sort_by_key(|migration| migration.name().version().as_owned());
        Ok(Self(migrations))
    }

    /// Their versions, oldest first.
    pub(super) fn versions(&self) -> Vec<Version> {
        self.0
            .iter()
            .map(|migration| Version::from(&migration.name().version()))
            .collect()
    }

    /// The name of the store these migrations build: the newest version, and a digest of every
    /// version, so two builds share a store only when their whole lists match.
    pub(super) fn store_name(&self) -> String {
        let versions = self.versions();
        let mut digest = Sha256::new();
        for version in &versions {
            digest.update(version.as_str());
            digest.update("\n");
        }
        let newest = versions.last().map_or("0", Version::as_str);
        let mut name = format!("store-{newest}-");
        for byte in &digest.finalize()[..DIGEST] {
            write!(name, "{byte:02x}").expect("writing to a string cannot fail");
        }
        name.push_str(".sqlite3");
        name
    }

    /// The newest of `applied` that isn't among these migrations.
    pub(super) fn lacking<'a>(&self, applied: &'a [Version]) -> Option<&'a Version> {
        let versions = self.versions();
        applied
            .iter()
            .filter(|version| !versions.contains(version))
            .max()
    }

    /// Run each of these migrations that the database `connection` opens hasn't had, in order.
    pub(super) fn apply(&self, connection: &mut SqliteConnection) -> Result<(), MigrateError> {
        for migration in &self.0 {
            let version = Version::from(&migration.name().version());
            let failed = |source| MigrateError {
                version: version.clone(),
                source,
            };
            if applied(connection).map_err(failed)?.contains(&version) {
                continue;
            }
            // Diesel makes its record of migrations as it first looks for one.
            MigrationHarness::<Sqlite>::applied_migrations(connection)
                .and_then(|_| connection.run_migration(migration))
                .map_err(|error| failed(StorageError::Database(error)))?;
        }
        Ok(())
    }
}

/// The versions of the migrations the database `connection` opens has recorded, newest first.
/// Diesel's own reader would create its record first when there is none, which is a write, and
/// this only reads.
pub(super) fn applied(connection: &mut SqliteConnection) -> Result<Vec<Version>, StorageError> {
    let recorded: bool = select(sql::<Bool>(
        "EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' \
         AND name = '__diesel_schema_migrations')",
    ))
    .get_result(connection)?;
    if !recorded {
        return Ok(Vec::new());
    }
    Ok(
        sql::<Text>("SELECT version FROM __diesel_schema_migrations ORDER BY version DESC")
            .load::<String>(connection)?
            .into_iter()
            .map(Version)
            .collect(),
    )
}
