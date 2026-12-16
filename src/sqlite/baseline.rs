use std::fmt;

use diesel::{
    RunQueryDsl,
    dsl::{select, sql},
    migration::{Migration, MigrationSource, MigrationVersion},
    sql_types::{Bool, Text},
    sqlite::{Sqlite, SqliteConnection},
};
use diesel_migrations::{EmbeddedMigrations, embed_migrations};

use super::StorageError;

/// The migrations under `migrations/`: a baseline, then each change that must keep what stores
/// hold.
pub(super) const MIGRATIONS: EmbeddedMigrations = embed_migrations!();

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

/// How a database's schema compares with the one this build embeds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Fit {
    /// It holds exactly this build's migrations.
    Current,
    /// It holds nothing yet, or only some of this build's migrations, so the rest apply on top.
    Behind,
    /// It holds a baseline this build replaced, or tables no migration recorded, so it is reset.
    Older(Option<Version>),
    /// It holds a migration newer than any this build has, so this build refuses it.
    Newer(Version),
}

impl Fit {
    /// Compare the versions a database recorded, `applied`, with this build's `embedded` ones.
    /// `has_tables` says whether it holds any table, which a database with no record doesn't
    /// when it is new.
    pub(super) fn of(applied: &[Version], embedded: &[Version], has_tables: bool) -> Self {
        let newest = applied.iter().max();
        if let Some(newest) = newest
            && embedded.iter().max().is_none_or(|last| newest > last)
        {
            return Self::Newer(newest.clone());
        }
        if applied.iter().any(|version| !embedded.contains(version)) {
            return Self::Older(newest.cloned());
        }
        if applied.is_empty() && has_tables {
            return Self::Older(None);
        }
        if applied.len() == embedded.len() {
            Self::Current
        } else {
            Self::Behind
        }
    }

    /// Read how the database `connection` opens compares with this build. It only reads, so it
    /// may run while other processes have the store open.
    pub(super) fn read(connection: &mut SqliteConnection) -> Result<Self, StorageError> {
        let applied = applied(connection)?;
        let has_tables: bool = select(sql::<Bool>(
            "EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name NOT GLOB 'sqlite_*')",
        ))
        .get_result(connection)?;
        Ok(Self::of(&applied, &embedded()?, has_tables))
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

/// The versions of this build's migrations.
fn embedded() -> Result<Vec<Version>, StorageError> {
    let migrations: Vec<Box<dyn Migration<Sqlite>>> =
        MigrationSource::<Sqlite>::migrations(&MIGRATIONS).map_err(StorageError::Database)?;
    Ok(migrations
        .iter()
        .map(|migration| Version::from(&migration.name().version()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn versions(names: &[&str]) -> Vec<Version> {
        names
            .iter()
            .map(|name| Version((*name).to_owned()))
            .collect()
    }

    #[test]
    fn a_new_database_is_behind() {
        assert_eq!(Fit::of(&[], &versions(&["2"]), false), Fit::Behind);
    }

    #[test]
    fn the_same_migrations_are_current() {
        assert_eq!(
            Fit::of(&versions(&["1", "2"]), &versions(&["1", "2"]), true),
            Fit::Current
        );
    }

    #[test]
    fn a_stable_table_migrates_forward() {
        assert_eq!(
            Fit::of(&versions(&["1"]), &versions(&["1", "2"]), true),
            Fit::Behind
        );
    }

    #[test]
    fn a_replaced_baseline_is_older() {
        assert_eq!(
            Fit::of(&versions(&["1"]), &versions(&["2"]), true),
            Fit::Older(Some(Version("1".to_owned())))
        );
    }

    #[test]
    fn tables_with_no_record_are_older() {
        assert_eq!(Fit::of(&[], &versions(&["2"]), true), Fit::Older(None));
    }

    #[test]
    fn a_later_migration_is_newer() {
        assert_eq!(
            Fit::of(&versions(&["1", "3"]), &versions(&["1", "2"]), true),
            Fit::Newer(Version("3".to_owned()))
        );
    }
}
