//! Handles the relay's requests for trust checks, session updates and handoffs in the installed
//! TJ process.

use chrono::Utc;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde_json::Value;
use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use url::Url;

use super::{Action, Prepared, Request, Result};
use crate::{
    agents::{self, trust::Trust},
    domain::{
        client::Client,
        item::handoff::State,
        session::{EndReason, Handle, Launch, Placement, Wrapper},
    },
    folders::Folders,
    ipc::runtime::{Runtime, tokio},
    processes::{
        Table,
        signals::{Endings, Work},
    },
    project::items,
    session::{
        context::Context,
        startup::{Preparation, report_conflicts},
    },
    sqlite::{Store, worker::Worker},
    worktree::Worktree,
};

pub(super) fn answer(request: Request, folders: &Folders, api: Option<&Url>) -> Result<Value> {
    let state = folders.state()?;
    let client = Client::parse(&request.agent)?;
    let id = TypedUuid::<Launch>::from_untyped_uuid(request.launch);
    let trust = Trust::new(state, folders.home(), agents::files());
    let owner = Wrapper::running(request.pid, &Table)?.ok_or("the app's relay has stopped")?;
    let mut store = Runtime::of(state).store()?;
    match request.action {
        Action::Prepare {
            folder,
            resume,
            history,
        } => {
            let cwd = trust.require(&folder)?;
            if let Some(thread) = resume {
                wait(&mut store, Handle::new(client, thread), owner)?;
            }
            let protocol = agents::protocol(client);
            let endings = Endings::take(Work::Client, Store::refusing(state))?;
            let runtime = tokio()?;
            let worker = Worker::spawn(Store::open(state)?)?;
            let preparation = Preparation {
                runtime: &runtime,
                worker: &worker,
                folders,
                api,
                endings: &endings,
            };
            let (start, _) = preparation
                .project(&cwd, id, &protocol.place(folders)?)?
                .ok_or("interrupted while preparing a session")?;
            let settings = protocol.settings(&start, folders)?;
            let locks = start
                .plugins
                .iter()
                .map(|copy| {
                    let folder = copy.folder();
                    if copy.marketplace().is_some() {
                        folder.ancestors().nth(2).unwrap_or(folder)
                    } else {
                        folder
                    }
                })
                .map(Path::to_path_buf)
                .collect();
            let generations = start
                .plugins
                .iter()
                .map(crate::domain::plugin::replica::Replica::generation)
                .collect::<Vec<_>>();
            // This process's short hold remains until the relay has its own.
            store.hold_for(&generations, owner, &id.to_string(), Utc::now())?;
            if let Some(helper) = Wrapper::running(std::process::id(), &Table)? {
                store.release_holds(helper)?;
            }
            let seen = match history {
                Some(thread) => store.standards_seen(Handle::new(client, thread))?,
                None => settings.standards.as_deref().map(super::digest),
            };
            return Ok(serde_json::to_value(Prepared {
                seen,
                settings,
                locks,
                cwd,
            })?);
        }
        Action::Standards { digest } => {
            let session = store
                .launch(id)?
                .filter(|l| l.wrapper() == owner && l.state().is_open())
                .and_then(|l| l.session())
                .ok_or("the conversation is no longer open")?;
            store.record_standards(session, digest.as_deref())?;
        }
        Action::Bind {
            seen,
            thread,
            folder,
            host,
        } => {
            let cwd = trust.require(&folder)?;
            let worktree = Worktree::discover_if_in_git(&cwd)?.map(|t| t.root().to_path_buf());
            let placement = Placement {
                client,
                cwd,
                worktree,
                host: host
                    .as_deref()
                    .and_then(crate::app::host)
                    .or_else(|| Context::current().host().cloned()),
                title: None,
                item: None,
                parent: None,
            };
            let now = Utc::now();
            let launch = Launch::start(id, placement, owner, now);
            let handle = Handle::new(client, thread);
            store.open_launch(launch, Some(handle), &Table, now)?;
            if let Some(digest) = seen {
                store.record_standards(handle, Some(&digest))?;
            }
        }
        Action::Move {
            folder,
            resume,
            host,
        } => {
            let cwd = trust.require(&folder)?;
            let worktree = Worktree::discover_if_in_git(&cwd)?;
            let host = host.as_deref().and_then(crate::app::host);
            store.move_chat(
                id,
                owner,
                &cwd,
                worktree.as_ref().map(Worktree::root),
                resume,
                host.as_ref(),
            )?;
        }
        Action::Handoff {
            transfer,
            new_chat,
            commit,
        } => {
            let launch = store
                .launch(id)?
                .filter(|l| l.wrapper() == owner && l.state().is_open())
                .ok_or("the receiving launch is no longer open")?;
            let recipient = launch
                .session()
                .ok_or("the receiving conversation isn't known")?;
            let transfer = TypedUuid::from_untyped_uuid(transfer);
            let offer = store.handoff(transfer)?.ok_or("no such handoff")?;
            if offer
                .transfer
                .sender()
                .is_some_and(|sender| sender == recipient.native_id())
            {
                return Err("a sender cannot take its own handoff".into());
            }
            let target = offer
                .directory
                .as_deref()
                .unwrap_or_else(|| offer.item.worktree());
            let intended = match offer.transfer.requested() {
                Some(requested) => requested == recipient,
                None => new_chat,
            };
            if !intended
                || offer.client != recipient.client()
                || offer.transfer.state() != State::Offered
                || dunce::canonicalize(target)? != launch.placement().cwd
            {
                return Err("this handoff is not waiting for a chat here".into());
            }
            if commit {
                let tracked = items::offered(&offer.transfer, &offer.item);
                let kept = store.accept_transfer(transfer, recipient, &tracked, Utc::now())?;
                report_conflicts(&kept, items::tracker(target).as_ref());
            }
        }
        Action::Close => {
            if let Some(launch) = store.launch(id)? {
                if launch.wrapper() != owner {
                    return Err("another process owns the launch".into());
                }
                store.end_launch(id, &EndReason::relay_stopped(), Utc::now())?;
            }
            store.release_launch(id)?;
            let path = state.join("launches").join(id.to_string());
            if path.is_dir() {
                fs::remove_dir_all(path)?;
            }
        }
    }
    Ok(Value::Null)
}

fn wait(store: &mut Store, thread: Handle, owner: Wrapper) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Some(session) = store.session(thread)? {
        let Some(wrapper) = session.wrapper() else {
            break;
        };
        if wrapper == owner
            || !matches!(session.state(), crate::domain::session::State::Active)
            || !wrapper.is_running(&Table)?
        {
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!("session {thread} is already open").into());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}
