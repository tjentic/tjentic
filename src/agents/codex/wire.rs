//! The app-server calls `tj codex` makes, as JSON-RPC over the server's standard input and
//! output, written by hand ([R12](../../designs/rust-only/design.md#3-decisions)). Each request
//! type names its method and the answer it gets. An answer holds only the fields TJ reads, so a
//! field Codex adds changes nothing, and one TJ reads that Codex leaves out or mistypes fails the
//! call.

use std::{collections::BTreeMap, path::PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned, de::IgnoredAny};
use serde_json::Value;

/// A request of the app-server's protocol, and what it answers.
pub trait Call: Serialize {
    /// Its method.
    const METHOD: &'static str;
    /// What Codex answers.
    type Answer: DeserializeOwned;
}

/// A request as TJ writes it.
#[derive(Debug, Serialize)]
pub(crate) struct Request<'a, P> {
    pub(crate) id: u64,
    pub(crate) method: &'static str,
    pub(crate) params: &'a P,
}

/// The notification that ends the handshake.
#[derive(Debug, Serialize)]
pub(crate) struct Initialized {
    pub(crate) method: &'static str,
}

impl Initialized {
    pub(crate) const NOTIFICATION: Self = Self {
        method: "initialized",
    };
}

/// Any message the server writes: an answer to TJ, a notification, or a request of its own,
/// which TJ never answers. Every member is optional, so that a notification and an answer read
/// alike.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Incoming {
    /// A number for an answer to TJ, or any JSON value for a request of the server's.
    pub(crate) id: Option<Value>,
    pub(crate) method: Option<String>,
    pub(crate) result: Option<Value>,
    pub(crate) error: Option<Failure>,
}

/// An error Codex answered with.
#[derive(Debug, Deserialize)]
pub(crate) struct Failure {
    pub(crate) message: String,
}

/// `initialize`: who TJ is, with Codex's experimental methods, which `thread/list`'s filters
/// need.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Initialize {
    /// TJ's name and version.
    pub client_info: ClientInfo,
    /// What TJ can do.
    pub capabilities: Capabilities,
}

/// The client's name and version.
#[derive(Debug, Serialize)]
pub struct ClientInfo {
    /// `tjentic`.
    pub name: &'static str,
    /// `TJentic`.
    pub title: &'static str,
    /// This build's version.
    pub version: String,
}

/// What the client can do.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// Whether it may call experimental methods and fields.
    pub experimental_api: bool,
}

impl Call for Initialize {
    const METHOD: &'static str = "initialize";
    type Answer = IgnoredAny;
}

/// `config/read`: the settings Codex applies in a folder, with every layer merged, the
/// folder's own `.codex/config.toml` included when the folder is trusted.
#[derive(Debug, Serialize)]
pub struct ConfigRead {
    /// The folder.
    pub cwd: PathBuf,
}

/// What `config/read` answers.
#[derive(Debug, Deserialize)]
pub struct ConfigAnswer {
    /// The merged settings.
    pub config: Config,
}

/// The merged settings TJ reads.
#[derive(Debug, Deserialize)]
pub struct Config {
    /// The developer instructions the user's settings give, which TJ's own replace unless TJ
    /// joins them.
    #[serde(default)]
    pub developer_instructions: Option<String>,
    /// Each plugin a layer names, by `<plugin>@<marketplace>`.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginSetting>,
}

/// One plugin's setting.
#[derive(Debug, Deserialize)]
pub struct PluginSetting {
    /// Whether it is on; a plugin a layer names without `enabled` is on.
    #[serde(default)]
    pub enabled: Option<bool>,
}

impl Call for ConfigRead {
    const METHOD: &'static str = "config/read";
    type Answer = ConfigAnswer;
}

/// `hooks/list`: the hooks Codex would run in each folder, with the hash it trusts each by.
#[derive(Debug, Serialize)]
pub struct HooksList {
    /// The folders.
    pub cwds: Vec<PathBuf>,
}

/// What `hooks/list` answers: one entry per folder.
#[derive(Debug, Deserialize)]
pub struct HooksAnswer {
    /// The folders' hooks.
    pub data: Vec<HooksEntry>,
}

/// One folder's hooks.
#[derive(Debug, Deserialize)]
pub struct HooksEntry {
    /// Its hooks.
    pub hooks: Vec<Hook>,
}

