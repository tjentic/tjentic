use std::fmt;

use serde::Deserialize;
use serde_json::{Map, Value as Json};
use serde_with::{DefaultOnError, serde_as};
use toml::{Table, Value};

/// The built-in profile that changes nothing, the strictest Codex has.
const READ_ONLY: &str = ":read-only";
/// The built-in profile without a sandbox.
const FULL_ACCESS: &str = ":danger-full-access";
/// The sandbox that writes in the folder it works in, and what may vary in it.
const WORKSPACE: &str = "workspace-write";
/// Codex's own reviewer of what needs a yes.
const AUTO_REVIEW: &str = "auto_review";
/// The approval policy that has the model ask.
const ON_REQUEST: &str = "on-request";
/// The approval policy that asked about every command Codex didn't know to be safe. An older
/// thread may have recorded it, but Codex takes it no more (0.172.0), and none it takes asks as
/// often.
const UNTRUSTED: &str = "untrusted";

/// What a thread may do without asking, as its rollout last recorded it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Permissions {
    sandbox: Sandbox,
    /// When the model asks for a yes.
    policy: String,
    /// Whether Codex's own reviewer answers it, rather than the user.
    reviewed: bool,
}

/// What its commands can reach.
#[derive(Debug, Clone, PartialEq)]
enum Sandbox {
    /// What this permission profile, Codex's own or the user's, lets them.
    Profile(String),
    /// What this older mode, as the `sandbox_mode` setting names it, lets them, with these
    /// settings of `workspace-write`.
    Mode(String, Table),
}

impl Default for Permissions {
    /// The strictest there are, for a thread whose own can't be told.
    fn default() -> Self {
        Self {
            sandbox: Sandbox::Profile(READ_ONLY.to_owned()),
            policy: ON_REQUEST.to_owned(),
            reviewed: false,
        }
    }
}

/// What a rollout's line says of them.
#[serde_as]
#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub(super) struct Recorded {
    #[serde_as(as = "DefaultOnError")]
    approval_policy: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    approvals_reviewer: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    active_permission_profile: Option<Active>,
    #[serde_as(as = "DefaultOnError")]
    permission_profile: Option<Compiled>,
    /// Only a turn records it.
    #[serde_as(as = "DefaultOnError")]
    sandbox_policy: Option<Policy>,
}

/// The profile it runs with by name.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Active {
    id: String,
}

/// What its profile came to.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Compiled {
    #[serde(rename = "type")]
    kind: String,
    #[serde(flatten)]
    rest: Map<String, Json>,
}

/// Its sandbox as Codex's older setting names it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Policy {
    #[serde(rename = "type")]
    mode: String,
    #[serde(flatten)]
    rest: Table,
}

impl Recorded {
    /// These, which a switch at rest recorded after `turn`. It leaves out the older setting's
    /// sandbox, which is still the turn's while what that came to is the same.
    pub(super) fn after(self, turn: &Self) -> Self {
        let profile = &self.permission_profile;
        let same = profile.is_some() && *profile == turn.permission_profile;
        let kept = turn.sandbox_policy.as_ref().filter(|_| same).cloned();
        Self {
            sandbox_policy: self.sandbox_policy.or(kept),
            ..self
        }
    }

    /// The permissions these are; the strictest where they name none TJ can give another thread.
    pub(super) fn permissions(self) -> Permissions {
        if self.approval_policy.as_deref() == Some(UNTRUSTED) {
            return Permissions::default();
        }
        let sandbox = match (self.active_permission_profile, self.sandbox_policy) {
            (Some(active), _) => Sandbox::Profile(active.id),
            (None, Some(policy)) if policy.mode == WORKSPACE => {
                Sandbox::Mode(policy.mode, policy.rest)
            }
            (None, _)
                if self
                    .permission_profile
                    .is_some_and(|its| its.kind == "disabled") =>
            {
                Sandbox::Profile(FULL_ACCESS.to_owned())
            }
            (None, _) => return Permissions::default(),
        };
        Permissions {
            sandbox,
            policy: self
                .approval_policy
                .unwrap_or_else(|| ON_REQUEST.to_owned()),
            reviewed: self.approvals_reviewer.as_deref() == Some(AUTO_REVIEW),
        }
    }
}

impl Permissions {
    /// The `-c` settings that give a run of `codex exec` these, over the user's own. A run never
    /// asks, so what needs a yes is refused unless Codex's own reviewer answers.
    pub(super) fn unasked(&self) -> Vec<(String, Value)> {
        let mut settings = self.reach();
        if self.reviewed {
            settings.push(("approval_policy".to_owned(), self.policy.as_str().into()));
        }
        settings.push(self.reviewer());
        settings
    }

