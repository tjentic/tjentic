//! `tj lane` on its own: what was judged, and what the sessions those judgements concern spent.

use std::collections::BTreeSet;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};
use comfy_table::{CellAlignment, Table};
use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use tj::{
    agents::records::Every,
    domain::{
        lane::judgement::{Context, Judgement, Outcome, State},
        session::{Handle, Session, spent::Tokens},
    },
    folders::Folders,
    ipc::runtime::Runtime,
    sqlite::{Store, handoffs::Handoff},
};
use unicode_truncate::UnicodeTruncateStr as _;

use super::super::{TableExt as _, sessions};

/// How many columns a row gives a work or a reason.
const SHOWN: usize = 60;

/// Every judgement since `since`, and what each session that judged, or that a judgement started,
/// spent.
pub(super) fn list(folders: &Folders, since: DateTime<Utc>) -> Result<String> {
    let mut store = Runtime::of(folders.state()?).store()?;
    let judgements = store.judgements_since(since)?;
    if judgements.is_empty() {
        return Ok(format!(
            "Nothing was judged since {}",
            sessions::when(since)
        ));
    }
    let concerned = concerned(&mut store, &judgements, since)?;
    Ok(format!(
        "{}\n\nWhat each session's own turns spent, in thousands of tokens:\n\n{}",
        judged(&mut store, &judgements)?,
        spent(&mut store, folders, &concerned)?
    ))
}

/// `judgements`, one to a row.
fn judged(store: &mut Store, judgements: &[Judgement]) -> Result<String> {
    let mut table = Table::new();
    table.set_header([
        "judged", "session", "work", "place", "lane", "model", "reason",
    ]);
    for judgement in judgements {
        let (place, lane, model, reason) = match judgement.state() {
            State::Noticed { .. } => ("not judged yet".to_owned(), None, None, None),
            State::Asked { .. } => ("not answered yet".to_owned(), None, None, None),
            State::Answered {
                answer, outcome, ..
            } => {
                let (place, setting, context) = match outcome {
                    Outcome::Stay(setting) | Outcome::Move(setting) => {
                        ("here".to_owned(), setting.clone(), Context::Task)
                    }
                    Outcome::Subagent { setting, context } => {
                        (answer.lane.subagent(), setting.clone(), *context)
                    }
                    Outcome::Tab {
                        setting,
                        title,
                        context,
                    } => {
                        // The offer chose where it had room, on either client.
                        let offered = offered(store, judgement)?.and_then(|offer| offer.decision);
                        let setting = offered.map_or_else(|| setting.clone(), |made| made.setting);
                        (format!("tab {:?}", title.as_str()), setting, *context)
                    }
                };
                let place = match context {
                    Context::Task => place,
                    Context::Conversation => format!("{place}, a copy"),
                };
                (
                    place,
                    Some(answer.lane.to_string()),
                    Some(setting.to_string()),
                    Some(shortened(answer.reason.as_str())),
                )
            }
        };
        table.add_row([
            sessions::when(judgement.state().at()),
            judgement.asker().to_string(),
            shortened(&judgement.work().to_string()),
            place,
            lane.unwrap_or_default(),
            model.unwrap_or_default(),
            reason.unwrap_or_default(),
        ]);
    }
    Ok(table.aligned())
}

/// The offer of the tab that `judgement` was answered with, once it is made.
fn offered(store: &mut Store, judgement: &Judgement) -> Result<Option<Handoff>> {
    let transfer = TypedUuid::from_untyped_uuid(judgement.id().into_untyped_uuid());
    Ok(store.handoff(transfer)?)
}

/// `text` on one line, cut to [`SHOWN`] columns.
fn shortened(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (cut, _) = line.unicode_truncate(SHOWN);
    if cut.len() == line.len() {
        return line;
    }
    format!("{}...", cut.trim_end())
}

/// The sessions that made `judgements`, each followed by its subagents, and those whose tabs the
/// answers opened.
fn concerned(
    store: &mut Store,
    judgements: &[Judgement],
    since: DateTime<Utc>,
) -> Result<Vec<Handle>> {
    let sessions = store.sessions()?;
    let mut concerned = Vec::new();
    let mut add = |handle| {
        if !concerned.contains(&handle) {
            concerned.push(handle);
        }
    };
    for judgement in judgements {
        let asker = judgement.asker();
        add(asker);
        let started =
            |session: &&Session| session.parent() == Some(asker) && session.started_at() >= since;
        sessions
            .iter()
            .filter(started)
            .for_each(|session| add(session.id()));
        if let State::Answered {
            outcome: Outcome::Tab { .. },
            ..
        } = judgement.state()
        {
            let offer = offered(store, judgement)?;
            if let Some(recipient) = offer.and_then(|offer| offer.transfer.receiver()) {
                add(recipient);
            }
        }
    }
    Ok(concerned)
}

/// What each of `sessions` spent, a model to a row.
fn spent(store: &mut Store, folders: &Folders, sessions: &[Handle]) -> Result<String> {
    let mut table = Table::new();
    table.set_header(["session", "name", "model", "read", "read again", "wrote"]);
    for column in table.column_iter_mut().skip(3) {
        column.set_cell_alignment(CellAlignment::Right);
    }
    let mut records = Every::new(folders);
    let mut unread = BTreeSet::new();
    for &session in sessions {
        let recorded = store.session(session)?;
        let name = recorded.map_or_default(|recorded| sessions::name(&recorded, folders));
        let mut lead = [session.to_string(), name];
        let originals = store.originals(session)?;
        let spent = records.spent(session, &originals).unwrap_or_else(|error| {
            unread.insert(error.display_full().to_string());
            None
        });
        let Some(spent) = spent else {
            let [session, name] = lead;
            table.add_row([session, name, "no record".to_owned()]);
            continue;
        };
        if spent.each().is_empty() {
            let [session, name] = lead;
            table.add_row([session, name, "nothing yet".to_owned()]);
            continue;
        }
        for (setting, tokens) in spent.each() {
            let [session, name] = std::mem::take(&mut lead);
            let model = setting
                .as_ref()
                .map_or_else(|| "another".to_owned(), ToString::to_string);
            let Tokens {
                new,
                cached,
                written,
            } = *tokens;
            let [new, cached, written] =
                [new, cached, written].map(|tokens| tokens.div_ceil(1000).to_string());
            table.add_row([session, name, model, new, cached, written]);
        }
    }
    for error in unread {
        eprintln!("tj: {error}");
    }
    Ok(table.aligned())
}

/// The time `days` ago.
pub(super) fn ago(days: u16) -> DateTime<Utc> {
    Utc::now() - TimeDelta::days(days.into())
}
