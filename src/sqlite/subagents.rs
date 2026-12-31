use std::path::PathBuf;

use chrono::{DateTime, Utc};
use diesel::{
    ExpressionMethods, Insertable, OptionalExtension, QueryDsl, Queryable, RunQueryDsl, Selectable,
    SelectableHelper, sqlite::Sqlite,
};
use newtype_uuid::TypedUuid;
use uuid::Uuid;

use super::{
    DateTimeExt as _, ReadError, StorageError, Store, StrExt as _,
    schema::{judgements, subagents},
};
use crate::{
    domain::{
        client::Client,
        session::{Handle, Wrapper},
        subagent::{
            Finished, State, Subagent,
            ports::{FindError, SaveError, Subagents},
        },
    },
    folders::PathExt as _,
};

const WAITING: &str = "waiting";
const RUNNING: &str = "running";
const FINISHED: &str = "finished";
const FAILED: &str = "failed";
const STOPPED: &str = "stopped";

/// The states nothing more comes of a subagent in are the others.
const OPEN: [&str; 2] = [WAITING, RUNNING];

#[derive(Queryable, Selectable)]
#[diesel(table_name = subagents, check_for_backend(Sqlite))]
struct SubagentRow {
    id: String,
    tab: i64,
    tab_started_at: String,
    host: String,
    native_id: String,
    folder: String,
    state: String,
    message: Option<String>,
    refused: Option<String>,
    failure: Option<String>,
}

/// The conversation its judgement was asked of.
#[derive(Queryable, Selectable)]
#[diesel(table_name = judgements, check_for_backend(Sqlite))]
struct AskerRow {
    host: String,
    native_id: String,
}

/// A stored value of a subagent that TJ never writes.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is not one of its values")]
struct Unexpected(String);

fn handle(host: &str, native_id: &str) -> Result<Handle, ReadError> {
    let client = Client::parse(host).map_err(|e| ReadError::invalid("host", e))?;
    let native = Uuid::parse_str(native_id).map_err(|e| ReadError::invalid("native_id", e))?;
    Ok(Handle::new(client, native))
}

impl TryFrom<(SubagentRow, AskerRow)> for Subagent {
    type Error = ReadError;

    fn try_from((row, asker): (SubagentRow, AskerRow)) -> Result<Self, Self::Error> {
        let state = match (row.state.as_str(), row.message, row.refused, row.failure) {
            (WAITING, None, None, None) => State::Waiting,
            (RUNNING, None, None, None) => State::Running,
            (FINISHED, Some(message), Some(refused), None) => State::Finished(Finished {
                message,
                refused: serde_json::from_str(&refused)
                    .map_err(|e| ReadError::invalid("refused", e))?,
            }),
            (FAILED, None, None, Some(why)) => State::Failed(why),
            (STOPPED, None, None, None) => State::Stopped,
            _ => return Err(ReadError::invalid("state", Unexpected(row.state))),
        };
        Ok(Self::restore(
            row.id.parse().map_err(|e| ReadError::invalid("id", e))?,
            Wrapper::new(
                u32::try_from(row.tab).map_err(|e| ReadError::invalid("tab", e))?,
                row.tab_started_at.time("tab_started_at")?,
            ),
            handle(&asker.host, &asker.native_id)?,
            handle(&row.host, &row.native_id)?,
            PathBuf::from(row.folder),
            state,
        ))
    }
}

#[derive(Insertable)]
#[diesel(table_name = subagents)]
struct NewSubagent<'a> {
    id: String,
    tab: i64,
    tab_started_at: String,
    host: &'static str,
    native_id: String,
    folder: &'a str,
    asked_at: String,
}

fn unsaved(error: impl Into<StorageError>) -> SaveError {
    SaveError(Box::new(error.into()))
}

fn unread(error: impl Into<StorageError>) -> FindError {
    FindError(Box::new(error.into()))
}

impl Subagents for Store {
    fn add(&mut self, subagent: &Subagent, now: DateTime<Utc>) -> Result<Subagent, SaveError> {
        let folder = subagent
            .folder()
            .text()
            .map_err(|error| SaveError(Box::new(error)))?;
        diesel::insert_into(subagents::table)
            .values(NewSubagent {
                id: subagent.id().to_string(),
                tab: i64::from(subagent.tab().pid()),
                tab_started_at: subagent.tab().started_at().stamp(),
                host: subagent.parent().client().as_str(),
                native_id: subagent.parent().native_id().to_string(),
                folder,
                asked_at: now.stamp(),
            })
            .on_conflict_do_nothing()
            .execute(&mut self.connection)
            .map_err(unsaved)?;
        diesel::update(
            subagents::table
                .find(subagent.id().to_string())
                .filter(subagents::state.eq(WAITING)),
        )
        .set((
            subagents::tab.eq(i64::from(subagent.tab().pid())),
            subagents::tab_started_at.eq(subagent.tab().started_at().stamp()),
        ))
        .execute(&mut self.connection)
        .map_err(unsaved)?;
        let row: (SubagentRow, AskerRow) = subagents::table
            .inner_join(judgements::table)
            .filter(subagents::id.eq(subagent.id().to_string()))
            .select(<(SubagentRow, AskerRow)>::as_select())
            .first(&mut self.connection)
            .map_err(unsaved)?;
        row.try_into().map_err(|error| SaveError(Box::new(error)))
    }

