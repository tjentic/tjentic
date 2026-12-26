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
/// the tab's variables and title itself. On Unix the command takes the script's place, since a
/// terminal that closes tells only the tab's first process, and it calls [`stay`] as it ends. On
/// Windows the script waits at the end. Either way the last words can be read.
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
    /// `environment`, where one without a value is cleared, under a new name in `folder`, and
    /// remove the old ones there.
    pub fn write(
        folder: &Path,
        title: &str,
        command: &[OsString],
        environment: &[(OsString, Option<OsString>)],
    ) -> Result<Self, WriteError> {
        // A control character would end the title and start a command to the terminal.
        let title: String = title.chars().filter(|c| !c.is_control()).collect();
        let text = if cfg!(windows) {
            batch(&title, command, environment).into_bytes()
        } else {
            shell(&title, command, environment)
        };
        Self::save(folder, &text)
    }

    /// Write the script by which Windows' desktop starts `program` with `arguments`, under a new
    /// name in `folder`.
    #[cfg(windows)]
    pub(super) fn starting(
        folder: &Path,
        program: &Path,
        arguments: &[OsString],
    ) -> Result<Self, WriteError> {
        Self::save(folder, starting(program, arguments).as_bytes())
    }

    /// Write `text` as a script under a new name in `folder`, and remove the old ones there.
    fn save(folder: &Path, text: &[u8]) -> Result<Self, WriteError> {
        let path = folder
            .join(Uuid::new_v4().to_string())
            .with_extension(EXTENSION);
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
    /// The words as a POSIX shell reads them back, whatever bytes they hold.
    #[cfg(unix)]
    fn quoted(&self) -> OsString {
        use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
        shlex::bytes::try_join(self.iter().map(|word| word.as_bytes()))
            .map(OsString::from_vec)
            .expect("a program's path, arguments and variables hold no NUL")
    }

    /// The words as a POSIX shell reads them back.
    #[cfg(windows)]
    fn quoted(&self) -> OsString {
        let words: Vec<_> = self.iter().map(|word| word.to_string_lossy()).collect();
        shlex::try_join(words.iter().map(AsRef::as_ref))
            .expect("a program's path, arguments and variables hold no NUL")
            .into()
    }
}

/// The POSIX shell script.
fn shell(
    title: &str,
    command: &[OsString],
    environment: &[(OsString, Option<OsString>)],
) -> Vec<u8> {
    let mut script = OsString::from("#!/bin/sh\n");
    for (name, value) in environment {
        script.push(if value.is_some() { "export " } else { "unset " });
        script.push(name);
        if let Some(value) = value {
            script.push("=");
            script.push([value.clone()].quoted());
        }
        script.push("\n");
    }
    script.push("printf '\\033]0;%s\\007' ");
    script.push([OsString::from(title)].quoted());
    script.push("\nexec ");
    script.push(command.quoted());
    script.push("\n");
    script.into_encoded_bytes()
}

/// Keep the tab this process is the first in open until Enter is pressed, so its last words can
/// be read: a shell takes this process's place, with the signals as they were. It returns, and the
/// tab closes, when there is no terminal left to wait on.
#[cfg(unix)]
pub fn stay() {
    use std::{io::IsTerminal as _, os::unix::process::CommandExt as _, process::Command};

    if io::stdin().is_terminal() {
        // Without a shell the tab closes at once, and nothing is left to report that to.
        let _ = Command::new("sh")
            .args(["-c", "printf '\\n[Press Enter to close]'; read -r _"])
            .exec();
    }
}

/// A batch file's first lines.
const OPENING: &str = "@echo off\r\nchcp 65001 >nul\r\n";

