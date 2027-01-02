//! A copy of a conversation on each real client: it knows what was said, runs on its lane with the
//! original's permissions, and is told whose work is whose. The original goes on without it.

use std::{fs, path::Path, process::Output};

use serde_json::{Value, json};
use tj::domain::session::Caller;
use uuid::Uuid;

use super::{
    super::{
        client::Client,
        model::{Model, occurrences},
        plugins::{self, UNUSED},
        profile::{Profile, run, succeeded},
    },
    tab::Tab,
};

/// What the copy does.
const TASK: &str = "Read the parser";

/// What was said before it was made.
const SAID: &str = "What is the parser for?";

/// How the first message of a copy starts.
const COPY: &str = "You are a copy of another conversation";

/// What TJ holds of the handoff of `item` in `project`: its transfer, and who owns it.
fn handed(profile: &Profile, project: &Path, item: &str) -> (String, Option<Uuid>) {
    let status = profile.tj(project, &["item", "status", item, "--json"]);
    let status: Value = serde_json::from_str(&succeeded(&status, "tj item status")).unwrap();
    let transfer = status["transfers"][0]["transfer"]
        .as_str()
        .unwrap()
        .to_owned();
    let owner = status["owner"].as_str();
    (transfer, owner.map(|id| Uuid::parse_str(id).unwrap()))
}

/// The permissions a copy starts with, which `told` ends with.
fn permissions(told: &str) -> String {
    let (_, permissions) = told
        .split_once(" may: ")
        .unwrap_or_else(|| panic!("{told}"));
    permissions
        .split_once(".\n")
        .map_or(permissions, |(first, _)| first)
        .trim_end_matches('.')
        .to_owned()
}

/// The first request of the copy.
fn first_request(model: &Model) -> Option<Value> {
    let mut requests = model.requests().into_iter();
    requests.find(|request| occurrences(request, COPY) > 0)
}

/// Fails unless `request` is a copy's first: with what was said before, on L6, and told the task.
fn starts_a_copy(client: Client, request: &Value) {
    assert!(occurrences(request, SAID) > 0, "it lost what was said");
    let ran = client.runs_on(request);
    let (family, effort) = client.clerical();
    assert!(ran.0.contains(family) && ran.1 == effort, "{ran:?}");
    for part in ["keeps its work item", "TJ managed launch", TASK] {
        assert!(occurrences(request, part) > 0, "it isn't told {part:?}");
    }
}

