//! Which thread a new launch started. Codex gives a new thread its ID only once it runs, so TJ
//! finds it after the client exits: the one thread the CLI started in the launch's folder since
//! it began, not a fork or a subagent's, whose rollout holds the launch's exact instructions as
//! a developer message. The instructions name the launch, so no other launch's thread holds
//! them.

use std::{
    collections::HashSet,
    fs::File,
    io::{self, BufRead, BufReader},
    path::Path,
};

use serde::Deserialize;
use thiserror::Error;
use uuid::Uuid;

use super::{
    server::{self, Server},
    wire::{Thread, ThreadList, ThreadPage},
};

/// How many threads one page of the listing holds.
const PAGE: u32 = 50;

/// What the search found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// Exactly one thread.
    One(Uuid),
    /// No thread.
    Nothing,
    /// More than one, so TJ binds none.
    Several,
}

/// Codex's threads couldn't be searched.
#[derive(Debug, Error)]
pub enum SearchError {
    /// Codex didn't list them.
    #[error("cannot list Codex's threads")]
    Server(#[from] server::Error),
    /// Codex gave a page's cursor twice.
    #[error("Codex repeated the thread list's cursor {0}")]
    Cursor(String),
}

/// The thread the CLI started in `folder` at or after `since`, in seconds since the Unix epoch,
/// whose rollout carries `instructions` as a developer message, among the current account's
/// threads `server` lists.
pub fn search(
    server: &mut Server,
    folder: &Path,
    since: i64,
    instructions: &str,
) -> Result<Found, SearchError> {
    search_pages(|request| server.call(request), folder, since, instructions)
}

/// [`search`], with each page from `list`.
fn search_pages(
    mut list: impl FnMut(&ThreadList) -> Result<ThreadPage, server::Error>,
    folder: &Path,
    since: i64,
    instructions: &str,
) -> Result<Found, SearchError> {
    let mut found = Found::Nothing;
    let mut cursors = HashSet::new();
    let mut cursor = None;
    loop {
        let page = list(&ThreadList {
            current_account_only: true,
            model_providers: Vec::new(),
            source_kinds: vec!["cli"],
            cwd: vec![folder.to_path_buf()],
            limit: PAGE,
            sort_key: "created_at",
            sort_direction: "desc",
            cursor: cursor.take(),
        })?;
        for thread in &page.data {
            // Newest first: the rest began before the launch.
            if thread.created_at < since {
                return Ok(found);
            }
            let Some(id) = launched(thread, folder, instructions) else {
                continue;
            };
            found = match found {
                Found::Nothing => Found::One(id),
                Found::One(earlier) if earlier == id => found,
                Found::One(_) | Found::Several => return Ok(Found::Several),
            };
        }
        match page.next_cursor {
            None => return Ok(found),
            Some(next) if !cursors.insert(next.clone()) => return Err(SearchError::Cursor(next)),
            Some(next) => cursor = Some(next),
        }
    }
}

/// `thread`'s ID, when it is the main thread of a launch in `folder` whose rollout carries
/// `instructions`. Forks and subagents can inherit their parent's developer messages.
fn launched(thread: &Thread, folder: &Path, instructions: &str) -> Option<Uuid> {
    if thread.forked_from_id.is_some() || thread.parent_thread_id.is_some() {
        return None;
    }
    let id = Uuid::parse_str(&thread.id).ok()?;
    let rollout = thread.path.as_deref().filter(|path| path.is_absolute())?;
    (same(&thread.cwd, folder) && carries(rollout, instructions).unwrap_or(false)).then_some(id)
}

/// Whether two names reach the same folder.
fn same(one: &Path, other: &Path) -> bool {
    let resolve = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    resolve(one) == resolve(other)
}

/// One line of a rollout, with what TJ reads of a developer message.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    /// An item of the conversation.
    ResponseItem { payload: Item },
    /// Anything else.
    #[serde(other)]
    Other,
}

/// An item of the conversation.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Item {
    /// A message.
    Message { role: String, content: Vec<Part> },
    /// Anything else.
    #[serde(other)]
    Other,
}

/// A part of a message.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Part {
    /// Text the client sent.
    InputText { text: String },
    /// Anything else.
    #[serde(other)]
    Other,
}

