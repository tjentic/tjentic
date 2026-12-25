use diesel::{ExpressionMethods, QueryDsl, Queryable, RunQueryDsl, Selectable, SelectableHelper};

use super::{DateTimeExt, ReadError, StorageError, Store, StrExt, schema::process_groups};
use crate::domain::session::{Group, Wrapper};

/// A row of `process_groups`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = process_groups, check_for_backend(diesel::sqlite::Sqlite))]
struct GroupRow {
    leader: i64,
    leader_started_at: String,
    owner: i64,
    owner_started_at: String,
    session: Option<i64>,
}

impl TryFrom<GroupRow> for (Wrapper, Group) {
    type Error = ReadError;

    fn try_from(row: GroupRow) -> Result<Self, Self::Error> {
        Ok((
            Wrapper::new(
                u32::try_from(row.owner).map_err(|e| ReadError::invalid("owner", e))?,
                row.owner_started_at.time("owner_started_at")?,
            ),
            Group::new(
                u32::try_from(row.leader).map_err(|e| ReadError::invalid("leader", e))?,
                row.leader_started_at.time("leader_started_at")?,
                row.session
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|e| ReadError::invalid("session", e))?,
            ),
        ))
    }
}

impl Store {
    /// Record that the session process `owner` started `group`, so the runtime ends the group if
    /// `owner` dies without ending it. Recording a group twice keeps the first owner.
    pub fn record_group(&mut self, owner: Wrapper, group: Group) -> Result<(), StorageError> {
        diesel::insert_into(process_groups::table)
            .values((
                process_groups::leader.eq(i64::from(group.leader())),
                process_groups::leader_started_at.eq(group.started_at().stamp()),
                process_groups::owner.eq(i64::from(owner.pid())),
                process_groups::owner_started_at.eq(owner.started_at().stamp()),
                process_groups::session.eq(group.session().map(i64::from)),
            ))
            .on_conflict_do_nothing()
            .execute(&mut self.connection)?;
        Ok(())
    }

    /// Every recorded group, with the session process that started it.
    pub fn groups(&mut self) -> Result<Vec<(Wrapper, Group)>, ReadError> {
        process_groups::table
            .select(GroupRow::as_select())
            .order_by((process_groups::owner, process_groups::leader))
            .load(&mut self.connection)?
            .into_iter()
            .map(<(Wrapper, Group)>::try_from)
            .collect()
    }

    /// Forget `group`, once it has ended.
    pub fn forget_group(&mut self, group: Group) -> Result<(), StorageError> {
        diesel::delete(
            process_groups::table
                .filter(process_groups::leader.eq(i64::from(group.leader())))
                .filter(process_groups::leader_started_at.eq(group.started_at().stamp())),
        )
        .execute(&mut self.connection)?;
        Ok(())
    }
}
