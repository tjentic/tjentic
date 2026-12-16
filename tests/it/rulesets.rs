//! Rulesets hold: every public tjentic repository's default branch, and that of each marketplace
//! this repository's `.claude/settings.json` declares and of each publisher it pins, keeps the
//! rules each pull request passes through. Its rulesets require a pull request, forbid force pushes and
//! deletion, and require the `review` status and checks that ran on the branch's latest merged
//! pull request, so a required check that never runs can't lock the repository. `review` is left
//! out of that last rule, because a Renovate pin pull request merges through the Renovate app's
//! bypass with no review, and that bypass must be exactly the app's, for pull requests only.
//!
//! This repository also defines its rulesets under `.github/rulesets/`, one file per branch in
//! the form GitHub's ruleset API takes, so an administrator can apply one with `gh api -X PUT`.
//! The ruleset GitHub applies to the branch the run checks must hold everything its file says.
//!
//! The rules come from GitHub's API, which any token can read for a public repository, through
//! `gh`. The API shows bypass actors only to a token that can administer the repository, so a run
//! without one checks the rest and says it skipped them. Private repositories can't have rulesets
//! on this plan, and CI's token doesn't see them. CI's Rulesets workflow runs the live case:
//!
//! ```sh
//! cargo test --locked --test it -- --ignored --nocapture rulesets::
//! ```
//!
//! It checks the definition of the branch `RULESETS_BRANCH` names, or of the default branch when
//! that is unset. The other cases check the rules on fixed answers.

use std::{collections::BTreeSet, fmt, fs, io, path::PathBuf, process::Command};

use serde_json::{Map, Value, json};
use tj::domain::forge::Repository;

const ORGANIZATION: &str = "tjentic";
/// This repository, whose rulesets `.github/rulesets/` defines.
const REPOSITORY: &str = "tjentic";
const REQUIRED_RULES: [&str; 3] = ["deletion", "non_fast_forward", "pull_request"];
const REVIEW: &str = "review";

/// The one bypass a default branch may have: the Renovate app, for pull requests.
fn renovate() -> Value {
    json!({"actor_id": 2740, "actor_type": "Integration", "bypass_mode": "pull_request"})
}

/// What a branch's rules lack.
#[derive(Debug, PartialEq)]
enum Problem {
    MissingRule(&'static str),
    NoRequiredCheck,
    ReviewNotRequired,
    Bypass(Vec<Value>),
    NeverRan(String),
    /// The ruleset a definition names isn't applied to its branch.
    Undefined(String),
    /// The applied ruleset differs from its definition in this top-level key.
    Differs(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRule(rule) => write!(f, "has no {rule} rule"),
            Self::NoRequiredCheck => write!(f, "requires no status check"),
            Self::ReviewNotRequired => write!(f, "does not require the '{REVIEW}' status"),
            Self::Bypass(actors) => write!(
                f,
                "lets {} bypass its rules, not exactly the Renovate app for pull requests ({})",
                Value::from(actors.clone()),
                renovate()
            ),
            Self::NeverRan(check) => write!(
                f,
                "requires '{check}', which did not run on its latest merged pull request"
            ),
            Self::Undefined(name) => write!(f, "has no ruleset named '{name}' applied"),
            Self::Differs(key) => {
                write!(f, "has a ruleset whose `{key}` differs from its definition")
            }
        }
    }
}

/// What GitHub says about one repository's branch.
struct Branch {
    /// Every rule GitHub applies to the branch, as `rules/branches/<branch>` lists them.
    rules: Vec<Value>,
    /// The bypass actors of every ruleset that applies, or `None` when the token can't read them.
    bypass: Option<Vec<Value>>,
    /// The checks that ran on the head of the latest pull request merged into the branch, or
    /// `None` when none has merged.
    ran: Option<BTreeSet<String>>,
}

