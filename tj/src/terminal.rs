use std::{
    env,
    process::{Command, Stdio},
    time::Duration,
};

use serde::Deserialize;
use thiserror::Error;

use crate::{
    child::ChildExt,
    domain::session::ports::{Cause, Opening, TabError, Tabs},
};

/// How long Kitty may take to answer one remote-control command.
const ANSWER: Duration = Duration::from_secs(10);

/// The variables a tab inherits from the TJ that opens it, so it uses the same state and client
/// folders, scratch ones in a test, as that TJ does.
const FORWARDED: [&str; 7] = [
    "PATH",
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "LOCALAPPDATA",
    "APPDATA",
];

/// A Kitty window, by the numeric ID Kitty reports in `KITTY_WINDOW_ID`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Window(u32);

/// `KITTY_WINDOW_ID` names no window.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("KITTY_WINDOW_ID is `{0}`, not a window number")]
pub struct WindowError(String);

impl Window {
    /// The window an environment variable names, or why it names none.
    pub fn parse(text: &str) -> Result<Self, WindowError> {
        text.parse()
            .map(Self)
            .map_err(|_| WindowError(text.to_owned()))
    }

    /// The window's number.
    pub fn get(self) -> u32 {
        self.0
    }
}

/// One window of `kitten @ ls`.
#[derive(Deserialize)]
struct Listed {
    id: u32,
}

/// One tab of `kitten @ ls`.
#[derive(Deserialize)]
struct ListedTab {
    windows: Vec<Listed>,
}

/// One OS window of `kitten @ ls`.
#[derive(Deserialize)]
struct ListedOs {
    tabs: Vec<ListedTab>,
}

/// Where Kitty listens for remote control, and the window TJ runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    socket: String,
    window: Window,
}

/// The Kitty window TJ runs in, driven through `kitten @`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kitty {
    /// The window, or what the environment lacks to name one: a refusal when a tab is wanted,
    /// not when none is.
    target: Result<Target, String>,
    environment: Vec<(String, String)>,
}

impl Kitty {
    /// The window `KITTY_LISTEN_ON` and `KITTY_WINDOW_ID` name, forwarding the variables a tab
    /// inherits. A window the environment doesn't name is reported once a tab is wanted.
    pub fn from_environment() -> Self {
        let target = env::var("KITTY_LISTEN_ON")
            .ok()
            .filter(|socket| !socket.is_empty())
            .ok_or_else(|| "KITTY_LISTEN_ON is not set".to_owned())
            .and_then(|socket| {
                let window = env::var("KITTY_WINDOW_ID")
                    .map_err(|_| "KITTY_WINDOW_ID is not set".to_owned())?;
                Ok(Target {
                    socket,
                    window: Window::parse(&window).map_err(|error| error.to_string())?,
                })
            });
        let environment = FORWARDED
            .iter()
            .filter_map(|name| Some(((*name).to_owned(), env::var(name).ok()?)))
            .collect();
        Self {
            target,
            environment,
        }
    }

    /// The window to drive.
    fn target(&self) -> Result<&Target, TabError> {
        self.target
            .as_ref()
            .map_err(|missing| TabError::NoTerminal(missing.clone()))
    }

    /// Run `kitten @ --to <socket>` with `arguments`, and what it printed.
    fn remote(target: &Target, arguments: &[String]) -> Result<Vec<u8>, Cause> {
        let mut child = Command::new("kitten")
            .args(["@", "--to", &target.socket])
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let output = child
            .output_within(ANSWER)?
            .ok_or("Kitty did not answer in time")?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr)
                .trim()
                .to_owned()
                .into());
        }
        Ok(output.stdout)
    }
}

impl Tabs for Kitty {
    fn check(&self) -> Result<(), TabError> {
        let target = self.target()?;
        let listing = Self::remote(target, &["ls".to_owned()]).map_err(TabError::Launch)?;
        let windows: Vec<ListedOs> =
            serde_json::from_slice(&listing).map_err(|e| TabError::Launch(Box::new(e)))?;
        let listed = windows
            .iter()
            .flat_map(|os| &os.tabs)
            .flat_map(|tab| &tab.windows)
            .any(|window| window.id == target.window.get());
        if listed {
            Ok(())
        } else {
            Err(TabError::WindowGone {
                window: target.window.get(),
            })
        }
    }

    fn open(&self, opening: &Opening) -> Result<(), TabError> {
        let target = self.target()?;
        let mut arguments: Vec<String> = [
            "launch",
            "--type=tab",
            "--match",
            &format!("window_id:{}", target.window.get()),
            "--cwd",
            &opening.folder.to_string_lossy(),
            "--tab-title",
            &opening.title,
            "--var",
            &format!("tj_session={}", opening.session),
            "--keep-focus",
        ]
        .map(str::to_owned)
        .to_vec();
        for (name, value) in &self.environment {
            arguments.push("--env".to_owned());
            arguments.push(format!("{name}={value}"));
        }
        arguments.push("--".to_owned());
        arguments.extend(opening.command.iter().cloned());
        let printed = Self::remote(target, &arguments).map_err(TabError::Launch)?;
        // Kitty prints the new window's number, and nothing else, once it has opened the tab.
        if String::from_utf8_lossy(&printed)
            .trim()
            .parse::<u32>()
            .is_ok()
        {
            Ok(())
        } else {
            Err(TabError::Launch(
                "Kitty did not report the new window".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_a_number() {
        assert_eq!(Window::parse("7").unwrap().get(), 7);
        for bad in ["", "-1", "seven", "7 ", "window_id:7"] {
            assert_eq!(
                Window::parse(bad).unwrap_err(),
                WindowError(bad.to_owned()),
                "{bad}"
            );
        }
    }

    #[test]
    fn kittys_listing_names_each_window_of_each_tab() {
        let listing =
            r#"[{"id":1,"tabs":[{"id":2,"windows":[{"id":3,"cmdline":["x"]},{"id":4}]}]}]"#;
        let windows: Vec<ListedOs> = serde_json::from_str(listing).unwrap();
        let ids: Vec<u32> = windows
            .iter()
            .flat_map(|os| &os.tabs)
            .flat_map(|tab| &tab.windows)
            .map(|window| window.id)
            .collect();
        assert_eq!(ids, [3, 4]);
    }
}
