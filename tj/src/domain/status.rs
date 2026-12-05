use std::{cmp::Ordering, path::PathBuf};

use chrono::{DateTime, Utc};
use uuid::Uuid;

/// What a session's client last said it was doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Activity {
    /// Working on a turn, or running a command in the background.
    Busy,
    /// Stopped at a permission prompt or a question, until the developer answers.
    Waiting,
    /// Its turn is over.
    Idle,
    /// The tab is open but its client has exited.
    Exited,
    /// The client tells TJ nothing about its activity, as Codex doesn't.
    Unknown,
}

/// A session's state on the dashboard, most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    /// Waiting for the developer.
    Waiting,
    /// Working.
    Running,
    /// Its turn is over, and its work isn't finished.
    Idle,
    /// Its client has exited, and its work isn't finished.
    Stopped,
    /// Its client gives TJ no state.
    Unknown,
    /// Its item is closed or all its pull requests have merged, and it isn't working: its tab is
    /// safe to close.
    Finished,
}

impl State {
    /// Every state, most urgent first.
    pub const ALL: [Self; 6] = [
        Self::Waiting,
        Self::Running,
        Self::Idle,
        Self::Stopped,
        Self::Unknown,
        Self::Finished,
    ];
}

/// The combined result of a pull request's checks, without TJ's own `review` status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Checks {
    /// Every check passed.
    Passed,
    /// A check failed.
    Failed,
    /// A check is still running.
    Running,
    /// The head has no checks.
    None,
}

/// The `review` status `tj review` set on a pull request's head.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Review {
    /// No finding blocks the merge; the text is TJ's verdict.
    Passed(String),
    /// A finding blocks the merge; the text is TJ's verdict.
    Blocked(String),
    /// A review is running.
    Running,
    /// The review didn't finish; the text says why.
    Failed(String),
    /// The head has no review.
    Missing,
}

/// Where a pull request is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Open as a draft.
    Draft,
    /// Open and ready for review.
    Ready,
    /// Merged.
    Merged,
}

/// A pull request linked to a session's item.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Pull {
    /// Its full URL.
    pub url: String,
    /// Draft, ready or merged.
    pub stage: Stage,
    /// Its checks, without `review`.
    pub checks: Checks,
    /// TJ's review of its head.
    pub review: Review,
    /// How many points its description lists for the developer to decide.
    pub decisions: usize,
}

impl Pull {
    /// The points a pull request description lists under a heading for Tommy to decide, such as
    /// `## For Tommy to decide`: the list items up to the next heading.
    pub fn decisions_in(body: &str) -> usize {
        let mut inside = false;
        let mut count = 0;
        for line in body.lines() {
            let line = line.trim_end();
            if line.starts_with('#') {
                inside = line.to_lowercase().contains("for tommy");
                continue;
            }
            // Only top-level items count: an indented line belongs to the item above it.
            if inside && (line.starts_with("- ") || line.starts_with("* ")) {
                count += 1;
            }
        }
        count
    }
}

/// A session's tracker item, as GitHub reports it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Item {
    /// Its full URL.
    pub url: String,
    /// Whether it is closed.
    pub closed: bool,
    /// Its linked pull requests, open or merged, newest first.
    pub pulls: Vec<Pull>,
}

impl Item {
    /// Its work is done: it is closed, or it has pull requests and all of them merged.
    pub fn is_done(&self) -> bool {
        self.closed
            || (!self.pulls.is_empty() && self.pulls.iter().all(|p| p.stage == Stage::Merged))
    }
}

/// One open agent tab and what its session is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// The terminal's tab title.
    pub title: String,
    /// The repository as `owner/name`, or the folder, that the session works in.
    pub project: String,
    /// The folder the session works in.
    pub directory: PathBuf,
    /// The native session, when its client reports one.
    pub session: Option<Uuid>,
    /// What its client last said it was doing.
    pub activity: Activity,
    /// When the session last moved: its transcript's last change, or its client's last report.
    pub moved_at: DateTime<Utc>,
    /// Its tracker item, when TJ knows it and GitHub answered.
    pub item: Option<Item>,
}

impl Tab {
    /// Its state, from its client's activity and its item.
    pub fn state(&self) -> State {
        let done = self.item.as_ref().is_some_and(Item::is_done);
        match self.activity {
            Activity::Waiting => State::Waiting,
            Activity::Busy => State::Running,
            _ if done => State::Finished,
            Activity::Idle => State::Idle,
            Activity::Exited => State::Stopped,
            Activity::Unknown => State::Unknown,
        }
    }

