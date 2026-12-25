//! Which conversations the running Codex processes have open, as far as the process table tells.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::{
    domain::session::{Session, State, ports::ProcessTableError},
    history::{Screens, Shown},
    processes::{Running, Table},
};

/// The Codex processes that ran at one moment.
#[derive(Debug, Default)]
pub struct Open(Vec<Running>);

impl Open {
    /// The Codex processes that run now.
    pub fn read() -> Result<Self, ProcessTableError> {
        let (found, complete) = Table.naming("codex")?;
        complete.map(|()| Self(found))
    }

    /// A running Codex process that names this session on its command line, such as a plain
    /// `codex resume <id>`. This process and its ancestors, such as the shell that ran `tj`, do
    /// not count.
    pub fn holding(id: Uuid) -> Result<Option<u32>, ProcessTableError> {
        let (found, complete) = Table.naming("codex")?;
        match Self(found).naming(id).find(|codex| !codex.ours) {
            Some(codex) => Ok(Some(codex.pid)),
            None => complete.map(|()| None),
        }
    }

    /// The processes that name `session` on their command line.
    fn naming(&self, session: Uuid) -> impl Iterator<Item = &Running> {
        let session = session.to_string();
        self.0
            .iter()
            .filter(move |codex| codex.arguments.contains(&session))
    }

    /// Whether one may show a session recorded at `recorded`, which ran at that moment: it
    /// started before then, or it resumed a session its command line doesn't name. Otherwise its
    /// command line and folder rule nothing out, since a screen can open another session.
    fn may_show(&self, recorded: DateTime<Utc>) -> bool {
        self.0.iter().any(|codex| {
            !codex.has("app-server")
                && (codex.resumed_unnamed()
                    || codex.started_at.is_none_or(|started| started <= recorded))
        })
    }
}

impl Screens for Option<Open> {
    /// Without the process table, any session may be open.
    fn shows(&self, session: &Session) -> Option<Shown> {
        let Some(screens) = self else {
            return Some(Shown::Unknown);
        };
        if session
            .id()
            .native_id()
            .uuid()
            .is_some_and(|id| screens.naming(id).next().is_some())
        {
            return Some(Shown::Open);
        }
        // A new Codex session is bound to its `tj` only once its screen exits.
        let unbound = *session.state() == State::Active && session.wrapper().is_none();
        (unbound && screens.may_show(session.started_at())).then_some(Shown::Unknown)
    }
}

impl Running {
    fn has(&self, argument: &str) -> bool {
        self.arguments.iter().any(|given| given == argument)
    }

    /// Whether it opened a saved session without its ID, such as `codex resume --last` or one
    /// picked from the list `codex resume` shows.
    fn resumed_unnamed(&self) -> bool {
        self.has("resume") && !self.arguments.iter().any(|a| Uuid::parse_str(a).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_codex_started_later_may_show_a_session_only_when_it_resumed_one_it_does_not_name() {
        let recorded = DateTime::from_timestamp(1_000_000_000, 0).unwrap();
        let named = "019a0000-0000-7000-8000-0000000000c7";
        for (arguments, may) in [
            (&["codex", "resume", "--last"][..], true),
            (&["codex", "resume"], true),
            (&["codex", "resume", "parser work"], true),
            (&["codex", "resume", named], false),
            (&["codex"], false),
            (&["codex", "app-server", "resume"], false),
        ] {
            let screens = Open(vec![Running {
                pid: 1,
                arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
                started_at: Some(recorded + chrono::TimeDelta::days(1)),
                ours: false,
            }]);
            assert_eq!(screens.may_show(recorded), may, "{arguments:?}");
        }
    }
}
