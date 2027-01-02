use std::{
    io,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use newtype_uuid::TypedUuid;
use url::Url;

use super::{Log, SubagentExt as _};
use crate::{
    app,
    domain::{
        session::Handle,
        subagent::{State, Subagent, ports::Subagents as _},
    },
    processes::detached,
    session::startup::Cause,
    sqlite::Store,
    terminal,
};

/// How long it has to begin, which can wait for TJ's background runtime.
const BEGINS: Duration = Duration::from_secs(30);
/// How often it is looked at until then.
const POLL: Duration = Duration::from_millis(50);

/// Start the subagent `id`, which the chat `asker` of the app in the process `app` asked for, and
/// wait until it has begun. The chat's own `tj` ends whenever the app opens the chat again, so this
/// one runs apart from it, until it ends by itself, it is stopped or the app closes.
pub(crate) fn start(
    id: TypedUuid<Subagent>,
    asker: Handle,
    app: u32,
    state: &Path,
    api: Option<&Url>,
    store: &mut Store,
) -> Result<(), Cause> {
    let subagent = store
        .find(id)?
        .filter(|subagent| subagent.asker() == asker)
        .ok_or("this chat asked for no such subagent")?;
    let log = Log::of(state, id);
    let mut process = detached::start(|| {
        let mut command = subagent.command(api, &log).map_err(io::Error::other)?;
        command.arg("--app").arg(app.to_string());
        for name in app::SESSION_VARIABLES.into_iter().chain(terminal::ADDRESS) {
            command.env_remove(name);
        }
        Ok(command)
    })?;
    let until = Instant::now() + BEGINS;
    loop {
        // Looked at before the store, which holds whatever it did before it exited.
        let exited = process.try_wait()?.is_some();
        let now = store.find(id)?;
        if now.is_none_or(|now| *now.state() != State::Waiting) {
            log.leave();
            return Ok(());
        }
        if exited {
            return Err(log.last_words().into());
        }
        if Instant::now() >= until {
            return Err(format!("it hadn't begun after {} seconds", BEGINS.as_secs()).into());
        }
        thread::sleep(POLL);
    }
}
