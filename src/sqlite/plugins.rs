use std::path::PathBuf;

use chrono::{DateTime, Utc};
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, Queryable,
    RunQueryDsl, Selectable, SelectableHelper, SqliteConnection, sqlite::Sqlite, upsert::excluded,
};
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, StorageError, Store,
    rows::ProcessId,
    schema::{copies, copy_files, loaded, marketplace},
};
use crate::domain::{
    agent::Agent,
    forge::{Oid, Repository},
    plugin::{
        Name, Pin, Plugin, Revision, Source,
        replica::{Contents, Digest, File, Generation, Place},
    },
    session::{Launch, Wrapper},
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
    /// Which folder of plugins it is in.
    pub place: Place,
    /// The plugin's folder.
    pub folder: PathBuf,
}

/// One process's hold on a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold {
    /// The copy held.
    pub generation: Generation,
    /// Who holds it.
    pub holder: Holder,
}

/// Who holds copies: a conversation, in the process that keeps it open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder {
    /// The process, by its ID and when it started, so a reused ID holds nothing.
    pub process: Wrapper,
    /// The conversation's launch in that process, which may keep several open. A process that
    /// opens none, such as a review's, gives an ID of its own.
    pub launch: TypedUuid<Launch>,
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
    host: Option<String>,
    profile: Option<String>,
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
        // The table's check holds both or neither.
        let place = match (row.host, row.profile) {
            (Some(host), Some(profile)) => Place::Profile {
                agent: Agent::parse(&host).map_err(|e| ReadError::invalid("host", e))?,
                folder: PathBuf::from(profile),
            },
            _ => Place::Own,
        };
        Ok(Self {
            generation,
            revision: Revision::new(plugin, pin),
            source,
            place,
            folder: PathBuf::from(row.folder),
        })
    }
}

fn number(generation: Generation) -> Result<i64, StorageError> {
    Ok(i64::try_from(generation.get())?)
}

impl Store {
    /// The marketplace as TJ last read it, if it ever has.
    pub fn marketplace(&mut self) -> Result<Option<MarketplaceRead>, ReadError> {
        let row: Option<(String, Option<String>, String)> = marketplace::table
            .select((
                marketplace::revision,
                marketplace::etag,
                marketplace::manifest,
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

    /// Keep `read` as the marketplace TJ read last, at `at`.
    pub fn record_marketplace(
        &mut self,
        read: &MarketplaceRead,
        at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        diesel::insert_into(marketplace::table)
            .values((
                marketplace::id.eq(1),
                marketplace::revision.eq(read.commit.as_str()),
                marketplace::etag.eq(read.etag.as_deref()),
                marketplace::manifest.eq(&read.manifest),
                marketplace::read_at.eq(at.stamp()),
            ))
            .on_conflict(marketplace::id)
            .do_update()
            .set((
                marketplace::revision.eq(excluded(marketplace::revision)),
                marketplace::etag.eq(excluded(marketplace::etag)),
                marketplace::manifest.eq(excluded(marketplace::manifest)),
                marketplace::read_at.eq(excluded(marketplace::read_at)),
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

    /// The newest copy of `revision` from `source` at `place`.
    pub fn newest_copy(
        &mut self,
        revision: &Revision,
        source: &Source,
        place: &Place,
    ) -> Result<Option<SavedCopy>, ReadError> {
        let query = copies::table
            .select(CopyRow::as_select())
            .filter(copies::plugin.eq(revision.plugin().as_str()))
            .filter(copies::revision.eq(revision.pin().commit().as_str()))
            .filter(copies::repository.eq(source.repository().to_string()))
            .order_by(copies::generation.desc())
            .into_boxed();
        let query = match source.subfolder() {
            None => query.filter(copies::subfolder.is_null()),
            Some(folder) => query.filter(copies::subfolder.eq(folder.to_owned())),
        };
        let query = match place.profile() {
            None => query.filter(copies::profile.is_null()),
            Some((agent, folder)) => query.filter(copies::host.eq(agent.to_string())).filter(
                copies::profile.eq(folder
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

    /// Record a new copy of `plugin` at its pin, from its source, holding `contents`, at
    /// `place`, in the folder `folder` names for
    /// its generation, in one transaction. Its generation is above `above`, the highest a folder in its place
    /// already has.
    pub fn record_copy(
        &mut self,
        plugin: &Plugin,
        place: &Place,
        contents: &Contents,
        above: u64,
        folder: impl FnOnce(Generation) -> PathBuf,
        at: DateTime<Utc>,
    ) -> Result<SavedCopy, StorageError> {
        let host = place.profile().map(|(agent, _)| agent.as_str());
        let profile = place
            .profile()
            .map(|(_, home)| {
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
                        copies::host.eq(host),
                        copies::profile.eq(profile),
                        copies::folder.eq(placeholder),
                        copies::written_at.eq(at.stamp()),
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
                place: place.clone(),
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
        holder: Holder,
        at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        let started = holder.process.started_at().timestamp();
        let launch = holder.launch.to_string();
        self.connection.write(StorageError::from, |tx| {
            for generation in generations {
                diesel::insert_into(loaded::table)
                    .values((
                        loaded::copy.eq(number(*generation)?),
                        loaded::process.eq(i64::from(holder.process.pid())),
                        loaded::started.eq(started),
                        loaded::launch.eq(&launch),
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
            .select((
                loaded::copy,
                loaded::process,
                loaded::started,
                loaded::launch,
            ))
            .load::<(i64, i64, i64, String)>(&mut self.connection)?
            .into_iter()
            .map(|(copy, process, started, launch)| {
                let generation = u64::try_from(copy)
                    .ok()
                    .and_then(|number| Generation::new(number).ok())
                    .ok_or_else(|| ReadError::invalid("copy", Malformed("not a generation")))?;
                let process = ProcessId(process).get("process")?;
                let started = DateTime::from_timestamp(started, 0)
                    .ok_or_else(|| ReadError::invalid("started", Malformed("not a time")))?;
                Ok(Hold {
                    generation,
                    holder: Holder {
                        process: Wrapper::new(process, started),
                        launch: launch
                            .parse()
                            .map_err(|e| ReadError::invalid("launch", e))?,
                    },
                })
            })
            .collect()
    }

    /// Drop every hold of the process `holder`, whichever conversations it kept open.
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
