//! The review settings a project commits in `.tjentic/config.toml`: its `[review]` table, which
//! names a procedure for each subject a pull request changes and the paths that are designs and
//! critical code. A procedure is a task skill of a plugin the repository selects, written
//! `<plugin>:<skill>`.
//!
//! ```toml
//! [review]
//! code = "<plugin>:<skill>"
//! design-paths = ["designs/**"]
//! critical-paths = ["src/**", "migrations/**"]
//! ```

use std::string::FromUtf8Error;

use serde::Deserialize;
use thiserror::Error;
use toml::Spanned;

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
        "{FILE} sets review.design but no review.design-paths: name the paths that hold designs, \
         such as [\"designs/**\"], since TJ treats no path as a design by default"
    )]
    DesignWithoutPaths,
    /// The table names a procedure for critical code but no path that is critical, so the
    /// procedure could never apply.
    #[error(
        "{FILE} sets review.critical but no review.critical-paths: name the paths that hold \
         critical code, such as [\"src/**\"], since TJ treats no path as critical by default"
    )]
    CriticalWithoutPaths,
    /// Whether a pattern names a folder of the commit couldn't be read.
    #[error(
        "{FILE} at {commit} sets {key} to {pattern:?}, and git could not say whether it names a folder"
    )]
    Folder {
        /// The commit it was read at, such as the base branch's head.
        commit: String,
        /// The setting, in dotted form.
        key: &'static str,
        /// The pattern.
        pattern: String,
        /// Why.
        #[source]
        source: Box<FileError>,
    },
    /// A design or critical path isn't a pattern.
    #[error("{FILE} sets {key} to a pattern TJ can't match")]
    Pattern {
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

/// The parts of `.tjentic/config.toml` read here: the `[review]` table, and the keys it
/// replaced, kept to refuse them by name.
#[derive(Deserialize)]
struct Document {
    review: Option<Spanned<toml::Value>>,
    #[serde(rename = "review-documents")]
    review_documents: Option<Spanned<toml::Value>>,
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
    #[serde(default)]
    design_paths: Vec<String>,
    #[serde(default)]
    critical_paths: Vec<String>,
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
    let settings = read(text.without_byte_order_mark()).map_err(|error| match error {
        Unread::Toml(source) => ProceduresError::Parse {
            commit: at(),
            source,
        },
        Unread::Settings(error) => error,
    })?;
    // A pattern matches whole file paths, so one that names a folder of the commit matches nothing.
    for (key, patterns) in [
        ("review.design-paths", &settings.paths.design),
        ("review.critical-paths", &settings.paths.critical),
    ] {
        for pattern in patterns
            .texts()
            .filter(|pattern| !pattern.contains(['*', '?', '[']))
        {
            let folder = worktree.holds_folder(commit, pattern).map_err(|source| {
                ProceduresError::Folder {
                    commit: at(),
                    key,
                    pattern: pattern.to_owned(),
                    source: Box::new(source),
                }
            })?;
            if folder {
                return Err(ProceduresError::Pattern {
                    key,
                    source: PatternError::Folder {
                        pattern: pattern.to_owned(),
                    },
                });
            }
        }
    }
    Ok(settings)
}

/// Why a file's text gives no settings: it isn't TOML, or its settings are refused.
enum Unread {
    Toml(Box<toml::de::Error>),
    Settings(ProceduresError),
}

/// The settings in the file's `text`.
fn read(text: &str) -> Result<Settings, Unread> {
    let document: Document = toml::from_str(text).map_err(|error| Unread::Toml(Box::new(error)))?;
    let line = |span: std::ops::Range<usize>| {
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
    if let Some(documents) = document.review_documents {
        return Err(old("review-documents", documents.span()));
    }
    let Some(review) = document.review else {
        return Ok(Settings::default());
    };
    let span = review.span();
    let table = match review.into_inner() {
        // The old layout's `review = "<plugin>:<skill>"`.
        toml::Value::String(_) => return Err(old("review", span)),
        value => Table::deserialize(value).map_err(|source| {
            Unread::Settings(ProceduresError::Table {
                line: line(span),
                source: Box::new(source),
            })
        })?,
    };
    Settings::try_from(table).map_err(Unread::Settings)
}

impl Table {
    /// The design and critical paths the table sets, refusing the first pattern TJ can't match
    /// and naming its key.
    fn paths(&self) -> Result<Paths, ProceduresError> {
        let patterns = |key, patterns: &[String]| {
            PathPatterns::parse(patterns.iter().map(String::as_str))
                .map_err(|source| ProceduresError::Pattern { key, source })
        };
        Ok(Paths {
            design: patterns("review.design-paths", &self.design_paths)?,
            critical: patterns("review.critical-paths", &self.critical_paths)?,
        })
    }
}

impl TryFrom<Table> for Settings {
    type Error = ProceduresError;

    fn try_from(table: Table) -> Result<Self, ProceduresError> {
        if table.design.is_some() && table.design_paths.is_empty() {
            return Err(ProceduresError::DesignWithoutPaths);
        }
        if table.critical.is_some() && table.critical_paths.is_empty() {
            return Err(ProceduresError::CriticalWithoutPaths);
        }
        let paths = table.paths()?;
        let skill = |key, value: Option<String>| {
            value
                .map(|text| Skill::parse(&text))
                .transpose()
                .map_err(|source| ProceduresError::Skill { key, source })
        };
        Ok(Self {
            procedures: Procedures::new(
                skill("review.code", table.code)?,
                skill("review.critical", table.critical)?,
                skill("review.documents", table.documents)?,
                skill("review.design", table.design)?,
            ),
            paths,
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
             documents = \"example-docs:review\"\ndesign-paths = [\"designs/**\"]\n\
             critical-paths = [\"src/**\"]\n",
        ) else {
            panic!("refused");
        };

        assert_eq!(
            settings.procedures,
            Procedures::new(
                Some(skill("example:review")),
                None,
                Some(skill("example-docs:review")),
                None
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
            Some(&skill("example:review"))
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
            ProceduresError::DesignWithoutPaths
        ));
        assert!(matches!(
            refused("[review]\ncritical = \"x:review\"\n"),
            ProceduresError::CriticalWithoutPaths
        ));
        assert!(matches!(
            refused("[review]\ndesign = \"review\"\ndesign-paths = [\"designs/**\"]\n"),
            ProceduresError::Skill {
                key: "review.design",
                ..
            }
        ));
        assert!(matches!(
            refused("[review]\ncritical-paths = [\"src/a**\"]\n"),
            ProceduresError::Pattern {
                key: "review.critical-paths",
                ..
            }
        ));
        let design = refused("[review]\ndesign-paths = [\"designs/a**\"]\n");
        assert_eq!(
            design.to_string(),
            ".tjentic/config.toml sets review.design-paths to a pattern TJ can't match"
        );
    }
}
