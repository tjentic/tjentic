use super::*;

#[test]
fn a_message_brings_a_chat_its_skills_until_codex_took_them() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("SKILL.md");
    fs::write(&file, "---\nname: letters\n---\nThe text of letters.").unwrap();
    let phrases = vec!["why did".to_owned()];
    let coverage = Coverage::parse(Keys {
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
    let chat = Chat {
        scratch: folder.path(),
        state: folder.path(),
        conversation: Uuid::nil(),
    };
    let message = "Why did exports lose rows?";

    // Codex refused the first turn.
    for _ in 0..2 {
        let text = chat.hear(message).unwrap();
        assert!(text.contains("The text of letters."), "{text}");
    }
    chat.heard(message);

    assert_eq!(chat.hear("And why did nobody see?"), None);
}
