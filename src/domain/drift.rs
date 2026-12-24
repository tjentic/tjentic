//! When a session's own conversation drifts into separate work: a change in another repository, a
//! second branch in its own, an investigation elsewhere, or more text than one item needs.

/// Finding the repository that holds a folder.
pub mod ports;
/// What a shell command or a file tool's path touches.
mod reading;

use std::{
    fmt,
    path::{Path, PathBuf},
};

use strum::Display;

use super::forge;
use ports::Repositories;
use reading::{Branch, Reader, Touched};

/// The size of the first notice about size, in tokens.
const FIRST_SIZE: u64 = 300_000;
/// How far apart the notices about size are after it, in tokens.
const SIZE_STEP: u64 = 100_000;
/// How many commands against other repositories draw a notice after a delegation, or at first.
const FIRST_BUDGET: u32 = 3;
/// How many draw the next one after a notice.
const NEXT_BUDGET: u32 = 10;

/// One thing the main conversation did, in the folder its client recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The folder the conversation was in.
    pub folder: PathBuf,
    /// The branch checked out in that folder, or `None` for a detached one or outside Git.
    pub branch: Option<String>,
    /// What it did.
    pub action: Action,
}

/// What the main conversation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// It ran this shell command.
    Runs(String),
    /// It read or searched this path.
    Reads(PathBuf),
    /// It changed the file at this path.
    Edits(PathBuf),
    /// It gave work to a subagent.
    Delegates,
    /// It called a tool no rule reads.
    Calls,
    /// It sent this many tokens to the model.
    Holds(u64),
}

impl Action {
    /// Whether it is a tool call.
    pub fn is_call(&self) -> bool {
        !matches!(self, Self::Holds(_))
    }
}

/// A clone on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    git_dir: PathBuf,
    names: Vec<forge::Repository>,
}

impl Repository {
    /// The clone whose worktrees share `git_dir`, and whose remotes have these `names`.
    pub fn new(git_dir: PathBuf, names: Vec<forge::Repository>) -> Self {
        Self { git_dir, names }
    }

    /// Whether both are the same clone.
    fn is_clone(&self, other: &Self) -> bool {
        self.git_dir == other.git_dir
    }

    /// Whether `place` names this repository, or may: one whose owner has a repository here and
    /// whose own name can't be known.
    fn may_be(&self, place: &Place) -> bool {
        match place {
            Place::Clone(other) => self.is_clone(other),
            Place::Named(other) => self.names.iter().any(|name| name.is(other)),
            Place::Partly { owner, .. } => self
                .names
                .iter()
                .any(|name| name.owner().eq_ignore_ascii_case(owner)),
        }
    }
}

/// Its folder's name.
impl fmt::Display for Repository {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let folder = match self.git_dir.parent() {
            Some(root) if self.git_dir.ends_with(".git") => root,
            _ => &self.git_dir,
        };
        let name = folder.file_name().unwrap_or(folder.as_os_str());
        write!(f, "{}", Path::new(name).display())
    }
}

/// A repository other than the session's own, as a command addressed it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    /// By a folder in a clone of it.
    Clone(Repository),
    /// By its name on GitHub.
    Named(forge::Repository),
    /// By a name whose repository part holds a variable.
    Partly {
        /// Its owner.
        owner: String,
        /// The name as the command wrote it.
        text: String,
    },
}

impl Place {
    /// Whether both are the same repository, as far as their names tell.
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Clone(one), Self::Clone(two)) => {
                one.is_clone(two)
                    || one
                        .names
                        .iter()
                        .any(|name| two.names.iter().any(|other| name.is(other)))
            }
            (Self::Clone(clone), Self::Named(name)) | (Self::Named(name), Self::Clone(clone)) => {
                clone.names.iter().any(|own| own.is(name))
            }
            (Self::Named(one), Self::Named(two)) => one.is(two),
            (Self::Partly { text: one, .. }, Self::Partly { text: two, .. }) => one == two,
            _ => false,
        }
    }

    /// Add this one to `places` unless it is there.
    fn join(self, places: &mut Vec<Self>) {
        if !places.iter().any(|place| place.is(&self)) {
            places.push(self);
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Clone(repository) => repository.fmt(f),
            Self::Named(name) => name.fmt(f),
            Self::Partly { text, .. } => f.write_str(text),
        }
    }
}

