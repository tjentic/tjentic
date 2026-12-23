use std::{ffi::OsString, process::Output};

use super::{Tab, Terminal};

/// The Kitty window a command runs in, reachable through its remote control socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kitty {
    socket: OsString,
    window: u64,
}

impl Kitty {
    /// The window this process runs in, from `KITTY_LISTEN_ON` and `KITTY_WINDOW_ID` as
    /// `variable` reads them; `None` outside Kitty or without its remote control.
    pub fn from_environment(variable: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let socket = variable("KITTY_LISTEN_ON").filter(|socket| !socket.is_empty())?;
        let window = variable("KITTY_WINDOW_ID")?.to_str()?.parse().ok()?;
        Some(Self { socket, window })
    }
}

impl Terminal for Kitty {
    fn name(&self) -> &'static str {
        "Kitty"
    }

    fn command(&self, tab: &Tab<'_>) -> (OsString, Vec<OsString>) {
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
        for pair in tab.pairs() {
            arguments.extend(["--env".into(), pair]);
        }
        // The tab stays open after the client exits, so its last words can be read.
        arguments.push("--hold".into());
        arguments.extend(tab.command.iter().cloned());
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
    use super::{super::tests::opened, *};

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
        let kitty = Kitty {
            socket: "unix:/k".into(),
            window: 7,
        };

        assert_eq!(
            opened(&kitty),
            [
                "kitten",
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
                "/w x",
                "--env",
                "PATH=/bin:/a b",
                "--hold",
                "tj",
                "claude",
            ]
        );
    }
}
