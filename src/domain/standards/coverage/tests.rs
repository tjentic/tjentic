use super::*;
use crate::domain::standards::step::{Command, Tool};

fn owned(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|&text| text.to_owned()).collect()
}

fn files(globs: &[&str]) -> Keys {
    Keys {
        files: owned(globs),
        ..Keys::default()
    }
}

fn commands(words: &[&str]) -> Keys {
    Keys {
        commands: owned(words),
        ..Keys::default()
    }
}

fn text(glob: &str, texts: &[&str]) -> Keys {
    Keys {
        text: BTreeMap::from([(glob.to_owned(), owned(texts))]),
        ..Keys::default()
    }
}

fn command(text: &str) -> Command {
    // `?` stands for a word only the shell could tell.
    Command::new(
        text.split_whitespace()
            .map(|word| (word != "?").then(|| word.to_owned()))
            .collect(),
    )
}

fn change(path: &str, new: bool, added: &str) -> Step {
    Step::new([Written::new(path.to_owned(), new, added.to_owned())], [])
}

fn covers(keys: Keys, step: &Step) -> bool {
    let coverage = Coverage::parse(keys).unwrap();
    !coverage.covered(&Work::Step(step)).is_empty()
}

#[test]
fn a_command_is_covered_by_its_first_words_whatever_options_stand_between() {
    for (pattern, text, covered) in [
        ("git commit", "git commit -m y", true),
        ("git commit", "git -C x commit -m y", true),
        ("git commit", "git -C ? commit", true),
        ("git commit", "git --no-pager commit", true),
        ("git commit", "git --git-dir=x commit", true),
        ("git commit", "/usr/bin/git commit", true),
        ("git commit", "C:\\Git\\git.exe commit", true),
        ("git commit", "git log --grep commit", false),
        ("git commit", "git --git-dir=x log commit", false),
        ("git commit", "git", false),
        ("git commit", "git ? commit", false),
        ("git commit", "? commit", false),
        ("git commit", "echo git commit", false),
        ("gh pr create", "gh --repo a/b pr create --draft", true),
        ("gh pr create", "gh pr --repo a/b create", true),
        ("gh pr create", "gh pr view create", false),
        ("git checkout -b", "git checkout main -b new", true),
        ("git checkout -b", "git checkout -b new", true),
        ("git checkout -b", "git checkout new", false),
        ("git checkout -b", "git checkout -base", false),
        ("cargo --locked test", "cargo test --locked", true),
        ("gh api --method", "gh api x --method=POST", true),
        ("cargo", "cargo", true),
    ] {
        let coverage = Coverage::parse(commands(&[pattern])).unwrap();
        let step = Step::new([], [command(text)]);
        let found = coverage.covered(&Work::Step(&step));
        let expected: &[Reason] = if covered {
            &[Reason::Command(pattern)]
        } else {
            &[]
        };
        assert_eq!(found, expected, "{pattern:?} on {text:?}");
    }
}

#[test]
fn a_file_is_covered_by_a_glob_over_its_path_from_the_repository_s_root() {
    for (pattern, path, covered) in [
        ("docs/**/*.md", "docs/README.md", true),
        ("docs/**/*.md", "docs/a/b/README.md", true),
        ("docs/**/*.md", "src/docs/README.md", false),
        ("**/*.rs", "main.rs", true),
        ("src/*.rs", "src/cli/hook.rs", false),
        (".github/workflows/*.yml", ".github/workflows/ci.yml", true),
        ("*.MD", "README.md", false),
    ] {
        let coverage = Coverage::parse(files(&["other", pattern])).unwrap();
        let step = change(path, false, "");
        let found = coverage.covered(&Work::Step(&step));
        let expected: &[Reason] = if covered {
            &[Reason::File { path, pattern }]
        } else {
            &[]
        };
        assert_eq!(found, expected, "{pattern:?} on {path:?}");
    }
}

#[test]
fn a_new_file_s_glob_covers_it_only_while_it_is_new() {
    let keys = || Keys {
        new_files: owned(&["designs/**/*.md"]),
        ..Keys::default()
    };

    assert!(covers(keys(), &change("designs/a.md", true, "")));
    assert!(!covers(keys(), &change("designs/a.md", false, "")));
    assert!(!covers(keys(), &change("docs/a.md", true, "")));
}

#[test]
fn a_text_covers_a_change_that_adds_it_to_a_file_of_its_kind() {
    let keys = || text("**/*.rs", &["proptest!", "#[test]"]);
    let rust = change("src/a.rs", false, "    #[test]\n    fn a() {}");
    let coverage = Coverage::parse(keys()).unwrap();

    assert_eq!(
        coverage.covered(&Work::Step(&rust)),
        [Reason::Text {
            path: "src/a.rs",
            text: "#[test]"
        }]
    );
    assert!(!covers(keys(), &change("src/a.rs", false, "fn a() {}")));
    assert!(!covers(keys(), &change("docs/a.md", false, "#[test]")));
}

#[test]
fn a_tool_is_covered_by_a_glob_over_its_server_and_its_name_apart() {
    for (pattern, tool, covered) in [
        ("mail/send_*", "mail/send_message", true),
        ("mail/send_*", "mail/read_message", false),
        ("mail/*", "mail/read_message", true),
        ("*/send_*", "post/send_letter", true),
        ("*/send", "mail/a/send", false),
    ] {
        let keys = Keys {
            tools: owned(&[pattern]),
            ..Keys::default()
        };
        let step = Step::default().with_tool(Tool::parse(tool).unwrap());
        assert_eq!(covers(keys, &step), covered, "{pattern:?} on {tool:?}");
    }
}

