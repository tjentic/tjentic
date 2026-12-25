use diesel::{
    ExpressionMethods, Insertable, OptionalExtension, QueryDsl, Queryable, RunQueryDsl, Selectable,
    SelectableHelper, sqlite::Sqlite,
};
use newtype_uuid::TypedUuid;
use uuid::Uuid;

use super::{DateTimeExt as _, ReadError, Store, StrExt as _, schema::judgements};
use crate::domain::{
    client::{Client, Effort, Family},
    item::handoff::TabTitle,
    lane::{
        Lane, Setting,
        judgement::{Answer, Call, Context, Door, Judgement, Outcome, Place, Reason, State, Work},
        ports::{FindError, Judgements, SaveError},
    },
    session::Handle,
};

const TASK: &str = "task";

const HERE: &str = "here";
const SUBAGENT: &str = "subagent";
const TAB: &str = "tab";

/// The fields of an answer, which are all there or none are.
type AnswerColumns = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

#[derive(Queryable, Selectable)]
#[diesel(table_name = judgements, check_for_backend(Sqlite))]
struct JudgementRow {
    id: String,
    host: String,
    native_id: String,
    door: String,
    digest: Option<Vec<u8>>,
    work_kind: String,
    work: String,
    asked_at: String,
    #[diesel(embed)]
    answer: AnswerRow,
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = judgements, check_for_backend(Sqlite))]
struct AnswerRow {
    place: Option<String>,
    lane: Option<String>,
    reason: Option<String>,
    tab_title: Option<String>,
    fork: bool,
    moves: bool,
    model: Option<String>,
    effort: Option<String>,
    answered_at: Option<String>,
}

/// A stored value of a judgement that TJ never writes.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is not one of its values")]
struct Unexpected(String);

impl AnswerRow {
    /// The answer and what TJ did with it, on `client`, or `None` while there is none.
    fn state(self, client: Client) -> Result<Option<State>, ReadError> {
        let columns: AnswerColumns = (
            self.place,
            self.lane,
            self.reason,
            self.model,
            self.effort,
            self.answered_at,
        );
        let (Some(place), Some(lane), Some(reason), Some(model), Some(effort), Some(at)) = columns
        else {
            return Ok(None);
        };
        let setting = Setting::new(
            Family::parse(&model, client).map_err(|e| ReadError::invalid("model", e))?,
            Effort::new(effort).map_err(|e| ReadError::invalid("effort", e))?,
        );
        let context = if self.fork {
            Context::Conversation
        } else {
            Context::Task
        };
        let (place, outcome) = match place.as_str() {
            HERE if self.moves => (Place::Here, Outcome::Move(setting)),
            HERE => (Place::Here, Outcome::Stay(setting)),
            SUBAGENT => (
                Place::Subagent { context },
                Outcome::Subagent { setting, context },
            ),
            TAB => {
                let title = TabTitle::new(&self.tab_title.unwrap_or_default())
                    .map_err(|e| ReadError::invalid("tab_title", e))?;
                (
                    Place::Tab {
                        title: title.clone(),
                        context,
                    },
                    Outcome::Tab {
                        setting,
                        title,
                        context,
                    },
                )
            }
            _ => return Err(ReadError::invalid("place", Unexpected(place))),
        };
        Ok(Some(State::Answered {
            answer: Answer {
                place,
                lane: Lane::parse(&lane).map_err(|e| ReadError::invalid("lane", e))?,
                reason: Reason::new(&reason).map_err(|e| ReadError::invalid("reason", e))?,
            },
            outcome,
            at: at.time("answered_at")?,
        }))
    }
}

impl TryFrom<JudgementRow> for Judgement {
    type Error = ReadError;

