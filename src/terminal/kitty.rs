use std::{ffi::OsString, process::Output};

use super::{Tab, Terminal};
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
}
