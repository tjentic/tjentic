use std::{
    ffi::OsString,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use process_wrap::std::CommandWrap;

use super::{Tab, TabError, Terminal, template::SliceExt as _};
use crate::{command::Variable, folders::PathExt as _};

/// How long a terminal that can't start has to say so. One that opened keeps running.
const SETTLE: Duration = Duration::from_secs(1);

/// How often a terminal is asked whether it has exited.
const POLL: Duration = Duration::from_millis(50);

/// The commands by which a Linux desktop and distribution start the user's terminal, each with
/// the arguments before the command it runs. `$TERMINAL` is the user's own choice before them.
const LAUNCHERS: [(&str, &[&str]); 2] =
    [("xdg-terminal-exec", &[]), ("x-terminal-emulator", &["-e"])];

/// The user's default terminal, which the system opens a window in, whatever it is. The window
/// runs a script TJ writes, since macOS and Windows open only a file, and it is started by the
/// system or left without a parent, so it outlives the sender's session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct System {
    /// Where the script goes.
    script: PathBuf,
    opener: Opener,
}

/// What opens the window.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Opener {
    /// macOS's `open`.
    Open,
    /// Windows' `explorer.exe`, which starts the script outside the session's job, in the user's
    /// default terminal.
    Explorer,
    /// A Linux terminal, and its arguments before the command.
    Launcher(PathBuf, &'static [&'static str]),
    /// A tmux session with no client attached, where there is no screen to open a window on.
    Tmux,
}

impl System {
    /// The user's terminal, from the environment as `variable` reads it, running the script it
    /// writes at `script`; `None` where there is no screen, or
    /// no terminal the system names, and no tmux.
    pub fn from_environment(
        variable: impl Fn(&str) -> Option<OsString>,
        script: &Path,
    ) -> Option<Self> {
        let set = |name| variable(name).is_some_and(|value| !value.is_empty());
        let on_path = |program: &str| {
            std::env::split_paths(&variable("PATH")?)
                .map(|folder| folder.join(program))
                .find(|path| path.is_file())
        };
        let remote = set("SSH_CONNECTION");
        let opener = if cfg!(windows) {
            (!remote).then_some(Opener::Explorer)
        } else if remote || !(cfg!(target_os = "macos") || set("DISPLAY") || set("WAYLAND_DISPLAY"))
        {
            on_path("tmux").map(|_| Opener::Tmux)
        } else if cfg!(target_os = "macos") {
            Some(Opener::Open)
        } else {
            let own = variable("TERMINAL")
                .and_then(|name| on_path(name.to_str()?))
                .map(|path| Opener::Launcher(path, &["-e"]));
            own.or_else(|| {
                LAUNCHERS
                    .iter()
                    .find_map(|(name, before)| Some(Opener::Launcher(on_path(name)?, before)))
            })
            .or_else(|| on_path("tmux").map(|_| Opener::Tmux))
        };
        // macOS and Windows choose what runs a file by its extension.
        let script = match opener.as_ref()? {
            Opener::Open => script.with_extension("command"),
            Opener::Explorer => script.with_extension("cmd"),
            Opener::Launcher(..) | Opener::Tmux => script.with_extension("sh"),
        };
        Some(Self {
            script,
            opener: opener?,
        })
    }

    /// The tmux session's name, which the script's own file name makes unique.
    fn session(&self) -> String {
        let name = self.script.file_stem().unwrap_or_default();
        format!("tj-{}", name.to_string_lossy())
    }

    /// The script that runs `tab`, as this system's shell reads it.
    fn text(&self, tab: &Tab<'_>) -> String {
        if self.opener == Opener::Explorer {
            tab.batch()
        } else {
            tab.shell()
        }
    }

    /// Start the terminal in a session of its own, and leave it running.
    fn start(&self, tab: &Tab<'_>, stop: &AtomicBool) -> Result<(), TabError> {
        let terminal = self.name();
        let (program, arguments) = self.command(tab);
        let run = |source| TabError::Run {
            terminal,
            program: program.clone(),
            source,
        };
        let mut command = Command::new(&program);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for name in Variable::of_this_session() {
            command.env_remove(name);
        }
        let mut wrapped = CommandWrap::from(command);
        #[cfg(unix)]
        wrapped.wrap(process_wrap::std::ProcessSession);
        let mut child = wrapped.spawn().map_err(run)?;
        let deadline = Instant::now() + SETTLE;
        while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
            // One that hands the window to a server it shares exits at once, with success.
            if let Some(status) = child.try_wait().map_err(run)? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(TabError::Refused {
                        terminal,
                        said: format!("{} gave {status}", program.display()),
                    })
                };
            }
            thread::sleep(POLL);
        }
        Ok(())
    }
}

