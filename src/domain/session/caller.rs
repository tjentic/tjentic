use std::path::{Path, PathBuf};

use thiserror::Error;
use uuid::Uuid;

use super::Handle;
use crate::domain::client::Client;

/// Who runs a command: the client and conversation whose session it runs in, if any, and the Git
/// worktree of the folder it runs from. `main` builds one, once, from the markers each client
/// sets in every process it starts, so no command reads them itself. Outside a session it has no
/// client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    client: Option<Client>,
    conversation: Option<Uuid>,
    worktree: Option<PathBuf>,
}

/// The markers don't say which one client is calling.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CallerError {
    /// Both clients' markers are set, so one client was started inside the other without TJ,
    /// which would have removed the parent's.
    #[error(
        "both {claude} and {codex} are set, so a client was started inside the other without TJ; \
         start it with tj claude or tj codex",
        codex = Caller::CODEX_THREAD
    )]
    BothClients {
        /// The Claude marker that is set.
        claude: &'static str,
    },
    /// A marker that names the conversation doesn't hold a conversation ID.
    #[error("{variable} is {value:?}, which isn't a conversation ID")]
    Conversation {
        /// The marker.
        variable: &'static str,
        /// What it holds.
        value: String,
    },
}

impl Caller {
    /// The ID of the Claude Code conversation a process runs in.
    pub const CLAUDE_SESSION: &str = "CLAUDE_CODE_SESSION_ID";
    /// `1` in every process Claude Code starts.
    pub const CLAUDE_CODE: &str = "CLAUDECODE";
    /// The ID of the Codex thread a process runs in.
    pub const CODEX_THREAD: &str = "CODEX_THREAD_ID";
    /// Every client's markers, which TJ removes from each client it starts, so a TJ session
    /// carries only its own.
    pub const MARKERS: [&str; 3] = [Self::CLAUDE_SESSION, Self::CLAUDE_CODE, Self::CODEX_THREAD];

    /// The caller the markers name, where `variable` gives each marker's value, and `worktree`
    /// is the root of the current folder's Git worktree, if it is in one. An empty marker counts
    /// as unset.
    pub fn new(
        variable: impl Fn(&str) -> Option<String>,
        worktree: Option<PathBuf>,
    ) -> Result<Self, CallerError> {
        let set = |name| variable(name).filter(|value| !value.is_empty());
        let claude_session = set(Self::CLAUDE_SESSION);
        let claude_code = set(Self::CLAUDE_CODE).is_some_and(|value| value == "1");
        let codex_thread = set(Self::CODEX_THREAD);
        let (client, conversation) = match (claude_session, claude_code, codex_thread) {
            (Some(_), _, Some(_)) => {
                return Err(CallerError::BothClients {
                    claude: Self::CLAUDE_SESSION,
                });
            }
            (None, true, Some(_)) => {
                return Err(CallerError::BothClients {
                    claude: Self::CLAUDE_CODE,
                });
            }
            (Some(id), _, None) => (
                Some(Client::Claude),
                Some(Self::conversation_id(Self::CLAUDE_SESSION, id)?),
            ),
            (None, true, None) => (Some(Client::Claude), None),
            (None, false, Some(id)) => (
                Some(Client::Codex),
                Some(Self::conversation_id(Self::CODEX_THREAD, id)?),
            ),
            (None, false, None) => (None, None),
        };
        Ok(Self {
            client,
            conversation,
            worktree,
        })
    }

    fn conversation_id(variable: &'static str, value: String) -> Result<Uuid, CallerError> {
        Uuid::parse_str(&value).map_err(|_| CallerError::Conversation { variable, value })
    }

    /// The client whose session runs the command, or `None` from a plain shell.
    pub fn client(&self) -> Option<Client> {
        self.client
    }

    /// The conversation that runs the command, when its client names it.
    pub fn conversation(&self) -> Option<Handle> {
        Some(Handle::new(self.client?, self.conversation?))
    }

    /// The root of the Git worktree the command runs in, if any.
    pub fn worktree(&self) -> Option<&Path> {
        self.worktree.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "019a0000-0000-7000-8000-000000000001";

    fn caller(markers: &[(&str, &str)]) -> Result<Caller, CallerError> {
        Caller::new(
            |name| {
                markers
                    .iter()
                    .find(|(each, _)| *each == name)
                    .map(|(_, value)| (*value).to_owned())
            },
            Some(PathBuf::from("/project")),
        )
    }

    fn handle(client: Client) -> Option<Handle> {
        Some(Handle::new(client, Uuid::parse_str(ID).unwrap()))
    }

    #[test]
    fn no_marker_is_a_plain_shell() {
        for markers in [&[][..], &[("CLAUDECODE", ""), ("CODEX_THREAD_ID", "")]] {
            let shell = caller(markers).unwrap();

            assert_eq!(shell.client(), None);
            assert_eq!(shell.conversation(), None);
            assert_eq!(shell.worktree(), Some(Path::new("/project")));
        }
    }

    #[test]
    fn claudes_markers_name_claude_and_its_session() {
        for markers in [
            &[("CLAUDE_CODE_SESSION_ID", ID), ("CLAUDECODE", "1")][..],
            &[("CLAUDE_CODE_SESSION_ID", ID)],
        ] {
            let claude = caller(markers).unwrap();

            assert_eq!(claude.client(), Some(Client::Claude));
            assert_eq!(claude.conversation(), handle(Client::Claude));
        }
    }

    #[test]
    fn claudecode_alone_names_claude_without_a_conversation() {
        let claude = caller(&[("CLAUDECODE", "1")]).unwrap();

        assert_eq!(claude.client(), Some(Client::Claude));
        assert_eq!(claude.conversation(), None);
    }

    #[test]
    fn codexs_marker_names_codex_and_its_thread() {
        let codex = caller(&[("CODEX_THREAD_ID", ID)]).unwrap();

        assert_eq!(codex.client(), Some(Client::Codex));
        assert_eq!(codex.conversation(), handle(Client::Codex));
    }

    #[test]
    fn both_clients_markers_are_refused_naming_both() {
        for (markers, claude) in [
            (
                &[("CLAUDE_CODE_SESSION_ID", ID), ("CODEX_THREAD_ID", ID)][..],
                "CLAUDE_CODE_SESSION_ID",
            ),
            (
                &[("CLAUDECODE", "1"), ("CODEX_THREAD_ID", ID)],
                "CLAUDECODE",
            ),
        ] {
            let error = caller(markers).unwrap_err();

            assert_eq!(error, CallerError::BothClients { claude });
            assert_eq!(
                error.to_string(),
                format!(
                    "both {claude} and CODEX_THREAD_ID are set, so a client was started inside \
                     the other without TJ; start it with tj claude or tj codex"
                )
            );
        }
    }

    #[test]
    fn a_marker_that_isnt_a_conversation_id_is_refused_by_name() {
        for variable in ["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"] {
            let error = caller(&[(variable, "not-an-id")]).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!("{variable} is \"not-an-id\", which isn't a conversation ID")
            );
        }
    }
}
