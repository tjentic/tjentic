//! What Claude's profile says of its conversations.

use std::path::Path;

use uuid::Uuid;

use super::STRICTEST;
use crate::{
    agents::records::{self, Last, ReadError},
    domain::{
        client::Client,
        session::{Handle, Launch, spent::Spent},
    },
    history::claude::{self as history, Profile, spent::Transcripts},
    processes::{Ancestor, Table},
    session::open::{Launches, Session},
};

/// Those of one profile.
pub(in crate::agents) struct Records {
    profile: Profile,
    transcripts: Option<Transcripts>,
}

impl Records {
    /// Those in the profile folder `profile`.
    pub(in crate::agents) fn new(profile: &Path) -> Self {
        Self {
            profile: Profile::new(profile.to_path_buf()),
            transcripts: None,
        }
    }
}

impl From<history::ReadError> for ReadError {
    fn from(error: history::ReadError) -> Self {
        Self::Client(Box::new(error))
    }
}

impl records::Records for Records {
    fn last(&mut self, conversation: Uuid) -> Result<Last, ReadError> {
        let last = self.profile.last(conversation)?.unwrap_or_default();
        Ok(Last {
            setting: last.setting,
            permissions: last.permission_mode.unwrap_or_else(|| STRICTEST.to_owned()),
        })
    }

    fn spent(
        &mut self,
        conversation: Uuid,
        originals: &[Uuid],
    ) -> Result<Option<Spent>, ReadError> {
        let transcripts = match &mut self.transcripts {
            Some(transcripts) => transcripts,
            none => none.insert(self.profile.every_transcript()?),
        };
        Ok(transcripts.spent(conversation, originals)?)
    }

    fn open_in(&mut self, processes: &[u32]) -> Option<Uuid> {
        self.profile.conversation_of(processes, &Table)
    }

    fn session(
        &mut self,
        conversation: Uuid,
        launches: &Launches,
    ) -> Result<Option<Session>, ReadError> {
        let process = self.profile.running(conversation, &Table)?;
        Ok(process.map(|process| {
            let conversation = Handle::new(Client::Claude, conversation);
            let launch = launches.under(&Ancestor::of(process), conversation);
            Session::new(conversation, launch)
        }))
    }

    /// Claude records which conversation it has open, so that is the one its agent runs in.
    fn is_of(&mut self, _: Uuid, _: &Launch) -> Result<bool, ReadError> {
        Ok(true)
    }

    /// TJ starts Claude directly.
    fn is_shown(&mut self, conversation: Uuid, launch: &Launch) -> Result<bool, ReadError> {
        let shows = self.profile.running(conversation, &Table)?;
        Ok(shows.is_some_and(|shows| {
            let above = Ancestor::of(shows);
            above
                .get(1)
                .is_some_and(|parent| parent.pid == launch.wrapper().pid())
        }))
    }

    /// TJ names a Claude conversation before it opens, so none is unrecorded.
    fn opened_by(&mut self, _: &Launch) -> Result<Option<Uuid>, ReadError> {
        Ok(None)
    }
}
