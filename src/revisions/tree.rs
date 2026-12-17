use std::collections::{BTreeMap, BTreeSet, VecDeque};

use easy_ext::ext;
use thiserror::Error;

/// The most links one path is followed through, as Linux allows, and the most folders links may
/// lead on to from inside one another.
const HOPS: usize = 40;
/// The most files a plugin's links may add up to, so links to links can't multiply for ever.
const FILES: usize = 20_000;

/// What a repository holds at one commit, by path from its root, each joined by `/`.
#[derive(Debug, Default)]
pub(super) struct Tree {
    files: BTreeSet<String>,
    /// Each symbolic link's target, as it is written.
    links: BTreeMap<String, String>,
}

/// A plugin's links name more files, or go deeper, than a plugin's would.
#[derive(Debug, Error)]
#[error(
    "its symbolic links add up to more than {FILES} files, or lead on to one another more than {HOPS} deep"
)]
pub(super) struct LinksError;

impl Tree {
    /// Add the file at `path`.
    pub(super) fn file(&mut self, path: String) {
        self.files.insert(path);
    }

    /// Add the symbolic link at `path` to `target`.
    pub(super) fn link(&mut self, path: String, target: String) {
        self.links.insert(path, target);
    }

    /// The files a copy of `folder` holds: each file here by its path, with every path in the
    /// copy that gets its contents. A link is copied as what it points to, anywhere in the
    /// repository, as Claude Code installs a plugin. One that points outside the repository, at
    /// nothing or at a folder that holds the link itself is left out, as Claude Code does.
    pub(super) fn copied(
        &self,
        folder: &str,
    ) -> Result<BTreeMap<&str, BTreeSet<String>>, LinksError> {
        let mut copied = BTreeMap::new();
        let mut count = 0;
        // The plugin's own folder, or one above it, may be a link too.
        if let Some(folder) = self.follow(folder) {
            self.place(&folder, "", &mut Vec::new(), &mut copied, &mut count)?;
        }
        Ok(copied)
    }

    /// Place what `from` holds, or `from` itself when it is a file, at `to` in the copy.
    /// `within` is each folder a followed link led to on the way here.
    fn place<'a>(
        &'a self,
        from: &str,
        to: &str,
        within: &mut Vec<String>,
        copied: &mut BTreeMap<&'a str, BTreeSet<String>>,
        count: &mut usize,
    ) -> Result<(), LinksError> {
        for file in &self.files {
            if let Some(rest) = file.below(from) {
                // Only what links add counts: a plugin may hold any number of files itself.
                *count += usize::from(!within.is_empty());
                if *count > FILES {
                    return Err(LinksError);
                }
                copied.entry(file).or_default().insert(to.beneath(rest));
            }
        }
        for link in self.links.keys() {
            let Some(rest) = link.below(from).filter(|rest| !rest.is_empty()) else {
                continue;
            };
            let Some(target) = self.follow(link) else {
                continue;
            };
            if link.below(&target).is_some() || within.contains(&target) {
                continue;
            }
            *count += 1;
            // Each level is a call, so an endless chain would overflow the runtime's stack.
            if *count > FILES || within.len() >= HOPS {
                return Err(LinksError);
            }
            within.push(target.clone());
            self.place(&target, &to.beneath(rest), within, copied, count)?;
            within.pop();
        }
        Ok(())
    }

    /// Where the link at `path` leads, through any link on the way, or `None` when that is
    /// outside the repository.
    fn follow(&self, path: &str) -> Option<String> {
        let mut at: Vec<&str> = Vec::new();
        let mut ahead: VecDeque<&str> = path.split('/').collect();
        let mut hops = 0;
        while let Some(part) = ahead.pop_front() {
            match part {
                "" | "." => {}
                ".." => {
                    at.pop()?;
                }
                name => {
                    at.push(name);
                    if let Some(target) = self.links.get(&at.join("/")) {
                        hops += 1;
                        if hops > HOPS || target.starts_with('/') {
                            return None;
                        }
                        at.pop();
                        for part in target.split('/').rev() {
                            ahead.push_front(part);
                        }
                    }
                }
            }
        }
        Some(at.join("/"))
    }
}

#[ext(StrExt)]
impl str {
    /// The rest of this path below `folder`, empty when they are the same, or `None` when it
    /// isn't there. Every path is below the root, the empty folder.
    fn below(&self, folder: &str) -> Option<&str> {
        if folder.is_empty() {
            return Some(self);
        }
        let rest = self.strip_prefix(folder)?;
        if rest.is_empty() {
            return Some(rest);
        }
        rest.strip_prefix('/')
    }

