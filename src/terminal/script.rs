use std::{
    ffi::OsString,
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use easy_ext::ext;
use thiserror::Error;
use uuid::Uuid;

use crate::folders::PathExt as _;

/// The scripts' extension, by which macOS and Windows choose what runs a file.
const EXTENSION: &str = if cfg!(windows) { "cmd" } else { "command" };

/// How long a script stays, for a terminal slow to read it.
const KEPT: Duration = Duration::from_hours(24);

/// A script that runs a tab's command, so that every terminal need only run one file: it sets
/// the tab's variables and title itself, and waits at the end so the last words can be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script(PathBuf);

/// The script couldn't be written.
#[derive(Debug, Error)]
#[error("cannot write the recipient's script {}", .path.display())]
pub struct WriteError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

impl Script {
    /// The script already at `path`.
    #[cfg(test)]
    pub(super) fn at(path: PathBuf) -> Self {
        Self(path)
    }

    /// Write the script that runs `command` in a tab titled `title` with the variables
    /// `environment`, under a new name in `folder`, and remove the old ones there.
    pub fn write(
        folder: &Path,
        title: &str,
        command: &[OsString],
        environment: &[(OsString, OsString)],
    ) -> Result<Self, WriteError> {
        let path = folder
            .join(Uuid::new_v4().to_string())
            .with_extension(EXTENSION);
        let text = if cfg!(windows) {
            batch(title, command, environment)
        } else {
            shell(title, command, environment)
        };
        let written = || {
            folder.create_private()?;
            fs::write(&path, text)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
            }
            Ok(())
        };
        match written() {
            Ok(()) => {
                Self::prune(folder);
                Ok(Self(path))
            }
            Err(source) => Err(WriteError { path, source }),
        }
    }

    /// Remove the scripts in `folder` that no terminal can still be about to read. One that
    /// can't be removed is left for the next handoff.
    fn prune(folder: &Path) {
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let old = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|at| {
                    SystemTime::now()
                        .duration_since(at)
                        .is_ok_and(|age| age > KEPT)
                });
            if old && entry.path().extension().is_some_and(|e| e == EXTENSION) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// The file.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The command that runs it: a program and its arguments.
    pub fn words(&self) -> Vec<OsString> {
        if cfg!(windows) {
            // `cmd` drops the quotes of a command that starts with one and holds `&` or `(`.
            vec![
                "cmd".into(),
                "/c".into(),
                "call".into(),
                self.0.clone().into(),
            ]
        } else {
            vec!["sh".into(), self.0.clone().into()]
        }
    }
}

/// A command's words.
#[ext(SliceExt)]
pub(super) impl [OsString] {
    /// The words as a POSIX shell reads them back.
    fn quoted(&self) -> String {
        let words: Vec<_> = self.iter().map(|word| word.to_string_lossy()).collect();
        shlex::try_join(words.iter().map(AsRef::as_ref))
            .expect("a program's path, arguments and variables hold no NUL")
    }
}

/// The POSIX shell script.
fn shell(title: &str, command: &[OsString], environment: &[(OsString, OsString)]) -> String {
    let mut script = String::from("#!/bin/sh\n");
    for (name, value) in environment {
        // Writing to a `String` can't fail.
        let _ = writeln!(
            script,
            "export {}={}",
            name.to_string_lossy(),
            [value.clone()].quoted()
        );
    }
    let _ = writeln!(
        script,
        "printf '\\033]0;%s\\007' {}",
        [OsString::from(title)].quoted()
    );
    let _ = writeln!(script, "{}", command.quoted());
    script.push_str("printf '\\n[Press Enter to close]'\nread -r _\n");
    script
}

/// The batch file.
fn batch(title: &str, command: &[OsString], environment: &[(OsString, OsString)]) -> String {
    // Within quotes only `%` is special in a batch file, and no Windows path holds a quote.
    let whole = |text: &OsString| text.to_string_lossy().replace('%', "%%");
    let mut script = String::from("@echo off\r\nchcp 65001 >nul\r\n");
    for (name, value) in environment {
        let _ = write!(script, "set \"{}={}\"\r\n", whole(name), whole(value));
    }
    let title: String = title
        .replace('%', "%%")
        .chars()
        .filter(|character| !"&|<>^".contains(*character))
        .collect();
    let _ = write!(script, "title {title}\r\n");
    let words: Vec<String> = command
        .iter()
        .map(|word| format!("\"{}\"", whole(word)))
        .collect();
    let _ = write!(script, "{}\r\npause\r\n", words.join(" "));
    script
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_file_keeps_percent_signs_and_drops_what_would_end_the_title() {
        assert_eq!(
            batch(
                "50% a & b",
                &["tj".into(), "claude".into()],
                &[("PATH".into(), r"C:\100%;C:\b".into())]
            ),
            "@echo off\r\nchcp 65001 >nul\r\nset \"PATH=C:\\100%%;C:\\b\"\r\n\
             title 50%% a  b\r\n\"tj\" \"claude\"\r\npause\r\n"
        );
    }

    #[test]
    fn a_new_script_removes_the_old_ones_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let old = |name: &str| {
            let path = folder.path().join(name);
            let file = fs::File::create(&path).unwrap();
            file.set_modified(SystemTime::now() - KEPT * 2).unwrap();
            path
        };
        let stale = old(&format!("a.{EXTENSION}"));
        let lock = old("b.lock");

        let first = Script::write(folder.path(), "T", &["tj".into()], &[]).unwrap();
        let second = Script::write(folder.path(), "T", &["tj".into()], &[]).unwrap();

        assert!(!stale.exists());
        assert!(lock.exists());
        assert!(first.path().exists() && second.path().exists());
    }

    /// `cmd` runs the batch file with its variables and arguments.
    #[cfg(windows)]
    #[test]
    fn cmd_reads_the_batch_file_s_variables_and_arguments_whole() {
        let root = tempfile::tempdir().unwrap();
        let say = root.path().join("say it.cmd");
        fs::write(&say, "@echo off\r\necho %PROBE%\r\necho %~1\r\n").unwrap();
        let script = Script::write(
            &root.path().join("100% a & (b)"),
            "a & b",
            &[say.into(), "x y".into()],
            &[("PROBE".into(), r"C:\50%\z".into())],
        )
        .unwrap();

        let words = script.words();
        let output = std::process::Command::new(&words[0])
            .args(&words[1..])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();

        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains(r"C:\50%\z"), "{output:?}");
        assert!(said.contains("x y"), "{output:?}");
    }
}
