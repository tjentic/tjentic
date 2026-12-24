//! `tj drift` on recorded conversations, against real clones: the notices two real sessions would
//! have drawn, and those a conversation draws while Claude records it.

use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead as _, BufReader, Write as _},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tempfile::TempDir;
use tj::domain::session::Caller;

use super::{THREAD, state, tj};

/// How long a notice may take to arrive.
const DEADLINE: Duration = Duration::from_secs(30);

/// The clones the recorded conversations worked in: the session's own, `tjentic`, and four
/// others.
struct World(TempDir);

impl World {
    fn new() -> Self {
        let world = Self(tempfile::tempdir().unwrap());
        world.clone_of("tjentic", "https://github.com/tjentic/tjentic.git");
        for name in ["personal", "rust", "dev", "design"] {
            world.clone_of(
                &format!("others/{name}"),
                &format!("https://github.com/publisher/{name}.git"),
            );
        }
        world
    }

    fn clone_of(&self, folder: &str, url: &str) {
        let folder = self.0.path().join(folder);
        fs::create_dir_all(&folder).unwrap();
        for arguments in [&["init", "-q"][..], &["remote", "add", "origin", url]] {
            let status = Command::new("git")
                .args(arguments)
                .current_dir(&folder)
                .status();
            assert!(status.unwrap().success(), "git {arguments:?}");
        }
    }

    /// A folder here as a command names it, with `/` on Windows too, as Git's shell takes it.
    fn named(&self, folder: &str) -> String {
        let folder = self.0.path().join(folder);
        folder.to_str().unwrap().replace('\\', "/")
    }

    /// What `tj drift --replay` prints for the recorded conversation `name`, line by line.
    fn replay(&self, name: &str) -> Vec<String> {
        let recorded = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/it/fixtures/drift")
            .join(format!("{name}.jsonl"));
        let text = fs::read_to_string(recorded)
            .unwrap()
            .replace("{own}", &self.named("tjentic"))
            .replace("{others}", &self.named("others"));
        let transcript = self.0.path().join(format!("{name}.jsonl"));
        fs::write(&transcript, text).unwrap();
        let output = tj(self.0.path())
            .args(["drift", "--replay"])
            .arg(&transcript)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let printed = String::from_utf8(output.stdout).unwrap();
        printed.lines().map(str::to_owned).collect()
    }
}

#[test]
fn a_session_that_took_on_separate_work_would_have_been_told_nine_times() {
    let printed = World::new().replay("two-features");

    let expected = [
        (
            "2026-12-23T19:19:58.725Z second-branch: ",
            "already works on feature/628-claude-permission-mode, and feature/505-terminal-handoff is",
        ),
        (
            "2026-12-23T19:20:12.186Z elsewhere: ",
            "a change in personal (a new branch, fix/designs-features-only), which isn't this session's repository, tjentic.",
        ),
        (
            "2026-12-23T19:33:54.540Z elsewhere: ",
            "a change in personal (a commit)",
        ),
        (
            "2026-12-23T19:36:32.228Z elsewhere: ",
            "a change in rust (a new branch, fix/always-on-core-rules)",
        ),
        ("2026-12-23T19:39:06.570Z size: ", "now holds 303k tokens"),
        (
            "2026-12-23T20:06:53.420Z investigation: ",
            "has run 3 commands against publisher/${r%:*}, publisher/dev, outside",
        ),
        (
            "2026-12-24T00:22:25.390Z investigation: ",
            "has run 3 commands against publisher/$r, publisher/private-marketplace, outside",
        ),
        ("2026-12-24T00:29:33.935Z size: ", "now holds 300k tokens"),
        (
            "2026-12-24T00:31:06.450Z second-branch: ",
            "feature/505-terminal-handoff, and fix/handoff-and-permission-leftovers is",
        ),
    ];
    let (summary, notices) = printed.split_last().unwrap();
    assert_eq!(summary, "221 tool calls, 9 notices");
    assert_eq!(notices.len(), expected.len(), "{printed:#?}");
    for (notice, (start, part)) in notices.iter().zip(expected) {
        assert!(
            notice.starts_with(start) && notice.contains(part),
            "{start}…{part}: {notice}"
        );
    }
}

