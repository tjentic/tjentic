//! The two clients, at the versions `clients.toml` pins, started in print mode.

use std::{fs, path::Path};

use serde_json::Value;

use super::profile::{self, Profile};

#[derive(Clone, Copy, Debug)]
pub(super) enum Client {
    Claude,
    Codex,
}

/// A finished print-mode turn.
pub(super) struct Turn {
    /// The conversation's ID, as the client's history records it.
    pub(super) session: String,
}

impl Client {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    /// The version `clients.toml` pins.
    fn pin(self) -> String {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("clients.toml");
        let pins: toml::Table = fs::read_to_string(file).unwrap().parse().unwrap();
        pins[self.name()].as_str().unwrap().to_owned()
    }

    /// Fails unless the client on `PATH` is the pinned version, since a case's result says
    /// nothing about any other.
    fn check_pin(self, profile: &Profile) {
        let mut command = profile.command(self.name());
        command.arg("--version");
        let output = profile::run(command);
        let reported = profile::succeeded(&output, &format!("{} --version", self.name()));
        let pin = self.pin();
        assert!(
            reported.split_whitespace().any(|word| word == pin),
            "`{} --version` says {reported:?}, but clients.toml pins {pin}: install the pinned clients",
            self.name()
        );
    }

    /// Starts the client in print mode in `folder` with `prompt`, lets its shell tool run what
    /// the model asks, and waits for the turn to end.
    pub(super) fn print(self, profile: &Profile, folder: &Path, prompt: &str) -> Turn {
        self.check_pin(profile);
        let mut command = profile.command(self.name());
        command.current_dir(folder);
        match self {
            Self::Claude => command.args([
                "-p",
                prompt,
                "--output-format",
                "stream-json",
                "--verbose",
                "--allowedTools",
                "Bash",
            ]),
            // The scratch user has no sandbox to give, and the turn runs only the fixture's
            // command.
            Self::Codex => command.args([
                "exec",
                "--json",
                "--dangerously-bypass-approvals-and-sandbox",
                prompt,
            ]),
        };
        let output = profile::run(command);
        let printed = profile::succeeded(&output, &format!("{} in print mode", self.name()));
        let (kind, field) = match self {
            Self::Claude => ("system", "session_id"),
            Self::Codex => ("thread.started", "thread_id"),
        };
        let session = printed
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|event| event["type"] == kind)
            .and_then(|event| event[field].as_str().map(str::to_owned))
            .unwrap_or_else(|| panic!("{} printed no {kind} event:\n{printed}", self.name()));
        Turn { session }
    }
}
