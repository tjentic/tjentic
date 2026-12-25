//! Development builds: a `tj` that runs from the folder Cargo built it in. It keeps TJ's state,
//! settings and cache in folders of its own, and starts the clients on profiles of its own unless
//! their variables name others, so trying a build never reaches what the installed `tj` uses.

use std::{
    env,
    ffi::OsStr,
    iter,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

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

/// The folder Cargo built this process's program in, once it is known, since a build folder may be
/// cleaned while a program from it runs.
static BUILT_IN: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Whether this process runs from the folder Cargo built it in.
pub fn is_running() -> Result<bool, UnknownError> {
    Ok(built_in()?.is_some())
}

/// The folder Cargo built this process's program in, when it runs from there.
fn built_in() -> Result<Option<&'static Path>, UnknownError> {
    if let Some(folder) = BUILT_IN.get() {
        return Ok(folder.as_deref());
    }
    let program = program::installed()?;
    Ok(BUILT_IN.get_or_init(|| program.built_in()).as_deref())
}

/// A program's path.
#[ext(PathExt)]
impl Path {
    /// The folder the program is in, once any link to it is followed, when Cargo built it there.
    fn built_in(&self) -> Option<PathBuf> {
        let program = dunce::canonicalize(self).unwrap_or_else(|_| self.to_path_buf());
        let folder = program.parent()?;
        let built = !folder.ends_with(INSTALLED)
            && (folder.join(BUILD_LOCK).is_file() || folder.join(EXAMPLES).is_dir());
        built.then(|| folder.to_path_buf())
    }
}

/// A command that runs a client.
#[ext(CommandExt)]
pub(crate) impl Command {
    /// In a development build, run the client on the profiles that stand in for the user's own,
    /// with this build as the `tj` its session finds, before whatever `PATH` the command has. An
    /// installed `tj` changes nothing.
    fn on_own_profiles(&mut self) -> &mut Self {
        // `main` refuses to start where this can't be told.
        let (Ok(Some(own)), Ok(folders)) = (built_in(), Folders::from_environment()) else {
            return self;
        };
        for (variable, folder) in folders.development_profiles() {
            // Codex refuses a profile folder that doesn't exist, and names it.
            let _ = folder.create_private();
            self.env(variable, folder);
        }
        let path = self
            .get_envs()
            .find(|(name, _)| *name == "PATH")
            .and_then(|(_, path)| path.map(OsStr::to_os_string))
            .or_else(|| env::var_os("PATH"))
            .unwrap_or_default();
        let others = env::split_paths(&path).filter(|folder| folder != own);
        if let Ok(path) = env::join_paths(iter::once(own.to_path_buf()).chain(others)) {
            self.env("PATH", path);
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
        assert_eq!(built.join("tj").built_in(), None);
        fs::create_dir(built.join(EXAMPLES)).unwrap();
        assert_eq!(built.join("tj").built_in(), Some(built.clone()));
        fs::remove_dir(built.join(EXAMPLES)).unwrap();
        fs::write(built.join(BUILD_LOCK), "").unwrap();
        assert_eq!(built.join("tj").built_in(), Some(built.clone()));

        // Whatever else is put in an install's folder, its programs are installed.
        fs::write(installed.join(BUILD_LOCK), "").unwrap();
        fs::create_dir(installed.join(EXAMPLES)).unwrap();
        assert_eq!(installed.join("tj").built_in(), None);

        #[cfg(unix)]
        {
            fs::write(built.join("tj"), "").unwrap();
            let link = installed.join("linked");
            std::os::unix::fs::symlink(built.join("tj"), &link).unwrap();
            assert_eq!(link.built_in(), Some(fs::canonicalize(&built).unwrap()));
        }
    }
}
