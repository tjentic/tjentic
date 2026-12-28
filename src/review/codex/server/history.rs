//! A standards turn accepts at most this many Unicode characters across all
//! text fields. Keep as much as possible in the turn itself: Codex may compact
//! earlier messages before sending a request to the model.
use super::{PassError, Raw, Response, Role, Server, decode_value, json, unreadable};

const TURN: usize = 1_048_576;

pub(super) fn split(prompt: &str) -> (Vec<&str>, &str) {
    let mut earlier = Vec::new();
    if prompt.len() <= TURN {
        return (earlier, prompt);
    }
    // Count characters, then take slices using their byte offsets. Only the
    // first message may be short. An exact multiple has no empty message.
    let first = (prompt.chars().count() - 1) % TURN + 1;
    let mut start = 0;
    for (end, _) in prompt.char_indices().skip(first).step_by(TURN) {
        earlier.push(&prompt[start..end]);
        start = end;
    }
    (earlier, &prompt[start..])
}

impl Server<'_> {
    /// Only this operation expects input before a turn. Require both the RPC
    /// acknowledgment and each echo before allowing turn/start on this thread.
    pub(super) fn history(&mut self, thread: &str, parts: &[&str]) -> Result<(), PassError> {
        let items: Vec<_> = parts
            .iter()
            .map(|text| {
                json!({
                    "type":"message", "role":"user", "content":[{"type":"input_text","text":text}]
                })
            })
            .collect();
        let failed = || {
            unreadable("standards input")(
                "Codex did not confirm the entire change in order. Retry with a smaller change",
            )
        };
        let confirmation = |error| match error {
            PassError::Timeout { .. } => failed(),
            other => other,
        };
        self.request(
            "thread/inject_items",
            &json!({"threadId":thread,"items":items}),
        )
        .map_err(confirmation)?;
        let mut confirmed = false;
        let mut remaining = parts;
        while !confirmed || !remaining.is_empty() {
            let message = self.read().map_err(confirmation)?;
            if let Some(id) = message.id {
                if confirmed || id != self.next || message.result != Some(json!({})) {
                    return Err(failed());
                }
                confirmed = true;
                continue;
            }
            match message.method.as_deref() {
                Some("rawResponseItem/completed") => {
                    let raw: Raw = decode_value(message.params)?;
                    // 0.172.0 tags injected messages with this synthetic ID.
                    // A real compaction event invalidates the entire pass.
                    if raw.thread_id != thread || raw.turn_id != "auto-compact-0" {
                        return Err(failed());
                    }
                    match raw.item {
                        Response::AdditionalTools { tools } if remaining.len() == parts.len() => {
                            super::check_tools(&tools)?;
                        }
                        Response::Message {
                            role: Role::Developer,
                            status: None,
                            phase: None,
                            ..
                        } if remaining.len() == parts.len() => {}
                        Response::Message {
                            role: Role::User,
                            content,
                            status: None,
                            phase: None,
                        } => {
                            let (expected, rest) = remaining.split_first().ok_or_else(failed)?;
                            if !super::matches_input(&content, expected) {
                                return Err(failed());
                            }
                            remaining = rest;
                        }
                        _ => return Err(failed()),
                    }
                }
                Some("turn/started" | "turn/completed" | "item/started" | "item/completed") => {
                    return Err(failed());
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_turn_over_the_character_limit_needs_history() {
        for letter in ["a", "é", "😀"] {
            let at_limit = letter.repeat(TURN);
            assert_eq!(split(&at_limit), (vec![], at_limit.as_str()));
            let larger = format!("界{at_limit}");
            let (before, last) = split(&larger);
            assert_eq!(before, ["界"]);
            assert!(last.bytes().eq(at_limit.bytes()));
        }
    }

    #[test]
    fn several_messages_keep_their_order_and_all_their_whitespace() {
        let first = "a".repeat(TURN);
        let last = "z".repeat(TURN);
        for prefix in ["", "😀\r\n "] {
            let text = format!("{prefix}{first}{last}");
            let (before, tail) = split(&text);
            assert_eq!(before.len(), if prefix.is_empty() { 1 } else { 2 });
            assert!(
                before
                    .concat()
                    .bytes()
                    .eq(prefix.bytes().chain(first.bytes()))
            );
            assert!(tail.bytes().eq(last.bytes()));
        }
    }
}