/// A change a command starts in a repository.
#[derive(Debug, Clone, PartialEq, Eq, Display)]
pub enum Change {
    /// It creates this branch.
    #[strum(to_string = "a new branch, {0}")]
    Branch(String),
    /// It commits.
    #[strum(to_string = "a commit")]
    Commit,
    /// It pushes.
    #[strum(to_string = "a push")]
    Push,
    /// It opens a pull request.
    #[strum(to_string = "a pull request")]
    PullRequest,
    /// It edits the file of this name.
    #[strum(to_string = "an edit to {0}")]
    Edit(String),
}

/// What TJ tells a conversation that starts separate work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// It changes another repository.
    Elsewhere {
        /// The other repository.
        repository: String,
        /// What it does there.
        change: Change,
        /// The session's repository.
        own: String,
    },
    /// It starts a second branch in its own repository.
    SecondBranch {
        /// The branches it already works on.
        branches: Vec<String>,
        /// The new one.
        new: String,
    },
    /// It keeps reading other repositories.
    Investigation {
        /// How many commands it ran against them.
        commands: u32,
        /// The other repositories.
        repositories: Vec<String>,
        /// The session's repository.
        own: String,
    },
    /// It holds this many tokens.
    Size(u64),
}

impl Notice {
    /// A short name for this kind of notice, which stays the same when the text changes.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Elsewhere { .. } => "elsewhere",
            Self::SecondBranch { .. } => "second-branch",
            Self::Investigation { .. } => "investigation",
            Self::Size(_) => "size",
        }
    }
}

/// The text the conversation is given.
impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Elsewhere {
                repository,
                change,
                own,
            } => write!(
                f,
                "This conversation started a change in {repository} ({change}), which isn't this session's repository, {own}. That is separate work: run it in a subagent, or hand it off with tj handoff, and keep this conversation for the session's own work."
            ),
            Self::SecondBranch { branches, new } => write!(
                f,
                "This conversation already works on {}, and {new} is a second branch. That is separate work: build it in a subagent, or hand it off with tj handoff.",
                branches.join(", ")
            ),
            Self::Investigation {
                commands,
                repositories,
                own,
            } => write!(
                f,
                "This conversation has run {commands} commands against {}, outside this session's repository, {own}. Run that investigation in a subagent and keep only its answer here.",
                repositories.join(", ")
            ),
            Self::Size(tokens) => write!(
                f,
                "This conversation now holds {}k tokens. Run further reading, builds and reviews in subagents, so it holds only the session's own work.",
                tokens / 1000
            ),
        }
    }
}

/// How many tokens the conversation holds, and when to say so next.
#[derive(Debug)]
struct Size {
    held: u64,
    next: u64,
}

impl Size {
    fn observe(&mut self, tokens: u64) -> Option<Notice> {
        if tokens == 0 {
            return None;
        }
        // A fall below 70% is a compaction, after which the notices start over.
        if tokens.saturating_mul(10) < self.held.saturating_mul(7) {
            self.next = Self::after(tokens).max(FIRST_SIZE);
        }
        self.held = tokens;
        (tokens >= self.next).then(|| {
            self.next = Self::after(tokens);
            Notice::Size(tokens)
        })
    }

    /// The first step above `tokens`.
    fn after(tokens: u64) -> u64 {
        (tokens / SIZE_STEP + 1).saturating_mul(SIZE_STEP)
    }
}

/// The conversation's commands against other repositories since it last delegated or was told.
#[derive(Debug)]
struct Outside {
    commands: u32,
    /// How many commands draw the next notice.
    budget: u32,
    /// The repositories those commands addressed.
    seen: Vec<Place>,
    /// The repositories it was told it changes, since it last delegated.
    told: Vec<Place>,
}

impl Outside {
    fn new() -> Self {
        Self {
            commands: 0,
            budget: FIRST_BUDGET,
            seen: Vec::new(),
            told: Vec::new(),
        }
    }

