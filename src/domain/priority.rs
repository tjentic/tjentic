use std::{cmp::Ordering, fmt};

use thiserror::Error;

/// How soon a work item's work comes: P1 before P2 before P3. A greater priority is the more
/// important, so `P1 > P2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Priority {
    /// Do it now: it stops other work or harms its users, and comes before everything else.
    P1,
    /// Do it next: it matters, but nothing is stopped while it waits.
    P2,
    /// Do it when nothing above it is waiting.
    P3,
}

/// The text is not one of the priority names.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is not a priority: give P1, P2 or P3")]
pub struct ParseError(pub String);

impl Priority {
    /// Every priority, the most important first.
    pub const ALL: [Self; 3] = [Self::P1, Self::P2, Self::P3];

    /// Accept `P1`, `P2` or `P3`, in either case. A word, such as `urgent`, is refused, so one
    /// priority never has two names.
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        Self::ALL
            .into_iter()
            .find(|priority| priority.as_str().eq_ignore_ascii_case(text.trim()))
            .ok_or_else(|| ParseError(text.to_owned()))
    }

    /// The priority's name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::P1 => "P1",
            Self::P2 => "P2",
            Self::P3 => "P3",
        }
    }

    /// Its number, 1 for P1, as Azure Boards' Priority field holds it.
    pub fn number(self) -> u8 {
        match self {
            Self::P1 => 1,
            Self::P2 => 2,
            Self::P3 => 3,
        }
    }

    /// The priority a work item's labels or tags give, where the tracker keeps it as one: none,
    /// the one priority label, or, when it carries several, all of them together, which is no
    /// priority, so TJ never picks one of them.
    pub fn labelled(labels: &[String]) -> Option<String> {
        let found: Vec<&str> = labels
            .iter()
            .map(String::as_str)
            .filter(|label| Self::parse(label).is_ok())
            .collect();
        (!found.is_empty()).then(|| found.join(", "))
    }

    /// The priority numbered `number`, as Azure Boards' Priority field holds it; any other
    /// number, such as Azure's 4, is none of them.
    pub fn from_number(number: i64) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|priority| i64::from(priority.number()) == number)
    }
}

impl Ord for Priority {
    fn cmp(&self, other: &Self) -> Ordering {
        other.number().cmp(&self.number())
    }
}

impl PartialOrd for Priority {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_p_names_are_priorities() {
        assert_eq!(Priority::parse("P1"), Ok(Priority::P1));
        assert_eq!(Priority::parse("p3"), Ok(Priority::P3));
        for word in ["urgent", "High", "P4", "P0", "1", ""] {
            let error = Priority::parse(word).unwrap_err();
            assert!(error.to_string().contains("P1, P2 or P3"), "{error}");
        }
    }

    #[test]
    fn p1_is_the_most_important() {
        assert!(Priority::P1 > Priority::P2);
        assert!(Priority::P2 > Priority::P3);
        assert_eq!(Priority::ALL.into_iter().max(), Some(Priority::P1));
    }

    #[test]
    fn azure_numbers_map_to_priorities_and_others_to_none() {
        for priority in Priority::ALL {
            assert_eq!(
                Priority::from_number(priority.number().into()),
                Some(priority)
            );
        }
        assert_eq!(Priority::from_number(4), None);
    }
}
