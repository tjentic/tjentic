//! What a chat's app set in its Claude and what that is doing, so that another can take its place.

use super::{Outcome, Output, Stage};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    mem,
};

/// The state of one Claude process.
#[derive(Default)]
pub(super) struct State {
    /// Whether a turn runs, which can start without a message, as when a background task ends.
    running: bool,
    /// The user messages Claude has yet to finish, by UUID, and whether it started on each.
    messages: HashMap<String, bool>,
    /// The IDs of the app's requests that it waits for the answers to.
    asked: HashSet<String>,
    /// Those of its requests that change the process and have no answer yet, by ID. It may have
    /// withdrawn one that Claude goes on to grant.
    changing: HashMap<String, Value>,
    /// Those Claude granted. A later one takes the place of an earlier one it overrides.
    set: Vec<Value>,
    /// The permission mode it started in.
    first_mode: Option<String>,
    /// The one it was put in since, by the app, the user or its agent.
    mode: Option<String>,
}

/// What one Claude process leaves to the one that takes its place.
pub(super) struct Left {
    /// The app's requests that put another in its state, each to be given an ID.
    pub(super) set: Vec<Value>,
    /// The IDs of those that it never answered.
    pub(super) unanswered: HashSet<String>,
}

impl State {
    /// Whether nothing is lost if another process takes its place now, but what runs in its
    /// background and the answers the app can ask for again.
    pub(super) fn is_resting(&self) -> bool {
        self.is_idle() && !self.changing.keys().any(|id| self.asked.contains(id))
    }

    /// Whether the next message starts a turn.
    pub(super) fn is_idle(&self) -> bool {
        !self.running && self.messages.is_empty()
    }

    /// Whether Claude works on something said in the conversation.
    pub(super) fn is_running(&self) -> bool {
        self.running || self.messages.values().any(|started| *started)
    }

    /// Follow the user message `uuid`, which goes to Claude now.
    pub(super) fn send(&mut self, uuid: String) {
        self.messages.insert(uuid, false);
    }

    /// Follow the app's request `id`, which `changes` the process where that gives it.
    pub(super) fn ask(&mut self, id: String, changes: Option<Value>) {
        if let Some(msg) = changes {
            self.changing.insert(id.clone(), msg);
        }
        self.asked.insert(id);
    }

    /// Forget the app's request `id`, which it no longer waits for.
    pub(super) fn withdraw(&mut self, id: &str) {
        self.asked.remove(id);
    }

    /// Follow what Claude said.
    pub(super) fn hear(&mut self, output: &Output<'_>) {
        match output {
            Output::System {
                subtype,
                permission_mode,
            } => {
                let starts_turn = subtype.as_deref() == Some("init");
                self.running |= starts_turn;
                if let Some(mode) = permission_mode {
                    self.enter(mode, starts_turn);
                }
            }
            Output::Result {
                parent_tool_use_id: None,
                ..
            } => {
                self.running = false;
                self.messages.retain(|_, started| !*started);
            }
            Output::CommandLifecycle {
                command_uuid,
                state,
                ..
            } => match state {
                Stage::Started => {
                    if let Some(started) = self.messages.get_mut(command_uuid) {
                        *started = true;
                    }
                }
                Stage::Completed | Stage::Cancelled | Stage::Discarded | Stage::Refused => {
                    self.messages.remove(command_uuid);
                }
                Stage::Other => {}
            },
            Output::ControlResponse { response } => {
                self.asked.remove(&response.request_id);
                if let Some(msg) = self.changing.remove(&response.request_id)
                    && matches!(response.subtype, Outcome::Success)
                {
                    self.keep(msg);
                }
            }
            Output::Result { .. } | Output::Assistant { .. } | Output::Other => {}
        }
    }

    fn enter(&mut self, mode: &str, starts_turn: bool) {
        let is_first = self.mode.is_none()
            && starts_turn
            && self.first_mode.as_deref().is_none_or(|first| first == mode);
        let entered = if is_first {
            &mut self.first_mode
        } else {
            &mut self.mode
        };
        *entered = Some(mode.to_owned());
    }

    fn keep(&mut self, msg: Value) {
        let request = &msg["request"];
        if request["subtype"] == "set_permission_mode" {
            self.mode = request["mode"].as_str().map(str::to_owned);
            return;
        }
        // Each of these changes only what it names.
        if !["apply_flag_settings", "mcp_toggle", "reload_plugins"]
            .iter()
            .any(|subtype| request["subtype"] == *subtype)
        {
            self.set
                .retain(|set| set["request"]["subtype"] != request["subtype"]);
        }
        self.set.push(msg);
    }

