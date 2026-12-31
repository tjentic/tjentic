use std::{
    io,
    time::{Duration, Instant},
};

use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::TypedUuid;
use tokio::runtime::Runtime;

use super::{
    Child, Conversation, Driver, ENDED, ExitCode, Handle, LOOK, Launch, OpenError, Opened, Opening,
    REOPENS, Ran, Ready, RunError, Running, Screen, Start, Tab, Utc, WaitError, Waited, Worker,
    exit_code, lock, notes, report, settled,
};
use crate::domain::{
    lane::Setting,
    session::restart::{Activity, Restart, State, ports::Restarts as _},
};

/// How long what the client does may stay unreadable before its restart is given up.
const UNREADABLE: Duration = Duration::from_mins(1);

/// A launch that takes over from the one before it, once that one's client has closed.
pub(super) struct Next {
    pub(super) ready: Ready,
    screen: Screen,
    /// What the user should know, kept while the client before it has the screen.
    said: Vec<String>,
    /// Whether that client closed by itself, rather than being killed.
    pub(super) closed: bool,
}

impl Next {
    /// The screen that takes over, now that the client before it has gone and its last words can
    /// be read.
    pub(super) fn take_over(&mut self, driver: &impl Driver) -> Screen {
        self.said
            .extend(driver.take_over(&mut self.screen, self.closed));
        for line in &self.said {
            // The session opens whether or not the user can be told.
            let _ = notes::aloud(line);
        }
        self.screen.clone()
    }
}

