use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl,
    upsert::excluded,
};

use thiserror::Error;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, StorageError, Store,
    schema::{copies, copy_files, loaded, marketplace},
};
use crate::domain::{
    forge::Oid,
    plugin::{
        Name, Pin, Revision,
        replica::{Contents, Digest, File, Generation},
    },
};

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

/// One recorded copy, as its row holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyRecord {
    /// Its number.
    pub generation: Generation,
    /// The revision it holds.
    pub revision: Revision,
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
    /// The holding process's ID.
    pub process: u32,
    /// When it started, in seconds since 1970, so a reused ID holds nothing.
    pub started: u64,
}

/// A stored value no domain type takes.
#[derive(Debug, Error)]
#[error("{0}")]
struct Malformed(&'static str);

type CopyRow = (Option<i64>, String, String, Option<String>, String);

fn record(row: CopyRow) -> Result<CopyRecord, ReadError> {
    let (generation, plugin, commit, codex_home, folder) = row;
    let generation = generation
        .and_then(|number| u64::try_from(number).ok())
        .ok_or_else(|| ReadError::invalid("generation", Malformed("no number")))
        .and_then(|number| {
            Generation::new(number).map_err(|e| ReadError::invalid("generation", e))
        })?;
    let plugin = Name::parse(&plugin).map_err(|e| ReadError::invalid("plugin", e))?;
    let pin = Pin::parse(&commit).map_err(|e| ReadError::invalid("revision", e))?;
    Ok(CopyRecord {
        generation,
        revision: Revision::new(plugin, pin),
        codex_home: codex_home.map(PathBuf::from),
        folder: PathBuf::from(folder),
    })
}

fn number(generation: Generation) -> Result<i64, StorageError> {
    Ok(i64::try_from(generation.get())?)
}

/// A path as the store holds it, which must be Unicode.
fn text(path: &Path) -> Result<&str, StorageError> {
    path.to_str()
        .ok_or_else(|| StorageError::Constraint(format!("{} isn't Unicode", path.display()).into()))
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

    /// Every recorded copy, oldest first.
    pub fn copies(&mut self) -> Result<Vec<CopyRecord>, ReadError> {
        copies::table
            .select((
                copies::generation,
                copies::plugin,
                copies::revision,
                copies::codex_home,
                copies::folder,
            ))
            .order_by(copies::generation)
            .load::<CopyRow>(&mut self.connection)?
            .into_iter()
            .map(record)
            .collect()
    }

    /// The newest copy of `revision` in `codex_home`'s cache, or in TJ's own folder for `None`.
    pub fn newest_copy(
        &mut self,
        revision: &Revision,
        codex_home: Option<&Path>,
    ) -> Result<Option<CopyRecord>, ReadError> {
        let query = copies::table
            .select((
                copies::generation,
                copies::plugin,
                copies::revision,
                copies::codex_home,
                copies::folder,
            ))
            .filter(copies::plugin.eq(revision.plugin().as_str()))
            .filter(copies::revision.eq(revision.pin().commit().as_str()))
            .order_by(copies::generation.desc())
            .into_boxed();
        let query = match codex_home {
            None => query.filter(copies::codex_home.is_null()),
            Some(home) => query.filter(copies::codex_home.eq(text(home)?.to_owned())),
        };
        query
            .first::<CopyRow>(&mut self.connection)
            .optional()?
            .map(record)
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

    /// Record a new copy of `revision` holding `contents`, in `codex_home`'s cache or in TJ's own
    /// folder for `None`, at the folder `folder` names for its generation, in one transaction.
    pub fn record_copy(
        &mut self,
        revision: &Revision,
        codex_home: Option<&Path>,
        contents: &Contents,
        folder: impl FnOnce(Generation) -> PathBuf,
        at: DateTime<Utc>,
    ) -> Result<CopyRecord, StorageError> {
        let home = codex_home.map(text).transpose()?;
        self.connection.write(StorageError::from, |tx| {
            // No folder is relative, so this can't be one; it is replaced before the commit.
            let placeholder = ":pending";
            let generation: i64 = diesel::insert_into(copies::table)
                .values((
                    copies::plugin.eq(revision.plugin().as_str()),
                    copies::revision.eq(revision.pin().commit().as_str()),
                    copies::codex_home.eq(home),
                    copies::folder.eq(placeholder),
                    copies::written_at.eq(at.stamp()),
                ))
                .returning(copies::generation.assume_not_null())
                .get_result(tx)?;
            let generation = u64::try_from(generation)
                .ok()
                .and_then(|number| Generation::new(number).ok())
                .ok_or_else(|| StorageError::Constraint("a generation out of range".into()))?;
            let folder = folder(generation);
            let copy = number(generation)?;
            diesel::update(copies::table.filter(copies::generation.eq(copy)))
                .set(copies::folder.eq(text(&folder)?))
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
            Ok(CopyRecord {
                generation,
                revision: revision.clone(),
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

    /// Record that the process `process`, started at `started`, holds each of `generations`, in
    /// one transaction.
    pub fn hold(
        &mut self,
        generations: &[Generation],
        process: u32,
        started: u64,
        at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        let started = i64::try_from(started)?;
        self.connection.write(StorageError::from, |tx| {
            for generation in generations {
                diesel::insert_into(loaded::table)
                    .values((
                        loaded::copy.eq(number(*generation)?),
                        loaded::process.eq(i64::from(process)),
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
                Ok(Hold {
                    generation,
                    process: u32::try_from(process)
                        .map_err(|e| ReadError::invalid("process", e))?,
                    started: u64::try_from(started)
                        .map_err(|e| ReadError::invalid("started", e))?,
                })
            })
            .collect()
    }

    /// Drop every hold of the process `process` started at `started`.
    pub fn release_holds(&mut self, process: u32, started: u64) -> Result<(), StorageError> {
        diesel::delete(
            loaded::table
                .filter(loaded::process.eq(i64::from(process)))
                .filter(loaded::started.eq(i64::try_from(started)?)),
        )
        .execute(&mut self.connection)?;
        Ok(())
    }
}
