//! The terminal a handoff opens its recipient's tab in. Any terminal works: TJ writes a script
//! that runs the recipient, and the system opens it in the user's default terminal. A terminal
//! that takes a command to open a tab gets that instead, so the tab is beside the sender's, and
//! the user's `config.toml` can give a command of its own.

/// Ghostty, through `AppleScript` on macOS and its own command on Linux.
pub mod ghostty;
/// Kitty, through its remote control.
pub mod kitty;
pub mod recover;
/// The script a tab runs.
pub mod script;
/// The user's default terminal, as the system opens it.
pub mod system;
/// A command of the user's.
pub mod template;
/// tmux, through its own command.
pub mod tmux;

use std::{
    ffi::OsString,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use process_wrap::std::CommandWrap;
use thiserror::Error;

use crate::{
    command::Group, domain::session::Caller, excerpt::StrExt as _, processes::Ancestor,
    worktree::LOCATION_VARIABLES,
};

use self::{ghostty::Ghostty, kitty::Kitty, script::Script, system::System, tmux::Tmux};

/// The variables by which a program finds the terminal it runs in and can control its tabs: Kitty's
/// socket and the key to it, and tmux's server and pane. TJ removes them from each client it
/// starts, so an agent can't reach another session's tab, and keeps them itself, to open and name
/// tabs. `KITTY_PID` and `KITTY_WINDOW_ID` give no way in, and clients read them.
pub(crate) const ADDRESS: [&str; 4] = ["KITTY_LISTEN_ON", "KITTY_PUBLIC_KEY", "TMUX", "TMUX_PANE"];

/// How long a terminal has to confirm a new tab.
const TIMEOUT: Duration = Duration::from_secs(10);

/// How long a command that is itself the terminal has to say it can't start.
const SETTLE: Duration = Duration::from_secs(2);

/// How often such a command is asked whether it has exited.
const POLL: Duration = Duration::from_millis(50);

/// A tab to open.
#[derive(Debug, Clone, Copy)]
pub struct Tab<'a> {
    /// Its title, which the script sets too.
    pub title: &'a str,
    /// What it runs.
    pub script: &'a Script,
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
    /// The script by which Windows' desktop starts the terminal couldn't be written.
    #[error("cannot have the desktop start {terminal}")]
    Start {
        /// The terminal.
        terminal: &'static str,
        /// Why.
        #[source]
        source: script::WriteError,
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
    fn command(&self, tab: Tab<'_>) -> (OsString, Vec<OsString>);

    /// Whether the command may be the terminal itself, which runs for as long as the tab does,
    /// rather than ask one that is running.
    fn may_stay(&self) -> bool {
        false
    }

    /// Whether `output`, from the command, says the tab opened.
    fn confirms(&self, output: &Output) -> bool {
        output.status.success()
    }

    /// Where to find the tab, when it opens out of sight.
    fn whereabouts(&self, _tab: Tab<'_>) -> Option<String> {
        None
    }
}

/// What a tab is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    /// Its name.
    pub name: String,
    /// Whether that name was given to it, rather than taken from what runs in it.
    pub given: bool,
    /// What the client calls its window, which a tab with no name of its own shows.
    pub window: Option<String>,
}

/// A terminal that says what the tab this process runs in is called, and takes a new name for it.
/// Each command is a program and its arguments.
pub trait Renames: Send + Sync {
    /// The command that prints what the tab is called.
    fn asks(&self) -> (OsString, Vec<OsString>);

    /// What that command printed, `said`.
    fn read(&self, said: &str) -> Option<Called>;

    /// The command that gives the tab the name `name`.
    fn renames(&self, name: &str) -> (OsString, Vec<OsString>);

    /// The command that takes the tab's name from what runs in it again.
    fn releases(&self) -> (OsString, Vec<OsString>);
}

/// What this process's tab is called, or `None` when `terminal` doesn't say before `stop` is set.
pub fn called(terminal: &dyn Renames, stop: &AtomicBool) -> Option<Called> {
    let output = ask(terminal.asks(), stop)?;
    terminal.read(&String::from_utf8_lossy(&output.stdout))
}

/// Have `terminal` give this process's tab the name `name`, or with `None` take it from what runs
/// in it again, unless `stop` is set first. Returns whether it did.
pub fn rename(terminal: &dyn Renames, name: Option<&str>, stop: &AtomicBool) -> bool {
    let command = name.map_or_else(|| terminal.releases(), |name| terminal.renames(name));
    ask(command, stop).is_some()
}

/// What `command` printed, when it succeeded in time and before `stop` was set.
fn ask(command: (OsString, Vec<OsString>), stop: &AtomicBool) -> Option<Output> {
    let (program, arguments) = command;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Group::new(command)
        .spawn()
        .ok()?
        .output_until(TIMEOUT, stop)
        .ok()?
        .filter(|output| output.status.success())
}

/// The terminal this process's tab is in, when it can rename the tab: tmux or Kitty, found as
/// [`detect`] finds them.
pub fn renames(
    variable: impl Fn(&str) -> Option<OsString>,
    ancestors: &[Ancestor],
) -> Option<Box<dyn Renames>> {
    if let Some(tmux) = Tmux::detect(&variable, ancestors) {
        return Some(Box::new(tmux));
    }
    Some(Box::new(Kitty::detect(&variable, ancestors)?))
}

/// Run `terminal`'s command for `tab` with the variables `environment`, unless `stop` is set
/// first.
///
/// # Errors
///
/// [`TabError`] when the terminal doesn't confirm the tab.
pub fn open(
    terminal: &dyn Terminal,
    tab: Tab<'_>,
    environment: &[(OsString, OsString)],
    stop: &AtomicBool,
) -> Result<(), TabError> {
    let name = terminal.name();
    let (program, arguments) = terminal.command(tab);
    let run = |source| TabError::Run {
        terminal: name,
        program: program.clone(),
        source,
    };
    let refused = |said| TabError::Refused {
        terminal: name,
        said,
    };
    // The recipient isn't the sender's session, nor does a Git hook's repository follow it.
    let environment: Vec<(OsString, OsString)> = environment
        .iter()
        .filter(|(name, _)| {
            !Caller::MARKERS
                .iter()
                .chain(&LOCATION_VARIABLES)
                .chain(&crate::app::SESSION_VARIABLES)
                .any(|dropped| name == dropped)
        })
        .cloned()
        .collect();
    // The job TJ runs its client in would end the terminal with the sender's session, so the
    // desktop's own process starts it.
    #[cfg(windows)]
    if terminal.may_stay() {
        let path = environment
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
            .map(|(_, value)| value);
        let folder = std::env::current_dir().unwrap_or_default();
        let found = which::which_in(&program, path, folder)
            .map_err(|error| run(std::io::Error::new(std::io::ErrorKind::NotFound, error)))?;
        let folder = tab.script.path().parent().unwrap_or(tab.script.path());
        let script =
            Script::starting(folder, &found, &arguments).map_err(|source| TabError::Start {
                terminal: name,
                source,
            })?;
        let tab = Tab {
            title: tab.title,
            script: &script,
        };
        return open(&System::Explorer, tab, &environment, stop);
    }
    let mut command = Command::new(&program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .env_clear()
        .envs(environment);
    if terminal.may_stay() {
        command.stdout(Stdio::null()).stderr(Stdio::null());
        let mut wrapped = CommandWrap::from(command);
        // In a session of its own and left without a parent, it outlives the sender's.
        #[cfg(unix)]
        wrapped.wrap(process_wrap::std::ProcessSession);
        let mut child = wrapped.spawn().map_err(run)?;
        let deadline = Instant::now() + SETTLE;
        while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
            if let Some(status) = child.try_wait().map_err(run)? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(refused(format!("{} gave {status}", program.display())))
                };
            }
            thread::sleep(POLL);
        }
        return Ok(());
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let output = Group::new(command)
        .spawn()
        .map_err(run)?
        .output_until(TIMEOUT, stop)
        .map_err(run)?
        .ok_or(TabError::Unconfirmed { terminal: name })?;
    if terminal.confirms(&output) {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).brief();
    Err(refused(if said.is_empty() {
        format!("{} gave {}", program.display(), output.status)
    } else {
        said
    }))
}

