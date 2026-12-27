/// Claude Code's own screen, as TJ starts it.
pub mod claude;
/// Codex, as TJ starts it.
pub mod codex;
/// Giving a session its review notices and messages, through whichever client runs it.
pub mod notices;
/// The executable names an app starts, and the operations it asks of TJ.
pub mod relay;
/// Whether you trust the folder an agent starts in.
pub mod trust;
pub mod usage;

use crate::domain::client::Client;

/// Where the client will start TJ's tool server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Host {
    Terminal,
    App,
}

impl Host {
    /// Claude passes its session markers. Codex needs an explicit client.
    fn mcp(self, client: Client) -> Vec<&'static str> {
        let mut args = vec!["mcp"];
        match client {
            Client::Claude => {}
            Client::Codex => args.extend(["--host", client.as_str()]),
        }
        match self {
            Self::Terminal => {}
            Self::App => args.push("--app"),
        }
        args
    }
}

fn protocol(client: Client) -> &'static dyn relay::Protocol {
    match client {
        Client::Claude => &claude::protocol::StreamJson,
        Client::Codex => &codex::protocol::AppServer,
    }
}

/// What any agent TJ starts loads from a folder by itself, whichever one starts.
pub fn files() -> impl Iterator<Item = &'static str> {
    [claude::FILES, codex::FILES].into_iter().flatten().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_app_sessions_request_the_app_tools() {
        assert_eq!(Host::Terminal.mcp(Client::Claude), ["mcp"]);
        assert_eq!(Host::App.mcp(Client::Claude), ["mcp", "--app"]);
        assert_eq!(
            Host::Terminal.mcp(Client::Codex),
            ["mcp", "--host", "codex"]
        );
        assert_eq!(
            Host::App.mcp(Client::Codex),
            ["mcp", "--host", "codex", "--app"]
        );
    }
}