#[test]
fn a_session_that_kept_to_its_own_work_would_have_been_told_nothing() {
    assert_eq!(
        World::new().replay("own-work"),
        ["52 tool calls, 0 notices"]
    );
}

/// `tj drift` running in a Claude session, ended with the test.
struct Watch {
    child: Child,
    lines: Receiver<String>,
}

impl Watch {
    /// In the conversation [`THREAD`] of the profile under `root`.
    fn start(root: &Path) -> Self {
        let mut child = tj(root)
            .arg("drift")
            .env(Caller::CLAUDE_SESSION, THREAD)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let printed = BufReader::new(child.stdout.take().unwrap());
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in printed.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    /// The first notice it prints while the conversation goes on creating branches, numbered from
    /// `next`: how far the watch has read can't be seen from here.
    fn notice(&self, conversation: &mut Conversation, next: &mut u32) -> Value {
        let deadline = Instant::now() + DEADLINE;
        loop {
            conversation.runs(&format!("git switch -c fix/{next}"));
            *next += 1;
            match self.lines.recv_timeout(Duration::from_secs(1)) {
                Ok(line) => return serde_json::from_str(&line).unwrap(),
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                Err(error) => panic!("tj drift printed no notice: {error}"),
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A conversation as Claude records it, in the clone `folder`.
struct Conversation {
    folder: PathBuf,
    transcript: File,
}

impl Conversation {
    fn new(root: &Path, folder: PathBuf) -> Self {
        let project = root.join("claude/projects/-work-tjentic");
        fs::create_dir_all(&project).unwrap();
        let transcript = OpenOptions::new()
            .create(true)
            .append(true)
            .open(project.join(format!("{THREAD}.jsonl")))
            .unwrap();
        Self { folder, transcript }
    }

    /// Record a reply that runs `command`, in two writes.
    fn runs(&mut self, command: &str) {
        let entry = json!({
            "type": "assistant", "isSidechain": false, "timestamp": "2026-12-24T09:00:00.000Z",
            "cwd": self.folder, "gitBranch": "main",
            "message": {"content": [
                {"type": "tool_use", "name": "Bash", "input": {"command": command}},
            ]},
        })
        .to_string();
        let (start, rest) = entry.split_at(entry.len() / 2);
        self.transcript.write_all(start.as_bytes()).unwrap();
        self.transcript.write_all(rest.as_bytes()).unwrap();
        self.transcript.write_all(b"\n").unwrap();
    }
}

#[test]
fn a_running_session_is_told_as_it_happens_and_a_resumed_one_only_what_is_new() {
    let world = World::new();
    let root = world.0.path();
    let mut next = 2;
    let mut conversation;
    {
        let watch = Watch::start(root);
        // Claude records nothing until the first prompt.
        thread::sleep(Duration::from_secs(1));
        conversation = Conversation::new(root, root.join("tjentic"));
        conversation.runs("git switch -c fix/1");

        let notice = watch.notice(&mut conversation, &mut next);

        assert_eq!(notice["kind"], "second-branch");
        let reason = notice["reason"].as_str().unwrap();
        assert!(reason.contains("already works on fix/1"), "{reason}");
        assert!(reason.contains("tj handoff"), "{reason}");
    }
    let before = format!("fix/{} is a second branch", next - 1);

    let watch = Watch::start(root);
    let notice = watch.notice(&mut conversation, &mut next);

    let reason = notice["reason"].as_str().unwrap();
    assert!(
        reason.contains("already works on fix/1, fix/2"),
        "it knows what was recorded: {reason}"
    );
    assert!(
        !reason.contains(&before),
        "it repeats nothing told before: {reason}"
    );
    assert!(!state(root).exists(), "it opened TJ's store");
}

#[test]
fn it_follows_only_a_claude_conversation() {
    let root = tempfile::tempdir().unwrap();
    let refused = |command: &mut Command| {
        let Output { status, stderr, .. } = command.output().unwrap();
        assert!(!status.success());
        String::from_utf8(stderr).unwrap()
    };

    let codex = refused(
        tj(root.path())
            .arg("drift")
            .env(Caller::CODEX_THREAD, THREAD),
    );
    let shell = refused(tj(root.path()).arg("drift"));

    assert!(
        codex.contains("follows only Claude Code conversations"),
        "{codex}"
    );
    assert!(shell.contains("--replay"), "{shell}");
}
