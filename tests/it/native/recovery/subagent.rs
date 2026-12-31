//! A subagent on each real client: it runs on its lane with the skills its session has, can start
//! no agent of its client's own, and its session hears that it finished and reads what it answered
//! and was refused.

use std::{fs, io::Write as _};

use serde_json::{Value, json};

#[cfg(unix)]
use super::super::delivery::skills as covering;
use super::{
    super::{
        client::Client,
        model::{Model, occurrences},
        plugins::{self, ALWAYS, LISTED, UNUSED},
        profile::Profile,
    },
    tab::Tab,
};

/// What the subagent does.
const TASK: &str = "Read the parser";

/// How the tools that start an agent of a client's own are offered: Claude's by name, and Codex's
/// also in the text of the tool its newer models call the others through.
const OWN: [&str; 4] = [
    r#""name":"Agent""#,
    r#""name":"Task""#,
    r#""name":"Workflow""#,
    "spawn_agent",
];

/// The tools `request` offers, as JSON: Codex's newer models get theirs in its input.
fn offered(request: &Value) -> String {
    let items = request["input"].as_array().into_iter().flatten();
    std::iter::once(request)
        .chain(items)
        .map(|holder| holder["tools"].to_string())
        .collect()
}

fn a_subagent_works_on_its_lane_and_its_session_reads_its_answer(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    // This user switched on the newer of Codex's two kinds of subagent tools, which Sol has.
    let config = profile.folder("codex/config.toml");
    let mut config = fs::File::options().append(true).open(config).unwrap();
    config
        .write_all(b"[features]\nmulti_agent_v2 = true\n")
        .unwrap();
    let (github, project) = (plugins::github(), plugins::project(&profile));
    let tab = Tab::selecting(client, &profile, &model, &project, &github);
    let refused = match client {
        Client::Claude => model.call_claude("Bash", json!({"command": "touch refused"})),
        Client::Codex => model.call_codex(
            None,
            "exec_command",
            json!({
                "cmd": "touch refused",
                "sandbox_permissions": "require_escalated",
                "justification": "To write it",
            }),
        ),
    };
    model.only_when_asked(TASK);

    // Neither lane is what the user's own settings run. Codex's Sol has the subagent tools that
    // this user switched on.
    let (place, (family, effort)) = match client {
        Client::Claude => ("agents:l6", client.clerical()),
        Client::Codex => ("agents:l3", ("sol", "high")),
    };

    let told = tab.judges(TASK, place);

    let (_, rest) = told
        .split_once("subagent ")
        .unwrap_or_else(|| panic!("{told}"));
    let agent = &rest[..36];
    // A Codex session hears nothing while it is open: `wait` is how it learns.
    if matches!(client, Client::Claude) {
        let heard = format!("Subagent {agent} finished");
        tab.until("the session never heard of its subagent", || {
            let requests = model.requests();
            requests
                .iter()
                .any(|request| request.to_string().contains(&heard))
        });
        tab.rests();
    }
    let answer = tab.calls("wait", "What did it say?", json!({"agent": agent}));
    assert!(answer.contains("Done."), "{answer}");
    assert!(answer.contains("needed the user's yes"), "{answer}");
    assert!(answer.contains("touch refused"), "{answer}");
    assert!(model.output(&refused).is_some());
    assert!(!tab.project.join("refused").exists());

    let request = model.request_with(TASK).unwrap();
    let ran = client.runs_on(&request);
    assert!(ran.0.contains(family) && ran.1 == effort, "{ran:?}");
    assert!(request.to_string().contains("You are a subagent"));
    let session = model.request_with("What did it say?").unwrap();
    for (who, request) in [("the subagent", &request), ("its session", &session)] {
        let tools = offered(request);
        assert!(tools.contains("watch_pull_request"), "{who}: {tools}");
        for own in OWN {
            assert!(!tools.contains(own), "{who} was offered {own}");
        }
        let times = |text: &str| occurrences(request, text);
        assert!(
            times(&format!("notes: {LISTED}")) >= 1,
            "{who} lists no notes:pace"
        );
        assert!(times("notes's voice") >= 1, "{who} lists no notes:voice");
        assert_eq!(
            times(&format!("notes: {ALWAYS}")),
            1,
            "{who}'s always-on text"
        );
        assert_eq!((times(UNUSED), times("unpicked")), (0, 0), "{who}");
    }

    // A model that calls one all the same starts nothing.
    let own = "Read the lexer";
    let forced = match client {
        Client::Claude => model.call_claude(
            "Agent",
            json!({"description": own, "prompt": own, "subagent_type": "general-purpose"}),
        ),
        Client::Codex => model.call_codex(
            None,
            "spawn_agent",
            json!({"message": own, "task_name": "lexer"}),
        ),
    };
    tab.say("Start one yourself.");
    tab.until("the call was never answered", || {
        model.output(&forced).is_some()
    });
    assert!(model.request_with(own).is_none(), "its client started one");
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_subagent_works_on_its_lane_and_its_session_reads_its_answer() {
    a_subagent_works_on_its_lane_and_its_session_reads_its_answer(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_subagent_works_on_its_lane_and_its_session_reads_its_answer() {
    a_subagent_works_on_its_lane_and_its_session_reads_its_answer(Client::Codex);
}

/// TJ's hook works in a subagent, which has no screen.
#[cfg(unix)]
fn a_subagent_is_given_the_skill_that_covers_a_step_before_it(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let (github, project) = (covering::github(), covering::project(&profile));
    let tab = Tab::selecting(client, &profile, &model, &project, &github);
    let page = project.join("docs/page.md");
    let write = match client {
        Client::Claude => model.call_claude("Write", json!({"file_path": page, "content": "x"})),
        Client::Codex => {
            let command = json!({"cmd": "echo x > docs/page.md"});
            model.call_codex(None, "exec_command", command)
        }
    };
    model.only_when_asked(TASK);

    tab.judges(TASK, "agents:l6");

    tab.until("the subagent's step was never answered", || {
        model.output(&write).is_some()
    });
    let answer = model.output(&write).unwrap();
    assert!(
        answer.contains("notes:pages covers docs/page.md"),
        "{answer}"
    );
    assert!(!page.exists());
}

#[test]
#[cfg(unix)]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_subagent_is_given_the_skill_that_covers_a_step_before_it() {
    a_subagent_is_given_the_skill_that_covers_a_step_before_it(Client::Claude);
}

#[test]
#[cfg(unix)]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_subagent_is_given_the_skill_that_covers_a_step_before_it() {
    a_subagent_is_given_the_skill_that_covers_a_step_before_it(Client::Codex);
}
