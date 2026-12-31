//! `tj restart`: a session's client closed between two turns and opened again in the same tab, on
//! the same conversation, with its project's skills and settings as they are now.

use std::{process::ExitCode, thread, time::Duration};

use anyhow::{Result, bail};
use chrono::Utc;
use clap::Args;
use tj::{
    app,
    domain::session::restart::{Reason, Restart, State, ports::Restarts as _},
    ipc::runtime::Runtime,
    processes::Table,
    session::open::Session,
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
            let restart = session.restart(folders, &mut store, Reason::Agent, Utc::now())?;
            // An app that takes no message of TJ's has the user send the next one.
            let goes_on = !session.is_relayed()
                || app::go_on(folders.state()?, restart.launch(), restart.id()).is_ok();
            println!(
                "This session restarts once your turn ends, so finish what you are saying and end \
                 it. What you left running in the background ends with it. You go on from there \
                 in the same conversation{}.",
                if goes_on {
                    ""
                } else {
                    ", with the user's next message"
                }
            );
            return Ok(ExitCode::SUCCESS);
        }
        if invocation.caller.client().is_some() {
            bail!("this session's ID is missing, so TJ can't tell which session to restart");
        }
        let Some(id) = self.session else {
            bail!("name the session to restart: tj recover lists each one's ID");
        };
        let Some(session) = Session::named(id, folders, &mut store)? else {
            bail!("no tab TJ opened shows session {id}. If it is closed, tj recover {id} opens it");
        };
        let running = session.running(folders)?;
        let restart = session.restart(folders, &mut store, Reason::Person, Utc::now())?;
        // Claude records a model picked with `/model` only with the next message.
        let on = restart
            .setting(running)
            .map_or_else(String::new, |setting| format!(" on {setting}"));
        eprintln!(
            "tj: it restarts{on} once its turn ends. Ctrl+C stops this wait, not the restart."
        );
        restart.wait(&mut store)
    }
}

/// Waiting for a restart.
#[easy_ext::ext(RestartExt)]
impl Restart {
    /// Wait until it is done, or a restart for a lane that took its place is, and say what came
    /// of it.
    fn wait(&self, store: &mut Store) -> Result<ExitCode> {
        let mut restart = self.clone();
        loop {
            match store.state(restart.id())? {
                Some(State::Due) => {
                    // The same `tj` closes the client and opens it again, so only its end tells
                    // that nothing will.
                    let launch = store.launch(restart.launch())?;
                    let runs = launch
                        .is_some_and(|launch| launch.wrapper().is_running(&Table).unwrap_or(true));
                    if !runs && store.state(restart.id())? == Some(State::Due) {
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