    fn find(&mut self, id: TypedUuid<Subagent>) -> Result<Option<Subagent>, FindError> {
        subagents::table
            .inner_join(judgements::table)
            .filter(subagents::id.eq(id.to_string()))
            .select(<(SubagentRow, AskerRow)>::as_select())
            .first(&mut self.connection)
            .optional()
            .map_err(unread)?
            .map(Subagent::try_from)
            .transpose()
            .map_err(|error| FindError(Box::new(error)))
    }

    fn waiting(&mut self, tab: Wrapper) -> Result<Vec<Subagent>, FindError> {
        subagents::table
            .inner_join(judgements::table)
            .filter(subagents::state.eq(WAITING))
            .filter(subagents::tab.eq(i64::from(tab.pid())))
            .filter(subagents::tab_started_at.eq(tab.started_at().stamp()))
            .order((subagents::asked_at, subagents::id))
            .select(<(SubagentRow, AskerRow)>::as_select())
            .load(&mut self.connection)
            .map_err(unread)?
            .into_iter()
            .map(Subagent::try_from)
            .collect::<Result<_, _>>()
            .map_err(|error| FindError(Box::new(error)))
    }

    fn begin(&mut self, id: TypedUuid<Subagent>, tab: Wrapper) -> Result<bool, SaveError> {
        let begun = diesel::update(
            subagents::table
                .find(id.to_string())
                .filter(subagents::state.eq(WAITING)),
        )
        .set((
            subagents::state.eq(RUNNING),
            subagents::tab.eq(i64::from(tab.pid())),
            subagents::tab_started_at.eq(tab.started_at().stamp()),
        ))
        .execute(&mut self.connection)
        .map_err(unsaved)?;
        Ok(begun == 1)
    }

    fn end(
        &mut self,
        id: TypedUuid<Subagent>,
        state: &State,
        now: DateTime<Utc>,
    ) -> Result<(), SaveError> {
        let (state, message, refused, failure) = match state {
            State::Waiting | State::Running => return Ok(()),
            State::Finished(Finished { message, refused }) => (
                FINISHED,
                Some(message),
                Some(serde_json::json!(refused).to_string()),
                None,
            ),
            State::Failed(why) => (FAILED, None, None, Some(why)),
            State::Stopped => (STOPPED, None, None, None),
        };
        diesel::update(
            subagents::table
                .find(id.to_string())
                .filter(subagents::state.eq_any(OPEN)),
        )
        .set((
            subagents::state.eq(state),
            subagents::message.eq(message),
            subagents::refused.eq(refused),
            subagents::failure.eq(failure),
            subagents::ended_at.eq(now.stamp()),
        ))
        .execute(&mut self.connection)
        .map_err(unsaved)?;
        Ok(())
    }

    fn report_to(
        &mut self,
        id: TypedUuid<Subagent>,
        conversation: Handle,
    ) -> Result<(), SaveError> {
        diesel::update(subagents::table.find(id.to_string()))
            .set((
                subagents::host.eq(conversation.client().as_str()),
                subagents::native_id.eq(conversation.native_id().to_string()),
            ))
            .execute(&mut self.connection)
            .map_err(unsaved)?;
        Ok(())
    }

    fn read(&mut self, id: TypedUuid<Subagent>) -> Result<(), SaveError> {
        diesel::update(subagents::table.find(id.to_string()))
            .set(subagents::read.eq(true))
            .execute(&mut self.connection)
            .map_err(unsaved)?;
        Ok(())
    }

    fn is_read(&mut self, id: TypedUuid<Subagent>) -> Result<bool, FindError> {
        subagents::table
            .find(id.to_string())
            .select(subagents::read)
            .first(&mut self.connection)
            .map_err(unread)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::lane::{
        judgement::{Call, Judgement, Work},
        ports::Judgements,
    };

    #[test]
    fn one_that_waits_for_a_tab_that_closed_is_the_tab_s_that_asks_again_until_it_runs() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path()).unwrap();
        let now = Utc::now();
        let asker = Handle::new(Client::Claude, Uuid::new_v4());
        let work = Work::Task("Read the parser".to_owned());
        let judgement = Judgement::ask(asker, work, Call::lane(), now);
        Judgements::add(&mut store, &judgement).unwrap();
        let [closed, open, later] = [1, 2, 3].map(|pid| Wrapper::new(pid, now));
        let asked = |store: &mut Store, tab| {
            let subagent = Subagent::new(&judgement, tab, root.path().to_owned());
            Subagents::add(store, &subagent, now).unwrap()
        };
        asked(&mut store, closed);

        let moved = asked(&mut store, open);

        assert_eq!(moved.tab(), open);
        assert_eq!(store.waiting(closed).unwrap(), Vec::<Subagent>::new());
        assert_eq!(store.waiting(open).unwrap().len(), 1);
        assert!(store.begin(moved.id(), open).unwrap());
        assert_eq!(asked(&mut store, later).tab(), open);
        assert!(!store.begin(moved.id(), later).unwrap());
        assert_eq!(asked(&mut store, later).tab(), open);
    }
}
