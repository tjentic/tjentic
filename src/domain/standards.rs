//! Skills' texts put in front of the model, each tagged with its name: a review's conventions,
//! the rules in each selected plugin's `skills/conventions/`, and a session's always-on skills.

use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
};

use thiserror::Error;

use super::plugin::Name;

/// One skill of a plugin revision, such as a convention: the text of its `SKILL.md` after the
/// frontmatter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Convention {
    plugin: TagName,
    name: String,
    text: String,
}

/// A name that can go in a convention's tag, `<convention name="<plugin>:<name>">`: not empty,
/// and without whitespace, `"`, `<`, `>` or `:`. A plugin of another marketplace follows that
/// marketplace's naming rules, so its name is only held to these.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TagName(String);

/// The text can't go in a skill's tag.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0:?} can't name a skill: a name is not empty and has no space, quote, `<`, `>` or `:`")]
pub struct ConventionNameError(String);

impl TagName {
    /// Accept `text` if a convention's tag can hold it.
    pub fn parse(text: &str) -> Result<Self, ConventionNameError> {
        if text.is_empty()
            || text
                .chars()
                .any(|char| char.is_whitespace() || matches!(char, '"' | '<' | '>' | ':'))
        {
            return Err(ConventionNameError(text.to_owned()));
        }
        Ok(Self(text.to_owned()))
    }
}

/// Every plugin name of the tjentic marketplace can go in a tag.
impl From<Name> for TagName {
    fn from(name: Name) -> Self {
        Self(name.as_str().to_owned())
    }
}

impl fmt::Display for TagName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Convention {
    /// `name` is the convention's folder, which both clients name the skill by. It goes in the
    /// convention's tag, as [`TagName`] says.
    pub(crate) fn new(
        plugin: impl Into<TagName>,
        name: String,
        text: String,
    ) -> Result<Self, ConventionNameError> {
        TagName::parse(&name)?;
        Ok(Self {
            plugin: plugin.into(),
            name,
            text,
        })
    }
}

/// Two plugins of one name, from different marketplaces, both have a skill of one name.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("two selected plugins named {plugin} both have the skill {name}: select only one of them")]
pub struct TwiceError {
    /// The plugins' name.
    plugin: TagName,
    /// The skill's name.
    name: String,
}

/// The conventions or always-on skills of every selected plugin, ordered by plugin and then
/// name.
///
/// Its `Display` is the text put in front of the model: each convention's text, without the
/// blank lines and spaces around it, inside a `<convention>` tag naming it as both clients name
/// the skill, `<plugin>:<name>`, with a blank line between conventions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conventions {
    texts: BTreeMap<(TagName, String), String>,
}

impl Conventions {
    /// Collects the conventions of the revisions of one selection, which name each of them
    /// once: a plugin's name is unique, and its reader refuses two skills of one name in it.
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
            convention("example", "testing", "T"),
            convention("another", "persistence", "D"),
            convention("example", "naming", "N"),
        ]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"another:persistence\">\nD\n</convention>\n\n\
             <convention name=\"example:naming\">\nN\n</convention>\n\n\
             <convention name=\"example:testing\">\nT\n</convention>\n"
        );
    }

    #[test]
    fn a_convention_loses_the_blank_lines_and_spaces_around_it() {
        let conventions = Conventions::new([convention("example", "naming", "\n  \n# Naming\n\n")]);

        assert_eq!(
            conventions.to_string(),
            "<convention name=\"example:naming\">\n# Naming\n</convention>\n"
        );
    }

    #[test]
    fn a_name_that_would_break_its_tag_is_refused() {
        for name in ["", "bad name", "a\"b", "a<b", "a>b", "a:b", "tab\there"] {
            let refused = Convention::new(
                Name::parse("example").unwrap(),
                name.to_owned(),
                String::new(),
            );

            assert_eq!(
                refused,
                Err(ConventionNameError(name.to_owned())),
                "{name:?}"
            );
        }
    }

    #[test]
    fn another_marketplace_s_plugin_name_needs_only_to_fit_the_tag() {
        let plugin = TagName::parse("My_Notes.v2").unwrap();
        let conventions =
            Conventions::new([Convention::new(plugin, "pace".to_owned(), "P".to_owned()).unwrap()]);

        assert_eq!(
            conventions.names().collect::<Vec<_>>(),
            ["My_Notes.v2:pace"]
        );
        for refused in ["", "my notes", "a:b", "a\"b"] {
            assert_eq!(
                TagName::parse(refused),
                Err(ConventionNameError(refused.to_owned()))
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
                plugin: TagName::parse("notes").unwrap(),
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
