use chrono::{DateTime, Utc};
use diesel::{
    ExpressionMethods, Insertable, OptionalExtension, QueryDsl, QueryResult, Queryable,
    RunQueryDsl, Selectable, SelectableHelper,
    sqlite::{Sqlite, SqliteConnection},
};
use newtype_uuid::TypedUuid;
use uuid::Uuid;

use super::{DateTimeExt as _, ReadError, StorageError, Store, schema::restarts};
use crate::domain::{
    client::{Client, Effort, Family},
    lane::Setting,
    session::{
        Handle, Launch,
        restart::{
            Reason, Restart, State,
            ports::{FindError, Restarts, SaveError},
        },
    },
};

const LANE: &str = "lane";
const AGENT: &str = "agent";
const PERSON: &str = "person";

const DUE: &str = "due";
pub(super) const DONE: &str = "done";
const FAILED: &str = "failed";
const REPLACED: &str = "replaced";

#[derive(Queryable, Selectable)]
#[diesel(table_name = restarts, check_for_backend(Sqlite))]
struct RestartRow {
    id: String,
    launch: String,
    host: String,
    native_id: String,
    reason: String,
    model: Option<String>,
    effort: Option<String>,
}

/// A stored value of a restart that TJ never writes.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is not one of its values")]
struct Unexpected(String);

impl TryFrom<RestartRow> for Restart {
    type Error = ReadError;

    fn try_from(row: RestartRow) -> Result<Self, Self::Error> {
        let client = Client::parse(&row.host).map_err(|e| ReadError::invalid("host", e))?;
        let native =
            Uuid::parse_str(&row.native_id).map_err(|e| ReadError::invalid("native_id", e))?;
        let reason = match (row.reason.as_str(), row.model, row.effort) {
            (LANE, Some(model), Some(effort)) => Reason::Lane(Setting::new(
                Family::parse(&model, client).map_err(|e| ReadError::invalid("model", e))?,
                Effort::new(effort).map_err(|e| ReadError::invalid("effort", e))?,
            )),
            (AGENT, None, None) => Reason::Agent,
            (PERSON, None, None) => Reason::Person,
            _ => return Err(ReadError::invalid("reason", Unexpected(row.reason))),
        };
        Ok(Self::restore(
            row.id.parse().map_err(|e| ReadError::invalid("id", e))?,
            row.launch
                .parse()
                .map_err(|e| ReadError::invalid("launch", e))?,
            Handle::new(client, native),
            reason,
        ))
    }
}

#[derive(Insertable)]
#[diesel(table_name = restarts)]
struct NewRestart<'a> {
    id: String,
    launch: String,
    host: &'static str,
    native_id: String,
    reason: &'static str,
    model: Option<String>,
    effort: Option<&'a str>,
    asked_at: String,
}

impl<'a> NewRestart<'a> {
    fn of(restart: &'a Restart, now: DateTime<Utc>) -> Self {
        let (reason, setting) = match restart.reason() {
            Reason::Lane(setting) => (LANE, Some(setting)),
            Reason::Agent => (AGENT, None),
            Reason::Person => (PERSON, None),
        };
        Self {
            id: restart.id().to_string(),
            launch: restart.launch().to_string(),
            host: restart.conversation().client().as_str(),
            native_id: restart.conversation().native_id().to_string(),
            reason,
            model: setting.map(|setting| setting.family().to_string()),
            effort: setting.map(|setting| setting.effort().as_str()),
            asked_at: now.stamp(),
        }
    }
}

/// The statement failed, or a row it read holds what TJ never writes.
#[derive(Debug, thiserror::Error)]
enum AskError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Read(#[from] ReadError),
}

impl From<diesel::result::Error> for AskError {
    fn from(error: diesel::result::Error) -> Self {
        Self::Storage(error.into())
    }
}

fn due(conn: &mut SqliteConnection, launch: TypedUuid<Launch>) -> QueryResult<Option<RestartRow>> {
    restarts::table
        .filter(restarts::launch.eq(launch.to_string()))
        .filter(restarts::state.eq(DUE))
        .select(RestartRow::as_select())
        .first(conn)
        .optional()
}

