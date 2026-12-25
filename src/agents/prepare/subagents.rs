use std::{
    cell::RefCell,
    fs::{self, File},
    io,
    path::PathBuf,
    process::{Command, Stdio},
};

use chrono::Utc;
use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::{GenericUuid as _, TypedUuid};

use super::{Cause, Child, Opened, Seat, Tab, ending, report, settled};
use crate::{
    domain::{
        client::Client,
        message::{Body, Message, ports::Messages as _},
        session::{Caller, Handle, ports::Running},
        subagent::{State, Subagent, ports::Subagents as _},
    },
    folders::PathExt as _,
    update::program,
    worktree::LOCATION_VARIABLES,
};

/// How many of its last lines say why a subagent's process ended without an answer.
const LAST_LINES: usize = 20;

/// The subagents a tab started that it still looks after.
#[derive(Default)]
pub(super) struct Started(RefCell<Vec<One>>);

/// One of them.
struct One {
    id: TypedUuid<Subagent>,
    /// Its `tj subagent`, until that has exited.
    process: Option<Child>,
    /// What that process printed.
    log: PathBuf,
}

/// Where a tab's agent hears at once that a subagent ended.
#[derive(Debug, Clone, Copy)]
pub(super) struct Listener {
    /// The conversation whose messages its client's monitor shows, which it started with.
    pub(super) watched: Handle,
    /// The one it has open now.
    pub(super) open: Handle,
}

