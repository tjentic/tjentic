//! Skills' texts put in front of the model, each tagged with its name: a review's skills,
//! the rules in each selected plugin's `skills/conventions/`, and a session's always-on skills. And what work an agent does only with a
//! skill's text in front of it.

/// One file of a commit.
pub mod content;
/// What a skill covers.
pub mod coverage;
/// What an agent does that no one file, command or tool shows.
pub mod moment;
/// The examples a skill's author gives to show that it loads when it should.
pub mod proof;
/// The files a tool call writes, the commands it runs and the tools it uses.
pub mod step;

use std::{
    collections::{BTreeMap, HashSet, btree_map::Entry},
    fmt,
};

use thiserror::Error;

use self::coverage::Listed;
use super::plugin::Name;

/// One skill of a plugin revision, such as a convention: the text of its `SKILL.md` after the
/// frontmatter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Skill {
    plugin: TagName,
    name: String,
    text: String,
}

/// A name that can go in a skill's tag, `<skill name="<plugin>:<name>">`: not empty,
/// and without whitespace, `"`, `<`, `>` or `:`. A plugin of another marketplace follows that
/// marketplace's naming rules, so its name is only held to these.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TagName(String);

/// The text can't go in a skill's tag.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0:?} can't name a skill: a name is not empty and has no space, quote, `<`, `>` or `:`")]
pub struct SkillNameError(String);

impl TagName {
    /// Accept `text` if a skill's tag can hold it.
    pub fn parse(text: &str) -> Result<Self, SkillNameError> {
        if text.is_empty()
            || text
                .chars()
                .any(|char| char.is_whitespace() || matches!(char, '"' | '<' | '>' | ':'))
        {
            return Err(SkillNameError(text.to_owned()));
        }
        Ok(Self(text.to_owned()))
    }
}

/// Every plugin name of the marketplace TJ pins can go in a tag.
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

impl Skill {
    /// `name` is the skill's folder, which both clients name the skill by. It goes in the
    /// skill's tag, as [`TagName`] says.
    pub(crate) fn new(
        plugin: impl Into<TagName>,
        name: String,
        text: String,
    ) -> Result<Self, SkillNameError> {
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

/// The skills of every selected plugin, whether a review's conventions or a session's always-on
/// skills, ordered by plugin and then name.
///
/// Its `Display` is the text put in front of the model: each skill's text, without the
/// blank lines and spaces around it, inside a `<skill>` tag naming it as both clients name
/// the skill, `<plugin>:<name>`, with a blank line between skills.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Skills {
    texts: BTreeMap<(TagName, String), String>,
}

impl Skills {
    /// Collects the skills of the revisions of one selection, which name each of them
    /// once: a plugin's name is unique, and its reader refuses two skills of one name in it.
    pub fn new(skills: impl IntoIterator<Item = Skill>) -> Self {
        let texts = skills
            .into_iter()
            .map(|Skill { plugin, name, text }| ((plugin, name), text))
            .collect();
        Self { texts }
    }