#[test]
fn a_phrase_is_heard_as_whole_words_in_any_case() {
    for (phrase, message, heard) in [
        ("why did", "Why did exports lose rows?", true),
        ("why did", "So… WHY, DID it?", true),
        ("why did", "why didn't it", false),
        ("why did", "Tell me why", false),
        ("don't", "Don’t do that", true),
        ("TJ Agents", "what tj agents did", true),
        ("quiz me", "'quiz me' on this", true),
        ("teach me", "", false),
    ] {
        let coverage = Coverage::parse(Keys {
            phrases: owned(&[phrase]),
            ..Keys::default()
        })
        .unwrap();
        let found = coverage.covered(&Work::Message(message));
        let expected: &[Reason] = if heard {
            &[Reason::Phrase(phrase)]
        } else {
            &[]
        };
        assert_eq!(found, expected, "{phrase:?} in {message:?}");
    }
}

#[test]
fn what_is_already_written_shows_no_moment() {
    let coverage = Coverage::parse(Keys {
        moments: owned(&["plan"]),
        ..files(&["*.csv"])
    })
    .unwrap();
    let step = change("tides.csv", false, "");
    let file = Reason::File {
        path: "tides.csv",
        pattern: "*.csv",
    };

    assert_eq!(
        coverage.covered(&Work::Step(&step)),
        [file, Reason::Moment(Moment::Plan)]
    );
    assert_eq!(coverage.covered(&Work::Change(step.written())), [file]);
}

#[test]
fn only_a_skill_whose_every_key_a_later_step_matches_again_returns() {
    let moments = |names: &[&str]| Keys {
        moments: owned(names),
        ..Keys::default()
    };
    let with_files = |keys: Keys| Keys {
        files: owned(&["*.rs"]),
        ..keys
    };
    let new = Keys {
        new_files: owned(&["*.md"]),
        ..Keys::default()
    };
    let phrases = Keys {
        phrases: owned(&["why did"]),
        ..Keys::default()
    };
    for (keys, returns) in [
        (Keys::default(), false),
        (moments(&["plan", "report"]), true),
        (moments(&["review"]), false),
        (moments(&["failed-check", "report"]), false),
        (commands(&["git"]), true),
        (with_files(Keys::default()), true),
        (with_files(text("*.rs", &["#[test]"])), false),
        (with_files(new), false),
        (with_files(phrases), false),
    ] {
        let coverage = Coverage::parse(keys.clone()).unwrap();
        assert_eq!(coverage.returns(), returns, "{keys:?}");
    }
}

#[test]
fn a_glob_that_could_match_no_file_is_refused_in_every_key() {
    for glob in [
        "",
        "/src/*.rs",
        "src/",
        "a/../b",
        "src/**.rs",
        "[",
        "*.{md,rs}",
    ] {
        let new = Keys {
            new_files: owned(&[glob]),
            ..Keys::default()
        };
        for keys in [files(&[glob]), new, text(glob, &["x"])] {
            assert!(
                matches!(
                    Coverage::parse(keys),
                    Err(ParseError::File(_) | ParseError::Braces(_))
                ),
                "{glob:?}"
            );
        }
    }
}

#[test]
fn a_command_that_names_no_program_is_refused() {
    for words in ["", "  ", "--force", "/usr/bin/git commit"] {
        assert!(
            matches!(
                Coverage::parse(commands(&[words])),
                Err(ParseError::Command(_))
            ),
            "{words:?}"
        );
    }
}

#[test]
fn a_text_no_line_could_hold_is_refused() {
    for added in ["", "  ", "a\nb"] {
        assert!(
            matches!(
                Coverage::parse(text("*.rs", &[added])),
                Err(ParseError::Text(_))
            ),
            "{added:?}"
        );
    }
    assert!(matches!(
        Coverage::parse(text("*.rs", &[])),
        Err(ParseError::NoText(_))
    ));
}

#[test]
fn a_tool_without_its_server_is_refused() {
    for tool in ["", "send", "mail/", "/send", "mail/["] {
        let keys = Keys {
            tools: owned(&[tool]),
            ..Keys::default()
        };
        assert!(
            matches!(Coverage::parse(keys), Err(ParseError::Tool(_))),
            "{tool:?}"
        );
    }
}

#[test]
fn a_phrase_with_no_word_is_refused() {
    for phrase in ["", " ?! "] {
        let keys = Keys {
            phrases: owned(&[phrase]),
            ..Keys::default()
        };
        assert!(
            matches!(Coverage::parse(keys), Err(ParseError::Phrase(_))),
            "{phrase:?}"
        );
    }
}

#[test]
fn a_misspelt_moment_is_refused_with_the_ones_there_are() {
    let keys = Keys {
        moments: owned(&["planning"]),
        ..Keys::default()
    };

    assert_eq!(
        Coverage::parse(keys).unwrap_err().to_string(),
        "no moment is called \"planning\": they are plan, review, findings, failed-check, report"
    );
}

#[test]
fn a_coverage_s_keys_read_back_as_the_same_coverage() {
    let coverage = Coverage::parse(Keys {
        commands: owned(&["git commit"]),
        ..files(&["docs/**", "AGENTS.md"])
    })
    .unwrap();

    assert_eq!(Coverage::parse(coverage.keys().clone()).unwrap(), coverage);
}
