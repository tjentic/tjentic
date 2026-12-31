//! Connects each supported client to TJ's session driver and selects its protocol when an app
//! starts it.

pub mod claude;
pub mod codex;
pub mod hook;
pub mod mcp;
/// Giving a session its review notices and messages, through whichever client runs it.
pub mod notices;
/// What the clients saved of their conversations.
pub mod records;
pub mod relay;
/// Whether you trust the folder an agent starts in.
pub mod trust;
pub mod usage;

use crate::{
    domain::{
        client::Client,
        plugin::Identity,
        standards::{Skills, coverage::Covered},
    },
    folders::Folders,
};

pub(crate) fn native(client: Client) -> relay::Result<Option<(std::path::PathBuf, &'static str)>> {
    let protocol = protocol(client);
    Ok(protocol.program()?.map(|path| (path, protocol.login())))
}

pub(crate) fn version_banner(client: Client, line: &str) -> bool {
    protocol(client)
        .version(line.trim())
        .is_some_and(|number| semver::Version::parse(number).is_ok())
}

pub(crate) fn check_personal(
    client: Client,
    folders: &Folders,
    directory: &std::path::Path,
    personal: &[Identity],
    pinned: &Skills,
    covered: &[Covered],
) -> relay::Result<bool> {
    protocol(client).check_personal(folders, directory, personal, pinned, covered)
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