    /// Adds the skills of a plugin from another marketplace, refusing one whose plugin and
    /// skill names are already here.
    pub fn add(&mut self, skills: impl IntoIterator<Item = Skill>) -> Result<(), TwiceError> {
        for Skill { plugin, name, text } in skills {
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

    /// Adds a plugin of another marketplace: its `always_on` skills here, and its `others` to
    /// `listed`, those of the session. Refuses one that is always on or covers a step and whose
    /// plugin and skill names such a skill already has, since an agent couldn't tell the two
    /// apart. Of two with one name, one that is neither gives way.
    pub(crate) fn join(
        &mut self,
        listed: &mut Vec<Listed>,
        always_on: Vec<Skill>,
        others: Vec<Listed>,
    ) -> Result<(), TwiceError> {
        let (covering, plain): (Vec<_>, Vec<_>) = others
            .into_iter()
            .partition(|skill| !skill.coverage().is_empty());
        let covers = |plugin: &TagName, name: &str| {
            listed
                .iter()
                .filter(|skill| !skill.coverage().is_empty())
                .any(|skill| (skill.plugin(), skill.name()) == (plugin, name))
        };
        let new = always_on.iter().map(|skill| (&skill.plugin, &*skill.name));
        for (plugin, name) in new.chain(covering.iter().map(|new| (new.plugin(), new.name()))) {
            let key = (plugin.clone(), name.to_owned());
            if covers(plugin, name) || self.texts.contains_key(&key) {
                let (plugin, name) = key;
                return Err(TwiceError { plugin, name });
            }
        }
        self.add(always_on)?;
        listed.extend(covering);
        listed.extend(plain);
        listed.sort_by_key(|skill| skill.coverage().is_empty());
        let mut named: HashSet<String> = self.names().collect();
        listed.retain(|skill| named.insert(skill.to_string()));
        Ok(())
    }

    /// Each skill's name, `<plugin>:<name>`, as its tag gives it.
    pub fn names(&self) -> impl Iterator<Item = String> {
        self.texts
            .keys()
            .map(|(plugin, name)| format!("{plugin}:{name}"))
    }
}

impl fmt::Display for Skills {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, ((plugin, name), text)) in self.texts.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            writeln!(f, "<skill name=\"{plugin}:{name}\">")?;
            writeln!(f, "{}", text.trim())?;
            writeln!(f, "</skill>")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(plugin: &str, name: &str, text: &str) -> Skill {
        Skill::new(
            Name::parse(plugin).unwrap(),
            name.to_owned(),
            text.to_owned(),
        )
        .unwrap()
    }

    #[test]
    fn skills_come_out_by_plugin_and_then_name() {
        let skills = Skills::new([
            skill("example", "testing", "T"),
            skill("another", "persistence", "D"),
            skill("example", "naming", "N"),
        ]);

        assert_eq!(
            skills.to_string(),
            "<skill name=\"another:persistence\">\nD\n</skill>\n\n\
             <skill name=\"example:naming\">\nN\n</skill>\n\n\
             <skill name=\"example:testing\">\nT\n</skill>\n"
        );
    }

    #[test]
    fn a_skill_loses_the_blank_lines_and_spaces_around_it() {
        let skills = Skills::new([skill("example", "naming", "\n  \n# Naming\n\n")]);

        assert_eq!(
            skills.to_string(),
            "<skill name=\"example:naming\">\n# Naming\n</skill>\n"
        );
    }

    #[test]
    fn a_name_that_would_break_its_tag_is_refused() {
        for name in ["", "bad name", "a\"b", "a<b", "a>b", "a:b", "tab\there"] {
            let refused = Skill::new(
                Name::parse("example").unwrap(),
                name.to_owned(),
                String::new(),
            );

            assert_eq!(refused, Err(SkillNameError(name.to_owned())), "{name:?}");
        }
    }

    #[test]
    fn another_marketplace_s_plugin_name_needs_only_to_fit_the_tag() {
        let plugin = TagName::parse("My_Notes.v2").unwrap();
        let skills = Skills::new([Skill::new(plugin, "pace".to_owned(), "P".to_owned()).unwrap()]);

        assert_eq!(skills.names().collect::<Vec<_>>(), ["My_Notes.v2:pace"]);
        for refused in ["", "my notes", "a:b", "a\"b"] {
            assert_eq!(
                TagName::parse(refused),
                Err(SkillNameError(refused.to_owned()))
            );
        }
    }

    #[test]
    fn a_skill_named_twice_is_refused_and_one_named_once_is_added() {
        let mut skills = Skills::new([skill("notes", "pace", "A")]);

        assert_eq!(skills.add([skill("notes", "voice", "B")]), Ok(()));
        assert_eq!(
            skills.add([skill("notes", "pace", "C")]),
            Err(TwiceError {
                plugin: TagName::parse("notes").unwrap(),
                name: "pace".to_owned()
            })
        );
        assert_eq!(
            skills.names().collect::<Vec<_>>(),
            ["notes:pace", "notes:voice"]
        );
        assert!(skills.to_string().contains("\nA\n"));
    }
}
