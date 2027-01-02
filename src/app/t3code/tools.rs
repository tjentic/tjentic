//! Defines the T3 Code tools reserved for TJ and builds the typed requests that open a chat for a
//! handoff or have one go on, on another model where its work needs that.

use std::path::Path;

use serde::Serialize;
use strum::VariantArray;
use uuid::Uuid;

use super::model::Selection;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, VariantArray, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub(super) enum Tool {
    DelegateTask,
    CreateThreads,
    T3ThreadLaunch,
    T3ThreadConfigure,
    T3ThreadSend,
    T3ThreadTransfer,
    OrchestratorCapabilities,
    ScheduleTask,
}

impl Tool {
    pub(super) fn name(self) -> &'static str {
        self.into()
    }

    /// Agents could bypass TJ's lanes by choosing a model and effort directly, or by copying their
    /// chat and sending the copy work. The tool that copies one also merges it back, which only the
    /// user can then do.
    /// The relay can still launch or configure a thread with the lane's selection.
    fn reserved(self) -> bool {
        match self {
            Self::DelegateTask
            | Self::CreateThreads
            | Self::T3ThreadLaunch
            | Self::T3ThreadConfigure
            | Self::T3ThreadTransfer => true,
            Self::T3ThreadSend | Self::OrchestratorCapabilities | Self::ScheduleTask => false,
        }
    }

    pub(super) fn restricted() -> impl Iterator<Item = &'static str> {
        Self::VARIANTS
            .iter()
            .copied()
            .filter(|tool| tool.reserved())
            .map(Self::name)
    }
}

/// The relay can only send these requests. A launch or a change of model
/// requires a selection checked against this chat's provider catalog.
#[derive(Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub(super) enum Call<'a> {
    Catalog {
        search: &'a str,
    },
    Configure {
        thread_id: &'a str,
        model_selection: Selection<'a>,
    },
    Send {
        thread_id: &'a str,
        message: &'a str,
        client_request_id: Uuid,
        mode: Mode,
    },
    /// Its reply names the copy it made of the chat that asks.
    Transfer {
        action: Transfer,
        title: &'a str,
    },
    Launch {
        title: &'a str,
        message: &'a str,
        client_request_id: Uuid,
        model_selection: Selection<'a>,
        workspace_strategy: Workspace<'a>,
    },
}

/// What becomes of the chat that is transferred.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Transfer {
    /// It stays as it is, and a new one starts with what was said in it.
    Fork,
}

/// When a chat gets a message.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    /// At once, in the turn that runs where one does.
    Auto,
    /// As its next turn.
    Queue,
}

impl Call<'_> {
    pub(super) fn tool(&self) -> Tool {
        match self {
            Self::Catalog { .. } => Tool::OrchestratorCapabilities,
            Self::Configure { .. } => Tool::T3ThreadConfigure,
            Self::Send { .. } => Tool::T3ThreadSend,
            Self::Transfer { .. } => Tool::T3ThreadTransfer,
            Self::Launch { .. } => Tool::T3ThreadLaunch,
        }
    }
}

#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(super) enum Workspace<'a> {
    ExistingWorktree { worktree_path: &'a Path },
}