    /// The path `rest` from this folder.
    fn beneath(&self, rest: &str) -> String {
        match (self.is_empty(), rest.is_empty()) {
            (true, _) => rest.to_owned(),
            (_, true) => self.to_owned(),
            _ => format!("{self}/{rest}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[&str], links: &[(&str, &str)]) -> Tree {
        let mut tree = Tree::default();
        for file in files {
            tree.file((*file).to_owned());
        }
        for (path, target) in links {
            tree.link((*path).to_owned(), (*target).to_owned());
        }
        tree
    }

    /// Each path in the copy of `folder`, with the file it gets.
    fn copied(tree: &Tree, folder: &str) -> Vec<(String, String)> {
        let mut paths: Vec<(String, String)> = tree
            .copied(folder)
            .unwrap()
            .into_iter()
            .flat_map(|(from, to)| to.into_iter().map(move |to| (to, from.to_owned())))
            .collect();
        paths.sort();
        paths
    }

    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        expected
            .iter()
            .map(|(to, from)| ((*to).to_owned(), (*from).to_owned()))
            .collect()
    }

    #[test]
    fn a_link_is_copied_as_the_file_or_folder_it_points_to_in_the_repository() {
        let tree = tree(
            &["plugins/a/run.sh", "shared/skill/SKILL.md", "shared/x.md"],
            &[
                ("plugins/a/same.sh", "run.sh"),
                ("plugins/a/skills/shared", "../../../shared/skill"),
                ("plugins/a/x.md", "./../../shared/x.md"),
            ],
        );

        assert_eq!(
            copied(&tree, "plugins/a"),
            pairs(&[
                ("run.sh", "plugins/a/run.sh"),
                ("same.sh", "plugins/a/run.sh"),
                ("skills/shared/SKILL.md", "shared/skill/SKILL.md"),
                ("x.md", "shared/x.md"),
            ])
        );
    }

    #[test]
    fn a_plugin_whose_folder_is_a_link_is_what_the_link_points_to() {
        let tree = tree(
            &["shared/a/run.sh", "shared/a/b/x.md"],
            &[("plugins/a", "../shared/a"), ("packages", "plugins")],
        );
        let expected = pairs(&[("b/x.md", "shared/a/b/x.md"), ("run.sh", "shared/a/run.sh")]);

        assert_eq!(copied(&tree, "plugins/a"), expected);
        assert_eq!(copied(&tree, "packages/a"), expected);
        assert_eq!(copied(&tree, "plugins/gone"), []);
    }

    #[test]
    fn a_link_through_another_link_is_followed_to_its_end() {
        let tree = tree(
            &["real/inner/a.md"],
            &[
                ("alias", "real"),
                ("p/one", "../alias/inner"),
                ("p/two", "one"),
            ],
        );

        assert_eq!(
            copied(&tree, "p"),
            pairs(&[
                ("one/a.md", "real/inner/a.md"),
                ("two/a.md", "real/inner/a.md")
            ])
        );
    }

    #[test]
    fn a_link_out_of_the_repository_at_nothing_or_around_itself_is_left_out() {
        let tree = tree(
            &["p/a.md", "q/b.md"],
            &[
                ("p/absolute", "/etc/passwd"),
                ("p/above", "../../elsewhere"),
                ("p/gone", "missing.md"),
                ("p/itself", "itself"),
                ("p/root", ".."),
                ("p/q", "../q"),
                ("q/back", "../q"),
            ],
        );

        assert_eq!(
            copied(&tree, "p"),
            pairs(&[("a.md", "p/a.md"), ("q/b.md", "q/b.md")])
        );
    }

    #[test]
    fn a_plugin_holds_any_number_of_files_of_its_own() {
        let mut tree = tree(&["p/a.md"], &[("p/b.md", "a.md")]);
        for number in 0..FILES {
            tree.file(format!("p/files/{number}"));
        }

        assert_eq!(copied(&tree, "p").len(), FILES + 2);
    }

    #[test]
    fn links_that_lead_on_without_end_are_refused_before_the_stack_is_spent() {
        let chain = |length: usize| {
            let mut tree = tree(&[], &[]);
            tree.file(format!("d{length}/a.md"));
            for level in 0..length {
                tree.link(format!("d{level}/on"), format!("../d{}", level + 1));
            }
            tree
        };

        assert!(chain(HOPS).copied("d0").is_ok());
        assert!(chain(15_000).copied("d0").is_err());
    }

    #[test]
    fn links_that_multiply_are_refused() {
        let mut tree = tree(&["d9/a.md"], &[]);
        for level in 0..9 {
            for name in ["a", "b", "c", "d"] {
                tree.link(format!("d{level}/{name}"), format!("../d{}", level + 1));
            }
        }

        assert!(tree.copied("d0").is_err());
    }
}
