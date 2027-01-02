//! Who asked this `tj` to end, and whether it does. An agent may end only what belongs to its own
//! session, and the user anything. Linux says which process sent a signal; the variables of that
//! process, or of one it runs under, say which session's agent it works for.

use chrono::{DateTime, Utc};
use newtype_uuid::{GenericUuid, TypedUuid};
use uuid::Uuid;

use crate::domain::{
    message::{Body, Message},
    session::Handle,
};

/// The namespace of the IDs of the messages that tell an agent it was refused.
const REFUSALS: Uuid = Uuid::from_u128(0x6b0f_2f0a_91d4_4c1b_8a5e_643c_10de_71aa);

/// The agent of a session, as the processes it started show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Agent {
    /// Its conversation, when a process names it.
    pub session: Option<Handle>,
    /// The process ID of the `tj` that runs its client, when it runs under one.
    pub tj: Option<u32>,
}

/// What a `tj` that keeps running is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kept {
    /// The background runtime, which every session uses.
    Runtime,
    /// The `tj` that runs a session's client, or a command of its agent.
    Session {
        /// The session's agent.
        agent: Agent,
        /// The agent whose command started the `tj` that runs the client, when one did.
        starter: Option<Agent>,
    },
    /// A command outside any session.
    Command,
}

/// An agent's request to end a `tj` of another session, which was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Refusal {
    /// The agent that asked.
    pub asker: Agent,
    /// What it asked to end.
    pub kept: Kept,
}

impl Refusal {
    /// What tells the session `asker` that it was refused at `now`, where `kept` names what keeps
    /// running. Repeats within a minute have one ID, since `pkill` reaches several processes of a
    /// session at once.
    pub(crate) fn message(asker: Handle, kept: &str, now: DateTime<Utc>) -> Message {
        let minute = now.timestamp().div_euclid(60);
        let id = Uuid::new_v5(&REFUSALS, format!("{asker}\0{kept}\0{minute}").as_bytes());
        let text = format!(
            "TJ kept {kept} running. A command of this session asked it to end, and only its own \
             agent or the user may. If it has to end, ask the user."
        );
        Message::new(
            TypedUuid::from_untyped_uuid(id),
            asker,
            Body::new(text).expect("the text is never blank"),
        )
    }
}

#[cfg(target_os = "linux")]
pub(super) mod linux;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_within_a_minute_are_one_message() {
        let asker = Handle::parse("claude:019a0000-0000-7000-8000-00000000000a").unwrap();
        let at = |second| DateTime::from_timestamp(second, 0).unwrap();
        let id = |kept: &str, second| Refusal::message(asker, kept, at(second)).id();

        assert_eq!(id("session b", 60), id("session b", 119));
        assert_ne!(id("session b", 60), id("session b", 120));
        assert_ne!(id("session b", 60), id("session c", 60));
        let message = Refusal::message(asker, "session b", at(0));
        assert_eq!(message.recipient(), asker);
        assert!(
            message
                .body()
                .as_str()
                .starts_with("TJ kept session b running.")
        );
    }
}
