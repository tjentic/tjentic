//! Connects TJ sessions to T3 Code threads for presence checks and handoffs through the
//! sender's tool server.

mod model;
mod presence;
mod rpc;
pub(super) mod setup;
mod tools;

use self::tools::{Call, Tool, Workspace};
use super::{Open, Result};
use crate::{domain::session::Host, session::presence::Presence};

pub(super) const THREAD_ID: &str = "T3CODE_THREAD_ID";
pub(super) const SESSION_VARIABLES: [&str; 2] = [THREAD_ID, "T3CODE_CLI_PATH"];
pub(super) const SERVERS: [&str; 2] = ["t3-code", "t3-code-direct"];

const HOST: &str = "t3";

pub(super) fn current() -> Option<Host> {
    host(&std::env::var(THREAD_ID).ok()?)
}

pub(super) fn host(id: &str) -> Option<Host> {
    if id.is_empty() {
        return None;
    }
    Host::new(HOST, Some(id)).ok()
}

pub(super) fn thread(host: &Host) -> Option<&str> {
    (host.kind() == HOST)
        .then(|| host.id())
        .flatten()
        .filter(|id| !id.is_empty())
}

pub(super) fn presence(host: &Host) -> Option<Presence> {
    (host.kind() == HOST).then(|| {
        host.id()
            .and_then(presence::lookup)
            .unwrap_or(Presence::Unknown)
    })
}

/// T3 attributes messages from another thread even on the first turn. Only remove
/// its complete header, never search a quoted message or the conversation history.
pub(super) fn message(text: &str) -> Option<&str> {
    let (header, message) = text.split_once("\n\n")?;
    let sender = header
        .strip_prefix("[T3 Code: the agent in T3 thread \"")?
        .strip_suffix("\" sent this message, not the user.]")?;
    (!sender.is_empty() && !sender.contains(['\n', '"'])).then_some(message)
}

pub(super) fn restricted() -> impl Iterator<Item = &'static str> {
    Tool::restricted()
}

/// Never serialised or logged. A chat's bearer header is valid only on its own local endpoint.
#[derive(Clone)]
pub(super) struct Access {
    url: url::Url,
    authorization: String,
    session: Option<String>,
}

impl Access {
    pub(super) fn open(&mut self, request: &Open) -> Result<String> {
        self.initialize()?;
        let catalog = self.call(&Call::Catalog {
            search: &request.model,
        })?;
        let model_selection = model::selection(&catalog, request)?;
        let result = if let Some(thread_id) = &request.recipient {
            self.call(&Call::Configure {
                thread_id,
                model_selection,
            })?;
            self.call(&Call::Send {
                thread_id,
                message: &request.prompt,
                client_request_id: request.id,
            })?
        } else {
            // The caller's authenticated session supplies its project and local environment.
            self.call(&Call::Launch {
                title: &request.title,
                message: &request.prompt,
                client_request_id: request.id,
                model_selection,
                workspace_strategy: Workspace::ExistingWorktree {
                    worktree_path: &request.folder,
                },
            })?
        };
        Ok(result["threadId"]
            .as_str()
            .ok_or("T3 Code returned no thread")?
            .to_owned())
    }
}
