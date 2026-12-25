//! Which thread a new launch started. Codex gives a new thread its ID only once it runs, so TJ
//! finds it by searching: the one thread the CLI started in the launch's folder since it began,
//! not a subagent's, whose rollout holds the launch's exact instructions as a developer message.
//! The instructions name the launch, so no other launch's thread holds them. A copy keeps its
//! original's instructions, so its launch is named in the first message after them instead.
//! [`search`] does it once the client exits, and binds none when several match; [`first`] does
//! it while the client runs, for the earliest of them.

use std::{
    collections::HashSet,
    fs::File,
    io::{self, BufRead, BufReader},
    ops::ControlFlow,
    path::Path,
};

use newtype_uuid::TypedUuid;
use serde::Deserialize;
use thiserror::Error;
use uuid::Uuid;

use super::{
    server::{self, Server},
    wire::{Thread, ThreadList, ThreadPage},
};
use crate::domain::session::{Launch, fork::Fork};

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

/// What tells the thread a launch started from every other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    /// These instructions, which a new thread has as a developer message.
    Instructions(String),
    /// The label of the launch that asked for the copy, which is in the copy's first message.
    Copy(TypedUuid<Launch>),
}

/// The thread the CLI started in `folder` at or after `since`, in seconds since the Unix epoch,
/// that has `mark`, among the current account's threads `server` lists.
pub fn search(
    server: &mut Server,
    folder: &Path,
    since: i64,
    mark: &Mark,
) -> Result<Found, SearchError> {
    search_pages(|request| server.call(request), folder, since, mark)
}

/// [`search`], with each page from `list`.
fn search_pages(
    list: impl FnMut(&ThreadList) -> Result<ThreadPage, server::Error>,
    folder: &Path,
    since: i64,
    mark: &Mark,
) -> Result<Found, SearchError> {
    let mut found = Found::Nothing;
    walk(list, folder, since, |thread| {
        let Some(id) = launched(thread, folder, mark) else {
            return ControlFlow::Continue(());
        };
        found = match found {
            Found::Nothing => Found::One(id),
            Found::One(earlier) if earlier == id => found,
            Found::One(_) | Found::Several => {
                found = Found::Several;
                return ControlFlow::Break(());
            }
        };
        ControlFlow::Continue(())
    })?;
    Ok(found)
}

/// The first conversation of `launch`: the earliest thread the CLI started in `folder` at or
/// after `since`, in seconds since the Unix epoch, that is no subagent's and that the launch's
/// label names as its own. A thread of the same launch started later, as by `/new`, is not it.
pub fn first(
    server: &mut Server,
    folder: &Path,
    since: i64,
    launch: TypedUuid<Launch>,
) -> Result<Option<Uuid>, SearchError> {
    first_pages(
        |request| server.call(request),
        folder,
        since,
        &Launch::label(launch),
    )
}

/// [`first`], with each page from `list` and the launch's `label`.
fn first_pages(
    list: impl FnMut(&ThreadList) -> Result<ThreadPage, server::Error>,
    folder: &Path,
    since: i64,
    label: &str,
) -> Result<Option<Uuid>, SearchError> {
    let mut first = None;
    walk(list, folder, since, |thread| {
        // Newest first, so the last thread of the launch seen is its earliest.
        if let Some(id) = started(thread, folder, |words| words.text().contains(label)) {
            first = Some(id);
        }
        ControlFlow::Continue(())
    })?;
    Ok(first)
}

/// The conversation `launch` started last: as [`first`], but the newest, which `/new` opens.
pub fn newest(
    server: &mut Server,
    folder: &Path,
    since: i64,
    launch: TypedUuid<Launch>,
) -> Result<Option<Uuid>, SearchError> {
    let label = Launch::label(launch);
    let mut newest = None;
    walk(
        |request| server.call(request),
        folder,
        since,
        |thread| match started(thread, folder, |words| words.text().contains(&label)) {
            Some(id) => {
                newest = Some(id);
                ControlFlow::Break(())
            }
            None => ControlFlow::Continue(()),
        },
    )?;
    Ok(newest)
}

