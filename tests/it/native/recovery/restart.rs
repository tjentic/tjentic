//! A session restarted in its own tab: what was said, the lane its work moved to and the
//! permissions it was switched to all come back, on each client's own screen.

use super::{
    super::{
        client::Client,
        model::Model,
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
