//! Whether you trust the folder an agent starts in, asked once for every agent and app. An
//! agent's own record of trust doesn't count: Codex can write one without asking.

/// The file of your answers.
pub mod answers;
/// What a folder's `.git` makes of it.
mod repository;

use std::{
    fmt::{self, Display, Formatter},
    fs,
    io::{self, BufRead as _, IsTerminal as _, Write as _},
    path::{self, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::Duration,
};

use chrono::Utc;
use display_full_error::DisplayFullErrorExt as _;
use thiserror::Error;

use self::{
    answers::{Answers, Place, ReadError, RecordError, Yeses},
    repository::Checkout,
};
use crate::escape::StrExt as _;

/// Whether a folder is trusted couldn't be told.
#[derive(Debug, Error)]
pub enum CheckError {
    /// The path could name another folder than the one it seems to.
    #[error("TJ needs the folder's full path, without . or .. in it, not {}", .0.display())]
    Path(PathBuf),
    /// The folder its links lead to couldn't be found.
    #[error("cannot find the folder {}", .folder.display())]
    Folder {
        /// The folder.
        folder: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// Only a folder can be trusted with everything in it.
    #[error("{} isn't a folder", .0.display())]
    NotFolder(PathBuf),
    /// Your answers couldn't be read.
    #[error(transparent)]
    Answers(#[from] ReadError),
    /// The folder leads elsewhere, or needs another yes, than when it was checked.
    #[error("{} changed while TJ was checking it, so nothing was started. Run the command again", .0.display())]
    Changed(PathBuf),
}

/// No agent may start in a folder.
#[derive(Debug, Error)]
pub enum AdmitError {
    /// Whether it is trusted couldn't be told.
    #[error(transparent)]
    Check(#[from] CheckError),
    /// It needs a yes you haven't given.
    #[error(transparent)]
    Untrusted(UntrustedError),
    /// Your yes couldn't be recorded.
    #[error(transparent)]
    Record(#[from] RecordError),
}

/// You haven't trusted what an agent would load in a folder.
#[derive(Debug, Error)]
#[error(
    "TJ hasn't started this conversation: you haven't trusted {}.\nIts plugins can run commands as you. To trust it, run in a terminal{}\nTo trust everything in a folder, now and later: {} <folder>",
    .untrusted.display(),
    advice(Scope::Alone, .folder),
    Scope::Everything.command()
)]
pub struct UntrustedError {
    /// The folder the agent would start in.
    folder: PathBuf,
    /// The first folder it needs a yes for: that one, its repository's or one above it.
    untrusted: PathBuf,
}

/// How much one yes covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// One repository or folder.
    Alone,
    /// Everything in a folder, now and later.
    Everything,
}

impl Scope {
    /// The command that asks for a yes of this scope, up to the folder's name.
    fn command(self) -> &'static str {
        match self {
            Self::Alone => "tj trust",
            Self::Everything => "tj trust --all",
        }
    }
}

/// How to run the command for `scope` on `folder`, to follow "in a terminal".
/// The folder's name may be anyone's, so where no quoting makes it plain text to every shell of the
/// system, the person goes there instead.
pub fn advice(scope: Scope, folder: &Path) -> String {
    let command = scope.command();
    folder
        .to_str()
        .and_then(crate::escape::StrExt::shared_word)
        .map_or_else(
            || format!(" opened in that folder: {command}"),
            |word| format!(": {command} {word}"),
        )
}

/// Something an agent would load from, which needs your yes first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    place: Place,
    /// The folder the question names.
    folder: PathBuf,
    /// Outside Git, the agents' files the folder holds, which are why it needs a yes.
    files: Vec<String>,
}

impl Subject {
    /// The one folder `folder`, a path without links.
    fn plain(folder: PathBuf) -> Self {
        Self {
            place: Place::Folder(folder.clone()),
            folder,
            files: Vec::new(),
        }
    }

    /// Everything in `folder`, a path without links.
    fn everything(folder: PathBuf) -> Self {
        Self {
            place: Place::Everything(folder.clone()),
            folder,
            files: Vec::new(),
        }
    }

    /// Whether it is everything in its folder, now and later.
    pub fn is_everything(&self) -> bool {
        matches!(self.place, Place::Everything(_))
    }

    /// Whether it is in `folder`: by its own folder, or by its repository's Git folder, since a
    /// repository's yes covers its worktrees wherever they are.
    fn is_in(&self, folder: &Path) -> bool {
        self.folder.starts_with(folder)
            || matches!(&self.place, Place::Repository(git) if git.starts_with(folder))
    }

    /// The folders trusted whole that it is in, besides itself.
    fn covering(&self, yeses: &Yeses) -> Vec<PathBuf> {
        yeses
            .places()
            .filter(|(place, folder)| {
                matches!(place, Place::Everything(_)) && *place != self.place && self.is_in(folder)
            })
            .map(|(_, folder)| folder.to_path_buf())
            .collect()
    }

    /// Whether you said yes to it, or to everything in a folder it is in.
    fn is_trusted(&self, yeses: &Yeses) -> bool {
        yeses.hold(&self.place) || !self.covering(yeses).is_empty()
    }

