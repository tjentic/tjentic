//! The tracker items that text names in a project.

use std::path::Path;

use thiserror::Error;

use super::{Destination, Purpose, SelectError};
use crate::domain::tracker::{ParseError, Provider, Reference, Selection};

/// Text names no item of the project.
#[derive(Debug, Error)]
pub enum ReferenceError {
    /// It has none of an item's forms.
    #[error(transparent)]
    Parse(#[from] ParseError),
    /// The project's trackers couldn't be told.
    #[error(transparent)]
    Select(SelectError),
    /// The project selects several trackers and no default.
    #[error(
        "this project selects several trackers ({}) and no default, so {text} could be in any: \
         give the item's address, or provider:scope:id",
        .names.join(", ")
    )]
    Ambiguous {
        /// The text.
        text: String,
        /// The trackers' names.
        names: Vec<String>,
    },
}

/// Text names items in a way TJ can't take.
#[derive(Debug, Error)]
pub enum NamedError {
    /// A word has an item's form, but which item it is can't be told.
    #[error("cannot tell which item {word} is")]
    Untold {
        /// The word.
        word: String,
        /// Why, boxed because a malformed selection makes it large.
        source: Box<ReferenceError>,
    },
    /// It names items beside something else.
    #[error("{text:?} names tracker items beside {word:?}: give only the items, such as '#1 #2'")]
    Beside {
        /// The text.
        text: String,
        /// The word that is no item.
        word: String,
    },
}

/// The tracker items `text` is made of, such as `#620` or `#620 and #622`, in the project of
/// `directory`; none when it is something else, such as a task, or a number where the project
/// has no tracker. Text that names an item beside other words, or one that can't be told, is
/// refused.
pub fn named(text: &str, directory: &Path) -> Result<Vec<Reference>, NamedError> {
    let mut items = Vec::new();
    let mut other = None;
    let mut untold = None;
    let mut mentions = false;
    for word in text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|word| !["", "and", "&"].contains(word))
    {
        let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let short = word.rsplit_once('#').is_some_and(|(_, id)| number(id));
        let written = short || word.contains("://");
        match reference(word, Some(directory)) {
            Ok(item)
                if [Provider::GITHUB, Provider::AZURE_DEVOPS]
                    .contains(&item.provider().as_str()) =>
            {
                mentions |= written;
                if !items.contains(&item) {
                    items.push(item);
                }
            }
            Err(error)
                if (written || number(word))
                    && !matches!(error, ReferenceError::Parse(ParseError::NeedsTracker(_))) =>
            {
                mentions |= written;
                untold = untold.or(Some(NamedError::Untold {
                    word: word.to_owned(),
                    source: Box::new(error),
                }));
            }
            _ => other = Some(word),
        }
    }
    match (other, untold) {
        (Some(_), _) if !mentions => Ok(Vec::new()),
        (_, Some(error)) => Err(error),
        (Some(word), None) => Err(NamedError::Beside {
            text: text.to_owned(),
            word: word.to_owned(),
        }),
        (None, None) => Ok(items),
    }
}

/// The tracker the project of `directory` uses unless told otherwise, if it has one.
pub fn tracker(directory: &Path) -> Option<Selection> {
    let selected = Destination::select_for(directory, None, Purpose::Read).ok()?;
    Some(selected.tracker.selection())
}

/// The item `text` names, as the tracker that has it spells it, so it is the same reference the
/// tracker's own items have. A bare number is an item of the tracker the current folder's project
/// uses unless told otherwise, and any address may be of any tracker the project lists.
pub fn reference(text: &str, directory: Option<&Path>) -> Result<Reference, ReferenceError> {
    let plain = Reference::parse(text, None);
    let address = match &plain {
        Ok(item) if item.provider().as_str() == Provider::URL => true,
        Err(ParseError::NeedsTracker(_)) => false,
        // It names its tracker, or nothing any tracker could.
        _ => return Ok(plain?),
    };
    let Some(directory) = directory else {
        return Ok(plain?);
    };
    let listed = if address {
        Destination::all(directory)
    } else {
        Destination::select_for(directory, None, Purpose::Read).map(|selected| vec![selected])
    };
    let listed = match listed {
        Ok(listed) => listed,
        Err(SelectError::Worktree { .. } | SelectError::Missing { .. }) => return Ok(plain?),
        Err(SelectError::Ambiguous { names }) => {
            return Err(ReferenceError::Ambiguous {
                text: text.to_owned(),
                names,
            });
        }
        Err(error) => return Err(ReferenceError::Select(error)),
    };
    for destination in listed {
        let item = Reference::parse(text, Some(&destination.tracker.selection()))?;
        if item.provider().as_str() != Provider::URL {
            return Ok(item);
        }
    }
    Ok(plain?)
}
