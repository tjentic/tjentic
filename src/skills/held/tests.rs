use super::*;
use crate::domain::standards::{
    TagName,
    coverage::{Coverage, Keys},
};

const AGENT: Agent = Agent {
    conversation: "0f0e0d0c-0000-4000-8000-000000000001",
    subagent: None,
};

fn skill(name: &str, keys: Keys) -> Listed {
    let coverage = Coverage::parse(keys).unwrap();
    let file = PathBuf::from(name).join("SKILL.md");
    let plugin = TagName::parse("notes").unwrap();
    Listed::new(plugin, name.to_owned(), file, coverage).unwrap()
}

/// A skill that comes with a file, so a later step brings it again.
fn pages() -> Listed {
    let files = vec!["docs/**".to_owned()];
    skill(
        "pages",
        Keys {
            files,
            ..Keys::default()
        },
    )
}

/// A skill that only a message brings.
fn letters() -> Listed {
    let phrases = vec!["why did".to_owned()];
    skill(
        "letters",
        Keys {
            phrases,
            ..Keys::default()
        },
    )
}

/// Folders of a session and of TJ's state, and the time it is.
struct Rig {
    folder: tempfile::TempDir,
    now: SystemTime,
}

impl Rig {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            now: UNIX_EPOCH + Duration::from_hours(24 * 365 * 57),
        }
    }

    /// What the agent has had `later` than the start.
    fn held(&self, answers: Answers, later: Duration) -> Held {
        let folder = self.folder.path();
        Held::new(folder, Some(folder), AGENT, answers, self.now + later)
    }
}

fn lacks(held: &Held, skill: &Listed, with: With) -> bool {
    let skills = Selected::new(vec![skill.clone()]);
    !held.lacks(&skills, with).unwrap().is_empty()
}

fn step(call: &str) -> With {
    With::Step(Uuid::new_v5(&Uuid::NAMESPACE_OID, call.as_bytes()))
}

fn message(text: &str) -> With {
    With::Message(Uuid::new_v5(&Uuid::NAMESPACE_OID, text.as_bytes()))
}

#[test]
fn a_skill_on_its_way_counts_as_read_five_minutes_later_though_nothing_says_so() {
    let rig = Rig::new();
    let held = |minutes| rig.held(Answers::Told, Duration::from_mins(minutes));
    held(0).give(&[&pages()], step("one")).unwrap();

    assert!(lacks(&held(4), &pages(), step("two")));
    assert!(!lacks(&held(5), &pages(), step("two")));
    // The user has written since, so the reply it came in is over.
    assert!(!lacks(&held(1), &pages(), message("why did it?")));
}

#[test]
fn a_skill_whose_text_was_missed_stops_no_step_and_is_never_read() {
    for answers in [Answers::Told, Answers::Untold] {
        let rig = Rig::new();
        let held = rig.held(answers, Duration::ZERO);
        held.give(&[&pages()], step("one")).unwrap();
        held.miss(["notes:pages".to_owned()]).unwrap();

        for _ in 0..2 {
            assert!(!lacks(&held, &pages(), step("two")), "{answers:?}");
            let pages = Selected::new(vec![pages()]);
            let read = held.read(&pages, &Selected::default()).unwrap();
            assert!(read.is_empty(), "{answers:?}: {read:?}");
            held.answered().unwrap();
        }
    }
}

#[test]
fn a_clock_set_back_makes_no_agent_wait() {
    let rig = Rig::new();
    let later = rig.held(Answers::Told, Duration::from_hours(1));
    later.give(&[&pages()], step("one")).unwrap();

    let now = rig.held(Answers::Told, Duration::ZERO);

    assert!(!lacks(&now, &pages(), step("two")));
}

#[test]
fn a_run_that_took_the_time_before_the_one_beside_it_still_stops_its_step() {
    let rig = Rig::new();
    let beside = rig.held(Answers::Told, Duration::from_millis(5));
    beside.give(&[&pages()], step("one")).unwrap();

    let now = rig.held(Answers::Told, Duration::ZERO);

    assert!(lacks(&now, &pages(), step("two")));
}

#[test]
fn each_run_for_one_message_gives_its_part_of_the_same_skills() {
    let rig = Rig::new();
    let held = |seconds| rig.held(Answers::Told, Duration::from_secs(seconds));
    held(0).give(&[&letters()], message("why did it?")).unwrap();

    assert!(lacks(&held(1), &letters(), message("why did it?")));
    assert!(!lacks(&held(1), &letters(), message("and why did that?")));
    assert!(!lacks(&held(1), &letters(), step("one")));
    // The same words written again are another message.
    assert!(!lacks(&held(60), &letters(), message("why did it?")));
}

#[test]
fn a_subagent_has_none_of_what_its_parent_had() {
    let rig = Rig::new();
    let parent = rig.held(Answers::Untold, Duration::ZERO);
    parent.give(&[&letters()], step("one")).unwrap();
    let agent = Agent {
        subagent: Some("a1"),
        ..AGENT
    };
    let folder = rig.folder.path();

    let subagent = Held::new(folder, Some(folder), agent, Answers::Untold, rig.now);

    assert!(!lacks(&parent, &letters(), step("two")));
    assert!(lacks(&subagent, &letters(), step("two")));
}

#[test]
fn only_a_skill_no_step_brings_back_is_given_again_after_a_compaction() {
    let rig = Rig::new();
    let held = rig.held(Answers::Untold, Duration::ZERO);
    held.give(&[&pages(), &letters()], step("one")).unwrap();
    held.remember(&[&pages(), &letters()]).unwrap();
    let skills = Selected::new(vec![pages(), letters()]);

    // A client may ask more than once for one compaction.
    for _ in 0..2 {
        assert_eq!(held.compacted(&skills).unwrap(), [&letters()]);
    }

    assert!(lacks(&held, &pages(), step("two")));
}

#[test]
fn a_record_that_is_no_longer_text_gives_the_skills_once_more() {
    let rig = Rig::new();
    let held = rig.held(Answers::Untold, Duration::ZERO);
    held.give(&[&pages()], step("one")).unwrap();
    fs::write(&held.own, b"\xff\xfe\tgiven\n\n").unwrap();

    assert!(lacks(&held, &pages(), step("one")));
    held.give(&[&pages()], step("one")).unwrap();
    assert!(!lacks(&held, &pages(), step("one")));
}
