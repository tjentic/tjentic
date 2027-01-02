//! The skills one agent has had, and the calls it was stopped for once.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use thiserror::Error;
use uuid::Uuid;

use super::Selected;
use crate::domain::standards::coverage::Listed;

/// How long after a skill was given with a step the agent counts as having read it though nothing
/// said that the reply it was given in is answered, so that no step is stopped for ever.
const READ: Duration = Duration::from_mins(5);

/// How long the runs for one message may take, which each work out the skills it brings.
const HEARD: Duration = Duration::from_mins(1);

/// How much later than a run one beside it may have taken the time, since each takes it before it
/// waits for the other.
const BESIDE: Duration = Duration::from_secs(30);

/// How long a conversation's skills are remembered once it opens no more.
const REMEMBERED: Duration = Duration::from_hours(90 * 24);

/// An agent of a conversation, by the names its client gives them.
#[derive(Debug, Clone, Copy)]
pub struct Agent<'a> {
    /// The conversation.
    pub conversation: &'a str,
    /// The subagent, `None` for the main agent.
    pub subagent: Option<&'a str>,
}

impl Agent<'_> {
    /// A name for it that a file can have, since clients choose its own names.
    pub(crate) fn id(&self) -> Uuid {
        let Self {
            conversation,
            subagent,
        } = self;
        let name = format!("{conversation}\n{}", subagent.unwrap_or_default());
        Uuid::new_v5(&Uuid::NAMESPACE_OID, name.as_bytes())
    }
}

/// What a skill's text goes to the agent with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum With {
    /// The call of this name, which is stopped. The agent may have sent more beside it, before it
    /// reads this.
    Step(Uuid),
    /// The user's message of this name, which the agent reads before its next step.
    Message(Uuid),
}

/// The skills one agent has had, for as long as its conversation can be opened again, and the
/// calls it was stopped for once. It has a skill once the model was sent its text.
///
/// A file beside the session's own holds them, a line each. A subagent starts without what its
/// parent read, so each has its own. The main agent's conversation has a second, in TJ's state,
/// for the skills no later step is sure to bring: it keeps their text when it is closed and
/// resumed, and is given them again when it compacts.
#[derive(Debug, Clone)]
pub struct Held {
    own: PathBuf,
    conversation: Option<PathBuf>,
    answers: Answers,
    now: SystemTime,
}

/// Whether anything says that the steps of an agent's reply are answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answers {
    /// It is said with [`Held::answered`].
    Told,
    /// Nothing says so, so a skill counts as read as soon as it is given.
    Untold,
}

/// What an agent has had can't be told or kept.
#[derive(Debug, Error)]
pub enum AccessError {
    /// The file can't be read, nor started again.
    #[error("cannot read which skills the agent has had from {}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The file can't be written.
    #[error("cannot record which skills the agent has had in {}", .path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
}

/// What a file holds.
#[derive(Default)]
struct Lines {
    /// The skills no step is stopped for any more, and the marks made.
    had: HashSet<String>,
    /// When each skill was given with a call, and which.
    given: HashMap<String, (SystemTime, Uuid)>,
    /// When each skill was given with a message, and which.
    heard: HashMap<String, (SystemTime, Uuid)>,
    /// The skills whose text couldn't be given when the agent was last to get it.
    missed: HashSet<String>,
    /// What warnings named to the agent.
    told: HashSet<String>,
    /// The calls stopped once.
    stopped: HashSet<Uuid>,
}

const GIVEN: &str = "given";
const WITH_MESSAGE: &str = "message";
const MISSED: &str = "missed";
const TOLD: &str = "told";
const STOPPED: &str = "stopped";

