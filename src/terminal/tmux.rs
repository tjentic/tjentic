use std::ffi::{OsStr, OsString};

use super::{Tab, Terminal};

/// tmux, whose windows are its tabs, for a command that runs in one of its panes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tmux;

impl Tmux {
    /// tmux, when `variable` reads the `TMUX` and `TMUX_PANE` it sets for each pane. The `tmux`
    /// command reads both itself, for the server to ask and the window the new one follows.
    pub fn from_environment(variable: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        variable("TMUX").filter(|server| !server.is_empty())?;
        variable("TMUX_PANE").filter(|pane| !pane.is_empty())?;
        Some(Self)
    }

    /// `argument` as tmux reads it whole: one that ends in `;` would otherwise end the command.
    fn whole(argument: &OsStr) -> OsString {
        match argument.to_str().and_then(|text| text.strip_suffix(';')) {
            Some(text) => format!("{text}\\;").into(),
            None => argument.to_owned(),
        }
    }
}

impl Terminal for Tmux {
    fn name(&self) -> &'static str {
        "tmux"
    }

    fn command(&self, tab: &Tab<'_>) -> (OsString, Vec<OsString>) {
        let mut arguments: Vec<OsString> = vec![
            "new-window".into(),
            "-a".into(),
            "-n".into(),
            Self::whole(tab.title.as_ref()),
            "-c".into(),
            Self::whole(tab.folder.as_ref()),
        ];
        for pair in tab.pairs() {
            arguments.extend(["-e".into(), Self::whole(&pair)]);
        }
        arguments.push("--".into());
        arguments.extend(tab.command.iter().map(|argument| Self::whole(argument)));
        // The window stays open after the client exits, so its last words can be read. The new
        // window is the current one for the command after it.
        arguments.extend([";", "set-option", "-w", "remain-on-exit", "on"].map(OsString::from));
        ("tmux".into(), arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::opened, *};

    #[test]
    fn the_window_opens_after_the_pane_s_own_and_stays_open() {
        assert_eq!(
            opened(&Tmux),
            [
                "tmux",
                "new-window",
                "-a",
                "-n",
                "Parser review",
                "-c",
                "/w x",
                "-e",
                "PATH=/bin:/a b",
                "--",
                "tj",
                "claude",
                ";",
                "set-option",
                "-w",
                "remain-on-exit",
                "on",
            ]
        );
    }

    #[test]
    fn an_argument_ending_in_a_semicolon_stays_an_argument() {
        assert_eq!(Tmux::whole("a;b;".as_ref()), "a;b\\;");
        assert_eq!(Tmux::whole("a;b".as_ref()), "a;b");
    }
}