/// One hook, as Codex names it in `hooks.state`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hook {
    /// Its key in `hooks.state`, such as `p1@tj-…:hooks/hooks.json:session_start:0:0`.
    pub key: String,
    /// `sha256:<hex>/<hex>`; the part before the `/` is the hash `trusted_hash` takes.
    pub current_hash: String,
    /// The plugin it comes from, as `<plugin>@<marketplace>`, when one does.
    #[serde(default)]
    pub plugin_id: Option<String>,
    /// Where else it comes from, such as `sessionFlags` for one given with `-c`.
    #[serde(default)]
    pub source: Option<String>,
    /// The command it runs.
    #[serde(default)]
    pub command: Option<String>,
}

impl Call for HooksList {
    const METHOD: &'static str = "hooks/list";
    type Answer = HooksAnswer;
}

/// `skills/list`: the skills Codex loads in each folder.
#[derive(Debug, Serialize)]
pub struct SkillsList {
    /// The folders.
    pub cwds: Vec<PathBuf>,
}

/// What `skills/list` answers: one entry per folder.
#[derive(Debug, Deserialize)]
pub struct SkillsAnswer {
    /// The folders' skills.
    pub data: Vec<SkillsEntry>,
}

/// One folder's skills.
#[derive(Debug, Deserialize)]
pub struct SkillsEntry {
    /// Its skills.
    pub skills: Vec<ListedSkill>,
}

/// One skill Codex loads.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedSkill {
    /// Its `SKILL.md`.
    pub path: PathBuf,
    /// Whether Codex's settings leave it on.
    pub enabled: bool,
    /// The plugin it comes from, as `<plugin>@<marketplace>`, when one does.
    #[serde(default)]
    pub plugin_id: Option<String>,
}

impl Call for SkillsList {
    const METHOD: &'static str = "skills/list";
    type Answer = SkillsAnswer;
}

/// `thread/list`, newest first: the current account's threads that the CLI started in one of
/// `cwd`, from any model provider.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadList {
    /// Only the account signed in now.
    pub current_account_only: bool,
    /// Empty: every provider.
    pub model_providers: Vec<String>,
    /// `cli` and `exec`: threads the CLI started, on its screen or without one.
    pub source_kinds: Vec<&'static str>,
    /// The folders.
    pub cwd: Vec<PathBuf>,
    /// The page's size.
    pub limit: u32,
    /// `created_at`.
    pub sort_key: &'static str,
    /// `desc`.
    pub sort_direction: &'static str,
    /// Where the page starts, from the previous page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// One page of `thread/list`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadPage {
    /// Its threads.
    pub data: Vec<Thread>,
    /// The next page's start, when there is one.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// A thread, with what TJ reads of it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    /// Its ID, a UUID.
    pub id: String,
    /// When it was created, in seconds since the Unix epoch.
    pub created_at: i64,
    /// The folder it runs in.
    pub cwd: PathBuf,
    /// Its rollout file.
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// The thread that started it, if it is a subagent's.
    #[serde(default)]
    pub parent_thread_id: Option<String>,
}

impl Call for ThreadList {
    const METHOD: &'static str = "thread/list";
    type Answer = ThreadPage;
}

/// `thread/list` of one thread, whatever started it, of the current account.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadNamed {
    /// Only the account signed in now.
    pub current_account_only: bool,
    /// Empty: every provider.
    pub model_providers: Vec<String>,
    /// What started it, all that a session or a subagent comes from: left out, Codex drops one
    /// that `codex exec` started.
    pub source_kinds: Vec<&'static str>,
    /// The thread's ID.
    pub included_thread_ids: Vec<String>,
}

impl Call for ThreadNamed {
    const METHOD: &'static str = "thread/list";
    type Answer = ThreadPage;
}

/// `thread/resume` without its turns: makes the server the thread's one writer, which Codex
/// refuses while another process writes it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadResume {
    /// The thread.
    pub thread_id: String,
    /// The folder it runs in.
    pub cwd: PathBuf,
    /// `true`: no turns.
    pub exclude_turns: bool,
}

/// What `thread/resume` answers.
#[derive(Debug, Deserialize)]
pub struct Resumed {
    /// The thread.
    pub thread: Thread,
}

impl Call for ThreadResume {
    const METHOD: &'static str = "thread/resume";
    type Answer = Resumed;
}

/// `model/list`: one page of the models Codex offers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelList {
    /// `false`: only the models Codex shows.
    pub include_hidden: bool,
    /// Where the page starts, after the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// One page of models.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPage {
    /// Its models.
    pub data: Vec<Model>,
    /// The next page's start, when there is one.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// A model, by the name `-m` takes.