impl Tab<'_> {
    /// Wait until `child`, the client `client` that opened `start` for `opened`, on `conversation`
    /// where that was known, exits, this process is asked to end, or a restart it is due is ready
    /// and it is between two turns. The tab's subagents are looked after meanwhile.
    pub(super) fn wait<D: Driver>(
        &self,
        driver: &mut D,
        child: &mut Child,
        client: Running<'_>,
        opened: &Opened,
        start: &Start,
        conversation: Option<Handle>,
    ) -> Result<Ran, WaitError> {
        let mut unreadable = None;
        loop {
            match child.wait_for(LOOK, &self.endings)? {
                Waited::Exited(status) => return Ok(Ran::Exited(exit_code(status))),
                Waited::Asked => return Ok(Ran::Exited(ExitCode::from(ENDED))),
                Waited::Running => {}
            }
            self.look_after_subagents(|| opened.listener(client, conversation?));
            let Some(next) = self.next(driver, client, opened, start, &mut unreadable) else {
                continue;
            };
            // You may have closed it while the next was made ready, and then it stays closed.
            if let Some(status) = child.try_wait()? {
                next.ready.opened.settle_held(&self.runtime, false);
                return Ok(Ran::Exited(exit_code(status)));
            }
            return Ok(Ran::GaveWay(Box::new(next)));
        }
    }

    /// The launch that takes over from `client`, once a restart is due, the client is between two
    /// turns, and everything the next one needs is ready: whatever can fail does so while the
    /// client is still open, and then it stays open. `unreadable` is since when what the client
    /// does couldn't be read.
    fn next<D: Driver>(
        &self,
        driver: &mut D,
        client: Running<'_>,
        before: &Opened,
        start: &Start,
        unreadable: &mut Option<Instant>,
    ) -> Option<Next> {
        let Some(restart) = self.due(client.launch) else {
            *unreadable = None;
            return None;
        };
        let mut does = || {
            self.runtime
                .block_on(driver.activity(client, restart.conversation()))
        };
        let running = match does() {
            Ok(Activity::Resting(setting)) => setting,
            Ok(Activity::Working) => {
                *unreadable = None;
                return None;
            }
            Ok(Activity::Unfit(why)) => {
                self.fail(restart.id(), why.to_owned(), || false);
                return None;
            }
            Err(error) => {
                if unreadable.get_or_insert_with(Instant::now).elapsed() >= UNREADABLE {
                    let why = format!(
                        "TJ couldn't tell what the client was doing: {}",
                        error.display_full()
                    );
                    self.fail(restart.id(), why, || false);
                }
                return None;
            }
        };
        *unreadable = None;
        let next = match self.prepare_next(driver, &restart, running.clone(), before, start) {
            Ok(next) => next?,
            Err(error) => {
                let why = error.display_full().to_string();
                self.fail(restart.id(), why, || false);
                return None;
            }
        };
        // That took seconds, in which you may have sent a message, whose turn ends first, or
        // switched its model, or a restart for a lane may have taken this one's place. Then it is
        // made ready again.
        let due = self.due(client.launch);
        let rests = self
            .runtime
            .block_on(driver.activity(client, restart.conversation()));
        if due.is_some_and(|due| due.id() == restart.id())
            && matches!(rests, Ok(Activity::Resting(now)) if now == running)
        {
            return Some(next);
        }
        next.ready.opened.settle_held(&self.runtime, false);
        None
    }

    /// The restart `launch` is due; none while the store can't be read, which is read again a
    /// second later.
    fn due(&self, launch: TypedUuid<Launch>) -> Option<Restart> {
        let due = self.worker.run(move |store| store.due(launch));
        settled(self.runtime.block_on(due)).ok().flatten()
    }

    /// Make ready the launch that carries out `restart` of the launch `before`, which opened
    /// `start` and whose conversation last ran with `running`; `None` once this process is asked
    /// to end.
    fn prepare_next<D: Driver>(
        &self,
        driver: &mut D,
        restart: &Restart,
        running: Option<Setting>,
        before: &Opened,
        start: &Start,
    ) -> Result<Option<Next>, OpenError> {
        let opening = Opening {
            conversation: Conversation::Resume(restart.conversation()),
            title: before.naming.words.clone(),
            setting: restart.setting(running),
            prompt: restart.prompt().map(str::to_owned),
            tab_named: start.tab_named,
            restart: Some(restart.id()),
            ..Opening::new(&start.folder)
        };
        let opening = opening.recorded(&self.runtime, &self.worker)?;
        let admitted = self.trust.admit_unasked(&opening.folder)?;
        let mut said = Vec::new();
        let ready = self.ready(
            driver,
            TypedUuid::<Launch>::new_v4(),
            opening,
            &admitted,
            None,
            &mut |line| {
                said.push(line.to_owned());
                io::Result::Ok(())
            },
        )?;
        let Some(ready) = ready else {
            return Ok(None);
        };
        match self.runtime.block_on(driver.ready(&ready.start)) {
            Ok(screen) => Ok(Some(Next {
                ready,
                screen,
                said,
                closed: false,
            })),
            Err(error) => {
                ready.opened.settle_held(&self.runtime, false);
                Err(OpenError::Run(RunError::Start(Box::new(error))))
            }
        }
    }

    /// Record that `restart` failed, and `why`, as [`Tab::end_restart`] does.
    fn fail(&self, restart: TypedUuid<Restart>, why: String, waits: impl Fn() -> bool) {
        let failed = State::Failed(why);
        Self::end_restart(&self.runtime, &self.worker, restart, &failed, waits);
    }

    /// Record that `restart` ended as `state`, trying again while another process holds the store
    /// and it `waits`. The client goes on either way, so what can't be recorded is only reported.
    pub(super) fn end_restart(
        runtime: &Runtime,
        worker: &Worker,
        restart: TypedUuid<Restart>,
        state: &State,
        waits: impl Fn() -> bool,
    ) {
        let ended = lock::outlast_while(
            |_| waits(),
            || {
                let state = state.clone();
                settled(
                    runtime
                        .block_on(worker.run(move |store| store.end(restart, &state, Utc::now()))),
                )
            },
        );
        if let Err(error) = ended {
            report(&format!(
                "recording what became of a restart: {}",
                error.display_full()
            ));
        }
    }
}

impl Ready {
    /// Record that the restart this launch carries out, if any, failed with `error` after the
    /// client before it had closed, and tell the user how to open the conversation again.
    pub(super) fn lost(&self, tab: &Tab<'_>, error: &RunError) {
        let (Some(restart), Conversation::Resume(conversation)) =
            (self.opened.restart, self.start.conversation)
        else {
            return;
        };
        let began = Instant::now();
        tab.fail(restart, error.display_full().to_string(), || {
            began.elapsed() < REOPENS
        });
        report(&format!(
            "the session closed to restart and couldn't open again: run tj recover {}",
            conversation.native_id()
        ));
    }
}
