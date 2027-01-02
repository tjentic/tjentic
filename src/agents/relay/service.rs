//! Handles the relay's requests for trust checks, session updates and handoffs in the installed
//! TJ process.

use chrono::Utc;
use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use url::Url;
use uuid::Uuid;

use super::{Action, Prepared, Request, Result};
use crate::{
    agents::{self, hook, trust::Trust},
    app,
    domain::{
        client::Client,
        item::handoff::{State, TabTitle},
        report::{Failure, ports::Reports as _},
        session::{
            Conversation, EndReason, Handle, Launch, Placement, Wrapper,
            fork::{Destination, Fork},
            restart::{self, Reason, Restart, ports::Restarts as _},
        },
        tab::Items,
    },
    folders::Folders,
    gates::pull_requests::overlap,
    ipc::runtime::{Runtime, tokio},
    notes::session as notes,
    processes::{
        self, Ancestor, Table,
        signals::{Endings, Work},
    },
    project::{items, lanes::Guide},
    session::{
        context::Context,
        startup::{Preparation, RecipientClaim, report_conflicts, subagents},
    },
    sqlite::{Store, handoffs::Handoff, worker::Worker},
    worktree::Worktree,
};

pub(super) fn answer(request: Request, folders: &Folders, api: Option<&Url>) -> Result<Value> {
    let state = folders.state()?;
    let client = Client::parse(&request.agent)?;
    let id = TypedUuid::<Launch>::from_untyped_uuid(request.launch);
    let trust = Trust::new(state, folders.home(), agents::files());
    // Any program of the user can run this command, so a process speaks only for itself.
    if !processes::started_by(request.pid) {
        return Err("only the relay that started this command can use it".into());
    }
    let owner = Wrapper::running(request.pid, &Table)?.ok_or("the app's relay has stopped")?;
    let mut store = Runtime::of(state).store()?;
    match request.action {
        Action::Prepare {
            folder,
            resume,
            history,
        } => {
            let cwd = trust.require(&folder)?;
            sweep(&mut store, &state.join("launches"));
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
            let (mut start, _) = preparation
                .project(&cwd, id, &protocol.place(folders)?, &mut notes::aloud)?
                .ok_or("interrupted while preparing a session")?;
            if let (None, Some(original)) = (resume, history) {
                start.conversation = Conversation::Fork(Handle::new(client, original));
            }
            let settings = protocol.settings(&start, folders)?;
            if let Some(output) = &settings.unhooked {
                let session = resume.map(|thread| Handle::new(client, thread));
                // The chat works on without the hook, so a report that can't be recorded changes
                // nothing the user sees.
                let _ = runtime.block_on(worker.record(&failure(session, output.clone())));
            }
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
            let mut assigned = None;
            if let Some(thread) = resume {
                let session = Handle::new(client, thread);
                assigned = store
                    .assigned_to(session)?
                    .map(TypedUuid::into_untyped_uuid);
                // An unreadable conversation may have it, and then only its next turn can tell.
                if let Some(transfer) = assigned
                    && let Ok(false) = protocol.has_handoff(folders, thread, transfer)
                {
                    store.forget_assignment(session)?;
                    assigned = None;
                }
            }
            let seen = match history {
                Some(thread) => {
                    let thread = Handle::new(client, thread);
                    let seen = store.standards_seen(thread)?;
                    // A session begun in a terminal has standards that nothing recorded.
                    if seen.is_none()
                        && settings.standards.is_some()
                        && store.session(thread)?.is_some()
                    {
                        Some(Vec::new())
                    } else {
                        seen
                    }
                }
                None => settings.standards.as_deref().map(super::digest),
            };
            return Ok(serde_json::to_value(Prepared {
                seen,
                settings,
                locks,
                cwd,
                assigned,
            })?);
        }
        Action::Standards { digest } => {
            let session = store
                .launch(id)?
                .filter(|l| l.wrapper() == owner && l.state().is_open())
                .and_then(|l| l.session())
                .ok_or("the conversation is no longer open")?;
            store.record_standards(session, &digest.unwrap_or_default())?;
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
                    .and_then(app::host)
                    .or_else(|| Context::current().host().cloned()),
                title: None,
                item: None,
                parent: None,
                copy_of: None,
            };
            let now = Utc::now();
            let launch = Launch::start(id, placement, owner, now);
            let handle = Handle::new(client, thread);
            store.open_launch(launch, Some(handle), &Table, now)?;
            if let Some(digest) = seen {
                store.record_standards(handle, &digest)?;
            }
        }
        Action::Move {
            folder,
            resume,
            host,
        } => {
            let cwd = trust.require(&folder)?;
            let worktree = Worktree::discover_if_in_git(&cwd)?;
            let host = host.as_deref().and_then(app::host);
            store.move_chat(
                id,
                owner,
                &cwd,
                worktree.as_ref().map(Worktree::root),
                resume,
                host.as_ref(),
            )?;
            let launches = state.join("launches");
            let folder = |id: Uuid| launches.join(id.to_string());
            if let Some(prepared) = resume {
                let (open, prepared) = (folder(request.launch), folder(prepared));
                let hook = hook::Launch::renew(&open, &prepared);
                let guide = Guide::renew(&open, &prepared);
                let renewed = [
                    hook.map_err(|error| error.display_full().to_string()),
                    guide.map_err(|error| format!("renewing the lanes skill: {error}")),
                ];
                for output in renewed.into_iter().filter_map(std::result::Result::err) {
                    let launch = store.launch(id).ok().flatten();
                    let session = launch.and_then(|launch| launch.session());
                    // As for a chat that opens without the hook.
                    let _ = store.record_report(&failure(session, output));
                }
            }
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
            // The relay holds the claim from before this check until the client's answer.
            if RecipientClaim::take(state, transfer)?.is_some() {
                return Err("the relay hasn't reserved this handoff".into());
            }
            let offer = store.handoff(transfer)?.ok_or("no such handoff")?;
            if offer
                .transfer
                .sender()
                .is_some_and(|sender| sender == recipient.native_id())
            {
                return Err("a sender cannot take its own handoff".into());
            }
            let assigned = store.assigned_to(recipient)? == Some(transfer);
            let intended = match offer.transfer.requested() {
                Some(requested) => requested == recipient,
                // The app opens a copy with what was said in the chat it copies.
                None => new_chat || assigned || offer.copy_of.is_some(),
            };
            // An earlier commit may have reached the store though its answer was lost.
            if commit && offer.transfer.receiver() == Some(recipient) {
                return Ok(Value::Null);
            }
            if !intended
                || offer.client != recipient.client()
                || offer.transfer.state() != State::Offered
                || !offer_folder(&offer).is_ok_and(|folder| folder == launch.placement().cwd)
            {
                if commit || !assigned {
                    return Err("this handoff is not waiting for a chat here".into());
                }
                // The user hears once that this work is no longer the chat's.
                store.forget_assignment(recipient)?;
                let now = match offer.transfer.state() {
                    State::Accepted => "another chat has taken",
                    State::Cancelled => "was cancelled",
                    State::Offered => "now waits for another chat",
                };
                return Err(format!(
                    "this chat was given handoff {transfer}, which {now}. \
                     Send your message again to go on without that work"
                )
                .into());
            }
            if commit {
                let tracked = items::offered(&offer.transfer, &offer.item);
                let kept = store.accept_transfer(transfer, recipient, &tracked, Utc::now())?;
                report_conflicts(&kept, items::tracker(&launch.placement().cwd).as_ref());
            } else {
                let kept = agents::protocol(client).keeps_unanswered();
                if kept {
                    store.assign_transfer(transfer, recipient)?;
                }
                return Ok(Value::Bool(kept));
            }
        }
        Action::Assignment { transfer } => {
            let session = store
                .launch(id)?
                .filter(|l| l.wrapper() == owner && l.state().is_open())
                .and_then(|l| l.session())
                .ok_or("the conversation is no longer open")?;
            match transfer {
                Some(transfer) => {
                    store.assign_transfer(TypedUuid::from_untyped_uuid(transfer), session)?;
                }
                None => store.forget_assignment(session)?,
            }
        }
        Action::Offer { transfer } => {
            let sender = store
                .launch(id)?
                .filter(|l| l.wrapper() == owner && l.state().is_open())
                .and_then(|l| l.session())
                .ok_or("this chat is no longer open")?;
            let transfer = TypedUuid::from_untyped_uuid(transfer);
            let handoff = store.handoff(transfer)?.ok_or("no such handoff")?;
            if !handoff.transfer.sent_by(Some(sender)) {
                return Err("only the chat that offered a handoff can open it".into());
            }
            if handoff.copy_of.is_some_and(|original| original != sender) {
                return Err("a chat can hand off only a copy of itself".into());
            }
            if handoff.transfer.state() != State::Offered {
                return Err(format!(
                    "transfer {transfer} is {}, not waiting for a recipient",
                    handoff.transfer.state()
                )
                .into());
            }
            let offer = app::Step::Open(offer(&mut store, handoff)?);
            return Ok(serde_json::to_value(offer)?);
        }
        Action::GoOn { restart } => {
            let launch = store
                .launch(id)?
                .filter(|l| l.wrapper() == owner && l.state().is_open())
                .ok_or("this chat is no longer open")?;
            let restart = due(&mut store, id, restart)?.ok_or(NOT_DUE)?;
            let message = restart
                .prompt()
                .ok_or("a person goes on after this restart")?;
            let host = launch.placement().host.as_ref();
            let host = host.ok_or("this chat has no recorded app thread")?;
            let go_on = app::GoOn::new(&restart, host, message)?;
            return Ok(serde_json::to_value(app::Step::GoOn(go_on))?);
        }
        Action::Restart { restart } => {
            let restart = due(&mut store, id, restart)?.ok_or(NOT_DUE)?;
            if matches!(restart.reason(), Reason::Lane(_)) {
                return Err("the app itself opens this chat again on another model".into());
            }
            return Ok(serde_json::to_value(app::Step::Done)?);
        }
        Action::Start { subagent } => {
            let asker = store
                .launch(id)?
                .filter(|l| l.wrapper() == owner && l.state().is_open())
                .and_then(|l| l.session())
                .ok_or("this chat is no longer open")?;
            let app = Ancestor::starter(owner.pid())
                .ok_or("the app that shows this chat isn't running")?;
            let subagent = TypedUuid::from_untyped_uuid(subagent);
            subagents::chat::start(subagent, asker, app.pid, state, api, &mut store)?;
            return Ok(serde_json::to_value(app::Step::Done)?);
        }
        Action::Restarted { restart, failed } => {
            if let Some(due) = due(&mut store, id, restart)? {
                let state = failed.map_or(restart::State::Done, restart::State::Failed);
                store.end(due.id(), &state, Utc::now())?;
            }
        }
        Action::Close => {
            if let Some(launch) = store.launch(id)? {
                if launch.wrapper() != owner {
                    return Err("another process owns the launch".into());
                }
                // The app opens the chat again by itself, with everything as it is then.
                if let Some(due) = store.due(id)? {
                    store.end(due.id(), &restart::State::Done, Utc::now())?;
                }
                // An earlier close may have stopped between here and the end.
                if launch.state().is_open() {
                    store.end_launch(id, &EndReason::relay_stopped(), Utc::now())?;
                }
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

const NOT_DUE: &str = "this chat is due no such restart";

/// The restart `id`, when the chat of `launch` is due that one.
fn due(store: &mut Store, launch: TypedUuid<Launch>, id: Uuid) -> Result<Option<Restart>> {
    let due = store.due(launch)?;
    Ok(due.filter(|due| due.id().into_untyped_uuid() == id))
}

/// The failure `output` of the hook of a chat in `session`, for `tj report`.
fn failure(session: Option<Handle>, output: String) -> Failure {
    Failure {
        at: Utc::now(),
        session,
        tj_version: env!("CARGO_PKG_VERSION").to_owned(),
        client_version: None,
        command: "tj relay".to_owned(),
        output,
    }
}

/// How long the folder of a launch the store doesn't know stays, as it may still be starting.
const STARTING: Duration = Duration::from_hours(24);

/// Remove what the launches whose `tj` was killed left in `launches`, which can hold the settings
/// an app gave its client, credentials included. One that can't be looked at waits for the next
/// start.
fn sweep(store: &mut Store, launches: &Path) {
    for entry in fs::read_dir(launches).into_iter().flatten().flatten() {
        let Some(id) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
        else {
            continue;
        };
        let gone = match store.launch(id) {
            Ok(Some(launch)) => launch.wrapper().is_running(&Table).is_ok_and(|runs| !runs),
            Ok(None) => entry
                .metadata()
                .and_then(|folder| folder.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > STARTING)),
            Err(_) => false,
        };
        if gone {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// The folder a handoff's recipient works in, as a chat there records it.
fn offer_folder(handoff: &Handoff) -> std::io::Result<PathBuf> {
    dunce::canonicalize(
        handoff
            .directory
            .as_deref()
            .unwrap_or_else(|| handoff.item.worktree()),
    )
}

/// What the host opens for `handoff`, unless a session has its item or its recipient open.
fn offer(store: &mut Store, mut handoff: Handoff) -> Result<app::Open> {
    let item = &handoff.item;
    let tracked = items::offered(&handoff.transfer, item);
    let tracker = items::tracker(item.worktree());
    for reference in &tracked {
        if let Some(owner) = store.item_owner(reference)? {
            let name = reference.short(tracker.as_ref());
            return Err(format!("session {} already owns {name}", owner.native_id()).into());
        }
    }
    let recipient = match handoff.transfer.requested() {
        Some(requested) => {
            let session = store.session(requested)?;
            // A live chat has already had its chance to accept a first-turn offer.
            if let Some(session) = &session
                && matches!(session.state(), crate::domain::session::State::Active)
                && let Some(wrapper) = session.wrapper()
                && wrapper.is_running(&Table)?
            {
                return Err(
                    format!("session {} is already open. Close it first", session.id()).into(),
                );
            }
            let host = session.and_then(|session| session.host().cloned());
            Some(host.ok_or("the recipient has no recorded app thread")?)
        }
        None => None,
    };
    let named = Items::new(&tracked, tracker.as_ref());
    let title = item.title().map_or(item.name(), TabTitle::as_str);
    let title = named.name(title, &named, &Items::default());
    let folder = handoff.directory.as_deref();
    let folder = folder
        .unwrap_or_else(|| handoff.item.worktree())
        .to_path_buf();
    if let Some(mut prompt) = handoff.prompt.take() {
        if let Some(from) = handoff.copy_of {
            let into = Destination::Tab;
            prompt = Fork { from, into }.assign(&prompt);
        }
        overlap::tell(&mut prompt, &folder, &handoff, &tracked, None);
        handoff.prompt = Some(prompt);
    }
    Ok(app::Open::new(&handoff, title, recipient.as_ref())?)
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