    fn observe(
        &mut self,
        places: Vec<Place>,
        changes: Vec<(Place, Change)>,
        own: &Repository,
    ) -> Option<Notice> {
        if !places.is_empty() {
            self.commands += 1;
        }
        for place in places {
            place.join(&mut self.seen);
        }
        let notice = if let Some((place, change)) = changes
            .into_iter()
            .find(|(place, _)| !self.told.iter().any(|told| told.is(place)))
        {
            let repository = place.to_string();
            self.told.push(place);
            Notice::Elsewhere {
                repository,
                change,
                own: own.to_string(),
            }
        } else if self.commands >= self.budget {
            Notice::Investigation {
                commands: self.commands,
                repositories: self.seen.iter().map(ToString::to_string).collect(),
                own: own.to_string(),
            }
        } else {
            return None;
        };
        self.commands = 0;
        self.budget = NEXT_BUDGET;
        self.seen.clear();
        Some(notice)
    }
}

/// What a session's main conversation has worked on so far.
#[derive(Debug)]
pub struct Course<R> {
    repositories: R,
    /// The user's home folder, which `~` names in a command.
    home: Option<PathBuf>,
    /// The first folder the conversation was in.
    start: Option<PathBuf>,
    /// The repository that holds it.
    own: Option<Repository>,
    /// The branches it works on in that repository.
    branches: Vec<String>,
    outside: Outside,
    size: Size,
}

impl<R: Repositories> Course<R> {
    /// A conversation that has done nothing yet.
    pub fn new(repositories: R, home: Option<PathBuf>) -> Self {
        Self {
            repositories,
            home,
            start: None,
            own: None,
            branches: Vec::new(),
            outside: Outside::new(),
            size: Size {
                held: 0,
                next: FIRST_SIZE,
            },
        }
    }

    /// Follow the conversation's next `step`, and return what to tell it, if anything. Until its
    /// first folder is in a repository, only its size draws a notice.
    pub fn observe(&mut self, step: &Step) -> Vec<Notice> {
        let start = self.start.get_or_insert_with(|| step.folder.clone());
        match &step.action {
            Action::Holds(tokens) => return self.size.observe(*tokens).into_iter().collect(),
            Action::Delegates => {
                self.outside = Outside::new();
                return Vec::new();
            }
            Action::Calls => return Vec::new(),
            Action::Runs(_) | Action::Reads(_) | Action::Edits(_) => {}
        }
        if self.own.is_none() {
            self.own = self.repositories.holding(start);
        }
        let Some(own) = &self.own else {
            return Vec::new();
        };
        let mut reader = Reader::new(&mut self.repositories, own, self.home.as_deref());
        let Touched {
            places,
            changes,
            branches,
        } = match &step.action {
            Action::Runs(command) => reader.command(command, &step.folder),
            Action::Reads(path) => reader.file(path, None),
            Action::Edits(path) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                reader.file(
                    path,
                    Some(Change::Edit(name.to_string_lossy().into_owned())),
                )
            }
            Action::Delegates | Action::Calls | Action::Holds(_) => Touched::default(),
        };
        let mut notices = Vec::new();
        for branch in branches {
            let (name, created) = match branch {
                Branch::CheckedOut => (step.branch.clone(), false),
                Branch::New(name) => (Some(name), true),
            };
            let Some(name) = name.filter(|name| !self.branches.contains(name)) else {
                continue;
            };
            if created && !self.branches.is_empty() {
                notices.push(Notice::SecondBranch {
                    branches: self.branches.clone(),
                    new: name.clone(),
                });
            }
            self.branches.push(name);
        }
        notices.extend(self.outside.observe(places, changes, own));
        notices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folder that holds every clone, absolute on this platform.
    const WORK: &str = if cfg!(windows) { "C:/work" } else { "/work" };

    /// The clones `own`, `dev` and `rust` under [`WORK`], `own` with a worktree outside it.
    struct Fake;

    impl Repositories for Fake {
        fn holding(&mut self, path: &Path) -> Option<Repository> {
            let folder = path.strip_prefix(WORK).ok()?.components().next()?;
            let folder = folder.as_os_str().to_str()?;
            let (clone, name) = match folder {
                "own" | "own-tree" => ("own", "tools/own"),
                "dev" => ("dev", "publisher/dev"),
                "rust" => ("rust", "publisher/rust"),
                _ => return None,
            };
            Some(Repository::new(
                Path::new(WORK).join(clone).join(".git"),
                vec![forge::Repository::parse(name).unwrap()],
            ))
        }
    }

