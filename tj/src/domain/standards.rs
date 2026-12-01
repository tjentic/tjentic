//! The conventions put in front of the model: the rules in each selected plugin's
//! `skills/conventions/`, and never its tasks.

use std::{
    collections::{BTreeMap, HashMap, hash_map::Entry},
    fmt,
};

use thiserror::Error;

use super::plugin::{Name, Revision};

/// One convention of a plugin revision: the text of its `SKILL.md` after the frontmatter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Convention {
    name: String,
    text: String,
}

impl Convention {
    /// `name` is the convention's folder, which both clients name the skill by.
    pub(crate) fn new(name: String, text: String) -> Self {
        Self { name, text }
    }
}

/// The conventions of every selected plugin, each once, ordered by plugin and then name.
///
/// Its `Display` is the text put in front of the model: each convention's text, without the
/// blank lines and spaces around it, inside a `<convention>` tag naming it as both clients name
/// the skill, `<plugin>:<name>`, with a blank line between conventions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conventions {
    texts: BTreeMap<(Name, String), String>,
}

/// Why conventions cannot be put together.
#[derive(Debug, Error)]
pub enum ConventionsError {
    /// One plugin is given at two revisions.
    #[error("{first} and {second} are two revisions of one plugin: a session holds one")]
    TwoRevisions {
        /// The revision given first.
        first: Revision,
        /// The other revision of its plugin.
        second: Revision,
    },
}

impl Conventions {
    /// Puts together each revision's conventions. A convention given twice keeps its first
    /// text, a revision given twice counts once, and one plugin at two revisions is refused, even when one of them has no conventions, as no
    /// choice between them would be right.
    pub fn new(
        revisions: impl IntoIterator<Item = (Revision, Vec<Convention>)>,
    ) -> Result<Self, ConventionsError> {
        let mut given: HashMap<Name, Revision> = HashMap::new();
        let mut texts = BTreeMap::new();
        for (revision, conventions) in revisions {
            let plugin = revision.plugin().clone();
            match given.entry(plugin.clone()) {
                Entry::Occupied(first) if *first.get() == revision => continue,
                Entry::Occupied(first) => {
                    return Err(ConventionsError::TwoRevisions {
                        first: first.get().clone(),
                        second: revision,
                    });
                }
                Entry::Vacant(slot) => {
                    slot.insert(revision);
                }
            }
            for Convention { name, text } in conventions {
                texts.entry((plugin.clone(), name)).or_insert(text);
            }
        }
        Ok(Self { texts })
    }
}

impl fmt::Display for Conventions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, ((plugin, name), text)) in self.texts.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            // A folder's name can hold a quote, which would end the attribute early.
            let skill = format!("{plugin}:{name}");
            let skill = html_escape::encode_double_quoted_attribute(&skill);
            writeln!(f, "<convention name=\"{skill}\">")?;
            writeln!(f, "{}", text.trim())?;
            writeln!(f, "</convention>")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::plugin::Pin;

    const OLD: &str = "1111111111111111111111111111111111111111";
    const NEW: &str = "2222222222222222222222222222222222222222";

    fn revision(plugin: &str, commit: &str) -> Revision {
        Revision::new(Name::parse(plugin).unwrap(), Pin::parse(commit).unwrap())
    }

    /// `plugin` at `OLD`, with conventions given as `(name, text)`.
    fn at_old(plugin: &str, conventions: &[(&str, &str)]) -> (Revision, Vec<Convention>) {
        at(plugin, OLD, conventions)
    }

    fn at(plugin: &str, commit: &str, conventions: &[(&str, &str)]) -> (Revision, Vec<Convention>) {
        let conventions = conventions
            .iter()
            .map(|(name, text)| Convention::new((*name).to_owned(), (*text).to_owned()))
            .collect();
        (revision(plugin, commit), conventions)
    }

    #[test]
    fn conventions_come_out_by_plugin_and_then_name() {
        let conventions = Conventions::new([
            at_old("rust", &[("testing", "T"), ("naming", "N")]),
            at_old("diesel", &[("persistence", "D")]),
            at_old("python", &[]),
            at_old("dev", &[("persistence", "P")]),
        ])
        .unwrap();

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"dev:persistence\">\nP\n</convention>\n\n\
             <convention name=\"diesel:persistence\">\nD\n</convention>\n\n\
             <convention name=\"rust:naming\">\nN\n</convention>\n\n\
             <convention name=\"rust:testing\">\nT\n</convention>\n"
        );
    }

    #[test]
    fn a_convention_given_twice_keeps_its_first_text() {
        let conventions = Conventions::new([at_old(
            "rust",
            &[("naming", "First."), ("naming", "Second.")],
        )])
        .unwrap();

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"rust:naming\">\nFirst.\n</convention>\n"
        );
    }

    #[test]
    fn a_revision_given_twice_comes_out_once() {
        let rust = at_old("rust", &[("naming", "N")]);

        let conventions = Conventions::new([rust.clone(), rust]).unwrap();

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"rust:naming\">\nN\n</convention>\n"
        );
    }

    #[test]
    fn a_plugin_at_two_revisions_is_refused_naming_both() {
        for revisions in [
            [at("rust", NEW, &[]), at("rust", OLD, &[("naming", "Old.")])],
            [at("rust", OLD, &[("naming", "Old.")]), at("rust", NEW, &[])],
        ] {
            let first = revisions[0].0.clone();
            let second = revisions[1].0.clone();

            let error = Conventions::new(revisions).unwrap_err();

            let ConventionsError::TwoRevisions {
                first: given_first,
                second: given_second,
            } = &error;
            assert_eq!((given_first, given_second), (&first, &second));
            let message = error.to_string();
            for commit in [OLD, NEW] {
                assert!(message.contains(commit), "{message}");
            }
        }
    }

    #[test]
    fn a_convention_loses_the_blank_lines_and_spaces_around_it() {
        let text = "\n  \n# Naming\n\n\tIndented.\n\n  \n";

        let conventions = Conventions::new([at_old("rust", &[("naming", text)])]).unwrap();

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"rust:naming\">\n# Naming\n\n\tIndented.\n</convention>\n"
        );
    }

    #[test]
    fn a_quote_in_a_conventions_name_cannot_end_its_tag() {
        let conventions = Conventions::new([at_old("rust", &[("a\"> b & c", "N")])]).unwrap();

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"rust:a&quot;&gt; b &amp; c\">\nN\n</convention>\n"
        );
    }

    #[test]
    fn no_conventions_give_no_text() {
        assert_eq!(Conventions::new([]).unwrap().to_string(), "");
    }
}
