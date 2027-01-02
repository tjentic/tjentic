//! Connects TJ sessions to T3 Code threads: whether one is open, and, through the tool server T3
//! Code gives a chat, opening another for a handoff and moving this one to another model.

mod model;
mod presence;
mod rpc;
pub(super) mod setup;
pub(super) mod standing;
mod tools;

use self::tools::{Call, Mode, Tool, Transfer, Workspace};
use super::{Copies, GoOn, Open, Recipient, Result};
use crate::{domain::session::Host, session::presence::Presence};
use serde_json::Value;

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
    pub(super) fn open(&mut self, request: &Open, copies: &Copies) -> Result<String> {
        self.initialize()?;
        let catalog = self.call(&Call::Catalog {
            search: &request.on.family,
        })?;
        let model_selection = model::selection(&catalog, &request.on)?;
        let copied = copies.of(request.id);
        let thread_id = match &request.recipient {
            Recipient::New => {
                // The caller's authenticated session supplies its project and local environment.
                let launched = self.call(&Call::Launch {
                    title: &request.title,
                    message: &request.prompt,
                    client_request_id: request.id,
                    model_selection,
                    workspace_strategy: Workspace::ExistingWorktree {
                        worktree_path: &request.folder,
                    },
                })?;
                return Self::thread(&launched);
            }
            Recipient::Closed(thread) => thread.clone(),
            Recipient::Copy => match &copied {
                Some(copy) => copy.clone(),
                None => self.copy(request, copies)?,
            },
        };
        let given = self.give(&thread_id, request, model_selection);
        if given.is_err() && copied.is_some() {
            // The user may have deleted it.
            copies.forget(request.id);
        }
        given
    }

    /// Have the chat in `thread_id` start on `request`, on the model of `model_selection`.
    fn give(
        &mut self,
        thread_id: &str,
        request: &Open,
        model_selection: model::Selection<'_>,
    ) -> Result<String> {
        self.call(&Call::Configure {
            thread_id,
            model_selection,
        })?;
        let sent = self.call(&Call::Send {
            thread_id,
            message: &request.prompt,
            client_request_id: request.id,
            mode: Mode::Auto,
        })?;
        Self::thread(&sent)
    }

    /// A copy of the chat for `request`. T3 Code's tool takes no request ID to know a repeat by, so
    /// `copies` holds it for the next try.
    fn copy(&mut self, request: &Open, copies: &Copies) -> Result<String> {
        let copied = self.call(&Call::Transfer {
            action: Transfer::Fork,
            title: &request.title,
        })?;
        let copy = copied["targetThreadId"].as_str();
        let copy = copy.ok_or("T3 Code returned no copy")?.to_owned();
        copies.keep(request.id, copy.clone());
        Ok(copy)
    }

    /// Have the chat's next turn go on. On another model, which it runs on once its turn ends, T3
    /// Code then opens the client again by itself.
    pub(super) fn go_on(&mut self, request: &GoOn) -> Result<String> {
        self.initialize()?;
        let thread_id = &request.chat;
        if let Some(on) = &request.on {
            let catalog = self.call(&Call::Catalog { search: &on.family })?;
            self.call(&Call::Configure {
                thread_id,
                model_selection: model::selection(&catalog, on)?,
            })?;
        }
        let sent = self.call(&Call::Send {
            thread_id,
            message: &request.message,
            client_request_id: request.id,
            mode: Mode::Queue,
        });
        let sent = sent.map_err(|why| match &request.on {
            Some(on) => format!(
                "{why}. This chat is on {} at {} effort now, from its next message on",
                on.family, on.effort
            )
            .into(),
            None => why,
        })?;
        Self::thread(&sent)
    }

    /// The chat that `result` names.
    fn thread(result: &Value) -> Result<String> {
        Ok(result["threadId"]
            .as_str()
            .ok_or("T3 Code returned no thread")?
            .to_owned())
    }
}
