//! Arguments for the tool server that a client starts with its session.

use crate::domain::client::Client;

/// Where the client will start TJ's tool server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Host {
    Terminal,
    App,
}

impl Host {
    /// Each driver knows whether the server can identify its client from
    /// the environment or needs an explicit name.
    pub(super) fn arguments(self, explicit_client: Option<Client>) -> Vec<&'static str> {
        let mut args = vec!["mcp"];
        if let Some(client) = explicit_client {
            args.extend(["--host", client.as_str()]);
        }
        match self {
            Self::Terminal => {}
            Self::App => args.push("--app"),
        }
        args
    }
}