impl Tab<'_> {
    /// The POSIX shell script that runs it, and waits at the end so its last words can be read.
    fn shell(&self) -> String {
        let word = |text: OsString| [text].quoted();
        let mut script = String::from("#!/bin/sh\n");
        for pair in self.pairs() {
            let _ = writeln!(script, "export {}", word(pair));
        }
        let _ = writeln!(
            script,
            "printf '\\033]0;%s\\007' {}",
            word(self.title.into())
        );
        let _ = writeln!(script, "cd {} || exit", word(self.folder.into()));
        let _ = writeln!(script, "{}", self.command.quoted());
        script.push_str("printf '\\n[Press Enter to close]'\nread -r _\n");
        script
    }

    /// The batch file that runs it, and waits at the end so its last words can be read.
    fn batch(&self) -> String {
        // Within quotes only `%` is special in a batch file, and no Windows path holds a quote.
        let whole = |text: &str| text.replace('%', "%%");
        let mut script = String::from("@echo off\r\nchcp 65001 >nul\r\n");
        for pair in self.pairs() {
            let _ = write!(script, "set \"{}\"\r\n", whole(&pair.to_string_lossy()));
        }
        let title: String = whole(self.title)
            .chars()
            .filter(|character| !"&|<>^".contains(*character))
            .collect();
        let _ = write!(script, "title {title}\r\n");
        let _ = write!(
            script,
            "cd /d \"{}\" || exit /b\r\n",
            whole(&self.folder.to_string_lossy())
        );
        let words: Vec<String> = self
            .command
            .iter()
            .map(|word| format!("\"{}\"", whole(&word.to_string_lossy())))
            .collect();
        let _ = write!(script, "{}\r\npause\r\n", words.join(" "));
        script
    }
}

