//! The arguments that several commands take.

use anyhow::Result;
use clap::Args;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use tj::agents::prepare::Opening;
use url::Url;

use super::Invocation;

/// Where a command reads GitHub's REST API: GitHub's own. Only a development build takes
/// another, for its tests, so an installed `tj` can't be pointed at other pins.
#[derive(Args)]
pub(super) struct GitHubApi {
    #[arg(long = "github-api", hide = true, value_name = "URL")]
    github_api: Option<Url>,
}

impl GitHubApi {
    /// The address given, `None` for GitHub's own.
    pub(super) fn url(&self) -> Option<&Url> {
        self.github_api.as_ref()
    }
}

/// `tj claude`'s and `tj codex`'s arguments.
#[derive(Args)]
pub(super) struct Launch {
    #[command(flatten)]
    pub(super) api: GitHubApi,
    /// Open as the recipient of this transfer, as the tab `tj handoff` opens does.
    #[arg(long, hide = true, value_name = "TRANSFER_ID")]
    handoff: Option<uuid::Uuid>,
}

impl Launch {
    /// Whether they open a handoff's recipient.
    #[cfg(unix)]
    pub(super) fn is_recipient(&self) -> bool {
        self.handoff.is_some()
    }

    /// What these arguments open: a new conversation in the current folder, or a handoff's.
    pub(super) fn opening(&self, invocation: &Invocation) -> Result<Opening> {
        let folder = invocation.directory()?;
        Ok(match self.handoff {
            Some(id) => Opening::handoff(folder, TypedUuid::from_untyped_uuid(id)),
            None => Opening::new(folder),
        })
    }
}
