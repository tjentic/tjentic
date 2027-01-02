use crate::{
    command::Group,
    domain::{
        forge::{Oid, OidError, PullRef},
        review::{
            Base, Candidate, Change, Held, Rendering,
            ports::{Checkout, CheckoutError, RENDERING_LIMIT, RENDERINGS, Stage},
            record::{Hunks, Record, Since},
        },
        standards::{
            content::Content,
            step::{StrExt as _, Written},
        },
    },
    excerpt::StrExt as _,
};
use easy_ext::ext;
use file_id::FileId;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    env,
    fs::{self, File},
    hash::{Hash, Hasher},
    io::{self, Seek as _, Write as _},
    num::ParseIntError,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    string::FromUtf8Error,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use thiserror::Error;

/// A checkout bound to the filesystem identity of its per-worktree Git directory. Two are equal
/// when their folders and identity are, whatever stops their queries.
#[derive(Debug, Clone)]
pub struct Worktree {
    root: PathBuf,
    git_dir: PathBuf,
    device: u64,
    inode: u128,
    /// Once set, stops its queries.
    stop: Option<Arc<AtomicBool>>,
}

impl PartialEq for Worktree {
    fn eq(&self, other: &Self) -> bool {
        (&self.root, &self.git_dir, self.device, self.inode)
            == (&other.root, &other.git_dir, other.device, other.inode)
    }
}

impl Eq for Worktree {}

impl Hash for Worktree {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (&self.root, &self.git_dir, self.device, self.inode).hash(state);
    }
}

