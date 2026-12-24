//! The arguments that several commands take.

use clap::Args;
use url::Url;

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
