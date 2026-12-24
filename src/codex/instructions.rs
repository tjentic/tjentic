//! The developer instructions TJ gives a Codex thread, and whether they fit on the command line.

use std::ffi::OsString;

use newtype_uuid::TypedUuid;
use thiserror::Error;

use crate::domain::{item::handoff, note::Briefing, session::Launch, standards::Skills};

/// What names a launch in its thread's instructions, followed by the launch's ID.
pub const LAUNCH_LABEL: &str = "TJ managed launch";

/// The instructions for a thread of `launch`: the user's own, which Codex's `-c` would replace,
/// then the launch's label, TJ's hint about handing work off, the memory `notes` with their
/// index, which Codex doesn't load, then the selected always-on skills, each part apart by a
/// blank line.
pub fn compose(
    own: Option<&str>,
    launch: TypedUuid<Launch>,
    notes: &Briefing,
    always_on: &Skills,
) -> String {
    let label = format!("{LAUNCH_LABEL} {launch}");
    let hint = handoff::hint();
    let notes = notes.with_index();
    let always_on = always_on.to_string();
    [
        own.unwrap_or_default(),
        &label,
        &hint,
        &notes,
        always_on.trim_end(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n\n")
}

/// A command line too long for the system to start.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TooLongError {
    /// One argument is longer than Linux takes.
    #[error(
        "an argument to Codex is {length} bytes, and the system takes at most {limit}: mark fewer skills always-on or shorten your developer instructions"
    )]
    Argument {
        /// Its length.
        length: usize,
        /// The most the system takes.
        limit: usize,
    },
    /// The whole command line is longer than Windows takes.
    #[error(
        "Codex's command line is {length} characters, and Windows takes at most {limit}: mark fewer skills always-on or shorten your developer instructions"
    )]
    Line {
        /// Its length.
        length: usize,
        /// The most Windows takes.
        limit: usize,
    },
}

/// The longest argument Linux takes, `MAX_ARG_STRLEN`, less its terminating NUL.
const ARGUMENT_LIMIT: usize = 128 * 1024 - 1;
/// The longest command line Windows takes, in UTF-16 units, less its terminating NUL.
const LINE_LIMIT: usize = 32_766;

/// Whether `program` with `arguments` can be started: on Unix each argument within Linux's
/// limit, and on Windows the whole line, as the standard library quotes it, within Windows'.
pub fn fits(program: &OsString, arguments: &[OsString]) -> Result<(), TooLongError> {
    if cfg!(windows) {
        let length: usize = std::iter::once(program)
            .chain(arguments)
            .map(|argument| quoted_length(&argument.to_string_lossy()))
            .sum();
        if length > LINE_LIMIT {
            return Err(TooLongError::Line {
                length,
                limit: LINE_LIMIT,
            });
        }
    } else if let Some(length) = arguments
        .iter()
        .map(|argument| argument.as_encoded_bytes().len())
        .find(|length| *length > ARGUMENT_LIMIT)
    {
        return Err(TooLongError::Argument {
            length,
            limit: ARGUMENT_LIMIT,
        });
    }
    Ok(())
}

/// The UTF-16 length of `argument` once quoted for Windows' command line, with the space
/// before it: at most two quotes, and a backslash before each quote and doubled backslash.
fn quoted_length(argument: &str) -> usize {
    let escapes = argument.chars().filter(|c| matches!(c, '"' | '\\')).count();
    argument.encode_utf16().count() + escapes + 3
}

#[cfg(test)]
mod tests {
    use newtype_uuid::GenericUuid;

    use super::*;
    use crate::domain::{plugin::Name, standards::Skill};

    fn launch() -> TypedUuid<Launch> {
        TypedUuid::from_untyped_uuid(uuid::Uuid::from_u128(7))
    }

    #[test]
    fn the_user_s_own_text_comes_first_then_the_label_the_hint_the_notes_and_the_skills() {
        let conventions = Skills::new([Skill::new(
            Name::parse("example").unwrap(),
            "naming".to_owned(),
            "Name things.".to_owned(),
        )
        .unwrap()]);

        let notes = Briefing {
            index: "- [tabs](tabs.md) — Use tabs".to_owned(),
            ..Briefing::default()
        };

        let text = compose(Some("Mine."), launch(), &notes, &conventions);

        assert_eq!(
            text,
            format!(
                "Mine.\n\n{LAUNCH_LABEL} {}\n\n{}\n\n{}\n\n<skill name=\"example:naming\">\nName \
                 things.\n</skill>",
                launch(),
                handoff::hint(),
                notes.with_index()
            )
        );
    }

    #[test]
    fn missing_parts_leave_no_blank_lines() {
        let notes = Briefing::default();

        assert_eq!(
            compose(Some(""), launch(), &notes, &Skills::new([])),
            format!(
                "{LAUNCH_LABEL} {}\n\n{}\n\n{}",
                launch(),
                handoff::hint(),
                notes.rule()
            )
        );
    }

    #[test]
    fn an_argument_past_the_system_s_limit_does_not_fit() {
        let program = OsString::from("codex");
        let long = OsString::from("x".repeat(128 * 1024));

        let fitted = fits(&program, &[long]);

        assert!(fitted.is_err());
        assert!(fits(&program, &[OsString::from("short")]).is_ok());
    }
}