    /// What it needs from the developer, in one line, if anything.
    pub fn needs(&self) -> Option<String> {
        if self.activity == Activity::Waiting {
            return Some("answer its prompt or question in its tab".to_owned());
        }
        let pulls = self.item.as_ref().map_or(&[][..], |item| &item.pulls);
        pulls
            .iter()
            .find(|p| p.stage != Stage::Merged && p.decisions > 0)
            .map(|p| {
                let plural = if p.decisions == 1 { "" } else { "s" };
                format!("decide {} point{plural} on {}", p.decisions, p.url)
            })
    }

    /// The dashboard's order: what needs the developer first, then by state, then the longest
    /// still first.
    pub fn urgency(&self, other: &Self) -> Ordering {
        other
            .needs()
            .is_some()
            .cmp(&self.needs().is_some())
            .then(self.state().cmp(&other.state()))
            .then(self.moved_at.cmp(&other.moved_at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(activity: Activity, item: Option<Item>, minutes_ago: i64) -> Tab {
        Tab {
            title: "t".to_owned(),
            project: "o/r".to_owned(),
            directory: PathBuf::from("/w"),
            session: None,
            activity,
            moved_at: DateTime::from_timestamp(1_000_000 - minutes_ago * 60, 0).unwrap(),
            item,
        }
    }

    fn pull(stage: Stage, decisions: usize) -> Pull {
        Pull {
            url: "https://github.com/o/r/pull/1".to_owned(),
            stage,
            checks: Checks::Passed,
            review: Review::Missing,
            decisions,
        }
    }

    fn item(closed: bool, pulls: Vec<Pull>) -> Item {
        Item {
            url: "https://github.com/o/r/issues/2".to_owned(),
            closed,
            pulls,
        }
    }

    #[test]
    fn decisions_are_the_top_level_items_under_a_for_tommy_heading() {
        let body = "Intro\n\n## For Tommy to decide\n\n- **One.** a\n  - detail\n* Two\n\n## Notes\n\n- not this\n";
        assert_eq!(Pull::decisions_in(body), 2);
        assert_eq!(Pull::decisions_in("## Notes\n- a\n"), 0);
    }

    #[test]
    fn a_waiting_client_needs_the_developer_whatever_its_item() {
        let waiting = tab(Activity::Waiting, Some(item(true, vec![])), 0);
        assert_eq!(waiting.state(), State::Waiting);
        assert!(waiting.needs().is_some());
    }

    #[test]
    fn an_idle_or_exited_session_with_done_work_is_finished_but_a_busy_one_runs() {
        let merged = || Some(item(false, vec![pull(Stage::Merged, 0)]));
        assert_eq!(tab(Activity::Idle, merged(), 0).state(), State::Finished);
        assert_eq!(
            tab(Activity::Exited, Some(item(true, vec![])), 0).state(),
            State::Finished
        );
        assert_eq!(tab(Activity::Busy, merged(), 0).state(), State::Running);
        assert_eq!(tab(Activity::Exited, None, 0).state(), State::Stopped);
        assert_eq!(
            tab(Activity::Idle, Some(item(false, vec![])), 0).state(),
            State::Idle
        );
    }

    #[test]
    fn decisions_on_an_open_pull_request_need_the_developer() {
        let idle = tab(
            Activity::Idle,
            Some(item(false, vec![pull(Stage::Ready, 2)])),
            0,
        );
        assert_eq!(
            idle.needs().as_deref(),
            Some("decide 2 points on https://github.com/o/r/pull/1")
        );
        let merged = tab(
            Activity::Idle,
            Some(item(false, vec![pull(Stage::Merged, 2)])),
            0,
        );
        assert_eq!(merged.needs(), None);
    }

    #[test]
    fn what_needs_the_developer_sorts_first_then_state_then_the_longest_still() {
        let mut tabs = [
            tab(Activity::Busy, None, 1),
            tab(
                Activity::Idle,
                Some(item(false, vec![pull(Stage::Ready, 1)])),
                2,
            ),
            tab(Activity::Idle, None, 50),
            tab(Activity::Waiting, None, 3),
            tab(Activity::Idle, None, 90),
        ];
        tabs.sort_by(Tab::urgency);
        let order: Vec<(State, bool)> = tabs
            .iter()
            .map(|t| (t.state(), t.needs().is_some()))
            .collect();
        assert_eq!(
            order,
            [
                (State::Waiting, true),
                (State::Idle, true),
                (State::Running, false),
                (State::Idle, false),
                (State::Idle, false),
            ]
        );
        assert_eq!(tabs[3].moved_at, tab(Activity::Idle, None, 90).moved_at);
    }
}