/// Each thread the CLI started in `folder` at or after `since`, newest first, as `list` pages
/// them, until `visit` breaks.
fn walk(
    mut list: impl FnMut(&ThreadList) -> Result<ThreadPage, server::Error>,
    folder: &Path,
    since: i64,
    mut visit: impl FnMut(&Thread) -> ControlFlow<()>,
) -> Result<(), SearchError> {
    let mut cursors = HashSet::new();
    let mut cursor = None;
    loop {
        let page = list(&ThreadList {
            current_account_only: true,
            model_providers: Vec::new(),
            source_kinds: vec!["cli", "exec"],
            cwd: vec![folder.to_path_buf()],
            limit: PAGE,
            sort_key: "created_at",
            sort_direction: "desc",
            cursor: cursor.take(),
        })?;
        for thread in &page.data {
            // Newest first: the rest began before the launch.
            if thread.created_at < since || visit(thread).is_break() {
                return Ok(());
            }
        }
        match page.next_cursor {
            None => return Ok(()),
            Some(next) if !cursors.insert(next.clone()) => return Err(SearchError::Cursor(next)),
            Some(next) => cursor = Some(next),
        }
    }
}

/// `thread`'s ID, when it is the thread in `folder` that `mark` tells.
fn launched(thread: &Thread, folder: &Path, mark: &Mark) -> Option<Uuid> {
    started(thread, folder, |words| match (mark, words) {
        (Mark::Instructions(instructions), Words::New(text)) => text == instructions,
        (Mark::Copy(launch), Words::Copy(text)) => text.contains(&Launch::label(*launch)),
        (Mark::Instructions(_), Words::Copy(_)) | (Mark::Copy(_), Words::New(_)) => false,
    })
}

/// `thread`'s ID, when it is a main thread in `folder`, no subagent's, and `says` holds of what
/// its launch told it.
fn started(thread: &Thread, folder: &Path, says: impl Fn(Words<'_>) -> bool) -> Option<Uuid> {
    if thread.parent_thread_id.is_some() {
        return None;
    }
    let id = Uuid::parse_str(&thread.id).ok()?;
    let rollout = thread.path.as_deref().filter(|path| path.is_absolute())?;
    (same(&thread.cwd, folder) && told(rollout, says).unwrap_or(false)).then_some(id)
}

/// Whether two names reach the same folder.
fn same(one: &Path, other: &Path) -> bool {
    let resolve = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    resolve(one) == resolve(other)
}

/// One line of a rollout, with what TJ reads of what a launch told its thread.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    /// The thread, on its first line.
    SessionMeta { payload: Meta },
    /// An item of the conversation.
    ResponseItem { payload: Item },
    /// Anything else.
    #[serde(other)]
    Other,
}

