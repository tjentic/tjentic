//! The two clients, at the versions `clients.toml` pins, started in print mode.

use std::{fs, path::Path};

use serde_json::{Value, json};
use tj::{agents::codex::settings::TOOL_VARIABLES, folders::Folders};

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

    /// Starts the client in print mode in `folder` with `prompt`, and waits for the turn to end.
    /// The loopback model can only call TJ's tools or answer, so a turn here only answers.
    pub(super) fn print(self, profile: &Profile, folder: &Path, prompt: &str) -> Turn {
        self.run(profile, folder, prompt, false, &[])
    }

    /// Starts the client as [`Self::print`] does, with TJ's tools served by this build's `tj mcp`
    /// as the `tj` server, configured as the design's "TJ's tools" says the launchers do.
    pub(super) fn print_with_tools(self, profile: &Profile, folder: &Path, prompt: &str) -> Turn {
        self.print_with(profile, folder, prompt, &[])
    }

    /// Starts the client as [`Self::print_with_tools`] does, with `options` of its own as well.
    pub(super) fn print_with(
        self,
        profile: &Profile,
        folder: &Path,
        prompt: &str,
        options: &[String],
    ) -> Turn {
        self.run(profile, folder, prompt, true, options)
    }

    fn run(
        self,
        profile: &Profile,
        folder: &Path,
        prompt: &str,
        tools: bool,
        options: &[String],
    ) -> Turn {
        self.check_pin(profile);
        let tj = env!("CARGO_BIN_EXE_tj");
        let mut command = profile.command(self.name());
        command.current_dir(folder);
        match self {
            Self::Claude => {
                command.args(["-p", prompt, "--output-format", "stream-json", "--verbose"]);
                if tools {
                    let servers = json!({"mcpServers": {"tj": {
                        "command": tj, "args": ["mcp"], "alwaysLoad": true,
                    }}});
                    command.arg("--mcp-config").arg(servers.to_string());
                }
                command.args(options);
                // Last, since it takes every word after it.
                command.args([
                    "--allowedTools",
                    "mcp__tj__create_item,mcp__tj__watch_pull_request",
                ])
            }
            // The scratch user has no sandbox to give, and the turn runs only TJ's tools.
            Self::Codex => {
                command.args([
                    "exec",
                    "--json",
                    "--dangerously-bypass-approvals-and-sandbox",
                ]);
                if tools {
                    let passes: Vec<&str> = Folders::VARIABLES
                        .into_iter()
                        .chain(TOOL_VARIABLES)
                        .collect();
                    for setting in [
                        format!("mcp_servers.tj.command={}", json!(tj)),
                        format!("mcp_servers.tj.args={}", json!(["mcp", "--host", "codex"])),
                        format!("mcp_servers.tj.env_vars={}", json!(passes)),
                        "mcp_servers.tj.tool_timeout_sec=300".to_owned(),
                    ] {
                        command.arg("-c").arg(setting);
                    }
                }
                command.args(options).arg(prompt)
            }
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

    /// The model and effort `request` asks for.
    pub(super) fn runs_on(self, request: &Value) -> (String, String) {
        let effort = match self {
            Self::Claude => &request["output_config"]["effort"],
            Self::Codex => &request["reasoning"]["effort"],
        };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        (text(&request["model"]), text(effort))
    }

    /// The model family and effort of L6 on this client.
    pub(super) fn clerical(self) -> (&'static str, &'static str) {
        match self {
            Self::Claude => ("sonnet", "low"),
            Self::Codex => ("luna", "medium"),
        }
    }
}
