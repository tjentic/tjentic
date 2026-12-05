use easy_ext::ext;
use std::{collections::BTreeMap, path::Path};

use strum::Display;
use thiserror::Error;

use crate::domain::lane::Lane;

/// What a changed path is, which decides the lane its review gets. A pull request is reviewed
/// on the most capable lane of its subjects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Display)]
pub enum Subject {
    /// A requirements or design page, under `designs/`.
    #[strum(to_string = "design")]
    Design,
    /// A path one of the repository's `critical-paths` patterns matches.
    #[strum(to_string = "critical code")]
    CriticalCode,
    /// Any other path.
    #[strum(to_string = "code")]
    Code,
    /// A Markdown file outside `designs/`.
    #[strum(to_string = "documents")]
    Documents,
}

impl Subject {
    /// The folder, at the repository's root, that holds designs.
    pub const DESIGNS: &str = "designs/";

    /// The lane a review of this subject gets, as `agent:lanes` rates it: an independent
    /// evaluation of a consequential design, a high-stakes review, or an ordinary one.
    pub fn lane(self) -> Lane {
        match self {
            Self::Design => Lane::L1,
            Self::CriticalCode => Lane::L2,
            Self::Code | Self::Documents => Lane::L4,
        }
    }

    /// The subject of `path`, `/`-separated from the repository's root: a design under
    /// `designs/`, critical code where a pattern of `critical` matches, documents for a
    /// Markdown file, and code otherwise.
    pub fn of(path: &str, critical: &CriticalPaths) -> Self {
        if path.starts_with(Self::DESIGNS) {
            Self::Design
        } else if critical.matches(path) {
            Self::CriticalCode
        } else if path.names_markdown() {
            Self::Documents
        } else {
            Self::Code
        }
    }
}

/// A changed file's `/`-separated path.
#[ext(StrExt)]
impl str {
    /// Whether this path names a Markdown file: its name ends in `.md`, in any case, as a file
    /// named only `.md` does too.
    fn names_markdown(&self) -> bool {
        Path::new(self)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".md"))
    }
}

/// The patterns whose paths are critical code. Each matches case-sensitively against the whole
/// `/`-separated path: `*` within one folder, `**` across any number.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct CriticalPaths(Vec<glob::Pattern>);

/// A `critical-paths` entry isn't a pattern TJ can match.
#[derive(Debug, Error)]
#[error("{pattern:?} is not a path pattern")]
pub struct PatternError {
    pattern: String,
    #[source]
    source: glob::PatternError,
}

impl CriticalPaths {
    /// How a pattern matches: case-sensitively, `*` never across a `/`, and a leading `.`
    /// like any other character.
    const OPTIONS: glob::MatchOptions = glob::MatchOptions {
        case_sensitive: true,
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };

