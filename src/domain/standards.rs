//! The conventions put in front of the model: the rules in each selected plugin's
//! `skills/conventions/`, and never its tasks.

use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
};

use thiserror::Error;

use super::plugin::Name;

/// One convention of a plugin revision: the text of its `SKILL.md` after the frontmatter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Convention {
    plugin: Name,
    name: String,
    text: String,
}

/// A convention's name can't go in its tag, `<convention name="<plugin>:<name>">`.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "{0:?} can't name a convention: a name is not empty and has no space, quote, `<`, `>` or `:`"
)]
pub struct ConventionNameError(String);

impl Convention {
    /// `name` is the convention's folder, which both clients name the skill by. It goes in the
    /// convention's tag, so it can't be empty or hold whitespace, `"`, `<`, `>` or `:`.
    pub(crate) fn new(
        plugin: Name,
        name: String,
        text: String,
    ) -> Result<Self, ConventionNameError> {
        if name.is_empty()
            || name
                .chars()
                .any(|char| char.is_whitespace() || matches!(char, '"' | '<' | '>' | ':'))
        {
            return Err(ConventionNameError(name));
        }
        Ok(Self { plugin, name, text })
    }
}

/// Two plugins of one name, from different marketplaces, both have a convention of one name.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "two selected plugins named {plugin} both have the convention {name}: select only one of them"
)]
pub struct TwiceError {
    /// The plugins' name.
    plugin: Name,
    /// The convention's name.
    name: String,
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
    /// Collects the conventions of the revisions of one selection, which name each of them
    /// once: a plugin's name and a convention's folder are each unique.
    pub fn new(conventions: impl IntoIterator<Item = Convention>) -> Self {
        let texts = conventions
            .into_iter()
            .map(|Convention { plugin, name, text }| ((plugin, name), text))
            .collect();
        Self { texts }
    }

    /// Adds the conventions of a plugin from another marketplace, refusing one whose plugin and
    /// convention names are already here.
    pub fn add(
        &mut self,
        conventions: impl IntoIterator<Item = Convention>,
    ) -> Result<(), TwiceError> {
        for Convention { plugin, name, text } in conventions {
            match self.texts.entry((plugin, name)) {
                Entry::Vacant(entry) => {
                    entry.insert(text);
                }
                Entry::Occupied(entry) => {
                    let (plugin, name) = entry.key().clone();
                    return Err(TwiceError { plugin, name });
                }
            }
        }
        Ok(())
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
        .unwrap()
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
    fn a_name_that_would_break_its_tag_is_refused() {
        for name in ["", "bad name", "a\"b", "a<b", "a>b", "a:b", "tab\there"] {
            let refused =
                Convention::new(Name::parse("rust").unwrap(), name.to_owned(), String::new());

            assert_eq!(
                refused,
                Err(ConventionNameError(name.to_owned())),
                "{name:?}"
            );
        }
    }

    #[test]
    fn a_convention_named_twice_is_refused_and_one_named_once_is_added() {
        let mut conventions = Conventions::new([convention("notes", "pace", "A")]);

        assert_eq!(conventions.add([convention("notes", "voice", "B")]), Ok(()));
        assert_eq!(
            conventions.add([convention("notes", "pace", "C")]),
            Err(TwiceError {
                plugin: Name::parse("notes").unwrap(),
                name: "pace".to_owned()
            })
        );
        assert_eq!(
            conventions.names().collect::<Vec<_>>(),
            ["notes:pace", "notes:voice"]
        );
        assert!(conventions.to_string().contains("\nA\n"));
    }

    #[test]
    fn no_conventions_give_no_text() {
        assert_eq!(Conventions::new([]).to_string(), "");
    }
}
