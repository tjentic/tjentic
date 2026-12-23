use std::ffi::{OsStr, OsString};

use super::{Tab, Terminal, template::SliceExt as _};

/// The script that opens a tab on macOS, where Ghostty takes one only from `AppleScript`.
const SCRIPT: &str = include_str!("ghostty.applescript");

/// The Ghostty terminal a command runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ghostty {
    /// On macOS, from version 1.3: the processes this one runs under, itself first, one of which
    /// is the foreground process of its terminal.
    MacOs(Vec<u32>),
    /// Elsewhere, through `ghostty +new-tab`: the surface this process runs in.
    Gtk(OsString),
}

impl Ghostty {
    /// The terminal this process runs in, from `TERM_PROGRAM` and `GHOSTTY_SURFACE_ID` as
    /// `variable` reads them, and `ancestors`, the processes it runs under.
    pub fn from_environment(
        variable: impl Fn(&str) -> Option<OsString>,
        ancestors: impl FnOnce() -> Vec<u32>,
    ) -> Option<Self> {
        variable("TERM_PROGRAM").filter(|program| program == "ghostty")?;
        if cfg!(target_os = "macos") {
            return Some(Self::MacOs(ancestors()));
        }
        variable("GHOSTTY_SURFACE_ID").map(Self::Gtk)
    }
}

impl Terminal for Ghostty {
    fn name(&self) -> &'static str {
        "Ghostty"
    }

    fn command(&self, tab: &Tab<'_>) -> (OsString, Vec<OsString>) {
        match self {
            Self::MacOs(ancestors) => {
                let ancestors: Vec<String> = ancestors.iter().map(u32::to_string).collect();
                let mut arguments: Vec<OsString> = vec![
                    "-e".into(),
                    SCRIPT.into(),
                    ancestors.join("\n").into(),
                    tab.folder.into(),
                    tab.command.quoted().into(),
                    tab.title.into(),
                ];
                arguments.extend(tab.pairs());
                ("osascript".into(), arguments)
            }
            Self::Gtk(surface) => {
                let option = |name: &str, value: &OsStr| {
                    let mut option = OsString::from(name);
                    option.push(value);
                    option
                };
                let mut arguments = vec![
                    "+new-tab".into(),
                    option("--surface-id=", surface),
                    option("--working-directory=", tab.folder.as_ref()),
                    option("--title=", tab.title.as_ref()),
                    "-e".into(),
                ];
                arguments.extend(tab.command_with_environment());
                ("ghostty".into(), arguments)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::opened, *};

    #[test]
    fn another_terminal_program_is_not_ghostty() {
        assert_eq!(
            Ghostty::from_environment(|_| Some("tmux".into()), Vec::new),
            None
        );
    }

    #[test]
    fn on_macos_the_script_gets_the_processes_folder_command_title_and_variables() {
        let arguments = opened(&Ghostty::MacOs(vec![12, 7]));

        assert_eq!(arguments[..2], ["osascript", "-e"]);
        assert_eq!(
            arguments[3..],
            [
                "12\n7",
                "/w x",
                "tj claude",
                "Parser review",
                "PATH=/bin:/a b"
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn elsewhere_the_tab_opens_beside_the_surface_and_env_sets_the_variables() {
        assert_eq!(
            opened(&Ghostty::Gtk("0x7".into())),
            [
                "ghostty",
                "+new-tab",
                "--surface-id=0x7",
                "--working-directory=/w x",
                "--title=Parser review",
                "-e",
                "env",
                "PATH=/bin:/a b",
                "tj",
                "claude",
            ]
        );
    }
}