/// The terminals to try, best first, from the environment as `variable` reads it and
/// `ancestors`, the processes this one runs under: the terminal it runs in, where that takes a
/// command to open a tab, then the user's default. Every program passes its variables on to
/// what it starts, so each terminal is also looked for among the ancestors.
pub fn detect(
    variable: impl Fn(&str) -> Option<OsString>,
    ancestors: &[Ancestor],
) -> (Vec<Box<dyn Terminal>>, Result<(), system::MissingError>) {
    let mut found: Vec<Box<dyn Terminal>> = Vec::new();
    // tmux first: it runs inside another terminal.
    if let Some(tmux) = Tmux::detect(&variable, ancestors) {
        found.push(Box::new(tmux));
    }
    if let Some(kitty) = Kitty::detect(&variable, ancestors) {
        found.push(Box::new(kitty));
    }
    if let Some(ghostty) = Ghostty::detect(&variable, ancestors) {
        found.push(Box::new(ghostty));
    }
    let system = System::detect(&variable).map(|system| found.push(Box::new(system)));
    (found, system)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The program and arguments that open a tab titled `Fix C#` in `terminal`.
    pub(super) fn opened(terminal: &impl Terminal) -> Vec<String> {
        let script = Script::at("/s x/id.command".into());
        let (program, arguments) = terminal.command(Tab {
            title: "Fix C#",
            script: &script,
        });
        std::iter::once(program)
            .chain(arguments)
            .map(|argument| argument.into_string().unwrap())
            .collect()
    }

    /// A command of the user's that runs what it is given, as a terminal does.
    #[cfg(unix)]
    struct Direct(&'static str);

    #[cfg(unix)]
    impl Terminal for Direct {
        fn name(&self) -> &'static str {
            "a test"
        }

        fn command(&self, tab: Tab<'_>) -> (OsString, Vec<OsString>) {
            (self.0.into(), tab.script.words())
        }

        fn may_stay(&self) -> bool {
            true
        }
    }

    /// The tab's command gets its variables whole, and still runs once `open` has returned.
    #[cfg(unix)]
    #[test]
    fn a_command_that_is_the_terminal_is_left_running() {
        let root = tempfile::tempdir().unwrap();
        let said = root.path().join("it's said");
        let command = [
            "sh".into(),
            "-c".into(),
            r#"printf %s "$PROBE$T3CODE_THREAD_ID$T3CODE_CLI_PATH" > "$0"; sleep 4; : > "$0.end""#
                .into(),
            said.clone().into_os_string(),
        ];
        let script = Script::write(
            root.path(),
            "T",
            &command,
            &[("PROBE".into(), Some("a 'b' $c".into()))],
        )
        .unwrap();
        let tab = Tab {
            title: "T",
            script: &script,
        };

        let environment: Vec<_> = std::env::vars_os()
            .chain(crate::app::SESSION_VARIABLES.map(|name| (name.into(), "sender".into())))
            .collect();

        open(&Direct("env"), tab, &environment, &AtomicBool::new(false)).unwrap();

        let end = root.path().join("it's said.end");
        assert!(!end.exists(), "open waited for the terminal");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !end.exists() && Instant::now() < deadline {
            thread::sleep(POLL);
        }
        assert!(end.exists(), "the terminal was ended with open");
        assert_eq!(std::fs::read_to_string(&said).unwrap(), "a 'b' $c");
        assert!(matches!(
            open(&Direct("false"), tab, &environment, &AtomicBool::new(false)),
            Err(TabError::Refused { .. })
        ));
    }
}
