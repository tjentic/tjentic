//! The review settings a project commits in `.tjentic/config.toml`: its `[review]` table, which
//! names a procedure for each subject a pull request changes and the paths that are designs and
//! critical code. A procedure is a task skill of a plugin the repository selects, written
//! `<plugin>:<skill>`. The paths choose only those subjects' procedures: the review's lane is
//! the one its caller states with `tj review --lane`.
//!
//! ```toml
//! [review]
//! code = "<plugin>:<skill>"
//! critical = "<plugin>:<skill>"
//! critical-paths = ["src/**", "migrations/**"]
//! ```

use std::{ops::Range, string::FromUtf8Error};

use serde::{Deserialize, de::IntoDeserializer as _};
use thiserror::Error;
use toml::de::{DeTable, DeValue};

use crate::{
    config::StrExt as _,
    domain::{
        forge::Oid,
        review::{
            Procedures, Skill, SkillError,
            subject::{PathPatterns, Paths, PatternError},
        },
    },
    worktree::{FileError, Worktree},
};

/// The file, relative to the repository's root.
pub const FILE: &str = ".tjentic/config.toml";

/// What replaced the paths' old use, choosing the review's lane.
const LANE: &str = "tj review --lane";

/// The keys the `[review]` table replaced, each with its replacement.
const RETIRED: [(&str, &str); 2] = [
    ("review", "review.code"),
    ("review-documents", "review.documents"),
];

/// The committed settings give no review TJ can follow.
#[derive(Debug, Error)]
pub enum ProceduresError {
    /// The file can't be read at the commit.
    #[error("cannot read {FILE} at {commit}")]
    Read {
        /// The commit it was read at, such as the base branch's head.
        commit: String,
        /// Why.
        #[source]
        source: FileError,
    },
    /// The file isn't text.
    #[error("{FILE} at {commit} is not UTF-8 text")]
    Encoding {
        /// The commit it was read at, such as the base branch's head.
        commit: String,
        /// Why.
        #[source]
        source: FromUtf8Error,
    },
    /// The file isn't TOML.
    #[error("{FILE} at {commit} is not valid settings")]
    Parse {
        /// The commit it was read at, such as the base branch's head.
        commit: String,
        /// Why.
        #[source]
        source: Box<toml::de::Error>,
    },
    /// The file sets a key the `[review]` table replaced.
    #[error("{FILE}:{line}: {key} was replaced by {replacement}")]
    OldKey {
        /// The retired key.
        key: &'static str,
        /// The key in the `[review]` table that replaced it, in dotted form.
        replacement: &'static str,
        /// The line that sets it, from 1.
        line: usize,
    },
    /// The `[review]` table holds a key TJ doesn't know, or a value of the wrong type.
    #[error(
        "{FILE}:{line}: review is not a table TJ can read; it takes code, critical, documents, \
         design, design-paths and critical-paths, and a newer TJ may know another key"
    )]
    Table {
        /// The line that starts the table, from 1.
        line: usize,
        /// Why.
        #[source]
        source: Box<toml::de::Error>,
    },
    /// A procedure names no skill.
    #[error("{FILE} sets {key} to no skill: give <plugin>:<skill>")]
    Skill {
        /// The setting, in dotted form.
        key: &'static str,
        /// Why.
        #[source]
        source: SkillError,
    },
    /// The table names a procedure for designs but no path that is one, so the procedure could
    /// never apply.
    #[error(
        "{FILE}:{line}: review.design is set but review.design-paths is not: name the paths that hold \
         designs, such as [\"designs/**\"], since TJ treats no path as a design by default"
    )]
    DesignWithoutPaths {
        /// The line of `review.design`, from 1.
        line: usize,
    },
    /// The table names a procedure for critical code but no path that is critical, so the
    /// procedure could never apply.
    #[error(
        "{FILE}:{line}: review.critical is set but review.critical-paths is not: name the paths that hold \
         critical code, such as [\"src/**\"], since TJ treats no path as critical by default"
    )]
    CriticalWithoutPaths {
        /// The line of `review.critical`, from 1.
        line: usize,
    },
    /// The table names design or critical paths but not their procedure. The paths once chose
    /// the review's lane, which the caller of `tj review` now states, so alone they do nothing.
    #[error(
        "{FILE}:{line}: {key} without {procedure} chose only the review's lane, which was \
         replaced by {LANE}: set {procedure} to name its paths' procedure, or remove {key}"
    )]
    PathsWithoutProcedure {
        /// The line of the paths' key, from 1.
        line: usize,
        /// The paths' setting, in dotted form.
        key: &'static str,
        /// The procedure's setting, in dotted form.
        procedure: &'static str,
    },
    /// A list of design or critical paths is empty, so it names no path.
    #[error(
        "{FILE}:{line}: {key} is an empty list, which names no path: list the paths, such as \
         [\"src/**\"], or remove the key"
    )]
    EmptyPaths {
        /// The line of the key, from 1.
        line: usize,
        /// The setting, in dotted form.
        key: &'static str,
    },
    /// A design or critical path isn't a pattern.
    #[error("{FILE}:{line}: {key} holds a pattern TJ can't match")]
    Pattern {
        /// The line of the key, from 1.
        line: usize,
        /// The setting, in dotted form.
        key: &'static str,
        /// Why.
        #[source]
        source: PatternError,
    },
}

