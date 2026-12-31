//! Uses Kitty's remote control to open handoff tabs and manage the current tab's title.

use std::{ffi::OsString, process::Output};

use serde::Deserialize;

use super::{Called, Renames, Tab, Terminal};
use crate::processes::Ancestor;

/// The Kitty window a command runs in, reachable through its remote control socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kitty {
    socket: OsString,
    window: u64,
}

impl Kitty {
    /// The window this process runs in, from `KITTY_LISTEN_ON` and `KITTY_WINDOW_ID` as
    /// `variable` reads them, when the Kitty of `KITTY_PID` is among `ancestors`; `None` outside
    /// Kitty or without its remote control.
    pub fn detect(
        variable: impl Fn(&str) -> Option<OsString>,
        ancestors: &[Ancestor],
    ) -> Option<Self> {
        let number = |name| variable(name)?.to_str()?.parse::<u64>().ok();
        let kitty = number("KITTY_PID")?;
        ancestors
            .iter()
            .find(|ancestor| u64::from(ancestor.pid) == kitty)?;
        Some(Self {
            socket: variable("KITTY_LISTEN_ON").filter(|socket| !socket.is_empty())?,
            window: number("KITTY_WINDOW_ID")?,
        })
    }
}

impl Terminal for Kitty {
    fn name(&self) -> &'static str {
        "Kitty"
    }

    fn command(&self, tab: Tab<'_>) -> (OsString, Vec<OsString>) {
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
        ];
        arguments.extend(tab.script.words());
        ("kitten".into(), arguments)
    }

    /// Kitty answers with the new window's number.
    fn confirms(&self, output: &Output) -> bool {
        output.status.success()
            && String::from_utf8_lossy(&output.stdout)
                .trim()
                .parse::<u64>()
                .is_ok()
    }
}

/// One of Kitty's windows of the desktop, as `kitten @ ls` gives it.
#[derive(Deserialize)]
struct Desktop {
    tabs: Vec<Listed>,
}

/// One of its tabs.
#[derive(Deserialize)]
struct Listed {
    title: String,
    /// Whether it was given that title. A Kitty that doesn't say leaves the title to tell.
    title_overridden: Option<bool>,
    #[serde(default)]
    windows: Vec<Shown>,
}

/// One of a tab's windows.
#[derive(Deserialize)]
struct Shown {
    id: u64,
    title: String,
}

impl Kitty {
    /// `kitten`'s arguments that send this Kitty the remote control `command`.
    fn control(&self, command: &[&str]) -> (OsString, Vec<OsString>) {
        let mut arguments: Vec<OsString> = vec!["@".into(), "--to".into(), self.socket.clone()];
        arguments.extend(command.iter().map(OsString::from));
        ("kitten".into(), arguments)
    }
}

impl Renames for Kitty {
    fn asks(&self) -> (OsString, Vec<OsString>) {
        self.control(&["ls", "--match", &format!("id:{}", self.window)])
    }

    /// Only the tab with the window is listed.
    fn read(&self, said: &str) -> Option<Called> {
        let desktops: Vec<Desktop> = serde_json::from_str(said).ok()?;
        let tab = desktops.into_iter().next()?.tabs.into_iter().next()?;
        let window = tab
            .windows
            .into_iter()
            .find(|shown| shown.id == self.window);
        let window = window.map(|shown| shown.title);
        Some(Called {
            given: tab
                .title_overridden
                .unwrap_or_else(|| window.as_ref() != Some(&tab.title)),
            name: tab.title,
            window,
        })
    }

    fn renames(&self, name: &str) -> (OsString, Vec<OsString>) {
        let window = format!("window_id:{}", self.window);
        self.control(&["set-tab-title", "--match", &window, "--", name])
    }

    /// An empty name is none.
    fn releases(&self) -> (OsString, Vec<OsString>) {
        self.renames("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kitty as found with these variables under the process 9.
    fn found(set: &[(&str, &str)]) -> Option<Kitty> {
        let ancestors = [Ancestor {
            pid: 9,
            name: "kitty".into(),
        }];
        Kitty::detect(
            |name| {
                set.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.into())
            },
            &ancestors,
        )
    }

    #[test]
    fn a_window_is_found_only_under_its_own_kitty_with_remote_control() {
        let window = ("KITTY_WINDOW_ID", "7");
        let socket = ("KITTY_LISTEN_ON", "unix:/k");

        assert_eq!(
            found(&[window, socket, ("KITTY_PID", "9")]),
            Some(Kitty {
                socket: "unix:/k".into(),
                window: 7
            })
        );
        assert_eq!(found(&[window, ("KITTY_PID", "9")]), None);
        // Another terminal started from a Kitty window keeps its variables.
        assert_eq!(found(&[window, socket, ("KITTY_PID", "8")]), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_tab_opens_beside_the_window_with_its_title() {
        let kitty = Kitty {
            socket: "unix:/k".into(),
            window: 7,
        };

        assert_eq!(
            super::super::tests::opened(&kitty)[4..],
            [
                "launch",
                "--type",
                "tab",
                "--match",
                "window_id:7",
                "--tab-title",
                "Fix C#",
                "sh",
                "/s x/id.command",
            ]
        );
    }
    #[test]
    fn its_own_tab_is_read_and_renamed_by_the_window_in_it() {
        let kitty = Kitty {
            socket: "unix:/k".into(),
            window: 7,
        };

        let listed = r##"[{"id": 1, "tabs": [
            {"title": "#1 Fix", "title_overridden": true, "windows": [{"id": 7, "title": "Fix"}]}
        ]}]"##;
        assert_eq!(
            kitty.read(listed),
            Some(Called {
                name: "#1 Fix".into(),
                given: true,
                window: Some("Fix".into()),
            })
        );
        // Another split has the focus, so a tab with no name of its own shows that one's title.
        let split = r#"[{"id": 1, "tabs": [
            {"title": "htop", "title_overridden": false, "windows": [{"id": 7, "title": "Fix"}]}
        ]}]"#;
        assert_eq!(kitty.read(split).map(|called| called.given), Some(false));
        assert_eq!(kitty.read("[]"), None);
        assert_eq!(
            kitty.asks().1[3..],
            ["ls", "--match", "id:7"].map(OsString::from)
        );
        assert_eq!(
            kitty.renames("-x").1[3..],
            ["set-tab-title", "--match", "window_id:7", "--", "-x"].map(OsString::from)
        );
    }
}