    fn try_from(row: JudgementRow) -> Result<Self, Self::Error> {
        let client = Client::parse(&row.host).map_err(|e| ReadError::invalid("host", e))?;
        let native =
            Uuid::parse_str(&row.native_id).map_err(|e| ReadError::invalid("native_id", e))?;
        let digest = row
            .digest
            .map(|digest| {
                <[u8; 32]>::try_from(digest).map_err(|digest| {
                    ReadError::invalid("digest", Unexpected(format!("{digest:?}")))
                })
            })
            .transpose()?;
        let work = match row.work_kind.as_str() {
            TASK => Work::Task(row.work),
            _ => return Err(ReadError::invalid("work_kind", Unexpected(row.work_kind))),
        };
        let state = match row.answer.state(client)? {
            Some(answered) => answered,
            None => State::Asked {
                at: row.asked_at.time("asked_at")?,
            },
        };
        Ok(Self::restore(
            row.id.parse().map_err(|e| ReadError::invalid("id", e))?,
            Handle::new(client, native),
            work,
            Call::restore(
                Door::parse(&row.door).map_err(|e| ReadError::invalid("door", e))?,
                digest,
            ),
            state,
        ))
    }
}

/// A judgement's row as it is asked for.
#[derive(Insertable)]
#[diesel(table_name = judgements)]
struct NewJudgement<'a> {
    id: String,
    host: &'static str,
    native_id: String,
    door: String,
    digest: Option<&'a [u8]>,
    work_kind: &'static str,
    work: &'a str,
    asked_at: String,
}

/// What an answer adds to it.
#[derive(diesel::AsChangeset)]
#[diesel(table_name = judgements)]
struct NewAnswer<'a> {
    place: &'static str,
    lane: String,
    reason: &'a str,
    tab_title: Option<&'a str>,
    fork: bool,
    moves: bool,
    model: String,
    effort: &'a str,
    answered_at: String,
}

impl<'a> NewAnswer<'a> {
    /// The answer `state` holds, if it has one.
    fn of(state: &'a State) -> Option<Self> {
        let State::Answered {
            answer,
            outcome,
            at,
        } = state
        else {
            return None;
        };
        let (place, setting, title, context) = match outcome {
            Outcome::Stay(setting) | Outcome::Move(setting) => (HERE, setting, None, Context::Task),
            Outcome::Subagent { setting, context } => (SUBAGENT, setting, None, *context),
            Outcome::Tab {
                setting,
                title,
                context,
            } => (TAB, setting, Some(title.as_str()), *context),
        };
        Some(Self {
            place,
            lane: answer.lane.to_string(),
            reason: answer.reason.as_str(),
            tab_title: title,
            fork: context == Context::Conversation,
            moves: matches!(outcome, Outcome::Move(_)),
            model: setting.family().to_string(),
            effort: setting.effort().as_str(),
            answered_at: at.stamp(),
        })
    }
}

impl Judgements for Store {
    fn add(&mut self, judgement: &Judgement) -> Result<(), SaveError> {
        let State::Asked { at } = judgement.state() else {
            unreachable!("a new judgement has no answer yet");
        };
        let Work::Task(work) = judgement.work();
        diesel::insert_into(judgements::table)
            .values(NewJudgement {
                id: judgement.id().to_string(),
                host: judgement.asker().client().as_str(),
                native_id: judgement.asker().native_id().to_string(),
                door: judgement.call().door().to_string(),
                digest: judgement.call().digest().map(<[u8; 32]>::as_slice),
                work_kind: TASK,
                work,
                asked_at: at.stamp(),
            })
            .execute(&mut self.connection)
            .map_err(|e| SaveError(Box::new(super::StorageError::from(e))))?;
        Ok(())
    }

    fn find(&mut self, id: TypedUuid<Judgement>) -> Result<Option<Judgement>, FindError> {
        judgements::table
            .find(id.to_string())
            .select(JudgementRow::as_select())
            .first(&mut self.connection)
            .optional()
            .map_err(|e| FindError(Box::new(super::StorageError::from(e))))?
            .map(Judgement::try_from)
            .transpose()
            .map_err(|e| FindError(Box::new(e)))
    }

    fn answer(&mut self, judgement: &Judgement) -> Result<bool, SaveError> {
        let answer =
            NewAnswer::of(judgement.state()).expect("only an answered judgement's answer is saved");
        let saved = diesel::update(
            judgements::table
                .find(judgement.id().to_string())
                .filter(judgements::answered_at.is_null()),
        )
        .set(answer)
        .execute(&mut self.connection)
        .map_err(|e| SaveError(Box::new(super::StorageError::from(e))))?;
        Ok(saved == 1)
    }
}
