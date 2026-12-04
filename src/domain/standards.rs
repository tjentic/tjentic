//! The conventions put in front of the model: the rules in each selected plugin's
//! `skills/conventions/`, and never its tasks.

use std::{collections::BTreeMap, fmt};

use super::plugin::Name;

/// One convention of a plugin revision: the text of its `SKILL.md` after the frontmatter.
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

/// The conventions of every selected plugin, ordered by plugin and then name.
///
/// Its `Display` is the text put in front of the model: each convention's text, without the
/// blank lines and spaces around it, inside a `<convention>` tag naming it as both clients name
/// the skill, `<plugin>:<name>`, with a blank line between conventions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conventions {
    texts: BTreeMap<(Name, String), String>,
}

impl Conventions {
    /// Collects the conventions of any number of revisions.
    pub fn new(conventions: impl IntoIterator<Item = Convention>) -> Self {
        let texts = conventions
            .into_iter()
            .map(|Convention { plugin, name, text }| ((plugin, name), text))
            .collect();
        Self { texts }
    }

    /// Each convention's name, `<plugin>:<name>`, as its tag gives it.
    pub(crate) fn names(&self) -> impl Iterator<Item = String> {
        self.texts
            .keys()
            .map(|(plugin, name)| format!("{plugin}:{name}"))
    }
}

impl fmt::Display for Conventions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, ((plugin, name), text)) in self.texts.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            writeln!(f, "<convention name=\"{plugin}:{name}\">")?;
            writeln!(f, "{}", text.trim())?;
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
        ]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"diesel:persistence\">\nD\n</convention>\n\n\
             <convention name=\"rust:naming\">\nN\n</convention>\n\n\
             <convention name=\"rust:testing\">\nT\n</convention>\n"
        );
    }

    #[test]
    fn a_convention_loses_the_blank_lines_and_spaces_around_it() {
        let conventions = Conventions::new([convention("rust", "naming", "\n  \n# Naming\n\n")]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"rust:naming\">\n# Naming\n</convention>\n"
        );
    }

    #[test]
    fn no_conventions_give_no_text() {
        assert_eq!(Conventions::new([]).to_string(), "");
    }
}
