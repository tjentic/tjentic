//! Where the running `tj` is installed.

use std::{
    io,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use thiserror::Error;

/// The system didn't say which program this process runs.
#[derive(Debug, Error)]
#[error("cannot find tj's own program")]
pub struct UnknownError(#[source] io::Error);

/// Where this process's program is installed, even once an update has replaced the file, which
/// Linux then names with " (deleted)".
pub fn installed() -> Result<PathBuf, UnknownError> {
    let program = std::env::current_exe().map_err(UnknownError)?;
    Ok(program.to_installed())
}

/// The program a process runs, as the system names it.
#[ext(PathExt)]
impl Path {
    /// The program as installed: Linux names the program a process runs with ` (deleted)`
    /// after it once an update replaced the file.
    fn to_installed(&self) -> PathBuf {
        self.to_str()
            .and_then(|path| path.strip_suffix(" (deleted)"))
            .map_or_else(|| self.to_path_buf(), PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_an_update_replaced_is_named_to_installed() {
        assert_eq!(
            Path::new("/home/u/.cargo/bin/tj (deleted)").to_installed(),
            PathBuf::from("/home/u/.cargo/bin/tj")
        );
        assert_eq!(
            Path::new("/home/u/.cargo/bin/tj").to_installed(),
            PathBuf::from("/home/u/.cargo/bin/tj")
        );
    }
}
