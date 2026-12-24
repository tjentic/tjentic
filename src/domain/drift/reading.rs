use std::{
    mem,
    path::{Path, PathBuf},
};

use normalize_path::NormalizePath as _;

use super::{Change, Place, Repository, ports::Repositories};
use crate::domain::forge;

/// What starts a variable, a pattern or a substitution, whose value TJ can't know.
const UNKNOWN: [char; 4] = ['$', '*', '{', '`'];
/// The words that end a simple command.
const SEPARATORS: [&str; 11] = [";", "&&", "||", "|", "&", "do", "then", "(", ")", "{", "}"];

/// A shell command, as the simple commands it runs.
struct Script(Vec<Vec<String>>);

impl Script {
    /// Split `text` as a shell would, and at whitespace alone where its quotes don't balance.
    /// The bodies of here-documents are left out.
    fn parse(text: &str) -> Self {
        let text = Self::without_here_documents(text).replace("\\\n", " ");
        // The line break stays before the separator, since it ends a comment.
        let words = shlex::split(&text.replace('\n', "\n ; "))
            .unwrap_or_else(|| text.split_whitespace().map(str::to_owned).collect());
        let mut commands = Vec::new();
        let mut command = Vec::new();
        for word in words {
            if SEPARATORS.contains(&word.as_str()) {
                commands.push(mem::take(&mut command));
                continue;
            }
            let bare = word.trim_end_matches(';');
            command.push(bare.to_owned());
            if bare.len() < word.len() {
                commands.push(mem::take(&mut command));
            }
        }
        commands.push(command);
        Self(commands)
    }

    /// `text` without its here-documents' bodies and closing lines.
    fn without_here_documents(text: &str) -> String {
        let mut kept = Vec::new();
        let mut closing: Option<&str> = None;
        for line in text.lines() {
            if let Some(word) = closing {
                if line.trim() == word {
                    closing = None;
                }
                continue;
            }
            kept.push(line);
            closing = Self::here_document(line);
        }
        kept.join("\n")
    }

    /// The word that closes the here-document `line` opens, if it opens one.
    fn here_document(line: &str) -> Option<&str> {
        // `<<<` gives a command one string, and has no body.
        line.split("<<<").find_map(|part| {
            let (_, after) = part.split_once("<<")?;
            let after = after.strip_prefix('-').unwrap_or(after).trim_start();
            let after = after.strip_prefix(['\'', '"']).unwrap_or(after);
            let end = after
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            let word = &after[..end];
            (!word.is_empty() && !word.starts_with(|c: char| c.is_numeric())).then_some(word)
        })
    }
}

/// A branch of the session's own repository that a command works on.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Branch {
    /// It commits on the branch checked out before the command ran.
    CheckedOut,
    /// It creates this one.
    New(String),
}

/// What one tool call touches.
#[derive(Debug, Default)]
pub(super) struct Touched {
    /// The other repositories it addresses.
    pub(super) places: Vec<Place>,
    /// The changes it starts in them.
    pub(super) changes: Vec<(Place, Change)>,
    /// The branches it works on in the session's own, in order.
    pub(super) branches: Vec<Branch>,
}

/// Reads what the session's tool calls touch.
pub(super) struct Reader<'a, R> {
    repositories: &'a mut R,
    own: &'a Repository,
    home: Option<&'a Path>,
}

impl<'a, R: Repositories> Reader<'a, R> {
    pub(super) fn new(
        repositories: &'a mut R,
        own: &'a Repository,
        home: Option<&'a Path>,
    ) -> Self {
        Self {
            repositories,
            own,
            home,
        }
    }

    /// What a file tool touches at `path`, which it gives `change` when it writes there.
    pub(super) fn file(&mut self, path: &Path, change: Option<Change>) -> Touched {
        let mut touched = Touched::default();
        if path.is_absolute()
            && let Some(place) = self.elsewhere(path)
        {
            touched
                .changes
                .extend(change.map(|change| (place.clone(), change)));
            touched.places.push(place);
        }
        touched
    }

