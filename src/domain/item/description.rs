//! A work item's description: its problem, when it is done, its design and any details, each a
//! Markdown section TJ writes and reads back the same in GitHub Issues and Azure Boards.

use std::{
    fmt::{self, Write as _},
    ops::Range,
};

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use thiserror::Error;

use super::{Field, Gap};

/// What is wrong, in visible text that may span lines.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Problem(String);

/// The text can't be a work item's problem.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProblemError {
    /// It has no visible text.
    #[error("a work item's problem must have visible text")]
    Empty,
    /// It holds a heading TJ reads as the start of another section.
    #[error("a work item's problem can't hold a `## {0}` heading, which starts another section")]
    Section(&'static str),
    /// It leaves a code fence or HTML comment open, which would swallow the sections after it.
    #[error("a work item's problem leaves a code fence or HTML comment open: close it")]
    Unclosed,
}

impl Problem {
    /// Accept visible text without its surrounding blank space. Carriage returns ending a line
    /// are dropped, so the same text from any platform is the same problem.
    pub fn new(text: &str) -> Result<Self, ProblemError> {
        let text = unix(text);
        let text = text.trim();
        if text.is_empty() {
            return Err(ProblemError::Empty);
        }
        if let Some((section, _)) = sections(text).first() {
            return Err(ProblemError::Section(section.heading()));
        }
        // The section TJ writes after it must still read as one.
        let next = format!("{text}\n\n## {}\n", Section::DoneWhen.heading());
        if sections(&next).is_empty() {
            return Err(ProblemError::Unclosed);
        }
        Ok(Self(text.to_owned()))
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Each result that finishes a work item: at least one, each one line of visible text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DoneWhen(Vec<String>);

/// The lines can't say when a work item is done.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DoneWhenError {
    /// There are none.
    #[error("say when the work item is done, in at least one line")]
    Empty,
    /// One has no visible text.
    #[error("each line of when a work item is done must have visible text")]
    Blank,
    /// One spans lines or holds control characters.
    #[error("`{0}` is not one line: give each result of when a work item is done on its own")]
    Lines(String),
}

impl DoneWhen {
    /// Accept `lines`, each trimmed.
    pub fn new<S: AsRef<str>>(lines: &[S]) -> Result<Self, DoneWhenError> {
        if lines.is_empty() {
            return Err(DoneWhenError::Empty);
        }
        lines
            .iter()
            .map(|line| {
                let line = line.as_ref().trim();
                if line.is_empty() {
                    Err(DoneWhenError::Blank)
                } else if line.chars().any(char::is_control) {
                    Err(DoneWhenError::Lines(line.to_owned()))
                } else {
                    Ok(line.to_owned())
                }
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// Each line, in order.
    pub fn lines(&self) -> &[String] {
        &self.0
    }
}

/// The path of a work item's design in its repository, such as `designs/priority/design.md`:
/// relative, with `/` between folders, and never leaving the repository through `..`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Design(String);

/// The text can't be a design's path.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DesignError {
    /// It is empty.
    #[error("a design's path must not be empty")]
    Empty,
    /// It starts at the root or a drive, so it isn't relative to the repository.
    #[error("`{0}` is not relative to the repository: give a path such as designs/NAME/design.md")]
    Absolute(String),
    /// It climbs out through `..`.
    #[error("`{0}` leaves its folder through `..`")]
    Parent(String),
    /// It holds `\`, a backquote or a control character.
    #[error("`{0}` holds a character a design's path can't: use `/` between folders")]
    Characters(String),
}

impl Design {
    /// The word that removes a work item's design.
    pub const NONE: &str = "none";

    /// Accept a relative path, without surrounding blank space or a leading `./`.
    pub fn parse(text: &str) -> Result<Self, DesignError> {
        let text = text.trim();
        let text = text.strip_prefix("./").unwrap_or(text);
        if text.is_empty() {
            return Err(DesignError::Empty);
        }
        if text
            .chars()
            .any(|c| c == '\\' || c == '`' || c.is_control())
        {
            return Err(DesignError::Characters(text.to_owned()));
        }
        let drive = text.as_bytes().get(1) == Some(&b':');
        if text.starts_with('/') || drive {
            return Err(DesignError::Absolute(text.to_owned()));
        }
        if text.split('/').any(|segment| segment == "..") {
            return Err(DesignError::Parent(text.to_owned()));
        }
        Ok(Self(text.to_owned()))
    }

    /// The path.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Design {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Anything else about a work item, in text that may span lines and hold any Markdown.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Details(String);

impl Details {
    /// `text` without its surrounding blank space, or nothing when it has no visible text.
    pub fn new(text: &str) -> Option<Self> {
        let text = unix(text);
        let text = text.trim();
        (!text.is_empty()).then(|| Self(text.to_owned()))
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A work item's description: its problem, when it is done, and optionally its design and
/// anything else.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Description {
    problem: Problem,
    done_when: DoneWhen,
    design: Option<Design>,
    details: Option<Details>,
}

/// A section of the description, in the order TJ writes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Problem,
    DoneWhen,
    Design,
    Details,
}

impl Section {
    const ALL: [Self; 4] = [Self::Problem, Self::DoneWhen, Self::Design, Self::Details];

    fn heading(self) -> &'static str {
        match self {
            Self::Problem => "Problem",
            Self::DoneWhen => "Done when",
            Self::Design => "Design",
            Self::Details => "Details",
        }
    }
}

impl Description {
    /// A description of these parts.
    pub fn new(
        problem: Problem,
        done_when: DoneWhen,
        design: Option<Design>,
        details: Option<Details>,
    ) -> Self {
        Self {
            problem,
            done_when,
            design,
            details,
        }
    }

    /// What is wrong.
    pub fn problem(&self) -> &Problem {
        &self.problem
    }

    /// Each result that finishes it.
    pub fn done_when(&self) -> &DoneWhen {
        &self.done_when
    }

    /// The path of its accepted design.
    pub fn design(&self) -> Option<&Design> {
        self.design.as_ref()
    }

    /// Anything else.
    pub fn details(&self) -> Option<&Details> {
        self.details.as_ref()
    }

    /// The same description with `design`, or none.
    #[must_use]
    pub fn with_design(self, design: Option<Design>) -> Self {
        Self { design, ..self }
    }

    /// The Markdown TJ writes: a `##` section for each part it has.
    pub fn render(&self) -> String {
        let mut text = format!(
            "## {}\n\n{}\n\n## {}\n\n",
            Section::Problem.heading(),
            self.problem.0,
            Section::DoneWhen.heading()
        );
        for line in &self.done_when.0 {
            text.push_str("- ");
            text.push_str(line);
            text.push('\n');
        }
        if let Some(design) = &self.design {
            let _ = write!(
                text,
                "\n## {}\n\n`{}`\n",
                Section::Design.heading(),
                design.0
            );
        }
        if let Some(details) = &self.details {
            let _ = write!(
                text,
                "\n## {}\n\n{}\n",
                Section::Details.heading(),
                details.0
            );
        }
        text
    }

    /// Read back a description TJ wrote, or say what it lacks. A heading inside a code block or
    /// a list isn't a section, and everything after `## Details` is the details.
    pub fn read(text: &str) -> Result<Self, Vec<Gap>> {
        Sections::read(text).description()
    }
}

/// What a description's sections hold: each one TJ could read, and what it lacks, so an edit
/// can keep the sections that read and ask only for the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sections {
    problem: Option<Problem>,
    done_when: Option<DoneWhen>,
    design: Option<Design>,
    details: Option<Details>,
    gaps: Vec<Gap>,
    unread: Vec<String>,
    headed: bool,
}

impl Sections {
    /// Read the sections of `text`, as [`Description::read`] does, keeping each that reads.
    pub fn read(text: &str) -> Self {
        let text = unix(text);
        let found = sections(&text);
        let body = |section: Section| -> Option<&str> {
            let index = found.iter().position(|(found, _)| *found == section)?;
            let start = found[index].1.end;
            let end = found
                .get(index + 1)
                .map_or(text.len(), |(_, next)| next.start);
            Some(text[start..end].trim())
        };
        let mut gaps = Vec::new();
        // The text of each section that holds something TJ can't read, which an edit keeps.
        let mut unread = Vec::new();
        let problem = match body(Section::Problem) {
            None | Some("") => {
                gaps.push(Gap::Missing(Field::Problem));
                None
            }
            Some(text) => Problem::new(text)
                .map_err(|_| {
                    gaps.push(Gap::Invalid {
                        field: Field::Problem,
                        value: text.to_owned(),
                    });
                    unread.push(text.to_owned());
                })
                .ok(),
        };
        let done_when = match body(Section::DoneWhen) {
            None => {
                gaps.push(Gap::Missing(Field::DoneWhen));
                None
            }
            Some(text) => {
                let lines: Option<Vec<&str>> = text
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(|line| {
                        let line = line.trim_start();
                        ["- ", "* ", "+ "]
                            .into_iter()
                            .find_map(|marker| line.strip_prefix(marker))
                    })
                    .collect();
                if let Some(Ok(done)) = lines.map(|lines| DoneWhen::new(&lines)) {
                    Some(done)
                } else {
                    gaps.push(Gap::Invalid {
                        field: Field::DoneWhen,
                        value: text.to_owned(),
                    });
                    unread.push(text.to_owned());
                    None
                }
            }
        };
        let design = match body(Section::Design) {
            None => None,
            Some(text) => {
                let path = text.trim().trim_matches('`');
                if let Ok(design) = Design::parse(path) {
                    Some(design)
                } else {
                    gaps.push(Gap::Invalid {
                        field: Field::Design,
                        value: text.to_owned(),
                    });
                    None
                }
            }
        };
        // Text someone put above the first section is kept, as the start of the details.
        let before = found
            .first()
            .map_or("", |(_, heading)| text[..heading.start].trim());
        let details = match (before, body(Section::Details)) {
            ("", details) => details.and_then(Details::new),
            (before, None | Some("")) => Details::new(before),
            (before, Some(details)) => Details::new(&format!("{before}\n\n{details}")),
        };
        Self {
            problem,
            done_when,
            design,
            details,
            gaps,
            unread,
            headed: !found.is_empty(),
        }
    }

