//! How far the issues and pull requests that replace memory notes have come, in whatever
//! repository each is, read with the developer's own `gh` sign-in.

use std::{
    error::Error,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

use serde::Deserialize;

use super::api::{self, RequestError, Stop};
use crate::domain::note::{
    Progress, Replacement,
    ports::{self, ReadError},
};

/// How many requests run at once, each a `gh` of its own.
const AT_ONCE: usize = 8;

/// Why a replacement is unread when the time for it ran out.
const STOPPED: &str = "TJ stopped waiting for GitHub";

/// Reads replacements from GitHub.
#[derive(Debug, Clone, Copy)]
pub struct Replacements<'a> {
    stop: &'a AtomicBool,
}

impl<'a> Replacements<'a> {
    /// A reader whose requests stop once `stop` is set.
    pub fn new(stop: &'a AtomicBool) -> Self {
        Self { stop }
    }

    /// How far `replacement` has come. GitHub answers for a pull request as an issue too.
    fn progress(self, replacement: &Replacement) -> Result<Progress, ReadError> {
        let unreachable = |source: Box<dyn Error + Send + Sync>| ReadError::Unreachable {
            replacement: replacement.clone(),
            source,
        };
        let stopped = || self.stop.load(Ordering::SeqCst);
        if stopped() {
            return Err(unreachable(STOPPED.into()));
        }
        let path = format!(
            "repos/{}/issues/{}",
            replacement.repository(),
            replacement.number()
        );
        api::read::<Answer>(&[&path], Stop::Apart(self.stop))
            .map(|answer| answer.progress())
            .map_err(|error| match error {
                RequestError::Rejected(rejection) if rejection.gone() => {
                    ReadError::NotFound(replacement.clone())
                }
                _ if stopped() => unreachable(STOPPED.into()),
                error => unreachable(Box::new(error)),
            })
    }
}

impl ports::Replacements for Replacements<'_> {
    fn read(&self, asked: &[Replacement]) -> Vec<Result<Progress, ReadError>> {
        asked
            .chunks(AT_ONCE)
            .flat_map(|chunk| {
                thread::scope(|scope| {
                    let running: Vec<_> = chunk
                        .iter()
                        .map(|replacement| scope.spawn(move || self.progress(replacement)))
                        .collect();
                    running
                        .into_iter()
                        .map(|request| request.join().expect("a request reports its failures"))
                        .collect::<Vec<_>>()
                })
            })
            .collect()
    }
}

/// An issue, or a pull request read as one.
#[derive(Deserialize)]
struct Answer {
    state: State,
    state_reason: Option<String>,
    /// Only a pull request has it.
    pull_request: Option<Pull>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum State {
    Open,
    Closed,
}

#[derive(Deserialize)]
struct Pull {
    merged_at: Option<String>,
}

impl Answer {
    /// A closed issue shipped only when GitHub says it was completed: one closed as not planned
    /// or as a duplicate, or before GitHub kept a reason, needs a person to look.
    fn progress(&self) -> Progress {
        let shipped = match &self.pull_request {
            Some(pull) => pull.merged_at.is_some(),
            None => self.state_reason.as_deref() == Some("completed"),
        };
        match (&self.state, shipped) {
            (State::Open, _) => Progress::Open,
            (State::Closed, true) => Progress::Shipped,
            (State::Closed, false) => Progress::Dropped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_merge_or_a_completed_issue_ships() {
        for (answer, expected) in [
            (r#"{"state":"open","state_reason":null}"#, Progress::Open),
            (
                r#"{"state":"open","state_reason":"reopened"}"#,
                Progress::Open,
            ),
            (
                r#"{"state":"closed","state_reason":"completed"}"#,
                Progress::Shipped,
            ),
            (
                r#"{"state":"closed","state_reason":"not_planned"}"#,
                Progress::Dropped,
            ),
            (r#"{"state":"closed"}"#, Progress::Dropped),
            (
                r#"{"state":"closed","state_reason":null,"pull_request":{"merged_at":"2026-12-24T09:00:00Z"}}"#,
                Progress::Shipped,
            ),
            (
                r#"{"state":"closed","pull_request":{"merged_at":null}}"#,
                Progress::Dropped,
            ),
        ] {
            let read: Answer = serde_json::from_str(answer).unwrap();
            assert_eq!(read.progress(), expected, "{answer}");
        }
    }
}
