use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, Queryable,
    RunQueryDsl, Selectable, SelectableHelper, SqliteConnection, sqlite::Sqlite, upsert::excluded,
};

use thiserror::Error;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, StorageError, Store,
    rows::ProcessId,
    schema::{copies, copy_files, loaded, marketplaces},
};
use crate::domain::{
    forge::{Oid, Repository},
    plugin::{
        Name, Origin, Pin, Plugin, Revision, Source,
        replica::{Contents, Digest, File, Generation},
    },
    session::Wrapper,
};
use crate::folders::PathExt as _;

/// The marketplace as TJ last read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketplaceRead {
    /// The commit read.
    pub commit: Oid,
    /// GitHub's `ETag` for it, which a later request sends to be told nothing changed.
    pub etag: Option<String>,
    /// Its `.claude-plugin/marketplace.json`.
    pub manifest: String,
}

/// One copy as the store saved it: where its files came from and where they are, which
/// [`Replica`](crate::domain::plugin::replica::Replica) adds a marketplace name to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedCopy {
    /// Its number.
    pub generation: Generation,
    /// The revision it holds.
    pub revision: Revision,
    /// Where its files came from.
    pub source: Source,
    /// The Codex profile whose cache holds it, or `None` for TJ's own folder.
    pub codex_home: Option<PathBuf>,
    /// The plugin's folder.
    pub folder: PathBuf,
}

/// One process's hold on a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold {
    /// The copy held.
    pub generation: Generation,
    /// The holding process, by its ID and when it started, so a reused ID holds nothing.
    pub holder: Wrapper,
}