impl Held {
    /// What `agent` has had at `now`, in the session whose files are in `session`. `state` is TJ's
    /// own folder, where there is one.
    pub fn new(
        session: &Path,
        state: Option<&Path>,
        agent: Agent<'_>,
        answers: Answers,
        now: SystemTime,
    ) -> Self {
        let Agent {
            conversation,
            subagent,
        } = agent;
        let own = agent.id();
        // No client says that a subagent goes on after a compaction.
        let state = state.filter(|_| subagent.is_none());
        Self {
            own: session.join(format!("had-{own}")),
            conversation: state.map(|state| {
                let name = Uuid::new_v5(&Uuid::NAMESPACE_OID, conversation.as_bytes());
                state.join("opened-skills").join(name.to_string())
            }),
            answers,
            now,
        }
    }

    /// Those of `skills` the agent hasn't had, so that it must be given one it needs `with` what
    /// it is about to read.
    pub fn lacks(&self, skills: &Selected, with: With) -> Result<Selected, AccessError> {
        // Held until both are read, since another run may be giving the same skill.
        let mut file = self.locked()?;
        let lines = file.lines()?;
        let remembered = self.remembered();
        Ok(skills.only(|skill| {
            let name = skill.to_string();
            if let Some((at, message)) = lines.heard.get(&name) {
                // Another run for the same message, which gives its own part of the same skills.
                return with == With::Message(*message) && !self.is_past(*at, HEARD);
            }
            if lines.had.contains(&name) {
                return false;
            }
            if let Some((at, call)) = lines.given.get(&name) {
                // An agent repeats a call only once it has read why that was stopped.
                return match with {
                    With::Step(again) => again != *call && !self.is_past(*at, READ),
                    With::Message(_) => false,
                };
            }
            skill.coverage().returns() || !remembered.contains(&name)
        }))
    }