    /// The `-c` settings that give a thread on Codex's own screen these, over the user's own.
    pub(super) fn asking(&self) -> Vec<(String, Value)> {
        let mut settings = self.reach();
        settings.push(("approval_policy".to_owned(), self.policy.as_str().into()));
        settings.push(self.reviewer());
        settings
    }

    fn reviewer(&self) -> (String, Value) {
        let reviewer = if self.reviewed { AUTO_REVIEW } else { "user" };
        ("approvals_reviewer".to_owned(), reviewer.into())
    }

    fn reach(&self) -> Vec<(String, Value)> {
        match &self.sandbox {
            Sandbox::Profile(id) => vec![("default_permissions".to_owned(), id.as_str().into())],
            Sandbox::Mode(mode, rest) => vec![
                ("sandbox_mode".to_owned(), mode.as_str().into()),
                (
                    "sandbox_workspace_write".to_owned(),
                    Value::Table(rest.clone()),
                ),
            ],
        }
    }
}

impl fmt::Display for Permissions {
    /// As a person reads them: what its commands can reach, and when it asks.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Sandbox::Profile(name) | Sandbox::Mode(name, _)) = &self.sandbox;
        write!(formatter, "{name}, {}", self.policy)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_run_gets_what_the_thread_had_and_the_strictest_where_that_can_t_be_told() {
        let strictest = r#"default_permissions=":read-only" approvals_reviewer="user""#;
        for (recorded, given) in [
            // A turn of codex 0.172.0 in its default mode, and one the user's own reviewer answers.
            (
                json!({"approval_policy": "on-request", "approvals_reviewer": "user",
                    "active_permission_profile": {"id": ":workspace"},
                    "permission_profile": {"type": "managed"},
                    "sandbox_policy": {"type": "workspace-write", "network_access": false}}),
                r#"default_permissions=":workspace" approvals_reviewer="user""#,
            ),
            (
                json!({"approval_policy": "on-request", "approvals_reviewer": "auto_review",
                    "active_permission_profile": {"id": "mine"}}),
                r#"default_permissions="mine" approval_policy="on-request" approvals_reviewer="auto_review""#,
            ),
            // Started with the older setting, which names no profile.
            (
                json!({"approval_policy": "never", "approvals_reviewer": "user",
                    "active_permission_profile": null,
                    "permission_profile": {"type": "managed"},
                    "sandbox_policy": {"type": "workspace-write", "network_access": true,
                        "writable_roots": ["/data"]}}),
                r#"sandbox_mode="workspace-write" sandbox_workspace_write={ network_access = true, writable_roots = ["/data"] } approvals_reviewer="user""#,
            ),
            (
                json!({"approval_policy": "never", "permission_profile": {"type": "disabled"},
                    "sandbox_policy": {"type": "danger-full-access"}}),
                r#"default_permissions=":danger-full-access" approvals_reviewer="user""#,
            ),
            (
                json!({"permission_profile": {"type": "managed"},
                    "sandbox_policy": {"type": "read-only"}}),
                strictest,
            ),
            (
                json!({"permission_profile": {"type": "external"},
                    "sandbox_policy": {"type": "external-sandbox"}}),
                strictest,
            ),
            (
                json!({"approval_policy": "untrusted",
                    "active_permission_profile": {"id": ":workspace"}}),
                strictest,
            ),
            (json!({"active_permission_profile": 7}), strictest),
            (json!({}), strictest),
        ] {
            let read: Recorded = serde_json::from_value(recorded.clone()).unwrap();
            let settings: Vec<_> = read
                .permissions()
                .unasked()
                .into_iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect();

            assert_eq!(settings.join(" "), given, "{recorded}");
        }
    }

    #[test]
    fn a_thread_on_a_screen_asks_when_and_whom_the_one_it_copies_did() {
        for (recorded, given) in [
            (
                json!({"approval_policy": "never", "approvals_reviewer": "user",
                    "active_permission_profile": {"id": ":workspace"}}),
                r#"default_permissions=":workspace" approval_policy="never" approvals_reviewer="user""#,
            ),
            (
                json!({}),
                r#"default_permissions=":read-only" approval_policy="on-request" approvals_reviewer="user""#,
            ),
        ] {
            let read: Recorded = serde_json::from_value(recorded).unwrap();
            let settings: Vec<_> = read
                .permissions()
                .asking()
                .into_iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect();

            assert_eq!(settings.join(" "), given);
        }
    }
}