/// A stored value no domain type takes.
#[derive(Debug, Error)]
#[error("{0}")]
struct Malformed(&'static str);

/// A row of `copies`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = copies, check_for_backend(Sqlite))]
struct CopyRow {
    generation: Option<i64>,
    plugin: String,
    revision: String,
    repository: String,
    subfolder: Option<String>,
    codex_home: Option<String>,
    folder: String,
}

impl TryFrom<CopyRow> for SavedCopy {
    type Error = ReadError;

    fn try_from(row: CopyRow) -> Result<Self, Self::Error> {
        let generation = row
            .generation
            .and_then(|number| u64::try_from(number).ok())
            .ok_or_else(|| ReadError::invalid("generation", Malformed("no number")))
            .and_then(|number| {
                Generation::new(number).map_err(|e| ReadError::invalid("generation", e))
            })?;
        let plugin = Name::parse(&row.plugin).map_err(|e| ReadError::invalid("plugin", e))?;
        let pin = Pin::parse(&row.revision).map_err(|e| ReadError::invalid("revision", e))?;
        let repository =
            Repository::parse(&row.repository).map_err(|e| ReadError::invalid("repository", e))?;
        let source = match row.subfolder {
            None => Source::root(repository),
            Some(folder) => Source::folder(repository, &folder)
                .map_err(|e| ReadError::invalid("subfolder", e))?,
        };
        Ok(Self {
            generation,
            revision: Revision::new(plugin, pin),
            source,
            codex_home: row.codex_home.map(PathBuf::from),
            folder: PathBuf::from(row.folder),
        })
    }
}

fn number(generation: Generation) -> Result<i64, StorageError> {
    Ok(i64::try_from(generation.get())?)
}

impl Store {
    /// The marketplace `origin` as TJ last read it, if it ever has.
    pub fn marketplace(&mut self, origin: &Origin) -> Result<Option<MarketplaceRead>, ReadError> {
        let row: Option<(String, Option<String>, String)> = marketplaces::table
            .find((origin.repository().to_string(), origin.reference()))
            .select((
                marketplaces::revision,
                marketplaces::etag,
                marketplaces::manifest,
            ))
            .first(&mut self.connection)
            .optional()?;
        row.map(|(commit, etag, manifest)| {
            Ok(MarketplaceRead {
                commit: Oid::parse(&commit).map_err(|e| ReadError::invalid("revision", e))?,
                etag,
                manifest,
            })
        })
        .transpose()
    }

    /// Every marketplace as TJ last read it, at each branch, tag or commit, with its repository.
    pub fn marketplaces(&mut self) -> Result<Vec<(Repository, MarketplaceRead)>, ReadError> {
        let rows: Vec<(String, String, Option<String>, String)> = marketplaces::table
            .select((
                marketplaces::repository,
                marketplaces::revision,
                marketplaces::etag,
                marketplaces::manifest,
            ))
            .load(&mut self.connection)?;
        rows.into_iter()
            .map(|(repository, commit, etag, manifest)| {
                let repository = Repository::parse(&repository)
                    .map_err(|e| ReadError::invalid("repository", e))?;
                let commit = Oid::parse(&commit).map_err(|e| ReadError::invalid("revision", e))?;
                let read = MarketplaceRead {
                    commit,
                    etag,
                    manifest,
                };
                Ok((repository, read))
            })
            .collect()
    }

    /// Keep `read` as the marketplace `origin`, as TJ read it last, at `at`.
    pub fn record_marketplace(
        &mut self,
        origin: &Origin,
        read: &MarketplaceRead,
        at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        diesel::insert_into(marketplaces::table)
            .values((
                marketplaces::repository.eq(origin.repository().to_string()),
                marketplaces::reference.eq(origin.reference()),
                marketplaces::revision.eq(read.commit.as_str()),
                marketplaces::etag.eq(read.etag.as_deref()),
                marketplaces::manifest.eq(&read.manifest),
                marketplaces::read_at.eq(at.stamp()),
            ))
            .on_conflict((marketplaces::repository, marketplaces::reference))
            .do_update()
            .set((
                marketplaces::revision.eq(excluded(marketplaces::revision)),
                marketplaces::etag.eq(excluded(marketplaces::etag)),
                marketplaces::manifest.eq(excluded(marketplaces::manifest)),
                marketplaces::read_at.eq(excluded(marketplaces::read_at)),
            ))
            .execute(&mut self.connection)?;
        Ok(())
    }

    /// Every saved copy, oldest first.
    pub fn copies(&mut self) -> Result<Vec<SavedCopy>, ReadError> {
        copies::table
            .select(CopyRow::as_select())
            .order_by(copies::generation)
            .load(&mut self.connection)?
            .into_iter()
            .map(SavedCopy::try_from)
            .collect()
    }

    /// The newest copy of `revision` from `source` in `codex_home`'s cache, or in TJ's own
    /// folder for `None`.
    pub fn newest_copy(
        &mut self,
        revision: &Revision,
        source: &Source,
        codex_home: Option<&Path>,
    ) -> Result<Option<SavedCopy>, ReadError> {
        let query = copies::table
            .select(CopyRow::as_select())
            .filter(copies::plugin.eq(revision.plugin().as_str()))
            .filter(copies::revision.eq(revision.pin().commit().as_str()))
            .filter(copies::repository.eq(source.repository().to_string()))
            .filter(copies::linked.eq(true))
            .order_by(copies::generation.desc())
            .into_boxed();
        let query = match source.subfolder() {
            None => query.filter(copies::subfolder.is_null()),
            Some(folder) => query.filter(copies::subfolder.eq(folder.to_owned())),
        };
        let query = match codex_home {
            None => query.filter(copies::codex_home.is_null()),
            Some(home) => query.filter(
                copies::codex_home.eq(home
                    .text()
                    .map_err(|error| StorageError::Constraint(error.into()))?
                    .to_owned()),
            ),
        };
        query
            .first::<CopyRow>(&mut self.connection)
            .optional()?
            .map(SavedCopy::try_from)
            .transpose()
    }

    /// What the copy numbered `generation` should hold.
    pub fn contents(&mut self, generation: Generation) -> Result<Contents, ReadError> {
        let rows: Vec<(String, Vec<u8>, bool)> = copy_files::table
            .select((copy_files::path, copy_files::digest, copy_files::executable))
            .filter(copy_files::copy.eq(number(generation)?))
            .load(&mut self.connection)?;
        let mut contents = Contents::default();
        for (path, digest, executable) in rows {
            let digest = <[u8; 32]>::try_from(digest)
                .map_err(|_| ReadError::invalid("digest", Malformed("not 32 bytes")))?;
            contents.insert(path, File::new(Digest::new(digest), executable));
        }
        Ok(contents)
    }

    /// Record a new copy of `plugin` at its pin, from its source, holding `contents`, in
    /// `codex_home`'s cache or in TJ's own folder for `None`, at the folder `folder` names for
    /// its generation, in one transaction. Its generation is above `above`, the highest a folder in its place
    /// already has.
    pub fn record_copy(
        &mut self,
        plugin: &Plugin,
        codex_home: Option<&Path>,
        contents: &Contents,
        above: u64,
        folder: impl FnOnce(Generation) -> PathBuf,
        at: DateTime<Utc>,
    ) -> Result<SavedCopy, StorageError> {
        let home = codex_home
            .map(|home| {
                home.text()
                    .map_err(|error| StorageError::Constraint(error.into()))
            })
            .transpose()?;
        let revision = plugin.revision();
        let source = plugin.source();
        let repository = source.repository().to_string();
        let above = i64::try_from(above)
            .map_err(|_| StorageError::Constraint("a generation out of range".into()))?;
        self.connection.write(StorageError::from, |tx| {
            // No folder is relative, so this can't be one; it is replaced before the commit.
            let placeholder = ":pending";
            let insert = |tx: &mut SqliteConnection, generation: Option<i64>| {
                diesel::insert_into(copies::table)
                    .values((
                        copies::generation.eq(generation),
                        copies::plugin.eq(revision.plugin().as_str()),
                        copies::revision.eq(revision.pin().commit().as_str()),
                        copies::repository.eq(&repository),
                        copies::subfolder.eq(source.subfolder()),
                        copies::codex_home.eq(home),
                        copies::folder.eq(placeholder),
                        copies::written_at.eq(at.stamp()),
                        copies::linked.eq(true),
                    ))
                    .returning(copies::generation.assume_not_null())
                    .get_result::<i64>(tx)
            };
            let mut generation = insert(tx, None)?;
            // A reset starts the numbers again, so one a folder still has is passed over. The
            // explicit number moves `SQLite`'s own sequence past it too.
            if generation <= above {
                diesel::delete(copies::table.filter(copies::generation.eq(generation)))
                    .execute(tx)?;
                generation = insert(tx, Some(above + 1))?;
            }
            let generation = u64::try_from(generation)
                .ok()
                .and_then(|number| Generation::new(number).ok())
                .ok_or_else(|| StorageError::Constraint("a generation out of range".into()))?;
            let folder = folder(generation);
            let copy = number(generation)?;
            diesel::update(copies::table.filter(copies::generation.eq(copy)))
                .set(
                    copies::folder.eq(folder
                        .text()
                        .map_err(|error| StorageError::Constraint(error.into()))?),
                )
                .execute(tx)?;
            let rows: Vec<_> = contents
                .files()
                .map(|(path, file)| {
                    (
                        copy_files::copy.eq(copy),
                        copy_files::path.eq(path),
                        copy_files::digest.eq(file.digest().as_bytes().as_slice()),
                        copy_files::executable.eq(file.executable()),
                    )
                })
                .collect();
            for chunk in rows.chunks(200) {
                diesel::insert_into(copy_files::table)
                    .values(chunk)
                    .execute(tx)?;
            }
            Ok(SavedCopy {
                generation,
                revision: revision.clone(),
                source: source.clone(),
                codex_home: codex_home.map(Path::to_path_buf),
                folder,
            })
        })
    }

    /// Forget the copy numbered `generation`, its files and any hold on it.
    pub fn forget_copy(&mut self, generation: Generation) -> Result<(), StorageError> {
        let generation = number(generation)?;
        self.connection.write(StorageError::from, |tx| {
            diesel::delete(loaded::table.filter(loaded::copy.eq(generation))).execute(tx)?;
            diesel::delete(copies::table.filter(copies::generation.eq(generation))).execute(tx)?;
            Ok(())
        })
    }

    /// Record that `holder` holds each of `generations`, in one transaction.
    pub fn hold(
        &mut self,
        generations: &[Generation],
        holder: Wrapper,
        at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        let started = holder.started_at().timestamp();
        self.connection.write(StorageError::from, |tx| {
            for generation in generations {
                diesel::insert_into(loaded::table)
                    .values((
                        loaded::copy.eq(number(*generation)?),
                        loaded::process.eq(i64::from(holder.pid())),
                        loaded::started.eq(started),
                        loaded::held_at.eq(at.stamp()),
                    ))
                    .on_conflict_do_nothing()
                    .execute(tx)?;
            }
            Ok(())
        })
    }

    /// Every hold.
    pub fn holds(&mut self) -> Result<Vec<Hold>, ReadError> {
        loaded::table
            .select((loaded::copy, loaded::process, loaded::started))
            .load::<(i64, i64, i64)>(&mut self.connection)?
            .into_iter()
            .map(|(copy, process, started)| {
                let generation = u64::try_from(copy)
                    .ok()
                    .and_then(|number| Generation::new(number).ok())
                    .ok_or_else(|| ReadError::invalid("copy", Malformed("not a generation")))?;
                let process = ProcessId(process).get("process")?;
                let started = DateTime::from_timestamp(started, 0)
                    .ok_or_else(|| ReadError::invalid("started", Malformed("not a time")))?;
                Ok(Hold {
                    generation,
                    holder: Wrapper::new(process, started),
                })
            })
            .collect()
    }

    /// Drop every hold of `holder`.
    pub fn release_holds(&mut self, holder: Wrapper) -> Result<(), StorageError> {
        diesel::delete(
            loaded::table
                .filter(loaded::process.eq(i64::from(holder.pid())))
                .filter(loaded::started.eq(holder.started_at().timestamp())),
        )
        .execute(&mut self.connection)?;
        Ok(())
    }
}