/// What a rollout says of its thread.
#[derive(Debug, Deserialize)]
struct Meta {
    /// The thread it is a copy of.
    forked_from_id: Option<String>,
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

/// What a launch told the thread it started.
#[derive(Debug, Clone, Copy)]
enum Words<'a> {
    /// A new thread's developer message.
    New(&'a str),
    /// A copy's first message.
    Copy(&'a str),
}

impl<'a> Words<'a> {
    fn text(self) -> &'a str {
        let (Self::New(text) | Self::Copy(text)) = self;
        text
    }
}

/// Whose words a message of a rollout holds, as Codex names them.
const DEVELOPER: &str = "developer";
const USER: &str = "user";

/// Whether `says` holds of what a launch told the thread whose rollout is at `path`.
///
/// The rollout alone says whether the thread is a copy: Codex's list leaves that out. A copy of a
/// thread from before Codex 0.172 starts with that one's own lines, so its launch is the one that
/// the last message a copy starts with names.
fn told(path: &Path, says: impl Fn(Words<'_>) -> bool) -> io::Result<bool> {
    let mut copy = None;
    let mut found = false;
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        let role = if copy == Some(true) { USER } else { DEVELOPER };
        // Most lines aren't the message, and reading each one whole is slow.
        if copy.is_some() && !line.contains(&format!("\"{role}\"")) {
            continue;
        }
        match serde_json::from_str(&line) {
            Ok(Line::SessionMeta { payload }) if copy.is_none() => {
                copy = Some(payload.forked_from_id.is_some());
            }
            Ok(Line::ResponseItem {
                payload: Item::Message { role: by, content },
            }) if by == role => {
                let mut texts = content.iter().filter_map(|part| match part {
                    Part::InputText { text } => Some(text.as_str()),
                    Part::Other => None,
                });
                if copy == Some(true) {
                    if let Some(text) = texts.find(|text| Fork::starts_with(text)) {
                        found = says(Words::Copy(text));
                    }
                } else if texts.any(|text| says(Words::New(text))) {
                    return Ok(true);
                }
            }
            _ => {}
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use newtype_uuid::GenericUuid as _;
    use serde_json::json;
    use tempfile::TempDir;

    use std::path::PathBuf;

    use super::*;
    use crate::domain::{
        client::Client,
        session::{Handle, fork::Destination},
    };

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

    fn by_instructions() -> Mark {
        Mark::Instructions(INSTRUCTIONS.to_owned())
    }

    /// The first line of a rollout, of a copy or of a new thread.
    fn meta(copy: bool) -> serde_json::Value {
        json!({"type": "session_meta", "payload": {"forked_from_id": copy.then_some("original")}})
    }

    fn message(role: &str, text: &str) -> serde_json::Value {
        let kind = if role == "assistant" {
            "output_text"
        } else {
            "input_text"
        };
        json!({"type": "response_item", "payload": {
            "type": "message", "role": role,
            "content": [{"type": kind, "text": text}],
        }})
    }

    fn developer(text: &str) -> serde_json::Value {
        message(DEVELOPER, text)
    }

    fn thread(id: &str, folder: &Path, rollout: &Path) -> Thread {
        Thread {
            id: id.to_owned(),
            created_at: 100,
            cwd: folder.to_path_buf(),
            path: Some(rollout.to_path_buf()),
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
            &[meta(false), developer(INSTRUCTIONS)],
        );

        assert_eq!(
            launched(
                &thread(ID, root.path(), &path),
                root.path(),
                &by_instructions()
            ),
            Some(Uuid::parse_str(ID).unwrap())
        );
    }

    #[test]
    fn a_user_message_quoting_the_instructions_is_no_launch() {
        let root = TempDir::new().unwrap();
        let path = rollout(
            root.path(),
            "a.jsonl",
            &[message(USER, INSTRUCTIONS), developer("other")],
        );

        assert_eq!(
            launched(
                &thread(ID, root.path(), &path),
                root.path(),
                &by_instructions()
            ),
            None
        );
    }

    #[test]
    fn a_fork_or_a_subagent_inherits_the_instructions_but_is_no_launch() {
        let root = TempDir::new().unwrap();
        let path = rollout(root.path(), "a.jsonl", &[developer(INSTRUCTIONS)]);
        let copied = [meta(true), developer(INSTRUCTIONS)];
        let fork = thread(ID, root.path(), &rollout(root.path(), "b.jsonl", &copied));
        let mut subagent = thread(ID, root.path(), &path);
        subagent.parent_thread_id = Some("parent".to_owned());

        assert_eq!(launched(&fork, root.path(), &by_instructions()), None);
        assert_eq!(launched(&subagent, root.path(), &by_instructions()), None);
    }

    #[test]
    fn a_copy_is_the_launch_s_that_its_first_message_names() {
        let root = TempDir::new().unwrap();
        let launch: TypedUuid<Launch> = LAUNCH.rsplit(' ').next().unwrap().parse().unwrap();
        let fork = Fork {
            from: Handle::new(Client::Codex, Uuid::nil()),
            into: Destination::Tab,
        };
        let copied = |launch| message(USER, &fork.message(launch, "Read it."));
        let ours = copied(launch);
        let theirs = copied(TypedUuid::from_untyped_uuid(Uuid::nil()));
        let done = message("assistant", "done");
        for (lines, found, why) in [
            (
                vec![
                    meta(true),
                    message(USER, "<turn_aborted>"),
                    ours.clone(),
                    done.clone(),
                ],
                true,
                "a copy with only its own lines",
            ),
            (
                vec![
                    meta(true),
                    meta(false),
                    developer("TJ managed launch 1"),
                    message(USER, "go on"),
                    done.clone(),
                    ours.clone(),
                ],
                true,
                "a copy that starts with its original's lines",
            ),
            (
                vec![meta(true), ours.clone(), done, theirs],
                false,
                "a copy of ours, made for another launch",
            ),
            (
                vec![meta(true), developer(LAUNCH), message(USER, LAUNCH)],
                false,
                "a copy the user made",
            ),
            (vec![meta(false), ours], false, "no copy"),
        ] {
            let path = rollout(root.path(), "a.jsonl", &lines);
            let thread = thread(ID, root.path(), &path);

            let id = launched(&thread, root.path(), &Mark::Copy(launch));

            assert_eq!(id.is_some(), found, "{why}");
            let first = first_pages(pages(vec![thread]), root.path(), 100, LAUNCH).unwrap();
            assert_eq!(first.is_some(), found, "{why}");
        }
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

        let found = search_pages(pages(threads), root.path(), 100, &by_instructions()).unwrap();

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

        let found = search_pages(pages(threads), root.path(), 100, &by_instructions()).unwrap();

        assert_eq!(found, Found::Several);
    }

    #[test]
    fn threads_older_than_the_launch_are_not_read() {
        let root = TempDir::new().unwrap();
        let ours = rollout(root.path(), "a.jsonl", &[developer(INSTRUCTIONS)]);
        let mut older = thread(ID, root.path(), &ours);
        older.created_at = 99;

        let found = search_pages(pages(vec![older]), root.path(), 100, &by_instructions()).unwrap();

        assert_eq!(found, Found::Nothing);
    }

    const LAUNCH: &str = "TJ managed launch 019a0000-0000-7000-8000-0000000000aa";

    #[test]
    fn the_first_conversation_is_the_launch_s_earliest_thread_not_one_started_later() {
        let root = TempDir::new().unwrap();
        let ours = rollout(
            root.path(),
            "a.jsonl",
            &[developer(&format!("user\n\n{LAUNCH}\n\nconventions"))],
        );
        let other = rollout(root.path(), "b.jsonl", &[developer("other")]);
        let mut newest = thread("019a0000-0000-7000-8000-000000000003", root.path(), &ours);
        newest.created_at = 300;
        let mut between = thread("019a0000-0000-7000-8000-000000000002", root.path(), &other);
        between.created_at = 200;
        let first = thread(ID, root.path(), &ours);

        let found = first_pages(
            pages(vec![newest, between, first]),
            root.path(),
            100,
            LAUNCH,
        )
        .unwrap();

        assert_eq!(found, Some(Uuid::parse_str(ID).unwrap()));
    }

    #[test]
    fn a_fork_or_a_subagent_is_never_the_first_conversation() {
        let root = TempDir::new().unwrap();
        let ours = rollout(root.path(), "a.jsonl", &[developer(LAUNCH)]);
        let copied = [meta(true), developer(LAUNCH)];
        let fork = thread(ID, root.path(), &rollout(root.path(), "b.jsonl", &copied));
        let mut subagent = thread("019a0000-0000-7000-8000-000000000002", root.path(), &ours);
        subagent.parent_thread_id = Some("parent".to_owned());

        let found = first_pages(pages(vec![subagent, fork]), root.path(), 100, LAUNCH).unwrap();

        assert_eq!(found, None);
    }

    #[test]
    fn another_launch_s_thread_is_never_the_first_conversation() {
        let root = TempDir::new().unwrap();
        let theirs = rollout(
            root.path(),
            "a.jsonl",
            &[developer(
                "TJ managed launch 019a0000-0000-7000-8000-0000000000bb",
            )],
        );

        let found = first_pages(
            pages(vec![thread(ID, root.path(), &theirs)]),
            root.path(),
            100,
            LAUNCH,
        )
        .unwrap();

        assert_eq!(found, None);
    }

    #[test]
    fn a_repeated_cursor_is_refused() {
        let list = |_: &ThreadList| {
            Ok(ThreadPage {
                data: Vec::new(),
                next_cursor: Some("same".to_owned()),
            })
        };

        let error = search_pages(list, Path::new("/work"), 100, &by_instructions()).unwrap_err();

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
                &by_instructions()
            ),
            None
        );
    }
}
