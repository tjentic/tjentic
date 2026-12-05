//! Kitty, through its remote control: `kitten @`, which reaches the Kitty that runs it, or the one
//! `KITTY_LISTEN_ON` names.

use std::{
    collections::HashMap,
    ffi::OsStr,
    io,
    path::PathBuf,
    process::{Command, Output},
};

use serde::Deserialize;
use thiserror::Error;

/// Kitty's remote control did not do what was asked.
#[derive(Debug, Error)]
pub enum Error {
    /// `kitten` could not be started.
    #[error("could not run kitten")]
    Run(#[source] io::Error),
    /// Kitty refused, as when remote control is off or no Kitty is reachable.
    #[error("kitty refused: {0}")]
    Refused(String),
    /// Kitty's answer was not the JSON TJ expects.
    #[error("unreadable answer from kitty")]
    Answer(#[source] serde_json::Error),
}

/// A Kitty tab's id, unique within its Kitty instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub u64);

/// A process running in a Kitty window.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Process {
    /// Its id.
    pub pid: u32,
    /// Its command line.
    #[serde(default)]
    pub cmdline: Vec<String>,
}

/// A window inside a tab.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Window {
    /// The process Kitty started in it.
    pub pid: u32,
    /// Its working folder.
    pub cwd: PathBuf,
    /// The command Kitty started in it.
    #[serde(default)]
    pub cmdline: Vec<String>,
    /// The processes in its foreground process group.
    #[serde(default)]
    pub foreground_processes: Vec<Process>,
    /// The variables set on it with `--var`.
    #[serde(default)]
    pub user_vars: HashMap<String, String>,
}

/// A Kitty tab.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Tab {
    /// Its id.
    pub id: TabId,
    /// Its title.
    pub title: String,
    /// Its windows.
    #[serde(default)]
    pub windows: Vec<Window>,
}

#[derive(Deserialize)]
struct OsWindow {
    #[serde(default)]
    tabs: Vec<Tab>,
}

/// The Kitty instance this process can reach.
pub struct Kitty;

impl Kitty {
    /// Whether this process runs inside Kitty, which can then be reached.
    pub fn reachable() -> bool {
        std::env::var_os("KITTY_LISTEN_ON").is_some() || std::env::var_os("KITTY_PID").is_some()
    }

    fn run<I, S>(args: I) -> Result<Output, Error>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let output = Command::new("kitten")
            .arg("@")
            .args(args)
            .output()
            .map_err(Error::Run)?;
        if output.status.success() {
            Ok(output)
        } else {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Err(Error::Refused(message))
        }
    }

    /// Every tab in every window, in Kitty's order.
    pub fn tabs(&self) -> Result<Vec<Tab>, Error> {
        let output = Self::run(["ls"])?;
        let windows: Vec<OsWindow> =
            serde_json::from_slice(&output.stdout).map_err(Error::Answer)?;
        Ok(windows.into_iter().flat_map(|w| w.tabs).collect())
    }

    /// Switch to a tab.
    pub fn focus(&self, tab: TabId) -> Result<(), Error> {
        Self::run(["focus-tab", "--match", &format!("id:{}", tab.0)]).map(drop)
    }

    /// Open a tab first in the window, titled `title`, with `var` set on it, running `command`,
    /// and switch to it if `focus`.
    pub fn open_first(
        &self,
        title: &str,
        var: &str,
        focus: bool,
        command: &[&OsStr],
    ) -> Result<(), Error> {
        let mut args: Vec<&OsStr> = [
            "launch",
            "--type=tab",
            "--location=first",
            "--tab-title",
            title,
            "--var",
            var,
        ]
        .into_iter()
        .map(OsStr::new)
        .collect();
        if !focus {
            args.push(OsStr::new("--dont-take-focus"));
        }
        args.push(OsStr::new("--"));
        args.extend(command);
        Self::run(args).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tabs_windows_and_their_foreground_processes() {
        let answer = r#"[{"id":1,"tabs":[{"id":44,"title":"tjentic#318 tj status data",
            "windows":[{"id":45,"pid":464603,"cwd":"/w","cmdline":["kitten","run-shell"],
            "foreground_processes":[{"pid":467663,"cmdline":["claude"],"cwd":"/w"}],
            "user_vars":{"tj_dashboard":"1"},"extra":true}]}]}]"#;
        let windows: Vec<OsWindow> = serde_json::from_str(answer).unwrap();
        let tab = &windows[0].tabs[0];
        assert_eq!(tab.id, TabId(44));
        assert_eq!(tab.title, "tjentic#318 tj status data");
        assert_eq!(tab.windows[0].pid, 464_603);
        assert_eq!(tab.windows[0].foreground_processes[0].pid, 467_663);
        assert_eq!(tab.windows[0].user_vars["tj_dashboard"], "1");
    }
}
