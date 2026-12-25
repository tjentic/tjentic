//! Development builds: a `tj` that runs from the folder Cargo built it in. It keeps TJ's state,
//! settings and cache in folders of its own, and starts the clients on profiles of its own unless
//! their variables name others, so trying a build never reaches what the installed `tj` uses.

use std::{env, path::Path, process::Command};

use easy_ext::ext;

use crate::{
    folders::{Folders, PathExt as _},
    update::program::{self, UnknownError},
};

/// The folder `cargo install` puts every program in, under its root.
const INSTALLED: &str = "bin";

/// The file Cargo locks in each folder it builds programs into, but on a network drive.
const BUILD_LOCK: &str = ".cargo-lock";

/// The folder Cargo makes in each folder it builds programs into, for a package's examples.
const EXAMPLES: &str = "examples";

/// Whether this process runs from the folder Cargo built it in.
pub fn is_running() -> Result<bool, UnknownError> {
    Ok(program::installed()?.is_where_built())
}

/// A program's path.
#[ext(PathExt)]
impl Path {
    /// Whether the program is where Cargo built it, once any link to it is followed.
    fn is_where_built(&self) -> bool {
        let program = self.canonicalize().unwrap_or_else(|_| self.to_path_buf());
        program.parent().is_some_and(|folder| {
            !folder.ends_with(INSTALLED)
                && (folder.join(BUILD_LOCK).is_file() || folder.join(EXAMPLES).is_dir())
        })
    }
}

/// A command that runs a client.
#[ext(CommandExt)]
pub(crate) impl Command {
    /// In a development build, run the client on the profiles that stand in for the user's own,
    /// with this build as the `tj` its session finds. An installed `tj` changes nothing.
    fn on_own_profiles(&mut self) -> &mut Self {
        // `main` refuses to start where this can't be told.
        let Ok(folders) = Folders::from_environment() else {
            return self;
        };
        for (variable, folder) in folders.development_profiles() {
            // Codex refuses a profile folder that doesn't exist, and names it.
            let _ = folder.create_private();
            self.env(variable, folder);
        }
        if is_running().unwrap_or(false)
            && let Ok(program) = program::installed()
            && let Some(own) = program.parent()
        {
            let path = env::var_os("PATH").unwrap_or_default();
            let others = env::split_paths(&path).filter(|folder| folder != own);
            if let Ok(path) = env::join_paths([own.to_path_buf()].into_iter().chain(others)) {
                self.env("PATH", path);
            }
        }
        self
    }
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
        fs::write(installed.join("tj"), "").unwrap();

        // Cargo makes no lock in a build folder on a network drive.
        assert!(!built.join("tj").is_where_built());
        fs::create_dir(built.join(EXAMPLES)).unwrap();
        assert!(built.join("tj").is_where_built());
        fs::remove_dir(built.join(EXAMPLES)).unwrap();
        fs::write(built.join(BUILD_LOCK), "").unwrap();
        assert!(built.join("tj").is_where_built());

        // Whatever else is put in an install's folder, its programs are installed.
        fs::write(installed.join(BUILD_LOCK), "").unwrap();
        fs::create_dir(installed.join(EXAMPLES)).unwrap();
        assert!(!installed.join("tj").is_where_built());

        #[cfg(unix)]
        {
            fs::write(built.join("tj"), "").unwrap();
            let link = installed.join("linked");
            std::os::unix::fs::symlink(built.join("tj"), &link).unwrap();
            assert!(link.is_where_built());
        }
    }
}
