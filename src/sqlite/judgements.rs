use chrono::{DateTime, Utc};
use diesel::{
    BoolExpressionMethods as _, ExpressionMethods, Insertable, OptionalExtension, QueryDsl,
    Queryable, RunQueryDsl, Selectable, SelectableHelper, result::Error as DieselError,
    sqlite::Sqlite,
};
use newtype_uuid::TypedUuid;
use uuid::Uuid;

use super::{
    DateTimeExt, ReadError, StorageError, Store, StrExt as _,
    restarts::DONE,
    schema::{judgements, lane_decisions, restarts, transfers},
    sessions::Tables,
};
use crate::domain::{
    client::{Client, Effort, Family},
    item::handoff::TabTitle,
    lane::{
        Lane, Reason, Setting,
        judgement::{Answer, Call, Context, Door, Judgement, Outcome, Place, State, Work},
        ports::{FindError, Judgements, SaveError},
        stage::Stage,
    },
    session::Handle,
    tracker::Reference,
};

const TASK: &str = "task";
const ITEM: &str = "item";
const GIVEN: &str = "given";
const CODE: &str = "code";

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
    noticed_at: Option<String>,
    asked_at: Option<String>,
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
            ITEM => Work::Item(row.work),
            CODE => Work::Code(row.work),
            GIVEN => Work::Given(
                Reference::parse(&row.work, None).map_err(|e| ReadError::invalid("work", e))?,
            ),
            _ => return Err(ReadError::invalid("work_kind", Unexpected(row.work_kind))),
        };
        let state = match (row.answer.state(client)?, row.asked_at, row.noticed_at) {
            (Some(answered), ..) => answered,
            (None, Some(asked), _) => State::Asked {
                at: asked.time("asked_at")?,
            },
            (None, None, noticed) => State::Noticed {
                at: noticed.unwrap_or_default().time("noticed_at")?,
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
    work: String,
    noticed_at: Option<String>,
    asked_at: Option<String>,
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

impl Tables<'_> {
    /// Store a new judgement.
    pub(super) fn add_judgement(&mut self, judgement: &Judgement) -> Result<(), DieselError> {
        let (noticed, asked) = match judgement.state() {
            State::Noticed { at } => (Some(at), None),
            State::Asked { at } => (None, Some(at)),
            State::Answered { .. } => unreachable!("a new judgement has no answer yet"),
        };
        diesel::insert_into(judgements::table)
            .values(NewJudgement {
                id: judgement.id().to_string(),
                host: judgement.asker().client().as_str(),
                native_id: judgement.asker().native_id().to_string(),
                door: judgement.call().door().to_string(),
                digest: judgement.call().digest().map(<[u8; 32]>::as_slice),
                work_kind: match judgement.work() {
                    Work::Task(_) => TASK,
                    Work::Item(_) => ITEM,
                    Work::Given(_) => GIVEN,
                    Work::Code(_) => CODE,
                },
                work: judgement.work().to_string(),
                noticed_at: noticed.map(DateTimeExt::stamp),
                asked_at: asked.map(DateTimeExt::stamp),
            })
            .execute(self.0)
            .map(|_| ())
    }
}

impl Store {
    /// Every judgement asked for, noticed or answered at `since` or after, the latest last.
    pub fn judgements_since(&mut self, since: DateTime<Utc>) -> Result<Vec<Judgement>, ReadError> {
        let since = since.stamp();
        let rows = judgements::table
            .filter(
                judgements::answered_at
                    .ge(&since)
                    .or(judgements::asked_at.ge(&since))
                    .or(judgements::noticed_at.ge(&since)),
            )
            .select(JudgementRow::as_select())
            .load(&mut self.connection)
            .map_err(StorageError::from)?;
        let mut judgements = rows
            .into_iter()
            .map(Judgement::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        judgements.sort_by_key(|judgement| judgement.state().at());
        Ok(judgements)
    }

    /// What the work of a session that has had `conversations` is, as it was last judged to stay
    /// there, or as the handoff that opened it was. An answer whose restart didn't happen changed
    /// nothing. `None` where nobody judged it.
    pub fn stage(&mut self, conversations: &[Handle]) -> Result<Option<Stage>, ReadError> {
        // A conversation's ID is a UUID of its client's, so no other client has the same.
        let ids: Vec<String> = conversations
            .iter()
            .map(|conversation| conversation.native_id().to_string())
            .collect();
        let restarted = restarts::table
            .filter(restarts::state.eq(DONE))
            .select(restarts::id);
        let judged = judgements::table
            .filter(judgements::native_id.eq_any(&ids))
            .filter(judgements::place.eq(HERE))
            .filter(
                judgements::moves
                    .eq(false)
                    .or(judgements::id.eq_any(restarted)),
            )
            .order(judgements::answered_at.desc())
            .select(JudgementRow::as_select())
            .first(&mut self.connection)
            .optional()
            .map_err(StorageError::from)?
            .map(Judgement::try_from)
            .transpose()?;
        if let Some(judged) = &judged
            && let State::Answered { answer, .. } = judged.state()
        {
            return Ok(Some(Stage::judged(answer.lane, judged.work())));
        }
        // A session that was open already took the work on the model it had.
        let opened = transfers::table
            .filter(transfers::requested_thread.is_null())
            .select(transfers::id);
        let given: Option<String> = lane_decisions::table
            .filter(lane_decisions::thread.eq_any(&ids))
            .filter(lane_decisions::id.eq_any(opened))
            .select(lane_decisions::lane)
            .first(&mut self.connection)
            .optional()
            .map_err(StorageError::from)?;
        given
            .map(|lane| Lane::parse(&lane).map_err(|e| ReadError::invalid("lane", e)))
            .transpose()
            .map(|lane| lane.map(Stage::on))
    }

    /// The code that `asker` was last asked to judge, while its answer can still count at `now`.
    pub fn asked_of_code(
        &mut self,
        asker: Handle,
        now: DateTime<Utc>,
    ) -> Result<Option<TypedUuid<Judgement>>, ReadError> {
        let id: Option<String> = judgements::table
            .filter(judgements::host.eq(asker.client().as_str()))
            .filter(judgements::native_id.eq(asker.native_id().to_string()))
            .filter(judgements::work_kind.eq(CODE))
            .filter(judgements::answered_at.is_null())
            .filter(judgements::asked_at.ge((now - Judgement::LASTS).stamp()))
            .order(judgements::asked_at.desc())
            .select(judgements::id)
            .first(&mut self.connection)
            .optional()
            .map_err(StorageError::from)?;
        id.map(|id| id.parse().map_err(|e| ReadError::invalid("id", e)))
            .transpose()
    }
}

impl Judgements for Store {
    fn add(&mut self, judgement: &Judgement) -> Result<(), SaveError> {
        Tables(&mut self.connection)
            .add_judgement(judgement)
            .map_err(|e| SaveError(Box::new(StorageError::from(e))))
    }

    fn find(&mut self, id: TypedUuid<Judgement>) -> Result<Option<Judgement>, FindError> {
        judgements::table
            .find(id.to_string())
            .select(JudgementRow::as_select())
            .first(&mut self.connection)
            .optional()
            .map_err(|e| FindError(Box::new(StorageError::from(e))))?
            .map(Judgement::try_from)
            .transpose()
            .map_err(|e| FindError(Box::new(e)))
    }

    fn show(&mut self, judgement: &Judgement) -> Result<bool, SaveError> {
        let State::Asked { at } = judgement.state() else {
            unreachable!("a judgement whose text was read is asked");
        };
        let saved = diesel::update(
            judgements::table
                .find(judgement.id().to_string())
                .filter(judgements::answered_at.is_null()),
        )
        .set((
            judgements::host.eq(judgement.asker().client().as_str()),
            judgements::native_id.eq(judgement.asker().native_id().to_string()),
            judgements::asked_at.eq(at.stamp()),
        ))
        .execute(&mut self.connection)
        .map_err(|e| SaveError(Box::new(StorageError::from(e))))?;
        Ok(saved == 1)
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
        .map_err(|e| SaveError(Box::new(StorageError::from(e))))?;
        Ok(saved == 1)
    }
}