/// How a repository has its pull requests reviewed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Settings {
    /// The procedure for each subject.
    pub procedures: Procedures,
    /// The paths that are designs and critical code.
    pub paths: Paths,
}

/// The `[review]` table. Each key left out is its default: no procedure, which is TJ's own,
/// and no design or critical paths.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Table {
    code: Option<String>,
    critical: Option<String>,
    documents: Option<String>,
    design: Option<String>,
    design_paths: Option<Vec<String>>,
    critical_paths: Option<Vec<String>>,
}

/// The review settings `worktree`'s repository commits at `commit`, the base branch's head, so
/// the pull request under review can't choose its own review. A commit without the file, or a
/// file without the table, gives the defaults.
pub fn settings(worktree: &Worktree, commit: &Oid) -> Result<Settings, ProceduresError> {
    let at = || commit.as_str().to_owned();
    let Some(bytes) = worktree
        .file_at(commit, FILE)
        .map_err(|source| ProceduresError::Read {
            commit: at(),
            source,
        })?
    else {
        return Ok(Settings::default());
    };
    let text = String::from_utf8(bytes).map_err(|source| ProceduresError::Encoding {
        commit: at(),
        source,
    })?;
    read(text.without_byte_order_mark()).map_err(|error| match error {
        Unread::Toml(source) => ProceduresError::Parse {
            commit: at(),
            source,
        },
        Unread::Settings(error) => error,
    })
}

/// Why a file's text gives no settings: it isn't TOML, or its settings are refused.
enum Unread {
    Toml(Box<toml::de::Error>),
    Settings(ProceduresError),
}

/// The settings in the file's `text`, which is parsed once: the keys' lines come from that parse.
fn read(text: &str) -> Result<Settings, Unread> {
    let root = DeTable::parse(text).map_err(|error| Unread::Toml(Box::new(error)))?;
    let line = |span: Range<usize>| {
        text.get(..span.start)
            .map_or(0, |before| before.matches('\n').count())
            + 1
    };
    let old = |key: &'static str, span| {
        let replacement = RETIRED
            .iter()
            .find_map(|&(retired, replacement)| (retired == key).then_some(replacement))
            .unwrap_or(key);
        Unread::Settings(ProceduresError::OldKey {
            key,
            replacement,
            line: line(span),
        })
    };
    if let Some(documents) = root.get_ref().get("review-documents") {
        return Err(old("review-documents", documents.span()));
    }
    let Some(review) = root.get_ref().get("review") else {
        return Ok(Settings::default());
    };
    let header = line(review.span());
    // The old layout's `review = "<plugin>:<skill>"`.
    if matches!(review.get_ref(), DeValue::String(_)) {
        return Err(old("review", review.span()));
    }
    let table = Table::deserialize(review.clone().into_deserializer()).map_err(|source| {
        Unread::Settings(ProceduresError::Table {
            line: header,
            source: Box::new(source),
        })
    })?;
    // The key's own line, and the table's where the key can't be found.
    let line_of = |key: &str| {
        review
            .get_ref()
            .as_table()
            .and_then(|table| table.get(key.trim_start_matches("review.")))
            .map_or(header, |value| line(value.span()))
    };
    table.settings(line_of).map_err(Unread::Settings)
}