impl Branch {
    fn required_checks(&self) -> BTreeSet<&str> {
        self.rules
            .iter()
            .filter(|rule| rule["type"] == "required_status_checks")
            .filter_map(|rule| rule["parameters"]["required_status_checks"].as_array())
            .flatten()
            .filter_map(|check| check["context"].as_str())
            .collect()
    }

    fn problems(&self) -> Vec<Problem> {
        let present: BTreeSet<&str> = self
            .rules
            .iter()
            .filter_map(|rule| rule["type"].as_str())
            .collect();
        let mut problems: Vec<Problem> = REQUIRED_RULES
            .into_iter()
            .filter(|rule| !present.contains(rule))
            .map(Problem::MissingRule)
            .collect();
        let required = self.required_checks();
        if required.is_empty() {
            problems.push(Problem::NoRequiredCheck);
            return problems;
        }
        if !required.contains(REVIEW) {
            problems.push(Problem::ReviewNotRequired);
        }
        if let Some(actors) = &self.bypass
            && *actors != [renovate()]
        {
            problems.push(Problem::Bypass(actors.clone()));
        }
        if let Some(ran) = &self.ran {
            problems.extend(
                required
                    .into_iter()
                    .filter(|check| *check != REVIEW && !ran.contains(*check))
                    .map(|check| Problem::NeverRan(check.to_owned())),
            );
        }
        problems
    }
}

/// How the ruleset GitHub applies differs from its `definition`: one problem for each top-level
/// key whose value the applied ruleset doesn't hold. Bypass actors are compared only when the
/// token can read them.
fn differences(definition: &Map<String, Value>, applied: &Value) -> Vec<Problem> {
    definition
        .iter()
        .filter(|(key, _)| *key != "bypass_actors" || applied.get(key.as_str()).is_some())
        .filter(|(key, wanted)| !holds(&applied[key.as_str()], wanted))
        .map(|(key, _)| Problem::Differs(key.clone()))
        .collect()
}

/// Whether `applied` holds everything `wanted` says: each key of an object, the same number of
/// array elements, each held by its own element in any order, and every other value exactly.
/// GitHub adds keys, such as a rule's defaults, that a definition needn't name.
fn holds(applied: &Value, wanted: &Value) -> bool {
    match (applied, wanted) {
        (Value::Object(applied), Value::Object(wanted)) => wanted
            .iter()
            .all(|(key, wanted)| applied.get(key).is_some_and(|value| holds(value, wanted))),
        (Value::Array(applied), Value::Array(wanted)) => {
            matched(&applied.iter().collect::<Vec<_>>(), wanted)
        }
        _ => applied == wanted,
    }
}

/// Whether each of `wanted` is held by its own element of `applied`, with none left over, trying
/// every pairing, since one element may hold several of `wanted`.
fn matched(applied: &[&Value], wanted: &[Value]) -> bool {
    let Some((first, rest)) = wanted.split_first() else {
        return applied.is_empty();
    };
    applied.iter().enumerate().any(|(index, value)| {
        holds(value, first) && {
            let mut others = applied.to_vec();
            others.remove(index);
            matched(&others, rest)
        }
    })
}

/// GitHub's answer to a GET of `path`, through `gh api`.
fn api(path: &str) -> Value {
    gh(&[path])
}

/// Every page of GitHub's answer to a GET of `path`, each a value of its own.
fn pages(path: &str) -> Vec<Value> {
    match gh(&["--paginate", "--slurp", path]) {
        Value::Array(pages) => pages,
        other => panic!("gh api --slurp {path} gave {other}"),
    }
}

/// Every item of a listing at `path`, across its pages.
fn listing(path: &str) -> Vec<Value> {
    pages(path)
        .into_iter()
        .flat_map(|page| match page {
            Value::Array(items) => items,
            other => panic!("{path} gave a page that isn't a list: {other}"),
        })
        .collect()
}

