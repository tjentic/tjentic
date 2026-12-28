//! Read only the metadata that ties a running command to its model. Thread settings can
//! already name the next turn's model while this one is still working.
use std::{collections::HashSet, io::BufRead};

use serde::Deserialize;
use thiserror::Error;
use uuid::Uuid;

/// Nothing from a rollout belongs in a diagnostic, including a JSON decoding error.
#[derive(Debug, Error)]
pub(crate) enum EvidenceError {
    #[error("cannot read complete Codex turn metadata. Retry in the active session")]
    Incomplete,
    #[error(
        "the Codex thread, session or provider does not match the caller. Retry from the intended session"
    )]
    Identity,
    #[error("cannot match this command to an open Codex turn. Retry in the active turn")]
    Stale,
    #[error("the Codex turn has conflicting model evidence. Retry in a new turn")]
    Conflict,
}

// Ignore prompts, arguments and results, even in the matching call. The adapter has already
// scoped the file to the verified profile and account.
#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(borrow)]
    payload: &'a serde_json::value::RawValue,
}

impl Line<'_> {
    fn read<T: serde::de::DeserializeOwned>(&self) -> Result<T, EvidenceError> {
        serde_json::from_str(self.payload.get()).map_err(|_| EvidenceError::Incomplete)
    }
}

#[derive(Deserialize)]
struct Header {
    id: Uuid,
    session_id: Uuid,
    model_provider: String,
    account_scoped: bool,
}

#[derive(Deserialize)]
struct Context {
    turn_id: Uuid,
    model: Option<String>,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    turn_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
    call_id: Option<String>,
    #[serde(rename = "internal_chat_message_metadata_passthrough")]
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
struct Metadata {
    turn_id: Option<Uuid>,
}

struct Turn {
    id: Uuid,
    context: Option<Context>,
    rerouted: bool,
    matched: bool,
}

/// Check the active tool call. No model is a valid result only after the caller matches.
pub(crate) fn model(
    mut input: impl BufRead,
    thread: Uuid,
    session: Uuid,
    call: &str,
    provider: &str,
) -> Result<Option<String>, EvidenceError> {
    if call.trim().is_empty() || provider.trim().is_empty() {
        return Err(EvidenceError::Identity);
    }
    let mut verified = false;
    let mut started = HashSet::new();
    let mut current: Option<Turn> = None;
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        if input
            .read_until(b'\n', &mut buffer)
            .map_err(|_| EvidenceError::Incomplete)?
            == 0
        {
            break;
        }
        if buffer.last() != Some(&b'\n') {
            return Err(EvidenceError::Incomplete);
        }
        let record: Line<'_> =
            serde_json::from_slice(&buffer).map_err(|_| EvidenceError::Incomplete)?;
        match record.kind {
            "session_meta" => {
                let Header {
                    id,
                    session_id,
                    model_provider,
                    account_scoped,
                } = record.read()?;
                if verified
                    || id != thread
                    || session_id != session
                    || model_provider != provider
                    || !account_scoped
                {
                    return Err(EvidenceError::Identity);
                }
                verified = true;
            }
            _ if !verified => return Err(EvidenceError::Identity),
            "event_msg" => {
                let event: Event = record.read()?;
                match event.kind.as_str() {
                    "task_started" => {
                        let id = event.turn_id.ok_or(EvidenceError::Incomplete)?;
                        // A second start must never reset this turn's model or reroute.
                        if !started.insert(id) {
                            return Err(EvidenceError::Conflict);
                        }
                        if current.as_ref().is_some_and(|turn| turn.matched) {
                            return Err(EvidenceError::Stale);
                        }
                        current = Some(Turn {
                            id,
                            context: None,
                            rerouted: false,
                            matched: false,
                        });
                    }
                    "task_complete" | "turn_aborted" => {
                        if current.take().is_some_and(|turn| turn.matched) {
                            return Err(EvidenceError::Stale);
                        }
                    }
                    "model_reroute" | "model_rerouted" => {
                        if let Some(turn) = &mut current {
                            turn.rerouted = true;
                        }
                    }
                    _ => {}
                }
            }
            "turn_context" => {
                let context: Context = record.read()?;
                let turn = current.as_mut().ok_or(EvidenceError::Stale)?;
                if turn.id != context.turn_id
                    || context.model.as_ref().is_some_and(|name| {
                        name.trim().is_empty() || name.chars().any(char::is_control)
                    })
                    || turn
                        .context
                        .as_ref()
                        .is_some_and(|prior| prior.model != context.model)
                {
                    return Err(EvidenceError::Conflict);
                }
                turn.context = Some(context);
            }
            "response_item" => {
                let item: Item = record.read()?;
                if item.call_id.as_deref() != Some(call) {
                    continue;
                }
                let turn = current.as_mut().ok_or(EvidenceError::Stale)?;
                if turn.matched
                    || !matches!(item.kind.as_str(), "function_call" | "custom_tool_call")
                    || item.metadata.and_then(|m| m.turn_id) != Some(turn.id)
                {
                    return Err(EvidenceError::Stale);
                }
                if turn.context.is_none() {
                    return Err(EvidenceError::Incomplete);
                }
                turn.matched = true;
            }
            _ => {}
        }
    }
    let turn = current
        .filter(|turn| turn.matched)
        .ok_or(EvidenceError::Stale)?;
    if turn.rerouted {
        return Err(EvidenceError::Conflict);
    }
    Ok(turn.context.ok_or(EvidenceError::Incomplete)?.model)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const CALL: &str = "test-call";
    const THREAD: Uuid = Uuid::from_u128(10);
    const SESSION: Uuid = Uuid::from_u128(20);
    const FIRST: Uuid = Uuid::from_u128(30);
    const NEXT: Uuid = Uuid::from_u128(40);

