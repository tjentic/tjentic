use chrono::{DateTime, Utc};
use diesel::{ExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl, upsert::excluded};

use super::{DateTimeExt, ReadError, StorageError, Store, schema::trusted_folders};

impl Store {
    /// The answer the user last gave when TJ asked whether Codex may trust `folder`, in the
    /// Codex profile `profile`: `None` when TJ never asked.
    pub fn trust(&mut self, profile: &str, folder: &str) -> Result<Option<bool>, ReadError> {
        Ok(trusted_folders::table
            .find((profile, folder))
            .select(trusted_folders::trusted)
            .first(&mut self.connection)
            .optional()?)
    }

    /// Record the user's answer, at `at`, to whether Codex may trust `folder` in the Codex
    /// profile `profile`, replacing an earlier one.
    pub fn record_trust(
        &mut self,
        profile: &str,
        folder: &str,
        trusted: bool,
        at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        diesel::insert_into(trusted_folders::table)
            .values((
                trusted_folders::profile.eq(profile),
                trusted_folders::path.eq(folder),
                trusted_folders::trusted.eq(trusted),
                trusted_folders::answered_at.eq(at.stamp()),
            ))
            .on_conflict((trusted_folders::profile, trusted_folders::path))
            .do_update()
            .set((
                trusted_folders::trusted.eq(excluded(trusted_folders::trusted)),
                trusted_folders::answered_at.eq(excluded(trusted_folders::answered_at)),
            ))
            .execute(&mut self.connection)?;
        Ok(())
    }
}