fn gh(arguments: &[&str]) -> Value {
    let output = Command::new("gh")
        .arg("api")
        .args(arguments)
        .output()
        .expect("run gh");
    assert!(
        output.status.success(),
        "gh api {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("gh api prints JSON")
}

/// The pull request merged last among `pulls`, which GitHub lists by when each was last updated:
/// an old merged pull request that gets a comment is listed first, and its head may predate a
/// required check.
fn latest_merged(pulls: &[Value]) -> Option<&Value> {
    pulls
        .iter()
        .filter_map(|pull| Some((pull["merged_at"].as_str()?, pull)))
        .max_by_key(|(merged_at, _)| *merged_at)
        .map(|(_, pull)| pull)
}

/// The checks that ran on the head of the latest pull request merged into `branch` of
/// `repository`, an `owner/name`.
fn checks_that_ran(repository: &str, branch: &str) -> Option<BTreeSet<String>> {
    let pulls = listing(&format!(
        "repos/{repository}/pulls?state=closed&base={branch}&sort=updated&direction=desc&per_page=100"
    ));
    let merged = latest_merged(&pulls)?;
    let commit = format!(
        "repos/{repository}/commits/{}",
        merged["head"]["sha"].as_str()?
    );
    let runs = pages(&format!("{commit}/check-runs?per_page=100"))
        .into_iter()
        .flat_map(|page| page["check_runs"].as_array().cloned().unwrap_or_default());
    let statuses = api(&format!("{commit}/status"))["statuses"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Some(
        runs.filter_map(|run| run["name"].as_str().map(str::to_owned))
            .chain(
                statuses
                    .iter()
                    .filter_map(|status| status["context"].as_str().map(str::to_owned)),
            )
            .collect(),
    )
}

/// Every ruleset GitHub applies to `branch`, each in full.
fn rulesets(repository: &str, rules: &[Value]) -> Vec<Value> {
    let ids: BTreeSet<u64> = rules
        .iter()
        .filter_map(|rule| rule["ruleset_id"].as_u64())
        .collect();
    ids.into_iter()
        .map(|id| api(&format!("repos/{repository}/rulesets/{id}")))
        .collect()
}

/// What GitHub says about `repository`'s branch `name`, and the rulesets it applies there.
/// `repository` is an `owner/name`.
fn read_branch(repository: &str, name: &str) -> (Branch, Vec<Value>) {
    let rules = listing(&format!("repos/{repository}/rules/branches/{name}"));
    let applied = rulesets(repository, &rules);
    let bypass = applied
        .iter()
        .map(|ruleset| ruleset["bypass_actors"].as_array().cloned())
        .collect::<Option<Vec<_>>>()
        .map(|actors| actors.concat());
    let ran = checks_that_ran(repository, name);
    (Branch { rules, bypass, ran }, applied)
}

/// The GitHub repository of each marketplace this repository's `.claude/settings.json`
/// declares, and of each publisher one pins, as `owner/name`: sessions here load the plugins its
/// pins name, from those repositories.
fn plugin_repositories() -> BTreeSet<String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".claude/settings.json");
    let settings: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    settings["extraKnownMarketplaces"]
        .as_object()
        .into_iter()
        .flat_map(Map::values)
        .filter_map(|declared| {
            let source = &declared["source"];
            let repository = match source["source"].as_str()? {
                "github" => Repository::parse(source["repo"].as_str()?),
                "git" => Repository::parse_url(source["url"].as_str()?),
                _ => return None,
            };
            repository.ok()
        })
        .flat_map(|marketplace| {
            let manifest = gh(&[
                "--header",
                "Accept: application/vnd.github.raw+json",
                &format!("repos/{marketplace}/contents/.claude-plugin/marketplace.json"),
            ]);
            publishers(&manifest)
                .into_iter()
                .chain([marketplace.to_string()])
        })
        .collect()
}

/// The GitHub repositories the marketplace `manifest` publishes plugins from, beside its own.
fn publishers(manifest: &Value) -> BTreeSet<String> {
    manifest["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|plugin| {
            let source = &plugin["source"];
            let repository = match source["repo"].as_str() {
                Some(repository) => Repository::parse(repository),
                None => Repository::parse_url(source["url"].as_str()?),
            };
            Some(repository.ok()?.to_string())
        })
        .collect()
}

