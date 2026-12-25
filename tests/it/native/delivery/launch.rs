//! `tj claude` and `tj codex` through their launchers and Drivers, with the real clients in print
//! mode: the design's tests case 1 and case 5, core step 8's standards discovery, and the skills
//! a subagent or child thread sees. A wrapper first on `PATH` runs the pinned client with TJ's
//! arguments plus print mode's, so everything else is what an interactive launch passes. Plugins
//! come from a local GitHub at their pins.

use std::{fs, os::unix::fs::PermissionsExt as _, path::Path};

use serde_json::Value;

use super::{
    super::{
        model::Model,
        profile::{self, Profile},
    },
    occurrences,
};
use crate::local_github::GitHub;

const MARKETPLACE: &str = "1111111111111111111111111111111111111111";
const ACME: &str = "dddddddddddddddddddddddddddddddddddddddd";
const LAMBDA: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const EXAMPLE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The prompt the wrapper gives Claude.
const PROMPT: &str = "Check what the first request of this launch carries.";

/// `tj claude` in `folder` for `profile`, with plugins from `github`, through a wrapper that
/// starts the real `claude` in print mode with TJ's arguments, and the init event it printed.
fn launch(profile: &Profile, github: &GitHub, folder: &Path) -> Value {
    launch_with(profile, github, folder, "")
}

/// As [`launch`], with `more` arguments for Claude after TJ's.
fn launch_with(profile: &Profile, github: &GitHub, folder: &Path, more: &str) -> Value {
    let real = which::which("claude").expect("the pinned Claude Code on PATH");
    let wrapper = profile.bin().join("claude");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nexec '{}' \"$@\" -p '{PROMPT}' --output-format stream-json --verbose --allowedTools Bash {more}\n",
            real.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = profile.command(env!("CARGO_BIN_EXE_tj"));
    command
        .args(["claude", "--github-api", github.api().as_str()])
        .current_dir(folder);
    let output = profile::run(command);
    let printed = profile::succeeded(&output, "tj claude in print mode");
    printed
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|event| event["type"] == "system" && event["subtype"] == "init")
        .unwrap_or_else(|| panic!("Claude printed no init event:\n{printed}"))
}

