//! Kitty's remote control, as a handoff opens the recipient's tab beside the sender's.

use std::{
    ffi::OsString,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

use thiserror::Error;

use crate::{command::Group, excerpt::StrExt as _};

/// How long Kitty has to confirm a new tab.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The Kitty window a command runs in, reachable through its remote control socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kitty {
    socket: OsString,
    window: u64,
}

/// A tab to open.
#[derive(Debug)]
pub struct Tab<'a> {
    /// The folder it starts in.
    pub folder: &'a Path,
    /// Its title.
    pub title: &'a str,
    /// The program it runs, and its arguments.
    pub command: &'a [OsString],
    /// Variables it gets, beyond Kitty's own environment.
    pub environment: &'a [(OsString, OsString)],
}

/// Kitty didn't open the tab.
#[derive(Debug, Error)]
pub enum TabError {
    /// `kitten` couldn't be run.
    #[error("cannot run kitten to open a Kitty tab")]
    Run(#[source] std::io::Error),
    /// Kitty didn't answer in time. The tab may have opened.
    #[error("Kitty did not confirm the recipient's tab within {} seconds; check for it before retrying", TIMEOUT.as_secs())]
    Unconfirmed,
    /// Kitty refused.
    #[error("Kitty could not open the recipient's tab: {0}")]
    Refused(String),
}

impl Kitty {
    /// The window this process runs in, from `KITTY_LISTEN_ON` and `KITTY_WINDOW_ID` as
    /// `variable` reads them; `None` outside Kitty or without its remote control.
    pub fn from_environment(variable: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let socket = variable("KITTY_LISTEN_ON").filter(|socket| !socket.is_empty())?;
        let window = variable("KITTY_WINDOW_ID")?.to_str()?.parse().ok()?;
        Some(Self { socket, window })
    }

    /// The `kitten` arguments that open `tab` beside this window.
    pub fn arguments(&self, tab: &Tab<'_>) -> Vec<OsString> {
        let mut arguments: Vec<OsString> = vec![
            "@".into(),
            "--to".into(),
            self.socket.clone(),
            "launch".into(),
            "--type".into(),
            "tab".into(),
            "--match".into(),
            format!("window_id:{}", self.window).into(),
            "--tab-title".into(),
            tab.title.into(),
            "--cwd".into(),
            tab.folder.into(),
        ];
        for (name, value) in tab.environment {
            let mut pair = name.clone();
            pair.push("=");
            pair.push(value);
            arguments.extend([OsString::from("--env"), pair]);
        }
        // The tab stays open after the client exits, so its last words can be read.
        arguments.push("--hold".into());
        arguments.extend(tab.command.iter().cloned());
        arguments
    }

    /// Open `tab` beside this window, unless `stop` is set first.
    ///
    /// # Errors
    ///
    /// [`TabError`] when Kitty doesn't confirm the tab.
    pub fn open(&self, tab: &Tab<'_>, stop: &AtomicBool) -> Result<(), TabError> {
        let mut command = Command::new("kitten");
        command
            .args(self.arguments(tab))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = Group::new(command)
            .spawn()
            .map_err(TabError::Run)?
            .output_until(TIMEOUT, stop)
            .map_err(TabError::Run)?
            .ok_or(TabError::Unconfirmed)?;
        let window = String::from_utf8_lossy(&output.stdout);
        if output.status.success() && window.trim().parse::<u64>().is_ok() {
            return Ok(());
        }
        Err(TabError::Refused(
            String::from_utf8_lossy(&output.stderr).brief(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_kitty_or_without_a_window_there_is_no_terminal() {
        assert_eq!(Kitty::from_environment(|_| None), None);
        assert_eq!(
            Kitty::from_environment(|name| (name == "KITTY_LISTEN_ON").then(|| "unix:/k".into())),
            None
        );
    }

    #[test]
    fn the_tab_opens_beside_the_window_with_its_title_folder_and_variables() {
        let kitty = Kitty::from_environment(|name| match name {
            "KITTY_LISTEN_ON" => Some("unix:/k".into()),
            "KITTY_WINDOW_ID" => Some("7".into()),
            _ => None,
        })
        .unwrap();
        let command = [OsString::from("tj"), OsString::from("claude")];
        let environment = [(OsString::from("PATH"), OsString::from("/bin"))];

        let arguments = kitty.arguments(&Tab {
            folder: Path::new("/w"),
            title: "Parser review",
            command: &command,
            environment: &environment,
        });

        let text: Vec<&str> = arguments.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(
            text,
            [
                "@",
                "--to",
                "unix:/k",
                "launch",
                "--type",
                "tab",
                "--match",
                "window_id:7",
                "--tab-title",
                "Parser review",
                "--cwd",
                "/w",
                "--env",
                "PATH=/bin",
                "--hold",
                "tj",
                "claude",
            ]
        );
    }
}