/// The definition of `branch`'s ruleset under `.github/rulesets/`, if this repository has one.
fn definition(branch: &str) -> Option<(PathBuf, Map<String, Value>)> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".github/rulesets")
        .join(format!("{branch}.json"));
    match fs::read_to_string(&path) {
        Ok(text) => Some((
            path.clone(),
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("{} isn't a JSON object: {error}", path.display())),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => panic!("read {}: {error}", path.display()),
    }
}

#[test]
#[ignore = "reads the rulesets of every public tjentic repository, the declared marketplace and its publishers from GitHub; CI's Rulesets job runs it"]
fn every_public_tjentic_repository_and_publisher_loaded_here_keeps_its_rules() {
    let repositories = listing(&format!(
        "orgs/{ORGANIZATION}/repos?type=public&per_page=100"
    ));
    let mut failed = Vec::new();
    let checked = repositories
        .iter()
        .filter(|repo| repo["archived"] != true)
        .map(|repo| repo["full_name"].as_str().unwrap().to_owned())
        .chain(plugin_repositories())
        .collect::<BTreeSet<_>>();
    for name in checked {
        let default = api(&format!("repos/{name}"))["default_branch"]
            .as_str()
            .unwrap()
            .to_owned();
        let default = default.as_str();
        let (branch, _) = read_branch(&name, default);
        if branch.bypass.is_none() {
            println!("::notice::{name}: skipped the bypass actors, which this token cannot read");
        }
        let problems = branch.problems();
        for problem in &problems {
            println!("::error::{name}: {default} {problem}");
        }
        println!(
            "{name}: {}",
            if problems.is_empty() {
                "holds"
            } else {
                "fails"
            }
        );
        if !problems.is_empty() {
            failed.push(name);
        }
    }

    let target = std::env::var("RULESETS_BRANCH").unwrap_or_else(|_| {
        api(&format!("repos/{ORGANIZATION}/{REPOSITORY}"))["default_branch"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    if let Some((path, definition)) = definition(&target) {
        let (_, applied) = read_branch(&format!("{ORGANIZATION}/{REPOSITORY}"), &target);
        let name = definition["name"].as_str().unwrap_or_default();
        let problems = match applied.iter().find(|ruleset| ruleset["name"] == name) {
            Some(ruleset) => differences(&definition, ruleset),
            None => vec![Problem::Undefined(name.to_owned())],
        };
        let file = path.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap();
        for problem in &problems {
            println!(
                "::error file={}::{ORGANIZATION}/{REPOSITORY}: {target} {problem}",
                file.display()
            );
        }
        println!(
            "{ORGANIZATION}/{REPOSITORY}: {target} {} {}",
            if problems.is_empty() {
                "holds"
            } else {
                "differs from"
            },
            file.display()
        );
        if !problems.is_empty() {
            failed.push(format!("{REPOSITORY}'s {target} definition"));
        }
    }

    assert!(failed.is_empty(), "rules don't hold for {failed:?}");
}

#[test]
fn a_marketplaces_publishers_are_the_github_repositories_it_lists() {
    let manifest = json!({"plugins": [
        {"name": "a", "source": {"source": "url", "url": "https://github.com/acme/a.git"}},
        {"name": "b", "source": {"source": "git-subdir", "url": "https://github.com/acme/a"}},
        {"name": "c", "source": {"source": "github", "repo": "acme/c"}},
        {"name": "d", "source": "./plugins/d"},
        {"name": "e", "source": {"source": "npm", "package": "e"}},
    ]});

    assert_eq!(
        publishers(&manifest).into_iter().collect::<Vec<_>>(),
        ["acme/a", "acme/c"]
    );
}

/// The rules of a branch whose one ruleset requires `checks`.
fn rules(checks: &[&str]) -> Vec<Value> {
    let contexts: Vec<Value> = checks
        .iter()
        .map(|check| json!({"context": check}))
        .collect();
    vec![
        json!({"type": "deletion", "ruleset_id": 7}),
        json!({"type": "non_fast_forward", "ruleset_id": 7}),
        json!({"type": "pull_request", "ruleset_id": 7, "parameters": {}}),
        json!({
            "type": "required_status_checks",
            "ruleset_id": 7,
            "parameters": {"required_status_checks": contexts},
        }),
    ]
}

fn ran(checks: &[&str]) -> BTreeSet<String> {
    checks.iter().map(|check| (*check).to_owned()).collect()
}

const REQUIRED: [&str; 2] = ["CI complete", REVIEW];

#[test]
fn a_branch_requiring_review_with_the_renovate_bypass_holds() {
    let branch = Branch {
        rules: rules(&REQUIRED),
        bypass: Some(vec![renovate()]),
        ran: Some(ran(&["CI complete"])),
    };

    assert_eq!(branch.problems(), []);
}

#[test]
fn a_missing_rule_review_or_check_is_a_problem() {
    let mut missing = rules(&["CI complete"]);
    missing.retain(|rule| rule["type"] != "deletion");
    let branch = Branch {
        rules: missing,
        bypass: Some(vec![renovate()]),
        ran: Some(ran(&["CI complete"])),
    };

    assert_eq!(
        branch.problems(),
        [Problem::MissingRule("deletion"), Problem::ReviewNotRequired]
    );
    let none = Branch {
        rules: rules(&[]),
        bypass: None,
        ran: None,
    };
    assert_eq!(none.problems(), [Problem::NoRequiredCheck]);
}

#[test]
fn any_bypass_but_the_renovate_app_for_pull_requests_is_a_problem() {
    let always = json!({"actor_id": 2740, "actor_type": "Integration", "bypass_mode": "always"});
    let other = json!({"actor_id": 1, "actor_type": "Integration", "bypass_mode": "pull_request"});
    let role = json!({"actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always"});
    for actors in [vec![], vec![always], vec![other], vec![renovate(), role]] {
        let branch = Branch {
            rules: rules(&REQUIRED),
            bypass: Some(actors.clone()),
            ran: Some(ran(&["CI complete"])),
        };

        assert_eq!(branch.problems(), [Problem::Bypass(actors)]);
    }
}

#[test]
fn a_token_that_cannot_read_bypass_actors_checks_the_rest() {
    let branch = Branch {
        rules: rules(&REQUIRED),
        bypass: None,
        ran: Some(ran(&["CI complete"])),
    };

    assert_eq!(branch.problems(), []);
}

#[test]
fn every_required_check_but_review_must_have_run_on_the_latest_merged_pull_request() {
    let branch = Branch {
        rules: rules(&REQUIRED),
        bypass: Some(vec![renovate()]),
        ran: Some(ran(&[])),
    };
    let unmerged = Branch {
        rules: rules(&REQUIRED),
        bypass: Some(vec![renovate()]),
        ran: None,
    };

    assert_eq!(
        branch.problems(),
        [Problem::NeverRan("CI complete".to_owned())]
    );
    assert_eq!(unmerged.problems(), []);
}

#[test]
fn the_latest_merged_pull_request_is_the_one_merged_last_not_the_one_updated_last() {
    let pulls = [
        json!({"number": 1, "merged_at": null}),
        json!({"number": 2, "merged_at": "2026-12-05T00:12:30Z"}),
        json!({"number": 3, "merged_at": "2026-12-16T01:13:09Z"}),
        json!({"number": 4, "merged_at": "2026-12-09T00:00:00Z"}),
    ];

    assert_eq!(
        latest_merged(&pulls).map(|pull| &pull["number"]),
        Some(&json!(3))
    );
    assert_eq!(latest_merged(&[json!({"merged_at": null})]), None);
    assert_eq!(latest_merged(&[]), None);
}

/// The ruleset GitHub returns for a definition of `checks`, with the keys and defaults it adds.
fn applied(checks: &[&str]) -> Value {
    json!({
        "id": 7,
        "name": "main",
        "target": "branch",
        "source": "tjentic/tjentic",
        "enforcement": "active",
        "conditions": {"ref_name": {"exclude": [], "include": ["~DEFAULT_BRANCH"]}},
        "rules": rules(checks)
            .into_iter()
            .map(|mut rule| {
                rule.as_object_mut().unwrap().remove("ruleset_id");
                if rule["type"] == "required_status_checks" {
                    rule["parameters"]["strict_required_status_checks_policy"] = json!(false);
                }
                rule
            })
            .collect::<Vec<_>>(),
        "bypass_actors": [renovate()],
    })
}

/// `value`, an object, as a definition.
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("{other} isn't an object"),
    }
}

#[test]
fn the_main_definition_requires_the_aggregate_check_the_item_check_and_review() {
    let (_, definition) = definition("main").expect(".github/rulesets/main.json");
    let branch = Branch {
        rules: definition["rules"].as_array().unwrap().clone(),
        bypass: Some(definition["bypass_actors"].as_array().unwrap().clone()),
        ran: Some(ran(&["CI complete", "Item / Linked item"])),
    };

    assert_eq!(
        branch.required_checks(),
        BTreeSet::from(["CI complete", "Item / Linked item", REVIEW])
    );
    assert_eq!(branch.problems(), []);
}

#[test]
fn a_ruleset_holds_its_definition_in_any_order_with_the_keys_github_adds() {
    let definition = object(json!({
        "name": "main",
        "enforcement": "active",
        "rules": applied(&[REVIEW, "CI complete"])["rules"].as_array().unwrap().iter().rev()
            .map(|rule| {
                let mut rule = rule.clone();
                if let Some(parameters) = rule.get_mut("parameters").and_then(Value::as_object_mut) {
                    parameters.remove("strict_required_status_checks_policy");
                }
                rule
            })
            .collect::<Vec<_>>(),
        "bypass_actors": [renovate()],
    }));

    assert_eq!(differences(&definition, &applied(&REQUIRED)), []);
    // The first element held could be the one only the second wanted element fits.
    assert!(holds(
        &json!([{"a": 1, "b": 2}, {"a": 1}]),
        &json!([{"a": 1}, {"a": 1, "b": 2}])
    ));
    assert!(!holds(
        &json!([{"a": 1}, {"a": 1}]),
        &json!([{"a": 1}, {"a": 1, "b": 2}])
    ));
}

#[test]
fn a_ruleset_that_requires_other_checks_or_lacks_a_rule_differs_from_its_definition() {
    let definition = object(applied(&REQUIRED));
    let mut extra = applied(&REQUIRED);
    extra["rules"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type": "creation"}));
    let mut disabled = applied(&REQUIRED);
    disabled["enforcement"] = json!("disabled");

    assert_eq!(
        differences(&definition, &applied(&["Native item creation", REVIEW])),
        [Problem::Differs("rules".to_owned())]
    );
    assert_eq!(
        differences(&definition, &applied(&[REVIEW])),
        [Problem::Differs("rules".to_owned())]
    );
    assert_eq!(
        differences(&definition, &extra),
        [Problem::Differs("rules".to_owned())]
    );
    assert_eq!(
        differences(&definition, &disabled),
        [Problem::Differs("enforcement".to_owned())]
    );
}

#[test]
fn bypass_actors_are_compared_only_when_the_token_can_read_them() {
    let definition = object(applied(&REQUIRED));
    let mut hidden = applied(&REQUIRED);
    hidden.as_object_mut().unwrap().remove("bypass_actors");
    let mut other = applied(&REQUIRED);
    other["bypass_actors"] = json!([]);

    assert_eq!(differences(&definition, &hidden), []);
    assert_eq!(
        differences(&definition, &other),
        [Problem::Differs("bypass_actors".to_owned())]
    );
}
