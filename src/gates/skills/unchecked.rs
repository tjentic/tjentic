//! The `[gates.skills.unchecked]` gate: a file isn't merged before an agent that holds every skill
//! which applies to it has written or checked it as it is.
//!
//! An agent ships a file when it pushes the branch that changes it or has it reviewed.
//! [`shipping`] asks that agent for what it lacks first, and [`records`] keeps what it held.
//! `tj review` then looks each file of a pull request up, held to what [`merging`] reads, and
//! refuses one with no such record.
//! The rule needs nothing from who calls it, so whatever sees an agent's calls can ask it.

pub mod merging;
pub mod records;
pub mod shipping;

use std::{collections::BTreeSet, fmt};

use display_full_error::DisplayFullErrorExt as _;
use toml::{Table, Value};

use self::records::RecordError;
use crate::{
    domain::{
        forge::Oid,
        standards::{content::Content, coverage::Listed},
    },
    escape::StrExt as _,
    gates::Mode,
    project::{review::FILE, settings::File},
    worktree::Worktree,
};

/// How many files are named, since a change can hold hundreds.
const NAMED: usize = 20;

/// The skills of a session or a review, by what each applies to.
#[derive(Debug, Clone, Copy)]
pub struct Applied<'a> {
    /// The names of those that apply to every file.
    pub always_on: &'a BTreeSet<String>,
    /// The others, which apply to the files they cover.
    pub listed: &'a [Listed],
}

impl<'a> Applied<'a> {
    /// The names of those that apply to the file at `path`.
    fn to(self, path: &str) -> BTreeSet<String> {
        let covering = self.covering(path).map(ToString::to_string);
        self.always_on.iter().cloned().chain(covering).collect()
    }

    /// Those that cover the file at `path`.
    pub fn covering(self, path: &str) -> impl Iterator<Item = &'a Listed> {
        let listed = self.listed.iter();
        listed.filter(move |skill| skill.coverage().holds(path))
    }
}

/// What one file lacks.
#[derive(Debug)]
pub enum Lack {
    /// Nothing records that an agent shipped it as it is.
    Unrecorded,
    /// Its record can't be read.
    Unreadable(RecordError),
    /// No one agent that shipped it held all its skills. The closest had none of these.
    Short(BTreeSet<String>),
}

impl fmt::Display for Lack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unrecorded => f.write_str("nothing records this content"),
            Self::Unreadable(error) => write!(f, "{}", error.display_full()),
            Self::Short(skills) => {
                let skills: Vec<&str> = skills.iter().map(String::as_str).collect();
                write!(f, "shipped without {}", skills.join(", "))
            }
        }
    }
}

/// The files of a change that no agent holding their skills wrote or checked, each with what it
/// lacks.
#[derive(Debug)]
pub struct Unchecked<'a>(Vec<(&'a Content, Lack)>);

impl<'a> Unchecked<'a> {
    /// Those of `change`, where `shipments` gives the skills each agent that shipped a file held;
    /// `None` when there are none.
    pub fn find(
        applied: Applied<'_>,
        change: &'a [Content],
        shipments: impl Fn(&Content) -> Result<Vec<BTreeSet<String>>, RecordError>,
    ) -> Option<Self> {
        let lack = |content: &Content| {
            let needed = applied.to(content.path());
            if needed.is_empty() {
                return None;
            }
            let shipments = match shipments(content) {
                Ok(shipments) => shipments,
                Err(error) => return Some(Lack::Unreadable(error)),
            };
            let missing = shipments
                .iter()
                .map(|held| needed.difference(held).cloned().collect::<BTreeSet<_>>())
                .min_by_key(BTreeSet::len);
            match missing {
                None => Some(Lack::Unrecorded),
                Some(missing) => (!missing.is_empty()).then_some(Lack::Short(missing)),
            }
        };
        let unchecked: Vec<_> = change
            .iter()
            .filter_map(|content| Some((content, lack(content)?)))
            .collect();
        (!unchecked.is_empty()).then_some(Self(unchecked))
    }

    /// The files.
    pub fn contents(&self) -> impl Iterator<Item = &'a Content> {
        self.0.iter().map(|(content, _)| *content)
    }

    /// Hold the pull request whose head is `head` to the gate at `mode`: the refusal, or else the
    /// warning, if any.
    pub fn hold(self, mode: Mode, head: &Oid) -> Result<Option<Warning<'a>>, Refusal<'a>> {
        mode.hold(self)
            .map(|broken| broken.map(Warning))
            .map_err(|unchecked| Refusal {
                unchecked,
                head: head.clone(),
            })
    }
}

impl fmt::Display for Unchecked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no agent holding their skills wrote or checked these files as they are now")?;
        for (content, lack) in self.0.iter().take(NAMED) {
            write!(f, "\n- {}: {lack}", content.path().visible())?;
        }
        match self.0.len().saturating_sub(NAMED) {
            0 => Ok(()),
            more => write!(f, "\n- and {more} more"),
        }
    }
}

/// The pull request isn't reviewed, so it can't merge.
#[derive(Debug)]
pub struct Refusal<'a> {
    unchecked: Unchecked<'a>,
    head: Oid,
}

impl fmt::Display for Refusal<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}\nIn a session TJ started in this repository, run git fetch origin {head}, check \
             that commit out and run tj review there: TJ first gives that agent each skill it \
             lacks and names the files to check. If that session is refused again, run tj restart \
             to take the base branch's pins, and tj report if its hook keeps failing.",
            self.unchecked,
            head = self.head.as_str()
        )
    }
}