fn end(
    conn: &mut SqliteConnection,
    id: TypedUuid<Restart>,
    state: &State,
    now: DateTime<Utc>,
) -> QueryResult<usize> {
    let (state, failure) = match state {
        State::Due => return Ok(0),
        State::Done => (DONE, None),
        State::Failed(why) => (FAILED, Some(why)),
        State::Replaced => (REPLACED, None),
    };
    diesel::update(
        restarts::table
            .find(id.to_string())
            .filter(restarts::state.eq(DUE)),
    )
    .set((
        restarts::state.eq(state),
        restarts::failure.eq(failure),
        restarts::ended_at.eq(now.stamp()),
    ))
    .execute(conn)
}

impl Restarts for Store {
    fn ask(&mut self, restart: &Restart, now: DateTime<Utc>) -> Result<Restart, SaveError> {
        self.connection
            .immediate_transaction(|conn| {
                let saved: Option<(RestartRow, String)> = restarts::table
                    .find(restart.id().to_string())
                    .select((RestartRow::as_select(), restarts::state))
                    .first(conn)
                    .optional()?;
                if let Some((saved, state)) = saved {
                    let saved = Restart::try_from(saved)?;
                    if state != DUE || saved.launch() == restart.launch() {
                        return Ok(saved);
                    }
                    diesel::delete(restarts::table.find(restart.id().to_string())).execute(conn)?;
                }
                if let Some(waits) = due(conn, restart.launch())? {
                    let waits = Restart::try_from(waits)?;
                    if !restart.replaces(&waits) {
                        return Ok(waits);
                    }
                    end(conn, waits.id(), &State::Replaced, now)?;
                }
                diesel::insert_into(restarts::table)
                    .values(NewRestart::of(restart, now))
                    .execute(conn)?;
                Ok::<_, AskError>(restart.clone())
            })
            .map_err(|e| SaveError(Box::new(e)))
    }

    fn due(&mut self, launch: TypedUuid<Launch>) -> Result<Option<Restart>, FindError> {
        due(&mut self.connection, launch)
            .map_err(|e| FindError(Box::new(StorageError::from(e))))?
            .map(Restart::try_from)
            .transpose()
            .map_err(|e| FindError(Box::new(e)))
    }

    fn state(&mut self, id: TypedUuid<Restart>) -> Result<Option<State>, FindError> {
        let row: Option<(String, Option<String>)> = restarts::table
            .find(id.to_string())
            .select((restarts::state, restarts::failure))
            .first(&mut self.connection)
            .optional()
            .map_err(|e| FindError(Box::new(StorageError::from(e))))?;
        row.map(|(state, failure)| match (state.as_str(), failure) {
            (DUE, None) => Ok(State::Due),
            (DONE, None) => Ok(State::Done),
            (FAILED, Some(why)) => Ok(State::Failed(why)),
            (REPLACED, None) => Ok(State::Replaced),
            _ => Err(FindError(Box::new(ReadError::invalid(
                "state",
                Unexpected(state),
            )))),
        })
        .transpose()
    }

    fn end(
        &mut self,
        id: TypedUuid<Restart>,
        state: &State,
        now: DateTime<Utc>,
    ) -> Result<(), SaveError> {
        end(&mut self.connection, id, state, now)
            .map(drop)
            .map_err(|e| SaveError(Box::new(StorageError::from(e))))
    }