/// A local GitHub whose marketplace pins `acme`, `lambda` and `example`, each with one
/// always-on skill naming its pin in the folder its manifest names, and another a level deeper,
/// where Claude lists no skill. A project here selects only `example`.
fn github() -> GitHub {
    let github = GitHub::start();
    let pins = [("acme", ACME), ("lambda", LAMBDA), ("example", EXAMPLE)];
    github.marketplace(MARKETPLACE, &pins);
    for (plugin, pin) in pins {
        github.publish(
            plugin,
            pin,
            &[
                (
                    ".claude-plugin/plugin.json",
                    &format!(r#"{{"name": "{plugin}", "skills": ["./skills/conventions/"]}}"#),
                ),
                (
                    "skills/conventions/rules/SKILL.md",
                    &format!("---\nname: rules\ndescription: {plugin}'s rules\nmetadata:\n  always-on: true\n---\n{plugin}'s rule at {pin}.\n"),
                ),
                (
                    "skills/conventions/errors/deep/SKILL.md",
                    &format!("---\nname: deep\ndescription: {plugin}'s deep skill\nmetadata:\n  always-on: true\n---\n{plugin}'s deep rule at {pin}.\n"),
                ),
            ],
            &[],
        );
    }
    github
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_starts_on_the_selected_plugins_at_their_pins_with_their_always_on_skills_once() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = github();
    let settings = r#"{"enabledPlugins": {"example@tommystandards": true}}"#;
    let project = profile.project(
        "project",
        &[
            (".claude/settings.json", settings),
            (
                ".codex/config.toml",
                "[plugins.\"example@tommystandards\"]\nenabled = true\n",
            ),
        ],
    );
    // A stale record of Claude's own: example installed in a worktree since deleted (case 5).
    let installs = profile.folder("claude").join("plugins");
    fs::create_dir_all(&installs).unwrap();
    fs::write(
        installs.join("installed_plugins.json"),
        format!(
            r#"{{"version": 2, "plugins": {{"example@tommystandards": [{{"scope": "local", "projectPath": "{gone}", "installPath": "{gone}/example", "version": "0", "gitCommitSha": "{stale}"}}]}}}}"#,
            gone = profile.folder("deleted-worktree").display(),
            stale = "9".repeat(40),
        ),
    )
    .unwrap();

    let init = launch(&profile, &github, &project);

    let loaded: Vec<(String, String)> = init["plugins"]
        .as_array()
        .unwrap_or_else(|| panic!("no plugins in {init:#}"))
        .iter()
        .map(|plugin| {
            (
                plugin["name"].as_str().unwrap_or_default().to_owned(),
                plugin["path"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let revisions = profile.folder("state").join("tjentic").join("revisions");
    let held = |plugin: &str, pin: &str| {
        loaded.iter().any(|(_, path)| {
            Path::new(path).starts_with(revisions.join(plugin)) && path.contains(&pin[..7])
        })
    };
    assert!(
        held("example", EXAMPLE),
        "example isn't loaded at its pin: {loaded:#?}"
    );
    // TJ loads exactly what the project selects, and adds no plugin of its own.
    for (plugin, pin) in [("acme", ACME), ("lambda", LAMBDA)] {
        assert!(!held(plugin, pin), "{plugin} is loaded: {loaded:#?}");
    }
    assert!(
        !loaded
            .iter()
            .any(|(_, path)| path.contains("deleted-worktree")),
        "Claude loaded its own stale copy: {loaded:#?}"
    );
    let request = model.request_with(PROMPT).unwrap_or_else(|| {
        panic!(
            "Claude sent no request with the prompt: {:#?}",
            model.requests()
        )
    });
    for (plugin, pin, expected) in [
        ("acme", ACME, 0),
        ("lambda", LAMBDA, 0),
        ("example", EXAMPLE, 1),
    ] {
        assert_eq!(
            occurrences(&request, &format!("{plugin}'s rule at {pin}.")),
            expected,
            "{plugin}'s always-on skill: {request:#}"
        );
    }
    // Claude lists the skills in the folder the manifest names, and nothing deeper, as TJ reads
    // them.
    assert!(
        occurrences(&request, "example's rules") >= 1,
        "Claude doesn't list example:rules: {request:#}"
    );
    for deeper in ["example's deep skill", "example's deep rule"] {
        assert_eq!(occurrences(&request, deeper), 0, "{deeper}: {request:#}");
    }
}

/// The pin of `notes`, the plugin the skills cases select, and of `unpicked`, which they don't.
const NOTES: &str = "cccccccccccccccccccccccccccccccccccccccc";
const UNPICKED: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// The text of `notes`' always-on skill.
const ALWAYS: &str = "Marker one: answer in plain words.";
/// The description of `notes`' ordinary skill, which only the client's skill list carries.
const LISTED: &str = "Marker two: use when pacing work.";
/// The text of `notes`' ordinary skill, which no request carries until the skill is used.
const UNUSED: &str = "Marker three: the pace skill's own text.";
/// What the main conversation asks a subagent.
const ASSIGNMENT: &str = "Marker four: list the skills you can use.";

/// A local GitHub whose marketplace pins `notes`, with the always-on skill `voice` and the
/// ordinary skill `pace`, and `unpicked`, with an always-on skill of its own.
fn skills_github() -> GitHub {
    let github = GitHub::start();
    github.marketplace(MARKETPLACE, &[("notes", NOTES), ("unpicked", UNPICKED)]);
    for (plugin, pin) in [("notes", NOTES), ("unpicked", UNPICKED)] {
        let voice = format!(
            "---\nname: voice\ndescription: {plugin}'s voice\nmetadata:\n  always-on: true\n---\n{plugin}: {ALWAYS}\n"
        );
        let pace = format!("---\nname: pace\ndescription: \"{plugin}: {LISTED}\"\n---\n{UNUSED}\n");
        github.publish(
            plugin,
            pin,
            &[
                (
                    ".claude-plugin/plugin.json",
                    &format!(r#"{{"name": "{plugin}"}}"#),
                ),
                (
                    ".codex-plugin/plugin.json",
                    &format!(r#"{{"name": "{plugin}"}}"#),
                ),
                ("skills/voice/SKILL.md", &voice),
                ("skills/pace/SKILL.md", &pace),
            ],
            &[],
        );
    }
    github
}

/// A project of `profile`'s that selects `notes` in both clients.
fn notes_project(profile: &Profile) -> std::path::PathBuf {
    profile.project(
        "project",
        &[
            (
                ".claude/settings.json",
                r#"{"enabledPlugins": {"notes@tommystandards": true}}"#,
            ),
            (
                ".codex/config.toml",
                "[plugins.\"notes@tommystandards\"]\nenabled = true\n",
            ),
        ],
    )
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_subagent_lists_the_selected_skills_and_starts_with_the_always_on_text() {
    // A subagent of each built-in kind that works on a task: the general one, and Explore and
    // Plan, which start with less.
    for kind in ["general-purpose", "Explore", "Plan"] {
        let model = Model::start();
        let profile = Profile::new(&model);
        let github = skills_github();
        let project = notes_project(&profile);
        model.call_claude(
            "Agent",
            serde_json::json!({
                "description": "List skills",
                "prompt": ASSIGNMENT,
                "subagent_type": kind,
            }),
        );

        launch(&profile, &github, &project);

        let main = model.request_with(PROMPT).unwrap_or_else(|| {
            panic!(
                "Claude sent no request with the prompt: {:#?}",
                model.requests()
            )
        });
        let subagent = model.request_with(ASSIGNMENT).unwrap_or_else(|| {
            panic!("Claude started no {kind} subagent: {:#?}", model.requests())
        });
        for (who, request) in [("main", &main), (kind, &subagent)] {
            assert!(
                occurrences(request, &format!("notes: {LISTED}")) >= 1,
                "{who} doesn't list notes:pace: {request:#}"
            );
            assert!(
                occurrences(request, "notes's voice") >= 1,
                "{who} doesn't list notes:voice: {request:#}"
            );
            assert_eq!(occurrences(request, UNUSED), 0, "{who}: {request:#}");
            assert_eq!(occurrences(request, "unpicked"), 0, "{who}: {request:#}");
            assert_eq!(
                occurrences(request, &format!("notes: {ALWAYS}")),
                1,
                "{who}'s always-on text: {request:#}"
            );
        }
        // TJ's own instructions are the main conversation's alone.
        assert_eq!(
            occurrences(&subagent, "tj handoff"),
            0,
            "{kind}: {subagent:#}"
        );
    }
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_loads_the_memory_notes_but_cannot_write_them_even_when_it_asks_for_nothing() {
    // `launch_with` allows Bash and the case bypasses permissions, so only TJ's rule refuses.
    let bypass = "--dangerously-skip-permissions";
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = GitHub::start();
    github.marketplace(MARKETPLACE, &[]);
    // A name whose brackets and braces a permission pattern wouldn't match as they are.
    let project = profile.project("pro[je]ct {a,b}", &[]);
    let notes = fs::canonicalize(&project)
        .unwrap()
        .join(".git/tjentic/memory/notes");
    fs::create_dir_all(&notes).unwrap();
    let kept = "---\nname: kept\nmetadata:\n  replaced_by: \n---\nThe kept note.\n";
    let index = "- [kept](kept.md) — the kept line\n";
    fs::write(notes.join("kept.md"), kept).unwrap();
    fs::write(notes.join("MEMORY.md"), index).unwrap();
    let file = notes.join("kept.md");
    let new = notes.join("new.md");
    for (tool, arguments) in [
        (
            "Write",
            serde_json::json!({"file_path": new, "content": "new"}),
        ),
        (
            "Edit",
            serde_json::json!({"file_path": file, "old_string": "The kept", "new_string": "A"}),
        ),
        (
            "Bash",
            serde_json::json!({"command": format!("echo new > '{}'", new.display()), "description": "Write"}),
        ),
    ] {
        let call = model.call_claude(tool, arguments);

        launch_with(&profile, &github, &project, bypass);

        let answer = model.output(&call).expect("an answer to the call");
        assert!(answer.contains("denied"), "{tool}: {answer}");
        assert!(!new.exists(), "{tool} wrote a note");
        assert_eq!(fs::read_to_string(&file).unwrap(), kept, "{tool}");
        let request = model.request_with(PROMPT).expect("the prompt's request");
        assert_eq!(
            occurrences(&request, "the kept line"),
            1,
            "the index: {request:#}"
        );
    }
    let read = model.call_claude("Read", serde_json::json!({"file_path": file}));

    launch_with(&profile, &github, &project, bypass);

    let answer = model.output(&read).expect("an answer to the read");
    assert!(answer.contains("The kept note."), "{answer}");
}

/// `tj codex` in `folder` for `profile`, with plugins from `github`, through a wrapper that runs
/// the real `codex` in print mode with TJ's arguments, and passes TJ's own app-servers through.
fn launch_codex(profile: &Profile, github: &GitHub, folder: &Path) {
    let real = which::which("codex").expect("the pinned Codex on PATH");
    let wrapper = profile.bin().join("codex");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nif [ \"$1\" = --no-daemon ]; then\n    shift\n    exec '{real}' exec --json --dangerously-bypass-approvals-and-sandbox \"$@\" '{PROMPT}'\nfi\nexec '{real}' \"$@\"\n",
            real = real.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    // Codex loads a project's plugins only in a folder it trusts.
    let config = profile.folder("codex").join("config.toml");
    let settings = format!(
        "{}[projects.'{}']\ntrust_level = \"trusted\"\n",
        fs::read_to_string(&config).unwrap(),
        fs::canonicalize(folder).unwrap().display()
    );
    fs::write(&config, settings).unwrap();
    let mut command = profile.command(env!("CARGO_BIN_EXE_tj"));
    command
        .args(["codex", "--github-api", github.api().as_str()])
        .current_dir(folder);
    let output = profile::run(command);
    profile::succeeded(&output, "tj codex in print mode");
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn both_clients_save_a_memory_note_with_tj_s_tool_and_load_it_at_the_next_start() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = GitHub::start();
    github.marketplace(MARKETPLACE, &[]);
    let project = profile.project("project", &[]);
    // A `gh` for which every issue is open.
    let gh = profile.bin().join("gh");
    fs::write(
        &gh,
        "#!/bin/sh\nprintf 'HTTP/2.0 200 OK\\nContent-Type: application/json\\n\\n{\"state\":\"open\"}'\n",
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let note = |name: &str| {
        serde_json::json!({
            "name": name,
            "type": "feedback",
            "description": format!("the line {name} left"),
            "text": "Indent with tabs.",
            "replaced_by": "https://github.com/other/place/issues/1",
        })
    };

    // In print mode Claude refuses a tool it would have to ask about.
    let saved = model.call_tj("write_note", note("claude"));
    launch(&profile, &github, &project);
    let answer = model.output(&saved).expect("Claude's answer to the call");
    let open = |answer: &str| answer.contains("Saved") && !answer.contains("couldn't check");
    assert!(open(&answer), "{answer}");

    let asked = model.requests().len();
    let saved = model.call_tj("write_note", note("codex"));
    launch_codex(&profile, &github, &project);
    let answer = model.output(&saved).expect("Codex's answer to the call");
    assert!(open(&answer), "{answer}");
    let loaded = model.requests()[asked..]
        .iter()
        .any(|request| occurrences(request, "the line claude left") >= 1);
    assert!(loaded, "Codex wasn't given the index");

    let asked = model.requests().len();
    launch(&profile, &github, &project);
    let loaded = model.requests()[asked..]
        .iter()
        .any(|request| occurrences(request, "the line codex left") >= 1);
    assert!(loaded, "Claude didn't load the index");
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_child_thread_lists_the_selected_skills_and_starts_with_the_always_on_text() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = skills_github();
    let project = notes_project(&profile);
    model.call_codex(
        Some("multi_agent_v1"),
        "spawn_agent",
        serde_json::json!({"message": ASSIGNMENT}),
    );
    // `codex exec` ends with the main thread's turn, which could otherwise end before the child
    // thread's first request.
    model.hold_until_asked(ASSIGNMENT);

    launch_codex(&profile, &github, &project);

    let main = model.request_with(PROMPT).unwrap_or_else(|| {
        panic!(
            "Codex sent no request with the prompt: {:#?}",
            model.requests()
        )
    });
    let child = model
        .request_with(ASSIGNMENT)
        .unwrap_or_else(|| panic!("Codex started no child thread: {:#?}", model.requests()));
    for (who, request) in [("main", &main), ("child", &child)] {
        assert!(
            occurrences(request, &format!("notes: {LISTED}")) >= 1,
            "{who} doesn't list notes:pace: {request:#}"
        );
        assert!(
            occurrences(request, "notes's voice") >= 1,
            "{who} doesn't list notes:voice: {request:#}"
        );
        assert_eq!(occurrences(request, UNUSED), 0, "{who}: {request:#}");
        assert_eq!(occurrences(request, "unpicked"), 0, "{who}: {request:#}");
        assert_eq!(
            occurrences(request, &format!("notes: {ALWAYS}")),
            1,
            "{who}'s always-on text: {request:#}"
        );
    }
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_session_takes_a_personal_plugin_s_always_on_text_from_where_codex_loads_it() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = skills_github();
    let project = notes_project(&profile);
    // The clone's personal layer selects a plugin of another marketplace, which Codex keeps in
    // its own cache and turns on, as `codex plugin add` leaves it.
    let layer = project.join(".git").join("tjentic");
    fs::create_dir_all(&layer).unwrap();
    fs::write(layer.join("config.toml"), "plugins = [\"diary@journal\"]\n").unwrap();
    let codex = profile.folder("codex");
    let diary = codex.join("plugins/cache/journal/diary/1.0.0");
    for (path, text) in [
        (
            ".codex-plugin/plugin.json",
            r#"{"name": "diary", "version": "1.0.0"}"#,
        ),
        (
            "skills/entry/SKILL.md",
            "---\nname: entry\ndescription: diary's entry\nmetadata:\n  always-on: true\n---\nDIARY_RULE\n",
        ),
    ] {
        let file = diary.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let config = codex.join("config.toml");
    let settings = format!(
        "{}[plugins.\"diary@journal\"]\nenabled = true\n",
        fs::read_to_string(&config).unwrap()
    );
    fs::write(&config, settings).unwrap();

    launch_codex(&profile, &github, &project);

    let main = model.request_with(PROMPT).unwrap_or_else(|| {
        panic!(
            "Codex sent no request with the prompt: {:#?}",
            model.requests()
        )
    });
    assert!(
        occurrences(&main, "diary's entry") >= 1,
        "Codex doesn't list diary:entry: {main:#}"
    );
    assert_eq!(
        occurrences(&main, "DIARY_RULE"),
        1,
        "the personal plugin's always-on text: {main:#}"
    );
}

/// How many skills the 200,000-token case selects, each with a long description: more than
/// Claude's default 1% of that window holds.
const MANY: usize = 40;

/// The description of the case's skill `number`, about 240 characters.
fn described(number: usize) -> String {
    format!(
        "Marker {number:02}: use when the work needs skill {number:02}. {}",
        "Every word of this description has to reach the model for it to choose well. "
            .repeat(3)
            .trim_end()
    )
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_200k_window_session_lists_every_selected_skill_with_its_description() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = GitHub::start();
    github.marketplace(MARKETPLACE, &[("notes", NOTES)]);
    let skills: Vec<(String, String)> = (0..MANY)
        .map(|number| {
            (
                format!("skills/skill-{number:02}/SKILL.md"),
                format!(
                    "---\nname: skill-{number:02}\ndescription: \"{}\"\n---\n{UNUSED}\n",
                    described(number)
                ),
            )
        })
        .collect();
    let mut files = vec![(
        ".claude-plugin/plugin.json".to_owned(),
        r#"{"name": "notes"}"#.to_owned(),
    )];
    files.extend(skills);
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    github.publish("notes", NOTES, &files, &[]);
    let project = notes_project(&profile);

    // A model whose window holds 200,000 tokens, where Claude's own budget is 8,000 characters.
    launch_with(&profile, &github, &project, "--model claude-sonnet-4-6");

    let main = model.request_with(PROMPT).unwrap_or_else(|| {
        panic!(
            "Claude sent no request with the prompt: {:#?}",
            model.requests()
        )
    });
    for number in 0..MANY {
        assert_eq!(
            occurrences(&main, &described(number)),
            1,
            "skill {number:02} lost its description: {main:#}"
        );
    }
}
