/// Claude Code's own screen, as TJ starts it.
pub mod claude;
/// Codex, as TJ starts it.
pub mod codex;
mod mcp;
/// Giving a session its review notices and messages, through whichever client runs it.
pub mod notices;
/// The executable names an app starts, and the operations it asks of TJ.
pub mod relay;
/// Whether you trust the folder an agent starts in.
pub mod trust;
pub mod usage;

use crate::domain::client::Client;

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