fn a_copy_in_a_tab_knows_what_was_said_and_goes_its_own_way(client: Client) {
    let model = Model::start();
    let mut profile = Profile::new(&model);
    profile.open_no_tabs();
    let (github, project) = (plugins::github(), plugins::project(&profile));
    let tab = Tab::selecting(client, &profile, &model, &project, &github);
    match client {
        Client::Claude => tab.switch_mode(),
        Client::Codex => {
            // What the user allows a new session is no longer what the original has.
            let config = profile.folder("codex/config.toml");
            let own = fs::read_to_string(&config).unwrap();
            fs::write(config, own.replace("danger-full-access", "read-only")).unwrap();
        }
    }
    tab.say(SAID);
    match client {
        Client::Claude => model.call_claude("Skill", json!({"skill": "notes:pace"})),
        Client::Codex => {
            let file = plugins::codex_file(&model.request_with(SAID).unwrap(), "pace");
            model.call_codex(
                None,
                "exec_command",
                json!({"cmd": format!("cat '{file}'")}),
            )
        }
    };
    model.only_when_asked("Pace yourself.");
    tab.say("Pace yourself.");
    let original = tab.conversation();

    // It opens while the original's turn goes on.
    let place = json!({"place": "tab", "fork": true, "tab_title": "Parser"});
    let answer = tab.answer(TASK, place);
    let call = model.call_tj("lane", answer);
    let turn = model.hold_after(&call);
    tab.send("Now answer.");
    tab.until("the tab was never offered", || {
        model.output(&call).is_some()
    });
    let told = model.output(&call).unwrap();
    assert!(told.contains("as a copy of this conversation"), "{told}");
    let (transfer, _) = handed(&profile, &project, TASK);
    let copy = Tab::recipient(client, &profile, &model, &project, &github, &transfer);

    copy.until("the copy never asked the model", || {
        first_request(&model).is_some()
    });
    starts_a_copy(client, &first_request(&model).unwrap());
    copy.rests();
    drop(turn);
    tab.rests();
    tab.say("And the lexer?");
    let went_on = model.request_with("And the lexer?").unwrap();
    assert_eq!(occurrences(&went_on, COPY), 0, "the original saw its copy");
    let saved = tab.conversations();
    let others: Vec<_> = saved.into_iter().filter(|id| *id != original).collect();
    let [copied] = others[..] else {
        panic!("not one copy: {others:?}");
    };

    // Each tab's own agent and its own `tj restart` act on that tab's conversation.
    let stays = copy.judges("Read the lexer", "here");
    assert!(stays.contains("already on L6"), "{stays}");
    succeeded(&copy.restart(copied), "tj restart of the copy");
    copy.rests();
    copy.say("And the printer?");
    let again = model.request_with("And the printer?").unwrap();
    assert!(occurrences(&again, COPY) > 0 && occurrences(&again, SAID) > 0);
    copy.compacts();
    copy.say("And the linker?");
    let compacted = model.request_with("And the linker?").unwrap();
    assert_eq!(occurrences(&compacted, UNUSED), 1, "{compacted}");
    succeeded(&tab.restart(original), "tj restart of the original");
    tab.rests();
    tab.say("And the checker?");
    let again = model.request_with("And the checker?").unwrap();
    assert!(occurrences(&again, COPY) == 0 && occurrences(&again, SAID) > 0);

    // Which thread a Codex tab opened is recorded once it closes, and its item is its own then.
    drop(copy);
    tab.until("the copy never took its item", || {
        handed(&profile, &project, TASK).1 == Some(copied)
    });

    // Another copy says what the first one may do.
    let from = copied.to_string();
    let another = ["fork", "Read more", "--title", "More", "--from", &from];
    let again = succeeded(&profile.tj(&project, &another), "tj fork");
    assert_eq!(permissions(&again), permissions(&told));
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_copy_in_a_tab_knows_what_was_said_and_goes_its_own_way() {
    a_copy_in_a_tab_knows_what_was_said_and_goes_its_own_way(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_copy_in_a_tab_knows_what_was_said_and_goes_its_own_way() {
    a_copy_in_a_tab_knows_what_was_said_and_goes_its_own_way(Client::Codex);
}

fn a_copy_that_is_a_subagent_reports_back_to_its_original(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let (github, project) = (plugins::github(), plugins::project(&profile));
    let tab = Tab::selecting(client, &profile, &model, &project, &github);
    tab.say(SAID);

    let answer = tab.answer(TASK, json!({"place": "agents:l6", "fork": true}));
    let call = model.call_tj("lane", answer);
    let turn = model.hold_after(&call);
    tab.send("Now answer.");
    tab.until("the copy never asked the model", || {
        first_request(&model).is_some()
    });
    drop(turn);
    tab.rests();

    let first = first_request(&model).unwrap();
    starts_a_copy(client, &first);
    assert!(occurrences(&first, "report back when the task is done") > 0);
    let told = model.output(&call).unwrap();
    let (_, rest) = told
        .split_once("subagent ")
        .unwrap_or_else(|| panic!("{told}"));
    let agent = &rest[..36];
    let answer = tab.calls("wait", "What did it say?", json!({"agent": agent}));
    assert!(answer.contains("Done."), "{answer}");
    let went_on = model.request_with("What did it say?").unwrap();
    assert_eq!(occurrences(&went_on, COPY), 0, "the original saw its copy");
    // What it copied its original spent, so its own turn, on its lane, is all it has.
    let listed = succeeded(&profile.tj(&project, &["lane"]), "tj lane").to_lowercase();
    let (_, spent) = listed.split_once("in thousands of tokens").unwrap();
    let copy = spent.lines().last().unwrap().split_whitespace();
    let (family, effort) = client.clerical();
    assert_eq!(
        copy.skip(1).collect::<Vec<_>>(),
        ["agents:l6", &format!("{family},"), effort, "1", "0", "1"],
        "{listed}"
    );
    assert!(!spent.contains("no record"), "{listed}");
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_copy_that_is_a_subagent_reports_back_to_its_original() {
    a_copy_that_is_a_subagent_reports_back_to_its_original(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_copy_that_is_a_subagent_reports_back_to_its_original() {
    a_copy_that_is_a_subagent_reports_back_to_its_original(Client::Codex);
}

/// `tj` with `arguments` in `folder`, as the agent of `client`'s conversation `id` runs it.
fn agent_s(
    profile: &Profile,
    client: Client,
    id: &str,
    folder: &Path,
    arguments: &[&str],
) -> Output {
    let mut command = profile.command(env!("CARGO_BIN_EXE_tj"));
    match client {
        Client::Claude => command
            .env(Caller::CLAUDE_CODE, "1")
            .env(Caller::CLAUDE_SESSION, id),
        Client::Codex => command.env(Caller::CODEX_THREAD, id),
    };
    command.args(arguments).current_dir(folder);
    run(command)
}

fn a_copy_opens_in_another_folder_than_its_original_s(client: Client) {
    let model = Model::start();
    let mut profile = Profile::new(&model);
    profile.open_no_tabs();
    let (github, project) = (plugins::github(), plugins::project(&profile));
    let elsewhere = profile.project("elsewhere", &[]);
    let original = client.print(&profile, &project, SAID).session;
    client.admit(&profile, &dunce::canonicalize(&elsewhere).unwrap());
    let fork = ["fork", TASK, "--title", "Parser"];
    let agent = |arguments: &[&str]| {
        let told = agent_s(&profile, client, &original, &elsewhere, arguments);
        succeeded(&told, "tj fork")
    };
    let asked: Value = serde_json::from_str(&agent(&fork)).unwrap();
    let judgement = asked["judgement"].as_str().unwrap();
    let answer = [
        "--judgement",
        judgement,
        "--lane",
        "L6",
        "--reason",
        "short",
    ];
    agent(&[&fork[..], &answer].concat());
    let (transfer, _) = handed(&profile, &elsewhere, TASK);

    let copy = Tab::recipient(client, &profile, &model, &elsewhere, &github, &transfer);

    copy.until("the copy never asked the model", || {
        first_request(&model).is_some()
    });
    starts_a_copy(client, &first_request(&model).unwrap());
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_copy_opens_in_another_folder_than_its_original_s() {
    a_copy_opens_in_another_folder_than_its_original_s(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_copy_opens_in_another_folder_than_its_original_s() {
    a_copy_opens_in_another_folder_than_its_original_s(Client::Codex);
}