/// `words` as a batch file's command, which the program reads back as they are. Only a word that
/// needs quotes gets them, since `cmd` and its built-in commands take their own words bare.
fn line(words: &[OsString]) -> String {
    let words: Vec<String> = words
        .iter()
        .map(|word| {
            let word = word.to_string_lossy().replace('%', "%%");
            if !word.is_empty()
                && !word.contains([
                    ' ', '\t', '"', '&', '|', '<', '>', '^', '(', ')', ',', ';', '=', '!',
                ])
            {
                return word;
            }
            // A program reads two quotes as one, and `cmd` stays within quotes over them. A
            // backslash is itself but before a quote, where it is doubled.
            let mut quoted = String::from("\"");
            let mut slashes = 0;
            for character in word.chars() {
                if character == '"' {
                    quoted.push_str(&"\\".repeat(slashes));
                    quoted.push('"');
                }
                slashes = if character == '\\' { slashes + 1 } else { 0 };
                quoted.push(character);
            }
            quoted.push_str(&"\\".repeat(slashes));
            quoted.push('"');
            quoted
        })
        .collect();
    words.join(" ")
}

/// The batch file.
fn batch(
    title: &str,
    command: &[OsString],
    environment: &[(OsString, Option<OsString>)],
) -> String {
    let mut script = String::from(OPENING);
    for (name, value) in environment {
        // Each is a path or a list of them. No path holds a quote or a control character, `PATH`
        // needs no quotes around its folders, and a line break would start a command. `set` with
        // no value clears the variable.
        let value: String = value
            .as_deref()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|character| *character != '"' && !character.is_control())
            .collect();
        let value = value.replace('%', "%%");
        // Writing to a `String` can't fail.
        let _ = write!(script, "set \"{}={value}\"\r\n", name.to_string_lossy());
    }
    let title: String = title
        .replace('%', "%%")
        .chars()
        .filter(|character| !"&|<>^".contains(*character))
        .collect();
    // `cmd` opens the file again for each line, and it may be gone once the command has ended,
    // so the wait and the end are on the command's own line.
    let _ = write!(
        script,
        "title {title}\r\n{} & pause & exit\r\n",
        line(command)
    );
    script
}

