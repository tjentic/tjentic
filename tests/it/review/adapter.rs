//! An agent registered only in this test, using the same Git, GitHub and findings fixtures as
//! the command. No client program or profile is present in the process running the review.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use chrono::Utc;
use serde_json::{Value, json};
use tj::{
    domain::{
        client::Effort,
        lane::{Ladder, Lane},
        part::Parts,
        plugin::{Name, Pin, Revision},
        review::{
            Candidate, Model, Part, Standards, Status,
            ports::{Cause, PassError},
            record::{Cap, Ledger, Record},
            service::{self, Ports},
            subject::Paths,
        },
        standards::Skills,
    },
    github::pull::{Named, Pull, filing::Target, patience::Patience},
    plugins::revisions::Tree,
    review::{
        DIFF, Pass,
        adapter::{self, Adapter, Confined, Unavailable},
        selection, unposted,
    },
    sqlite::Store,
    worktree::Detached,
};

use super::{DEFECT, Forge, POST_COMMENT, executable, findings};

const AGENT: &str = "paper-kite";
const MODEL: &str = "studio/Silver.4:exp+3";
const EVIDENCE: &str = "The change adds two lines to two files.";
const RULE: &str = "Verify the value returned to every caller.";
const NO_NATIVE: &str = "this version of Paper Kite has no native comparison API";

/// No access to a client, tracker or publication API. The only material the two passes
/// receive is a detached diff, the range and the brief.
struct Paper {
    diff: String,
    answer: String,
}

impl Adapter for Paper {
    fn name(&self) -> &'static str {
        AGENT
    }

    fn default_model(&self, _: &Ladder, lane: Lane) -> Option<Model> {
        assert_eq!(lane, Lane::L4);
        Some(Model::new("silver".to_owned(), Effort::new("deep".to_owned()).unwrap()).unwrap())
    }

    fn readiness(&self, _: &Pass, model: &Model) -> Result<Model, Unavailable> {
        assert_eq!(model.name(), "silver");
        Ok(Model::new(MODEL.to_owned(), model.effort().clone()).unwrap())
    }

    fn prepare(&self, pass: &Pass, model: &Model) -> Result<Box<dyn Confined>, Cause> {
        assert_eq!(model.name(), MODEL);
        assert_eq!(model.effort().as_str(), "deep");
        assert!(!pass.change().is_empty());
        if self.answer == "unconfined" {
            return Err(Unavailable::NoConfinement.into());
        }
        if self.answer == "no-native" {
            return Err(NO_NATIVE.into());
        }
        Ok(Box::new(Reader {
            diff: self.diff.clone(),
            answer: self.answer.clone(),
        }))
    }
}

struct Reader {
    diff: String,
    answer: String,
}

impl Reader {
    /// Stand in for Paper Kite's native comparison API. Only a completion event for
    /// the requested range proves that the reviewer ran, even if a chat reply agrees.
    fn compare(&self, range: &str) -> Value {
        assert!(self.diff.contains("+x = 2"));
        assert!(self.diff.contains("+y = 1"));
        assert!(!self.diff.contains("unrelated.txt"));
        let mut reply = json!({"event": "comparison.complete", "range": range, "text": EVIDENCE});
        match self.answer.as_str() {
            "native-unconfirmed" => reply["event"] = json!("message"),
            "native-stale" => reply["range"] = json!("another range"),
            "native-malformed" => reply["text"] = json!([]),
            "native-blank" => reply["text"] = json!(" "),
            _ => {}
        }
        reply
    }
}

impl Confined for Reader {
    fn in_prompt(&self) -> bool {
        true
    }

    fn review(&self, candidate: &Candidate) -> Result<String, PassError> {
        assert_ne!(candidate.merge_base(), candidate.head());
        let range = candidate.reviewed_range();
        let reply = self.compare(&range);
        if reply["event"] != "comparison.complete" || reply["range"] != range {
            return Err(PassError::Unreadable {
                what: "review",
                source: "Paper Kite did not confirm the requested comparison".into(),
            });
        }
        reply["text"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| PassError::Unreadable {
                what: "review",
                source: "Paper Kite returned no review text".into(),
            })
    }

