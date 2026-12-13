use easy_ext::ext;
use std::{collections::BTreeMap, path::Path};

use strum::Display;
use thiserror::Error;

use crate::domain::lane::Lane;

/// What a changed path is, which decides the lane its review gets. A pull request is reviewed
/// on the most capable lane of its subjects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Display)]
pub enum Subject {
    /// A path one of the repository's `design-paths` patterns matches, such as its requirements
    /// and designs.
    #[strum(to_string = "design")]
    Design,
    /// A path one of the repository's `critical-paths` patterns matches.
    #[strum(to_string = "critical code")]
    CriticalCode,
    /// Any other path.
    #[strum(to_string = "code")]
    Code,
    /// Any other Markdown file.
    #[strum(to_string = "documents")]
    Documents,
}

impl Subject {
    /// The lane a review of this subject gets: an independent evaluation of a consequential
    /// design, a high-stakes review, or an ordinary one.
    pub fn lane(self) -> Lane {
        match self {
            Self::Design => Lane::L1,
            Self::CriticalCode => Lane::L2,
            Self::Code | Self::Documents => Lane::L4,
        }
    }

    /// The subject of `path`, `/`-separated from the repository's root: a design where a design
    /// pattern of `paths` matches, critical code where a critical one does, documents for a
    /// Markdown file, and code otherwise.
    pub fn of(path: &str, paths: &Paths) -> Self {
        if paths.design.matches(path) {
            Self::Design
        } else if paths.critical.matches(path) {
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

/// The patterns a repository gives each subject it names by path. Without a pattern, no path is
/// a design or critical code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Paths {
    /// The paths that are designs, such as requirements and design pages.
    pub design: PathPatterns,
    /// The paths that are critical code.
    pub critical: PathPatterns,
}

/// Path patterns, each matching case-sensitively against the whole `/`-separated path: `*`
/// within one folder, `**` across any number.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct PathPatterns(Vec<glob::Pattern>);

/// A path pattern isn't one TJ can match.
#[derive(Debug, Error)]
pub enum PatternError {
    /// The text isn't a pattern.
    #[error("{pattern:?} is not a path pattern")]
    Invalid {
        /// The text.
        pattern: String,
        /// Why.
        #[source]
        source: glob::PatternError,
    },
    /// The pattern names no file: it is empty or the current folder.
    #[error("{pattern:?} names no file: write a path such as \"src/**\"")]
    Empty {
        /// The pattern.
        pattern: String,
    },
    /// The pattern leaves the repository.
    #[error("{pattern:?} goes above the repository root: write a path from the root")]
    Outside {
        /// The pattern.
        pattern: String,
    },
    /// The pattern starts at the repository root, which a path never does.
    #[error(
        "{pattern:?} starts with {prefix:?}, and a pattern matches paths from the repository \
         root: write it without"
    )]
    Rooted {
        /// The pattern.
        pattern: String,
        /// What it starts with.
        prefix: &'static str,
    },
    /// The pattern names a folder. A pattern matches a file's whole path, so it would match
    /// nothing.
    #[error(
        "{pattern:?} names a folder, and a pattern matches only whole file paths: write \
         \"{}/**\" to match every file under it",
        pattern.trim_end_matches('/')
    )]
    Folder {
        /// The pattern.
        pattern: String,
    },
}

impl PathPatterns {
    /// How a pattern matches: case-sensitively, `*` never across a `/`, and a leading `.`
    /// like any other character.
    const OPTIONS: glob::MatchOptions = glob::MatchOptions {
        case_sensitive: true,
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };

    /// The patterns `patterns`, refusing the first that isn't one or that names a folder.
    pub fn parse<'a>(patterns: impl IntoIterator<Item = &'a str>) -> Result<Self, PatternError> {
        patterns
            .into_iter()
            .map(|pattern| {
                if pattern.is_empty() || pattern == "." {
                    return Err(PatternError::Empty {
                        pattern: pattern.to_owned(),
                    });
                }
                if pattern.split('/').any(|part| part == "..") {
                    return Err(PatternError::Outside {
                        pattern: pattern.to_owned(),
                    });
                }
                if let Some(prefix) = ["/", "./"]
                    .into_iter()
                    .find(|prefix| pattern.starts_with(prefix))
                {
                    return Err(PatternError::Rooted {
                        pattern: pattern.to_owned(),
                        prefix,
                    });
                }
                if pattern.ends_with('/') {
                    return Err(PatternError::Folder {
                        pattern: pattern.to_owned(),
                    });
                }
                glob::Pattern::new(pattern).map_err(|source| PatternError::Invalid {
                    pattern: pattern.to_owned(),
                    source,
                })
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// The patterns' text, in the order they were given.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(glob::Pattern::as_str)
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
    /// The subjects of `changed`, given the repository's patterns for each subject, `paths`.
    pub fn of<'a>(changed: impl IntoIterator<Item = &'a str>, paths: &Paths) -> Self {
        let mut subjects: BTreeMap<Subject, Vec<String>> = BTreeMap::new();
        for path in changed {
            subjects
                .entry(Subject::of(path, paths))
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

    fn patterns(patterns: &[&str]) -> PathPatterns {
        PathPatterns::parse(patterns.iter().copied()).unwrap()
    }

    fn paths(design: &[&str], critical: &[&str]) -> Paths {
        Paths {
            design: patterns(design),
            critical: patterns(critical),
        }
    }

    fn lead(changed: &[&str]) -> Option<(Subject, Lane)> {
        let rules = paths(&["designs/**"], &["src/**", "migrations/**"]);
        Subjects::of(changed.iter().copied(), &rules)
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
        let rules = paths(&["designs/**"], &["src/**", "designs/**"]);

        // A design outranks a critical pattern, and a critical pattern outranks Markdown.
        assert_eq!(Subject::of("designs/src/x.rs", &rules), Subject::Design);
        assert_eq!(Subject::of("src/notes.md", &rules), Subject::CriticalCode);
        assert_eq!(Subject::of("docs/A.MD", &rules), Subject::Documents);
        // A pattern matches the whole path, so only the root's `designs/` holds designs.
        assert_eq!(Subject::of("docs/designs/x.md", &rules), Subject::Documents);
        assert_eq!(Subject::of("md", &rules), Subject::Code);
    }

    #[test]
    fn without_patterns_no_path_is_a_design_or_critical() {
        let none = Paths::default();

        assert_eq!(Subject::of("designs/x.md", &none), Subject::Documents);
        assert_eq!(Subject::of("src/main.rs", &none), Subject::Code);
        // Any folder can hold a repository's designs.
        let elsewhere = paths(&["docs/rfcs/**"], &[]);
        assert_eq!(Subject::of("docs/rfcs/1.md", &elsewhere), Subject::Design);
        assert_eq!(Subject::of("designs/x.md", &elsewhere), Subject::Documents);
    }

    #[test]
    fn a_pattern_matches_the_whole_path_case_sensitively_and_star_stays_in_one_folder() {
        let rules = patterns(&["src/**", "tj/*.rs", "**/schema.rs"]);

        assert!(rules.matches("src/a.rs"));
        assert!(rules.matches("src/domain/review/subject.rs"));
        assert!(rules.matches("tj/main.rs"));
        assert!(!rules.matches("tj/cli/review.rs"));
        assert!(rules.matches("schema.rs"));
        assert!(rules.matches("a/b/schema.rs"));
        assert!(!rules.matches("SRC/a.rs"));
        assert!(!rules.matches("tests/src/a.rs"));
        assert!(!rules.matches("source/a.rs"));
        assert!(!PathPatterns::default().matches("src/a.rs"));
    }

    #[test]
    fn a_pattern_glob_cannot_read_is_refused_by_name() {
        let error = PathPatterns::parse(["src/**", "a**"]).unwrap_err();

        assert_eq!(error.to_string(), "\"a**\" is not a path pattern");
    }

    #[test]
    fn a_folder_is_refused_with_the_pattern_that_matches_its_files() {
        let error = PathPatterns::parse(["designs/**", "designs/"]).unwrap_err();

        assert_eq!(
            error.to_string(),
            "\"designs/\" names a folder, and a pattern matches only whole file paths: write \
             \"designs/**\" to match every file under it"
        );
    }

    #[test]
    fn a_pattern_that_starts_at_the_root_is_refused_since_no_path_does() {
        for pattern in ["/designs/**", "./src/**"] {
            let error = PathPatterns::parse([pattern]).unwrap_err();

            assert!(
                error
                    .to_string()
                    .starts_with(&format!("{pattern:?} starts with")),
                "{error}"
            );
        }
    }

    #[test]
    fn a_pattern_that_goes_above_the_root_is_refused() {
        for pattern in ["../shared", "src/../../x"] {
            let error = PathPatterns::parse([pattern]).unwrap_err();

            assert!(
                error.to_string().contains("above the repository root"),
                "{error}"
            );
        }
        assert!(PathPatterns::parse(["a..b/**"]).is_ok());
    }

    #[test]
    fn an_empty_pattern_and_the_current_folder_are_refused() {
        for pattern in ["", "."] {
            let error = PathPatterns::parse([pattern]).unwrap_err();

            assert!(error.to_string().contains("names no file"), "{error}");
        }
    }

    #[test]
    fn subjects_keep_their_paths_in_order() {
        let subjects = Subjects::of(["a.md", "src/x.rs", "b.md"], &paths(&[], &["src/**"]));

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