    /// The text of `skills` goes to the agent `with` this. Gives those whose text isn't already on
    /// its way, with another step it sent: each is then one it is to [`Self::remember`] or to
    /// [`Self::miss`].
    pub fn give<'a>(
        &self,
        skills: &[&'a Listed],
        with: With,
    ) -> Result<Vec<&'a Listed>, AccessError> {
        let mut file = self.locked()?;
        let lines = file.lines()?;
        let on_its_way = |skill: &Listed| {
            let given = lines.given.get(&skill.to_string());
            matches!(with, With::Step(_)) && given.is_some_and(|(at, _)| !self.is_past(*at, READ))
        };
        let skills = skills.iter().copied();
        let fresh: Vec<&Listed> = skills.filter(|skill| !on_its_way(skill)).collect();
        let at = self.now.duration_since(UNIX_EPOCH).unwrap_or_default();
        let at = at.as_millis();
        file.add(fresh.iter().map(|skill| match (with, self.answers) {
            (With::Step(call), Answers::Told) => format!("{GIVEN}\t{at}\t{call}\t{skill}"),
            (With::Step(_), Answers::Untold) => skill.to_string(),
            (With::Message(message), _) => format!("{WITH_MESSAGE}\t{at}\t{message}\t{skill}"),
        }))?;
        Ok(fresh)
    }

    /// The conversation has the text of `skills`, so they are given again once it compacts.
    pub fn remember(&self, skills: &[&Listed]) -> Result<(), AccessError> {
        let lost = skills.iter().filter(|skill| !skill.coverage().returns());
        self.add_remembered(lost.map(ToString::to_string))
    }

    /// The text of each of `skills` couldn't be given after all. It stops no other step, though the
    /// agent never [`read`](Self::read) it.
    pub fn miss(&self, skills: impl IntoIterator<Item = String>) -> Result<(), AccessError> {
        let skills = skills.into_iter();
        self.locked()?
            .add(skills.map(|skill| format!("{MISSED}\t{skill}")))
    }

    /// Those of `skills` whose text the agent read, where it lacks those in `lacking`.
    pub fn read(
        &self,
        skills: &Selected,
        lacking: &Selected,
    ) -> Result<BTreeSet<String>, AccessError> {
        let missed = self.locked()?.lines()?.missed;
        let lacks = |skill: &Listed| lacking.iter().any(|lacked| lacked == skill);
        let read = skills.iter().filter(|skill| !lacks(skill));
        let read = read.map(ToString::to_string);
        Ok(read.filter(|skill| !missed.contains(skill)).collect())
    }

    /// What a warning named to the agent, such as a skill to open. It lacks a skill until it reads
    /// its text.
    pub fn told(&self) -> Result<HashSet<String>, AccessError> {
        Ok(self.locked()?.lines()?.told)
    }

    /// A warning names each of `names` to the agent.
    pub fn tell(&self, names: impl IntoIterator<Item = String>) -> Result<(), AccessError> {
        let names = names.into_iter();
        self.locked()?
            .add(names.map(|name| format!("{TOLD}\t{name}")))
    }

    /// Every step of a reply is answered, so the agent reads what it was given before its next.
    pub fn answered(&self) -> Result<(), AccessError> {
        if !self.own.exists() {
            return Ok(());
        }
        let mut file = self.locked()?;
        let lines = file.lines()?;
        let given = lines.given.into_keys();
        file.add(given.filter(|skill| !lines.had.contains(skill)))
    }

    /// Whether the agent was stopped for `call` before, which from now on it was.
    pub fn stopped(&self, call: Uuid) -> Result<bool, AccessError> {
        let mut file = self.locked()?;
        if file.lines()?.stopped.contains(&call) {
            return Ok(true);
        }
        file.add([format!("{STOPPED}\t{call}")])?;
        Ok(false)
    }

    /// Whether `mark` was made before, which from now on it is.
    pub fn marked(&self, mark: &str) -> Result<bool, AccessError> {
        let mut file = self.locked()?;
        if file.lines()?.had.contains(mark) {
            return Ok(true);
        }
        file.add([mark.to_owned()])?;
        Ok(false)
    }

    /// The conversation compacted, which dropped every skill's text. Gives those of `skills` to
    /// send again at once, since no later step is sure to bring them: the same ones each time it
    /// is asked, as a client may ask more than once for one compaction.
    pub fn compacted<'a>(&self, skills: &'a Selected) -> Result<Vec<&'a Listed>, AccessError> {
        if self.own.exists() {
            self.locked()?.empty()?;
        }
        let remembered = self.remembered();
        let lost = skills.lost();
        Ok(lost
            .filter(|skill| remembered.contains(&skill.to_string()))
            .collect())
    }

    /// This conversation is a copy of `other`'s, so it has the text that one remembers.
    pub fn copy(&self, other: &Self) -> Result<(), AccessError> {
        self.add_remembered(other.remembered())
    }

    fn is_past(&self, at: SystemTime, time: Duration) -> bool {
        match self.now.duration_since(at) {
            Ok(age) => age >= time,
            // A clock set back leaves it further in the future than a run beside this one.
            Err(ahead) => ahead.duration() > BESIDE,
        }
    }

    /// Its own file, which no other run of the hook changes meanwhile, since an agent's calls can
    /// run together. One that can't be read starts again empty: the agent is given its skills once
    /// more.
    fn locked(&self) -> Result<Locked<'_>, AccessError> {
        let open = || {
            let mut options = OpenOptions::new();
            // It is emptied too, which Windows refuses to a file opened only to add to.
            options.create(true).truncate(false).read(true).write(true);
            options.open(&self.own)
        };
        let again = |_| fs::remove_file(&self.own).and_then(|()| open());
        open()
            .or_else(again)
            .and_then(|file| file.lock().map(|()| file))
            .map(|file| Locked {
                path: &self.own,
                file,
            })
            .map_err(|source| AccessError::Read {
                path: self.own.clone(),
                source,
            })
    }

    /// The skills the conversation remembers, none where that can't be read: the agent is then
    /// given them once more.
    fn remembered(&self) -> HashSet<String> {
        let read = self
            .conversation
            .as_ref()
            .and_then(|file| fs::read(file).ok());
        let text = read.unwrap_or_default();
        let lines = String::from_utf8_lossy(&text);
        lines.lines().map(str::to_owned).collect()
    }

    /// Add `names` to what the conversation remembers, in one write, since an agent's calls can
    /// run together. The first of a conversation's removes those of conversations that opened none
    /// for [`REMEMBERED`].
    fn add_remembered(&self, names: impl IntoIterator<Item = String>) -> Result<(), AccessError> {
        let lines: String = names.into_iter().map(|name| name + "\n").collect();
        let Some(path) = self.conversation.as_ref().filter(|_| !lines.is_empty()) else {
            return Ok(());
        };
        let add = || -> io::Result<()> {
            if let (false, Some(folder)) = (path.exists(), path.parent()) {
                fs::create_dir_all(folder)?;
                for other in fs::read_dir(folder)?.flatten() {
                    let changed = other.metadata().and_then(|file| file.modified()).ok();
                    let age = changed.and_then(|changed| self.now.duration_since(changed).ok());
                    if age.is_some_and(|age| age > REMEMBERED) {
                        // Another conversation's run may have removed it.
                        let _ = fs::remove_file(other.path());
                    }
                }
            }
            let mut file = OpenOptions::new().create(true).append(true).open(path)?;
            file.write_all(lines.as_bytes())
        };
        add().map_err(|source| AccessError::Write {
            path: path.clone(),
            source,
        })
    }
}

