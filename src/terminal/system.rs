//! Locates the system's default terminal and opens a handoff there when TJ has no direct tab
//! command.

use std::{ffi::OsString, path::PathBuf, process::Output};

use thiserror::Error;

use super::{Tab, Terminal, tmux::Tmux};

/// The commands by which a Linux desktop and distribution start the user's terminal, each with
/// the arguments before the program it runs.
const LAUNCHERS: [(&str, &[&str]); 2] =
    [("xdg-terminal-exec", &[]), ("x-terminal-emulator", &["-e"])];

/// The user's default terminal, which the system opens a window in, whatever it is. The system
/// starts it, or it is left without a parent, so it outlives the sender's session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum System {
    /// macOS's `open`.
    Open,
    /// Windows' `explorer.exe`, which has the desktop's own process start the script, outside
    /// the job TJ runs its client in.
    Explorer,
    /// A Linux terminal, and its arguments before the program.
    Launcher(PathBuf, &'static [&'static str]),
    /// A tmux session with no client attached, where no window can open.
    Tmux,
}

/// Why no window can open.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum MissingError {
    /// There is no screen, as over SSH, and no tmux.
    #[error("there is no screen to open a window on: install tmux, and TJ runs it there")]
    Screen,
    /// There is no screen on Windows, which has no tmux.
    #[error("there is no screen to open a window on over SSH")]
    Remote,
    /// Nothing says which terminal the user's is.
    #[error("nothing names your default terminal: set $TERMINAL to its program")]
    Launcher,
}

impl System {
    /// The user's default terminal, from the environment as `variable` reads it.
    pub fn detect(variable: impl Fn(&str) -> Option<OsString>) -> Result<Self, MissingError> {
        let set = |name| variable(name).is_some_and(|value| !value.is_empty());
        let on_path = |program: OsString| {
            let folder = std::env::current_dir().unwrap_or_default();
            which::which_in(program, variable("PATH"), folder).ok()
        };
        let remote = set("SSH_CONNECTION");
        if cfg!(windows) {
            return if remote {
                Err(MissingError::Remote)
            } else {
                Ok(Self::Explorer)
            };
        }
        let mac = cfg!(target_os = "macos");
        if remote || !(mac || set("DISPLAY") || set("WAYLAND_DISPLAY")) {
            return on_path("tmux".into())
                .map(|_| Self::Tmux)
                .ok_or(MissingError::Screen);
        }
        if mac {
            return Ok(Self::Open);
        }
        variable("TERMINAL")
            .and_then(on_path)
            .map(|path| Self::Launcher(path, &["-e"]))
            .or_else(|| {
                LAUNCHERS.iter().find_map(|(name, before)| {
                    Some(Self::Launcher(on_path((*name).into())?, before))
                })
            })
            .ok_or(MissingError::Launcher)
    }

    /// The tmux session's name, which the script's own makes unique.
    fn session(tab: Tab<'_>) -> String {
        let name = tab.script.path().file_stem().unwrap_or_default();
        format!("tj-{}", name.to_string_lossy())
    }
}

impl Terminal for System {
    fn name(&self) -> &'static str {
        "your default terminal"
    }

    fn command(&self, tab: Tab<'_>) -> (OsString, Vec<OsString>) {
        let script = tab.script.path().as_os_str().to_owned();
        match self {
            Self::Open => ("open".into(), vec![script]),
            Self::Explorer => ("explorer.exe".into(), vec![script]),
            // The script alone, since some terminals take `-e`'s command as one word.
            Self::Launcher(program, before) => {
                let mut arguments: Vec<OsString> = before.iter().map(OsString::from).collect();
                arguments.push(script);
                (program.clone().into(), arguments)
            }
            Self::Tmux => {
                let mut arguments: Vec<OsString> = vec![
                    "new-session".into(),
                    "-d".into(),
                    "-s".into(),
                    Self::session(tab).into(),
                    "-n".into(),
                    Tmux::word(tab.title).into(),
                ];
                arguments.extend(tab.script.words());
                ("tmux".into(), arguments)
            }
        }
    }

    fn may_stay(&self) -> bool {
        matches!(self, Self::Launcher(..))
    }

    /// `explorer.exe` exits with 1 even when it opened the file.
    fn confirms(&self, output: &Output) -> bool {
        *self == Self::Explorer || output.status.success()
    }

    fn whereabouts(&self, tab: Tab<'_>) -> Option<String> {
        (*self == Self::Tmux).then(|| {
            format!(
                "There is no screen to open a window on, so it runs in tmux: tmux attach -t {}",
                Self::session(tab)
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::opened, *};

    #[test]
    fn each_system_opens_the_script() {
        assert_eq!(opened(&System::Open), ["open", "/s x/id.command"]);
        assert_eq!(
            opened(&System::Explorer),
            ["explorer.exe", "/s x/id.command"]
        );
        assert_eq!(
            opened(&System::Launcher("/bin/xterm".into(), &["-e"])),
            ["/bin/xterm", "-e", "/s x/id.command"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn without_a_screen_the_tab_is_a_tmux_session_or_the_reason_is_given() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = tempfile::tempdir().unwrap();
        let tmux = folder.path().join("tmux");
        std::fs::write(&tmux, "").unwrap();
        let found = || {
            System::detect(|name| match name {
                "SSH_CONNECTION" => Some("a 1 b 22".into()),
                "PATH" => Some(folder.path().into()),
                _ => None,
            })
        };

        // A file that can't be run isn't tmux.
        assert_eq!(found(), Err(MissingError::Screen));
        std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(found(), Ok(System::Tmux));
        assert_eq!(
            opened(&System::Tmux),
            [
                "tmux",
                "new-session",
                "-d",
                "-s",
                "tj-id",
                "-n",
                "Fix C##",
                "sh",
                "/s x/id.command"
            ]
        );
    }
    /// A `[terminal]` command on Windows is refused by the same check.
    #[cfg(windows)]
    #[test]
    fn over_ssh_windows_has_no_screen_to_open_a_window_on() {
        let over = |connection: &'static str| {
            System::detect(|name| (name == "SSH_CONNECTION").then(|| connection.into()))
        };

        assert_eq!(over("a 1 b 22"), Err(MissingError::Remote));
        assert_eq!(over(""), Ok(System::Explorer));
    }
}