    /// The question, up to where the answer goes.
    fn question(&self) -> String {
        if self.is_everything() {
            return format!(
                "Do you trust everything in {}? Every project in it, and any added later, can run \
                 commands as you through its files, hooks and plugins. A yes covers them all for \
                 every agent TJ starts. [y/N] ",
                self.folder.display()
            );
        }
        let why = match (&self.place, self.files.as_slice()) {
            (Place::Repository(_), _) => {
                "Its files, hooks and plugins can run commands as you. A yes covers its worktrees"
                    .to_owned()
            }
            (_, []) => {
                "Its files, hooks and plugins can run commands as you. A yes covers this folder"
                    .to_owned()
            }
            (_, files) => format!(
                "Agents load its {} by themselves, which can run commands as you. A yes covers \
                 this folder",
                files.join(", ")
            ),
        };
        format!(
            "Do you trust {}? {why} for every agent TJ starts. [y/N] ",
            self.folder.display()
        )
    }
}

impl Display for Subject {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if self.is_everything() {
            f.write_str("everything in ")?;
        }
        write!(f, "{}", self.folder.display())
    }
}

/// How a folder named to `tj trust` stands.
#[derive(Debug)]
pub struct Standing {
    /// The folders trusted whole whose yes covers it, besides any this asks about.
    pub covering: Vec<PathBuf>,
    /// What to ask about.
    pub subjects: Vec<Subject>,
}

/// What came of asking for the folder that holds the user's projects.
#[derive(Debug, Default)]
pub struct Offer {
    /// The folder now trusted with everything in it.
    pub trusted: Option<PathBuf>,
    /// What a start there also needs, and the user didn't say yes to.
    pub refused: Vec<Subject>,
}

/// Which folders you trust.
#[derive(Debug, Clone)]
pub struct Trust {
    answers: Answers,
    /// Your home folder, by its path without links. Its own files are yours.
    home: Option<PathBuf>,
    /// What any agent loads from a folder by itself.
    files: Vec<String>,
}

/// The yeses an agent needs to start in a folder, given or not.
#[derive(Default)]
struct Needed {
    /// The folder's own, when it is in a repository or holds an agent's files.
    own: Option<Subject>,
    /// Those of the folders above it that hold an agent's files, nearest first.
    above: Vec<Subject>,
}

/// Every path that contributes to a trust decision, even parents with no agent files yet.
#[derive(Debug)]
pub struct ResolvedFolder {
    pub(super) given: PathBuf,
    pub(super) destination: PathBuf,
    parents: Vec<PathBuf>,
}

impl ResolvedFolder {
    pub(super) fn new(folder: &Path) -> Result<Self, CheckError> {
        if !is_plain(folder) {
            return Err(CheckError::Path(folder.to_path_buf()));
        }
        let leads = dunce::canonicalize(folder).map_err(|source| CheckError::Folder {
            folder: folder.to_path_buf(),
            source,
        })?;
        let parents = folder
            .ancestors()
            .skip(1)
            .chain(leads.ancestors().skip(1))
            .map(|parent| dunce::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf()))
            .collect();
        Ok(Self {
            given: folder.to_path_buf(),
            destination: leads,
            parents,
        })
    }

    pub(super) fn still_current(&self) -> Result<bool, CheckError> {
        Ok(self.same_as(&Self::new(&self.given)?))
    }

    pub(super) fn same_as(&self, other: &Self) -> bool {
        self.given.as_os_str() == other.given.as_os_str()
            && self.destination == other.destination
            && self.parents == other.parents
    }
}