    fn take_failure(&mut self, launch: TypedUuid<Launch>) -> Result<Option<String>, SaveError> {
        let failed = |error| SaveError(Box::new(StorageError::from(error)));
        let last: Option<(String, Option<String>, bool)> = restarts::table
            .filter(restarts::launch.eq(launch.to_string()))
            .filter(restarts::state.ne(DUE))
            .order(restarts::ended_at.desc())
            .select((restarts::id, restarts::failure, restarts::told))
            .first(&mut self.connection)
            .optional()
            .map_err(failed)?;
        // Most calls have none to take, and those needn't wait for the store's lock.
        let Some((id, Some(why), false)) = last else {
            return Ok(None);
        };
        // Of two that take it at once, the store lets one.
        let taken = diesel::update(restarts::table.find(id).filter(restarts::told.eq(false)))
            .set(restarts::told.eq(true))
            .execute(&mut self.connection)
            .map_err(failed)?;
        Ok((taken == 1).then_some(why))
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;
    use crate::domain::lane::{Ladder, Lane};

    fn store() -> (tempfile::TempDir, Store) {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        (root, store)
    }

    /// A launch, and the conversation its client has open.
    fn session() -> (TypedUuid<Launch>, Handle) {
        let conversation = Handle::new(Client::Claude, Uuid::new_v4());
        (TypedUuid::new_v4(), conversation)
    }

    fn judged((launch, conversation): (TypedUuid<Launch>, Handle)) -> Restart {
        let setting = Ladder::default().setting(Lane::L2, Client::Claude).clone();
        Restart::judged(TypedUuid::new_v4(), launch, conversation, setting)
    }

    #[test]
    fn a_launch_is_due_one_restart_and_a_lane_s_is_never_lost_to_a_plain_one() {
        let (_root, mut store) = store();
        let (launch, conversation) = session();
        let now = Utc::now();
        let person = Restart::new(launch, conversation, Reason::Person);
        let agent = Restart::new(launch, conversation, Reason::Agent);
        let lane = judged((launch, conversation));

        assert_eq!(store.ask(&person, now).unwrap(), person);
        assert_eq!(store.ask(&agent, now).unwrap(), person);
        assert_eq!(store.ask(&lane, now).unwrap(), lane);
        assert_eq!(store.ask(&agent, now).unwrap(), lane);

        assert_eq!(store.due(launch).unwrap(), Some(lane));
        assert_eq!(store.state(person.id()).unwrap(), Some(State::Replaced));
        assert_eq!(store.state(agent.id()).unwrap(), None);
        assert_eq!(store.due(session().0).unwrap(), None);
    }

    #[test]
    fn one_judgement_makes_one_restart_also_after_it_ended() {
        let (_root, mut store) = store();
        let now = Utc::now();
        let lane = judged(session());
        store.ask(&lane, now).unwrap();
        store.end(lane.id(), &State::Done, now).unwrap();

        assert_eq!(store.ask(&lane, now).unwrap(), lane);

        assert_eq!(store.due(lane.launch()).unwrap(), None);
        // What became of it doesn't change after.
        store.end(lane.id(), &State::Replaced, now).unwrap();
        assert_eq!(store.state(lane.id()).unwrap(), Some(State::Done));
    }

    #[test]
    fn a_restart_still_due_in_a_tab_that_closed_is_due_in_the_one_that_asks_again() {
        let (_root, mut store) = store();
        let now = Utc::now();
        let (closed, conversation) = session();
        let judgement = TypedUuid::new_v4();
        let judged = |launch| {
            let setting = Ladder::default().setting(Lane::L2, Client::Claude).clone();
            Restart::judged(judgement, launch, conversation, setting)
        };
        store.ask(&judged(closed), now).unwrap();
        let open = TypedUuid::new_v4();
        let person = Restart::new(open, conversation, Reason::Person);
        store.ask(&person, now).unwrap();
        let again = judged(open);

        assert_eq!(store.ask(&again, now).unwrap(), again);

        assert_eq!(store.due(open).unwrap(), Some(again));
        assert_eq!(store.due(closed).unwrap(), None);
        assert_eq!(store.state(person.id()).unwrap(), Some(State::Replaced));
    }

    #[test]
    fn a_failure_is_told_once_and_not_after_a_later_restart_worked() {
        let (_root, mut store) = store();
        let (launch, conversation) = session();
        let now = Utc::now();
        let failed = |store: &mut Store, at| {
            let restart = Restart::new(launch, conversation, Reason::Agent);
            store.ask(&restart, at).unwrap();
            let why = State::Failed("a plugin is gone".to_owned());
            store.end(restart.id(), &why, at).unwrap();
        };
        failed(&mut store, now);

        assert_eq!(
            store.take_failure(launch).unwrap().as_deref(),
            Some("a plugin is gone")
        );
        assert_eq!(store.take_failure(launch).unwrap(), None);

        failed(&mut store, now + TimeDelta::seconds(1));
        let later = now + TimeDelta::seconds(2);
        let restart = Restart::new(launch, conversation, Reason::Agent);
        store.ask(&restart, later).unwrap();
        store.end(restart.id(), &State::Done, later).unwrap();
        assert_eq!(store.take_failure(launch).unwrap(), None);
    }
}