/// The pull request is reviewed, and the caller is told what the gate found.
#[derive(Debug)]
pub struct Warning<'a>(Unchecked<'a>);

impl fmt::Display for Warning<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}\nThis review goes ahead, since [gates.skills.unchecked] only warns here.",
            self.0
        )
    }
}

/// Whether the change from `base` to `head`, commits of `repository`, that touches `paths`, only
/// sets this gate. Such a change is never held to it, so that a gate which is wrong can be
/// turned down. What can't be read isn't one.
pub fn only_sets_itself(repository: &Worktree, paths: &[String], base: &Oid, head: &Oid) -> bool {
    let text = |commit: &Oid| File::at(repository, commit, commit.short()).ok();
    paths == [FILE]
        && text(base)
            .zip(text(head))
            .is_some_and(|(before, after)| only_sets(before.text(), after.text()))
}

/// Whether the settings `before` and `after` differ in nothing but this gate's own table, not
/// counting a table either leaves empty.
fn only_sets(before: &str, after: &str) -> bool {
    let rest = |text: &str| {
        let mut settings: Table = toml::from_str(text).ok()?;
        settings.take(&["gates", "skills", "unchecked"]);
        Some(settings)
    };
    rest(before)
        .zip(rest(after))
        .is_some_and(|(before, after)| before == after)
}

/// A settings table.
#[easy_ext::ext(TableExt)]
impl Table {
    /// Take out what is at `path`, and then each table on the way that holds nothing.
    fn take(&mut self, path: &[&str]) {
        let Some((key, rest)) = path.split_first() else {
            return;
        };
        if let (Some(Value::Table(inner)), false) = (self.get_mut(*key), rest.is_empty()) {
            inner.take(rest);
            if !inner.is_empty() {
                return;
            }
        } else if !rest.is_empty() {
            return;
        }
        self.remove(*key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::standards::{TagName, coverage::Coverage};

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn content(path: &str) -> Content {
        Content::new(path.to_owned(), Oid::parse(&"a".repeat(40)).unwrap())
    }

    fn skill(name: &str, files: &str) -> Listed {
        let coverage = Coverage::parse([files], ["git commit"]).unwrap();
        let plugin = TagName::parse("rust").unwrap();
        Listed::new(plugin, name.to_owned(), "SKILL.md".into(), coverage).unwrap()
    }

    #[test]
    fn a_file_needs_one_agent_that_held_every_skill_which_applies_to_it() {
        let always_on = names(&["agent:lanes"]);
        let listed = [
            skill("naming", "**/*.rs"),
            skill("testing", "tests/**/*.rs"),
        ];
        let held = [
            ("a.rs", vec![], Some("nothing records this content")),
            (
                "a.rs",
                vec![vec!["agent:lanes", "rust:naming", "x:y"]],
                None,
            ),
            (
                "a.rs",
                vec![vec!["agent:lanes"], vec!["rust:naming"]],
                Some("shipped without rust:naming"),
            ),
            (
                "tests/a.rs",
                vec![vec![], vec!["agent:lanes"]],
                Some("shipped without rust:naming, rust:testing"),
            ),
            ("README.md", vec![vec!["agent:lanes"]], None),
        ];
        for (path, shipments, lacks) in held {
            let change = [content(path)];
            let applied = Applied {
                always_on: &always_on,
                listed: &listed,
            };
            let found = Unchecked::find(applied, &change, |_| {
                Ok(shipments.iter().map(|held| names(held)).collect())
            });
            let found = found.map(|found| found.0[0].1.to_string());
            assert_eq!(found.as_deref(), lacks, "{path} {shipments:?}");
        }
    }

    #[test]
    fn a_file_no_skill_applies_to_needs_no_record() {
        let change = [content("README.md")];
        let applied = Applied {
            always_on: &names(&[]),
            listed: &[skill("naming", "**/*.rs")],
        };
        assert!(Unchecked::find(applied, &change, |_| Ok(Vec::new())).is_none());
    }

    #[test]
    fn a_refusal_names_twenty_files_and_counts_the_rest() {
        let change: Vec<_> = (10..35).map(|n| content(&format!("{n}.rs"))).collect();
        let applied = Applied {
            always_on: &names(&["agent:lanes"]),
            listed: &[],
        };
        let unchecked = Unchecked::find(applied, &change, |_| Ok(Vec::new())).unwrap();
        let head = Oid::parse(&"3f2a9c1".repeat(6)[..40]).unwrap();

        let refusal = unchecked.hold(Mode::Refuse, &head).unwrap_err().to_string();

        assert!(
            refusal.contains("\n- 29.rs: nothing records this content\n- and 5 more\nIn a session"),
            "{refusal}"
        );
        assert!(
            refusal.contains(&format!("run git fetch origin {}, check", head.as_str())),
            "{refusal}"
        );
    }

    #[test]
    fn only_a_change_to_this_gate_s_own_table_sets_it() {
        let set =
            |mode| format!("merge = \"agents\"\n[gates.skills.unchecked]\nmode = \"{mode}\"\n");
        let without = "merge = \"agents\"\n".to_owned();
        let other = "merge = \"agents\"\n[gates.skills.unread]\nmode = \"warn\"\n".to_owned();
        for (before, after, only) in [
            (set("refuse"), set("warn"), true),
            (without.clone(), set("refuse"), true),
            (set("refuse"), without.clone(), true),
            (
                set("refuse"),
                set("warn").replace("agents", "people"),
                false,
            ),
            (set("refuse"), other, false),
            (set("refuse"), "merge = ".to_owned(), false),
        ] {
            assert_eq!(only_sets(&before, &after), only, "{before}\n{after}");
        }
    }
}