    fn course() -> Course<Fake> {
        Course::new(Fake, Some(PathBuf::from(WORK)))
    }

    /// `action` in the session's own clone, on `fix/own`.
    fn step(action: Action) -> Step {
        Step {
            folder: Path::new(WORK).join("own"),
            branch: Some("fix/own".to_owned()),
            action,
        }
    }

    impl Course<Fake> {
        /// What `command` draws in the session's own clone, where `{}` is [`WORK`].
        fn run(&mut self, command: &str) -> Vec<Notice> {
            self.observe(&step(Action::Runs(command.replace("{}", WORK))))
        }

        fn hold(&mut self, tokens: u64) -> Vec<Notice> {
            self.observe(&step(Action::Holds(tokens)))
        }
    }

    fn elsewhere(repository: &str, change: Change) -> Vec<Notice> {
        vec![Notice::Elsewhere {
            repository: repository.to_owned(),
            change,
            own: "own".to_owned(),
        }]
    }

    fn second_branch(branches: &[&str], new: &str) -> Vec<Notice> {
        vec![Notice::SecondBranch {
            branches: branches.iter().map(|&branch| branch.to_owned()).collect(),
            new: new.to_owned(),
        }]
    }

    #[test]
    fn work_on_the_sessions_own_branch_draws_nothing() {
        let mut course = course();
        for command in [
            "git worktree add -q -b fix/own .worktrees/own origin/main; cd .worktrees/own; git log",
            "cd {}/own/.worktrees/own; git add -A src; git commit -m message; git push -q -u origin fix/own",
            "gh pr create --base main <<E\ncd {}/dev && git commit\nE\n",
            "gh pr checks 630 -R tools/own; gh api repos/Tools/Own/issues/1",
            "git -C {}/own-tree status; cat {}/own/README.md; cd /elsewhere",
            "git worktree add --detach -b x ../check origin/main; git checkout fix/own -- src",
        ] {
            for _ in 0..4 {
                assert_eq!(course.run(command), [], "{command}");
            }
        }
    }

    #[test]
    fn a_branch_created_after_another_is_worked_on_is_a_second_one() {
        for command in [
            "git worktree add -b fix/two .worktrees/two \"2>&1\"",
            "git fetch -q; git worktree add -q -B fix/two ../two origin/main",
            "git switch -c fix/two",
            "git checkout -b fix/two origin/main && git push",
            "git -c advice.detachedHead=false \\\n  switch --create fix/two",
        ] {
            let mut course = course();
            assert_eq!(course.run("git commit -m message"), []);
            assert_eq!(
                course.run(command),
                second_branch(&["fix/own"], "fix/two"),
                "{command}"
            );
            assert_eq!(course.run(command), [], "it says so once: {command}");
            assert_eq!(
                course.run("git switch -c fix/three"),
                second_branch(&["fix/own", "fix/two"], "fix/three")
            );
        }
    }

    #[test]
    fn a_commit_counts_only_for_the_branch_it_lands_on() {
        // On the branch the same command creates, in another worktree, where a variable says,
        // and on a detached one: none works on the branch the session was on.
        for command in [
            "git switch -c fix/first && git commit -m message",
            "cd {}/own-tree && git commit -m message; git switch -c fix/first",
            "cd $D && git commit -m message; cd {}/own; git switch -c fix/first",
        ] {
            assert_eq!(course().run(command), [], "{command}");
        }
        let mut course = course();
        let mut detached = step(Action::Runs("git commit -m message".to_owned()));
        detached.branch = None;
        assert_eq!(course.observe(&detached), []);
        assert_eq!(course.run("git switch -c fix/first"), []);
    }

    #[test]
    fn a_change_in_another_repository_is_told_at_once() {
        let branch = |name: &str| Change::Branch(name.to_owned());
        for (command, repository, change) in [
            (
                "cd {}/dev; git worktree add -q -b fix/x .worktrees/x; git commit -m message",
                "dev",
                branch("fix/x"),
            ),
            (
                "cd ../dev/.worktrees/x\ngit diff\ngit commit -m \"$(cat <<'EOF'\nIt's done\nEOF\n)\"",
                "dev",
                Change::Commit,
            ),
            ("git -C ../dev push -q origin HEAD:x", "dev", Change::Push),
            (
                "cd ~/rust && gh pr create --fill",
                "rust",
                Change::PullRequest,
            ),
            (
                "gh pr create \\\n  -R publisher/rust --title x",
                "publisher/rust",
                Change::PullRequest,
            ),
            (
                "GH_TOKEN=x gh pr create --repo=https://github.com/publisher/rust.git",
                "publisher/rust",
                Change::PullRequest,
            ),
        ] {
            assert_eq!(
                course().run(command),
                elsewhere(repository, change),
                "{command}"
            );
        }
    }

