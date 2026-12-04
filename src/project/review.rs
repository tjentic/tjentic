//! The review procedures a project names in its committed `.tjentic/config.toml`: `review` for
//! every pull request and `review-documents` for documentation alone.

use std::string::FromUtf8Error;

use serde::Deserialize;
use thiserror::Error;

use crate::{
    domain::{
        forge::Oid,
        review::{Procedures, Skill, SkillError},
    },
    worktree::{FileError, Worktree},
};

/// The file, relative to the repository's root.
pub const FILE: &str = ".tjentic/config.toml";

/// The committed settings name no procedure TJ can follow.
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
    /// The file isn't TOML, or a procedure isn't text.
    #[error("{FILE} at {commit} is not valid settings")]
    Parse {
        /// The commit it was read at, such as the base branch's head.
        commit: String,
        /// Why.
        #[source]
        source: Box<toml::de::Error>,
    },
    /// A procedure names no skill.
    #[error("{FILE} sets {key} to no skill")]
    Skill {
        /// The setting.
        key: &'static str,
        /// Why.
        #[source]
        source: SkillError,
    },
}

/// The parts of `.tjentic/config.toml` read here.
#[derive(Deserialize)]
struct Document {
    review: Option<String>,
    #[serde(rename = "review-documents")]
    review_documents: Option<String>,
}

/// The procedures `worktree`'s repository names at `commit`, such as the base branch's head, so
/// the pull request under review can't choose its own. A commit without the file names none.
pub fn procedures(worktree: &Worktree, commit: &Oid) -> Result<Procedures, ProceduresError> {
    let at = || commit.as_str().to_owned();
    let Some(bytes) = worktree
        .file_at(commit, FILE)
        .map_err(|source| ProceduresError::Read {
            commit: at(),
            source,
        })?
    else {
        return Ok(Procedures::default());
    };
    let text = String::from_utf8(bytes).map_err(|source| ProceduresError::Encoding {
        commit: at(),
        source,
    })?;
    let document: Document = toml::from_str(&text).map_err(|source| ProceduresError::Parse {
        commit: at(),
        source: Box::new(source),
    })?;
    Procedures::try_from(document)
}

impl TryFrom<Document> for Procedures {
    type Error = ProceduresError;

    fn try_from(document: Document) -> Result<Self, ProceduresError> {
        let skill = |key, value: Option<String>| {
            value
                .map(|text| Skill::parse(&text))
                .transpose()
                .map_err(|source| ProceduresError::Skill { key, source })
        };
        Ok(Procedures::new(
            skill("review", document.review)?,
            skill("review-documents", document.review_documents)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Procedures, ProceduresError> {
        Procedures::try_from(toml::from_str::<Document>(text).unwrap())
    }

    #[test]
    fn the_procedures_are_skills_beside_other_settings() {
        let procedures =
            read("merge = \"agents\"\nreview = \"dev:review\"\nreview-documents = \"documentation:review\"\n")
                .unwrap();
        assert_eq!(
            procedures,
            Procedures::new(
                Some(Skill::parse("dev:review").unwrap()),
                Some(Skill::parse("documentation:review").unwrap())
            )
        );
        assert_eq!(read("merge = \"agents\"\n").unwrap(), Procedures::default());
    }

    #[test]
    fn a_procedure_that_names_no_skill_is_refused() {
        let error = read("review = \"review\"\n").unwrap_err();
        assert!(matches!(
            error,
            ProceduresError::Skill { key: "review", .. }
        ));
        assert!(toml::from_str::<Document>("review = 3\n").is_err());
    }
}
