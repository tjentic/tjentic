//! The conventions put in front of the model: the rules in each selected plugin's
//! `skills/conventions/`, and never its tasks.

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
};

use super::plugin::{Name, Revision};

/// One convention of a plugin revision: the text of its `SKILL.md` after the frontmatter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Convention {
    revision: Revision,
    name: String,
    text: String,
}

impl Convention {
    /// `name` is the convention's folder, which both clients name the skill by.
    pub(crate) fn new(revision: Revision, name: String, text: String) -> Self {
        Self {
            revision,
            name,
            text,
        }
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

impl Conventions {
    /// Collects the conventions of any number of revisions. A convention given twice keeps its
    /// first text. A plugin given at two revisions keeps only the conventions of the revision
    /// its first convention comes from, so an old rule never sits beside a new one.
    pub fn new(conventions: impl IntoIterator<Item = Convention>) -> Self {
        let mut revisions = HashMap::new();
        let mut texts = BTreeMap::new();
        for Convention {
            revision,
            name,
            text,
        } in conventions
        {
            let plugin = revision.plugin().clone();
            if *revisions
                .entry(plugin.clone())
                .or_insert_with(|| revision.clone())
                == revision
            {
                texts.entry((plugin, name)).or_insert(text);
            }
        }
        Self { texts }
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

    fn convention(plugin: &str, name: &str, text: &str) -> Convention {
        convention_at(plugin, OLD, name, text)
    }

    fn convention_at(plugin: &str, commit: &str, name: &str, text: &str) -> Convention {
        let revision = Revision::new(Name::parse(plugin).unwrap(), Pin::parse(commit).unwrap());
        Convention::new(revision, name.to_owned(), text.to_owned())
    }

    #[test]
    fn conventions_come_out_by_plugin_and_then_name() {
        let conventions = Conventions::new([
            convention("rust", "testing", "T"),
            convention("diesel", "persistence", "D"),
            convention("rust", "naming", "N"),
            convention("rust", "persistence", "P"),
        ]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"diesel:persistence\">\nD\n</convention>\n\n\
             <convention name=\"rust:naming\">\nN\n</convention>\n\n\
             <convention name=\"rust:persistence\">\nP\n</convention>\n\n\
             <convention name=\"rust:testing\">\nT\n</convention>\n"
        );
    }

    #[test]
    fn a_convention_given_twice_comes_out_once_with_its_first_text() {
        let conventions = Conventions::new([
            convention("rust", "naming", "first"),
            convention("rust", "naming", "second"),
        ]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"rust:naming\">\nfirst\n</convention>\n"
        );
    }

    #[test]
    fn a_plugin_given_at_two_revisions_keeps_only_the_first_ones_conventions() {
        let conventions = Conventions::new([
            convention_at("rust", OLD, "naming", "Old naming."),
            convention_at("diesel", NEW, "persistence", "Persistence."),
            convention_at("rust", NEW, "naming", "New naming."),
            convention_at("rust", NEW, "testing", "New testing."),
        ]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"diesel:persistence\">\nPersistence.\n</convention>\n\n\
             <convention name=\"rust:naming\">\nOld naming.\n</convention>\n"
        );
    }

    #[test]
    fn a_convention_loses_the_blank_lines_and_spaces_around_it() {
        let text = "\n  \n# Naming\n\n\tIndented.\n\n  \n";

        let conventions = Conventions::new([convention("rust", "naming", text)]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"rust:naming\">\n# Naming\n\n\tIndented.\n</convention>\n"
        );
    }

    #[test]
    fn a_quote_in_a_conventions_name_cannot_end_its_tag() {
        let conventions = Conventions::new([convention("rust", "a\"> b & c", "N")]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"rust:a&quot;&gt; b &amp; c\">\nN\n</convention>\n"
        );
    }

    #[test]
    fn no_conventions_give_no_text() {
        assert_eq!(Conventions::new([]).to_string(), "");
    }
}