    /// Git's shell, which Claude uses on Windows, writes a drive as a folder.
    #[cfg(windows)]
    #[test]
    fn a_drive_written_as_a_folder_is_the_same_path() {
        assert_eq!(
            course().run("cd /c/work/dev && git push"),
            elsewhere("dev", Change::Push)
        );
    }

    #[test]
    fn a_change_elsewhere_is_told_once_until_the_next_delegation() {
        let mut course = course();
        assert_eq!(
            course.run("cd {}/dev; git commit -m message"),
            elsewhere("dev", Change::Commit)
        );
        // The same repository by its GitHub name, and another one.
        assert_eq!(course.run("gh pr create -R Publisher/dev"), []);
        assert_eq!(
            course.run("cd {}/dev; git push; cd {}/rust; git push"),
            elsewhere("rust", Change::Push)
        );

        assert_eq!(course.observe(&step(Action::Delegates)), []);

        assert_eq!(
            course.run("cd {}/dev; git push"),
            elsewhere("dev", Change::Push)
        );
    }

    #[test]
    fn the_third_command_against_other_repositories_is_an_investigation() {
        for (command, repository) in [
            ("cd {}/dev; git status -sb; git log", "dev"),
            ("git -C ../dev status -sb", "dev"),
            ("cat {}/dev/README.md | head", "dev"),
            ("# it's elsewhere\ngrep -rn x ~/dev", "dev"),
            ("gh issue view 49 -R publisher/design", "publisher/design"),
            (
                "gh pr list --repo github.com/publisher/dev",
                "publisher/dev",
            ),
            ("gh issue list -R publisher/$r --state open", "publisher/$r"),
            (
                "gh api /repos/publisher/dev/git/trees/HEAD?recursive=1",
                "publisher/dev",
            ),
            ("gh api repos/publisher/$r?x 2>/dev/null", "publisher/$r"),
            // Quotes that don't balance.
            ("cd {}/dev; echo it's; git log", "dev"),
        ] {
            let mut course = course();
            assert_eq!(course.run(command), [], "{command}");
            assert_eq!(course.run(command), [], "{command}");
            assert_eq!(
                course.run(command),
                [Notice::Investigation {
                    commands: 3,
                    repositories: vec![repository.to_owned()],
                    own: "own".to_owned(),
                }],
                "{command}"
            );
        }
    }

    #[test]
    fn a_repository_that_cannot_be_known_is_never_counted() {
        for command in [
            "cd $D; git commit -m message; git push; gh pr create",
            "git -C \"$M\" commit -qam message",
            "cat {}/dev/*.md {}/$r/README.md",
            "gh pr create -R $R",
            "gh pr create -R $owner/dev",
            "gh pr view 1 -R tools/$r; gh api repos/{owner}/{repo}/issues",
            "cd {}/dev",
        ] {
            let mut course = course();
            for _ in 0..4 {
                assert_eq!(course.run(command), [], "{command}");
            }
        }
    }

