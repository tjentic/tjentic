use std::{
    ffi::OsString,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};

use super::{Renames, TIMEOUT, Tab, Terminal};
use crate::{command::Group, processes::Ancestor};

/// tmux, whose windows are its tabs, for a command that runs in one of its panes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tmux {
    pane: OsString,
}

impl Tmux {
    /// tmux, when the pane of the `TMUX_PANE` that `variable` reads runs one of `ancestors`.
    /// The `tmux` command reads that variable and `TMUX` itself, for the server to ask and the
    /// window the new one follows.
    pub fn detect(
        variable: impl Fn(&str) -> Option<OsString>,
        ancestors: &[Ancestor],
    ) -> Option<Self> {
        variable("TMUX").filter(|server| !server.is_empty())?;
        let pane = variable("TMUX_PANE")?;
        let mut command = Command::new("tmux");
        command
            .args(["display-message", "-p", "-t"])
            .arg(&pane)
            .arg("#{pane_pid}")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let output = Group::new(command)
            .spawn()
            .ok()?
            .output_until(TIMEOUT, &AtomicBool::new(false))
            .ok()??;
        let shell: u32 = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .ok()?;
        ancestors
            .iter()
            .any(|ancestor| ancestor.pid == shell)
            .then_some(Self { pane })
    }

    /// `title` as a word tmux takes as it is: it expands `#` in a name, `#(...)` by running it,
    /// and ends a command at a word's last `;`.
    fn word(title: &str) -> String {
        let mut title = title.replace('#', "##");
        if title.ends_with(';') {
            title.insert(title.len() - 1, '\\');
        }
        title
    }
}

impl Terminal for Tmux {
    fn name(&self) -> &'static str {
        "tmux"
    }

    fn command(&self, tab: Tab<'_>) -> (OsString, Vec<OsString>) {
        let mut arguments: Vec<OsString> = vec![
            "new-window".into(),
            "-a".into(),
            "-n".into(),
            Self::word(tab.title).into(),
        ];
        arguments.extend(tab.script.words());
        ("tmux".into(), arguments)
    }
}

impl Renames for Tmux {
    fn asks(&self) -> (OsString, Vec<OsString>) {
        let mut arguments: Vec<OsString> = ["display-message", "-p", "-t"].map(Into::into).into();
        arguments.extend([self.pane.clone(), "#{window_name}".into()]);
        ("tmux".into(), arguments)
    }

    fn read(&self, said: &str) -> Option<String> {
        said.lines().next().map(str::to_owned)
    }

    fn renames(&self, name: &str) -> (OsString, Vec<OsString>) {
        let arguments = vec![
            "rename-window".into(),
            "-t".into(),
            self.pane.clone(),
            Self::word(name).into(),
        ];
        ("tmux".into(), arguments)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{super::script::Script, *};

    #[test]
    fn a_title_reaches_tmux_with_nothing_for_it_to_run_or_end_at() {
        let script = Script::at("/s x/id.command".into());
        let title = |title| {
            let (_, arguments) = Tmux { pane: "%1".into() }.command(Tab {
                title,
                script: &script,
            });
            arguments[3].clone()
        };

        assert_eq!(title("Fix #(touch /tmp/x)"), "Fix ##(touch /tmp/x)");
        assert_eq!(title("Fix; it;"), r"Fix; it\;");
    }
    #[test]
    fn its_own_window_is_renamed_with_its_items_as_they_are() {
        let tmux = Tmux { pane: "%1".into() };

        assert_eq!(
            tmux.renames("#620 Fix").1,
            ["rename-window", "-t", "%1", "##620 Fix"].map(OsString::from)
        );
        assert_eq!(tmux.read("#620 Fix\n").as_deref(), Some("#620 Fix"));
    }
}
