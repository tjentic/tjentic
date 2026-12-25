//! Development builds: a `tj` that runs from the folder Cargo built it in. It keeps TJ's state,
//! settings and cache in folders of its own, and starts the clients on profiles of its own unless
//! their variables name others, so trying a build never reaches what the installed `tj` uses.

use std::{io, path::Path, path::PathBuf, process::ExitCode};

use easy_ext::ext;
use thiserror::Error;

use crate::{
    folders::{Folders, PathExt as _},
    update::program::{self, RestartError, UnknownError},
};

/// The file Cargo locks in each folder it builds programs into. `cargo install` moves the program
/// out to its root's `bin`, without this file, so no installed `tj` has it beside it.
const BUILD_LOCK: &str = ".cargo-lock";

/// Whether this process runs from the folder Cargo built it in.
pub fn is_running() -> bool {
    program::installed().is_ok_and(|program| program.is_where_built())
}

/// A program's path.
#[ext(PathExt)]
impl Path {
    /// Whether the program is where Cargo built it, once any link to it is followed.
    fn is_where_built(&self) -> bool {
        self.canonicalize()
            .unwrap_or_else(|_| self.to_path_buf())
            .with_file_name(BUILD_LOCK)
            .is_file()
    }
}

/// The command couldn't be run again on a development build's own profiles.
#[derive(Debug, Error)]
pub enum ProfileError {
    /// A profile's folder couldn't be made.
    #[error("can't make the development build's profile folder {}", .0.display())]
    Create(PathBuf, #[source] io::Error),
    /// The system didn't say which program this process runs.
    #[error(transparent)]
    Program(#[from] UnknownError),
    /// The program couldn't be run.
    #[error(transparent)]
    Restart(#[from] RestartError),
}

/// Run this command again with the profiles that only a development build uses in its environment,
/// which every client it starts then inherits. Returns `None` when there is nothing to add: an
/// installed `tj`, or both clients' variables are set.
pub fn on_own_profiles(folders: &Folders) -> Result<Option<ExitCode>, ProfileError> {
    let profiles = folders.development_profiles();
    if profiles.is_empty() {
        return Ok(None);
    }
    for (_, folder) in profiles {
        // Codex refuses a profile folder that doesn't exist.
        folder
            .create_private()
            .map_err(|error| ProfileError::Create(folder.clone(), error))?;
    }
    Ok(Some(program::restart(&program::installed()?, profiles)?))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn only_a_program_in_cargo_s_build_folder_is_where_it_was_built() {
        let root = tempfile::tempdir().unwrap();
        let built = root.path().join("target").join("release");
        // An install root may be anywhere, even under a build folder.
        let installed = built.join("root").join("bin");
        fs::create_dir_all(&installed).unwrap();
        fs::write(built.join(BUILD_LOCK), "").unwrap();
        fs::write(installed.join("tj"), "").unwrap();

        assert!(!installed.join("tj").is_where_built());
        // Cargo may be replacing the program while the old one runs.
        assert!(built.join("tj").is_where_built());

        #[cfg(unix)]
        {
            fs::write(built.join("tj"), "").unwrap();
            let link = installed.join("linked");
            std::os::unix::fs::symlink(built.join("tj"), &link).unwrap();
            assert!(link.is_where_built());
        }
    }
}