#[derive(Debug, Deserialize)]
pub struct Model {
    /// Its name, such as `gpt-5.5-terra`.
    pub model: String,
}

impl Model {
    /// This model's release numbers when it is `gpt-<release>-<family>`, such as `[5, 5]` for
    /// `gpt-5.5-terra`.
    pub fn release(&self, family: crate::domain::client::Family) -> Option<Vec<u32>> {
        let suffix = format!("-{}", family.to_string().to_lowercase());
        let numbers = self.model.strip_prefix("gpt-")?.strip_suffix(&suffix)?;
        numbers.split('.').map(|part| part.parse().ok()).collect()
    }
}

impl Call for ModelList {
    const METHOD: &'static str = "model/list";
    type Answer = ModelPage;
}

/// `account/rateLimits/read`: what the account has left.
#[derive(Debug, Serialize)]
pub struct RateLimitsRead {}

/// What the account has left.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimits {
    /// Whether Codex allows more use within the plan; `None` when it doesn't know.
    pub ordinary_usage_allowed: Option<bool>,
    /// The limit on every model's use.
    pub rate_limits: Snapshot,
    /// Every limit, by its ID.
    pub rate_limits_by_limit_id: Option<BTreeMap<String, Snapshot>>,
}

/// One limit and how much of it is used.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Its ID, `codex` for every model's use.
    pub limit_id: Option<String>,
    /// What Codex calls it, where it has a name.
    pub limit_name: Option<String>,
    /// The model it counts, when it counts one.
    pub normal_model_slug: Option<String>,
    /// Its shorter window.
    pub primary: Option<Window>,
    /// Its longer window.
    pub secondary: Option<Window>,
    /// Credits that pay for use past the plan.
    pub credits: Option<Credits>,
    /// The account's own spend limit.
    pub individual_limit: Option<SpendLimit>,
    /// Whether that spend limit is reached.
    pub spend_control_reached: Option<bool>,
    /// Which limit stopped the account, once one has.
    pub rate_limit_reached_type: Option<String>,
}

/// A span of time a limit counts use in.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    /// How much is used, from 0 to 100.
    pub used_percent: i32,
    /// How long it is, in minutes.
    pub window_duration_mins: Option<i64>,
    /// When it resets, in seconds since 1970.
    pub resets_at: Option<i64>,
}

/// Credits that pay for use past the plan.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credits {
    /// Whether any are left.
    pub has_credits: bool,
    /// Whether they never run out.
    pub unlimited: bool,
}

/// The account's own spend limit.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpendLimit {
    /// When it resets, in seconds since 1970.
    pub resets_at: i64,
}

impl Call for RateLimitsRead {
    const METHOD: &'static str = "account/rateLimits/read";
    type Answer = RateLimits;
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_thread_list_request_names_its_filters_as_codex_spells_them() {
        let request = ThreadList {
            current_account_only: true,
            model_providers: Vec::new(),
            source_kinds: vec!["cli"],
            cwd: vec![PathBuf::from("/work")],
            limit: 50,
            sort_key: "created_at",
            sort_direction: "desc",
            cursor: None,
        };

        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({
                "currentAccountOnly": true,
                "modelProviders": [],
                "sourceKinds": ["cli"],
                "cwd": ["/work"],
                "limit": 50,
                "sortKey": "created_at",
                "sortDirection": "desc",
            })
        );
    }

    #[test]
    fn an_answer_ignores_the_fields_tj_does_not_read() {
        let page: ThreadPage = serde_json::from_value(json!({
            "data": [{
                "id": "019a0000-0000-7000-8000-0000000000c1",
                "createdAt": 1_700_000_000,
                "cwd": "/work",
                "path": "/home/me/.codex/sessions/rollout.jsonl",
                "preview": "hello",
                "status": {"type": "notLoaded"},
            }],
            "nextCursor": "next",
        }))
        .unwrap();

        assert_eq!(page.data[0].created_at, 1_700_000_000);
        assert_eq!(page.next_cursor.as_deref(), Some("next"));
    }

    #[test]
    fn a_plugin_named_without_enabled_reads_as_unset() {
        let answer: ConfigAnswer = serde_json::from_value(json!({
            "config": {
                "developer_instructions": null,
                "plugins": {"example@acme": {}, "alpha@acme": {"enabled": false}},
                "model": "gpt",
            },
        }))
        .unwrap();

        assert_eq!(answer.config.developer_instructions, None);
        assert_eq!(answer.config.plugins["example@acme"].enabled, None);
        assert_eq!(answer.config.plugins["alpha@acme"].enabled, Some(false));
    }
}
