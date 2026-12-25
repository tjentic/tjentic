//! Where the running `tj` is installed.

use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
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

/// The command couldn't be run again.
#[derive(Debug, Error)]
#[error("can't start {} again", .program.display())]
pub struct RestartError {
    program: PathBuf,
    source: io::Error,
}

/// Run `program` with this command's arguments and `variables` added to its environment, in place
/// of this process, or on Windows as a child whose exit code this passes on.
pub fn restart(
    program: &Path,
    variables: &[(&'static str, PathBuf)],
) -> Result<ExitCode, RestartError> {
    let failed = |source| RestartError {
        program: program.to_path_buf(),
        source,
    };
    let mut command = Command::new(program);
    command
        .args(std::env::args_os().skip(1))
        .envs(variables.iter().map(|(name, value)| (name, value)));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(failed(command.exec()))
    }
    #[cfg(not(unix))]
    {
        let status = command.status().map_err(failed)?;
        Ok(status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .map_or(ExitCode::FAILURE, ExitCode::from))
    }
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