    fn judge(&self, brief: &str, schema: &str) -> Result<String, PassError> {
        assert!(
            !self.answer.starts_with("native-"),
            "the standards pass ran after {}",
            self.answer
        );
        assert!(brief.contains(EVIDENCE));
        assert!(brief.contains(RULE));
        assert!(brief.contains("feature.txt"));
        assert!(brief.contains("Read all of it in the supplied text."));
        assert!(!brief.contains("offset and limit"));
        assert!(!brief.contains("/code-review"));
        assert!(schema.contains("example:values"));
        if self.answer == "crash" {
            return Err(PassError::Lost {
                program: AGENT.to_owned(),
                source: "connection lost".into(),
            });
        }
        if self.answer == "stop" {
            return Err(PassError::Interrupted);
        }
        Ok(self.answer.clone())
    }
}

#[test]
fn a_new_agent_uses_the_same_gate_without_either_client_or_profile() {
    let forge = Forge::new();
    let root = forge.path();
    let bin = root.join("bin");
    for name in ["claude", "codex"] {
        fs::remove_file(bin.join(executable(name))).unwrap();
    }
    let skill = root.join("skills/conventions/values");
    fs::create_dir_all(&skill).unwrap();
    fs::write(skill.join("SKILL.md"), RULE).unwrap();

    // Leave Git and its helpers on PATH, removing even real clients that may be installed.
    let path = env::var_os("PATH").unwrap();
    let dirs = env::split_paths(&path).filter(|dir| {
        dir.is_absolute()
            && ["claude", "codex"]
                .iter()
                .all(|name| !dir.join(executable(name)).exists())
    });
    let path = env::join_paths([bin].into_iter().chain(dirs)).unwrap();
    let run = |answer: &str| {
        let mut command = Command::new(env::current_exe().unwrap());
        command.env_clear();
        for name in ["SystemRoot", "TEMP", "TMP", "TMPDIR"] {
            if let Some(value) = env::var_os(name) {
                command.env(name, value);
            }
        }
        let output = crate::scratch(&mut command, root)
            .args([
                "--ignored",
                "--exact",
                "review::adapter::worker",
                "--nocapture",
            ])
            .current_dir(root)
            .env("HOME", root)
            .env("USERPROFILE", root)
            .env("PATH", &path)
            // On Windows, which needs PATHEXT to find gh.exe and detect either client.
            .env("PATHEXT", env::consts::EXE_SUFFIX)
            .env("FAKE_GH", root.join("gh"))
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("IT_REVIEW_ANSWER", answer)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{answer}: {}",
            super::stderr(&output)
        );
    };
    let clean = findings(&[]);
    let defect = findings(&[DEFECT]);
    let incomplete = clean.replace(r#""unread":[]"#, r#""unread":["feature.txt"]"#);
    for (answer, status) in [
        ("unconfined", None),
        ("no-native", None),
        ("native-unconfirmed", Some("error")),
        ("native-stale", Some("error")),
        ("native-malformed", Some("error")),
        ("native-blank", Some("error")),
        ("stop", Some("error")),
        ("crash", Some("error")),
        (&incomplete, Some("error")),
        (r#"{"findings":[],"gaps":[]}"#, Some("error")),
        (&clean, Some("success")),
        (&defect, Some("failure")),
    ] {
        let before = forge.states().len();
        run(answer);
        let Some(status) = status else {
            assert!(forge.states().is_empty() && forge.comments().is_empty());
            continue;
        };
        assert_eq!(&forge.states()[before..], ["pending", status], "{answer}");
        let comment = forge.shown();
        assert!(comment.contains(&format!("Reviewer: {AGENT}, `{MODEL}` at `deep` (lane L4")));
        if status != "error" {
            assert!(comment.contains(EVIDENCE));
        }
        forge.forget();
    }

    forge.unreachable(&[&format!("99 {POST_COMMENT}")]);
    run(&defect);
    assert_eq!(forge.states().last().unwrap(), "error");
    forge.unreachable(&[]);
    run("repost");
    assert_eq!(forge.states().last().unwrap(), "failure");
    let posted = forge.shown();
    for text in [AGENT, MODEL, "deep", "lane L4", EVIDENCE, "x is wrong."] {
        assert!(posted.contains(text), "{text}: {posted}");
    }
    forge.forget();

    fs::remove_file(root.join("gh/pull-read")).unwrap();
    fs::write(root.join("gh/pushed"), "c".repeat(40)).unwrap();
    run(&clean);
    assert!(forge.shown().contains("moved on to"));
    for status in forge.statuses() {
        assert_eq!(status["commit"], forge.head);
    }
}

/// A child so that even a machine with signed-in clients has neither available here.
#[test]
#[ignore = "the isolated process run by the adapter test"]
fn worker() {
    let Ok(answer) = env::var("IT_REVIEW_ANSWER") else {
        return;
    };
    for name in ["claude", "codex"] {
        assert!(which::which(name).is_err());
        assert!(!Path::new(name).exists());
    }
    let root = env::current_dir().unwrap();
    assert_eq!(
        which::which("gh").unwrap().canonicalize().unwrap(),
        root.join("bin")
            .join(executable("gh"))
            .canonicalize()
            .unwrap()
    );
    let stop = Arc::new(AtomicBool::new(false));
    let patience = Patience::new(Duration::from_millis(1), Arc::clone(&stop));
    let pull = Pull::read(&Named::parse("7").unwrap(), &root.join("clone"), &patience).unwrap();
    let keep = unposted::File::new(&root, pull.repository(), pull.number());
    if answer == "repost" {
        let kept = keep.read().unwrap().unwrap();
        let posted = service::deliver(&pull, &keep, &kept).unwrap().unwrap();
        assert_eq!(posted.status, Status::Failure);
        return;
    }
    let folder = tempfile::tempdir_in(&root).unwrap();
    let checkout = folder.path().join("checkout");
    let (candidate, tree) = Detached::fetch(
        root.join("github.git").to_str().unwrap(),
        pull.reference(),
        pull.base(),
        pull.head(),
        &checkout,
        Path::new(DIFF),
        &stop,
    )
    .unwrap();
    let change = tree
        .render(&candidate, tree.change(&candidate).unwrap())
        .unwrap();
    let subjects = change.subjects(&Paths::default());
    let lane = subjects.lead().unwrap().lane();
    let pass = Pass::new(
        &checkout,
        folder.path(),
        Duration::from_secs(30),
        Arc::clone(&stop),
        &change,
    );
    let mut agents = adapter::adapters();
    agents.push(Box::new(Paper {
        diff: fs::read_to_string(checkout.join(DIFF)).unwrap(),
        answer: answer.clone(),
    }));
    let selected = selection::select(&agents, Some(AGENT), None, lane, &Ladder::default(), &pass);
    if answer == "unconfined" {
        assert!(selected.is_err_and(|e| e.downcast_ref() == Some(&Unavailable::NoConfinement)));
        return;
    }
    if answer == "no-native" {
        assert!(selected.is_err_and(|e| e.to_string() == NO_NATIVE));
        return;
    }
    let selected = selected.unwrap();
    let revision = Revision::new(
        Name::parse("example").unwrap(),
        Pin::parse(&"a".repeat(40)).unwrap(),
    );
    let skills = Tree::new(revision.clone(), &root).conventions().unwrap();
    let parts = subjects
        .iter()
        .map(|(subject, paths)| Part::new(subject, paths.to_vec(), None))
        .collect();
    let standards = Standards::new(vec![revision], Skills::new(skills), parts);
    let backlog = pull.filing(
        Parts::default(),
        Target::unavailable("no tracker", None),
        None::<Store>,
        PathBuf::from("lock"),
        Utc::now,
        stop,
    );
    let ports = Ports {
        forge: &pull,
        passes: &selected,
        checkout: &tree,
        backlog: &backlog,
        keep: &keep,
    };
    let record = Record::new(pull.number(), Cap::default(), &candidate);
    if let Err(error) = service::review(
        &ports,
        &candidate,
        &change,
        &standards,
        Ledger::first(record, 0),
    ) {
        assert!(matches!(error.kept(), Some(Ok(()))), "{error:?}");
    }
}
