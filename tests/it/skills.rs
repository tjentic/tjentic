//! `tj skills`, which checks a publisher's skills and says which a step brings, and what
//! `tj selection` says of the skills TJ can't bring, each on scratch folders.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
};

use crate::selection::{PathExt as _, Profile};

const PIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

const MANIFEST: (&str, &str) = (
    ".claude-plugin/plugin.json",
    r#"{"name": "sea", "skills": ["./skills/conventions/", "./skills/tasks/"]}"#,
);

const TIDES: (&str, &str) = (
    "skills/conventions/tides/SKILL.md",
    "---\nname: tides\nmetadata:\n  covers-files: \"tides/*.csv\"\n  covers-commands: tides \
     forecast\n  loads-on: {write: tides/a.csv}\n  not-on: {write: prices.csv}\n---\nT\n",
);

const WAVES: (&str, &str) = (
    "skills/conventions/waves/SKILL.md",
    "---\nname: waves\nmetadata:\n  covers-text: {\"**/*.csv\": high water}\n  loads-on: {write: \
     a.csv, text: high water}\n  not-on: {write: a.csv, text: noon}\n---\nW\n",
);

/// One that says nothing of when it loads.
const GUIDE: (&str, &str) = ("skills/tasks/guide/SKILL.md", "---\nname: guide\n---\nG\n");

/// One with a key TJ doesn't know.
const WINDS: (&str, &str) = (
    "skills/tasks/winds/SKILL.md",
    "---\nname: winds\nmetadata:\n  covers-dreams: x\n---\nW\n",
);

/// What a run that ends well, or doesn't, prints on each stream.
fn printed(output: &Output, ends_well: bool) -> (String, String) {
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    let (out, errors) = (text(&output.stdout), text(&output.stderr));
    assert_eq!(output.status.success(), ends_well, "{out}{errors}");
    (out, errors)
}

fn skills(profile: &Profile, folder: &Path, arguments: &[&str]) -> Output {
    let mut command = profile.command(env!("CARGO_BIN_EXE_tj"));
    command.arg("skills").args(arguments).current_dir(folder);
    command.output().unwrap()
}

/// A repository that selects the plugin `sea`, which holds `files`.
fn project(profile: &Profile, files: &[(&str, &str)]) -> PathBuf {
    profile.github.marketplace(&"f".repeat(40), &[("sea", PIN)]);
    profile.github.publish("sea", PIN, files, &[]);
    let root = profile.repository("project");
    root.enable(&["sea@acme"]);
    profile.commit(&root);
    root
}

#[test]
fn a_publisher_s_check_passes_or_names_each_skill_to_fix() {
    let profile = Profile::new();
    let publisher = profile.path("publisher");
    let put = |(path, text): (&str, &str)| publisher.join("plugins/sea").join(path).put(text);
    for file in [MANIFEST, TIDES, WAVES] {
        put(file);
    }

    let (out, _) = printed(&skills(&profile, &publisher, &["check"]), true);
    assert_eq!(
        out,
        "2 skills in 1 plugins say when they load, 0 of them always\n"
    );

    put(GUIDE);
    put(WINDS);
    let folder = publisher.to_str().unwrap();
    let (out, _) = printed(
        &skills(&profile, profile.home.path(), &["check", folder]),
        false,
    );
    let lines: Vec<&str> = out.lines().collect();
    let [guide, winds, count] = lines[..] else {
        panic!("{out}");
    };
    assert!(
        guide.contains("guide") && guide.contains("say when this skill loads"),
        "{out}"
    );
    assert!(
        winds.contains("winds") && winds.contains("covers-dreams"),
        "{out}"
    );
    assert_eq!(count, "2 of 4 skills don't pass");

    let empty = profile.path("empty");
    empty.join(".claude-plugin/plugin.json").put("{}");
    let (out, _) = printed(&skills(&profile, &empty, &["check"]), false);
    let count = out.lines().last().unwrap_or_default();
    assert_eq!(count, "1 of 1 plugins' manifests don't pass");
}

#[test]
fn a_step_s_skills_are_printed_with_what_brings_each() {
    let profile = Profile::new();
    let root = project(&profile, &[MANIFEST, TIDES, WAVES]);
    let api = profile.github.api();
    let brings = |step: &[&str]| {
        let arguments = [&["for", "--github-api", api.as_str()], step].concat();
        let (out, errors) = printed(&skills(&profile, &root, &arguments), true);
        assert_eq!(errors, "");
        let rows = out.lines().filter(|line| line.starts_with("sea:"));
        rows.map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
    };

    for (step, expected) in [
        (
            &["write", "tides/a.csv"][..],
            &["sea:tides tides/*.csv"][..],
        ),
        (
            &["create", "tides/a.csv", "--text", "at high water"],
            &["sea:tides tides/*.csv", "sea:waves \"high water\""],
        ),
        (
            &["run", "cd x && tides forecast"],
            &["sea:tides tides forecast"],
        ),
        (&["use", "mail/send"], &[]),
        (&["say", "When is high water?"], &[]),
    ] {
        assert_eq!(brings(step), expected, "{step:?}");
    }
}

#[test]
fn the_selection_names_each_skill_an_agent_has_to_open_itself() {
    let profile = Profile::new();
    let root = project(&profile, &[MANIFEST, TIDES, GUIDE, WINDS]);

    let (table, notes) = profile.printed(&root);

    assert!(table.contains("sea"), "{table}");
    let notes: Vec<&str> = notes.lines().collect();
    let [winds, guide] = notes[..] else {
        panic!("{notes:?}");
    };
    assert!(
        winds.contains("sea:winds") && winds.contains("covers-dreams"),
        "{winds}"
    );
    assert!(
        guide.contains("sea:guide") && !guide.contains("sea:winds"),
        "{guide}"
    );
}

#[test]
fn a_selection_whose_skills_can_not_be_read_is_printed_all_the_same() {
    let profile = Profile::new();
    let root = project(&profile, &[]);
    profile
        .github
        .marketplace(&"f".repeat(40), &[("sea", &"b".repeat(40))]);
    fs::create_dir(root.join("src")).unwrap();

    let (table, notes) = profile.printed(&root);

    assert!(table.contains("sea"), "{table}");
    assert!(
        notes.contains("can't tell whether each skill says when it loads"),
        "{notes}"
    );
}
