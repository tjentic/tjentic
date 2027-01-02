//! What a `git commit` in a command puts in the commit beside what is staged already, as far as
//! the command's text tells.

use std::path::PathBuf;

use crate::{domain::standards::step::StrExt as _, shell::Run};

/// Git's commands that stage nothing, so a commit beside one holds what it held without it.
const READS: [&str; 12] = [
    "branch",
    "diff",
    "fetch",
    "log",
    "ls-files",
    "merge-base",
    "push",
    "remote",
    "rev-parse",
    "show",
    "status",
    "switch",
];

/// The options of `git commit` that take a value, and the letters of those that have one.
const VALUED: [&str; 11] = [
    "--author",
    "--cleanup",
    "--date",
    "--file",
    "--fixup",
    "--message",
    "--reedit-message",
    "--reuse-message",
    "--squash",
    "--template",
    "--trailer",
];
const VALUED_LETTERS: &str = "mFCct";

/// The options of each command that add no file to what its words name.
const ADD: [&str; 5] = ["--", "-f", "--force", "-v", "--verbose"];
const COMMIT: [&str; 11] = [
    "--allow-empty",
    "--allow-empty-message",
    "--amend",
    "--dry-run",
    "--no-edit",
    "--no-gpg-sign",
    "--no-verify",
    "--only",
    "--quiet",
    "--signoff",
    "--verbose",
];
const COMMIT_LETTERS: &str = "eknoqsvz";

/// The files and folders that the Git commands among `runs` stage or commit by name, or `None`
/// where they may take in anything the repository has changed.
pub(super) fn named(runs: &[Run]) -> Option<Vec<PathBuf>> {
    let mut named = Vec::new();
    for run in runs {
        let mut words = run.words.iter().map(Option::as_deref);
        if words
            .next()
            .flatten()
            .is_none_or(|program| program.program() != "git")
        {
            continue;
        }
        let mut from = run.clone();
        let command = loop {
            match words.next()?? {
                "-C" => from.folder = from.path(words.next()??),
                option if option.starts_with('-') => return None,
                command => break command,
            }
        };
        let paths = match command {
            "add" => added(words)?,
            "commit" => committed(words)?,
            command if READS.contains(&command) => continue,
            _ => return None,
        };
        for path in paths {
            // A pattern names what only Git could tell.
            if path.contains(['*', '?', '[', ':']) {
                return None;
            }
            named.push(from.path(path)?);
        }
    }
    Some(named)
}

fn added<'w>(words: impl Iterator<Item = Option<&'w str>>) -> Option<Vec<&'w str>> {
    let mut paths = Vec::new();
    for word in words {
        match word? {
            option if ADD.contains(&option) => {}
            option if option.starts_with('-') => return None,
            path => paths.push(path),
        }
    }
    Some(paths)
}

fn committed<'w>(mut words: impl Iterator<Item = Option<&'w str>>) -> Option<Vec<&'w str>> {
    let mut paths = Vec::new();
    while let Some(word) = words.next() {
        let word = word?;
        if word == "--" {
            paths.extend(words.by_ref().collect::<Option<Vec<_>>>()?);
        } else if let Some((option, _)) = word.split_once('=').filter(|_| word.starts_with("--")) {
            VALUED.contains(&option).then_some(())?;
        } else if VALUED.contains(&word) {
            // Its value may be one only the shell could tell.
            words.next();
        } else if word.starts_with("--") {
            COMMIT.contains(&word).then_some(())?;
        } else if let Some(letters) = word.strip_prefix('-') {
            for (at, letter) in letters.char_indices() {
                if VALUED_LETTERS.contains(letter) {
                    if at + 1 == letters.len() {
                        words.next();
                    }
                    break;
                }
                COMMIT_LETTERS.contains(letter).then_some(())?;
            }
        } else {
            paths.push(word);
        }
    }
    Some(paths)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::named;
    use crate::shell::Reading;

    #[test]
    fn a_commit_takes_in_what_its_command_names_or_else_anything_changed() {
        let folder = if cfg!(windows) { "C:/work" } else { "/work" };
        let folder = Path::new(folder);
        for (command, expected) in [
            ("git commit -m x", Some(vec![])),
            ("git commit --amend --no-edit", Some(vec![])),
            ("git commit -qm \"$(cat notes)\"", Some(vec![])),
            ("git commit -m x docs/a.md", Some(vec!["docs/a.md"])),
            ("git commit -F notes -- docs", Some(vec!["docs"])),
            (
                "git add docs/a.md b.md && git commit --message=x && git push",
                Some(vec!["docs/a.md", "b.md"]),
            ),
            (
                "git -C sub add a.md; git -C sub commit -mx",
                Some(vec!["sub/a.md"]),
            ),
            ("cargo fmt && git commit -m x", Some(vec![])),
            ("git commit -am x", None),
            ("git commit --all -m x", None),
            ("git add -A && git commit -m x", None),
            ("git add 'src/*.rs' && git commit -m x", None),
            ("git add $files && git commit -m x", None),
            ("git rm a.rs && git commit -m x", None),
            ("git commit --pathspec-from-file=list", None),
            ("git --git-dir .git commit -m x", None),
        ] {
            let runs = Reading::of(command, folder, None).runs;
            let expected =
                expected.map(|paths| paths.iter().map(|path| folder.join(path)).collect());
            assert_eq!(named(&runs), expected, "{command}");
        }
    }
}
