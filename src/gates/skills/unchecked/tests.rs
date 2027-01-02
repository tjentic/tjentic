use super::*;
use crate::domain::standards::{
    TagName,
    coverage::{Coverage, Keys, Listed},
    step::Written,
};

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn content(path: &str) -> Content {
    written(path, false, "")
}

fn written(path: &str, new: bool, added: &str) -> Content {
    let written = Written::new(path.to_owned(), new, added.to_owned());
    Content::new(written, Oid::parse(&"a".repeat(40)).unwrap())
}

fn skill(name: &str, files: &str) -> Listed {
    let (files, commands) = (vec![files.to_owned()], vec!["git commit".to_owned()]);
    covering(
        name,
        Keys {
            files,
            commands,
            ..Keys::default()
        },
    )
}

fn covering(name: &str, keys: Keys) -> Listed {
    let coverage = Coverage::parse(keys).unwrap();
    let plugin = TagName::parse("rust").unwrap();
    Listed::new(plugin, name.to_owned(), "SKILL.md".into(), coverage).unwrap()
}

#[test]
fn a_file_needs_one_agent_that_held_every_skill_which_applies_to_it() {
    let always_on = names(&["agent:lanes"]);
    let selected = Selected::new(vec![
        skill("naming", "**/*.rs"),
        skill("testing", "tests/**/*.rs"),
    ]);
    let held = [
        ("a.rs", vec![], Some("nothing records this content")),
        (
            "a.rs",
            vec![vec!["agent:lanes", "rust:naming", "x:y"]],
            None,
        ),
        (
            "a.rs",
            vec![vec!["agent:lanes"], vec!["rust:naming"]],
            Some("shipped without rust:naming"),
        ),
        (
            "tests/a.rs",
            vec![vec![], vec!["agent:lanes"]],
            Some("shipped without rust:naming, rust:testing"),
        ),
        ("README.md", vec![vec!["agent:lanes"]], None),
    ];
    for (path, shipments, lacks) in held {
        let change = [content(path)];
        let applied = Applied {
            always_on: &always_on,
            selected: &selected,
        };
        let found = Unchecked::find(applied, &change, |_| {
            Ok(shipments.iter().map(|held| names(held)).collect())
        });
        let found = found.map(|found| found.0[0].1.to_string());
        assert_eq!(found.as_deref(), lacks, "{path} {shipments:?}");
    }
}

#[test]
fn a_file_no_skill_applies_to_needs_no_record() {
    let change = [content("README.md")];
    let applied = Applied {
        always_on: &names(&[]),
        selected: &Selected::new(vec![skill("naming", "**/*.rs")]),
    };
    assert!(Unchecked::find(applied, &change, |_| Ok(Vec::new())).is_none());
}

#[test]
fn a_new_file_and_a_text_need_their_skills_and_what_leaves_nothing_in_a_file_does_not() {
    let selected = Selected::new(vec![
        covering(
            "modules",
            Keys {
                new_files: vec!["src/**/*.rs".to_owned()],
                ..Keys::default()
            },
        ),
        covering(
            "unit-tests",
            Keys {
                text: [("src/**/*.rs".to_owned(), vec!["#[test]".to_owned()])].into(),
                ..Keys::default()
            },
        ),
        covering(
            "delivery",
            Keys {
                moments: vec!["findings".to_owned()],
                phrases: vec!["src/a.rs".to_owned()],
                ..Keys::default()
            },
        ),
    ]);
    let applied = Applied {
        always_on: &names(&[]),
        selected: &selected,
    };
    for (content, needed) in [
        (written("src/a.rs", false, "fn a() {}"), &[][..]),
        (written("src/a.rs", true, "fn a() {}"), &["rust:modules"]),
        (written("src/a.rs", false, "#[test]"), &["rust:unit-tests"]),
    ] {
        assert_eq!(applied.to(&content), names(needed), "{content:?}");
    }
}

#[test]
fn a_refusal_names_twenty_files_and_counts_the_rest() {
    let change: Vec<_> = (10..35).map(|n| content(&format!("{n}.rs"))).collect();
    let applied = Applied {
        always_on: &names(&["agent:lanes"]),
        selected: &Selected::default(),
    };
    let unchecked = Unchecked::find(applied, &change, |_| Ok(Vec::new())).unwrap();
    let head = Oid::parse(&"3f2a9c1".repeat(6)[..40]).unwrap();

    let refusal = unchecked.hold(Mode::Refuse, &head).unwrap_err().to_string();

    assert!(
        refusal.contains("\n- 29.rs: nothing records this content\n- and 5 more\nIn a session"),
        "{refusal}"
    );
    assert!(
        refusal.contains("check out 3f2a9c1 and run tj review"),
        "{refusal}"
    );
}

#[test]
fn only_a_change_to_this_gate_s_own_table_sets_it() {
    let set = |mode| format!("merge = \"agents\"\n[gates.skills.unchecked]\nmode = \"{mode}\"\n");
    let without = "merge = \"agents\"\n".to_owned();
    let other = "merge = \"agents\"\n[gates.skills.unread]\nmode = \"warn\"\n".to_owned();
    for (before, after, only) in [
        (set("refuse"), set("warn"), true),
        (without.clone(), set("refuse"), true),
        (set("refuse"), without.clone(), true),
        (
            set("refuse"),
            set("warn").replace("agents", "people"),
            false,
        ),
        (set("refuse"), other, false),
        (set("refuse"), "merge = ".to_owned(), false),
    ] {
        assert_eq!(only_sets(&before, &after), only, "{before}\n{after}");
    }
}
