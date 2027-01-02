//! The commands that a tool server's tools stand for, so that a skill that names a command comes
//! before the tool that does the same too.

use serde_json::Value;

use crate::app;

/// The name of TJ's own server.
const SERVER: &str = "tj";

/// TJ's own tools that stand for a command, with that command.
const TOOLS: [(&str, &[&str]); 3] = [
    ("create_item", &["tj", "item", "create"]),
    ("lane", &["tj", "lane"]),
    ("watch_pull_request", &["tj", "register"]),
];

/// The commands that a call to `tool` of `server` with `input` stands for, each as its words.
pub(crate) fn stands_for(server: &str, tool: &str, input: &Value) -> Vec<&'static [&'static str]> {
    let own = TOOLS
        .iter()
        .filter(|(name, _)| server == SERVER && *name == tool);
    let own = own.map(|(_, command)| *command);
    own.chain(app::stands_for(server, tool, input)).collect()
}

/// Each tool that stands for a command, as the name of its server, however a client writes that,
/// and its own.
pub(crate) fn standing() -> impl Iterator<Item = (String, &'static str)> {
    let own = TOOLS.iter().map(|(tool, _)| (SERVER.to_owned(), *tool));
    own.chain(app::tools())
}