impl Trust {
    /// The answers in TJ's state folder `state`, for the user whose home folder is `home` and
    /// agents that load `files` by themselves.
    pub fn new(
        state: &Path,
        home: Option<&Path>,
        files: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            answers: Answers::new(state),
            home: home.map(|home| dunce::canonicalize(home).unwrap_or_else(|_| home.to_path_buf())),
            files: files.into_iter().map(Into::into).collect(),
        }
    }

    /// Let an agent start in `folder`: ask on the terminal for each yes it still needs, and
    /// record it. Refused after any other answer, where no one can be asked, and once `stop` is
    /// set. Check the folder returned again with [`Trust::still_admits`] before starting there.
    pub fn admit(&self, folder: &Path, stop: &AtomicBool) -> Result<ResolvedFolder, AdmitError> {
        self.admit_after(&[], folder, stop)
    }

    /// As [`Trust::admit`], where the user has just refused `refused`: a folder that needs one of
    /// those is refused without asking anything.
    pub fn admit_after(
        &self,
        refused: &[Subject],
        folder: &Path,
        stop: &AtomicBool,
    ) -> Result<ResolvedFolder, AdmitError> {
        let resolved = ResolvedFolder::new(folder)?;
        let mut missing = self.missing(&resolved)?;
        // One already refused comes first, so no other is asked about in vain.
        missing.sort_by_key(|subject| !refused.contains(subject));
        for subject in missing {
            if refused.contains(&subject) || subject.ask(stop) != Some(true) {
                return Err(AdmitError::Untrusted(UntrustedError {
                    folder: folder.to_path_buf(),
                    untrusted: subject.folder,
                }));
            }
            // The answer is about what the question named, not what the path leads to by now.
            if !resolved.still_current()? {
                return Err(CheckError::Changed(folder.to_path_buf()).into());
            }
            self.record(&subject)?;
        }
        self.still_admits(&resolved)?;
        Ok(resolved)
    }

    /// Refuse a folder that no longer leads where it did when it was admitted, or that has come
    /// to need another yes since.
    pub fn still_admits(&self, folder: &ResolvedFolder) -> Result<(), AdmitError> {
        if !folder.still_current()? {
            return Err(CheckError::Changed(folder.given.clone()).into());
        }
        self.require_resolved(folder)
    }

    /// Refuse a folder that needs a yes without asking for it, as where an agent would answer.
    pub fn admit_unasked(&self, folder: &Path) -> Result<ResolvedFolder, AdmitError> {
        let resolved = ResolvedFolder::new(folder)?;
        self.require_resolved(&resolved)?;
        Ok(resolved)
    }

    /// Refuse instead of asking through an application's protocol pipes.
    pub(crate) fn require(&self, folder: &Path) -> Result<PathBuf, AdmitError> {
        Ok(self.admit_unasked(folder)?.destination)
    }

    /// Check the same paths the app will remember for the conversation.
    pub(super) fn require_resolved(&self, folder: &ResolvedFolder) -> Result<(), AdmitError> {
        if let Some(subject) = self.missing(folder)?.into_iter().next() {
            return Err(AdmitError::Untrusted(UntrustedError {
                folder: folder.given.clone(),
                untrusted: subject.folder,
            }));
        }
        Ok(())
    }

    /// Whether every yes an agent needs to start in `folder` is recorded.
    pub fn covers(&self, folder: &Path) -> Result<bool, CheckError> {
        Ok(self.missing(&ResolvedFolder::new(folder)?)?.is_empty())
    }

    /// How `folder`, a full path, stands for `tj trust`. It asks about the folder's own yes,
    /// recorded or not, unless one for everything in a folder makes it needless, those above it
    /// that are missing, and any recorded one whose question named the folder, even when the
    /// folder or what needed the yes is gone.
    pub fn standing(&self, folder: &Path) -> Result<Standing, CheckError> {
        let (settled, Needed { own, above }) = self.found(folder)?;
        let yeses = self.yeses()?;
        let covering = match &own {
            Some(own) => own.covering(&yeses),
            None => Subject::plain(settled.clone()).covering(&yeses),
        };
        let mut subjects: Vec<Subject> = own
            .into_iter()
            .filter(|own| covering.is_empty() || yeses.hold(&own.place))
            .chain(above.into_iter().filter(|above| !above.is_trusted(&yeses)))
            .collect();
        for (place, named) in yeses.places() {
            if named == settled
                && !matches!(place, Place::Everything(_))
                && subjects.iter().all(|subject| subject.place != place)
            {
                subjects.push(Subject {
                    place,
                    ..Subject::plain(settled.clone())
                });
            }
        }
        Ok(Standing { covering, subjects })
    }

    /// How everything in `folder`, a full path, stands for `tj trust --all`. It asks about that
    /// first, unless another such yes makes it needless, then about what else a start there needs,
    /// which is above the folder. Once recorded it is asked about even when the folder is gone.
    pub fn standing_of_all(&self, folder: &Path) -> Result<Standing, CheckError> {
        let (settled, Needed { own, above }) = self.found(folder)?;
        let yeses = self.yeses()?;
        let all = Subject::everything(settled);
        let recorded = yeses.hold(&all.place);
        if !recorded {
            let found = fs::metadata(&all.folder).map_err(|source| CheckError::Folder {
                folder: all.folder.clone(),
                source,
            })?;
            if !found.is_dir() {
                return Err(CheckError::NotFolder(all.folder));
            }
        }
        let covering = all.covering(&yeses);
        let above: Vec<Subject> = own
            .into_iter()
            .chain(above)
            .filter(|above| !above.is_in(&all.folder) && !above.is_trusted(&yeses))
            .collect();
        let subjects = (recorded || covering.is_empty())
            .then_some(all)
            .into_iter()
            .chain(above)
            .collect();
        Ok(Standing { covering, subjects })
    }

    /// The folders trusted whole whose yes covers `subject`, besides its own.
    pub fn covering(&self, subject: &Subject) -> Result<Vec<PathBuf>, CheckError> {
        Ok(subject.covering(&self.yeses()?))
    }

    /// What you said yes to in `subject`'s folder, besides `subject` itself.
    pub fn inside(&self, subject: &Subject) -> Result<Vec<Subject>, CheckError> {
        let yeses = self.yeses()?;
        let recorded = yeses.places().map(|(place, folder)| Subject {
            place,
            ..Subject::plain(folder.to_path_buf())
        });
        Ok(recorded
            .filter(|other| other.place != subject.place && other.is_in(&subject.folder))
            .collect())
    }

    /// `folder` as its links lead, and the yeses an agent needs to start there, none once it is
    /// gone.
    fn found(&self, folder: &Path) -> Result<(PathBuf, Needed), CheckError> {
        let settled = settled(folder);
        let given = if is_plain(folder) {
            folder
        } else {
            settled.as_path()
        };
        let needed = match ResolvedFolder::new(given) {
            Err(CheckError::Folder { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Needed::default()
            }
            resolved => self.needed(&resolved?),
        };
        Ok((settled, needed))
    }

    /// While no folder is trusted whole, ask which one holds the user's projects, and record a yes
    /// for everything in it. Then ask about what else a start there needs. Enter, and nobody to
    /// ask, record nothing.
    pub fn offer(&self, stop: &AtomicBool) -> Result<Offer, AdmitError> {
        let whole = |(place, _)| matches!(place, Place::Everything(_));
        if self.yeses()?.places().any(whole) {
            return Ok(Offer::default());
        }
        while let Some(typed) = answer(OFFER, stop) {
            let typed = typed.trim();
            if typed.is_empty() {
                break;
            }
            let found = self
                .named(typed)
                .and_then(|folder| self.standing_of_all(&folder));
            let subjects = match found {
                Ok(standing) => standing.subjects,
                Err(
                    error @ (CheckError::Path(_)
                    | CheckError::Folder { .. }
                    | CheckError::NotFolder(_)),
                ) => {
                    eprintln!("{}", error.display_full().to_string().for_terminal());
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            let mut offer = Offer::default();
            for subject in subjects {
                // Naming the folder is the yes for everything in it.
                if subject.is_everything() {
                    self.record(&subject)?;
                    offer.trusted = Some(subject.folder);
                } else if subject.ask(stop) == Some(true) {
                    self.record(&subject)?;
                } else {
                    offer.refused.push(subject);
                }
            }
            return Ok(offer);
        }
        Ok(Offer::default())
    }

    /// The folder a person typed as `text`, where `~` is their home folder, as in a shell.
    fn named(&self, text: &str) -> Result<PathBuf, CheckError> {
        let typed = Path::new(text);
        let folder = match (typed.strip_prefix("~"), &self.home) {
            (Ok(rest), Some(home)) => home.join(rest),
            _ => typed.to_path_buf(),
        };
        path::absolute(&folder).map_err(|source| CheckError::Folder { folder, source })
    }

    /// Record your yes for `subject`.
    pub fn record(&self, subject: &Subject) -> Result<(), RecordError> {
        self.answers
            .record(&subject.place, &subject.folder, Utc::now())
    }

    /// Take back your yes for `subject`, if there is one. Open conversations go on.
    pub fn forget(&self, subject: &Subject) -> Result<(), RecordError> {
        self.answers.forget(&subject.place)
    }

    /// The yeses recorded now.
    fn yeses(&self) -> Result<Yeses, CheckError> {
        Ok(self.answers.read()?)
    }

    /// The yeses an agent needs to start in `folder` that aren't recorded.
    fn missing(&self, folder: &ResolvedFolder) -> Result<Vec<Subject>, CheckError> {
        let Needed { own, above } = self.needed(folder);
        let yeses = self.yeses()?;
        Ok(own
            .into_iter()
            .chain(above)
            .filter(|subject| !subject.is_trusted(&yeses))
            .collect())
    }

    /// The yeses an agent needs to start in `folder`: its own, and those of the folders above it,
    /// both as the path is given and as its links lead, whose files agents load too.
    fn needed(&self, folder: &ResolvedFolder) -> Needed {
        let own = self.subject(&folder.destination);
        let mut above: Vec<Subject> = Vec::new();
        // Git reads the settings and hooks of a checkout from its top folder, and a yes for a
        // folder inside an unclaimed one says nothing of that.
        let unclaimed = self
            .checkout(&folder.destination)
            .and_then(|(root, checkout)| {
                (checkout == Checkout::Unclaimed).then(|| root.to_path_buf())
            });
        for parent in &folder.parents {
            if self.held(parent).is_empty() && unclaimed.as_ref() != Some(parent) {
                continue;
            }
            if let Some(subject) = self.subject(parent)
                && own
                    .iter()
                    .chain(&above)
                    .all(|known| known.place != subject.place)
            {
                above.push(subject);
            }
        }
        Needed { own, above }
    }

    /// What needs a yes before an agent loads what `folder`, a path without links, holds: its
    /// repository, or outside Git the folder itself when it holds an agent's files. Your home
    /// folder needs none.
    fn subject(&self, folder: &Path) -> Option<Subject> {
        if self.home.as_deref() == Some(folder) {
            return None;
        }
        if let Some((place, root)) = self.repository(folder) {
            return Some(Subject {
                place,
                folder: root,
                files: Vec::new(),
            });
        }
        let files = self.held(folder);
        (!files.is_empty()).then(|| Subject {
            files,
            ..Subject::plain(folder.to_path_buf())
        })
    }

    /// Where the yes of the repository that `folder` is in is recorded, and the folder it
    /// covers. `None` outside Git, and below a repository that holds your home folder, which
    /// would otherwise answer for everything of yours.
    ///
    /// No repository vouches for an unclaimed checkout, and a `.git` can be put in a folder
    /// after your yes for that folder alone, so each folder in one needs a yes of its own.
    fn repository(&self, folder: &Path) -> Option<(Place, PathBuf)> {
        let (root, checkout) = self.checkout(folder)?;
        Some(match checkout {
            Checkout::Repository(git) => (Place::Repository(git), root.to_path_buf()),
            Checkout::Unclaimed => (Place::Folder(folder.to_path_buf()), folder.to_path_buf()),
        })
    }

    /// The checkout `folder` is in, with its top folder, as [`Trust::repository`] counts one.
    fn checkout<'a>(&self, folder: &'a Path) -> Option<(&'a Path, Checkout)> {
        let (root, checkout) = folder
            .ancestors()
            .find_map(|root| Checkout::read(root).map(|checkout| (root, checkout)))?;
        let holds_home = self
            .home
            .as_deref()
            .is_some_and(|home| home.starts_with(root));
        (root == folder || !holds_home).then_some((root, checkout))
    }

    /// The agents' files that `folder` holds.
    fn held(&self, folder: &Path) -> Vec<String> {
        self.files
            .iter()
            .filter(|name| fs::symlink_metadata(folder.join(name)).is_ok())
            .cloned()
            .collect()
    }
}

/// Whether `folder` is a full path that names no folder by `.` or `..`, which would lead
/// elsewhere than it reads once a link comes before it.
fn is_plain(folder: &Path) -> bool {
    let text = folder.as_os_str().as_encoded_bytes();
    let mut names = text.split(|&byte| path::is_separator(char::from(byte)));
    folder.is_absolute() && names.all(|name| !matches!(name, b"." | b".."))
}

/// `folder` as its links lead, as far as it exists.
fn settled(folder: &Path) -> PathBuf {
    let found = folder.ancestors().find_map(|above| {
        let leads = dunce::canonicalize(above).ok()?;
        let gone = folder.strip_prefix(above).ok()?;
        // Joining nothing would end the path in a separator.
        Some(if gone.as_os_str().is_empty() {
            leads
        } else {
            leads.join(gone)
        })
    });
    found.unwrap_or_else(|| folder.to_path_buf())
}

/// How often a question waiting for an answer checks whether it should stop.
const STOP_POLL: Duration = Duration::from_millis(100);

/// What [`Trust::offer`] asks.
const OFFER: &str = "Which folder holds your projects? TJ will trust everything in it, now and \
                     later, so all of it can run commands as you. Press Enter to skip: ";

impl Subject {
    /// Ask on the terminal: `None` when standard input isn't one, the answer can't be read, or
    /// `stop` is set while it waits.
    pub fn ask(&self, stop: &AtomicBool) -> Option<bool> {
        let answer = answer(&self.question(), stop)?;
        Some(matches!(answer.trim(), "y" | "Y" | "yes" | "Yes" | "YES"))
    }
}

/// The line typed on the terminal in answer to `question`: `None` when standard input isn't one,
/// it can't be read, or `stop` is set while it waits.
fn answer(question: &str, stop: &AtomicBool) -> Option<String> {
    if !io::stdin().is_terminal() {
        return None;
    }
    let mut terminal = io::stderr().lock();
    write!(terminal, "{}", question.for_terminal()).ok()?;
    terminal.flush().ok()?;
    // A read can't be interrupted, so a thread of its own does it. When this process ends
    // instead, the thread ends with it.
    let (line, answers) = mpsc::channel();
    std::thread::spawn(move || {
        let mut answer = String::new();
        if io::stdin()
            .lock()
            .read_line(&mut answer)
            .is_ok_and(|read| read > 0)
        {
            let _ = line.send(answer);
        }
    });
    loop {
        match answers.recv_timeout(STOP_POLL) {
            Ok(answer) => return Some(answer),
            Err(RecvTimeoutError::Timeout) if !stop.load(Ordering::SeqCst) => {}
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{process::Command, slice::from_ref};

    use tempfile::TempDir;

    use super::*;

    static NEVER: AtomicBool = AtomicBool::new(false);

    /// An agent's file no real folder above the scratch ones holds.
    const RULES: &str = "SCRATCH-AGENT.md";

    /// A scratch machine: a home folder, TJ's state folder, and room for projects beside them.
    struct Machine {
        _root: TempDir,
        root: PathBuf,
        trust: Trust,
    }

    impl Machine {
        fn new() -> Self {
            let scratch = tempfile::tempdir().unwrap();
            let root = dunce::canonicalize(scratch.path()).unwrap();
            let home = root.join("home");
            fs::create_dir(&home).unwrap();
            let trust = Trust::new(&root.join("state"), Some(&home), [RULES]);
            Self {
                _root: scratch,
                root,
                trust,
            }
        }

        /// The folder `name`, made.
        fn folder(&self, name: &str) -> PathBuf {
            let folder = self.root.join(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        }

        /// Put an agent's file in the folder `name`, which is made.
        fn load(&self, name: &str) -> PathBuf {
            let folder = self.folder(name);
            fs::write(folder.join(RULES), "").unwrap();
            folder
        }

        /// A repository with one commit in the folder `name`.
        fn repository(&self, name: &str) -> PathBuf {
            let folder = self.folder(name);
            git(&folder, &["init", "--quiet"]);
            git(
                &folder,
                &["commit", "--quiet", "--allow-empty", "-m", "Start"],
            );
            folder
        }

        /// The folders whose yes a start in `folder` still needs.
        fn missing(&self, folder: &Path) -> Vec<PathBuf> {
            let missing = self
                .trust
                .missing(&ResolvedFolder::new(folder).unwrap())
                .unwrap();
            missing.into_iter().map(|subject| subject.folder).collect()
        }

        /// Say yes to everything `tj trust` asks about for `folder`.
        fn say_yes(&self, folder: &Path) {
            for subject in self.trust.standing(folder).unwrap().subjects {
                self.trust.record(&subject).unwrap();
            }
        }

        /// Say no to everything `tj trust` asks about for `folder`, and which folders it named.
        fn say_no(&self, folder: &Path) -> Vec<PathBuf> {
            let subjects = self.trust.standing(folder).unwrap().subjects;
            for subject in &subjects {
                self.trust.forget(subject).unwrap();
            }
            subjects.into_iter().map(|subject| subject.folder).collect()
        }

        /// Say yes to everything in `folder`, and to nothing else `tj trust --all` asks about,
        /// which this returns.
        fn say_yes_to_all(&self, folder: &Path) -> Vec<PathBuf> {
            let mut subjects = self.trust.standing_of_all(folder).unwrap().subjects;
            let all = subjects.remove(0);
            assert!(all.is_everything());
            self.trust.record(&all).unwrap();
            subjects.into_iter().map(|subject| subject.folder).collect()
        }

        /// What `tj trust` says covers `folder` already, and what it asks about.
        fn standing(&self, folder: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
            let Standing { covering, subjects } = self.trust.standing(folder).unwrap();
            let asked = subjects.into_iter().map(|subject| subject.folder);
            (covering, asked.collect())
        }
    }

    fn git(folder: &Path, arguments: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=TJ", "-c", "user.email=tj@example.com"])
            .args(arguments)
            .current_dir(folder)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    const NOTHING: [PathBuf; 0] = [];

    #[test]
    fn a_repository_is_asked_about_once_for_its_subfolders_and_worktrees() {
        let machine = Machine::new();
        let project = machine.repository("work/project");
        let inside = machine.load("work/project/src");
        git(&project, &["worktree", "add", "--quiet", "../linked"]);
        let linked = machine.root.join("work/linked");
        assert_eq!(machine.missing(&inside), from_ref(&project));
        assert_eq!(machine.missing(&linked), from_ref(&linked));

        machine.say_yes(&inside);

        for folder in [&project, &inside, &linked] {
            assert_eq!(machine.missing(folder), NOTHING, "{}", folder.display());
        }
    }

    #[test]
    fn a_repository_inside_a_trusted_one_needs_its_own_yes() {
        let machine = Machine::new();
        let outer = machine.repository("outer");
        machine.say_yes(&outer);
        let inner = machine.repository("outer/vendor/inner");

        assert_eq!(machine.missing(&inner), [inner]);
    }

    #[test]
    fn a_folder_outside_git_is_asked_about_once_it_holds_an_agent_s_file() {
        let machine = Machine::new();
        let plain = machine.folder("plain");
        assert_eq!(machine.missing(&plain), NOTHING);

        machine.load("plain");

        assert_eq!(machine.missing(&plain), from_ref(&plain));
        machine.say_yes(&plain);
        assert_eq!(machine.missing(&plain), NOTHING);
        // The yes is that folder's own.
        let below = machine.load("plain/below");
        assert_eq!(machine.missing(&below), [below]);
    }

    #[test]
    fn a_folder_above_is_asked_about_only_when_it_holds_an_agent_s_file() {
        let machine = Machine::new();
        let project = machine.repository("shared/project");
        git(
            &project,
            &["worktree", "add", "--quiet", "../../other/linked"],
        );
        machine.say_yes(&project);
        assert_eq!(machine.missing(&project), NOTHING);

        let shared = machine.load("shared");
        let other = machine.load("other");

        assert_eq!(machine.missing(&project), [shared]);
        assert_eq!(machine.missing(&other.join("linked")), [other]);
    }

    #[test]
    fn your_home_folder_is_never_asked_about_and_what_is_above_it_is() {
        let machine = Machine::new();
        let home = machine.load("home");
        let project = machine.repository("home/project");
        assert_eq!(machine.missing(&home), NOTHING);
        assert_eq!(machine.missing(&project), from_ref(&project));
        machine.say_yes(&project);
        assert_eq!(machine.missing(&project), NOTHING);

        let root = machine.load("");

        for folder in [&home, &project] {
            assert_eq!(machine.missing(folder), from_ref(&root));
        }
    }

    #[test]
    fn a_repository_that_holds_your_home_folder_answers_for_none_below_it() {
        let machine = Machine::new();
        let home = machine.repository("home");
        let downloads = machine.folder("home/downloads");
        assert_eq!(machine.missing(&home), NOTHING);
        assert_eq!(machine.missing(&downloads), NOTHING);

        machine.load("home/downloads");

        assert_eq!(machine.missing(&downloads), from_ref(&downloads));
        machine.say_yes(&downloads);
        let below = machine.load("home/downloads/unpacked");
        assert_eq!(machine.missing(&below), [below]);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_checked_where_it_is_and_where_it_leads() {
        let machine = Machine::new();
        let project = machine.repository("real/project");
        let (real, links) = (machine.load("real"), machine.load("links"));
        let linked = links.join("project");
        std::os::unix::fs::symlink(&project, &linked).unwrap();

        assert_eq!(machine.missing(&linked), [project, links, real]);

        machine.say_yes(&linked);

        assert_eq!(machine.missing(&linked), NOTHING);
    }

    #[test]
    fn a_path_that_may_lead_elsewhere_than_it_reads_is_refused() {
        let machine = Machine::new();
        let project = machine.folder("project");
        let above = project.join("..").join("project");
        let here = PathBuf::from(format!("{}/./project", machine.root.display()));
        for folder in [Path::new("project"), &above, &here] {
            let refused = machine.trust.covers(folder).unwrap_err();

            assert!(matches!(refused, CheckError::Path(_)), "{refused}");
        }
        assert!(machine.trust.covers(&project).unwrap());
    }

    #[test]
    fn a_yes_for_a_folder_never_grows_when_a_git_folder_appears_in_it() {
        let machine = Machine::new();
        let tools = machine.load("tools");
        let inner = machine.load("tools/inner");
        machine.say_yes(&tools);
        // Nothing vouches for this checkout: its Git folder names no folder as its own.
        let git = machine.repository("elsewhere").join(".git");
        fs::write(tools.join(".git"), format!("gitdir: {}", git.display())).unwrap();

        assert_eq!(machine.missing(&tools), NOTHING);
        assert_eq!(machine.missing(&inner), from_ref(&inner));

        machine.say_yes(&inner);
        assert_eq!(machine.missing(&inner), NOTHING);
        // The checkout's own settings and hooks still need theirs.
        machine.say_no(&tools);
        assert_eq!(machine.missing(&inner), [tools]);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_leads_elsewhere_after_its_check_is_refused() {
        let machine = Machine::new();
        let first = machine.repository("first");
        let second = machine.repository("second");
        machine.say_yes(&first);
        machine.say_yes(&second);
        let link = machine.root.join("link");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        let admitted = machine.trust.admit_unasked(&link).unwrap();
        machine.trust.still_admits(&admitted).unwrap();

        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&second, &link).unwrap();

        let refused = machine.trust.still_admits(&admitted).unwrap_err();
        assert!(
            matches!(refused, AdmitError::Check(CheckError::Changed(_))),
            "{refused}"
        );
    }

    #[test]
    fn a_no_takes_back_a_yes_even_when_what_needed_it_is_gone() {
        let machine = Machine::new();
        let tools = machine.load("tools");
        let project = machine.repository("project");
        machine.say_yes(&tools);
        machine.say_yes(&project);
        fs::remove_file(tools.join(RULES)).unwrap();
        fs::remove_dir_all(&project).unwrap();

        for folder in [&tools, &project] {
            assert_eq!(machine.say_no(folder), from_ref(folder));
            assert_eq!(machine.say_no(folder), NOTHING);
        }

        machine.load("tools");
        assert_eq!(machine.missing(&tools), [tools]);
        let again = machine.repository("project");
        assert_eq!(machine.missing(&again), [project]);
    }

    #[test]
    fn a_yes_for_a_whole_folder_covers_what_is_in_it_now_and_later_and_nothing_beside_it() {
        let machine = Machine::new();
        let work = machine.folder("work");
        assert_eq!(machine.say_yes_to_all(&work), NOTHING);

        let later = machine.repository("work/team/project");
        let nested = machine.repository("work/team/project/vendor/inner");
        let plain = machine.load("work/tools");
        let unclaimed = machine.folder("work/unpacked");
        let git_folder = later.join(".git");
        fs::write(
            unclaimed.join(".git"),
            format!("gitdir: {}", git_folder.display()),
        )
        .unwrap();
        git(&later, &["worktree", "add", "--quiet", "../../../linked"]);
        let linked = machine.root.join("linked");
        for folder in [&work, &later, &nested, &plain, &unclaimed, &linked] {
            assert_eq!(machine.missing(folder), NOTHING, "{}", folder.display());
        }

        let outside = machine.repository("other/project");
        let sibling = machine.repository("work-other");
        for folder in [outside, sibling] {
            assert_eq!(machine.missing(&folder), from_ref(&folder));
        }
    }

    #[test]
    fn a_checkout_outside_that_only_says_it_is_of_a_covered_repository_gets_no_yes() {
        let machine = Machine::new();
        let project = machine.repository("work/project");
        machine.say_yes_to_all(&machine.root.join("work"));
        let forged = machine.folder("download");
        fs::write(
            forged.join(".git"),
            format!("gitdir: {}", project.join(".git").display()),
        )
        .unwrap();

        assert_eq!(machine.missing(&forged), from_ref(&forged));
    }

    #[cfg(unix)]
    #[test]
    fn a_whole_folder_is_trusted_where_its_link_leads_and_a_link_in_it_leads_out_of_the_yes() {
        let machine = Machine::new();
        let project = machine.repository("real/project");
        let link = machine.root.join("link");
        std::os::unix::fs::symlink(machine.root.join("real"), &link).unwrap();
        machine.say_yes_to_all(&link);
        for folder in [&project, &link.join("project")] {
            assert_eq!(machine.missing(folder), NOTHING, "{}", folder.display());
        }

        let outside = machine.repository("outside");
        let out = machine.root.join("real/out");
        std::os::unix::fs::symlink(&outside, &out).unwrap();
        assert_eq!(machine.missing(&out), from_ref(&outside));

        // The yes was for the folder the link led to, so it doesn't follow the link elsewhere.
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert_eq!(machine.missing(&link), [outside]);
    }

    #[test]
    fn trusting_a_whole_folder_asks_too_about_what_above_it_a_start_there_needs() {
        let machine = Machine::new();
        let above = machine.load("above");
        let work = machine.load("above/work");
        let project = machine.repository("above/work/project");

        assert_eq!(machine.say_yes_to_all(&work), from_ref(&above));

        assert_eq!(machine.missing(&project), from_ref(&above));
        machine.say_yes(&above);
        assert_eq!(machine.missing(&project), NOTHING);
        // A repository around the folder has hooks and settings of its own.
        let around = machine.repository("around");
        let part = machine.folder("around/part");
        assert_eq!(machine.say_yes_to_all(&part), from_ref(&around));
        assert_eq!(machine.missing(&part), [around]);
    }

    #[test]
    fn trusting_all_of_your_home_folder_covers_every_project_there() {
        let machine = Machine::new();
        let home = machine.load("home");
        assert_eq!(machine.say_yes_to_all(&home), NOTHING);

        let project = machine.repository("home/code/project");
        let downloads = machine.load("home/downloads");

        for folder in [&home, &project, &downloads] {
            assert_eq!(machine.missing(folder), NOTHING, "{}", folder.display());
        }
        let outside = machine.repository("outside");
        assert_eq!(machine.missing(&outside), from_ref(&outside));
    }

    #[test]
    fn a_yes_for_a_whole_folder_is_named_where_it_covers_and_a_folder_s_own_yes_stays_apart() {
        let machine = Machine::new();
        let work = machine.folder("work");
        let own = machine.repository("work/own");
        machine.say_yes(&own);
        machine.say_yes_to_all(&work);
        let covered = machine.repository("work/covered");
        let plain = machine.folder("work/plain");

        for folder in [&work, &covered, &plain, &work.join("gone")] {
            assert_eq!(machine.standing(folder), (vec![work.clone()], vec![]));
        }
        assert_eq!(
            machine.standing(&own),
            (vec![work.clone()], vec![own.clone()])
        );
        // Another yes for all of it would change nothing.
        let inner = machine.trust.standing_of_all(&covered).unwrap();
        assert_eq!(
            (inner.covering, inner.subjects),
            (vec![work.clone()], vec![])
        );

        let all = Subject::everything(work.clone());
        let kept = machine.trust.inside(&all).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].folder, own);
        machine.trust.forget(&all).unwrap();

        assert_eq!(machine.missing(&own), NOTHING);
        assert_eq!(machine.missing(&covered), [covered]);
    }

    #[test]
    fn a_yes_for_a_whole_folder_can_be_taken_back_once_the_folder_is_gone() {
        let machine = Machine::new();
        let work = machine.folder("work");
        machine.say_yes_to_all(&work);
        fs::remove_dir(&work).unwrap();

        let subjects = machine.trust.standing_of_all(&work).unwrap().subjects;
        assert_eq!(subjects, [Subject::everything(work.clone())]);
        machine.trust.forget(&subjects[0]).unwrap();

        let project = machine.repository("work/project");
        assert_eq!(machine.missing(&project), [project]);
    }

    #[test]
    fn only_a_folder_that_is_there_can_be_trusted_whole() {
        let machine = Machine::new();
        let file = machine.root.join("file");
        fs::write(&file, "").unwrap();

        let gone = machine.trust.standing_of_all(&machine.root.join("gone"));
        assert!(matches!(gone, Err(CheckError::Folder { .. })), "{gone:?}");
        let file = machine.trust.standing_of_all(&file);
        assert!(matches!(file, Err(CheckError::NotFolder(_))), "{file:?}");
    }

    #[test]
    fn a_typed_tilde_is_the_home_folder() {
        let machine = Machine::new();
        let home = machine.root.join("home");
        let named = |text| machine.trust.named(text).unwrap();

        assert_eq!(named("~"), home);
        assert_eq!(named("~/my work"), home.join("my work"));
        assert_eq!(named("~other"), path::absolute("~other").unwrap());
    }

    #[test]
    fn a_start_with_no_one_to_ask_says_how_to_trust_the_folder() {
        let machine = Machine::new();
        let project = machine.repository("my project");
        // The question is for the user's terminal, which a test run may have.
        if io::stdin().is_terminal() {
            return;
        }

        let refused = machine.trust.admit(&project, &NEVER).unwrap_err();

        let folder = project.display();
        let quote = if cfg!(windows) { '"' } else { '\'' };
        assert_eq!(
            refused.to_string(),
            format!(
                "TJ hasn't started this conversation: you haven't trusted {folder}.\n\
                 Its plugins can run commands as you. To trust it, run in a terminal: \
                 tj trust {quote}{folder}{quote}\n\
                 To trust everything in a folder, now and later: tj trust --all <folder>"
            )
        );
        assert_eq!(machine.missing(&project), [project]);
    }
}
