use easy_ext::ext;
use std::{collections::BTreeMap, iter, path::Path};

use strum::{Display, EnumIter};
use thiserror::Error;

use crate::domain::lane::Lane;

/// What a changed path is, which decides the lane its review gets. A pull request is reviewed
/// on the most capable lane of its subjects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Display, EnumIter)]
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

impl Paths {
    /// Whether a path can be `subject`: a design and critical code each need a pattern.
    pub fn hold(&self, subject: Subject) -> bool {
        match subject {
            Subject::Design => !self.design.0.is_empty(),
            Subject::CriticalCode => !self.critical.0.is_empty(),
            Subject::Code | Subject::Documents => true,
        }
    }
}

/// Path patterns, each matching case-sensitively against the whole `/`-separated path: `*`
/// within one folder, `**` across any number. A pattern with no wildcard matches that path and
/// every path under it, so `migrations` covers `migrations/**`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct PathPatterns(Vec<PathPattern>);

/// One pattern, and what matches it: itself, and what is under it when it has no wildcard.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct PathPattern {
    written: glob::Pattern,
    under: Option<glob::Pattern>,
}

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
    /// The pattern is empty or has an empty or `.` part, as `src//**` and `src/./**` do.
    #[error(
        "{pattern:?} names no file: it is empty or has an empty or \".\" part, which no path has; \
         write a name between the slashes, such as \"src/**\""
    )]
    Empty {
        /// The pattern.
        pattern: String,
    },
    /// The pattern has a `..` part.
    #[error(
        "{pattern:?} contains a \"..\" part, and a pattern names paths from the repository root: write the path without it"
    )]
    Outside {
        /// The pattern.
        pattern: String,
    },
    /// The pattern ends in a `/`, which no path does.
    #[error("{pattern:?} ends in a slash, which no path does: {fix}")]
    TrailingSlash {
        /// The pattern.
        pattern: String,
        /// What to write instead.
        fix: String,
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
}

impl PathPatterns {
    /// How a pattern matches: case-sensitively, `*` never across a `/`, and a leading `.`
    /// like any other character.
    const OPTIONS: glob::MatchOptions = glob::MatchOptions {
        case_sensitive: true,
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };

    /// The patterns `patterns`, refusing the first that isn't one or that no path could match.
    pub fn parse<'a>(patterns: impl IntoIterator<Item = &'a str>) -> Result<Self, PatternError> {
        patterns
            .into_iter()
            .map(|pattern| {
                if let Some(prefix) = ["/", "./"]
                    .into_iter()
                    .find(|prefix| pattern.starts_with(prefix))
                {
                    return Err(PatternError::Rooted {
                        pattern: pattern.to_owned(),
                        prefix,
                    });
                }
                if pattern.split('/').any(|part| part == "..") {
                    return Err(PatternError::Outside {
                        pattern: pattern.to_owned(),
                    });
                }
                let folder = pattern.trim_end_matches('/');
                if folder.split('/').any(|part| part.is_empty() || part == ".") {
                    return Err(PatternError::Empty {
                        pattern: pattern.to_owned(),
                    });
                }
                if folder.len() < pattern.len() {
                    // Only a pattern with no wildcard also matches what is under it.
                    let fix = if folder.contains(['*', '?', '[']) {
                        format!("write \"{folder}/**\" to match every file under it")
                    } else {
                        format!(
                            "write \"{folder}\" to match that path and everything under it, or \
                             \"{folder}/**\" to match only the files under it"
                        )
                    };
                    return Err(PatternError::TrailingSlash {
                        pattern: pattern.to_owned(),
                        fix,
                    });
                }
                let invalid = |source| PatternError::Invalid {
                    pattern: pattern.to_owned(),
                    source,
                };
                let written = glob::Pattern::new(pattern).map_err(invalid)?;
                let under = (!pattern.contains(['*', '?', '[']))
                    .then(|| glob::Pattern::new(&format!("{pattern}/**")))
                    .transpose()
                    .map_err(invalid)?;
                Ok(PathPattern { written, under })
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// The patterns as they were written.
    pub fn as_strs(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|pattern| pattern.written.as_str())
    }

    /// Whether a pattern matches `path`.
    pub fn matches(&self, path: &str) -> bool {
        self.0
            .iter()
            .flat_map(|pattern| iter::once(&pattern.written).chain(&pattern.under))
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
    fn a_pattern_with_no_wildcard_matches_that_path_and_every_path_under_it() {
        for (pattern, path, matches) in [
            ("migrations", "migrations/0001.sql", true),
            ("migrations", "migrations", true),
            ("migrations", "migrations/a/b.sql", true),
            ("migrations", "migrationsx/a", false),
            ("migrations", "db/migrations/a.sql", false),
            ("src/lib.rs", "src/lib.rs", true),
            ("src/*", "src/a.rs", true),
            ("src/*", "src/a/b.rs", false),
        ] {
            assert_eq!(
                patterns(&[pattern]).matches(path),
                matches,
                "{pattern} {path}"
            );
        }
    }

    #[test]
    fn a_pattern_glob_cannot_read_is_refused_by_name() {
        let error = PathPatterns::parse(["src/**", "a**"]).unwrap_err();

        assert_eq!(error.to_string(), "\"a**\" is not a path pattern");
    }

    #[test]
    fn a_trailing_slash_names_both_fixes() {
        let error = PathPatterns::parse(["designs/"]).unwrap_err();

        assert_eq!(
            error.to_string(),
            "\"designs/\" ends in a slash, which no path does: write \"designs\" to match that \
             path and everything under it, or \"designs/**\" to match only the files under it"
        );
        let wild = PathPatterns::parse(["src/*/"]).unwrap_err();
        assert!(
            wild.to_string()
                .ends_with("write \"src/*/**\" to match every file under it"),
            "{wild}"
        );
    }

    #[test]
    fn a_pattern_no_path_can_match_is_refused_naming_why() {
        for (pattern, reason) in [
            ("/designs/**", "starts with"),
            ("./src/**", "starts with"),
            ("../shared", "contains a \"..\" part"),
            ("src/../../x", "contains a \"..\" part"),
            ("", "names no file"),
            (".", "names no file"),
            ("designs/", "ends in a slash"),
            ("designs//", "ends in a slash"),
            ("../", "contains a \"..\" part"),
            ("src//**", "names no file"),
            ("src/./**", "names no file"),
            ("src/.", "names no file"),
        ] {
            let error = PathPatterns::parse([pattern]).unwrap_err();

            assert!(
                error.to_string().starts_with(&format!("{pattern:?} ")),
                "{error}"
            );
            assert!(error.to_string().contains(reason), "{pattern:?}: {error}");
        }
        assert!(PathPatterns::parse(["a..b/**", ".github/**", "src/.x"]).is_ok());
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
