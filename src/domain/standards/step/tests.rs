use super::*;

#[test]
fn a_text_adds_only_the_lines_its_file_did_not_hold() {
    let now = "use std::fs;\n#[test]\nfn a() {}\n";

    assert_eq!(now.added_to("use std::fs;\nfn a() {}\n"), "#[test]");
    // One it holds already is added once more.
    let more = format!("{now}#[test]\nfn b() {{}}\n");
    assert_eq!(more.added_to(now), "#[test]\nfn b() {}");
}

#[test]
fn several_changes_to_one_file_are_one_that_adds_all_of_their_text() {
    let change =
        |path: &str, new, added: &str| Written::new(path.to_owned(), new, added.to_owned());

    let step = Step::new(
        [
            change("b.rs", false, "one"),
            change("a.rs", false, ""),
            change("b.rs", true, "two"),
        ],
        [],
    );

    assert_eq!(
        step.written(),
        [change("a.rs", false, ""), change("b.rs", true, "one\ntwo")]
    );
}

#[test]
fn a_tool_is_named_with_its_server() {
    assert_eq!(Tool::parse("mail/send").unwrap().as_str(), "mail/send");
    for text in ["", "send", "/send", "mail/"] {
        assert_eq!(Tool::parse(text), Err(ToolError(text.to_owned())));
    }
}
