//! The conventions put in front of the model: the rules in each selected plugin's
//! `skills/conventions/`, and never its tasks.

use std::{collections::BTreeMap, fmt};

use super::plugin::Name;

/// One convention of a plugin revision: its `SKILL.md` as written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Convention {
    plugin: Name,
    name: String,
    text: String,
}

impl Convention {
    /// `name` is the convention's folder, which both clients name the skill by.
    pub(crate) fn new(plugin: Name, name: String, text: String) -> Self {
        Self { plugin, name, text }
    }
}

/// The conventions of every selected plugin, each once, ordered by plugin and then name.
///
/// Its `Display` is the text put in front of the model: each convention whole, frontmatter
/// included, inside a `<convention>` tag naming it as both clients name the skill,
/// `<plugin>:<name>`, with a blank line between conventions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conventions {
    texts: BTreeMap<(Name, String), String>,
}

impl Conventions {
    /// Collects the conventions of any number of revisions. A convention given twice keeps its
    /// first text.
    pub fn new(conventions: impl IntoIterator<Item = Convention>) -> Self {
        let mut texts = BTreeMap::new();
        for Convention { plugin, name, text } in conventions {
            texts.entry((plugin, name)).or_insert(text);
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
            writeln!(f, "<convention name=\"{plugin}:{name}\">")?;
            writeln!(f, "{}", text.trim_end())?;
            writeln!(f, "</convention>")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convention(plugin: &str, name: &str, text: &str) -> Convention {
        Convention::new(
            Name::parse(plugin).unwrap(),
            name.to_owned(),
            text.to_owned(),
        )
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
    fn a_convention_keeps_its_frontmatter_and_loses_its_trailing_whitespace() {
        let text = "---\r\nname: naming\r\n---\r\n\r\n# Naming\r\n\tIndented.\r\n\r\n  \n";

        let conventions = Conventions::new([convention("rust", "naming", text)]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"rust:naming\">\n\
             ---\r\nname: naming\r\n---\r\n\r\n# Naming\r\n\tIndented.\n\
             </convention>\n"
        );
    }

    #[test]
    fn no_conventions_give_no_text() {
        assert_eq!(Conventions::new([]).to_string(), "");
    }
}