/// The batch file that starts `program` and leaves it running, and stays only when it can't.
#[cfg(windows)]
fn starting(program: &Path, arguments: &[OsString]) -> String {
    let mut words = vec![program.as_os_str().to_owned()];
    words.extend_from_slice(arguments);
    format!(
        "{OPENING}start \"\" {}\r\nif errorlevel 1 pause\r\n",
        line(&words)
    )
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
                &[("PATH".into(), Some(r"C:\100%;C:\b".into()))]
            ),
            "@echo off\r\nchcp 65001 >nul\r\nset \"PATH=C:\\100%%;C:\\b\"\r\n\
             title 50%% a  b\r\ntj claude & pause & exit\r\n"
        );
    }

    #[test]
    fn a_batch_file_keeps_each_variable_on_its_own_line_without_quotes_and_clears_one() {
        let environment = [
            ("PATH".into(), Some("\"C:\\a b\";C:\\c".into())),
            ("HOME".into(), Some("C:\\h\r\ncalc\n".into())),
            ("CODEX_HOME".into(), None),
        ];

        assert_eq!(
            batch("T", &["tj".into()], &environment),
            "@echo off\r\nchcp 65001 >nul\r\nset \"PATH=C:\\a b;C:\\c\"\r\n\
             set \"HOME=C:\\hcalc\"\r\nset \"CODEX_HOME=\"\r\ntitle T\r\ntj & pause & exit\r\n"
        );
    }

    #[test]
    fn a_batch_file_quotes_only_the_words_that_need_it_and_keeps_backslashes_and_quotes() {
        let words = ["cmd", "/c", r"C:\a\", r"C:\a b\", r#"say \"x""#, "100%", ""];

        assert_eq!(
            line(&words.map(OsString::from)),
            r#"cmd /c C:\a\ "C:\a b\\" "say \\""x""" 100%% """#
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

    /// A path or variable that isn't UTF-8 reaches the recipient as it is, and a title can't
    /// drive its terminal.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_script_keeps_every_byte_and_drops_a_title_s_control_characters() {
        use std::os::unix::ffi::OsStringExt as _;
        let folder = tempfile::tempdir().unwrap();
        let odd = OsString::from_vec(b"caf\xe9 '$x".to_vec());
        let script = Script::write(
            &folder.path().join(&odd),
            "a\x07\x1b]52;c;aGk=\x07",
            &[
                "sh".into(),
                "-c".into(),
                "printf '%s|%s' \"$0\" \"${GONE-cleared}\"".into(),
                odd.clone(),
            ],
            &[("PROBE".into(), Some(odd.clone())), ("GONE".into(), None)],
        )
        .unwrap();

        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg({
                let mut line = script.words().quoted();
                line.push("; printf '|%s' \"$PROBE\"");
                line
            })
            .env("PROBE", &odd)
            .env("GONE", "the terminal's")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();

        let mut wanted = b"\x1b]0;a]52;c;aGk=\x07".to_vec();
        wanted.extend_from_slice(b"caf\xe9 '$x|cleared|caf\xe9 '$x");
        assert_eq!(output.stdout, wanted, "{output:?}");
        assert!(
            fs::read(script.path())
                .unwrap()
                .windows(4)
                .any(|bytes| bytes == b"caf\xe9")
        );
    }

    /// Another handoff may remove the script while the recipient runs.
    #[cfg(windows)]
    #[test]
    fn a_batch_file_removed_while_its_command_runs_still_waits_at_the_end() {
        let folder = tempfile::tempdir().unwrap();
        let remove = format!("Remove-Item '{}\\*.cmd'", folder.path().display());
        let command = ["powershell", "-NoProfile", "-Command", &remove].map(OsString::from);
        let script = Script::write(folder.path(), "T", &command, &[]).unwrap();

        let words = script.words();
        let output = std::process::Command::new(&words[0])
            .args(&words[1..])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();

        assert!(!script.path().exists(), "{output:?}");
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains("Press any key"), "{output:?}");
    }

    /// The desktop's script starts a program and gives it its arguments whole.
    #[cfg(windows)]
    #[test]
    fn the_desktop_s_script_starts_a_program_with_its_arguments_whole() {
        let folder = tempfile::tempdir().unwrap();
        let tell = folder.path().join("tell.ps1");
        fs::write(
            &tell,
            "$args | ForEach-Object { Add-Content \"$PSScriptRoot\\part\" $_ }\r\n\
             Rename-Item \"$PSScriptRoot\\part\" said\r\n",
        )
        .unwrap();
        let given = [r"C:\a b\", "x & (y)", "100%"];
        let powershell = which::which("powershell").unwrap();
        let mut direct = vec!["-NoProfile".into(), "-ExecutionPolicy".into()];
        direct.extend(["Bypass".into(), "-File".into(), tell.into_os_string()]);
        direct.extend(given.map(OsString::from));
        let mut through = vec!["/c".into(), "start".into(), powershell.clone().into()];
        through.extend(direct.clone());
        let said = folder.path().join("said");
        for (program, arguments) in [
            (powershell, direct),
            (which::which("cmd").unwrap(), through),
        ] {
            let script = Script::starting(folder.path(), &program, &arguments).unwrap();

            let words = script.words();
            let output = std::process::Command::new(&words[0])
                .args(&words[1..])
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap();

            assert!(output.status.success(), "{output:?}");
            let deadline = std::time::Instant::now() + Duration::from_secs(60);
            while !said.exists() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(100));
            }
            let text = fs::read_to_string(&said).unwrap_or_default();
            assert_eq!(text.lines().collect::<Vec<_>>(), given, "{output:?}");
            fs::remove_file(&said).unwrap();
        }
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
            &[("PROBE".into(), Some(r"C:\50%\z".into()))],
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
