//! A session restarted in its own tab: what was said, the lane its work moved to and the
//! permissions it was switched to all come back, on each client's own screen.

use std::fs;

use serde_json::json;

use super::{
    super::{
        client::Client,
        model::{Model, occurrences},
        profile::{Profile, succeeded},
    },
    tab::Tab,
};

fn a_conversation_moves_onto_its_lane_and_keeps_it(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let tab = Tab::open(client, &profile, &model);

    tab.say("What is the parser for?");
    let told = tab.judges("Read the parser", "here");
    assert!(told.contains("End your turn"), "{told}");

    let went_on = || {
        let mut requests = model.requests().into_iter();
        requests.rfind(|request| request.to_string().contains("TJ restarted this session"))
    };
    tab.until("the conversation never went on", || went_on().is_some());
    let moved = client.runs_on(&went_on().unwrap());
    let (family, effort) = client.clerical();
    assert!(moved.0.contains(family) && moved.1 == effort, "{moved:?}");
    tab.rests();
    if matches!(client, Client::Codex) {
        // What the user allows a new session is no longer what this one has.
        let config = profile.folder("codex/config.toml");
        let own = fs::read_to_string(&config).unwrap();
        fs::write(config, own.replace("danger-full-access", "read-only")).unwrap();
    }
    let again = tab.restart(tab.conversation());
    assert_eq!(succeeded(&again, "tj restart"), "Restarted.\n");
    tab.rests();
    tab.say("And the lexer?");

    let last = model.request_with("And the lexer?").unwrap();
    assert_eq!(client.runs_on(&last), moved, "a restart lost the lane");
    assert!(
        last.to_string().contains("What is the parser for?"),
        "a restart lost what was said"
    );
    if matches!(client, Client::Codex) {
        let told = |sandbox: &str| {
            let told = format!("`sandbox_mode` is `{sandbox}`");
            occurrences(&last, &told)
        };
        assert!(told("danger-full-access") > 0, "{last}");
        assert_eq!(told("read-only"), 0, "a restart changed its permissions");
    }
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_conversation_moves_onto_its_lane_and_keeps_it() {
    a_conversation_moves_onto_its_lane_and_keeps_it(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_conversation_moves_onto_its_lane_and_keeps_it() {
    a_conversation_moves_onto_its_lane_and_keeps_it(Client::Codex);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_conversation_starts_work_only_when_tj_opened_it() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let tab = Tab::open(Client::Codex, &profile, &model);
    let work = json!({"work": "Read the parser"});
    tab.say("What is the parser for?");
    tab.runs("/new");

    let asked = tab.calls("lane", "Judge it.", work.clone());

    assert!(asked.contains("\"judgement\""), "{asked}");
    let before = tab.conversations();
    tab.runs("/fork");

    let refused = tab.calls("lane", "Judge it again.", work);

    let mut opened = tab.conversations();
    opened.retain(|id| !before.contains(id));
    let recover = format!("tj recover {}", opened[0]);
    assert!(refused.contains(&recover), "{refused}");
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_session_switched_to_plan_mode_restarts_in_it() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let tab = Tab::open(Client::Claude, &profile, &model);
    tab.say("What is the parser for?");
    let plans = || tab.screen().contains("plan mode on");
    for _ in 0..4 {
        if !plans() {
            tab.switch_mode();
        }
    }
    assert!(plans(), "{}", tab.screen());

    succeeded(&tab.restart(tab.conversation()), "tj restart");

    tab.until("it came back in another mode", plans);
}