    /// What the shell command `text` touches when it runs in `folder`.
    pub(super) fn command(&mut self, text: &str, folder: &Path) -> Touched {
        let folder = folder.normalize();
        let mut touched = Touched::default();
        // `None` while a variable says where the command is.
        let mut here = Some(folder.clone());
        // Whether the command left the branch that was checked out when it started.
        let mut switched = false;
        for command in Script::parse(text).0 {
            // `NAME=value` before a program sets a variable for it.
            let mut words = command
                .iter()
                .map(String::as_str)
                .skip_while(|word| word.is_assignment());
            let Some(program) = words.next() else {
                continue;
            };
            let words: Vec<&str> = words.collect();
            if program == "cd" {
                let target = words.iter().find(|word| !word.starts_with('-'));
                here = target.and_then(|target| self.path(target, here.as_deref()));
                continue;
            }
            let git = (program == "git").then(|| Git::parse(&words));
            let mut at = here.clone();
            for target in git.iter().flat_map(|git| &git.folders) {
                at = self.path(target, at.as_deref());
            }
            let at = at.as_deref();
            let nearby = at.and_then(|at| self.repositories.holding(at));
            let is_own = nearby
                .as_ref()
                .is_some_and(|repository| self.own.is_clone(repository));
            let mut target = nearby.filter(|_| !is_own).map(Place::Clone);
            if let Some(place) = &target {
                place.clone().join(&mut touched.places);
            }
            for word in git.as_ref().map_or(&words[..], |git| git.arguments) {
                if word.is_rooted()
                    && let Some(path) = self.path(word, None)
                    && let Some(place) = self.elsewhere(&path)
                {
                    place.join(&mut touched.places);
                }
            }
            // `gh` acts on the repository it names, wherever it runs.
            if program == "gh"
                && let Some(named) = Place::named_by(&words)
            {
                target = Some(named).filter(|named| !self.own.may_be(named));
                if let Some(place) = &target {
                    place.clone().join(&mut touched.places);
                }
            }
            let change = match &git {
                Some(git) => git.change(),
                None if program == "gh" && words.starts_with(&["pr", "create"]) => {
                    Some(Change::PullRequest)
                }
                None => None,
            };
            let started = at == Some(folder.as_path());
            match (change, target) {
                (Some(change), Some(place)) => touched.changes.push((place, change)),
                (Some(Change::Branch(name)), None) if is_own => {
                    touched.branches.push(Branch::New(name));
                }
                (Some(Change::Commit), None) if is_own && started && !switched => {
                    touched.branches.push(Branch::CheckedOut);
                }
                _ => {}
            }
            switched |= started && git.is_some_and(|git| git.switches());
        }
        touched
    }

    /// The repository that holds `path`, unless it is the session's own.
    fn elsewhere(&mut self, path: &Path) -> Option<Place> {
        self.repositories
            .holding(path)
            .filter(|repository| !self.own.is_clone(repository))
            .map(Place::Clone)
    }

    /// The path `word` names for a command running in `here`, unless that can't be known.
    fn path(&self, word: &str, here: Option<&Path>) -> Option<PathBuf> {
        if word.contains(UNKNOWN) {
            return None;
        }
        if let Some(rest) = word.strip_prefix('~')
            && (rest.is_empty() || rest.starts_with('/'))
        {
            return Some(self.home?.join(rest.trim_start_matches('/')).normalize());
        }
        let path = word.native();
        if word.is_rooted() {
            Some(path.normalize())
        } else {
            Some(here?.join(path).normalize())
        }
    }
}

/// A `git` command after the options that come before its subcommand.
struct Git<'a> {
    /// Each folder `-C` names, in order.
    folders: Vec<&'a str>,
    /// The subcommand and what follows it.
    arguments: &'a [&'a str],
}