/// Whether the rollout at `path` holds `instructions` as one part of a developer message.
fn carries(path: &Path, instructions: &str) -> io::Result<bool> {
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        // Most lines aren't the message, and reading each one whole is slow.
        if !line.contains("\"developer\"") {
            continue;
        }
        let Ok(Line::ResponseItem {
            payload: Item::Message { role, content },
        }) = serde_json::from_str(&line)
        else {
            continue;
        };
        if role == "developer"
            && content
                .iter()
                .any(|part| matches!(part, Part::InputText { text } if text == instructions))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tempfile::TempDir;

    use std::path::PathBuf;

    use super::*;

    /// A rollout file of `lines` in `folder`.
    fn rollout(folder: &Path, name: &str, lines: &[serde_json::Value]) -> PathBuf {
        let path = folder.join(name);
        let text = lines
            .iter()
            .map(|line| line.to_string() + "\n")
            .collect::<String>();
        std::fs::write(&path, text).unwrap();
        path
    }

    const INSTRUCTIONS: &str = "user\n\nTJ managed launch 1";

    fn developer(text: &str) -> serde_json::Value {
        json!({"type": "response_item", "payload": {
            "type": "message", "role": "developer",
            "content": [{"type": "input_text", "text": text}],
        }})
    }

    fn thread(id: &str, folder: &Path, rollout: &Path) -> Thread {
        Thread {
            id: id.to_owned(),
            created_at: 100,
            cwd: folder.to_path_buf(),
            path: Some(rollout.to_path_buf()),
            forked_from_id: None,
            parent_thread_id: None,
        }
    }

    const ID: &str = "019a0000-0000-7000-8000-0000000000c1";

    #[test]
    fn the_launch_s_thread_carries_its_exact_instructions() {
        let root = TempDir::new().unwrap();
        let path = rollout(
            root.path(),
            "a.jsonl",
            &[json!({"type": "session_meta"}), developer(INSTRUCTIONS)],
        );

        assert_eq!(
            launched(&thread(ID, root.path(), &path), root.path(), INSTRUCTIONS),
            Some(Uuid::parse_str(ID).unwrap())
        );
    }

    #[test]
    fn a_user_message_quoting_the_instructions_is_no_launch() {
        let root = TempDir::new().unwrap();
        let quoted = json!({"type": "response_item", "payload": {
            "type": "message", "role": "user",
            "content": [{"type": "input_text", "text": INSTRUCTIONS}],
        }});
        let path = rollout(root.path(), "a.jsonl", &[quoted, developer("other")]);

        assert_eq!(
            launched(&thread(ID, root.path(), &path), root.path(), INSTRUCTIONS),
            None
        );
    }

    #[test]
    fn a_fork_or_a_subagent_inherits_the_instructions_but_is_no_launch() {
        let root = TempDir::new().unwrap();
        let path = rollout(root.path(), "a.jsonl", &[developer(INSTRUCTIONS)]);
        let mut fork = thread(ID, root.path(), &path);
        fork.forked_from_id = Some("parent".to_owned());
        let mut subagent = thread(ID, root.path(), &path);
        subagent.parent_thread_id = Some("parent".to_owned());

        assert_eq!(launched(&fork, root.path(), INSTRUCTIONS), None);
        assert_eq!(launched(&subagent, root.path(), INSTRUCTIONS), None);
    }

    /// Pages of `threads`, two to a page, newest first.
    fn pages(threads: Vec<Thread>) -> impl FnMut(&ThreadList) -> Result<ThreadPage, server::Error> {
        let mut pages: Vec<Vec<Thread>> = Vec::new();
        let mut threads = threads.into_iter().peekable();
        while threads.peek().is_some() {
            pages.push(threads.by_ref().take(2).collect());
        }
        let count = pages.len();
        let mut pages = pages.into_iter().enumerate();
        move |_| {
            let (index, data) = pages.next().unwrap_or((count, Vec::new()));
            Ok(ThreadPage {
                data,
                next_cursor: (index + 1 < count).then(|| format!("page-{index}")),
            })
        }
    }

    #[test]
    fn one_match_across_pages_is_the_launch_s_thread() {
        let root = TempDir::new().unwrap();
        let ours = rollout(root.path(), "a.jsonl", &[developer(INSTRUCTIONS)]);
        let other = rollout(root.path(), "b.jsonl", &[developer("other")]);
        let threads = vec![
            thread("019a0000-0000-7000-8000-000000000001", root.path(), &other),
            thread("019a0000-0000-7000-8000-000000000002", root.path(), &other),
            thread(ID, root.path(), &ours),
        ];

        let found = search_pages(pages(threads), root.path(), 100, INSTRUCTIONS).unwrap();

        assert_eq!(found, Found::One(Uuid::parse_str(ID).unwrap()));
    }

    #[test]
    fn two_matches_bind_neither() {
        let root = TempDir::new().unwrap();
        let ours = rollout(root.path(), "a.jsonl", &[developer(INSTRUCTIONS)]);
        let threads = vec![
            thread(ID, root.path(), &ours),
            thread("019a0000-0000-7000-8000-000000000002", root.path(), &ours),
        ];

        let found = search_pages(pages(threads), root.path(), 100, INSTRUCTIONS).unwrap();

        assert_eq!(found, Found::Several);
    }

    #[test]
    fn threads_older_than_the_launch_are_not_read() {
        let root = TempDir::new().unwrap();
        let ours = rollout(root.path(), "a.jsonl", &[developer(INSTRUCTIONS)]);
        let mut older = thread(ID, root.path(), &ours);
        older.created_at = 99;

        let found = search_pages(pages(vec![older]), root.path(), 100, INSTRUCTIONS).unwrap();

        assert_eq!(found, Found::Nothing);
    }

    #[test]
    fn a_repeated_cursor_is_refused() {
        let list = |_: &ThreadList| {
            Ok(ThreadPage {
                data: Vec::new(),
                next_cursor: Some("same".to_owned()),
            })
        };

        let error = search_pages(list, Path::new("/work"), 100, INSTRUCTIONS).unwrap_err();

        assert!(matches!(error, SearchError::Cursor(cursor) if cursor == "same"));
    }

    #[test]
    fn a_thread_in_another_folder_is_no_launch() {
        let root = TempDir::new().unwrap();
        let path = rollout(root.path(), "a.jsonl", &[developer(INSTRUCTIONS)]);

        assert_eq!(
            launched(
                &thread(ID, &root.path().join("elsewhere"), &path),
                root.path(),
                INSTRUCTIONS
            ),
            None
        );
    }
}
