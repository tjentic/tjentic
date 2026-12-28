//! Opens a handoff in Ghostty using AppleScript on macOS or the Ghostty command on Linux.

use std::ffi::OsString;

use super::{Tab, Terminal, script::SliceExt as _};
use crate::processes::Ancestor;

/// Opens a tab on macOS, where Ghostty takes one only from `AppleScript`. Its arguments are the
/// process IDs TJ runs under, one a line, the command as a shell reads it, and the title. The
/// tab goes in the window whose terminal runs one of those processes.
const SCRIPT: &str = r#"on run argv
	set ancestors to paragraphs of item 1 of argv
	tell application id "com.mitchellh.ghostty"
		set ours to missing value
		repeat with candidate in windows
			repeat with surface in terminals of candidate
				if ancestors contains ((pid of surface) as text) then set ours to contents of candidate
			end repeat
		end repeat
		set settings to new surface configuration
		set command of settings to item 2 of argv
		if ours is missing value then
			set opened to new tab with configuration settings
		else
			set opened to new tab in ours with configuration settings
		end if
		-- The tab is open by now, so a failure here must not read as a refusal to open it.
		try
			set name override of opened to item 3 of argv
		end try
	end tell
end run
"#;

/// The Ghostty terminal a command runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ghostty {
    /// On macOS, from version 1.3: the processes this one runs under.
    MacOs(Vec<u32>),
    /// Elsewhere, through `ghostty +new-tab`: the surface this process runs in.
    Gtk(OsString),
}

impl Ghostty {
    /// The terminal this process runs in, when Ghostty is among `ancestors`, with the
    /// `TERM_PROGRAM` on macOS, or elsewhere the `GHOSTTY_SURFACE_ID`, that `variable` reads.
    pub fn detect(
        variable: impl Fn(&str) -> Option<OsString>,
        ancestors: &[Ancestor],
    ) -> Option<Self> {
        ancestors
            .iter()
            .find(|ancestor| ancestor.name == "ghostty")?;
        if cfg!(target_os = "macos") {
            variable("TERM_PROGRAM").filter(|program| program == "ghostty")?;
            let ancestors = ancestors.iter().map(|ancestor| ancestor.pid).collect();
            return Some(Self::MacOs(ancestors));
        }
        variable("GHOSTTY_SURFACE_ID").map(Self::Gtk)
    }
}

impl Terminal for Ghostty {
    fn name(&self) -> &'static str {
        "Ghostty"
    }

    fn command(&self, tab: Tab<'_>) -> (OsString, Vec<OsString>) {
        match self {
            Self::MacOs(ancestors) => {
                let ancestors: Vec<String> = ancestors.iter().map(u32::to_string).collect();
                let arguments = vec![
                    "-e".into(),
                    SCRIPT.into(),
                    ancestors.join("\n").into(),
                    tab.script.words().quoted(),
                    tab.title.into(),
                ];
                ("osascript".into(), arguments)
            }
            Self::Gtk(surface) => {
                let mut id = OsString::from("--surface-id=");
                id.push(surface);
                let mut arguments = vec![
                    "+new-tab".into(),
                    id,
                    format!("--title={}", tab.title).into(),
                    "-e".into(),
                ];
                arguments.extend(tab.script.words());
                ("ghostty".into(), arguments)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_started_from_ghostty_that_is_no_longer_under_it_is_not_in_it() {
        let ancestors = [Ancestor {
            pid: 9,
            name: "alacritty".into(),
        }];

        assert_eq!(
            Ghostty::detect(|_| Some("ghostty".into()), &ancestors),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn each_platform_s_command_runs_the_script_under_the_title() {
        let mac = super::super::tests::opened(&Ghostty::MacOs(vec![12, 7]));
        let gtk = super::super::tests::opened(&Ghostty::Gtk("0x7".into()));

        assert_eq!(mac[3..], ["12\n7", "sh '/s x/id.command'", "Fix C#"]);
        assert_eq!(
            gtk,
            [
                "ghostty",
                "+new-tab",
                "--surface-id=0x7",
                "--title=Fix C#",
                "-e",
                "sh",
                "/s x/id.command"
            ]
        );
    }
}