impl<'a> Git<'a> {
    fn parse(mut words: &'a [&'a str]) -> Self {
        let mut folders = Vec::new();
        loop {
            words = match words {
                ["-C", folder, rest @ ..] => {
                    folders.push(*folder);
                    rest
                }
                ["-c", _, rest @ ..] => rest,
                [option, rest @ ..] if option.starts_with('-') => rest,
                _ => break,
            };
        }
        Self {
            folders,
            arguments: words,
        }
    }

    /// The change it starts, if any.
    fn change(&self) -> Option<Change> {
        let (subcommand, rest) = self.arguments.split_first()?;
        let options: &[&str] = match *subcommand {
            "commit" => return Some(Change::Commit),
            "push" => return Some(Change::Push),
            "worktree"
                if rest.first() == Some(&"add")
                    && !rest.iter().any(|word| matches!(*word, "--detach" | "-d")) =>
            {
                &["-b", "-B"]
            }
            "switch" => &["-c", "-C", "--create", "--force-create"],
            "checkout" => &["-b", "-B"],
            _ => return None,
        };
        let at = rest.iter().position(|word| options.contains(word))?;
        rest.get(at + 1)
            .map(|name| Change::Branch((*name).to_owned()))
    }

    /// Whether the folder has another branch checked out after it.
    fn switches(&self) -> bool {
        match self.arguments.first() {
            Some(&"switch") => true,
            Some(&"checkout") => self.change().is_some(),
            _ => false,
        }
    }
}

impl Place {
    /// The repository the last `--repo` or `repos/OWNER/REPO` in `gh`'s `arguments` names.
    /// There is none where a variable holds its owner.
    fn named_by(arguments: &[&str]) -> Option<Self> {
        let mut named = None;
        let mut arguments = arguments.iter();
        while let Some(argument) = arguments.next() {
            let parts: Vec<&str> = if matches!(*argument, "-R" | "--repo") {
                arguments.next()?.trim_end_matches('/').split('/').collect()
            } else if let Some(name) = argument.strip_prefix("--repo=") {
                name.trim_end_matches('/').split('/').collect()
            } else if let Some(path) = argument
                .strip_prefix('/')
                .unwrap_or(argument)
                .strip_prefix("repos/")
            {
                path.split(['/', '?']).take(2).collect()
            } else {
                continue;
            };
            // The host, or a URL's start, comes before the owner.
            if let [.., owner, name] = parts[..] {
                named = Self::new(owner, name.strip_suffix(".git").unwrap_or(name));
            }
        }
        named
    }

    fn new(owner: &str, name: &str) -> Option<Self> {
        if let Ok(repository) = forge::Repository::parse(&format!("{owner}/{name}")) {
            return Some(Self::Named(repository));
        }
        let literal = !owner.is_empty() && !owner.contains(UNKNOWN);
        (literal && name.contains(UNKNOWN)).then(|| Self::Partly {
            owner: owner.to_owned(),
            text: format!("{owner}/{name}"),
        })
    }
}

/// A word of a shell command.
#[easy_ext::ext(StrExt)]
impl str {
    /// Whether it sets a variable, as `NAME=value` does.
    fn is_assignment(&self) -> bool {
        self.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    }

    /// Whether it is a path that doesn't start from the command's folder.
    fn is_rooted(&self) -> bool {
        self.starts_with(['/', '~']) || Path::new(self).is_absolute()
    }

    /// It as a path on this platform: on Windows, Claude's shell is Git's, which writes
    /// `C:\work` as `/c/work`.
    fn native(&self) -> PathBuf {
        let mut letters = self.chars();
        match (letters.next(), letters.next(), letters.next()) {
            (Some('/'), Some(drive), None | Some('/'))
                if cfg!(windows) && drive.is_ascii_alphabetic() =>
            {
                PathBuf::from(format!("{drive}:/{}", letters.as_str()))
            }
            _ => PathBuf::from(self),
        }
    }
}
