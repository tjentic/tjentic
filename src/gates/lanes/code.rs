//! The `[gates.lanes.code]` gate: a session whose work was judged for design or review writes no
//! code before its agent has judged the code, so a build doesn't run on the design's model.
//!
//! TJ's hook asks it before each call that may write a file, as
//! [`agents::hook`](crate::agents::hook) says.

use std::{fmt, path::Path};

use crate::{
    domain::{
        lane::{Lane, Setting, stage::Stage},
        review::subject::{Paths, Subject},
    },
    escape::StrExt as _,
    gates::{Mode, ModeError, Settings, settings},
};

/// How many of the files are named, since a commit can hold hundreds.
const NAMED: usize = 5;

/// What an agent that has the text to judge its code by does next.
pub const ANSWER: &str = "Judge the code by `skill`, not the design or review before it. Then \
                          call `lane` with this judgement, the place `here`, a lane and a reason. \
                          To have a subagent or a tab write it, call `lane` with that as a task \
                          instead.";

/// Why a session isn't to write code now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// Its work is on this lane, and nobody judged the code.
    Unjudged(Lane),
    /// It restarts on this model and effort once its turn ends.
    Restarts(Setting),
}

/// Code a session writes on a model that was chosen for something else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Early {
    why: Why,
    files: Vec<String>,
}

/// Whether `file` is a page, which is never code, whatever the repository's settings say of it.
pub fn is_page(file: &str) -> bool {
    Subject::of(file, &Paths::default()) == Subject::Documents
}

/// How the repository `launched` is in sets the gate. Where TJ can't tell, it warns, and says why
/// it can't.
pub fn mode(launched: &Path) -> (Mode, Option<ModeError>) {
    match settings(launched) {
        Ok(settings) => (Settings::unjudged_code(settings), None),
        Err(error) => (Mode::Warn, Some(error)),
    }
}

impl Early {
    /// Why a session whose work is at `stage`, and that `restarts` where it is due to, isn't to
    /// write code, if it isn't.
    pub fn why(stage: Option<Stage>, restarts: Option<Setting>) -> Option<Why> {
        restarts.map(Why::Restarts).or_else(|| {
            stage
                .filter(|stage| !stage.has_code())
                .map(|stage| Why::Unjudged(stage.lane()))
        })
    }

    /// The code among `files`, each from its repository's root, where `paths` are the designs:
    /// `None` when it is all designs and Markdown.
    pub fn find<'a>(
        why: Why,
        files: impl IntoIterator<Item = &'a str>,
        paths: &Paths,
    ) -> Option<Self> {
        let files: Vec<String> = files
            .into_iter()
            .filter(|file| !is_page(file))
            .filter(|file| {
                let subject = Subject::of(file, paths);
                matches!(subject, Subject::Code | Subject::CriticalCode)
            })
            .map(str::to_owned)
            .collect();
        (!files.is_empty()).then_some(Self { why, files })
    }

    /// Why it isn't to be written now.
    pub fn reason(&self) -> &Why {
        &self.why
    }

    /// The writing of it, as the work its agent judges.
    pub fn work(&self) -> String {
        // Whoever put a file on the branch chose its name, which may hold line breaks.
        let named: Vec<String> = self.files.iter().take(NAMED).map(|f| f.visible()).collect();
        let rest = self.files.len() - named.len();
        let more = if rest == 0 {
            String::new()
        } else {
            format!(" and {rest} more")
        };
        format!("Write {}{more}", named.join(", "))
    }
}

impl fmt::Display for Early {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let work = self.work();
        match &self.why {
            Why::Unjudged(lane) => write!(
                f,
                "this session's work was judged {lane}, for {}, and this is code: {work}.",
                lane.purpose()
            ),
            Why::Restarts(setting) => write!(
                f,
                "this conversation restarts on {setting} once your turn ends, and this is code \
                 for that model to write: {work}. End your turn now, and go on after the restart."
            ),
        }
    }
}

/// Whether the repository `launched` is in refuses code that nobody judged. One whose gates can't
/// be read only warns.
pub fn is_refused(launched: &Path) -> bool {
    settings(launched).is_ok_and(|settings| settings.unjudged_code() == Mode::Refuse)
}
