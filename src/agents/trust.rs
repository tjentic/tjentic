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
use thiserror::Error;

use self::{
    answers::{Answers, Place, ReadError, RecordError, Yeses},
    repository::{Checkout, own_main_folder},
};
use crate::{escape::StrExt as _, folders::PathExt as _};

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

/// You haven't trusted what an agent would load where it would start: this is the first thing
/// there that lacks a yes, a folder, its repository or a folder above it.
#[derive(Debug, Error)]
#[error(
    "TJ hasn't started this conversation: you haven't trusted {untrusted}.\nIts plugins can run commands as you. {remedy}"
)]
pub struct UntrustedError {
    /// The name of what lacks the yes, as a message shows it.
    pub untrusted: String,
    /// How to say yes, which says so where a command's yes covers more than the start needs.
    pub remedy: String,
}

/// How to answer for `folder`, to follow "in a terminal". Its name may be anyone's, so where no
/// quoting makes it plain text to every shell of the system, the person goes there instead.
fn advice(folder: &Path) -> String {
    folder.to_str().and_then(str::shared_word).map_or_else(
        || format!(" opened in {}: tj trust .", folder.visible()),
        |word| format!(": tj trust {word}"),
    )
}

/// What one question is about, and one yes for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    place: Place,
    /// Outside Git, the agents' files the folder holds, which are why it needs a yes.
    files: Vec<String>,
}

impl From<Place> for Subject {
    fn from(place: Place) -> Self {
        Self {
            place,
            files: Vec::new(),
        }
    }
}

impl Subject {
    /// Every project on this computer, now and later.
    pub fn computer() -> Self {
        Place::Computer.into()
    }

    /// How to say yes to it, or to take that yes back, to follow "in a terminal".
    pub fn advice(&self) -> String {
        self.place
            .folder()
            .map_or_else(|| ": tj trust".to_owned(), advice)
    }

    /// The question, up to where the answer goes.
    fn question(&self) -> String {
        let why = match (&self.place, self.files.as_slice()) {
            (Place::Computer, _) => {
                return format!(
                    "Do you trust {self}? Any project here now, and any you download or clone \
                     later, can then run commands as you through its files, hooks and plugins. A \
                     yes covers them all for every agent TJ starts. [y/N] "
                );
            }
            (Place::Everything(_), _) => {
                return format!(
                    "Do you trust {self}? Any project there now, and any added later, can then run \
                     commands as you through its files, hooks and plugins. A yes covers them all \
                     for every agent TJ starts. [y/N] "
                );
            }
            (Place::Repository { .. }, _) => {
                "Its files, hooks and plugins can run commands as you. A yes covers its worktrees"
                    .to_owned()
            }
            (Place::Folder(_), []) => {
                "Its files, hooks and plugins can run commands as you. A yes covers this folder"
                    .to_owned()
            }
            (Place::Folder(_), files) => format!(
                "Agents load its {} by themselves, which can run commands as you. A yes covers \
                 this folder",
                files.join(", ")
            ),
        };
        format!(
            "Do you trust {self}? {why} for every agent TJ starts. To trust every project \
             instead, run tj trust. [y/N] "
        )
    }
}

impl Display for Subject {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match &self.place {
            Place::Computer => f.write_str("every project on this computer"),
            Place::Everything(folder) => write!(f, "everything in {}", folder.visible()),
            Place::Repository { folder, .. } | Place::Folder(folder) => {
                f.write_str(&folder.visible())
            }
        }
    }
}

/// How a folder named to `tj trust` stands.
#[derive(Debug)]
pub struct Standing {
    /// The wider yeses that cover it.
    pub covering: Vec<Subject>,
    /// Whether a yes named the folder, so that there is one to take back.
    pub recorded: bool,
    /// The repository the folder is a worktree of, when its other worktrees have no yes, since one
    /// for everything in the folder gives them none.
    pub repository: Option<Subject>,
    /// What to ask about: everything in the folder, unless a wider yes makes that needless, then
    /// what above it a start there needs.
    pub subjects: Vec<Subject>,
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

impl Needed {
    fn into_iter(self) -> impl Iterator<Item = Subject> {
        self.own.into_iter().chain(self.above)
    }

