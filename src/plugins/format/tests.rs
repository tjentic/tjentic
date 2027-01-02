use super::*;

/// A folder of plugins, each `(path, text)` a file in it.
fn plugins(files: &[(&str, &str)]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    folder
}

const MANIFEST: (&str, &str) = (
    "plugins/sea/.claude-plugin/plugin.json",
    r#"{"name": "sea", "skills": ["./skills/conventions/", "./skills/tasks/"]}"#,
);

/// What the check says of the one skill whose metadata is `metadata`.
fn faults(metadata: &str) -> Vec<String> {
    let text = format!("---\nname: tides\nmetadata:\n{metadata}\n---\nT");
    let folder = plugins(&[
        MANIFEST,
        ("plugins/sea/skills/conventions/tides/SKILL.md", &text),
    ]);
    let checked = check(folder.path()).unwrap();
    checked.faults.iter().map(ToString::to_string).collect()
}

const PROOF: &str = "  loads-on: {write: tides/a.csv}\n  not-on: {write: prices.csv}";

#[test]
fn a_skill_passes_with_any_key_that_its_proof_bears_out() {
    for metadata in [
        "  always-on: true".to_owned(),
        format!("  covers-files: \"tides/*.csv\"\n{PROOF}"),
        "  covers-new-files: \"tides/*\"\n  loads-on: {create: tides/a.csv}\n  not-on: {write: \
         tides/a.csv}"
            .to_owned(),
        "  covers-text: {\"tides/*\": [high water, low water]}\n  loads-on: {write: tides/a.csv, \
         text: \"at high water\"}\n  not-on: {write: tides/a.csv, text: noon}"
            .to_owned(),
        "  covers-commands: [tides forecast]\n  loads-on: {run: \"cd x && tides --port y \
         forecast\"}\n  not-on: {run: tides list}"
            .to_owned(),
        "  covers-tools: \"tide-tables/read_*\"\n  loads-on: {use: tide-tables/read_port}\n  \
         not-on: {use: tide-tables/list}"
            .to_owned(),
        "  covers-commands: tj item create\n  loads-on: {use: tj/create_item}\n  not-on: {use: \
         tj/lane}"
            .to_owned(),
        "  covers-moments: report\n  loads-on: {use: t3-code/pull_request_merge}\n  not-on: {use: \
         t3-code/read_issue}"
            .to_owned(),
        "  covers-moments: report\n  loads-on: {run: git push}\n  not-on: {run: git status}"
            .to_owned(),
        "  covers-phrases: high tide\n  loads-on: {say: When is high tide?}\n  not-on: {say: \
         What is high?}"
            .to_owned(),
    ] {
        assert_eq!(faults(&metadata), [""; 0], "{metadata}");
    }
}

#[test]
fn a_skill_that_breaks_the_format_is_refused_naming_its_file_and_what_to_fix() {
    for (metadata, why) in [
        ("  kind: note".to_owned(), "say when this skill loads"),
        (
            "  covers-files: \"tides/*\"".to_owned(),
            "prove when this skill loads",
        ),
        (
            format!("  covers-files: \"waves/*\"\n{PROOF}"),
            "loads-on: writing tides/a.csv doesn't bring this skill",
        ),
        (
            format!("  covers-files: \"**/*.csv\"\n{PROOF}"),
            "not-on: writing prices.csv brings this skill",
        ),
        (
            format!("  covers-files: []\n{PROOF}"),
            "covers-files takes a pattern or a list of them",
        ),
        (
            format!("  covers-file: \"tides/*\"\n{PROOF}"),
            "there is no key covers-file",
        ),
        (
            "  covers-moments: lunch\n  loads-on: {run: x}\n  not-on: {run: y}".to_owned(),
            "no moment is called \"lunch\"",
        ),
        (
            "  covers-text: {\"tides/*\": []}\n  loads-on: {run: x}\n  not-on: {run: y}".to_owned(),
            "covers-text takes a pattern for each kind of file",
        ),
        (
            "  covers-commands: x\n  loads-on: {run: \"x 'y\"}\n  not-on: {run: y}".to_owned(),
            "isn't a command TJ can read",
        ),
        (
            "  covers-tools: mail/send\n  loads-on: {use: send}\n  not-on: {use: mail/read}"
                .to_owned(),
            "loads-on: \"send\"",
        ),
        (
            "  covers-commands: x\n  loads-on: {run: x, say: y}\n  not-on: {run: y}".to_owned(),
            "loads-on takes one of write, create, run, use or say",
        ),
        (
            "  covers-commands: x\n  loads-on: {run: x, by: me}\n  not-on: {run: y}".to_owned(),
            "loads-on takes one of write, create, run, use or say",
        ),
        ("  always-on: perhaps".to_owned(), "always-on"),
    ] {
        let found = faults(&metadata);
        let [fault] = &found[..] else {
            panic!("{metadata}: {found:?}");
        };
        let file = "plugins/sea/skills/conventions/tides/SKILL.md".split('/');
        let file: PathBuf = file.collect();
        assert!(fault.starts_with(&file.display().to_string()), "{fault}");
        assert!(fault.contains(why), "{metadata}: {fault}");
    }
}

