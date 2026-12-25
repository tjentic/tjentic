//! `tj restart`: a session's client closed between two turns and opened again in the same tab, on
//! the same conversation, with its project's skills and settings as they are now.

use std::{process::ExitCode, thread, time::Duration};

use anyhow::{Result, bail};
use chrono::Utc;
use clap::Args;
use newtype_uuid::TypedUuid;
use tj::{
    agents::open::Session,
    domain::session::{
        Handle, Launch,
        restart::{Reason, Restart, State, ports::Restarts as _},
    },
    ipc::runtime::Runtime,
    sqlite::Store,
};
use uuid::Uuid;

use super::Invocation;

/// How often a waiting `tj restart` looks at what became of it.
const POLL: Duration = Duration::from_millis(250);

/// `tj restart`'s arguments.
#[derive(Args)]
pub(crate) struct Arguments {
    /// The session to restart, by its ID, from outside it. An agent names none: it restarts its
    /// own session, once its turn ends.
    #[arg(value_name = "SESSION_ID")]
    session: Option<Uuid>,
}

impl Arguments {
    pub(crate) fn run(self, invocation: &Invocation) -> Result<ExitCode> {
        let folders = &invocation.folders;
        let mut store = Runtime::of(folders.state()?).store()?;
        if let Some(named) = invocation.caller.conversation() {
            let session = Session::calling(named, folders, &mut store)?;
            let own = session.conversation().native_id();
            if self.session.is_some_and(|id| id != own) {
                bail!("a session restarts only itself: run tj restart with no session ID");
            }
            session.ask(&mut store, Reason::Agent)?;
            println!(
                "This session restarts once your turn ends, so finish what you are saying and end \
                 it. What you left running in the background ends with it. You go on from there \
                 in the same conversation."
            );
            return Ok(ExitCode::SUCCESS);
        }
        let Some(id) = self.session else {
            bail!("name the session to restart: tj sessions list shows each one's ID");
        };
        let Some(session) = Session::named(id, folders, &mut store)? else {
            bail!("no tab TJ opened shows session {id}. If it is closed, tj recover {id} opens it");
        };
        let restart = session.ask(&mut store, Reason::Person)?;
        eprintln!("tj: it restarts once its turn ends. Ctrl+C stops this wait, not the restart.");
        restart.wait(&mut store)
    }
}

/// Restarting an open session.
#[easy_ext::ext(SessionExt)]
pub(super) impl Session {
    /// Have it restart between two turns, for `reason`: the restart it is due, which may be one
    /// asked for before.
    fn ask(&self, store: &mut Store, reason: Reason) -> Result<Restart> {
        let conversation = self.conversation();
        let launch = self.restartable(store)?;
        Ok(store.ask(&Restart::new(launch, conversation, reason), Utc::now())?)
    }

    /// Its launch, whose `tj` restarts it. One opened without TJ, or by the `tj` before the last
    /// update of the store, has none that would.
    fn restartable(&self, store: &mut Store) -> Result<TypedUuid<Launch>> {
        let recover = |id: Handle| {
            let id = id.native_id();
            format!("close it, then run tj recover {id}")
        };
        let Some(launch) = self.launch_id() else {
            bail!(
                "TJ didn't open this session's tab, so it can't restart it: {}",
                recover(self.conversation())
            );
        };
        let mut outdated = store.launches_before_update()?.into_iter();
        if outdated.any(|before| before.id() == launch) {
            bail!(
                "this session's tab runs the tj from before the last update, which can't restart \
                 it: {}",
                recover(self.conversation())
            );
        }
        Ok(launch)
    }
}

/// Waiting for a restart.
#[easy_ext::ext(RestartExt)]
impl Restart {
    /// Wait until it is done, or a restart for a lane that took its place is, and say what came
    /// of it.
    fn wait(self, store: &mut Store) -> Result<ExitCode> {
        let mut restart = self;
        loop {
            match store.state(restart.id())? {
                Some(State::Due) => {
                    let launch = store.launch(restart.launch())?;
                    if launch.is_none_or(|launch| launch.state().has_ended())
                        && store.state(restart.id())? == Some(State::Due)
                    {
                        bail!("the session closed before it restarted");
                    }
                    thread::sleep(POLL);
                }
                Some(State::Done) => {
                    println!("Restarted.");
                    return Ok(ExitCode::SUCCESS);
                }
                Some(State::Failed(why)) => {
                    bail!("it didn't restart, and is open as it was: {why}")
                }
                Some(State::Replaced) => {
                    let Some(next) = store.due(restart.launch())? else {
                        println!("Restarted, onto the lane its work was judged to need.");
                        return Ok(ExitCode::SUCCESS);
                    };
                    restart = next;
                }
                None => bail!("TJ has no record of the restart"),
            }
        }
    }
}