    /// What it leaves to another process, which starts anew.
    pub(super) fn take(&mut self) -> Left {
        let mut state = mem::take(self);
        if let Some(mode) = state.mode {
            state.set.push(json!({"type":"control_request",
                "request":{"subtype":"set_permission_mode","mode":mode}}));
        }
        Left {
            set: state.set,
            unanswered: state.asked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hears(state: &mut State, said: &Value) {
        state.hear(&Output::read(said).unwrap());
    }

    #[test]
    fn it_rests_only_once_every_message_and_turn_has_ended() {
        let id = "9c4a1de2-6cc4-4e0b-9f0b-0d1d3a4c5b6a";
        let stage = |uuid: &str, state: &str| json!({"type":"command_lifecycle","session_id":id,"command_uuid":uuid,"state":state});
        let begins = json!({"type":"system","subtype":"init","session_id":id});
        let ends = json!({"type":"result","subtype":"success","session_id":id});
        let mut state = State::default();
        assert!(state.is_resting());

        state.send("one".into());
        assert!(!state.is_resting());
        hears(&mut state, &stage("one", "started"));
        hears(&mut state, &begins);
        state.send("two".into());
        hears(&mut state, &ends);
        assert!(!state.is_resting(), "a queued message has yet to run");
        hears(&mut state, &stage("two", "cancelled"));
        assert!(state.is_resting());

        hears(&mut state, &begins);
        assert!(!state.is_resting(), "a turn runs without a message");
        hears(&mut state, &ends);
        assert!(state.is_resting());

        state.ask(
            "model".into(),
            Some(json!({"request":{"subtype":"set_model"}})),
        );
        assert!(!state.is_resting(), "it has yet to change the model");
        state.withdraw("model");
        assert!(state.is_resting());
        for id in ["status", "usage"] {
            state.ask(id.into(), None);
        }
        for id in ["model", "usage"] {
            hears(
                &mut state,
                &json!({"type":"control_response","response":{"request_id":id,"subtype":"success"}}),
            );
        }
        assert!(state.is_resting());
        let left = state.take();
        assert_eq!(left.set.len(), 1, "Claude changed the model all the same");
        assert_eq!(left.unanswered, HashSet::from(["status".to_owned()]));
    }

    #[test]
    fn another_process_is_given_what_the_app_last_set() {
        let mut state = State::default();
        let requests = [
            ("1", json!({"subtype":"initialize"}), true),
            ("2", json!({"subtype":"set_model","model":"old"}), true),
            ("3", json!({"subtype":"set_model","model":"new"}), true),
            ("4", json!({"subtype":"set_model","model":"unknown"}), false),
            (
                "5",
                json!({"subtype":"apply_flag_settings","settings":{"a":1}}),
                true,
            ),
            (
                "6",
                json!({"subtype":"apply_flag_settings","settings":{"b":2}}),
                true,
            ),
            (
                "7",
                json!({"subtype":"mcp_toggle","serverName":"docs","enabled":false}),
                true,
            ),
            (
                "8",
                json!({"subtype":"mcp_toggle","serverName":"web","enabled":false}),
                true,
            ),
        ];
        for (id, request, is_granted) in &requests {
            state.ask((*id).into(), Some(json!({"request":request})));
            let subtype = if *is_granted { "success" } else { "error" };
            hears(
                &mut state,
                &json!({"type":"control_response","response":{"request_id":id,"subtype":subtype}}),
            );
        }
        let in_mode = |mode| json!({"type":"system","subtype":"init","permissionMode":mode});
        hears(&mut state, &in_mode("default"));
        hears(&mut state, &in_mode("plan"));

        let given: Vec<_> = state
            .take()
            .set
            .iter()
            .map(|msg| msg["request"].clone())
            .collect();

        let plan = json!({"subtype":"set_permission_mode","mode":"plan"});
        let set = [0, 2, 4, 5, 6, 7].map(|at| requests[at].1.clone());
        assert_eq!(given, [&set[..], &[plan]].concat());
        // It starts in the mode the app's own arguments give, so nothing puts it there again.
        hears(&mut state, &in_mode("default"));
        assert_eq!(state.take().set, [Value::Null; 0]);
    }
}