/// A local Git query could not return its requested value.
#[derive(Debug, Error)]
pub enum GitError {
    /// Git could not be invoked.
    #[error("could not execute git")]
    Execute(#[source] io::Error),
    /// Git rejected the query.
    #[error("git {command} failed: {message}")]
    Rejected {
        /// The command's arguments.
        command: String,
        /// Git's diagnostic.
        message: String,
    },
    /// Git ran past its deadline and was stopped.
    #[error("git {command} did not finish within {minutes} minutes")]
    Timeout {
        /// The command's arguments.
        command: String,
        /// The deadline.
        minutes: u64,
    },
    /// Ctrl-C, `SIGTERM` or `SIGHUP` stopped Git.
    #[error("git {command} was stopped")]
    Interrupted {
        /// The command's arguments.
        command: String,
    },
    /// The database and native clients require a Unicode path.
    #[error("git returned a non-UTF-8 value")]
    Encoding(#[source] FromUtf8Error),
}

impl GitError {
    /// Whether the connection to the other repository failed, so the same command may get
    /// through later: Git reached no server, rather than one that refused it with a status, or
    /// lost it partway through the transfer.
    fn is_dropped(&self) -> bool {
        let Self::Rejected { message, .. } = self else {
            return false;
        };
        let refused = ["The requested URL returned error", "RPC failed; HTTP"];
        let lost = [
            "unable to access",
            "RPC failed; curl",
            "unexpected disconnect",
            "early EOF",
        ];
        !refused.iter().any(|said| message.contains(said))
            && lost.iter().any(|said| message.contains(said))
    }
}

/// A repository or its per-worktree identity could not be inspected.
#[derive(Debug, Error)]
pub enum DiscoverError {
    /// The checkout root could not be located.
    #[error("could not locate the Git worktree root")]
    Root(#[source] GitError),
    /// The per-worktree metadata directory could not be located.
    #[error("could not locate the Git directory for this worktree")]
    Directory(#[source] GitError),
    /// The metadata directory could not be identified on disk.
    #[error("could not identify the registered Git directory")]
    Identity(#[source] io::Error),
    /// Git returned paths which cannot be bound to a workflow.
    #[error("git named a folder that isn't absolute")]
    Path,
}

impl DiscoverError {
    /// Whether Git answered that the folder is in no worktree, as Git says it in English
    /// ([`Answer::ask`] asks it to), because it holds none or is in a bare repository. Any
    /// other failure, such as corrupt metadata or a folder Git won't open, says nothing of where
    /// the folder is.
    fn is_outside_git(&self) -> bool {
        matches!(
            self,
            Self::Root(GitError::Rejected { message, .. })
                if message.lines().any(|line| {
                    line.starts_with("fatal: not a git repository (")
                        || line == "fatal: this operation must be run in a work tree"
                })
        )
    }
}

/// The branch whose committed files a repository's sessions start from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Branch {
    name: String,
    commit: Oid,
    guessed: bool,
}

impl Branch {
    /// Whether no remote vouches that it is the default branch: none records which of its
    /// branches is, or only one of several that isn't `origin`, and may be anyone's fork.
    pub(crate) fn is_guessed(&self) -> bool {
        self.guessed
    }

    /// The ref it was read from, short enough to show.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn commit(&self) -> &Oid {
        &self.commit
    }
}

/// A query about commits got no answer.
#[derive(Debug, Error)]
pub enum QueryError {
    /// Git failed.
    #[error("git could not answer")]
    Git(#[source] GitError),
    /// Git named something that is not a commit.
    #[error("git named no commit")]
    Oid(#[source] OidError),
}

/// Why the default branch cannot be told.
#[derive(Debug, Error)]
pub enum DefaultBranchError {
    /// The repository cannot be asked.
    #[error("cannot ask the repository about its remotes")]
    Query(#[source] QueryError),
    /// A remote's `HEAD` names a branch that is gone, as after the remote renames its default.
    #[error(
        "refs/remotes/{remote}/HEAD names {target}, which does not exist: run `git fetch {remote}` and then `git remote set-head {remote} --auto`; a clone of a single branch needs `git remote set-branches {remote} \"*\"` first"
    )]
    Dangling {
        /// The remote.
        remote: String,
        /// The ref its `HEAD` names.
        target: String,
    },
}

/// What the checked-out branch adds to the default branch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Ahead {
    /// Where it left the default branch and the commit it is at, unless it adds nothing.
    pub(crate) range: Option<(Oid, Oid)>,
    /// Every path it touches, those it deletes too.
    pub(crate) paths: Vec<String>,
    /// Each file it adds or changes, as its last commit holds it.
    pub(crate) contents: Vec<Content>,
}

/// What the checked-out branch adds to the default branch can't be told.
#[derive(Debug, Error)]
pub(crate) enum AheadError {
    /// The repository can't be asked.
    #[error("cannot ask the repository what its branch adds")]
    Query(#[source] QueryError),
    /// The clone doesn't say which branch is the remote's default.
    #[error(
        "no remote of this clone names its default branch: run `git remote set-head origin --auto`"
    )]
    NoDefault,
    /// The two share no commit, as in a clone cut short.
    #[error("the branch and {default} share no commit in this clone")]
    Unrelated {
        /// The ref of the default branch.
        default: String,
    },
    /// The change can't be listed.
    #[error("cannot list the files the branch changes")]
    Files(#[source] ContentsError),
}

/// The files a change adds or changes can't be listed.
#[derive(Debug, Error)]
pub enum ContentsError {
    /// Git couldn't compare the commits.
    #[error(transparent)]
    Git(#[from] GitError),
    /// Git listed a changed file in an unknown form.
    #[error(transparent)]
    Record(#[from] UnknownFileError),
    /// Git printed what they hold in an unknown form.
    #[error("git didn't print what the changed files hold as their ids, sizes and bytes")]
    Texts,
}

/// Git listed a changed file in a form TJ doesn't know, so what it is can't be told.
#[derive(Debug, Error)]
#[error("git listed a changed file as {record:?}, not as its modes, objects and status")]
pub struct UnknownFileError {
    /// What Git printed for the file.
    record: String,
}

/// A changed file, as Git lists it with `--raw --no-renames -z`.
struct RawFile {
    path: String,
    /// What it held before, where it was a file then.
    before: Option<String>,
    mode: String,
    object: String,
    status: String,
}

impl RawFile {
    /// The Git command that lists every file which differs between two commits. No setting
    /// changes what it prints, as one does for `git diff`.
    fn listing<'a>(from: &'a Oid, to: &'a Oid) -> [&'a str; 8] {
        [
            "diff-tree",
            "-r",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "-z",
            from.as_str(),
            to.as_str(),
        ]
    }

    /// The files of such a list, each `:<old mode> <new mode> <old object> <new object> <status>`
    /// and its path, as two NUL-ended fields.
    fn parse(listed: &[u8]) -> Result<Vec<Self>, UnknownFileError> {
        let mut files = Vec::new();
        let mut fields = listed.split(|&byte| byte == 0);
        while let Some(record) = fields.next().filter(|record| !record.is_empty()) {
            let record = String::from_utf8_lossy(record);
            let unknown = || UnknownFileError {
                record: record.clone().into_owned(),
            };
            let path = fields.next().ok_or_else(unknown)?;
            let [from, mode, before, object, status] = record.split(' ').collect::<Vec<_>>()[..]
            else {
                return Err(unknown());
            };
            let was_file = status != "A" && from != ":160000";
            files.push(Self {
                path: String::from_utf8_lossy(path).into_owned(),
                before: was_file.then(|| before.to_owned()),
                mode: mode.to_owned(),
                object: object.to_owned(),
                status: status.to_owned(),
            });
        }
        Ok(files)
    }

    /// What the change leaves of each of `files` that it leaves, telling what one gained only where
    /// `asks` its path. `git` runs Git with arguments and an input.
    fn contents(
        files: &[Self],
        asks: impl Fn(&str) -> bool,
        git: impl FnOnce(&[&str], File) -> Result<Answer, GitError>,
    ) -> Result<Vec<Content>, ContentsError> {
        let left = || files.iter().filter(|file| file.is_file());
        let asked = left().filter(|file| asks(&file.path));
        let objects: BTreeSet<&str> = asked
            .flat_map(|file| file.before.iter().chain([&file.object]))
            .map(String::as_str)
            .collect();
        let texts = Self::texts(&objects, git)?;
        let text = |object: &String| texts.get(object).map_or("", String::as_str);
        let content = |file: &Self| {
            let blob = Oid::parse(&file.object).map_err(|_| UnknownFileError {
                record: format!("{} {}", file.object, file.path),
            })?;
            let before = file.before.as_ref().map_or("", text);
            let added = text(&file.object).added_to(before);
            let written = Written::new(file.path.clone(), file.status == "A", added);
            Ok(Content::new(written, blob))
        };
        left().map(content).collect()
    }

    /// The text of each of `objects` that the repository has, by its ID. `git` runs Git with
    /// arguments and an input.
    fn texts(
        objects: &BTreeSet<&str>,
        git: impl FnOnce(&[&str], File) -> Result<Answer, GitError>,
    ) -> Result<HashMap<String, String>, ContentsError> {
        if objects.is_empty() {
            return Ok(HashMap::new());
        }
        let mut input = tempfile::tempfile().map_err(GitError::Execute)?;
        for object in objects {
            writeln!(input, "{object}").map_err(GitError::Execute)?;
        }
        input.rewind().map_err(GitError::Execute)?;
        let printed = git(&["cat-file", "--batch"], input)?.printed()?;
        printed.objects().ok_or(ContentsError::Texts)
    }

    /// Whether the change leaves a file there, and not nothing or a submodule.
    fn is_file(&self) -> bool {
        self.status != "D" && self.mode != "160000"
    }
}

/// A remote's `HEAD`: the remote and the ref that its `HEAD` names.
struct RemoteHead {
    remote: String,
    target: String,
}

/// Which files are new can't be told.
#[derive(Debug, Error)]
pub enum NewError {
    /// Which repository they are in.
    #[error(transparent)]
    Repository(DiscoverError),
    /// Which branch is the main one.
    #[error(transparent)]
    Branch(DefaultBranchError),
    /// Where the checked-out branch left it, or what it held there.
    #[error(transparent)]
    Query(QueryError),
}

/// A commit's file cannot be read.
#[derive(Debug, Error)]
pub enum FileError {
    /// A query failed, as one does for contents that a partial clone hasn't fetched.
    #[error("git could not read it; in a partial clone, `git show {object}` fetches it")]
    Git {
        /// The file, as `<commit>:<path>`.
        object: String,
        /// Why.
        #[source]
        source: GitError,
    },
    /// The path holds something other than a file, or passes through a symbolic link or a
    /// submodule.
    #[error("{at} is a link or a submodule there, or the wrong kind of entry")]
    NotRegular {
        /// The file, or the folder above it that is in the way.
        at: String,
    },
}

/// A Git command that has run.
struct Answer {
    command: String,
    output: Output,
}

impl Answer {
    /// Run `git` with `arguments` after the options it already has, killed after `timeout`.
    /// With `stop`, it runs in its own process group, killed with what it started once the flag
    /// is set; without, the terminal's Ctrl-C stops it with TJ. It runs without the caller's
    /// repository, as [`CommandExt::without_repository`] says, so that its directory decides
    /// it, and with its messages in English, which [`DiscoverError::is_outside_git`] reads.
    fn ask(
        git: Command,
        arguments: &[&str],
        timeout: Duration,
        stop: Option<&AtomicBool>,
    ) -> Result<Self, GitError> {
        Self::given(git, arguments, Stdio::null(), timeout, stop)
    }

    /// As [`Self::ask`], for a command that reads `input`.
    fn given(
        mut git: Command,
        arguments: &[&str],
        input: Stdio,
        timeout: Duration,
        stop: Option<&AtomicBool>,
    ) -> Result<Self, GitError> {
        let command = arguments.join(" ");
        git.without_repository()
            .env("LC_ALL", "C")
            .args(arguments)
            .stdin(input)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let never = AtomicBool::new(false);
        let (group, stop) = match stop {
            Some(stop) => (Group::new(git), stop),
            None => (Group::shared(git), &never),
        };
        let output = group
            .spawn()
            .and_then(|mut child| child.output_until(timeout, stop))
            .map_err(|error| {
                if error.kind() == io::ErrorKind::Interrupted {
                    GitError::Interrupted {
                        command: command.clone(),
                    }
                } else {
                    GitError::Execute(error)
                }
            })?
            .ok_or_else(|| GitError::Timeout {
                command: command.clone(),
                minutes: timeout.as_secs() / 60,
            })?;
        Ok(Self { command, output })
    }

    /// What the command printed, or its diagnostic when it failed.
    fn printed(self) -> Result<Vec<u8>, GitError> {
        if self.output.status.success() {
            Ok(self.output.stdout)
        } else {
            Err(GitError::Rejected {
                command: self.command,
                message: String::from_utf8_lossy(&self.output.stderr)
                    .trim_end()
                    .without_userinfo(),
            })
        }
    }

    /// [`Self::printed`], with `None` for exit status 1, by which a quiet query answers "none"
    /// or "no".
    fn found(self) -> Result<Option<Vec<u8>>, GitError> {
        if self.output.status.code() == Some(1) {
            Ok(None)
        } else {
            self.printed().map(Some)
        }
    }

    /// The one line the command printed.
    fn line(self) -> Result<String, GitError> {
        let mut value = String::from_utf8(self.printed()?).map_err(GitError::Encoding)?;
        if value.ends_with('\n') {
            value.pop();
        }
        Ok(value)
    }
}

fn rev_parse(
    directory: &Path,
    option: &'static str,
    stop: Option<&AtomicBool>,
) -> Result<String, GitError> {
    let mut git = Command::new("git");
    git.arg("-C").arg(directory);
    Answer::ask(git, &["rev-parse", option], LOCAL_TIMEOUT, stop)?.line()
}

/// The addresses of a clone's remotes, in lower case, as GitHub ignores it.
pub(crate) struct Remotes(BTreeSet<String>);

impl Remotes {
    /// Those `git remote -v` lists.
    pub(crate) fn parse(listed: &str) -> Self {
        let addresses = listed.lines().filter_map(|line| {
            let address = line.split_whitespace().nth(1)?.trim_end_matches('/');
            Some(address.trim_end_matches(".git").to_lowercase())
        });
        Self(addresses.collect())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether one is of `repository`, such as `owner/name`, on any host, since an SSH alias
    /// hides which.
    pub(crate) fn include(&self, repository: &str) -> bool {
        let repository = repository.to_lowercase();
        self.0.iter().any(|address| {
            address
                .strip_suffix(&repository)
                .is_some_and(|before| before.ends_with(['/', ':']))
        })
    }

    /// Whether one's host is github.com, or an SSH alias that names GitHub.
    pub(crate) fn name_github(&self) -> bool {
        self.0.iter().any(|address| {
            let address = address
                .split_once("://")
                .map_or(&**address, |(_, rest)| rest);
            // A user name and token can come before the host, as in `me:token@github.com/o/r`.
            let host = address.split('/').next().unwrap_or(address);
            let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
            let host = host.split(':').next().unwrap_or(host);
            let alias = host.contains("github") && !host.contains('.');
            // An alias for a second account is often `github.com-work`.
            let named = host.strip_prefix("github.com");
            let named = named.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric));
            alias || named || host.ends_with(".github.com")
        })
    }
}

impl Worktree {
    /// Resolve the same binding from the root or any subdirectory of a linked checkout.
    pub fn discover(directory: &Path) -> Result<Self, DiscoverError> {
        Self::find(directory, None)
    }

    /// The worktree of `directory`, or `None` when it is in no worktree. Any other failure to
    /// tell, such as corrupt metadata, is an error: the folder may be in a repository whose
    /// rules would then be skipped.
    pub fn discover_if_in_git(directory: &Path) -> Result<Option<Self>, DiscoverError> {
        match Self::discover(directory) {
            Ok(worktree) => Ok(Some(worktree)),
            Err(error) if error.is_outside_git() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// As [`Self::discover`], with each query, these and later ones, in Git's own process
    /// group, stopped once `stop` is set.
    pub fn discover_until(directory: &Path, stop: Arc<AtomicBool>) -> Result<Self, DiscoverError> {
        Self::find(directory, Some(stop))
    }

    fn find(directory: &Path, stop: Option<Arc<AtomicBool>>) -> Result<Self, DiscoverError> {
        let root = PathBuf::from(
            rev_parse(directory, "--show-toplevel", stop.as_deref())
                .map_err(DiscoverError::Root)?,
        );
        let git_dir = PathBuf::from(
            rev_parse(directory, "--absolute-git-dir", stop.as_deref())
                .map_err(DiscoverError::Directory)?,
        );
        let (device, inode) =
            match file_id::get_file_id(&git_dir).map_err(DiscoverError::Identity)? {
                FileId::Inode {
                    device_id,
                    inode_number,
                } => (device_id, u128::from(inode_number)),
                FileId::LowRes {
                    volume_serial_number,
                    file_index,
                } => (u64::from(volume_serial_number), u128::from(file_index)),
                FileId::HighRes {
                    volume_serial_number,
                    file_id,
                } => (volume_serial_number, file_id),
            };
        // Git prints forward slashes on Windows. Bind the native spelling.
        if !root.is_absolute() || !git_dir.is_absolute() {
            return Err(DiscoverError::Path);
        }
        Ok(Self {
            root: root.components().collect(),
            git_dir: git_dir.components().collect(),
            device,
            inode,
            stop,
        })
    }

    /// Return the directory where the item is registered.
    pub fn root(&self) -> &Path {
        &self.root
    }
    /// Return this worktree's own Git metadata directory.
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }
    /// Return the metadata directory's device number or volume serial number.
    pub fn device(&self) -> u64 {
        self.device
    }
    /// Return the metadata directory's inode or Windows file identifier.
    pub fn inode(&self) -> u128 {
        self.inode
    }
    /// The root of the repository's main worktree, which holds its Git folder: this worktree's
    /// own root for a main worktree, and `None` for a bare repository's linked worktree.
    pub fn main_root(&self) -> Result<Option<PathBuf>, GitError> {
        let common = self.common_dir()?;
        Ok((common.file_name() == Some(std::ffi::OsStr::new(".git")))
            .then(|| common.parent().map(Path::to_owned))
            .flatten())
    }

    /// Read the commit currently checked out in this worktree.
    pub fn head(&self) -> Result<Oid, QueryError> {
        let commit = rev_parse(&self.root, "HEAD^{commit}", self.stop.as_deref())
            .map_err(QueryError::Git)?;
        Oid::parse(&commit).map_err(QueryError::Oid)
    }

    /// The Git folder that every worktree of this clone shares.
    pub fn common_dir(&self) -> Result<PathBuf, GitError> {
        let folder = self
            .git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?
            .line()?;
        Ok(PathBuf::from(folder).components().collect())
    }

    /// The default branch of the remote that names one, `origin` where several do. The local
    /// branch stands for it when it already contains it, as after a merge not yet pushed.
    /// Without such a remote it is the primary worktree's commit, and there is none before the
    /// first commit.
    pub(crate) fn default_branch(&self) -> Result<Option<Branch>, DefaultBranchError> {
        const PRIMARY: &str = "main-worktree/HEAD";
        let remotes = self.remote_names().map_err(DefaultBranchError::Query)?;
        let Some(RemoteHead { remote, target }) = self
            .remote_head(&remotes)
            .map_err(DefaultBranchError::Query)?
        else {
            let primary = self.commit(PRIMARY).map_err(DefaultBranchError::Query)?;
            return Ok(primary.map(|commit| Branch {
                name: PRIMARY.to_owned(),
                commit,
                guessed: !remotes.is_empty(),
            }));
        };
        let guessed = remote != "origin" && remotes.len() > 1;
        let Some(commit) = self.commit(&target).map_err(DefaultBranchError::Query)? else {
            return Err(DefaultBranchError::Dangling { remote, target });
        };
        if let Some(branch) = target.strip_prefix(&format!("refs/remotes/{remote}/"))
            && let Some(local) = self
                .commit(&format!("refs/heads/{branch}"))
                .map_err(DefaultBranchError::Query)?
            && self
                .is_ancestor(&commit, &local)
                .map_err(|source| DefaultBranchError::Query(QueryError::Git(source)))?
        {
            return Ok(Some(Branch {
                name: branch.to_owned(),
                commit: local,
                guessed,
            }));
        }
        Ok(Some(Branch {
            name: target.trim_start_matches("refs/remotes/").to_owned(),
            commit,
            guessed,
        }))
    }

    /// Where the clone's remotes are.
    pub(crate) fn remotes(&self) -> Result<Remotes, GitError> {
        let listed = self.git(&["remote", "-v"]).and_then(Answer::printed)?;
        Ok(Remotes::parse(&String::from_utf8_lossy(&listed)))
    }

    /// Whether the checked-out branch's history holds `commit`. One this clone never fetched
    /// isn't in it.
    pub(crate) fn contains(&self, commit: &Oid) -> bool {
        self.head()
            .is_ok_and(|head| self.is_ancestor(commit, &head).unwrap_or(false))
    }

    /// The remotes' names.
    fn remote_names(&self) -> Result<Vec<String>, QueryError> {
        let remotes = self
            .git(&["remote"])
            .and_then(Answer::printed)
            .map_err(QueryError::Git)?;
        let remotes = String::from_utf8(remotes)
            .map_err(|source| QueryError::Git(GitError::Encoding(source)))?;
        Ok(remotes.lines().map(str::to_owned).collect())
    }

    /// The `HEAD` that names the default branch: `origin`'s, or else the only one of `remotes`
    /// with one. A `HEAD` whose branch is gone still counts, and one that names no branch
    /// doesn't.
    fn remote_head(&self, remotes: &[String]) -> Result<Option<RemoteHead>, QueryError> {
        let mut heads = Vec::new();
        for remote in remotes {
            let head = format!("refs/remotes/{remote}/HEAD");
            // A remote can be named by a URL, as a partial fetch from one writes it. No ref is
            // under such a name, and asking for one is an error.
            if self
                .git(&["check-ref-format", &head])
                .and_then(Answer::found)
                .map_err(QueryError::Git)?
                .is_none()
            {
                continue;
            }
            // `for-each-ref` would leave out a `HEAD` whose branch is gone.
            let Some(target) = self
                .git(&["symbolic-ref", "--quiet", &head])
                .and_then(Answer::found)
                .map_err(QueryError::Git)?
            else {
                continue;
            };
            let head = RemoteHead {
                remote: remote.to_owned(),
                target: String::from_utf8_lossy(&target).trim_end().to_owned(),
            };
            if remote == "origin" {
                return Ok(Some(head));
            }
            heads.push(head);
        }
        let last = heads.pop();
        Ok(last.filter(|_| heads.is_empty()))
    }

    /// Where the checked-out branch left `commit`: every merge base of the two. There is none
    /// before the first commit or between unrelated histories.
    pub(crate) fn merge_bases(&self, commit: &Oid) -> Result<Vec<Oid>, QueryError> {
        if self.commit("HEAD")?.is_none() {
            return Ok(Vec::new());
        }
        let found = self
            .git(&["merge-base", "--all", "HEAD", commit.as_str()])
            .and_then(Answer::found)
            .map_err(QueryError::Git)?;
        String::from_utf8_lossy(&found.unwrap_or_default())
            .lines()
            .map(|line| Oid::parse(line).map_err(QueryError::Oid))
            .collect()
    }

    /// Those of `files`, from the root, that the main branch didn't hold where the checked-out
    /// one left it, or doesn't hold now where a clone with a cut history can't tell where that was.
    /// Where the main branch is gone, as after its remote renamed it, the last commit stands for
    /// that.
    pub(crate) fn new_files(&self, files: &[&str]) -> Result<Vec<String>, NewError> {
        let left = match self.default_branch() {
            Ok(Some(branch)) => {
                let bases = self.merge_bases(branch.commit()).map_err(NewError::Query)?;
                if bases.is_empty() {
                    vec![branch.commit().clone()]
                } else {
                    bases
                }
            }
            Ok(None) => Vec::new(),
            Err(DefaultBranchError::Dangling { .. }) => self
                .commit("HEAD")
                .map_err(NewError::Query)?
                .into_iter()
                .collect(),
            Err(error) => return Err(NewError::Branch(error)),
        };
        let mut held = HashSet::new();
        for commit in &left {
            for files in files.chunks(ARGUMENTS) {
                let list = ["ls-tree", "-z", "--name-only", commit.as_str(), "--"];
                let listed = self
                    .git(&[&list, files].concat())
                    .and_then(Answer::printed)
                    .map_err(|source| NewError::Query(QueryError::Git(source)))?;
                let listed = String::from_utf8_lossy(&listed);
                held.extend(listed.split('\0').map(str::to_owned));
            }
        }
        let new = files.iter().filter(|file| !held.contains(**file));
        Ok(new.map(|file| (*file).to_owned()).collect())
    }

    /// The text of each of `files`, from the root, that the last commit holds and the clone has,
    /// by its path.
    pub(crate) fn committed(
        &self,
        files: &[&str],
    ) -> Result<HashMap<String, String>, ContentsError> {
        let Ok(head) = self.head() else {
            return Ok(HashMap::new());
        };
        let mut held = Vec::new();
        for files in files.chunks(ARGUMENTS) {
            let list = ["ls-tree", "-z", head.as_str(), "--"];
            let listed = self.git(&[&list, files].concat())?.printed()?;
            let listed = String::from_utf8_lossy(&listed);
            held.extend(listed.split('\0').filter_map(|entry| {
                let (entry, path) = entry.split_once('\t')?;
                let object = entry.strip_prefix("100")?.rsplit(' ').next()?;
                Some((path.to_owned(), object.to_owned()))
            }));
        }
        let objects = held.iter().map(|(_, object)| object.as_str()).collect();
        let texts = RawFile::texts(&objects, |arguments, input| self.given(arguments, input))?;
        let text = |(path, object)| Some((path, texts.get(&object)?.clone()));
        Ok(held.into_iter().filter_map(text).collect())
    }

    /// Run Git with `arguments` and `input`.
    fn given(&self, arguments: &[&str], input: File) -> Result<Answer, GitError> {
        let stop = self.stop.as_deref();
        Answer::given(self.command(), arguments, input.into(), LOCAL_TIMEOUT, stop)
    }

    /// What the checked-out branch adds to the default branch as the remote last had it. A local
    /// default branch never stands for the remote's, so what was committed on it counts too. A
    /// repository with no remote ships nothing. What a file gained is told only where `asks` its
    /// path.
    pub(crate) fn ahead(&self, asks: impl Fn(&str) -> bool) -> Result<Ahead, AheadError> {
        let remotes = self.remote_names().map_err(AheadError::Query)?;
        let Some(head) = self.commit("HEAD").map_err(AheadError::Query)? else {
            return Ok(Ahead::default());
        };
        if remotes.is_empty() {
            return Ok(Ahead::default());
        }
        let default = self
            .remote_head(&remotes)
            .map_err(AheadError::Query)?
            .ok_or(AheadError::NoDefault)?
            .target;
        let tip = self
            .commit(&default)
            .map_err(AheadError::Query)?
            .ok_or(AheadError::NoDefault)?;
        let bases = self.merge_bases(&tip).map_err(AheadError::Query)?;
        let Some(base) = bases.into_iter().next() else {
            return Err(AheadError::Unrelated { default });
        };
        let listed = self
            .git(&RawFile::listing(&base, &head))
            .and_then(Answer::printed)
            .map_err(|error| AheadError::Files(ContentsError::Git(error)))?;
        let files = RawFile::parse(&listed)
            .map_err(|error| AheadError::Files(ContentsError::Record(error)))?;
        let read = |arguments: &[&str], input: File| self.given(arguments, input);
        Ok(Ahead {
            paths: files.iter().map(|file| file.path.clone()).collect(),
            contents: RawFile::contents(&files, asks, read).map_err(AheadError::Files)?,
            range: Some((base, head)),
        })
    }

    /// The bytes of a regular file as `commit` holds it, or `None` where it holds nothing.
    /// `file` is relative to the root, with `/` between its parts.
    pub(crate) fn file_at(&self, commit: &Oid, file: &str) -> Result<Option<Vec<u8>>, FileError> {
        let unread = |source| FileError::Git {
            object: format!("{}:{file}", commit.as_str()),
            source,
        };
        let entry = self.entry_at(commit, file).map_err(unread)?;
        if entry.is_empty() {
            // `ls-tree` also prints nothing where a folder above the file is a link or a
            // submodule, which a checkout reads through.
            for (end, _) in file.match_indices('/') {
                let above = self.entry_at(commit, &file[..end]).map_err(unread)?;
                if !above.is_empty() && !above.starts_with("040000 tree ") {
                    return Err(FileError::NotRegular {
                        at: file[..end].to_owned(),
                    });
                }
            }
            return Ok(None);
        }
        let mut fields = entry.split([' ', '\t']);
        let (Some("100644" | "100755"), Some("blob"), Some(object)) =
            (fields.next(), fields.next(), fields.next())
        else {
            return Err(FileError::NotRegular {
                at: file.to_owned(),
            });
        };
        self.git(&["cat-file", "blob", object])
            .and_then(Answer::printed)
            .map(Some)
            .map_err(unread)
    }

    /// Every file the checkout changes from its last commit, staged or not, and every new file it
    /// doesn't ignore, each from the root with `/` between its folders. A file written again as it
    /// was may be among them.
    ///
    /// It is asked before the user has allowed anything in the repository, whose settings may come
    /// from someone else, so it runs no program they name: no file monitor, no filter, and
    /// nothing in a submodule. `git status` would run all three.
    pub(crate) fn changed(&self) -> Result<Vec<String>, GitError> {
        let edited = [
            "diff-files",
            "--name-only",
            "-z",
            "--ignore-submodules=dirty",
        ];
        let new = ["ls-files", "--others", "--exclude-standard", "-z"];
        self.listed(&[self.staging()?, &edited, &new])
    }

    /// Those of them that are staged, asked for as [`Self::changed`] says.
    pub(crate) fn staged(&self) -> Result<Vec<String>, GitError> {
        self.listed(&[self.staging()?])
    }

    /// What asks Git for the staged files.
    fn staging(&self) -> Result<&'static [&'static str], GitError> {
        let started = self
            .git(&["rev-parse", "--verify", "--quiet", "HEAD"])?
            .found()?
            .is_some();
        Ok(if started {
            &[
                "diff-index",
                "--cached",
                "--name-only",
                "-z",
                "--no-renames",
                "--ignore-submodules=dirty",
                "HEAD",
            ]
        } else {
            &["ls-files", "--cached", "-z"]
        })
    }

    /// The files Git lists for each of `questions`, whose answers end each name with a NUL.
    fn listed(&self, questions: &[&[&str]]) -> Result<Vec<String>, GitError> {
        let unfiltered = self.unfiltered()?;
        let mut files = Vec::new();
        for question in questions {
            let mut git = self.command();
            git.args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
                .envs(unfiltered.iter().map(|(name, value)| (name, value)));
            let listed =
                Answer::ask(git, question, LOCAL_TIMEOUT, self.stop.as_deref())?.printed()?;
            let listed = String::from_utf8_lossy(&listed);
            let names = listed.split('\0').filter(|name| !name.is_empty());
            files.extend(names.map(str::to_owned));
        }
        Ok(files)
    }

    /// Whether Git leaves `file`, from the root, out of what it tracks, as it does a build's output.
    /// It runs no program the settings name, as [`Self::changed`] says.
    pub(crate) fn ignores(&self, file: &str) -> Result<bool, GitError> {
        let mut git = self.command();
        git.args(["--no-optional-locks", "-c", "core.fsmonitor=false"]);
        let arguments = ["check-ignore", "--quiet", "--", file];
        let found = Answer::ask(git, &arguments, LOCAL_TIMEOUT, self.stop.as_deref())?.found()?;
        Ok(found.is_some())
    }

    /// The variables that turn every filter the settings name off for one Git command, after any
    /// settings the environment already gives. Git compares a file whose recorded time and size
    /// tell it nothing by its content, through the file's filter, in `git diff-files` too.
    fn unfiltered(&self) -> Result<Vec<(String, String)>, GitError> {
        let named = self
            .git(&["config", "--name-only", "-z", "--get-regexp", r"^filter\."])?
            .found()?
            .unwrap_or_default();
        // A name TJ would misspell is a filter left on.
        let named = String::from_utf8(named).map_err(GitError::Encoding)?;
        let filters: BTreeSet<&str> = named
            .split('\0')
            .filter_map(|setting| Some(setting.rsplit_once('.')?.0))
            .collect();
        let given = env::var("GIT_CONFIG_COUNT").ok();
        let mut count: usize = given.and_then(|count| count.parse().ok()).unwrap_or(0);
        let mut variables = Vec::new();
        // Not as `-c`, which would end a name at its first `=`.
        for filter in filters {
            for (key, value) in [("clean", ""), ("process", ""), ("required", "false")] {
                variables.push((format!("GIT_CONFIG_KEY_{count}"), format!("{filter}.{key}")));
                variables.push((format!("GIT_CONFIG_VALUE_{count}"), value.to_owned()));
                count += 1;
            }
        }
        variables.push(("GIT_CONFIG_COUNT".to_owned(), count.to_string()));
        Ok(variables)
    }

    /// What `commit` holds at `path`, as `<mode> <type> <object>\t<path>`, or nothing.
    fn entry_at(&self, commit: &Oid, path: &str) -> Result<String, GitError> {
        let entry = self
            .git(&["ls-tree", "-z", commit.as_str(), "--", path])
            .and_then(Answer::printed)?;
        Ok(String::from_utf8_lossy(&entry).into_owned())
    }

    /// Run a query of this repository's history. It ignores replacement objects, and a partial
    /// clone must not contact its promisor remote just to answer it.
    fn git(&self, arguments: &[&str]) -> Result<Answer, GitError> {
        Answer::ask(
            self.command(),
            arguments,
            LOCAL_TIMEOUT,
            self.stop.as_deref(),
        )
    }

    /// Git in this repository, as [`Self::git`] runs it.
    fn command(&self) -> Command {
        let mut git = Command::new("git");
        git.arg("--no-replace-objects")
            .arg("-C")
            .arg(&self.root)
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "");
        git
    }

    /// The commit that `revision` names, if it names one.
    fn commit(&self, revision: &str) -> Result<Option<Oid>, QueryError> {
        let revision = format!("{revision}^{{commit}}");
        self.git(&["rev-parse", "--verify", "--quiet", &revision])
            .and_then(Answer::found)
            .map_err(QueryError::Git)?
            .map(|line| {
                Oid::parse(String::from_utf8_lossy(&line).trim_end()).map_err(QueryError::Oid)
            })
            .transpose()
    }

    /// Whether `descendant`'s history holds `ancestor`.
    fn is_ancestor(&self, ancestor: &Oid, descendant: &Oid) -> Result<bool, GitError> {
        let answer = self
            .git(&[
                "merge-base",
                "--is-ancestor",
                ancestor.as_str(),
                descendant.as_str(),
            ])?
            .found()?;
        Ok(answer.is_some())
    }
}

/// A path that may be in a repository's checkout.
#[ext(PathExt)]
pub(crate) impl Path {
    /// The root of the innermost checkout that holds it, itself included, found by its `.git`
    /// without running Git.
    fn repository(&self) -> Option<&Path> {
        self.ancestors().find(|folder| folder.join(".git").exists())
    }
}

/// How long a fetch, or the question before it, may take.
const NETWORK_TIMEOUT: Duration = Duration::from_mins(10);
/// How long one local Git command may take, such as the checkout of a review's large head.
const LOCAL_TIMEOUT: Duration = Duration::from_mins(10);

/// How many paths one Git command is given, which is as many as a command line takes on any system.
const ARGUMENTS: usize = 100;

/// The variables that point Git at another repository, index, object store or history, as
/// `git rev-parse --local-env-vars` lists them (Git 2.56), without its settings variables.
/// A hook or script can export any of them, and the review's repository must use none: with
/// `GIT_INDEX_FILE`, its checkout would write the developer's index, and with
/// `GIT_ALTERNATE_OBJECT_DIRECTORIES` it would hold the developer's objects.
const REPOSITORY_VARIABLES: [&str; 12] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// A command that runs Git, or a program that does.
#[ext(CommandExt)]
pub(crate) impl Command {
    /// Remove [`REPOSITORY_VARIABLES`], so that the folder the command runs in decides its
    /// repository.
    fn without_repository(&mut self) -> &mut Self {
        for variable in REPOSITORY_VARIABLES {
            self.env_remove(variable);
        }
        self
    }
}

/// The variables a hook or alias sets to point Git at another repository, index or work tree: the
/// part of [`REPOSITORY_VARIABLES`] taken from a client's environment. The rest adjust what Git
/// reads, and a person may set them for a session.
pub const LOCATION_VARIABLES: [&str; 7] = [
    "GIT_COMMON_DIR",
    "GIT_DIR",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_WORK_TREE",
];

/// The paths a pull request changes could not be listed.
#[derive(Debug, Error)]
pub enum ChangeError {
    /// Git could not compare the commits.
    #[error(transparent)]
    Git(GitError),
    /// Git listed a changed file in an unknown form, so its path can't be told.
    #[error("git listed a changed file as {record:?}, not as its line counts and path")]
    Record {
        /// What Git printed for the file.
        record: String,
    },
}

/// The change's binary files could not be written out for the reviewer.
#[derive(Debug, Error)]
pub enum RenderError {
    /// Git could not read the head's files.
    #[error("could not read the files of {head}")]
    Read {
        /// The head.
        head: String,
        /// Why.
        #[source]
        source: GitError,
    },
    /// Git listed a changed file in an unknown form, so it can't be told whether to render it.
    #[error(transparent)]
    Record(UnknownFileError),
    /// Git gave something other than a number for a file's size.
    #[error("what git gave for the size of {object} isn't a size")]
    Size {
        /// The file's object.
        object: String,
        /// Why it is no number.
        #[source]
        source: ParseIntError,
    },
    /// A rendering could not be written.
    #[error("could not write {}", .folder.display())]
    Write {
        /// The folder of renderings.
        folder: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// Ctrl-C, `SIGTERM` or `SIGHUP` stopped Git.
    #[error("the review was stopped while rendering the pull request's binary files")]
    Interrupted,
}

/// The change since an earlier review could not be worked out.
#[derive(Debug, Error)]
pub enum SinceError {
    /// Git could not fetch, compare or diff the commits.
    #[error("could not work out the change since {previous}")]
    Git {
        /// The head the earlier review covered.
        previous: String,
        /// Why.
        #[source]
        source: GitError,
    },
    /// Git listed a changed file in an unknown form, so its path can't be told.
    #[error("git listed a changed file as {record:?}, not as its line counts and path")]
    Record {
        /// What Git printed for the file.
        record: String,
    },
    /// Its diff could not be written.
    #[error("could not write {}", .file.display())]
    Write {
        /// The diff's file.
        file: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// Ctrl-C, `SIGTERM` or `SIGHUP` stopped Git.
    #[error("the review was stopped while working out the change since the last review")]
    Interrupted,
}

/// The review's checkout could not be made from the pull request's commits.
#[derive(Debug, Error)]
pub enum FetchError {
    /// Its folder, or a file in it, could not be written.
    #[error("could not write {}", .folder.display())]
    Folder {
        /// The folder.
        folder: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// Git could not make an empty repository there.
    #[error("could not make a repository for the review")]
    Init(#[source] GitError),
    /// The repository could not be asked where the pull request's head is.
    #[error("could not ask {url} for pull request {pull}")]
    List {
        /// The repository's address.
        url: String,
        /// The pull request, boxed to keep the error small.
        pull: Box<PullRef>,
        /// Why.
        #[source]
        source: GitError,
    },
    /// The head moved after GitHub reported it.
    #[error(
        "pull request {pull} moved while TJ fetched it: GitHub reported {reported}, the repository now has {current}; run tj review again"
    )]
    Moved {
        /// The pull request, boxed to keep the error small.
        pull: Box<PullRef>,
        /// The head GitHub reported.
        reported: String,
        /// What the repository has instead.
        current: String,
    },
    /// Ctrl-C, `SIGTERM` or `SIGHUP` stopped the fetch or the checkout.
    #[error("the review was stopped while fetching or checking out the pull request")]
    Interrupted,
    /// The commits could not be fetched.
    #[error("could not fetch the pull request's commits from {url}")]
    Fetch {
        /// The repository's address.
        url: String,
        /// Why.
        #[source]
        source: GitError,
    },
    /// The merge base could not be asked for.
    #[error("could not find where the pull request left its base")]
    MergeBase(#[source] QueryError),
    /// The head and the base share no commit.
    #[error(
        "the pull request's head {head} and its base {base} share no history, so there is no range to review"
    )]
    Unrelated {
        /// The pull request's head.
        head: String,
        /// Its base branch's head.
        base: String,
    },
    /// The head could not be checked out.
    #[error("could not check out {head}")]
    Checkout {
        /// The commit it was asked for.
        head: String,
        /// Why.
        #[source]
        source: GitError,
    },
    /// The change could not be compared for the reviewer to read.
    #[error("could not compare {range}")]
    Diff {
        /// The commits compared.
        range: String,
        /// Why.
        #[source]
        source: GitError,
    },
    /// The state of the new checkout, which the passes must leave as it is, could not be read.
    #[error("could not read the state of the review's checkout")]
    Status(#[source] GitError),
    /// The new repository could not be opened as a worktree.
    #[error("could not open the review's repository")]
    Open(#[source] DiscoverError),
}

/// The folder of the review's repository, where Git runs none of the hooks or settings that
/// could act on the pull request's files.
#[derive(Debug)]
struct Isolated {
    folder: PathBuf,
}

impl Isolated {
    /// Git in the folder and nowhere else, running no hook and no file monitor: the checkout
    /// holds the pull request's files, and a hook such as one that installs dependencies
    /// would run them.
    fn command(&self) -> Command {
        let mut git = Command::new("git");
        git.arg("-C")
            .arg(&self.folder)
            .args(["-c", "core.fsmonitor=false", "-c"])
            .arg(format!("core.hooksPath={}", self.hooks().display()));
        git
    }

    /// Git in the folder without the developer's global, system or environment settings,
    /// whose filters, such as Git LFS's, would run on the pull request's files. Only the
    /// fetch, in [`Self::network`], uses them, for credentials and address rewrites. It runs
    /// under [`LOCAL_TIMEOUT`] and stops once `interrupted` is set.
    fn run(&self, arguments: &[&str], interrupted: &AtomicBool) -> Result<Answer, GitError> {
        self.given(arguments, Stdio::null(), interrupted)
    }

    /// As [`Self::run`], for a command that reads `input`.
    fn given(
        &self,
        arguments: &[&str],
        input: Stdio,
        interrupted: &AtomicBool,
    ) -> Result<Answer, GitError> {
        let mut git = self.command();
        git.env("GIT_CONFIG_GLOBAL", self.settings())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env_remove("GIT_CONFIG")
            .env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG_PARAMETERS");
        Answer::given(git, arguments, input, LOCAL_TIMEOUT, Some(interrupted))
    }

    /// Git in the folder asking another repository, under a deadline, stopped once `interrupted`
    /// is set, and without asking for a password.
    fn network(&self, arguments: &[&str], interrupted: &AtomicBool) -> Result<Answer, GitError> {
        let mut git = self.command();
        git.env("GIT_TERMINAL_PROMPT", "0");
        Answer::ask(git, arguments, NETWORK_TIMEOUT, Some(interrupted))
    }

    /// A hooks folder that doesn't exist, beside the repository's.
    fn hooks(&self) -> PathBuf {
        self.folder.with_file_name("no-hooks")
    }

    /// An empty settings file, beside the repository's folder.
    fn settings(&self) -> PathBuf {
        self.folder.with_file_name("no-settings")
    }
}

/// The review's checkout: a new repository holding only a pull request's head and its base
/// branch's head, fetched from GitHub and checked out at the head. A reviewer that reads it
/// finds nothing of the developer's clone: no other branch, stash or unpushed commit.
#[derive(Debug)]
pub struct Detached {
    repository: Worktree,
    git: Isolated,
    head: Oid,
    /// What `git status` printed before any pass ran.
    baseline: Vec<u8>,
    /// Once set, stops its Git commands.
    interrupted: Arc<AtomicBool>,
}

impl FetchError {
    /// Whether the head moved after GitHub reported it.
    pub fn is_moved(&self) -> bool {
        matches!(self, Self::Moved { .. })
    }

    /// Whether the connection to the repository failed, so fetching again may work.
    pub fn is_dropped(&self) -> bool {
        matches!(
            self,
            Self::List { source, .. } | Self::Fetch { source, .. } if source.is_dropped()
        )
    }
}

impl Detached {
    /// Make the checkout at `folder` from pull request `pull`, fetched from `url`: its `head` and its
    /// `base` branch's tip, as GitHub reported them. The head must still be the one
    /// GitHub reported. The change from the merge base to the head is written to `diff`,
    /// relative to the checkout's root, for passes that have no shell.
    ///
    /// Every Git command it runs, here and later, stops when `interrupted` is set, except the
    /// check after the last pass that the checkout is unchanged: a stop then only stops the
    /// filing, and its findings still need that check.
    pub fn fetch(
        url: &str,
        pull: &PullRef,
        base: &Base,
        head: &Oid,
        folder: &Path,
        diff: &Path,
        interrupted: &Arc<AtomicBool>,
    ) -> Result<(Candidate, Self), FetchError> {
        fs::create_dir_all(folder).map_err(|source| FetchError::Folder {
            folder: folder.to_owned(),
            source,
        })?;
        let git = Isolated {
            folder: folder.to_owned(),
        };
        let settings = git.settings();
        fs::write(&settings, "").map_err(|source| FetchError::Folder {
            folder: settings,
            source,
        })?;
        let stopped = |error| {
            if interrupted.load(Ordering::SeqCst) {
                FetchError::Interrupted
            } else {
                error
            }
        };
        let init = |arguments: &[&str]| {
            git.run(arguments, interrupted)
                .and_then(Answer::printed)
                .map_err(|source| stopped(FetchError::Init(source)))
        };
        // No template: one could hold hooks.
        init(&["init", "--quiet", "--template="])?;
        // The reviewer's client reads the checkout's Git identity into its context; an empty
        // one here hides the developer's.
        for key in ["user.name", "user.email"] {
            init(&["config", key, ""])?;
        }
        // A symbolic link the pull request commits is checked out as a plain file holding its
        // target, so nothing in the checkout leads outside it.
        init(&["config", "core.symlinks", "false"])?;
        // Your own attributes file could mark the pull request's files binary in its diff.
        let settings = git.settings();
        init(&["config", "core.attributesFile", &settings.to_string_lossy()])?;
        // Your own `core.longpaths` doesn't reach the checkout, and without it Windows refuses
        // a path longer than 260 characters.
        if cfg!(windows) {
            init(&["config", "core.longpaths", "true"])?;
        }
        let pull_head = format!("refs/pull/{}/head", pull.number());
        let listed = git
            .network(&["ls-remote", "--", url, &pull_head], interrupted)
            .and_then(Answer::printed)
            .map_err(|source| {
                stopped(FetchError::List {
                    url: url.to_owned(),
                    pull: Box::new(pull.clone()),
                    source,
                })
            })?;
        let listed = String::from_utf8_lossy(&listed);
        // A pattern matches any ref ending in it, such as a branch `x/refs/pull/7/head`.
        let current = listed
            .lines()
            .find_map(|line| {
                line.split_once('\t')
                    .filter(|(_, name)| *name == pull_head)
                    .map(|(id, _)| id.trim())
            })
            .unwrap_or_default();
        if !current.eq_ignore_ascii_case(head.as_str()) {
            return Err(FetchError::Moved {
                pull: Box::new(pull.clone()),
                reported: head.as_str().to_owned(),
                current: if current.is_empty() {
                    "nothing".to_owned()
                } else {
                    current.to_owned()
                },
            });
        }
        git.network(
            &[
                "fetch",
                "--quiet",
                "--no-tags",
                "--no-write-fetch-head",
                "--",
                url,
                head.as_str(),
                base.tip().as_str(),
            ],
            interrupted,
        )
        .and_then(Answer::printed)
        .map_err(|source| {
            stopped(FetchError::Fetch {
                url: url.to_owned(),
                source,
            })
        })?;
        let found = git
            .run(
                &["merge-base", base.tip().as_str(), head.as_str()],
                interrupted,
            )
            .and_then(Answer::found)
            .map_err(|source| stopped(FetchError::MergeBase(QueryError::Git(source))))?
            .ok_or_else(|| FetchError::Unrelated {
                head: head.as_str().to_owned(),
                base: base.tip().as_str().to_owned(),
            })?;
        let merge_base = Oid::parse(String::from_utf8_lossy(&found).trim_end())
            .map_err(|source| FetchError::MergeBase(QueryError::Oid(source)))?;
        let candidate = Candidate::new(base.name().to_owned(), merge_base, head.clone());
        git.run(
            &["checkout", "--quiet", "--detach", head.as_str()],
            interrupted,
        )
        .and_then(Answer::printed)
        .map_err(|source| {
            stopped(FetchError::Checkout {
                head: head.as_str().to_owned(),
                source,
            })
        })?;
        // Attributes come from the merge base, so a `.gitattributes` the pull request adds
        // can't mark its own changes binary and hide them from the diff. A path of other than
        // ASCII is named as it is, not in octal; Git still quotes one with a quote, a
        // backslash or a control character.
        let printed = git
            .run(
                &[
                    "-c",
                    "core.quotePath=false",
                    "--attr-source",
                    candidate.merge_base().as_str(),
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--ignore-submodules=none",
                    &candidate.range(),
                ],
                interrupted,
            )
            .and_then(Answer::printed)
            .map_err(|source| {
                stopped(FetchError::Diff {
                    range: candidate.range(),
                    source,
                })
            })?;
        let written = folder.join(diff);
        fs::write(&written, printed).map_err(|source| FetchError::Folder {
            folder: written,
            source,
        })?;
        let mut detached = Self {
            repository: Worktree::discover_until(folder, Arc::clone(interrupted))
                .map_err(|source| stopped(FetchError::Open(source)))?,
            git,
            head: head.clone(),
            baseline: Vec::new(),
            interrupted: Arc::clone(interrupted),
        };
        // Line endings or a filter can show files as changed before any pass runs.
        detached.baseline = detached
            .status(interrupted)
            .map_err(|source| stopped(FetchError::Status(source)))?;
        Ok((candidate, detached))
    }

    /// Where it is.
    pub fn root(&self) -> &Path {
        &self.repository.root
    }

    /// The repository, to read the pull request's change and its base's files.
    pub fn repository(&self) -> &Worktree {
        &self.repository
    }

    /// Every path `candidate` touches: a rename counts its old path and its new one.
    /// Git runs isolated from your settings and the system's attributes, as for the diff, so
    /// both list the same files as binary.
    pub fn change(&self, candidate: &Candidate) -> Result<Change, ChangeError> {
        // Attributes come from the merge base, as for the review's diff, so the pull request
        // can't choose which of its files read as binary.
        let listed = self
            .git
            .run(
                &[
                    "--attr-source",
                    candidate.merge_base().as_str(),
                    "diff",
                    "--numstat",
                    "--no-renames",
                    "--ignore-submodules=none",
                    "-z",
                    candidate.merge_base().as_str(),
                    candidate.head().as_str(),
                ],
                &self.interrupted,
            )
            .and_then(Answer::printed)
            .map_err(ChangeError::Git)?;
        let mut paths = Vec::new();
        let mut binary = Vec::new();
        // Each record is `<added>\t<deleted>\t<path>`, with `-` counts for a binary file.
        for record in listed
            .split(|&byte| byte == 0)
            .filter(|record| !record.is_empty())
        {
            let mut fields = record.splitn(3, |&byte| byte == b'\t');
            let (Some(added), Some(_), Some(path)) = (fields.next(), fields.next(), fields.next())
            else {
                return Err(ChangeError::Record {
                    record: String::from_utf8_lossy(record).into_owned(),
                });
            };
            let shown = String::from_utf8_lossy(path).into_owned();
            if added == b"-" {
                binary.push(shown.clone());
            }
            paths.push(shown);
        }
        Ok(Change::new(paths).with_binary(binary))
    }

    /// Each file `candidate` adds or changes, as its head holds it, but for content that the base
    /// branch's `tip` already holds there. What a file gained is told only where `asks` its path.
    pub fn contents(
        &self,
        candidate: &Candidate,
        tip: &Oid,
        asks: impl Fn(&str) -> bool,
    ) -> Result<Vec<Content>, ContentsError> {
        let from = |base: &Oid| {
            let listed = self
                .git
                .run(&RawFile::listing(base, candidate.head()), &self.interrupted)
                .and_then(Answer::printed)?;
            Ok::<_, ContentsError>(RawFile::parse(&listed)?)
        };
        let unheld = from(tip)?;
        let unheld: HashSet<(&str, &str)> = unheld
            .iter()
            .map(|file| (file.path.as_str(), file.object.as_str()))
            .collect();
        let mut files = from(candidate.merge_base())?;
        files.retain(|file| unheld.contains(&(file.path.as_str(), file.object.as_str())));
        RawFile::contents(&files, asks, |arguments, input| {
            self.git.given(arguments, input.into(), &self.interrupted)
        })
    }

    /// `change`, with each of its binary files the head holds written out as escaped text
    /// under [`RENDERINGS`], so the reviewer can read what the diff can't show: a text file
    /// with a NUL byte reads as text. One over [`RENDERING_LIMIT`] goes unrendered, and one
    /// whose content `candidate`'s merge base holds, as a moved file's, needs no rendering.
    ///
    /// # Errors
    ///
    /// [`RenderError::Read`] when Git can't read a file, [`RenderError::Record`] or
    /// [`RenderError::Size`] when it describes one in an unknown form,
    /// [`RenderError::Interrupted`] when a stop ended Git, or [`RenderError::Write`] when a
    /// rendering can't be written. Each happens before `pending`.
    pub fn render(&self, candidate: &Candidate, change: Change) -> Result<Change, RenderError> {
        let root = self.root();
        let failed = |source| {
            if self.interrupted.load(Ordering::SeqCst) {
                RenderError::Interrupted
            } else {
                RenderError::Read {
                    head: self.head.as_str().to_owned(),
                    source,
                }
            }
        };
        let folder = root.join(RENDERINGS);
        let mut renderings = Vec::new();
        let mut oversized = Vec::new();
        if change.binary().is_empty() {
            return Ok(change);
        }
        // Content the base already holds, as a moved file's is, was reviewed when it got there.
        let held = self
            .git
            .run(
                &[
                    "ls-tree",
                    "-r",
                    "-z",
                    "--format=%(objectname) %(path)",
                    candidate.merge_base().as_str(),
                ],
                &self.interrupted,
            )
            .and_then(Answer::printed)
            .map_err(failed)?;
        // `<object> <path>`, the first path holding each object.
        let mut holders: HashMap<&[u8], String> = HashMap::new();
        for entry in held.split(|&byte| byte == 0) {
            if let Some(space) = entry.iter().position(|&byte| byte == b' ') {
                holders
                    .entry(&entry[..space])
                    .or_insert_with(|| String::from_utf8_lossy(&entry[space + 1..]).into_owned());
            }
        }
        let mut held = Vec::new();
        // Files are read by object, since a name that isn't UTF-8 reaches TJ altered.
        let raw = self
            .git
            .run(
                &[
                    "diff",
                    "--raw",
                    "--no-abbrev",
                    "--no-renames",
                    "--ignore-submodules=none",
                    "-z",
                    candidate.merge_base().as_str(),
                    candidate.head().as_str(),
                ],
                &self.interrupted,
            )
            .and_then(Answer::printed)
            .map_err(failed)?;
        let binary: HashSet<&str> = change.binary().iter().map(String::as_str).collect();
        let files = RawFile::parse(&raw).map_err(RenderError::Record)?;
        // A deleted file shows as it goes, and a submodule is no file.
        for file in files.into_iter().filter(RawFile::is_file) {
            let RawFile { path, object, .. } = file;
            if !binary.contains(path.as_str()) {
                continue;
            }
            if let Some(from) = holders.get(object.as_bytes()) {
                held.push(Held::new(path, from.clone()));
                continue;
            }
            let size = self
                .git
                .run(&["cat-file", "-s", &object], &self.interrupted)
                .and_then(Answer::line)
                .map_err(failed)?;
            let size: u64 = size.parse().map_err(|source| RenderError::Size {
                object: object.clone(),
                source,
            })?;
            if size > RENDERING_LIMIT {
                oversized.push(path);
                continue;
            }
            let bytes = self
                .git
                .run(&["cat-file", "blob", &object], &self.interrupted)
                .and_then(Answer::printed)
                .map_err(failed)?;
            let file = format!("{RENDERINGS}/{}.txt", renderings.len());
            fs::create_dir_all(&folder)
                .and_then(|()| fs::write(root.join(&file), bytes.escaped()))
                .map_err(|source| RenderError::Write {
                    folder: folder.clone(),
                    source,
                })?;
            renderings.push(Rendering::new(path, file));
        }
        Ok(change
            .with_renderings(renderings, oversized)
            .with_held(held))
    }

    /// What changed since `record`'s head `P` to `candidate`'s head: the
    /// diff from `P` moved onto today's merge base, written to `diff` relative to the checkout's
    /// root unless it is empty, and the lines it touches. `git merge-tree` moves `P` onto the
    /// base, so a merge of the base branch drops out, and writes only a tree, so the checkout needs no Git identity.
    /// `None` when there is no such change to read: the pull request has another base branch
    /// than the record's, `P` isn't in the head's history, as after a
    /// rebase, the record's merge base isn't in today's, as after a retarget, or `P` doesn't
    /// move onto the base cleanly. The review then reads the whole pull request again.
    pub fn since(
        &self,
        record: &Record,
        candidate: &Candidate,
        diff: &Path,
    ) -> Result<Option<Since>, SinceError> {
        if record.base() != candidate.base() {
            return Ok(None);
        }
        let previous = record.head();
        let failed = |source| {
            if self.interrupted.load(Ordering::SeqCst) {
                SinceError::Interrupted
            } else {
                SinceError::Git {
                    previous: previous.as_str().to_owned(),
                    source,
                }
            }
        };
        let git = |arguments: &[&str]| self.git.run(arguments, &self.interrupted);
        let commit = format!("{}^{{commit}}", previous.as_str());
        // `cat-file -e` fails, 128 or 1, for a commit this repository lacks. The fetch brought
        // the head's whole history, so a missing commit isn't in it, as after a rebase.
        let present = git(&["cat-file", "-e", &commit])
            .map_err(failed)?
            .output
            .status
            .success();
        if !present {
            return Ok(None);
        }
        // `--is-ancestor` exits 1 for no, and 128 for a commit this repository lacks.
        let holds = |ancestor: &Oid, descendant: &Oid| -> Result<bool, SinceError> {
            let answer = git(&[
                "merge-base",
                "--is-ancestor",
                ancestor.as_str(),
                descendant.as_str(),
            ])
            .map_err(failed)?;
            Ok(answer.output.status.success())
        };
        if !holds(previous, candidate.head())?
            || !holds(record.merge_base(), candidate.merge_base())?
        {
            return Ok(None);
        }
        // Merge attributes come from the merge base, as the diffs' do, so the pull request's own
        // `.gitattributes` can't make a conflicted merge look clean.
        let attributes = candidate.merge_base().as_str();
        let Some(merged) = git(&[
            "--attr-source",
            attributes,
            "merge-tree",
            "--write-tree",
            previous.as_str(),
            candidate.merge_base().as_str(),
        ])
        .and_then(Answer::found)
        .map_err(failed)?
        else {
            // Exit status 1: `P` doesn't move onto the base without conflicts.
            return Ok(None);
        };
        let Ok(tree) = Oid::parse(
            String::from_utf8_lossy(&merged)
                .lines()
                .next()
                .unwrap_or_default(),
        ) else {
            return Ok(None);
        };
        let printed = git(&[
            "-c",
            "core.quotePath=false",
            "--attr-source",
            attributes,
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=none",
            tree.as_str(),
            candidate.head().as_str(),
        ])
        .and_then(Answer::printed)
        .map_err(failed)?;
        let listed = git(&[
            "--attr-source",
            attributes,
            "diff",
            "--numstat",
            "--no-renames",
            "--ignore-submodules=none",
            "-z",
            tree.as_str(),
            candidate.head().as_str(),
        ])
        .and_then(Answer::printed)
        .map_err(failed)?;
        let mut hunks = Hunks::default();
        // Each record is `<added>\t<deleted>\t<path>`; each path's hunks are read on their own,
        // so a path's own text can't pass for another's header.
        for record in listed
            .split(|&byte| byte == 0)
            .filter(|record| !record.is_empty())
        {
            let Some(path) = record.splitn(3, |&byte| byte == b'\t').nth(2) else {
                return Err(SinceError::Record {
                    record: String::from_utf8_lossy(record).into_owned(),
                });
            };
            let path = String::from_utf8_lossy(path).into_owned();
            let literal = format!(":(literal){path}");
            let one = git(&[
                "--attr-source",
                attributes,
                "diff",
                "-U0",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--ignore-submodules=none",
                tree.as_str(),
                candidate.head().as_str(),
                "--",
                &literal,
            ])
            .and_then(Answer::printed)
            .map_err(failed)?;
            hunks.read(&path, &String::from_utf8_lossy(&one));
        }
        // With nothing changed, a round that reads the whole pull request finds no empty diff.
        if !hunks.is_empty() {
            let file = self.root().join(diff);
            fs::write(&file, printed).map_err(|source| SinceError::Write { file, source })?;
        }
        Ok(Some(Since::new(
            previous.clone(),
            record.round(),
            tree,
            hunks,
        )))
    }

    /// Every changed, added and ignored file, stopped once `stop` is set.
    fn status(&self, stop: &AtomicBool) -> Result<Vec<u8>, GitError> {
        self.git
            .run(
                &[
                    "status",
                    "--porcelain",
                    "--untracked-files=all",
                    "--ignored",
                ],
                stop,
            )
            .and_then(Answer::printed)
    }
}

impl Checkout for Detached {
    fn folder(&self) -> Vec<String> {
        let root = self.root();
        let mut spellings = vec![root.display().to_string()];
        if let Ok(canonical) = fs::canonicalize(root) {
            spellings.push(canonical.display().to_string());
        }
        spellings
    }

    fn require_unchanged(&self, stage: Stage) -> Result<(), CheckoutError> {
        let unread = |source: GitError| match source {
            GitError::Interrupted { .. } => CheckoutError::Interrupted,
            source => CheckoutError::Unreadable(source.into()),
        };
        // Git runs in its own process group, where the terminal's Ctrl-C doesn't reach it, so
        // only the flag can stop it.
        let never = AtomicBool::new(false);
        let stop = match stage {
            Stage::First if self.interrupted.load(Ordering::SeqCst) => {
                return Err(CheckoutError::Interrupted);
            }
            Stage::First => &*self.interrupted,
            Stage::Last => &never,
        };
        let head = self
            .git
            .run(&["rev-parse", "HEAD"], stop)
            .and_then(Answer::line)
            .map_err(unread)?;
        let status = self.status(stop).map_err(unread)?;
        if !head.eq_ignore_ascii_case(self.head.as_str()) || status != self.baseline {
            return Err(CheckoutError::Changed);
        }
        Ok(())
    }
}

/// The longest line a rendering holds, in characters: a longer one is broken where `⏎` ends
/// it, so a reviewer's Read can take it in parts.
const RENDERED_WIDTH: usize = 2_000;
/// How many of one control character in a row a rendering escapes one by one: a longer run
/// is its escape and its count, such as `\u{0}×4096`.
const RUN: usize = 8;

/// A binary file's bytes, as a reviewer reads them.
#[ext(SliceExt)]
impl [u8] {
    /// What `git cat-file --batch` printed, as the text of each object it found, by its ID. `None`
    /// where it isn't that.
    fn objects(&self) -> Option<HashMap<String, String>> {
        let mut texts = HashMap::new();
        let mut rest = self;
        while let Some(end) = rest.iter().position(|&byte| byte == b'\n') {
            let head = str::from_utf8(&rest[..end]).ok()?;
            rest = &rest[end + 1..];
            // An object the clone lacks, as a partial one may, is `<id> missing`.
            if let [object, _, size] = head.split(' ').collect::<Vec<_>>()[..] {
                let (text, after) = rest.split_at_checked(size.parse().ok()?)?;
                texts.insert(
                    object.to_owned(),
                    String::from_utf8_lossy(text).into_owned(),
                );
                rest = after.strip_prefix(b"\n")?;
            }
        }
        Some(texts)
    }

    /// The bytes as text: invalid UTF-8 as U+FFFD, each control character other than a line
    /// break or tab as an escape, so a NUL shows as `\u{0}`, a run of one as its escape and
    /// count, and no line over [`RENDERED_WIDTH`].
    fn escaped(&self) -> String {
        let text = String::from_utf8_lossy(self);
        let line = |line: &str| {
            let mut pieces = Vec::new();
            let mut chars = line.chars().peekable();
            while let Some(c) = chars.next() {
                pieces.push(if c.is_control() && c != '\t' {
                    let mut count = 1;
                    while chars.next_if_eq(&c).is_some() {
                        count += 1;
                    }
                    let escape = c.escape_default().to_string();
                    if count > RUN {
                        format!("{escape}×{count}")
                    } else {
                        escape.repeat(count)
                    }
                } else {
                    c.to_string()
                });
            }
            let sizes: Vec<usize> = pieces.iter().map(|piece| piece.chars().count()).collect();
            if sizes.iter().sum::<usize>() <= RENDERED_WIDTH {
                return pieces.concat();
            }
            let mut rendered = String::new();
            let mut width = 0;
            for (piece, size) in pieces.iter().zip(sizes) {
                // Room is kept for the `⏎` that ends a broken line.
                if width > 0 && width + size >= RENDERED_WIDTH {
                    rendered.push_str("⏎\n");
                    width = 0;
                }
                rendered.push_str(piece);
                width += size;
            }
            rendered
        };
        text.split('\n').map(line).collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_location_variable_is_a_repository_variable() {
        assert!(
            LOCATION_VARIABLES
                .iter()
                .all(|name| REPOSITORY_VARIABLES.contains(name))
        );
    }

    #[test]
    fn a_rendering_escapes_control_bytes_counts_their_runs_and_breaks_long_lines() {
        assert_eq!(b"a\0b\tc\n".escaped(), "a\\u{0}b\tc\n");
        let mut padded = b"head".to_vec();
        padded.extend([0; 4096]);
        assert_eq!(padded.escaped(), "head\\u{0}×4096");
        assert_eq!([0u8; 3].escaped(), "\\u{0}\\u{0}\\u{0}");

        let rendered = "x".repeat(RENDERED_WIDTH * 2 + 5).as_bytes().escaped();
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], format!("{}⏎", "x".repeat(RENDERED_WIDTH - 1)));
        assert!(
            lines
                .iter()
                .all(|line| line.chars().count() <= RENDERED_WIDTH)
        );
        assert_eq!(lines[2], "x".repeat(7));
        let full = "x".repeat(RENDERED_WIDTH);
        assert_eq!(full.as_bytes().escaped(), full);
    }

    #[test]
    fn a_stop_ends_only_the_check_after_the_first_pass() {
        let folder = tempfile::tempdir().unwrap();
        let git = |arguments: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(folder.path())
                .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
                .args(["-c", "commit.gpgsign=false"])
                .args(arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "start"]);
        let never = Arc::new(AtomicBool::new(false));
        let mut detached = Detached {
            repository: Worktree::discover_until(folder.path(), Arc::clone(&never)).unwrap(),
            git: Isolated {
                folder: folder.path().to_owned(),
            },
            head: Oid::parse(git(&["rev-parse", "HEAD"]).trim()).unwrap(),
            baseline: Vec::new(),
            interrupted: Arc::new(AtomicBool::new(true)),
        };
        detached.baseline = detached.status(&never).unwrap();

        assert!(matches!(
            detached.require_unchanged(Stage::First),
            Err(CheckoutError::Interrupted)
        ));
        assert!(detached.require_unchanged(Stage::Last).is_ok());
    }
}