    /// The whole description, or what it lacks.
    pub fn description(self) -> Result<Description, Vec<Gap>> {
        match (self.problem, self.done_when) {
            (Some(problem), Some(done_when)) if self.gaps.is_empty() => Ok(Description::new(
                problem,
                done_when,
                self.design,
                self.details,
            )),
            _ => Err(self.gaps),
        }
    }

    /// Its problem, if it reads.
    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_ref()
    }

    /// When it is done, if it reads.
    pub fn done_when(&self) -> Option<&DoneWhen> {
        self.done_when.as_ref()
    }

    /// Its design, if it has one that reads.
    pub fn design(&self) -> Option<&Design> {
        self.design.as_ref()
    }

    /// Its details, if any.
    pub fn details(&self) -> Option<&Details> {
        self.details.as_ref()
    }

    /// What it lacks.
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    /// The text of the problem and done when sections TJ couldn't read, if any, which an
    /// edit keeps as details rather than drop.
    pub fn unread(&self) -> Option<String> {
        (!self.unread.is_empty()).then(|| self.unread.join("\n\n"))
    }

    /// Whether the text has any of TJ's section headings, so it is TJ's sections rather than
    /// text written without them.
    pub fn is_headed(&self) -> bool {
        self.headed
    }
}

/// `text` with the carriage return ending each line dropped.
fn unix(text: &str) -> String {
    text.split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The sections `text` holds, in order, each with the place of its heading: only top-level
/// `##` headings named as a section, each after the one before, and nothing after `Details`,
/// which holds the rest.
fn sections(text: &str) -> Vec<(Section, Range<usize>)> {
    let mut found: Vec<(Section, Range<usize>)> = Vec::new();
    let mut depth = 0usize;
    let mut heading: Option<(Range<usize>, String)> = None;
    for (event, range) in Parser::new(text).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading {
                level: HeadingLevel::H2,
                ..
            }) if depth == 0 => {
                heading = Some((range, String::new()));
                depth += 1;
            }
            Event::Start(_) => depth += 1,
            Event::Text(words) | Event::Code(words) => {
                if let Some((_, name)) = &mut heading {
                    name.push_str(&words);
                }
            }
            Event::End(TagEnd::Heading(HeadingLevel::H2)) if depth == 1 => {
                depth -= 1;
                let Some((range, name)) = heading.take() else {
                    continue;
                };
                let after = found.last().map(|(last, _)| *last);
                if after == Some(Section::Details) {
                    break;
                }
                if let Some(section) = Section::ALL.into_iter().find(|section| {
                    section.heading() == name.trim() && after.is_none_or(|after| *section > after)
                }) {
                    found.push((section, range));
                }
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn description() -> Description {
        Description::new(
            Problem::new(
                "Each re-review reads the whole pull request again.\n\nSo rounds never settle.",
            )
            .unwrap(),
            DoneWhen::new(&[
                "A re-review reads only what changed.",
                "Rounds stop at a cap.",
            ])
            .unwrap(),
            Some(Design::parse("designs/review-rounds/design.md").unwrap()),
            Details::new("## Old text\n\n```\n## Problem\n```\n"),
        )
    }

    #[test]
    fn a_description_reads_back_as_it_was_written() {
        let text = description().render();
        assert!(text.starts_with("## Problem\n\nEach re-review"), "{text}");
        assert!(
            text.contains(
                "## Done when\n\n- A re-review reads only what changed.\n- Rounds stop at a cap.\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("## Design\n\n`designs/review-rounds/design.md`\n"),
            "{text}"
        );
        assert_eq!(Description::read(&text), Ok(description()));
        // GitHub may give it back with Windows line endings.
        assert_eq!(
            Description::read(&text.replace('\n', "\r\n")),
            Ok(description())
        );
    }

    #[test]
    fn a_heading_inside_a_code_block_or_a_list_is_not_a_section() {
        let text =
            "## Problem\n\n```\n## Done when\n```\n\n- ## Design\n\n## Done when\n\n- Done\n";
        let read = Description::read(text).unwrap();
        assert!(read.problem().as_str().contains("```\n## Done when\n```"));
        assert_eq!(read.done_when().lines(), ["Done"]);
        assert_eq!(read.design(), None);
    }

    #[test]
    fn a_description_without_its_sections_says_what_is_missing() {
        assert_eq!(
            Description::read("Steps:\n1. Sign in"),
            Err(vec![
                Gap::Missing(Field::Problem),
                Gap::Missing(Field::DoneWhen)
            ])
        );
        assert!(matches!(
            Description::read("## Problem\n\nx\n\n## Done when\n\nprose\n").unwrap_err()[..],
            [Gap::Invalid {
                field: Field::DoneWhen,
                ..
            }]
        ));
    }

    #[test]
    fn a_section_that_does_not_read_is_reported_with_its_text_and_kept() {
        let read = Sections::read("## Problem\n\nIt fails:\n```\nlog\n\n## Done when\n\n- Done\n");
        assert_eq!(
            read.gaps(),
            [
                Gap::Invalid {
                    field: Field::Problem,
                    value: "It fails:\n```\nlog\n\n## Done when\n\n- Done".to_owned(),
                },
                Gap::Missing(Field::DoneWhen),
            ]
        );
        assert_eq!(
            read.unread().as_deref(),
            Some("It fails:\n```\nlog\n\n## Done when\n\n- Done")
        );
        assert!(read.is_headed());
    }

    #[test]
    fn a_problem_has_visible_text_and_starts_no_section() {
        assert_eq!(Problem::new(" \r\n"), Err(ProblemError::Empty));
        assert_eq!(
            Problem::new("x\n\n## Done when\n\ny"),
            Err(ProblemError::Section("Done when"))
        );
        assert_eq!(Problem::new("a\r\nb\r\n").unwrap().as_str(), "a\nb");
    }

    #[test]
    fn each_done_when_line_is_one_line_of_text() {
        assert_eq!(DoneWhen::new::<&str>(&[]), Err(DoneWhenError::Empty));
        assert_eq!(DoneWhen::new(&[" "]), Err(DoneWhenError::Blank));
        assert!(matches!(
            DoneWhen::new(&["a\nb"]),
            Err(DoneWhenError::Lines(_))
        ));
    }

    #[test]
    fn a_design_is_a_relative_path_inside_the_repository() {
        assert_eq!(
            Design::parse("./designs/a.md").unwrap().as_str(),
            "designs/a.md"
        );
        for (text, kind) in [
            ("", "empty"),
            ("/etc/passwd", "absolute"),
            ("C:/x.md", "absolute"),
            ("designs/../../x.md", "parent"),
            ("designs\\a.md", "characters"),
            ("a`b", "characters"),
        ] {
            let error = Design::parse(text).unwrap_err();
            let found = match error {
                DesignError::Empty => "empty",
                DesignError::Absolute(_) => "absolute",
                DesignError::Parent(_) => "parent",
                DesignError::Characters(_) => "characters",
            };
            assert_eq!(found, kind, "{text}");
        }
    }

    #[test]
    fn a_problem_that_leaves_a_fence_or_comment_open_is_refused() {
        assert_eq!(Problem::new("```\nlog"), Err(ProblemError::Unclosed));
        assert_eq!(Problem::new("<!-- note"), Err(ProblemError::Unclosed));
        assert!(Problem::new("```\nlog\n```").is_ok());
    }

    #[test]
    fn text_above_the_first_section_is_kept_as_details() {
        let read = Description::read(
            "See the thread.\n\n## Problem\n\nIt fails.\n\n## Done when\n\n- It works.\n",
        )
        .unwrap();
        assert_eq!(read.details().unwrap().as_str(), "See the thread.");
        let both = Description::read(
            "Top.\n\n## Problem\n\nIt fails.\n\n## Done when\n\n- It works.\n\n## Details\n\nMore.\n",
        )
        .unwrap();
        assert_eq!(both.details().unwrap().as_str(), "Top.\n\nMore.");
    }
}
