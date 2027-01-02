//! What a call ships: the files of each branch it pushes or has reviewed that no record covers. The
//! hook asks the `[gates.skills.unchecked]` gate what its agent lacks of their skills, and records
//! what it held once the call goes ahead.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use thiserror::Error;

use super::{
    Launch,
    call::PathExt as _,
    kept::{Answered, KeptError, PathExt as _},
};
use crate::{
    domain::standards::{content::Content, step::Written},
    gates::{
        Mode, ModeError, Settings,
        skills::unchecked::{
            self, Applied, Unchecked,
            records::{RecordError, Records},
            shipping::Unready,
        },
    },
    skills::Selected,
    worktree::{AheadError, DiscoverError},
};

/// What a call ships can't be told or recorded, so what it ships has no record.
#[derive(Debug, Error)]
pub(super) enum ShipError {
    #[error("TJ can't tell which repository {} ships from", .folder.display())]
    Repository {
        folder: PathBuf,
        #[source]
        source: DiscoverError,
    },
    #[error("TJ can't tell which files {} ships", .folder.display())]
    Ahead {
        folder: PathBuf,
        #[source]
        source: AheadError,
    },
    #[error("TJ can't tell whether files may ship unchecked")]
    Gate(#[source] ModeError),
    #[error(transparent)]
    Answered(#[from] KeptError),
    #[error("TJ can't record which skills the agent held when it shipped its files")]
    Record(#[source] RecordError),
}

/// The files one checkout ships that no agent holding their skills is recorded as having checked.
pub(super) struct Shipment {
    /// The checkout's root.
    root: PathBuf,
    /// How its repository sets the gate.
    mode: Mode,
    files: Vec<Content>,
    written: Vec<Written>,
}

impl Shipment {
    /// Those of each checkout that holds one of `folders`, once each. What can't be told adds to
    /// `failures`.
    pub(super) fn of(
        folders: &[PathBuf],
        launch: &Launch,
        records: &Records,
        failures: &mut Vec<ShipError>,
    ) -> Vec<Self> {
        let mut roots = BTreeSet::new();
        let mut shipments = Vec::new();
        for folder in folders {
            match Self::from(folder, launch, records, &mut roots, failures) {
                Ok(shipment) => shipments.extend(shipment),
                Err(error) => failures.push(error),
            }
        }
        shipments
    }

    fn from(
        folder: &Path,
        launch: &Launch,
        records: &Records,
        roots: &mut BTreeSet<PathBuf>,
        failures: &mut Vec<ShipError>,
    ) -> Result<Option<Self>, ShipError> {
        let worktree = folder.worktree().map_err(|source| ShipError::Repository {
            folder: folder.to_path_buf(),
            source,
        })?;
        let Some(worktree) = worktree else {
            return Ok(None);
        };
        if !roots.insert(worktree.root().to_path_buf()) {
            return Ok(None);
        }
        let settings = Settings::read(&worktree);
        let mode = settings
            .as_ref()
            .map_or(Mode::Warn, |settings| settings.unchecked_skills());
        if mode == Mode::Off {
            return Ok(None);
        }
        let ahead = worktree
            .ahead(|path| launch.skills.asks_for_text(path))
            .map_err(|source| ShipError::Ahead {
                folder: folder.to_path_buf(),
                source,
            })?;
        // Before anything that could be wrong, so that the gate can always be turned down.
        if let Some((base, head)) = &ahead.range
            && unchecked::only_sets_itself(&worktree, &ahead.paths, base, head)
        {
            return Ok(None);
        }
        if let Err(error) = settings {
            failures.push(ShipError::Gate(ModeError::Settings(error)));
        }
        let unchecked = Unchecked::find(launch.applied(), &ahead.contents, |file| {
            records.shipments(file)
        });
        Ok(unchecked.map(|unchecked| {
            let files: Vec<Content> = unchecked.contents().cloned().collect();
            Self {
                root: worktree.root().to_path_buf(),
                mode,
                written: files.iter().map(|file| file.written().clone()).collect(),
                files,
            }
        }))
    }

    /// How its repository sets the gate.
    pub(super) fn mode(&self) -> Mode {
        self.mode
    }

    /// What the agent lacks to ship them, `None` when it lacks nothing: of `lacking`, the launch's
    /// skills it hasn't read, those the files need, and each file it hasn't `answered` for.
    pub(super) fn unready<'a>(
        &'a self,
        applied: Applied<'_>,
        lacking: &'a Selected,
        answered: &Answered,
    ) -> Option<Unready<'a>> {
        Unready::find(&self.files, &self.written, applied, lacking, |file| {
            self.is_answered(file, answered)
        })
    }

    /// Where `file` is.
    pub(super) fn path(&self, file: &Content) -> PathBuf {
        self.root.join(file.path())
    }

    /// A mark for `file` as it is now, apart from what it may become.
    pub(super) fn mark(&self, file: &Content) -> String {
        self.version(file).key()
    }

    fn version(&self, file: &Content) -> PathBuf {
        self.path(file).join(file.blob().as_str())
    }

    fn is_answered(&self, file: &Content, answered: &Answered) -> bool {
        answered.holds(&self.path(file)) || answered.holds(&self.version(file))
    }

    /// Record in `records` that an agent that read the skills `read`, and those of `applied` that are
    /// always on, ships each of the files it has `answered` for.
    pub(super) fn record(
        &self,
        applied: Applied<'_>,
        read: &BTreeSet<String>,
        answered: &Answered,
        records: &Records,
    ) -> Result<(), ShipError> {
        let held = read.union(applied.always_on).cloned().collect();
        let (mut kept, mut gone, mut shipped) = (Vec::new(), Vec::new(), Vec::new());
        for file in &self.files {
            if !self.is_answered(file, answered) {
                continue;
            }
            gone.push(self.path(file));
            // While it lacks a skill, it answers for the file as it is, to ship that again with it.
            if applied.needed(file).is_subset(&held) {
                gone.push(self.version(file));
            } else {
                kept.push(self.version(file));
            }
            shipped.push(file.clone());
        }
        records.add(&shipped, &held).map_err(ShipError::Record)?;
        Ok(answered.change(&kept, &gone)?)
    }
}