    /// The patterns `patterns`, refusing the first that isn't one.
    pub fn parse<'a>(patterns: impl IntoIterator<Item = &'a str>) -> Result<Self, PatternError> {
        patterns
            .into_iter()
            .map(|pattern| {
                glob::Pattern::new(pattern).map_err(|source| PatternError {
                    pattern: pattern.to_owned(),
                    source,
                })
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// Whether a pattern matches `path`.
    pub fn matches(&self, path: &str) -> bool {
        self.0
            .iter()
            .any(|pattern| pattern.matches_with(path, Self::OPTIONS))
    }
}

/// Each subject a change holds, with its paths.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Subjects(BTreeMap<Subject, Vec<String>>);

impl Subjects {
    /// The subjects of `paths`, given the repository's `critical` patterns.
    pub fn of<'a>(paths: impl IntoIterator<Item = &'a str>, critical: &CriticalPaths) -> Self {
        let mut subjects: BTreeMap<Subject, Vec<String>> = BTreeMap::new();
        for path in paths {
            subjects
                .entry(Subject::of(path, critical))
                .or_default()
                .push(path.to_owned());
        }
        Self(subjects)
    }

    /// The subject whose lane the review gets: the one with the most capable lane, the first
    /// of equals. None for a change of nothing.
    pub fn lead(&self) -> Option<Subject> {
        self.0.keys().copied().min_by_key(|subject| subject.lane())
    }

    /// Each subject, in order, with its paths.
    pub fn iter(&self) -> impl Iterator<Item = (Subject, &[String])> {
        self.0
            .iter()
            .map(|(subject, paths)| (*subject, paths.as_slice()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn critical(patterns: &[&str]) -> CriticalPaths {
        CriticalPaths::parse(patterns.iter().copied()).unwrap()
    }

    fn lead(paths: &[&str]) -> Option<(Subject, Lane)> {
        let rules = critical(&["src/**", "migrations/**"]);
        Subjects::of(paths.iter().copied(), &rules)
            .lead()
            .map(|subject| (subject, subject.lane()))
    }

    #[test]
    fn a_design_critical_code_other_code_documents_and_a_mix_get_their_lanes() {
        assert_eq!(
            lead(&["designs/review/design.md"]),
            Some((Subject::Design, Lane::L1))
        );
        assert_eq!(
            lead(&["src/main.rs", "migrations/2026/up.sql"]),
            Some((Subject::CriticalCode, Lane::L2))
        );
        assert_eq!(
            lead(&["install.sh", ".github/workflows/ci.yml"]),
            Some((Subject::Code, Lane::L4))
        );
        assert_eq!(
            lead(&["docs/README.md", "AGENTS.md"]),
            Some((Subject::Documents, Lane::L4))
        );
        assert_eq!(
            lead(&["docs/README.md", "src/cli.rs", "designs/x.md", "install.sh"]),
            Some((Subject::Design, Lane::L1))
        );
        assert_eq!(
            lead(&["docs/README.md", "src/cli.rs"]),
            Some((Subject::CriticalCode, Lane::L2))
        );
        assert_eq!(lead(&[]), None);
    }

    #[test]
    fn each_path_gets_the_first_rule_that_holds() {
        let rules = critical(&["src/**"]);

        // A design outranks a critical pattern, and a critical pattern outranks Markdown.
        assert_eq!(Subject::of("designs/src/x.rs", &rules), Subject::Design);
        assert_eq!(Subject::of("src/notes.md", &rules), Subject::CriticalCode);
        assert_eq!(Subject::of("docs/A.MD", &rules), Subject::Documents);
        // Only the root's `designs/` holds designs.
        assert_eq!(Subject::of("docs/designs/x.md", &rules), Subject::Documents);
        assert_eq!(Subject::of("md", &rules), Subject::Code);
    }

    #[test]
    fn a_pattern_matches_the_whole_path_case_sensitively_and_star_stays_in_one_folder() {
        let rules = critical(&["src/**", "tj/*.rs", "**/schema.rs"]);

        assert!(rules.matches("src/a.rs"));
        assert!(rules.matches("src/domain/review/subject.rs"));
        assert!(rules.matches("tj/main.rs"));
        assert!(!rules.matches("tj/cli/review.rs"));
        assert!(rules.matches("schema.rs"));
        assert!(rules.matches("a/b/schema.rs"));
        assert!(!rules.matches("SRC/a.rs"));
        assert!(!rules.matches("tests/src/a.rs"));
        assert!(!rules.matches("source/a.rs"));
        assert!(!CriticalPaths::default().matches("src/a.rs"));
    }

    #[test]
    fn a_pattern_glob_cannot_read_is_refused_by_name() {
        let error = CriticalPaths::parse(["src/**", "a**"]).unwrap_err();

        assert_eq!(error.to_string(), "\"a**\" is not a path pattern");
    }

    #[test]
    fn subjects_keep_their_paths_in_order() {
        let subjects = Subjects::of(["a.md", "src/x.rs", "b.md"], &critical(&["src/**"]));

        assert_eq!(
            subjects.iter().collect::<Vec<_>>(),
            vec![
                (Subject::CriticalCode, &["src/x.rs".to_owned()][..]),
                (
                    Subject::Documents,
                    &["a.md".to_owned(), "b.md".to_owned()][..]
                ),
            ]
        );
    }
}
