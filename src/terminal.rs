//! The terminal a handoff opens its recipient's tab in. Any terminal works: the system opens a
//! window in the user's own default one. A terminal that takes a command to open a tab gets that
//! instead, so the tab is beside the sender's, and the user's `config.toml` can give a command.

/// Ghostty, through `AppleScript` on macOS and its own command on Linux.
pub mod ghostty;
/// Kitty, through its remote control.
pub mod kitty;
/// The user's default terminal, as the system opens it.
pub mod system;
/// A command of the user's.
pub mod template;
/// tmux, through its own command.
pub mod tmux;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

use thiserror::Error;

use crate::{
    command::{Group, Variable},
    excerpt::StrExt as _,
    processes,
};

use self::{ghostty::Ghostty, kitty::Kitty, system::System, tmux::Tmux};

/// How long a terminal has to confirm a new tab.
const TIMEOUT: Duration = Duration::from_secs(10);

/// A tab to open.
#[derive(Debug)]
pub struct Tab<'a> {
    /// The folder it starts in.
    pub folder: &'a Path,
    /// Its title.
    pub title: &'a str,
    /// The program it runs, and its arguments.
    pub command: &'a [OsString],
    /// Variables it gets, beyond the terminal's own environment.
    pub environment: &'a [(OsString, OsString)],
}

impl Tab<'_> {
    /// The variables as `NAME=value`.
    fn pairs(&self) -> impl Iterator<Item = OsString> {
        self.environment.iter().map(|(name, value)| {
            let mut pair = name.clone();
            pair.push("=");
            pair.push(value);
            pair
        })
    }

    /// The command with its variables set by `env`, for a terminal that takes none. Windows has
    /// no `env`, so there the command gets the variables its terminal passes on.
    fn command_with_environment(&self) -> Vec<OsString> {
        let mut command = Vec::new();
        if cfg!(unix) && !self.environment.is_empty() {
            command.push("env".into());
            command.extend(self.pairs());
        }
        command.extend(self.command.iter().cloned());
        command
    }
}

/// The terminal didn't open the tab.
#[derive(Debug, Error)]
pub enum TabError {
    /// The terminal's command couldn't be run.
    #[error("cannot run {} to open a tab in {terminal}", .program.display())]
    Run {
        /// The terminal.
        terminal: &'static str,
        /// The command's program.
        program: OsString,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// The terminal didn't answer in time. The tab may have opened.
    #[error("{terminal} did not confirm the recipient's tab within {} seconds; check for it before retrying", TIMEOUT.as_secs())]
    Unconfirmed {
        /// The terminal.
        terminal: &'static str,
    },
    /// The script the tab runs couldn't be written.
    #[error("cannot write {}", .path.display())]
    Script {
        /// The script.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// The terminal refused.
    #[error("{terminal} could not open the recipient's tab: {said}")]
    Refused {
        /// The terminal.
        terminal: &'static str,
        /// What its command said.
        said: String,
    },
}

/// A terminal that can open a tab.
pub trait Terminal {
    /// Its name, as messages give it.
    fn name(&self) -> &'static str;

    /// The program that opens `tab`, and its arguments.
    fn command(&self, tab: &Tab<'_>) -> (OsString, Vec<OsString>);

    /// Whether `output`, from the command, says the tab opened.
    fn confirms(&self, output: &Output) -> bool {
        output.status.success()
    }

    /// Where to find the tab, when the terminal doesn't show it.
    fn whereabouts(&self) -> Option<String> {
        None
    }

    /// Open `tab`, unless `stop` is set first.
    ///
    /// # Errors
    ///
    /// [`TabError`] when the terminal doesn't confirm the tab.
    fn open(&self, tab: &Tab<'_>, stop: &AtomicBool) -> Result<(), TabError> {
        self.ask(tab, stop)
    }

    /// Run the terminal's command for `tab` and wait for its answer.
    ///
    /// # Errors
    ///
    /// [`TabError`] when the terminal doesn't confirm the tab.
    fn ask(&self, tab: &Tab<'_>, stop: &AtomicBool) -> Result<(), TabError> {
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
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in Variable::of_this_session() {
            command.env_remove(name);
        }
        let output = Group::new(command)
            .spawn()
            .map_err(run)?
            .output_until(TIMEOUT, stop)
            .map_err(run)?
            .ok_or(TabError::Unconfirmed { terminal })?;
        if self.confirms(&output) {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&output.stderr).brief();
        Err(TabError::Refused {
            terminal,
            said: if said.is_empty() {
                format!(
                    "{} said nothing and gave {}",
                    program.display(),
                    output.status
                )
            } else {
                said
            },
        })
    }
}

/// The terminal to open a tab in, from the environment as `variable` reads it: the one this
/// process runs in where that takes a command to open one, otherwise the user's default, which
/// runs the tab's command from a file at `script`. `None` where there is no screen to open a
/// window on, nor tmux. tmux comes first: it runs inside another terminal, whose variables its
/// panes keep.
pub fn detect(
    variable: impl Fn(&str) -> Option<OsString>,
    script: &Path,
) -> Option<Box<dyn Terminal>> {
    if let Some(tmux) = Tmux::from_environment(&variable) {
        return Some(Box::new(tmux));
    }
    if let Some(kitty) = Kitty::from_environment(&variable) {
        return Some(Box::new(kitty));
    }
    if let Some(ghostty) = Ghostty::from_environment(&variable, processes::ancestors) {
        return Some(Box::new(ghostty));
    }
    System::from_environment(&variable, script)
        .map(|terminal| Box::new(terminal) as Box<dyn Terminal>)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tab whose folder, title and variable need quoting, and the parts it borrows.
    pub(super) fn with_tab<T>(check: impl FnOnce(&Tab<'_>) -> T) -> T {
        check(&Tab {
            folder: Path::new("/w x"),
            title: "Parser review",
            command: &["tj".into(), "claude".into()],
            environment: &[("PATH".into(), "/bin:/a b".into())],
        })
    }

    /// The program and arguments that open that tab in `terminal`.
    pub(super) fn opened(terminal: &impl Terminal) -> Vec<String> {
        let (program, arguments) = with_tab(|tab| terminal.command(tab));
        std::iter::once(program)
            .chain(arguments)
            .map(|argument| argument.into_string().unwrap())
            .collect()
    }

    /// The name of the terminal found where only `set` is set.
    fn found(set: &[(&str, &str)]) -> Option<&'static str> {
        detect(
            |name| {
                set.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.into())
            },
            Path::new("/s/id"),
        )
        .map(|terminal| terminal.name())
    }

    const KITTY: [(&str, &str); 2] = [("KITTY_LISTEN_ON", "unix:/k"), ("KITTY_WINDOW_ID", "7")];
    const TMUX: [(&str, &str); 2] = [("TMUX", "/tmp/tmux-1/default,1,0"), ("TMUX_PANE", "%3")];

    #[test]
    fn each_terminal_is_found_from_its_own_variables() {
        assert_eq!(found(&KITTY), Some("Kitty"));
        assert_eq!(found(&TMUX), Some("tmux"));
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn any_other_terminal_gets_the_user_s_default() {
        assert_eq!(
            found(&[("TERM_PROGRAM", "vscode")]),
            Some("your default terminal")
        );
        assert_eq!(found(&[]), Some("your default terminal"));
    }

    #[test]
    fn tmux_is_found_before_the_terminal_it_runs_in() {
        assert_eq!(found(&[KITTY, TMUX].concat()), Some("tmux"));
    }
}