impl Table {
    /// The settings the table gives, whose keys `line_of` finds the line of, from 1.
    fn settings(self, line_of: impl Fn(&str) -> usize) -> Result<Settings, ProceduresError> {
        if self.design.is_some() && self.design_paths.is_none() {
            return Err(ProceduresError::DesignWithoutPaths {
                line: line_of("review.design"),
            });
        }
        if self.critical.is_some() && self.critical_paths.is_none() {
            return Err(ProceduresError::CriticalWithoutPaths {
                line: line_of("review.critical"),
            });
        }
        for (paths, key, procedure) in [
            (
                self.design_paths.is_some() && self.design.is_none(),
                "review.design-paths",
                "review.design",
            ),
            (
                self.critical_paths.is_some() && self.critical.is_none(),
                "review.critical-paths",
                "review.critical",
            ),
        ] {
            if paths {
                return Err(ProceduresError::PathsWithoutProcedure {
                    line: line_of(key),
                    key,
                    procedure,
                });
            }
        }
        let paths = self.paths(&line_of)?;
        let skill = |key, value: Option<String>| {
            value
                .map(|text| Skill::parse(&text))
                .transpose()
                .map_err(|source| ProceduresError::Skill { key, source })
        };
        Ok(Settings {
            procedures: Procedures::new(
                skill("review.code", self.code)?,
                skill("review.critical", self.critical)?,
                skill("review.documents", self.documents)?,
                skill("review.design", self.design)?,
            ),
            paths,
        })
    }