    #[test]
    fn a_notice_waits_for_ten_more_commands_and_a_delegation_starts_over() {
        let mut course = course();
        let look = "git -C {}/dev log; gh pr view 1 -R publisher/rust";
        let count = |course: &mut Course<Fake>, runs: u32| -> Vec<Option<u32>> {
            (0..runs)
                .map(|_| match course.run(look).as_slice() {
                    [] => None,
                    [Notice::Investigation { commands, .. }] => Some(*commands),
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(count(&mut course, 3), [None, None, Some(3)]);
        let ten = count(&mut course, 10);
        assert!(ten[..9].iter().all(Option::is_none), "{ten:?}");
        assert_eq!(ten[9], Some(10));

        count(&mut course, 2);
        course.observe(&step(Action::Delegates));

        assert_eq!(count(&mut course, 3), [None, None, Some(3)]);
        // A change is a notice too.
        count(&mut course, 2);
        assert_eq!(course.run("git -C {}/dev push").len(), 1);
        assert!(count(&mut course, 9).iter().all(Option::is_none));
    }

    #[test]
    fn a_file_tool_addresses_the_repository_that_holds_its_path() {
        let dev = Path::new(WORK).join("dev/src/lib.rs");
        let mut course = course();
        for _ in 0..4 {
            let own = Path::new(WORK).join("own/src/lib.rs");
            assert_eq!(course.observe(&step(Action::Edits(own))), []);
            assert_eq!(course.observe(&step(Action::Reads("src".into()))), []);
        }
        let rust = Path::new(WORK).join("rust");
        assert_eq!(course.observe(&step(Action::Reads(dev.clone()))), []);
        assert_eq!(course.observe(&step(Action::Reads(rust))), []);
        assert_eq!(
            course.observe(&step(Action::Reads(dev.clone()))),
            [Notice::Investigation {
                commands: 3,
                repositories: vec!["dev".to_owned(), "rust".to_owned()],
                own: "own".to_owned(),
            }]
        );
        assert_eq!(
            course.observe(&step(Action::Edits(dev))),
            elsewhere("dev", Change::Edit("lib.rs".to_owned()))
        );
    }

    #[test]
    fn size_is_told_at_300k_and_at_each_100k_more_and_again_after_a_compaction() {
        let mut course = course();
        let told: Vec<u64> = [
            299_999, 303_000, 303_000, 399_000, 555_000, 599_999, 0, 600_000, 450_000, 699_999,
            // Below 70% of the last.
            40_000, 299_000, 300_000,
        ]
        .into_iter()
        .filter(|&tokens| !course.hold(tokens).is_empty())
        .collect();
        assert_eq!(told, [303_000, 555_000, 600_000, 300_000]);

        // A compaction that leaves more than the first step holds.
        course.hold(900_000);
        assert_eq!(course.hold(420_000), []);
        assert_eq!(course.hold(499_000), []);
        assert_eq!(course.hold(500_000), [Notice::Size(500_000)]);
    }

    #[test]
    fn outside_a_repository_only_size_is_told() {
        let mut course = course();
        let mut outside = step(Action::Runs(format!("cd {WORK}/dev; git push")));
        outside.folder = PathBuf::from(WORK);
        assert_eq!(course.observe(&outside), []);
        assert_eq!(course.run("cd {}/dev; git push"), []);
        assert_eq!(course.hold(300_000), [Notice::Size(300_000)]);
    }

    #[test]
    fn each_notice_says_what_tj_saw_and_where_that_work_goes() {
        let own = || "tjentic".to_owned();
        for (notice, kind, text) in [
            (
                Notice::Elsewhere {
                    repository: "dev".to_owned(),
                    change: Change::Branch("fix/x".to_owned()),
                    own: own(),
                },
                "elsewhere",
                "This conversation started a change in dev (a new branch, fix/x), which isn't this session's repository, tjentic. That is separate work: run it in a subagent, or hand it off with tj handoff, and keep this conversation for the session's own work.",
            ),
            (
                Notice::SecondBranch {
                    branches: vec!["fix/a".to_owned(), "fix/b".to_owned()],
                    new: "fix/c".to_owned(),
                },
                "second-branch",
                "This conversation already works on fix/a, fix/b, and fix/c is a second branch. That is separate work: build it in a subagent, or hand it off with tj handoff.",
            ),
            (
                Notice::Investigation {
                    commands: 3,
                    repositories: vec!["dev".to_owned(), "publisher/$r".to_owned()],
                    own: own(),
                },
                "investigation",
                "This conversation has run 3 commands against dev, publisher/$r, outside this session's repository, tjentic. Run that investigation in a subagent and keep only its answer here.",
            ),
            (
                Notice::Size(303_999),
                "size",
                "This conversation now holds 303k tokens. Run further reading, builds and reviews in subagents, so it holds only the session's own work.",
            ),
        ] {
            assert_eq!(notice.kind(), kind);
            assert_eq!(notice.to_string(), text);
        }
        let edit = Change::Edit("lib.rs".to_owned());
        assert_eq!(edit.to_string(), "an edit to lib.rs");
    }
}
