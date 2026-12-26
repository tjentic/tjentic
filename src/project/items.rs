//! The tracker items that text names in a project.

use std::path::Path;

use thiserror::Error;

use super::{Destination, Purpose, SelectError};
use crate::domain::{
    item::handoff::{Transfer, Work},
    tracker::{ParseError, Provider, Reference, Selection},
};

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

/// Text names an item of another tracker beside something else.
#[derive(Debug, Error)]
#[error(
    "{0:?} names an item of another tracker beside other words: only GitHub and Azure Boards \
     items can be handed over together, so give it alone"
)]
pub struct BesideError(String);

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

/// The tracker items that `transfer` offers of `item`: those its name is made of, or the one item
/// of another tracker that it is, when it was offered as an item. None when the name can't be told.
pub fn offered(transfer: &Transfer, item: &Work) -> Vec<Reference> {
    let items = named(item.name(), item.worktree()).unwrap_or_default();
    if items.is_empty() && transfer.is_of_an_item(item) {
        let other = of_any_tracker(item.name(), item.worktree());
        return other.ok().flatten().into_iter().collect();
    }
    items
}

/// The item of any tracker that `text` is, as an address or `provider:scope:id`, in the project of
/// `directory`, or `None` when it names none. One beside anything else is refused. A page's
/// address is written the same way, so this is only for text that is given as an item.
pub fn of_any_tracker(text: &str, directory: &Path) -> Result<Option<Reference>, BesideError> {
    let at = |word: &str| {
        (word.contains("://") || word.matches(':').count() >= 2)
            .then(|| reference(word, Some(directory)).ok())
            .flatten()
    };
    let whole = text.trim_matches(|c: char| c.is_whitespace() || c == ',');
    if !whole.contains(char::is_whitespace) {
        // A comma can be part of an address or a scope, or join two items.
        let mut parts = whole.split(',');
        let address = parts.next().is_some_and(|first| first.contains("://"));
        let another = parts.any(|part| (!address || part.contains("://")) && at(part).is_some());
        if !another && let Some(item) = at(whole) {
            return Ok(Some(item));
        }
    }
    let mut words = whole.split(|c: char| c.is_whitespace() || c == ',');
    if words.any(|word| at(word).is_some()) {
        return Err(BesideError(text.to_owned()));
    }
    Ok(None)
}

/// The tracker the project of `directory` uses unless told otherwise, if it has one.
pub fn tracker(directory: &Path) -> Option<Selection> {
    let selected = Destination::select_for(directory, None, Purpose::Read).ok()?;
    Some(selected.tracker.selection())
}

/// What a tab opened for a whole item is told to do with it.
pub const DO: &str = "Read this item, then do its work.";

/// What `item` is called in the project of `directory`, which [`named`] reads back there.
pub fn name(item: &Reference, directory: &Path) -> String {
    match tracker(directory) {
        Some(own) if own.contains(item) => item.short(Some(&own)),
        _ => item.to_string(),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comma_is_part_of_one_item_or_joins_two() {
        let folder = tempfile::tempdir().unwrap();
        let at = |text: &str| of_any_tracker(text, folder.path());
        for one in [
            "https://tracker.example/browse/KEY-3",
            "https://tracker.example/app#/?_g=(filters:!(),time:(from:now-15m,to:now))",
            "jira:team,ops:KEY-3",
        ] {
            let item = Reference::parse(one, None).unwrap();
            assert_eq!(at(one).unwrap(), Some(item.clone()), "{one}");
            assert_eq!(at(&format!(" {one}, ")).unwrap(), Some(item), "{one}");
        }
        for several in [
            "jira:paper:KEY-3,jira:paper:KEY-4",
            "https://tracker.example/browse/KEY-3,https://tracker.example/browse/KEY-4",
            "KEY-4,https://tracker.example/browse/KEY-3",
            "KEY-4,jira:paper:KEY-3",
            "github:github.com/paper/widget:620,622",
            "https://tracker.example/browse/KEY-3 beside it",
        ] {
            assert!(at(several).is_err(), "{several}");
        }
        assert_eq!(at("Review std::fs::read, at 10:30:45").unwrap(), None);
    }
}
