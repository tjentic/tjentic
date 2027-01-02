use super::*;

/// A Codex chat with a skill that comes with the words "why did" or a letter.
fn launched() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("SKILL.md");
    fs::write(&file, "---\nname: letters\n---\nThe text of letters.").unwrap();
    let phrases = vec!["why did".to_owned()];
    let coverage = Coverage::parse(Keys {
        files: vec!["letters/*".to_owned()],
        phrases,
        ..Keys::default()
    });
    let plugin = TagName::parse("notes").unwrap();
    let letters = Listed::new(plugin, "letters".to_owned(), file, coverage.unwrap()).unwrap();
    let launch = Launch {
        client: Client::Codex,
        folder: folder.path().to_path_buf(),
        always_on: BTreeSet::new(),
        skills: Selected::new(vec![letters]),
        answers: Answers::Told,
        copy_of: None,
    };
    launch.write(folder.path()).unwrap();
    folder
}

fn chat(folder: &tempfile::TempDir) -> Chat<'_> {
    Chat {
        scratch: folder.path(),
        state: folder.path(),
        conversation: Uuid::nil(),
    }
}

#[test]
fn a_message_brings_a_chat_its_skills_until_codex_took_them() {
    let folder = launched();
    let chat = chat(&folder);
    let message = "Why did exports lose rows?";

    // Codex refused the first turn.
    for _ in 0..2 {
        let text = chat.hear(message).unwrap();
        assert!(text.contains("The text of letters."), "{text}");
    }
    chat.heard(message);

    assert_eq!(chat.hear("And why did nobody see?"), None);
}

#[test]
fn a_message_that_joins_a_running_reply_leaves_its_calls_waiting_for_the_skill() {
    let folder = launched();
    let chat = chat(&folder);
    let agent = Agent {
        conversation: &Uuid::nil().to_string(),
        subagent: None,
    };
    let held = Held::new(
        folder.path(),
        Some(folder.path()),
        agent,
        Answers::Told,
        SystemTime::now(),
    );
    let skills = Launch::read(&folder.path().join(Launch::FILE))
        .unwrap()
        .skills;
    let given: Vec<&Listed> = skills.iter().collect();
    held.give(&given, With::Step(Uuid::from_u128(1))).unwrap();
    let another_lacks = || {
        let lacking = held.lacks(&skills, With::Step(Uuid::from_u128(2))).unwrap();
        lacking.iter().next().is_some()
    };

    chat.hear("Go on.");
    chat.heard("Go on.");
    assert!(another_lacks());

    chat.answered();
    assert!(!another_lacks());
}