impl Tab<'_> {
    /// Start each subagent that waits for this tab, and see to those that ended: one that left no
    /// answer gets the reason, and `listener`, where there is one, hears of each that nothing
    /// waits for.
    pub(super) fn look_after_subagents(&self, listener: impl Fn() -> Option<Listener>) {
        let mut started = self.subagents.0.borrow_mut();
        started.retain_mut(|one| {
            let Some(child) = &mut one.process else {
                // A look after it ended, so a `wait` that was there for it has read it.
                self.tell(one.id, &listener);
                return false;
            };
            if matches!(child.try_wait(), Ok(None)) {
                return true;
            }
            if let Some(child) = one.process.take() {
                self.finish(vec![child]);
            }
            self.end_subagent(one.id, &State::Failed(one.last_words()));
            true
        });
        for subagent in self.waiting() {
            if started.iter().any(|one| one.id == subagent.id()) {
                continue;
            }
            match self.start_subagent(&subagent) {
                Ok(one) => started.push(one),
                Err(error) => {
                    let why = format!("TJ couldn't start it: {}", error.display_full());
                    self.end_subagent(subagent.id(), &State::Failed(why));
                }
            }
        }
    }

    /// End every subagent, as the tab closes for good.
    pub(super) fn end_subagents(&self) {
        let mut started = self.subagents.0.take();
        // Stopped before its process is ended, which would otherwise be a failure.
        let waiting = self.waiting().into_iter().map(|subagent| subagent.id());
        for id in started.iter().map(|one| one.id).chain(waiting) {
            self.end_subagent(id, &State::Stopped);
        }
        self.finish(
            started
                .iter_mut()
                .filter_map(|one| one.process.take())
                .collect(),
        );
    }

    /// The subagents that wait for this tab to start them; none while the store can't be read,
    /// which is read again a second later.
    fn waiting(&self) -> Vec<Subagent> {
        let tab = self.wrapper;
        let waiting = self
            .runtime
            .block_on(self.worker.run(move |store| store.waiting(tab)));
        settled(waiting).unwrap_or_default()
    }

    /// Start `subagent`'s own process, which runs its client and saves what it says.
    fn start_subagent(&self, subagent: &Subagent) -> Result<One, Cause> {
        let logs = self.state.join("subagents");
        logs.create_private()?;
        let mut one = One {
            id: subagent.id(),
            process: None,
            log: logs.join(format!("{}.log", subagent.id())),
        };
        let log = File::create(&one.log)?;
        let mut command = Command::new(program::installed()?);
        command
            .arg("subagent")
            .arg(subagent.id().to_string())
            .current_dir(subagent.folder())
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        if let Some(api) = self.api {
            command.arg("--github-api").arg(api.as_str());
        }
        // It is no session's command, and reads the repository of its own folder.
        for name in Caller::MARKERS.into_iter().chain(LOCATION_VARIABLES) {
            command.env_remove(name);
        }
        let child = Child::start(command, Seat::Apart)?;
        self.record_group(&child);
        one.process = Some(child);
        Ok(one)
    }

    /// End `children` with what each left running, and forget them.
    fn finish(&self, children: Vec<Child>) {
        let groups: Vec<_> = children.iter().map(Child::group).collect();
        if let Err(error) = ending::end(children) {
            report(&format!("ending a subagent: {}", error.display_full()));
        }
        for group in groups {
            self.forget_group(group);
        }
    }

    /// Record that the subagent `id` ended as `state`, unless it ended before.
    pub(super) fn end_subagent(&self, id: TypedUuid<Subagent>, state: &State) {
        let state = state.clone();
        let ended = self.runtime.block_on(
            self.worker
                .run(move |store| store.end(id, &state, Utc::now())),
        );
        if let Err(error) = settled(ended) {
            report(&format!(
                "recording how a subagent ended: {}",
                error.display_full()
            ));
        }
    }

    /// Tell `listener` that the subagent `id` finished or failed, unless something read that.
    fn tell(&self, id: TypedUuid<Subagent>, listener: impl Fn() -> Option<Listener>) {
        let found = self.runtime.block_on(self.worker.run(move |store| {
            let ended = store.find(id)?;
            Ok::<_, Cause>(if store.is_read(id)? { None } else { ended })
        }));
        let state = match found {
            Ok(Ok(Some(subagent))) => subagent.state().clone(),
            _ => return,
        };
        let became = match state {
            State::Finished(_) => "finished",
            State::Failed(_) => "failed",
            State::Waiting | State::Running | State::Stopped => return,
        };
        let Some(listener) = listener() else {
            return;
        };
        let told = || -> Result<(), Cause> {
            // So the conversation that is told can also ask about it from another tab, after a
            // crash of this one.
            settled(
                self.runtime.block_on(
                    self.worker
                        .run(move |store| store.report_to(id, listener.open)),
                ),
            )?;
            let body = Body::new(format!(
                "Subagent {id} {became}. Call `wait` with it to read what it said."
            ))?;
            // Named for the subagent, so it is told once.
            let message = TypedUuid::from_untyped_uuid(id.into_untyped_uuid());
            let message = Message::new(message, listener.watched, body);
            Ok(self.runtime.block_on(self.worker.send(&message))?)
        };
        if let Err(error) = told() {
            report(&format!(
                "telling the session that a subagent {became}: {}",
                error.display_full()
            ));
        }
    }
}

impl Opened {
    /// Where the agent of `client`, which started with the conversation `watched`, hears of a
    /// message at once: nowhere, for a client whose history TJ doesn't read as it runs.
    pub(super) fn listener(&self, client: Running<'_>, watched: Handle) -> Option<Listener> {
        let profile = self.recorded_in.as_ref()?;
        let activity = profile.activity(client.process, client.since);
        let open = activity.map_or(watched, |now| Handle::new(Client::Claude, now.conversation));
        Some(Listener { watched, open })
    }
}

impl One {
    /// Why its process ended without an answer, as far as its last lines say.
    fn last_words(&self) -> String {
        let said = fs::read(&self.log).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let lines: Vec<&str> = said.trim_end().lines().collect();
        let last = lines[lines.len().saturating_sub(LAST_LINES)..].join("\n");
        if last.is_empty() {
            "its process ended without an answer".to_owned()
        } else {
            format!("its process ended without an answer: {last}")
        }
    }
}

impl Drop for One {
    /// What its process printed goes once the store holds how it ended.
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.log)
            && error.kind() != io::ErrorKind::NotFound
        {
            report(&format!(
                "cannot remove {}: {}",
                self.log.display(),
                error.display_full()
            ));
        }
    }
}
