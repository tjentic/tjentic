use std::{
    fs::{self, File},
    path::Path,
    process::Stdio,
    sync::Arc,
};

use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::TypedUuid;
use thiserror::Error;
use url::Url;

use super::{
    Awake, Cause, Child, Endings, Folders, LOOK, Launch, OpenError, Opened, Opening, Ready,
    RunError, Screen, Seat, Store, Tab, Table, Title, Waited, Worker, Wrapper, ending, lock,
    report, settled, signals, subagents::Log,
};
#[cfg(unix)]
use crate::terminal::tmux::ServerFolder;
use crate::{
    domain::{
        lane::{
            judgement::{Context, Judgement, Outcome, State as Judged, Work},
            ports::Judgements,
        },
        session::fork::{Destination, Fork},
        subagent::{
            Finished, State, Subagent,
            ports::{Output, Runner, Subagents},
        },
    },
    session::context::Context as Host,
};

/// The store holds no whole record of a subagent.
#[derive(Debug, Error)]
#[error("TJ has no record of subagent {0}")]
struct UnknownError(TypedUuid<Subagent>);

/// How a client without a screen stopped.
enum Ran {
    /// By itself.
    Exited,
    /// The subagent was stopped, or this process was asked to end.
    Stopped,
}

/// Run the subagent `id` to its end in the client of the driver `make` builds, and save what came
/// of it. It has its lane's model and effort, the permissions of the conversation that asked for
/// it, and whatever a session in its folder starts with. One that a chat of `app` asked for ends
/// when that app closes, and one that a tab asked for when its `tj` says so.
pub fn subagent<D: Runner, E: Into<Cause>>(
    make: impl FnOnce(Arc<Worker>) -> Result<D, E>,
    id: TypedUuid<Subagent>,
    app: Option<Wrapper>,
    folders: &Folders,
    api: Option<&Url>,
) -> Result<(), OpenError> {
    let state = folders.state()?;
    let endings = Endings::take(signals::Work::Client, Store::refusing(state))?;
    let store = Store::open(state)?;
    let context = Host::apart();
    let (mut tab, link) = Tab::reach(&context, folders, api, endings, store)?;
    let ran = match tab.begin(id, app) {
        // It was stopped, or another process runs it and records how it ends.
        Ok(None) => return Ok(()),
        Ok(Some(begun)) => tab.run_subagent(make, &begun),
        Err(error) => Err(error),
    };
    let ended = match ran {
        Ok(Some(finished)) => State::Finished(finished),
        Ok(None) => State::Stopped,
        Err(error) => State::Failed(error.display_full().to_string()),
    };
    // What it said is nowhere else yet, so a store that another process holds is waited for.
    let saved = lock::outlast(None, || tab.record_end(id, &ended));
    if let Err(error) = saved {
        report(&format!(
            "recording how a subagent ended: {}",
            error.display_full()
        ));
    }
    if app.is_some() {
        // No tab is there to remove it.
        drop(Log::of(state, id));
    }
    drop(link);
    Ok(())
}

/// Why the process of the subagent `id` ended with nobody left to record that, or `None` when it
/// printed nothing. What it printed is kept no longer.
pub fn last_words(state: &Path, id: TypedUuid<Subagent>) -> Option<String> {
    let log = Log::of(state, id);
    log.said().map(|_| log.last_words())
}

/// A subagent that this process has begun.
struct Begun {
    subagent: Subagent,
    judgement: Judgement,
    /// The app whose chat asked for it.
    app: Option<Wrapper>,
}