    fn entry(kind: &str, payload: Value) -> Value {
        let mut line = json!({"type":kind});
        line["payload"] = payload;
        line
    }

    fn header() -> Value {
        entry(
            "session_meta",
            json!({"id":THREAD,"session_id":SESSION,"model_provider":"fixture","account_scoped":true}),
        )
    }

    fn event(kind: &str, id: Uuid) -> Value {
        entry("event_msg", json!({"type":kind,"turn_id":id}))
    }

    fn context(id: Uuid, name: &str) -> Value {
        entry(
            "turn_context",
            json!({"model":name,"effort":"low","turn_id":id}),
        )
    }

    fn call(id: Uuid) -> Value {
        entry(
            "response_item",
            json!({"type":"function_call","call_id":CALL,
      "arguments":"private arguments","internal_chat_message_metadata_passthrough":{"turn_id":id}}),
        )
    }

    fn read(entries: &[Value], tail: &str) -> Result<Option<String>, EvidenceError> {
        use std::fmt::Write as _;
        let mut input = String::new();
        for entry in entries {
            writeln!(&mut input, "{entry}").unwrap();
        }
        input.push_str(tail);
        model(input.as_bytes(), THREAD, SESSION, CALL, "fixture")
    }

    #[test]
    fn the_call_uses_its_own_turn_even_if_the_threads_next_model_has_changed() {
        let events = [
            header(),
            event("task_started", FIRST),
            entry("world_state", json!({"model":"private"})),
            context(FIRST, "earlier"),
            entry("token_usage_record", json!({"type":"private"})),
            event("task_complete", FIRST),
            event("task_started", NEXT),
            context(NEXT, "chosen-7.4"),
            call(NEXT),
            entry(
                "event_msg",
                json!({"type":"thread_settings_applied","thread_settings":{"model":"next"}}),
            ),
        ];
        assert_eq!(read(&events, "").unwrap().as_deref(), Some("chosen-7.4"));
    }

    #[test]
    fn a_repeated_start_cannot_replace_the_turns_model_or_hide_a_reroute() {
        for intervening in [
            vec![],
            vec![event("model_rerouted", FIRST)],
            vec![event("task_complete", FIRST)],
            vec![event("task_started", NEXT), event("task_complete", NEXT)],
        ] {
            let mut entries = vec![
                header(),
                event("task_started", FIRST),
                context(FIRST, "old"),
            ];
            entries.extend(intervening);
            entries.push(event("task_started", FIRST));
            for repeated in [
                context(FIRST, "new"),
                entry("turn_context", json!({"turn_id":FIRST})),
                context(FIRST, "old"),
            ] {
                entries.extend([repeated, call(FIRST)]);
                assert!(matches!(read(&entries, ""), Err(EvidenceError::Conflict)));
                entries.truncate(entries.len() - 2);
            }
        }
    }

    #[test]
    fn the_call_needs_its_own_turn_context_even_when_the_model_is_optional() {
        let mut entries = vec![
            header(),
            event("task_started", FIRST),
            context(FIRST, "old"),
            event("task_complete", FIRST),
            event("task_started", NEXT),
            call(NEXT),
        ];
        assert!(matches!(read(&entries, ""), Err(EvidenceError::Incomplete)));
        entries.push(context(NEXT, "late"));
        assert!(read(&entries, "").is_err());
    }

    #[test]
    fn missing_model_metadata_is_distinct_from_an_unverified_call() {
        let mut events = vec![
            header(),
            event("task_started", FIRST),
            entry("turn_context", json!({"turn_id":FIRST})),
        ];
        assert!(read(&events, "").is_err());
        events.push(call(FIRST));
        assert_eq!(read(&events, "").unwrap(), None);
    }

    #[test]
    fn inherited_markers_a_different_provider_or_an_unscoped_session_never_suffice() {
        for (field, wrong) in [
            ("id", json!(SESSION)),
            ("session_id", json!(THREAD)),
            ("model_provider", json!("different")),
            ("account_scoped", json!(false)),
            ("account_scoped", Value::Null),
        ] {
            let mut meta = header();
            meta["payload"][field] = wrong;
            let entries = [
                meta,
                event("task_started", FIRST),
                context(FIRST, "requested"),
                call(FIRST),
            ];
            let reason = read(&entries, "").unwrap_err().to_string();
            assert!(!reason.contains("private") && !reason.contains("different"));
        }
    }

    #[test]
    fn a_call_needs_a_matching_open_turn_and_must_not_have_returned_or_been_rerouted() {
        let mut entries = vec![
            header(),
            event("task_started", FIRST),
            context(FIRST, "old"),
        ];
        let mut other = call(FIRST);
        other["payload"]["call_id"] = json!("another");
        let mut missing = call(FIRST);
        missing["payload"]["internal_chat_message_metadata_passthrough"] = Value::Null;
        for invalid in [call(NEXT), other, missing] {
            entries.push(invalid);
            assert!(read(&entries, "").is_err());
            entries.pop();
        }
        entries.push(call(FIRST));
        for terminal in [
            event("task_complete", FIRST),
            event("turn_aborted", FIRST),
            event("model_reroute", FIRST),
            event("task_started", NEXT),
            entry(
                "response_item",
                json!({"type":"function_call_output","call_id":CALL}),
            ),
            context(NEXT, "other"),
            context(FIRST, "contradiction"),
            header(),
            call(FIRST),
        ] {
            entries.push(terminal);
            assert!(read(&entries, "").is_err(), "{:?}", entries.last());
            entries.pop();
        }
        for tail in [
            "{\"type\":\"event_msg\"",
            "broken\n",
            "{\"type\":\"turn_context\",\"payload\":{}}",
        ] {
            assert!(read(&entries, tail).is_err());
        }
    }
}