impl Terminal for System {
    fn name(&self) -> &'static str {
        "your default terminal"
    }

    fn command(&self, _tab: &Tab<'_>) -> (OsString, Vec<OsString>) {
        let script = self.script.clone().into_os_string();
        match &self.opener {
            Opener::Open => ("open".into(), vec![script]),
            Opener::Explorer => ("explorer.exe".into(), vec![script]),
            Opener::Launcher(program, before) => {
                let mut arguments: Vec<OsString> = before.iter().map(OsString::from).collect();
                arguments.extend(["sh".into(), script]);
                (program.clone().into(), arguments)
            }
            Opener::Tmux => (
                "tmux".into(),
                vec![
                    "new-session".into(),
                    "-d".into(),
                    "-s".into(),
                    self.session().into(),
                    "sh".into(),
                    script,
                ],
            ),
        }
    }

    /// `explorer.exe` exits with 1 even when it opened the file.
    fn confirms(&self, output: &Output) -> bool {
        self.opener == Opener::Explorer || output.status.success()
    }

    fn whereabouts(&self) -> Option<String> {
        (self.opener == Opener::Tmux).then(|| {
            format!(
                "There is no screen to open a window on, so it runs in tmux: tmux attach -t {}",
                self.session()
            )
        })
    }

    fn open(&self, tab: &Tab<'_>, stop: &AtomicBool) -> Result<(), TabError> {
        let written = |source| TabError::Script {
            path: self.script.clone(),
            source,
        };
        if let Some(folder) = self.script.parent() {
            folder.create_private().map_err(written)?;
        }
        fs::write(&self.script, self.text(tab)).map_err(written)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&self.script, fs::Permissions::from_mode(0o700))
                .map_err(written)?;
        }
        if matches!(self.opener, Opener::Launcher(..)) {
            self.start(tab, stop)
        } else {
            self.ask(tab, stop)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::opened, super::tests::with_tab, *};

    fn system(opener: Opener) -> System {
        System {
            script: "/s/id.sh".into(),
            opener,
        }
    }

    #[test]
    fn each_opener_runs_the_script() {
        assert_eq!(opened(&system(Opener::Open)), ["open", "/s/id.sh"]);
        assert_eq!(
            opened(&system(Opener::Explorer)),
            ["explorer.exe", "/s/id.sh"]
        );
        assert_eq!(
            opened(&system(Opener::Launcher("/bin/xterm".into(), &["-e"]))),
            ["/bin/xterm", "-e", "sh", "/s/id.sh"]
        );
    }

    #[test]
    fn a_batch_file_sets_the_variables_and_folder_and_keeps_percent_signs() {
        let script = with_tab(|tab| {
            Tab {
                environment: &[("PATH".into(), r"C:\100%;C:\b".into())],
                ..*tab
            }
            .batch()
        });

        assert_eq!(
            script,
            "@echo off\r\nchcp 65001 >nul\r\nset \"PATH=C:\\100%%;C:\\b\"\r\ntitle Parser review\r\n\
             cd /d \"/w x\" || exit /b\r\n\"tj\" \"claude\"\r\npause\r\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn without_a_screen_the_tab_is_a_tmux_session_the_user_is_told_of() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("tmux"), "").unwrap();
        let variable = |name: &str| match name {
            "SSH_CONNECTION" => Some("a 1 b 22".into()),
            "PATH" => Some(folder.path().into()),
            _ => None,
        };

        let found = System::from_environment(variable, Path::new("/s/id")).unwrap();

        assert_eq!(found.opener, Opener::Tmux);
        assert!(
            found
                .whereabouts()
                .unwrap()
                .ends_with("tmux attach -t tj-id")
        );
        let without = |name: &str| variable(name).filter(|_| name != "PATH");
        assert_eq!(System::from_environment(without, Path::new("/s/id")), None);
    }

    /// The terminal runs the script in the tab's folder with its variables, without the
    /// sender's, and is still running once `open` returns.
    #[cfg(unix)]
    #[test]
    fn a_terminal_runs_the_tab_and_is_left_running() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("it's a folder");
        fs::create_dir(&folder).unwrap();
        let said = root.path().join("said");
        let terminal = System {
            script: root.path().join("id.sh"),
            // `env` runs the command it is given, as a terminal does.
            opener: Opener::Launcher("/usr/bin/env".into(), &[]),
        };
        let command = [
            "sh".into(),
            "-c".into(),
            r#"printf '%s\n' "$(pwd -P)" "$PROBE" > "$0.part"; mv "$0.part" "$0"; sleep 2; : > "$0.end""#
                .into(),
            said.clone().into_os_string(),
        ];

        terminal
            .open(
                &Tab {
                    folder: &folder,
                    title: "T",
                    command: &command,
                    environment: &[("PROBE".into(), "a 'b' $c".into())],
                },
                &AtomicBool::new(false),
            )
            .unwrap();

        let end = root.path().join("said.end");
        assert!(!end.exists(), "open waited for the terminal");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !end.exists() && Instant::now() < deadline {
            thread::sleep(POLL);
        }
        assert!(end.exists(), "the terminal was ended with open");
        let folder = fs::canonicalize(&folder).unwrap();
        assert_eq!(
            fs::read_to_string(&said).unwrap(),
            format!("{}\na 'b' $c\n", folder.display())
        );
    }

    /// `cmd` runs the batch file in the tab's folder with its variables.
    #[cfg(windows)]
    #[test]
    fn cmd_reads_the_batch_file_s_folder_variables_and_arguments_whole() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("100% a & b");
        fs::create_dir(&folder).unwrap();
        let script = root.path().join("id.cmd");
        let say = root.path().join("say it.cmd");
        fs::write(
            &say,
            "@echo off\r\necho %PROBE%\r\necho %~1\r\n> said echo x\r\n",
        )
        .unwrap();
        let text = Tab {
            folder: &folder,
            title: "a & b",
            command: &[say.into(), "x y".into()],
            environment: &[("PROBE".into(), r"C:\50%\z".into())],
        }
        .batch();
        fs::write(&script, text).unwrap();

        let output = Command::new("cmd")
            .arg("/c")
            .arg(&script)
            .stdin(Stdio::null())
            .output()
            .unwrap();

        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains(r"C:\50%\z"), "{said}");
        assert!(said.contains("x y"), "{said}");
        assert!(folder.join("said").exists(), "it ran in another folder");
    }
}