#[test]
fn a_skill_in_no_folder_of_its_kind_is_refused() {
    let text = "---\nmetadata:\n  always-on: true\n---\nT";
    let folder = plugins(&[MANIFEST, ("plugins/sea/skills/tides/SKILL.md", text)]);

    let checked = check(folder.path()).unwrap();

    let [fault] = &checked.faults[..] else {
        panic!("{:?}", checked.faults);
    };
    assert!(matches!(fault.why, Flaw::Folder), "{fault}");
}

#[test]
fn a_skill_that_no_session_reads_is_refused() {
    let text = "---\nmetadata:\n  always-on: true\n---\nT";
    for (path, manifest) in [
        (
            "plugins/sky/.codex-plugin/plugin.json",
            r#"{"name": "sky"}"#,
        ),
        (
            "plugins/sky/.claude-plugin/plugin.json",
            r#"{"name": "sky", "skills": ["./skills/tasks/"]}"#,
        ),
    ] {
        let folder = plugins(&[
            (path, manifest),
            ("plugins/sky/skills/conventions/clouds/SKILL.md", text),
        ]);

        let checked = check(folder.path()).unwrap();

        let [fault] = &checked.faults[..] else {
            panic!("{path}: {:?}", checked.faults);
        };
        assert!(matches!(fault.why, Flaw::Unlisted), "{path}: {fault}");
    }
}

#[test]
fn a_fault_in_codex_s_manifest_hides_no_skill_that_claude_s_leaves_out() {
    let always = "---\nmetadata:\n  always-on: true\n---\nT";
    let folder = plugins(&[
        (
            "plugins/sky/.claude-plugin/plugin.json",
            r#"{"name": "sky", "skills": ["./skills/tasks/"]}"#,
        ),
        ("plugins/sky/.codex-plugin/plugin.json", "{"),
        ("plugins/sky/skills/conventions/clouds/SKILL.md", always),
    ]);

    let checked = check(folder.path()).unwrap();

    let faults: Vec<&Flaw> = checked.faults.iter().map(|fault| &fault.why).collect();
    assert!(
        matches!(faults[..], [Flaw::Unlisted, Flaw::Manifest(_)]),
        "{faults:?}"
    );
}

#[test]
fn every_plugin_in_the_folder_is_read_and_what_it_installed_is_not() {
    let always = "---\nmetadata:\n  always-on: true\n---\nT";
    let covers = format!("---\nmetadata:\n  covers-files: \"tides/*\"\n{PROOF}\n---\nT");
    let folder = plugins(&[
        MANIFEST,
        ("plugins/sea/skills/conventions/tides/SKILL.md", &covers),
        ("plugins/sea/skills/tasks/dive/SKILL.md", always),
        (
            "plugins/sky/.codex-plugin/plugin.json",
            r#"{"name": "sky"}"#,
        ),
        (
            "plugins/sky/.claude-plugin/plugin.json",
            r#"{"name": "sky", "skills": "./skills/conventions"}"#,
        ),
        ("plugins/sky/skills/conventions/clouds/SKILL.md", always),
        ("node_modules/x/.claude-plugin/plugin.json", "{"),
        (".cache/y/.claude-plugin/plugin.json", "{"),
    ]);

    let checked = check(folder.path()).unwrap();

    assert!(checked.faults.is_empty(), "{:?}", checked.faults);
    let counts = (checked.plugins, checked.skills, checked.always_on);
    assert_eq!(counts, (2, 3, 2));
}

#[test]
fn a_plugin_that_no_session_could_start_with_is_refused() {
    let always = "---\nmetadata:\n  always-on: true\n---\nT";
    let two = [
        MANIFEST,
        ("plugins/sea/skills/conventions/tides/SKILL.md", always),
        ("plugins/sea/skills/tasks/tides/SKILL.md", always),
    ];
    let listing = |manifest| {
        [
            ("plugins/sea/.claude-plugin/plugin.json", manifest),
            ("plugins/sea/skills/conventions/tides/SKILL.md", always),
        ]
    };
    let unnamed = listing(r#"{"skills": "./skills/conventions/"}"#);
    let unlisted = listing(r#"{"name": "sea", "skills": 7}"#);
    for (files, why) in [
        (&two[..], "named tides"),
        (
            &unnamed[..],
            "isn't a plugin's manifest: missing field `name`",
        ),
        (&unlisted[..], "invalid type: integer `7`"),
    ] {
        let checked = check(plugins(files).path()).unwrap();
        let found: Vec<String> = checked.faults.iter().map(ToString::to_string).collect();
        assert!(
            matches!(&found[..], [fault] if fault.contains(why)),
            "{why}: {found:?}"
        );
    }
}

#[test]
fn a_folder_without_a_plugin_is_refused() {
    let folder = plugins(&[("README.md", "")]);

    assert!(matches!(
        check(folder.path()),
        Err(CheckError::NoPlugin(named)) if named == folder.path()
    ));
}