/// An agent's own file, held until this is dropped.
struct Locked<'a> {
    path: &'a Path,
    file: File,
}

impl Locked<'_> {
    fn lines(&mut self) -> Result<Lines, AccessError> {
        let mut bytes = Vec::new();
        self.file
            .rewind()
            .and_then(|()| self.file.read_to_end(&mut bytes))
            .map_err(|source| AccessError::Read {
                path: self.path.to_owned(),
                source,
            })?;
        Ok(Lines::parse(&String::from_utf8_lossy(&bytes)))
    }

    fn add(&mut self, lines: impl IntoIterator<Item = String>) -> Result<(), AccessError> {
        let text: String = lines.into_iter().map(|line| line + "\n").collect();
        self.file
            .seek(SeekFrom::End(0))
            .and_then(|_| self.file.write_all(text.as_bytes()))
            .map_err(|source| self.unwritten(source))
    }

    fn empty(&mut self) -> Result<(), AccessError> {
        self.file
            .set_len(0)
            .map_err(|source| self.unwritten(source))
    }

    fn unwritten(&self, source: io::Error) -> AccessError {
        AccessError::Write {
            path: self.path.to_owned(),
            source,
        }
    }
}

impl Lines {
    /// Those of `text`. A skill's name holds no space, so a line without a tab is one the agent
    /// has, or a mark. A line that is neither says nothing.
    fn parse(text: &str) -> Self {
        let mut read = Self::default();
        let at = |millis: &str| {
            let millis = millis.parse().ok()?;
            Some(UNIX_EPOCH + Duration::from_millis(millis))
        };
        for line in text.lines() {
            match *line.split('\t').collect::<Vec<_>>() {
                [had] => {
                    read.missed.remove(had);
                    read.had.insert(had.to_owned());
                }
                [MISSED, skill] => {
                    read.given.remove(skill);
                    read.had.insert(skill.to_owned());
                    read.missed.insert(skill.to_owned());
                }
                [GIVEN, millis, call, skill] => {
                    if let (Some(at), Ok(call)) = (at(millis), call.parse()) {
                        read.missed.remove(skill);
                        read.given.insert(skill.to_owned(), (at, call));
                    }
                }
                [WITH_MESSAGE, millis, message, skill] => {
                    if let (Some(at), Ok(message)) = (at(millis), message.parse()) {
                        read.missed.remove(skill);
                        read.heard.insert(skill.to_owned(), (at, message));
                    }
                }
                [TOLD, name] => {
                    read.told.insert(name.to_owned());
                }
                [STOPPED, call] => read.stopped.extend(call.parse::<Uuid>()),
                _ => {}
            }
        }
        read
    }
}

#[cfg(test)]
mod tests;