impl Tab<'_> {
    /// Take on the subagent `id`, for a chat of `app` where one asked: `None` when it no longer
    /// waits.
    fn begin(&self, id: TypedUuid<Subagent>, app: Option<Wrapper>) -> Result<Option<Begun>, Cause> {
        let (subagent, judgement) = self.saved(id)?;
        let tab = app.map_or(subagent.tab(), |_| self.wrapper);
        let begun = settled(
            self.runtime
                .block_on(self.worker.run(move |store| store.begin(id, tab))),
        )?;
        Ok(begun.then_some(Begun {
            subagent,
            judgement,
            app,
        }))
    }

    /// What the subagent `begun` came back with, or `None` when it was stopped.
    fn run_subagent<D: Runner, E: Into<Cause>>(
        &mut self,
        make: impl FnOnce(Arc<Worker>) -> Result<D, E>,
        begun: &Begun,
    ) -> Result<Option<Finished>, Cause> {
        let Begun {
            subagent,
            judgement,
            ..
        } = begun;
        let id = subagent.id();
        let (
            Judged::Answered {
                answer, outcome, ..
            },
            Work::Task(task),
        ) = (judgement.state(), judgement.work())
        else {
            return Err(UnknownError(id).into());
        };
        let Outcome::Subagent { setting, context } = outcome else {
            return Err(UnknownError(id).into());
        };
        let folder = subagent.folder();
        let mut driver = make(Arc::clone(&self.worker)).map_err(Into::into)?;
        let admitted = self.trust.admit_unasked(folder)?;
        let opening = Opening {
            title: Title::parse(&answer.lane.subagent()).ok(),
            setting: Some(setting.clone()),
            prompt: Some(task.clone()),
            fork: (*context == Context::Conversation).then(|| Fork {
                from: subagent.asker(),
                into: Destination::Subagent,
            }),
            ..Opening::new(folder)
        };
        let launch = TypedUuid::<Launch>::new_v4();
        let ready = self.ready(
            &driver,
            launch,
            opening,
            &admitted,
            None,
            // What a session's user would read says nothing about the task.
            &mut |_| Ok(()),
        )?;
        let Some(ready) = ready else {
            return Ok(None);
        };
        let asker = subagent.asker();
        let screen = self
            .runtime
            .block_on(driver.headless(&ready.start, asker))?;
        let ((ran, printed), _) =
            ready
                .opened
                .recorded(self, &mut driver, &screen, &ready, Some(asker), |_| {
                    let ran = ready.opened.headless(self, &screen, &ready, begun)?;
                    Ok((ran, "closed"))
                })?;
        if matches!(ran, Ran::Stopped) {
            return Ok(None);
        }
        let output = Output {
            printed: &printed.out,
            errors: &printed.errors,
            folder,
        };
        Ok(Some(self.runtime.block_on(driver.finished(output))?))
    }

    /// The subagent `id` and the judgement that started it.
    fn saved(&self, id: TypedUuid<Subagent>) -> Result<(Subagent, Judgement), Cause> {
        let subagent = self
            .runtime
            .block_on(self.worker.run(move |store| Subagents::find(store, id)));
        let subagent = settled(subagent)?.ok_or(UnknownError(id))?;
        let judgement = subagent.judgement();
        let judgement = self.runtime.block_on(
            self.worker
                .run(move |store| Judgements::find(store, judgement)),
        );
        Ok((subagent, settled(judgement)?.ok_or(UnknownError(id))?))
    }

    /// Whether the subagent `begun` still has to run, as far as the store can be read now.
    fn runs(&self, begun: &Begun) -> bool {
        if begun
            .app
            .is_some_and(|app| matches!(app.is_running(&Table), Ok(false)))
        {
            return false;
        }
        let id = begun.subagent.id();
        let found = self
            .runtime
            .block_on(self.worker.run(move |store| Subagents::find(store, id)));
        !matches!(settled(found), Ok(Some(subagent)) if subagent.state().ended())
    }
}

/// What a client without a screen printed.
struct Printed {
    out: Vec<u8>,
    errors: String,
}

impl Opened {
    /// Run `screen` for the subagent `begun`, apart from any terminal, until it exits, the subagent
    /// is stopped, its app closes or this process is asked to end; then end everything it started.
    fn headless(
        &self,
        tab: &Tab<'_>,
        screen: &Screen,
        ready: &Ready,
        begun: &Begun,
    ) -> Result<(Ran, Printed), RunError> {
        let [out, errors] = ["printed", "errors"].map(|name| self.scratch.join(name));
        let create = |path| File::create(path).map_err(RunError::Output);
        let mut command = screen.command(&ready.start);
        #[cfg(unix)]
        let servers = self.servers(tab, screen.conversation)?;
        #[cfg(unix)]
        command.env(ServerFolder::VARIABLE, servers.path());
        if let Some(conversation) = screen.conversation {
            tab.endings.runs(conversation);
        }
        command
            .stdin(Stdio::null())
            .stdout(create(&out)?)
            .stderr(create(&errors)?);
        let nothing = Printed {
            out: Vec::new(),
            errors: String::new(),
        };
        if tab.endings.asked() {
            return Ok((Ran::Stopped, nothing));
        }
        let _awake = Awake::quietly(Self::AWAKE, tab.endings.flag());
        let mut child = Child::start(command, Seat::Apart)?;
        tab.record_group(&child);
        let ran = loop {
            match child.wait_for(LOOK, &tab.endings) {
                Ok(Waited::Exited(_)) => break Ok(Ran::Exited),
                Ok(Waited::Running) if tab.runs(begun) => {}
                Ok(Waited::Asked | Waited::Running) => break Ok(Ran::Stopped),
                Err(error) => break Err(error),
            }
        };
        let group = child.group();
        if let (_, Err(error)) = ending::close(child) {
            report(&format!(
                "ending what the client started: {}",
                error.display_full()
            ));
        }
        #[cfg(unix)]
        if let Err(error) = servers.remove_unused() {
            report(&format!(
                "removing the folder of the subagent's tmux: {}",
                error.display_full()
            ));
        }
        tab.forget_group(group);
        let printed = Printed {
            out: fs::read(&out).map_err(RunError::Output)?,
            errors: String::from_utf8_lossy(&fs::read(&errors).map_err(RunError::Output)?)
                .into_owned(),
        };
        Ok((ran?, printed))
    }
}