    /// The yeses, besides that for `all`, everything in the folder these are for, that cover it or
    /// give its own.
    fn holding(&self, all: &Place, yeses: &Yeses) -> Vec<Subject> {
        let gives_own = |yes: &Place| {
            let own = self.own.as_ref().map(|own| &own.place);
            own.is_some_and(|own| yes.is_same(own) || yes.covers(own))
        };
        yeses
            .iter()
            .filter(|yes| !yes.is_same(all) && (yes.covers(all) || gives_own(yes)))
            .cloned()
            .map(Subject::from)
            .collect()
    }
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
        let resolved = ResolvedFolder::new(folder)?;
        for subject in self.missing(&resolved)? {
            if subject.ask(stop) != Some(true) {
                return Err(AdmitError::Untrusted(self.untrusted(&resolved, &subject)));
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
        match self.missing(folder)?.into_iter().next() {
            Some(subject) => Err(AdmitError::Untrusted(self.untrusted(folder, &subject))),
            None => Ok(()),
        }
    }

    /// The refusal of a start in `folder`, or `None` when nothing it needs lacks a yes.
    pub fn refusal(&self, folder: &Path) -> Result<Option<UntrustedError>, CheckError> {
        let folder = ResolvedFolder::new(folder)?;
        let missing = self.missing(&folder)?.into_iter().next();
        Ok(missing.map(|subject| self.untrusted(&folder, &subject)))
    }

    /// The refusal of a start in `folder` for lack of a yes for `subject`.
    fn untrusted(&self, folder: &ResolvedFolder, subject: &Subject) -> UntrustedError {
        let command = subject.advice();
        let mut ways = Vec::new();
        if let Place::Folder(one) = &subject.place {
            ways.push(format!(
                "To trust that folder alone, start tj claude or tj codex in {} in a terminal and \
                 answer yes.",
                folder.given.visible()
            ));
            if !self.is_too_wide(one) {
                ways.push(format!(
                    "To trust everything in {subject}, now and later, run in a terminal{command}"
                ));
            }
        } else {
            ways.push(format!(
                "To trust it and everything in it, run in a terminal{command}"
            ));
        }
        ways.push("To trust every project on this computer: tj trust".to_owned());
        UntrustedError {
            untrusted: subject.to_string(),
            remedy: ways.join("\n"),
        }
    }

    /// Whether every yes an agent needs to start in `folder` is recorded.
    pub fn covers(&self, folder: &Path) -> Result<bool, CheckError> {
        Ok(self.outstanding(folder)?.is_empty())
    }

    /// The yeses an agent still needs to start in `folder`, as a start there asks for them.
    pub fn outstanding(&self, folder: &Path) -> Result<Vec<Subject>, CheckError> {
        self.missing(&ResolvedFolder::new(folder)?)
    }

    /// Whether you said yes to all that an agent's own answer kept for `root` covers, so that it may
    /// be given one when it starts in `folder`, both paths without links. For a repository's main
    /// folder or bare Git folder that is the whole repository, and for any other folder everything
    /// in it. Your home folder needs no yes, so it has none.
    pub fn agreed(&self, folder: &Path, root: &Path) -> Result<bool, CheckError> {
        if self.home.as_deref() == Some(root) {
            return Ok(false);
        }
        let place = match (self.repository(folder), self.repository(root)) {
            (Some(Place::Repository { git, folder, .. }), _) if git == root => Place::Repository {
                // Not the one worktree, which a yes for its own folder alone would cover.
                checkout: git.clone(),
                git,
                folder,
            },
            // A repository's yes covers nothing else in a folder that holds your home folder.
            (_, Some(main @ Place::Repository { .. })) if !self.holds_home(root) => main,
            _ => Place::Everything(root.to_path_buf()),
        };
        Ok(self.yeses()?.trust(&place))
    }

    /// How `folder`, a full path, stands for `tj trust`. Once a yes named the folder, it is asked
    /// about even when the folder is gone.
    pub fn standing(&self, folder: &Path) -> Result<Standing, CheckError> {
        let (settled, needed) = self.found(folder)?;
        let yeses = self.yeses()?;
        let all = Place::Everything(settled.clone());
        let recorded = yeses.iter().any(|yes| all.takes_back(yes));
        if !recorded {
            let found = fs::metadata(&settled).map_err(|source| CheckError::Folder {
                folder: settled.clone(),
                source,
            })?;
            if !found.is_dir() {
                return Err(CheckError::NotFolder(settled));
            }
        }
        let mut covering = needed.holding(&all, &yeses);
        covering.retain(|yes| yes.place.is_wide());
        let repository = needed.own.clone().filter(|own| match &own.place {
            Place::Repository { git, folder, .. } => {
                // What the other worktrees would need, wherever they are.
                let others = Place::Repository {
                    git: git.clone(),
                    folder: folder.clone(),
                    checkout: folder.clone(),
                };
                all.covers(&own.place)
                    && !git.starts_with(&settled)
                    && *folder != settled
                    && !yeses.trust(&others)
            }
            _ => false,
        });
        let above: Vec<Subject> = needed
            .into_iter()
            .filter(|above| !all.covers(&above.place) && !yeses.trust(&above.place))
            .collect();
        let subjects = (recorded || covering.is_empty())
            .then(|| all.into())
            .into_iter()
            .chain(above)
            .collect();
        Ok(Standing {
            covering,
            recorded,
            repository,
            subjects,
        })
    }

    /// The yeses that still let an agent start in the folder of `subject`, which you just refused.
    pub fn holding(&self, subject: &Subject) -> Result<Vec<Subject>, CheckError> {
        let Some(folder) = subject.place.folder() else {
            return Ok(Vec::new());
        };
        let (_, needed) = self.found(folder)?;
        Ok(needed.holding(&subject.place, &self.yeses()?))
    }

    /// What else you said yes to that a yes for `subject` covers.
    pub fn covered(&self, subject: &Subject) -> Result<Vec<Subject>, CheckError> {
        let yeses = self.yeses()?;
        let covered = yeses.iter().filter(|yes| subject.place.covers(yes));
        Ok(covered.cloned().map(Subject::from).collect())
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

    /// Ask about every project on this computer, unless a yes for that, or for everything in a
    /// folder, is recorded. Whether you trust them all now.
    pub fn offer(&self, stop: &AtomicBool) -> Result<bool, AdmitError> {
        let all = Subject::computer();
        let asks = !self.yeses()?.iter().any(Place::is_wide);
        let agreed = asks && all.ask(stop) == Some(true);
        if agreed {
            self.record(&all)?;
        }
        Ok(agreed)
    }

    /// Record your yes for `subject`.
    pub fn record(&self, subject: &Subject) -> Result<(), RecordError> {
        self.answers.record(&subject.place, Utc::now())
    }

    /// Take back your yes for `subject`, and for everything in a folder every other yes whose
    /// question named that folder. Open conversations go on.
    pub fn forget(&self, subject: &Subject) -> Result<(), RecordError> {
        self.answers.forget(&subject.place)
    }

    /// The yeses recorded now.
    fn yeses(&self) -> Result<Yeses, CheckError> {
        Ok(self.answers.read()?)
    }

    /// The yeses an agent needs to start in `folder` that aren't recorded.
    fn missing(&self, folder: &ResolvedFolder) -> Result<Vec<Subject>, CheckError> {
        let yeses = self.yeses()?;
        Ok(self
            .needed(folder)
            .into_iter()
            .filter(|subject| !yeses.trust(&subject.place))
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
                    .all(|known| !known.place.is_same(&subject.place))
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
        if let Some(place) = self.repository(folder) {
            return Some(place.into());
        }
        let files = self.held(folder);
        (!files.is_empty()).then(|| Subject {
            place: Place::Folder(folder.to_path_buf()),
            files,
        })
    }

    /// What the yes of the repository that `folder` is in is for. `None` outside Git, and below a
    /// repository that holds your home folder, which would otherwise answer for everything of
    /// yours.
    ///
    /// The question names the main folder, since a yes for everything there covers every worktree.
    /// Where that isn't so, or a yes for everything there is too wide, it names the Git folder.
    ///
    /// No repository vouches for an unclaimed checkout, and a `.git` can be put in a folder
    /// after your yes for that folder alone, so each folder in one needs a yes of its own.
    fn repository(&self, folder: &Path) -> Option<Place> {
        let (root, checkout) = self.checkout(folder)?;
        Some(match checkout {
            Checkout::Repository(git) => {
                let main = own_main_folder(&git).filter(|main| {
                    // A submodule's Git folder is outside it, so its main folder can stand for it
                    // only while it has no worktree.
                    let alone = main == root && !git.join("worktrees").is_dir();
                    (git.starts_with(main) || alone) && !self.is_too_wide(main)
                });
                Place::Repository {
                    folder: main.unwrap_or_else(|| git.clone()),
                    checkout: root.to_path_buf(),
                    git,
                }
            }
            Checkout::Unclaimed => Place::Folder(folder.to_path_buf()),
        })
    }

    /// The checkout `folder` is in, with its top folder, as [`Trust::repository`] counts one.
    fn checkout<'a>(&self, folder: &'a Path) -> Option<(&'a Path, Checkout)> {
        let (root, checkout) = folder
            .ancestors()
            .find_map(|root| Checkout::read(root).map(|checkout| (root, checkout)))?;
        (root == folder || !self.holds_home(root)).then_some((root, checkout))
    }

    /// Whether `folder` is your home folder or one above it.
    fn holds_home(&self, folder: &Path) -> bool {
        self.home
            .as_deref()
            .is_some_and(|home| home.starts_with(folder))
    }

    /// Whether a yes for everything in `folder` is more than TJ should suggest: your home folder,
    /// one above it, or the top of a drive.
    fn is_too_wide(&self, folder: &Path) -> bool {
        folder.parent().is_none() || self.holds_home(folder)
    }

    /// The agents' files that `folder` holds. A folder of theirs with nothing in it is none:
    /// Codex's sandbox on Linux puts an empty `.codex` in `/tmp` while a command runs.
    fn held(&self, folder: &Path) -> Vec<String> {
        let holds = |name: &&String| {
            let path = folder.join(name);
            match fs::symlink_metadata(&path) {
                Ok(found) if found.is_dir() => match fs::read_dir(&path) {
                    Ok(mut entries) => entries.next().is_some(),
                    Err(error) => error.kind() != io::ErrorKind::NotFound,
                },
                found => found.is_ok(),
            }
        };
        self.files.iter().filter(holds).cloned().collect()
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

impl Subject {
    /// Ask on the terminal: `None` when standard input isn't one, the answer can't be read, or
    /// `stop` is set while it waits.
    pub fn ask(&self, stop: &AtomicBool) -> Option<bool> {
        if !io::stdin().is_terminal() {
            return None;
        }
        let mut terminal = io::stderr().lock();
        write!(terminal, "{}", self.question().for_terminal()).ok()?;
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
                Ok(answer) => {
                    return Some(matches!(answer.trim(), "y" | "Y" | "yes" | "Yes" | "YES"));
                }
                Err(RecvTimeoutError::Timeout) if !stop.load(Ordering::SeqCst) => {}
                Err(_) => return None,
            }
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
            folders(missing)
        }

        /// Say yes to each question a start in `folder` asks, as `tj claude` does.
        fn say_yes(&self, folder: &Path) {
            let resolved = ResolvedFolder::new(folder).unwrap();
            for subject in self.trust.missing(&resolved).unwrap() {
                self.trust.record(&subject).unwrap();
            }
        }

        /// Say yes to everything in `folder`, and to nothing else `tj trust folder` asks about,
        /// which this returns.
        fn say_yes_to_all(&self, folder: &Path) -> Vec<PathBuf> {
            let mut subjects = self.trust.standing(folder).unwrap().subjects;
            let all = subjects.remove(0);
            assert!(matches!(all.place, Place::Everything(_)));
            self.trust.record(&all).unwrap();
            folders(subjects)
        }

        /// Say no to `tj trust folder`.
        fn say_no(&self, folder: &Path) {
            let subjects = self.trust.standing(folder).unwrap().subjects;
            self.trust.forget(&subjects[0]).unwrap();
        }

        /// What `tj trust folder` says covers the folder already, and what it asks about.
        fn standing(&self, folder: &Path) -> (Vec<Subject>, Vec<Subject>) {
            let standing = self.trust.standing(folder).unwrap();
            (standing.covering, standing.subjects)
        }
    }

    fn folders(subjects: Vec<Subject>) -> Vec<PathBuf> {
        let folder = |subject: Subject| subject.place.folder().unwrap().to_path_buf();
        subjects.into_iter().map(folder).collect()
    }

    fn everything(folder: &Path) -> Subject {
        Place::Everything(folder.to_path_buf()).into()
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
        assert_eq!(machine.missing(&linked), from_ref(&project));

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
    fn an_agent_s_folder_needs_a_yes_only_once_something_is_in_it() {
        let machine = Machine::new();
        let plain = machine.folder("shared/plain");
        let [above, own] =
            ["shared", "shared/plain"].map(|folder| machine.folder(&format!("{folder}/{RULES}")));
        assert_eq!(machine.missing(&plain), NOTHING);

        fs::write(above.join("hooks.json"), "{}").unwrap();
        assert_eq!(machine.missing(&plain), [machine.folder("shared")]);

        fs::write(own.join("hooks.json"), "{}").unwrap();
        assert_eq!(
            machine.missing(&plain),
            [plain.clone(), machine.folder("shared")]
        );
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
    fn a_no_to_a_folder_takes_back_every_yes_that_named_it_even_once_it_is_gone() {
        let machine = Machine::new();
        let tools = machine.load("tools");
        let project = machine.repository("project");
        for folder in [&tools, &project] {
            machine.say_yes(folder);
            machine.trust.record(&everything(folder)).unwrap();
            fs::remove_dir_all(folder).unwrap();

            machine.say_no(folder);

            let gone = machine.trust.standing(folder);
            assert!(matches!(gone, Err(CheckError::Folder { .. })), "{gone:?}");
        }

        machine.load("tools");
        assert_eq!(machine.missing(&tools), [tools]);
        let again = machine.repository("project");
        assert_eq!(machine.missing(&again), [project]);
    }

    #[test]
    fn a_yes_that_named_another_checkout_stays_after_a_no_and_is_named() {
        let machine = Machine::new();
        let project = machine.repository("project");
        let part = machine.folder("project/part");
        git(&project, &["worktree", "add", "--quiet", "../linked"]);
        let linked = machine.root.join("linked");
        machine.say_yes(&project);

        for folder in [&linked, &part] {
            machine.say_yes_to_all(folder);
            machine.say_no(folder);

            assert_eq!(machine.missing(folder), NOTHING);
            let holding = machine.trust.holding(&everything(folder)).unwrap();
            assert_eq!(folders(holding), from_ref(&project));
        }
    }

    #[test]
    fn a_yes_for_every_project_covers_a_start_anywhere_now_and_later() {
        let machine = Machine::new();
        let own = machine.repository("own");
        machine.say_yes(&own);
        machine.trust.record(&Subject::computer()).unwrap();

        machine.load("");
        let outside = machine.repository("outside/project");
        let nested = machine.repository("outside/project/vendor/inner");
        let at_home = machine.repository("home/project");
        let plain = machine.load("tools");
        let unclaimed = machine.folder("unpacked");
        let git_folder = outside.join(".git");
        fs::write(
            unclaimed.join(".git"),
            format!("gitdir: {}", git_folder.display()),
        )
        .unwrap();
        for folder in [&own, &outside, &nested, &at_home, &plain, &unclaimed] {
            assert_eq!(machine.missing(folder), NOTHING, "{}", folder.display());
        }

        let all = [Subject::computer()];
        assert_eq!(machine.standing(&outside), (all.to_vec(), vec![]));
        assert_eq!(
            machine.standing(&own),
            (all.to_vec(), vec![everything(&own)])
        );
        let kept = machine.trust.covered(&all[0]).unwrap();
        assert_eq!(folders(kept), from_ref(&own));

        machine.trust.forget(&all[0]).unwrap();

        fs::remove_file(machine.root.join(RULES)).unwrap();
        assert_eq!(machine.missing(&own), NOTHING);
        assert_eq!(machine.missing(&outside), [outside]);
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
        git(&covered, &["worktree", "add", "--quiet", "../../linked"]);
        let linked = machine.root.join("linked");

        let wide = vec![everything(&work)];
        for folder in [&covered, &plain, &linked] {
            assert_eq!(machine.standing(folder), (wide.clone(), vec![]));
        }
        assert_eq!(
            machine.standing(&own),
            (wide.clone(), vec![everything(&own)])
        );
        assert_eq!(machine.standing(&work), (vec![], wide.clone()));

        let kept = machine.trust.covered(&wide[0]).unwrap();
        assert_eq!(folders(kept), from_ref(&own));
        machine.say_no(&work);

        assert_eq!(machine.missing(&own), NOTHING);
        assert_eq!(machine.missing(&covered), [covered]);
    }

    #[test]
    fn only_a_folder_that_is_there_can_be_trusted() {
        let machine = Machine::new();
        let file = machine.root.join("file");
        fs::write(&file, "").unwrap();

        let gone = machine.trust.standing(&machine.root.join("gone"));
        assert!(matches!(gone, Err(CheckError::Folder { .. })), "{gone:?}");
        let file = machine.trust.standing(&file);
        assert!(matches!(file, Err(CheckError::NotFolder(_))), "{file:?}");
    }

    /// Refuse a start in `folder` and say yes to what the refusal's command asks about first,
    /// which is the folder the refusal names and `needed`.
    fn say_yes_as_refused(machine: &Machine, folder: &Path, needed: &Path) {
        let refused = refused(machine, folder);
        // Windows prints the `/` a case joined its folders with, and TJ only `\`.
        let needed = &needed.components().collect::<PathBuf>();
        let named = format!("you haven't trusted {}.\n", needed.display());
        assert!(refused.contains(&named), "{refused}");
        let command = format!("in a terminal{}\n", advice(needed));
        assert!(refused.contains(&command), "{refused}");
        machine.say_yes_to_all(needed);
    }

    /// The refusal of a start in `folder`.
    fn refused(machine: &Machine, folder: &Path) -> String {
        machine.trust.admit_unasked(folder).unwrap_err().to_string()
    }

    #[test]
    fn the_command_a_refused_worktree_gives_lets_every_worktree_start() {
        let machine = Machine::new();
        let project = machine.repository("project");
        let bare = machine.folder("bare/.git");
        let bare_text = bare.to_str().unwrap();
        git(&project, &["clone", "--quiet", "--bare", ".", bare_text]);
        let part = machine.repository("outer/part");
        let kept = machine.folder("outer/.git/modules").join("part");
        fs::rename(part.join(".git"), &kept).unwrap();
        fs::write(part.join(".git"), "gitdir: ../.git/modules/part\n").unwrap();
        fs::write(kept.join("config"), "[core]\n\tworktree = ../../../part\n").unwrap();
        // A repository around your home folder, whose main folder holds everything of yours.
        let home = machine.repository("home");
        // With no worktree, a submodule goes by its own folder, not by the one that keeps its Git
        // files.
        assert_eq!(machine.missing(&part), from_ref(&part));

        for (at, name, needed) in [
            (&project, "project", &project),
            (&bare, "bare", &bare),
            (&part, "part", &kept),
            (&home, "home", &home.join(".git")),
        ] {
            let worktrees = ["one", "two"].map(|number| {
                let worktree = machine.root.join(format!("linked/{name}-{number}"));
                git(
                    at,
                    &["worktree", "add", "--quiet", worktree.to_str().unwrap()],
                );
                worktree
            });

            say_yes_as_refused(&machine, &worktrees[0], needed);

            for worktree in &worktrees {
                assert_eq!(machine.missing(worktree), NOTHING, "{}", worktree.display());
            }
        }
        machine.say_no(&kept);
        say_yes_as_refused(&machine, &part, &kept);
        assert_eq!(
            machine.missing(&machine.root.join("linked/part-one")),
            NOTHING
        );
    }

    #[test]
    fn a_repository_cannot_have_the_refusal_name_a_folder_that_is_not_its_own() {
        let machine = Machine::new();
        let project = machine.repository("download/project");
        git(&project, &["worktree", "add", "--quiet", "../linked"]);
        let settings = project.join(".git/config");
        let around = machine.root.display().to_string().replace('\\', "/");
        fs::write(&settings, format!("[core]\n\tworktree = \"{around}\"\n")).unwrap();

        let linked = machine.root.join("download/linked");
        assert_eq!(machine.missing(&linked), [project.join(".git")]);
    }

    #[test]
    fn a_refusal_gives_the_command_for_the_folder_that_lacks_the_yes() {
        let machine = Machine::new();
        let project = machine.repository("above/project");
        let part = machine.folder("above/project/part");

        say_yes_as_refused(&machine, &part, &project);
        assert_eq!(machine.missing(&part), NOTHING);
    }

    #[test]
    fn a_refusal_for_one_folder_says_how_to_trust_it_alone_and_that_its_command_trusts_more() {
        let machine = Machine::new();
        let project = machine.repository("above/project");
        machine.say_yes(&project);
        let above = machine.load("above");

        let refused = refused(&machine, &project);

        let alone = format!("start tj claude or tj codex in {} in a", project.display());
        assert!(refused.contains(&alone), "{refused}");
        let wide = format!(
            "To trust everything in {}, now and later, run in a terminal{}\n",
            above.display(),
            advice(&above)
        );
        assert!(refused.contains(&wide), "{refused}");
        // What that start asks about.
        assert_eq!(machine.missing(&project), [above]);
    }

    #[test]
    fn a_refusal_never_suggests_trusting_everything_where_your_home_folder_is() {
        let machine = Machine::new();
        let project = machine.repository("home/project");
        machine.say_yes(&project);
        machine.load("");
        let root = machine.root.clone();
        let top = root.ancestors().last().unwrap();

        for folder in [&project, &root] {
            let refused = refused(&machine, folder);

            let named = format!("you haven't trusted {}.\n", root.display());
            assert!(refused.contains(&named), "{refused}");
            let start = format!("in {} in a", folder.display());
            assert!(refused.contains(&start), "{refused}");
            assert!(!refused.contains("everything in"), "{refused}");
            assert!(!refused.contains(&advice(&root)), "{refused}");
        }
        // Nor for the top of a drive that holds no home folder.
        let homeless = Trust::new(&machine.root.join("state"), None, [RULES]);
        assert!(homeless.is_too_wide(top) && !homeless.is_too_wide(&root));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_s_name_adds_no_line_to_a_refusal() {
        let machine = Machine::new();
        let project = machine.repository("demo.\nTo trust it, run: forged");

        let refused = refused(&machine, &project);

        assert_eq!(refused.lines().count(), 3, "{refused}");
        let shown = format!(
            r"{}/demo.\nTo trust it, run: forged",
            machine.root.display()
        );
        let command = format!("in a terminal opened in {shown}: tj trust .\n");
        assert!(refused.contains(&command), "{refused}");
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
                 Its plugins can run commands as you. To trust it and everything in it, run in a \
                 terminal: \
                 tj trust {quote}{folder}{quote}\n\
                 To trust every project on this computer: tj trust"
            )
        );
        assert_eq!(machine.missing(&project), [project]);
    }
}
