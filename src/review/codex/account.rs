//! Only Codex reads its login. A profile identifies neither its active user nor the
//! workspace charged for a turn. Keep all three private to one review attempt.

use std::{collections::HashSet, fs::File, io::BufReader, path::PathBuf};

use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use super::{profile::Profile, server::Server};
use crate::{
    agents::codex::wire,
    domain::{
        client::{Client, Family},
        review::Model,
        usage::Limits,
    },
    review::adapter::Unavailable,
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Binding {
    pub(super) profile: Profile,
    user: String,
    login: String,
    workspace: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    account: Option<Kind>,
    user_id: Option<String>,
    requires_openai_auth: bool,
    workspace_routing: Option<Routing>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Routing {
    chatgpt_account_id: String,
}

#[derive(Deserialize)]
struct Kind {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Logins {
    active_session_id: Option<String>,
    sessions: Vec<Login>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Login {
    is_active: bool,
    session_id: String,
    user_id: Option<String>,
    selected_workspace_account_id: Option<String>,
}

impl Binding {
    pub(super) fn read(profile: Profile, server: &mut Server<'_>) -> Result<Self, Unavailable> {
        let binding = Self::snapshot(profile, server)?;
        // A routing event can fall between account/read and accountSession/list.
        // Confirm both halves again on a stable connection before trusting them.
        while server.take_routing_update() {
            if Self::snapshot(binding.profile.clone(), server)? != binding {
                return Err(Unavailable::Unapproved);
            }
        }
        Ok(binding)
    }

    fn snapshot(profile: Profile, server: &mut Server<'_>) -> Result<Self, Unavailable> {
        let read: Identity = server
            .call("account/read", &json!({"refreshToken":false}))
            .map_err(|_| Unavailable::Unknown)?;
        let account = read.account.ok_or(Unavailable::SignedOut)?;
        if !read.requires_openai_auth || account.kind != "chatgpt" {
            return Err(Unavailable::Unapproved);
        }
        let logins: Logins = server
            .call(
                "accountSession/list",
                &json!({"refreshWorkspaceMetadata":false}),
            )
            .map_err(|_| Unavailable::Unknown)?;
        Self::verify(profile, read.user_id, read.workspace_routing, logins)
    }

    fn verify(
        profile: Profile,
        user: Option<String>,
        routing: Option<Routing>,
        logins: Logins,
    ) -> Result<Self, Unavailable> {
        let mut active = logins
            .sessions
            .into_iter()
            .filter(|session| session.is_active);
        let session = active.next().ok_or(Unavailable::Unapproved)?;
        let user = user
            .filter(|id| !id.is_empty())
            .ok_or(Unavailable::Unapproved)?;
        let workspace = session
            .selected_workspace_account_id
            .filter(|id| !id.is_empty())
            .ok_or(Unavailable::Unapproved)?;
        if active.next().is_some()
            || session.session_id.is_empty()
            || routing.is_some_and(|route| route.chatgpt_account_id != workspace)
            || session.user_id.as_ref() != Some(&user)
            || logins.active_session_id != Some(session.session_id.clone())
        {
            return Err(Unavailable::Unapproved);
        }
        Ok(Self {
            profile,
            user,
            login: session.session_id,
            workspace,
        })
    }

    pub(super) fn check(&self, server: &mut Server<'_>) -> Result<(), Unavailable> {
        if Self::read(self.profile.clone(), server)? != *self {
            return Err(Unavailable::Unapproved);
        }
        Ok(())
    }

    pub(super) fn rollout(
        &self,
        server: &mut Server<'_>,
        thread: Uuid,
        session: Uuid,
    ) -> Result<BufReader<File>, Unavailable> {
        let page: Threads = server.call("thread/list", &json!({
            "currentAccountOnly":true,"includedThreadIds":[thread],"modelProviders":["openai"],
            "sourceKinds":["cli","vscode","appServer","exec"],"archived":false
        })).map_err(|_| Unavailable::Unknown)?;
        self.indexed(&page, thread, session)
    }

    fn indexed(
        &self,
        page: &Threads,
        thread: Uuid,
        session: Uuid,
    ) -> Result<BufReader<File>, Unavailable> {
        let [listed] = page.data.as_slice() else {
            return Err(Unavailable::Unapproved);
        };
        if page.next_cursor.is_some()
            || listed.id != thread
            || listed.session_id != session
            || listed.model_provider != "openai"
            || listed.ephemeral
        {
            return Err(Unavailable::Unapproved);
        }
        let path = listed.path.as_ref().ok_or(Unavailable::Unapproved)?;
        if !path.is_absolute() {
            return Err(Unavailable::Unapproved);
        }
        let canonical = dunce::canonicalize(path).map_err(|_| Unavailable::Unapproved)?;
        if !canonical.starts_with(self.profile.home.join("sessions"))
            || !canonical
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("rollout-") && name.ends_with(&format!("-{thread}.jsonl"))
                })
            || !canonical.is_file()
        {
            return Err(Unavailable::Unapproved);
        }
        Ok(BufReader::new(
            File::open(canonical).map_err(|_| Unavailable::Unknown)?,
        ))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Threads {
    data: Vec<Thread>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    id: Uuid,
    session_id: Uuid,
    model_provider: String,
    ephemeral: bool,
    path: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    data: Vec<Offered>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Offered {
    #[serde(flatten)]
    model: wire::Model,
    supported_reasoning_efforts: Vec<Effort>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Effort {
    reasoning_effort: String,
}

impl Offered {
    fn resolve(offers: &[Self], requested: &Model) -> Result<Model, Unavailable> {
        let selected = match Family::parse(requested.name(), Client::Codex) {
            Ok(family) => offers
                .iter()
                .filter_map(|offer| offer.model.release(family).map(|release| (release, offer)))
                .max_by(|a, b| a.0.cmp(&b.0))
                .map(|(_, offer)| offer),
            Err(_) => offers
                .iter()
                .find(|offer| offer.model.model == requested.name()),
        }
        .ok_or(Unavailable::UnsupportedModel)?;
        // Ultra enables automatic delegation, which has no place in a confined review.
        let effort = requested.effort().as_str();
        if offers
            .iter()
            .filter(|item| item.model.model == selected.model.model)
            .count()
            != 1
            || effort == "ultra"
            || !selected
                .supported_reasoning_efforts
                .iter()
                .any(|supported| supported.reasoning_effort == effort)
        {
            return Err(Unavailable::UnsupportedModel);
        }
        Model::new(selected.model.model.clone(), requested.effort().clone())
            .map_err(|_| Unavailable::UnsupportedModel)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    account_id: Option<String>,
    #[serde(flatten)]
    rates: wire::RateLimits,
}

impl Binding {
    pub(super) fn offered(
        &self,
        server: &mut Server<'_>,
        requested: &Model,
    ) -> Result<Model, Unavailable> {
        let mut seen = HashSet::new();
        let mut offers = Vec::new();
        let mut cursor = None::<String>;
        loop {
            let page: Page = server
                .call(
                    "model/list",
                    &json!({"includeHidden":false, "cursor":cursor}),
                )
                .map_err(|_| Unavailable::Unknown)?;
            offers.extend(page.data);
            let Some(next) = page.next_cursor else {
                break;
            };
            if !seen.insert(next.clone()) {
                return Err(Unavailable::Unknown);
            }
            cursor = Some(next);
        }
        let selected = Offered::resolve(&offers, requested)?;
        let usage: Usage = server
            .call("account/rateLimits/read", &json!({}))
            .map_err(|_| Unavailable::Unknown)?;
        // A limit can change selection as surely as availability can. Require
        // the same managed login and workspace before interpreting either.
        self.check(server)?;
        if usage.account_id.is_some_and(|id| id != self.workspace) {
            return Err(Unavailable::Unapproved);
        }
        if at_limit(usage.rates, &selected) {
            return Err(Unavailable::AtLimit);
        }
        Ok(selected)
    }
}

fn at_limit(mut rates: wire::RateLimits, selected: &Model) -> bool {
    // Preserve spend and credit data on *all* snapshots. Count only the account
    // and this exact release, including a model outside TJ's named families.
    // The driver falls back to the single snapshot if the map is absent or empty.
    let snapshots = rates
        .rate_limits_by_limit_id
        .iter_mut()
        .flat_map(|each| each.values_mut());
    for snapshot in snapshots.chain([&mut rates.rate_limits]) {
        if rates.ordinary_usage_allowed == Some(false) {
            // A plan refusal covers the account even when every bucket names
            // another model. Let the driver check credits and spend controls
            // without treating those models' windows as account limits.
            snapshot.limit_id = None;
            snapshot.primary = None;
            snapshot.secondary = None;
            snapshot.rate_limit_reached_type = None;
        } else if snapshot.normal_model_slug.as_deref() == Some(selected.name()) {
            snapshot.limit_id = None;
        } else {
            snapshot.normal_model_slug = None;
        }
    }
    Limits::from(rates) != Limits::default()
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use serde_json::Value;

    use super::*;
    use crate::{agents::codex::Program, domain::client::Effort, review::codex::Codex};

    fn model(name: &str, effort: &str) -> Model {
        Model::new(name.into(), Effort::new(effort.into()).unwrap()).unwrap()
    }

    #[test]
    fn only_a_family_can_advance_to_the_latest_release_and_effort_never_changes() {
        let offers = ["gpt-6.9-sol","gpt-6.10-sol","other-model"].map(|name| serde_json::from_value::<Offered>(json!({
            "model":name,"supportedReasoningEfforts":[{"reasoningEffort":"xhigh"},{"reasoningEffort":"ultra"}]
        })).unwrap());
        for (requested, expected) in [
            ("sol", "gpt-6.10-sol"),
            ("gpt-6.9-sol", "gpt-6.9-sol"),
            ("other-model", "other-model"),
        ] {
            assert_eq!(
                Offered::resolve(&offers, &model(requested, "xhigh")).unwrap(),
                model(expected, "xhigh")
            );
        }
        for (name, effort) in [("gpt-5.0-sol", "xhigh"), ("sol", "high"), ("sol", "ultra")] {
            assert_eq!(
                Offered::resolve(&offers, &model(name, effort)),
                Err(Unavailable::UnsupportedModel)
            );
        }
    }

    #[test]
    fn a_single_model_limit_stops_only_the_exact_release_even_outside_known_families() {
        let cases = [
            ("gpt-6.1-astra", "gpt-6.2-sol", false),
            ("gpt-6.1-astra", "gpt-6.2-astra", false),
            ("gpt-6.1-astra", "gpt-6.1-astra", true),
            ("other-model", "other-model", true),
            ("other-model", "another-model", false),
        ];
        for map in [None, Some(json!(null)), Some(json!({}))] {
            let actual = cases.map(|(slug, selected, _)| {
                let mut read = json!({"rateLimits":{
                    "limitId":"alias","normalModelSlug":slug,"primary":{"usedPercent":100}
                }});
                if let Some(each) = &map {
                    read["rateLimitsByLimitId"] = each.clone();
                }
                at_limit(
                    serde_json::from_value(read).unwrap(),
                    &model(selected, "high"),
                )
            });
            assert_eq!(actual, cases.map(|(_, _, limited)| limited), "{map:?}");
        }
    }

    #[test]
    fn a_plan_refusal_still_applies_when_only_another_model_reports_a_window() {
        let sol = model("gpt-6.2-sol", "high");
        let none = json!(null);
        let paid = json!({"hasCredits":true,"unlimited":false});
        let unlimited = json!({"hasCredits":false,"unlimited":true});
        for used in [100, 10] {
            let limited = |allowed: Option<bool>, credits: &Value, spent| {
                let astra = json!({
                    "limitId":"astra","normalModelSlug":"gpt-6.1-astra",
                    "primary":{"usedPercent":used},"credits":credits,"spendControlReached":spent
                });
                [
                    None,
                    Some(json!(null)),
                    Some(json!({})),
                    Some(json!({"astra":astra})),
                ]
                .map(|map| {
                    let mut read = json!({"ordinaryUsageAllowed":allowed,"rateLimits":astra});
                    if let Some(each) = map {
                        read["rateLimitsByLimitId"] = each;
                    }
                    at_limit(serde_json::from_value(read).unwrap(), &sol)
                })
            };
            assert_eq!(limited(Some(false), &none, false), [true; 4]);
            assert_eq!(limited(Some(false), &paid, false), [false; 4]);
            assert_eq!(limited(Some(false), &unlimited, false), [false; 4]);
            assert_eq!(limited(Some(false), &paid, true), [true; 4]);
            assert_eq!(limited(Some(true), &paid, true), [false; 4]);
            assert_eq!(limited(None, &none, false), [false; 4]);
        }
    }

    #[test]
    fn a_refused_plan_can_report_credits_and_spend_controls_on_separate_models() {
        let sol = model("gpt-6.2-sol", "high");
        for spent in [false, true] {
            let rates = serde_json::from_value(json!({
                "ordinaryUsageAllowed":false,"rateLimits":{},"rateLimitsByLimitId":{
                    "astra":{"limitId":"astra","normalModelSlug":"gpt-6.1-astra",
                        "credits":{"hasCredits":true,"unlimited":false}},
                    "other":{"limitId":"other","normalModelSlug":"other-model","spendControlReached":spent}
                }
            })).unwrap();
            assert_eq!(at_limit(rates, &sol), spent);
        }
    }

    #[test]
    fn account_credits_and_spend_limits_can_arrive_on_a_different_model() {
        let rates = |credits, spent| {
            serde_json::from_value(json!({
            "rateLimits":{},"rateLimitsByLimitId":{
                "codex":{"limitId":"codex","primary":{"usedPercent":10}},
                "limited":{"limitId":"limited","normalModelSlug":"other-model","primary":{"usedPercent":100}},
                "elsewhere":{"limitId":"elsewhere","normalModelSlug":"gpt-6.2-sol","credits":{"hasCredits":credits,"unlimited":false},"spendControlReached":spent}
            }
        })).unwrap()
        };
        let other = model("other-model", "high");
        assert!(!at_limit(
            rates(false, false),
            &model("gpt-6.2-sol", "high")
        ));
        assert!(at_limit(rates(false, false), &other));
        assert!(!at_limit(rates(true, false), &other));
        assert!(at_limit(rates(true, true), &other));
    }

    fn profile(dir: &Path) -> Profile {
        Profile {
            home: dir.into(),
            index: dir.into(),
            program: Program::at(dir.join("codex")),
        }
    }

    fn login() -> Logins {
        serde_json::from_value(json!({"activeSessionId":"login","sessions":[{
            "sessionId":"login","userId":"user","isActive":true,"selectedWorkspaceAccountId":"workspace"
        }]})).unwrap()
    }

    #[test]
    fn an_attempt_keeps_one_unambiguous_login_and_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let check =
            |sessions| Binding::verify(profile(dir.path()), Some("user".into()), None, sessions);
        let mut duplicate = login();
        duplicate.sessions.extend(login().sessions);
        assert!(check(duplicate).is_err());
        let mut wrong = login();
        wrong.sessions[0].user_id = Some("different".into());
        assert!(check(wrong).is_err());
        assert!(
            Binding::verify(
                profile(dir.path()),
                Some("user".into()),
                Some(Routing {
                    chatgpt_account_id: "different".into()
                }),
                login()
            )
            .is_err()
        );
        let binding = check(login()).unwrap();
        let agent = Codex::default();
        agent.bind(&binding).unwrap();
        for change in ["workspace", "user", "login", "index", "profile", "program"] {
            let mut other = binding.clone();
            match change {
                "workspace" => other.workspace.push('2'),
                "user" => other.user.push('2'),
                "login" => other.login.push('2'),
                "index" => other.profile.index.push("other"),
                "profile" => other.profile.home.push("other"),
                _ => other.profile.program = Program::at(dir.path().join("other")),
            }
            assert!(matches!(agent.bind(&other), Err(Unavailable::Unapproved)));
            Codex::default().bind(&other).unwrap();
        }
    }

    #[test]
    fn only_the_indexed_conversation_in_this_profiles_sessions_can_be_opened() {
        let root = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(root.path()).unwrap();
        let binding = Binding::verify(profile(&home), Some("user".into()), None, login()).unwrap();
        let thread = Uuid::from_u128(1);
        let session = Uuid::from_u128(2);
        let folder = home.join("sessions/2026/12/27");
        fs::create_dir_all(&folder).unwrap();
        let name = format!("rollout-2026-12-27T00-00-00-{thread}.jsonl");
        let path = folder.join(&name);
        fs::write(&path, "synthetic").unwrap();
        let mut page: Threads = serde_json::from_value(json!({"data":[{
            "id":thread,"sessionId":session,"modelProvider":"openai","ephemeral":false,"path":path
        }]}))
        .unwrap();
        assert!(binding.indexed(&page, thread, session).is_ok());
        assert!(binding.indexed(&page, thread, thread).is_err());
        assert!(binding.indexed(&page, session, thread).is_err());
        page.data[0].model_provider = "elsewhere".into();
        assert!(binding.indexed(&page, thread, session).is_err());
        page.data[0].model_provider = "openai".into();
        let outside = home.join(name);
        fs::write(&outside, "unrelated").unwrap();
        page.data[0].path = Some(outside);
        assert!(binding.indexed(&page, thread, session).is_err());
    }
}
