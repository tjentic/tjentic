//! Claude Code's part.

use std::{path::Path, process::ExitCode};

use super::{Driver, KNOWN, PROFILE, settings::Settings, watch::Monitor};
use crate::{
    agents::{
        notices::Transport,
        part::{Cause, From, Part},
        prepare::{self, OpenError, Opening},
    },
    domain::{
        agent::Known,
        lane::{Lane, Setting},
        review::ports::Passes,
    },
    folders::{Folders, UnknownError},
    history::{
        History, ProfileError, Record, Screens,
        claude::{Open, Profile},
    },
    notes::{self, Kept, KeptError},
    plugins,
    processes::Table,
    project::selection::SettingsFile,
    review::{Pass, claude::Claude as Reviewer},
    update::program,
};

/// Claude Code, as TJ drives it.
pub struct Claude;

impl Part for Claude {
    fn known(&self) -> &Known {
        &KNOWN
    }

    fn open(&self, opening: Opening, from: From<'_>) -> Result<ExitCode, OpenError> {
        let make = |_| -> Result<_, Cause> {
            let settings = Settings::read(from.folders.config()?)?;
            Ok(Driver::locate(
                &program::installed()?,
                from.folders.profile(PROFILE)?,
                from.folders.cache()?,
            )?
            .with_permission_mode(settings.permission_mode))
        };
        prepare::open(self, make, opening, from)
    }

    fn plugin_settings(&self) -> Option<&'static SettingsFile> {
        Some(&plugins::claude::SETTINGS)
    }

    fn kept_notes(&self, folders: &Folders, root: &Path) -> Result<Option<Kept>, KeptError> {
        notes::claude::kept(folders.profile(PROFILE)?, root).map(Some)
    }

    fn transport(&self) -> &dyn Transport {
        &Monitor
    }

    fn history(&self, folders: &Folders) -> Result<Option<Box<dyn History>>, ProfileError> {
        let profile = folders.profile(PROFILE)?;
        Ok(Some(Box::new(Profile::new(profile.to_path_buf()))))
    }

    fn record(&self, folders: &Folders) -> Result<Option<Box<dyn Record>>, UnknownError> {
        let profile = folders.profile(PROFILE)?;
        Ok(Some(Box::new(Profile::new(profile.to_path_buf()))))
    }

    fn screens(&self, folders: &Folders) -> Box<dyn Screens> {
        Box::new(Open(folders.profile(PROFILE).ok().and_then(|profile| {
            Profile::new(profile.to_path_buf()).open(&Table).ok()
        })))
    }

    fn reviews(&self) -> Result<(), &'static str> {
        Ok(())
    }

    fn passes(&self, pass: Pass, setting: &Setting, lane: Lane) -> Result<Box<dyn Passes>, Cause> {
        let (model, effort) = (setting.model().clone(), setting.effort().clone());
        Ok(Box::new(Reviewer::new(pass, model, effort, lane)?))
    }
}