    /// The design and critical paths the table sets, refusing the first empty list or pattern
    /// TJ can't match, and naming its key.
    fn paths(&self, line_of: impl Fn(&str) -> usize) -> Result<Paths, ProceduresError> {
        let patterns = |key: &'static str, patterns: Option<&Vec<String>>| {
            let line = line_of(key);
            let patterns = patterns.map_or(&[][..], Vec::as_slice);
            PathPatterns::parse(patterns.iter().map(String::as_str))
                .map_err(|source| ProceduresError::Pattern { line, key, source })
        };
        let empty = |key: &'static str, patterns: &Option<Vec<String>>| {
            patterns
                .as_ref()
                .is_some_and(Vec::is_empty)
                .then(|| ProceduresError::EmptyPaths {
                    line: line_of(key),
                    key,
                })
        };
        if let Some(error) = empty("review.design-paths", &self.design_paths)
            .or_else(|| empty("review.critical-paths", &self.critical_paths))
        {
            return Err(error);
        }
        Ok(Paths {
            design: patterns("review.design-paths", self.design_paths.as_ref())?,
            critical: patterns("review.critical-paths", self.critical_paths.as_ref())?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::review::subject::Subject;

    fn refused(text: &str) -> ProceduresError {
        match read(text) {
            Ok(settings) => panic!("read {settings:?}"),
            Err(Unread::Toml(error)) => panic!("not TOML: {error}"),
            Err(Unread::Settings(error)) => error,
        }
    }

    fn skill(text: &str) -> Skill {
        Skill::parse(text).unwrap()
    }

    #[test]
    fn the_review_table_names_a_procedure_per_subject_and_the_design_and_critical_paths() {
        let Ok(settings) = read(
            "merge = \"agents\"\n\n[review]\ncode = \"example:review\"\n\
             documents = \"example-docs:review\"\ndesign = \"example-designs:review\"\n\
             design-paths = [\"designs/**\"]\ncritical-paths = [\"src/**\"]\n\
             critical = \"example:critical-review\"\n",
        ) else {
            panic!("refused");
        };

        assert_eq!(
            settings.procedures,
            Procedures::new(
                Some(skill("example:review")),
                Some(skill("example:critical-review")),
                Some(skill("example-docs:review")),
                Some(skill("example-designs:review"))
            )
        );
        assert_eq!(
            settings.paths,
            Paths {
                design: PathPatterns::parse(["designs/**"]).unwrap(),
                critical: PathPatterns::parse(["src/**"]).unwrap(),
            }
        );
        assert_eq!(
            settings.procedures.of(Subject::CriticalCode),
            Some(&skill("example:critical-review"))
        );
    }

    #[test]
    fn paths_without_their_procedure_are_refused_naming_the_lane_that_replaced_them() {
        let critical =
            refused("[review]\ncode = \"example:review\"\ncritical-paths = [\"src/**\"]\n");
        assert_eq!(
            critical.to_string(),
            ".tjentic/config.toml:3: review.critical-paths without review.critical chose only the \
             review's lane, which was replaced by tj review --lane: set review.critical to name \
             its paths' procedure, or remove review.critical-paths"
        );
        // This repository's settings before lanes were stated.
        let design = refused(
            "[review]\ncode = \"dev:review\"\ndocuments = \"documentation:review\"\n\
             design-paths = [\"designs/**\"]\ncritical-paths = [\"src/**\", \"migrations/**\"]\n",
        );
        assert!(
            matches!(
                design,
                ProceduresError::PathsWithoutProcedure {
                    line: 4,
                    key: "review.design-paths",
                    procedure: "review.design",
                }
            ),
            "{design}"
        );
    }

    #[test]
    fn no_table_and_an_empty_one_are_the_defaults() {
        for text in [
            "",
            "merge = \"agents\"\n",
            "[review]\n",
            "\u{feff}[review]\n",
        ] {
            let read = settings_of(text);
            assert_eq!(read, Settings::default(), "{text:?}");
        }
    }

    fn settings_of(text: &str) -> Settings {
        match read(text.without_byte_order_mark()) {
            Ok(settings) => settings,
            Err(Unread::Toml(error)) => panic!("{text:?} is not TOML: {error}"),
            Err(Unread::Settings(error)) => panic!("refused {text:?}: {error}"),
        }
    }

    #[test]
    fn the_old_keys_are_refused_naming_their_replacement_and_line() {
        let error = refused("merge = \"agents\"\nreview = \"example:review\"\n");
        assert_eq!(
            error.to_string(),
            ".tjentic/config.toml:2: review was replaced by review.code"
        );
    }

    #[test]
    fn review_documents_is_refused_beside_either_layout() {
        for text in [
            "review = \"example:review\"\nreview-documents = \"example-docs:review\"\n",
            "review-documents = \"example-docs:review\"\n[review]\ncode = \"example:review\"\n",
        ] {
            assert!(
                matches!(
                    refused(text),
                    ProceduresError::OldKey {
                        key: "review-documents",
                        replacement: "review.documents",
                        ..
                    }
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn an_unknown_key_a_wrong_type_a_bad_skill_or_pattern_is_refused() {
        let unknown = refused("\n[review]\ncode = \"example:review\"\nlane = \"L4\"\n");
        assert!(matches!(unknown, ProceduresError::Table { line: 2, .. }));
        assert!(unknown.to_string().contains("a newer TJ may know"));
        assert!(matches!(
            refused("[review]\ncritical-paths = \"src/**\"\n"),
            ProceduresError::Table { .. }
        ));
        assert!(matches!(
            refused("review = 3\n"),
            ProceduresError::Table { .. }
        ));
        assert!(matches!(
            refused("[review]\ndesign = \"x:review\"\n"),
            ProceduresError::DesignWithoutPaths { line: 2 }
        ));
        assert!(matches!(
            refused("[review]\ncritical = \"x:review\"\n"),
            ProceduresError::CriticalWithoutPaths { line: 2 }
        ));
        assert!(matches!(
            refused("[review]\ndesign = \"review\"\ndesign-paths = [\"designs/**\"]\n"),
            ProceduresError::Skill {
                key: "review.design",
                ..
            }
        ));
        assert!(matches!(
            refused("[review]\ncritical = \"x:review\"\ncritical-paths = [\"src/a**\"]\n"),
            ProceduresError::Pattern {
                line: 3,
                key: "review.critical-paths",
                ..
            }
        ));
        let empty = refused("[review]\ncritical = \"example:review\"\ncritical-paths = []\n");
        assert_eq!(
            empty.to_string(),
            ".tjentic/config.toml:3: review.critical-paths is an empty list, which names no \
             path: list the paths, such as [\"src/**\"], or remove the key"
        );
        assert!(matches!(
            refused("[review]\ndesign = \"x:review\"\ndesign-paths = []\n"),
            ProceduresError::EmptyPaths {
                line: 3,
                key: "review.design-paths"
            }
        ));
        let design =
            refused("[review]\ndesign = \"example:review\"\ndesign-paths = [\"designs/a**\"]\n");
        assert_eq!(
            design.to_string(),
            ".tjentic/config.toml:3: review.design-paths holds a pattern TJ can't match"
        );
    }
}
