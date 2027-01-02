//! Exercises how TJ starts and stops clients with the repository's settings and the caller's
//! environment.

use std::{
    fs::{self, File},
    io::{BufRead as _, BufReader, Write as _},
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::Duration,
};

use diesel::connection::SimpleConnection as _;
use nix::sys::signal::Signal;
use serde_json::{Value, json};
use tj::{
    domain::{client::Client, session::Handle},
    sqlite::Store,
    worktree::LOCATION_VARIABLES,
};
use uuid::Uuid;

use super::{
    Reaper,
    claude::{ENDS_WITHIN, EXAMPLE, EXIT, MANIFEST, Rig, eventually, exit_within, git},
    copy_of_tj, limits, output_of_a_copy, scratch, signal, stand_in, state, stores,
};

/// What `tj` printed to standard output.
fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// What `tj` printed to standard error.
fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// `tj` with `arguments` in the rig's project, from a plain shell.
fn tj(rig: &Rig, arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
    scratch(&mut command, rig.root.path());
    command
        .args(arguments)
        .current_dir(&rig.project)
        .env("HOME", rig.path("home"))
        .output()
        .unwrap()
}

#[test]
fn a_client_never_inherits_the_variables_that_point_git_at_another_repository() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let another = rig.path("another-repository");
    let output = rig
        .command(&rig.project, None)
        .envs(LOCATION_VARIABLES.map(|variable| (variable, &another)))
        // What adjusts what Git reads isn't a location, and stays for the person who set it.
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(EXIT), "{}", stderr(&output));
    let inherited = fs::read_to_string(rig.path("git-env")).unwrap();
    let has = |name: &str| {
        inherited
            .lines()
            .any(|line| line.starts_with(&format!("{name}=")))
    };
    for variable in LOCATION_VARIABLES {
        assert!(!has(variable), "{variable} reached the client: {inherited}");
    }
    assert!(has("GIT_NO_REPLACE_OBJECTS"), "{inherited}");
    // The project's own selection was read, not another repository's.
    assert!(
        rig.arguments()
            .iter()
            .any(|argument| argument.contains("revisions/example")),
        "{:#?}",
        rig.arguments()
    );
}

#[test]
fn a_folder_whose_worktree_metadata_is_corrupt_refuses_the_start_rather_than_skip_its_rules() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let folder = rig.path("corrupt");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(".git"), "gitdir: missing/metadata\n").unwrap();
    rig.trust(&folder);

    let output = rig.claude(&folder, None);

    assert!(!output.status.success());
    let said = stderr(&output);
    assert!(said.contains("cannot identify the Git worktree"), "{said}");
    assert!(!rig.path("args").exists(), "Claude started");
}

impl Rig {
    /// Replace the rig's `gh` with one that records being asked, in the file this returns.
    pub(super) fn record_gh(&self) -> PathBuf {
        let asked = self.path("bin/gh.asked");
        fs::write(
            self.path("bin/gh"),
            "#!/bin/sh\ntouch \"$0.asked\"\nexit 1\n",
        )
        .unwrap();
        asked
    }

    /// The plugin copies TJ holds under the rig's state folder.
    fn plugin_copies(&self) -> Vec<PathBuf> {
        fs::read_dir(state(self.root.path()).join("revisions"))
            .map_or_default(|entries| entries.map(|entry| entry.unwrap().path()).collect())
    }
}

#[test]
fn a_folder_outside_git_starts_with_no_plugins_and_reads_nothing_from_github() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let folder = rig.path("plain");
    fs::create_dir(&folder).unwrap();
    // No pin is needed, so a GitHub TJ has never read doesn't stop the start.
    rig.github.state().down = true;
    let asked = rig.record_gh();

    let output = rig.claude(&folder, None);

    assert_eq!(output.status.code(), Some(EXIT), "{}", stderr(&output));
    let arguments = rig.arguments();
    assert!(
        !arguments
            .iter()
            .any(|argument| argument.contains("revisions/")),
        "{arguments:#?}"
    );
    assert_eq!(rig.plugin_copies(), Vec::<PathBuf>::new());
    assert!(!asked.exists(), "gh was asked for a token");
}

#[test]
fn codex_app_servers_keep_the_users_codex_settings_and_lose_only_the_session_markers() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    let another = rig.path("another-repository");

    let output = rig
        .codex_command(&rig.project)
        .env("CODEX_SQLITE_HOME", "/sqlite")
        .env("CODEX_CA_CERTIFICATE", "/ca.pem")
        .env("CODEX_THREAD_ID", Uuid::new_v4().to_string())
        .env("GIT_DIR", &another)
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", stderr(&output));
    let logged = fs::read_to_string(rig.path("app-server.env")).unwrap();
    let servers: Vec<&str> = logged
        .split("--\n")
        .filter(|server| !server.is_empty())
        .collect();
    assert!(!servers.is_empty(), "no app-server started");
    for server in servers {
        let has = |name: &str| server.lines().any(|line| line == name);
        assert!(has("CODEX_SQLITE_HOME"), "{server}");
        assert!(has("CODEX_CA_CERTIFICATE"), "{server}");
        assert!(!has("CODEX_THREAD_ID"), "{server}");
        assert!(!has("GIT_DIR"), "{server}");
    }
}

#[test]
fn a_command_line_too_long_for_codex_refuses_the_start_and_is_recorded_as_a_report() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    // One always-on skill longer than Linux's limit on one argument.
    let long = format!(
        "---\nname: rules\nmetadata:\n  always-on: true\n---\n{}\n",
        "x".repeat(200_000)
    );
    rig.github.publish(
        "example",
        EXAMPLE,
        &[
            (".claude-plugin/plugin.json", MANIFEST),
            ("skills/conventions/rules/SKILL.md", &long),
        ],
        &[],
    );

    let output = rig.codex_command(&rig.project).output().unwrap();

    assert!(!output.status.success());
    let said = stderr(&output);
    assert!(said.contains("mark fewer skills always-on"), "{said}");
    let reported = String::from_utf8(tj(&rig, &["report"]).stdout).unwrap();
    assert!(reported.contains("command   tj codex"), "{reported}");
    assert!(
        reported.contains("mark fewer skills always-on"),
        "{reported}"
    );
}

/// Have Codex trust `rig`'s project, where it loads the project's plugins only once trusted.
pub(super) fn trust_codex(rig: &Rig) {
    rig.trust(&rig.project);
    let codex = rig.path("codex");
    fs::create_dir_all(&codex).unwrap();
    fs::write(
        codex.join("config.toml"),
        format!(
            "[projects.'{}']\ntrust_level = \"trusted\"\n",
            fs::canonicalize(&rig.project).unwrap().display()
        ),
    )
    .unwrap();
}

/// Have the clone's personal layer select `notes@journal`, and Codex's cache hold it in
/// `1.0.0` and `1.0.0-rc1`, each with an always-on skill `pace` beside an ordinary `quiz`. When
/// `listed` names one of those folders, Codex's skill list holds its skills, as Codex loads them,
/// with `1.0.0-rc1`'s `pace` turned off and an always-on skill of another plugin, `other@journal`.
fn codex_notes(rig: &Rig, listed: Option<&str>) {
    rig.personal("notes@journal", &[]);
    let always_on =
        |text: &str| format!("---\nname: pace\nmetadata:\n  always-on: true\n---\n{text}\n");
    let write = |file: &Path, text: &str| {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    let entry = |file: &Path, plugin: &str, enabled: bool| {
        json!({
            "name": "pace", "description": "", "enabled": enabled, "path": file,
            "scope": "user", "pluginId": plugin,
        })
    };
    let cache = rig.path("codex/plugins/cache/journal");
    let mut skills = Vec::new();
    for version in ["1.0.0", "1.0.0-rc1"] {
        let skills_of = cache.join("notes").join(version).join("skills");
        let pace = skills_of.join("conventions/pace/SKILL.md");
        write(&pace, &always_on(&format!("the rule of {version}.")));
        let quiz = skills_of.join("tasks/quiz/SKILL.md");
        write(&quiz, "---\nname: quiz\n---\nnotes' quiz.\n");
        if let Some(listed) = listed {
            if listed == version {
                skills.push(entry(&pace, "notes@journal", true));
                skills.push(entry(&quiz, "notes@journal", true));
            } else {
                skills.push(entry(&pace, "notes@journal", false));
            }
        }
    }
    let other = cache.join("other/1.0.0/skills/pace/SKILL.md");
    write(&other, &always_on("other's rule."));
    if listed.is_some() {
        skills.push(entry(&other, "other@journal", true));
    }
    fs::write(
        rig.path("skills.json"),
        json!({"data": [{"cwd": rig.project, "errors": [], "skills": skills}]}).to_string(),
    )
    .unwrap();
}

#[test]
fn a_personal_plugin_from_another_marketplace_adds_the_always_on_skills_codex_loads() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    codex_notes(&rig, Some("1.0.0"));

    let output = rig.codex_command(&rig.project).output().unwrap();

    assert!(output.status.success(), "{}", stderr(&output));
    let arguments = rig.codex_arguments().join("\n");
    assert!(
        arguments.contains("<skill name=\"notes:pace\">\nthe rule of 1.0.0.\n</skill>"),
        "{arguments}"
    );
    for absent in ["1.0.0-rc1", "notes' quiz", "other's rule"] {
        assert!(!arguments.contains(absent), "{absent}: {arguments}");
    }
}

#[test]
fn two_skills_of_one_name_of_which_one_covers_steps_stop_the_start_in_both_clients() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    trust_codex(&rig);
    let install = rig.path("installs/notes");
    rig.personal("notes@journal", &[]);
    fs::write(
        rig.project.join(".git/tjentic/config.toml"),
        "plugins = [\"notes@journal\", \"notes@other\"]\n",
    )
    .unwrap();
    let pace = install.join("skills/conventions/pace/SKILL.md");
    fs::write(&pace, "---\nname: pace\n---\nnotes' pace.\n").unwrap();
    let quiz = install.join("skills/tasks/quiz/SKILL.md");
    fs::write(
        &quiz,
        "---\nname: quiz\nmetadata:\n  covers-files: docs/**\n---\nnotes' quiz.\n",
    )
    .unwrap();
    let other = rig.path("installs/other");
    let constant = other.join("skills/quiz/SKILL.md");
    fs::create_dir_all(constant.parent().unwrap()).unwrap();
    fs::write(
        &constant,
        "---\nname: quiz\nmetadata:\n  always-on: true\n---\nother's quiz.\n",
    )
    .unwrap();

    // Both cover steps, or one is always on, whichever comes first.
    let covers = (&install, &quiz);
    let always = (&other, &constant);
    for [journal, other] in [[covers, covers], [covers, always], [always, covers]] {
        let record = |install: &Path| json!([{"scope": "user", "installPath": install}]);
        let installs = json!({"notes@journal": record(journal.0), "notes@other": record(other.0)});
        fs::write(
            rig.path("claude/plugins/installed_plugins.json"),
            json!({"version": 2, "plugins": installs}).to_string(),
        )
        .unwrap();
        let skills =
            [("notes@journal", journal.1), ("notes@other", other.1)].map(|(plugin, file)| {
                json!({
                    "name": "quiz", "description": "", "enabled": true, "path": file,
                    "scope": "user", "pluginId": plugin,
                })
            });
        fs::write(
            rig.path("skills.json"),
            json!({"data": [{"cwd": rig.project, "errors": [], "skills": skills}]}).to_string(),
        )
        .unwrap();

        for mut client in [
            rig.command(&rig.project, None),
            rig.codex_command(&rig.project),
        ] {
            let output = client.output().unwrap();

            let errors = stderr(&output);
            assert!(!output.status.success(), "{skills:?} {errors}");
            assert!(
                errors.contains("two selected plugins named notes both have the skill quiz"),
                "{errors}"
            );
        }
    }
    assert!(!rig.path("args").exists(), "Claude started");
}

/// Codex was given neither the plugin `notes` nor a skill of its.
fn nothing_of_notes(rig: &Rig) {
    let arguments = rig.codex_arguments().join("\n");
    for absent in ["notes@", "notes:", "the rule of"] {
        assert!(!arguments.contains(absent), "{absent}: {arguments}");
    }
}

#[test]
fn a_personal_plugin_codex_does_not_load_adds_nothing() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    codex_notes(&rig, None);

    let output = rig.codex_command(&rig.project).output().unwrap();

    assert!(output.status.success(), "{}", stderr(&output));
    nothing_of_notes(&rig);
}

#[test]
fn a_personal_plugin_codex_does_not_load_refuses_nothing_whatever_its_cache_holds() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    codex_notes(&rig, None);
    let cache = rig.path("codex/plugins/cache/journal/notes");
    fs::remove_dir_all(&cache).unwrap();
    fs::write(&cache, "a file where the plugin's folder belongs").unwrap();

    let output = rig.codex_command(&rig.project).output().unwrap();

    assert!(output.status.success(), "{}", stderr(&output));
    nothing_of_notes(&rig);
}

#[test]
fn ctrl_c_ends_a_launch_that_waits_on_the_marketplace_without_waiting_for_it_or_reporting_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.github.state().stall = true;
    let mut launch = rig.command(&rig.project, None).spawn().unwrap();
    eventually("the launch never asked for the pins", || {
        rig.github.state().stalled > 0
    });

    signal(launch.id(), Signal::SIGINT);
    let ended = exit_within(&mut launch, ENDS_WITHIN);
    rig.github.state().stall = false;
    let _ = launch.kill();

    assert_eq!(ended.and_then(|status| status.code()), Some(143));
    assert!(!rig.path("args").exists(), "Claude started");
    // Ending is no failure to record.
    let reported = String::from_utf8(tj(&rig, &["report"]).stdout).unwrap();
    assert!(!reported.contains("hold the plugins"), "{reported}");
}

#[test]
fn ctrl_c_ends_a_launch_that_waits_on_the_trust_question() {
    let rig = Rig::untrusted();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    // A terminal for the question, which TJ asks only of one.
    let terminal = nix::pty::openpty(None, None).unwrap();
    let asked = rig.path("asked");
    let mut launch = rig
        .codex_command(&rig.project)
        .stdin(Stdio::from(terminal.slave))
        .stderr(File::create(&asked).unwrap())
        .spawn()
        .unwrap();
    eventually("the question never came", || {
        fs::read_to_string(&asked).is_ok_and(|text| text.contains("Do you trust"))
    });

    signal(launch.id(), Signal::SIGINT);
    let ended = exit_within(&mut launch, ENDS_WITHIN);
    let _ = launch.kill();
    drop(terminal.master);

    assert_eq!(ended.and_then(|status| status.code()), Some(143));
}

/// `command` run with a terminal as its standard input, on which the user types `typed`.
pub(super) fn on_terminal(command: &mut Command, typed: &str) -> Output {
    let terminal = nix::pty::openpty(None, None).unwrap();
    let mut keyboard = File::from(terminal.master);
    keyboard.write_all(typed.as_bytes()).unwrap();
    // The keyboard stays open until the command has ended.
    let output = output_of_a_copy(command.stdin(Stdio::from(terminal.slave)));
    drop(keyboard);
    output
}

/// `tj trust` with `folder`, if any, as from a plain shell in the rig's project.
fn trusting<'a>(rig: &Rig, folder: impl Into<Option<&'a Path>>) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
    scratch(&mut command, rig.root.path());
    command
        .arg("trust")
        .args(folder.into())
        .current_dir(&rig.project)
        .env("HOME", rig.path("home"));
    command
}

#[test]
fn an_untrusted_repository_starts_no_client_and_no_git_command_runs_in_it() {
    let rig = Rig::untrusted();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    let git = rig.path("bin/git");
    fs::write(
        &git,
        "#!/bin/sh\nprintf '%s %s\\n' \"$PWD\" \"$*\" >> \"$0.asked\"\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();
    // Codex's own record, which Codex can write without asking, doesn't count.
    fs::create_dir_all(rig.path("codex")).unwrap();
    let project = fs::canonicalize(&rig.project).unwrap();
    fs::write(
        rig.path("codex/config.toml"),
        format!(
            "[projects.'{}']\ntrust_level = \"trusted\"\n",
            project.display()
        ),
    )
    .unwrap();

    for mut start in [
        rig.command(&rig.project, None),
        rig.codex_command(&rig.project),
    ] {
        let output = start.output().unwrap();

        assert!(!output.status.success());
        let said = stderr(&output);
        assert!(said.contains("you haven't trusted"), "{said}");
        assert!(said.contains("tj trust "), "{said}");
    }

    assert!(!rig.path("args").exists(), "Claude started");
    assert!(!rig.path("app-server.env").exists(), "Codex started");
    let asked = fs::read_to_string(rig.path("bin/git.asked")).unwrap_or_default();
    let project = rig.project.to_str().unwrap();
    assert!(!asked.contains(project), "Git ran in the project: {asked}");
}

#[test]
fn one_yes_starts_every_client_and_a_no_takes_it_back() {
    let rig = Rig::untrusted();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();

    let refused = on_terminal(&mut rig.command(&rig.project, None), "n\n");
    assert!(!refused.status.success());
    assert!(stderr(&refused).contains("Do you trust"));
    assert!(!rig.path("args").exists(), "Claude started");

    let started = on_terminal(&mut rig.command(&rig.project, None), "y\n");
    assert_eq!(started.status.code(), Some(EXIT), "{}", stderr(&started));
    // Neither client is asked about it again.
    let codex = rig.codex_command(&rig.project).output().unwrap();
    assert!(codex.status.success(), "{}", stderr(&codex));

    let forgotten = on_terminal(&mut trusting(&rig, rig.project.as_path()), "n\n");
    assert!(forgotten.status.success(), "{}", stderr(&forgotten));
    let codex = rig.codex_command(&rig.project).output().unwrap();
    assert!(stderr(&codex).contains("you haven't trusted"));

    let trusted = on_terminal(&mut trusting(&rig, rig.project.as_path()), "y\n");
    assert!(trusted.status.success(), "{}", stderr(&trusted));
    let codex = rig.codex_command(&rig.project).output().unwrap();
    assert!(codex.status.success(), "{}", stderr(&codex));
}

/// What `tj trust` prints when the user types `typed`.
fn answered(rig: &Rig, folder: Option<&Path>, typed: &str) -> String {
    let output = on_terminal(&mut trusting(rig, folder), typed);
    assert!(output.status.success(), "{}", stderr(&output));
    stdout(&output)
}

#[test]
fn one_yes_for_every_project_or_a_folder_starts_every_client_in_one_added_later() {
    for whole in [true, false] {
        let rig = Rig::untrusted();
        let _reaper = Reaper(rig.root.path());
        rig.with_codex();
        let root = fs::canonicalize(rig.root.path()).unwrap();
        let projects = root.join("projects");
        fs::create_dir(&projects).unwrap();
        let folder = (!whole).then_some(projects.as_path());
        let subject = if whole {
            "every project on this computer".to_owned()
        } else {
            format!("everything in {}", projects.display())
        };

        let trusted = on_terminal(&mut trusting(&rig, folder), "y\n");
        assert!(trusted.status.success(), "{}", stderr(&trusted));
        assert!(stderr(&trusted).contains(&format!("Do you trust {subject}?")));
        assert_eq!(stdout(&trusted), format!("You trust {subject}.\n"));

        let later = projects.join("later");
        git(
            &projects,
            &["clone", "-q", rig.project.to_str().unwrap(), "later"],
        );
        for mut start in [rig.command(&later, None), rig.codex_command(&later)] {
            let said = stderr(&start.output().unwrap());
            assert!(!said.contains("you haven't trusted"), "{said}");
        }
        assert!(rig.path("args").exists(), "Claude didn't start");
        let outside = stderr(&rig.codex_command(&rig.project).output().unwrap());
        assert_eq!(outside.contains("you haven't trusted"), !whole, "{outside}");

        let covered = on_terminal(&mut trusting(&rig, later.as_path()), "n\n");
        assert_eq!(stderr(&covered), "", "a question whose no changes nothing");
        let said = stdout(&covered);
        let covers = format!("Your yes for {subject} covers {}", later.display());
        assert!(said.contains(&covers), "{said}");

        let said = answered(&rig, folder, "n\n");
        assert!(
            said.contains(&format!("You have no yes for {subject} now")),
            "{said}"
        );
        let refused = stderr(&rig.codex_command(&later).output().unwrap());
        assert!(
            refused.contains("every project on this computer: tj trust"),
            "{refused}"
        );
    }
}

#[test]
fn each_yes_is_taken_back_by_its_own_command_and_names_what_stays() {
    let rig = Rig::untrusted();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    let project = fs::canonicalize(&rig.project).unwrap();
    // The project's own yes comes from a start, the others from `tj trust`.
    let started = on_terminal(&mut rig.command(&rig.project, None), "y\n");
    assert_eq!(started.status.code(), Some(EXIT), "{}", stderr(&started));
    answered(&rig, None, "y\n");

    let said = answered(&rig, None, "n\n");
    assert!(
        said.contains(&format!("\n- {}\n", project.display())),
        "{said}"
    );

    answered(&rig, None, "y\n");
    let said = answered(&rig, Some(&project), "n\n");
    assert!(
        said.contains(&format!("You already said yes to {}.", project.display())),
        "{said}"
    );
    assert!(
        said.contains("still cover it")
            && said.contains("- every project on this computer: tj trust\n"),
        "{said}"
    );
    let said = answered(&rig, None, "n\n");
    assert!(!said.contains("You still trust these"), "{said}");
    let refused = stderr(&rig.codex_command(&rig.project).output().unwrap());
    assert!(refused.contains("you haven't trusted"), "{refused}");
}

#[test]
fn tj_trust_says_first_that_no_takes_back_the_yes_a_folder_has() {
    let rig = Rig::untrusted();
    let _reaper = Reaper(rig.root.path());
    let project = fs::canonicalize(&rig.project).unwrap();
    let warning = format!(
        "You already said yes to {}. \"No\" here takes that back.\n",
        project.display()
    );
    assert!(!answered(&rig, Some(&project), "n\n").contains(&warning));
    let started = on_terminal(&mut rig.command(&rig.project, None), "y\n");
    assert_eq!(started.status.code(), Some(EXIT), "{}", stderr(&started));

    let said = answered(&rig, Some(&project), "n\n");

    assert!(said.starts_with(&warning), "{said}");
}

#[test]
fn tj_trust_names_the_repository_of_a_worktree_until_that_is_trusted() {
    let rig = Rig::untrusted();
    let project = fs::canonicalize(&rig.project).unwrap();
    let linked = fs::canonicalize(rig.root.path()).unwrap().join("linked");
    git(
        &project,
        &["worktree", "add", "-q", linked.to_str().unwrap()],
    );
    let advice = format!(
        "{} is a worktree of {}. To trust that repository with all its worktrees instead, run in \
         a terminal: tj trust {}\n",
        linked.display(),
        project.display(),
        project.display()
    );

    // A yes for the worktree's folder leaves the others without one.
    for typed in ["y\n", "n\n"] {
        let said = answered(&rig, Some(&linked), typed);
        assert!(said.starts_with(&advice), "{said}");
    }
    let said = answered(&rig, Some(&project), "y\n");
    assert!(!said.contains("is a worktree of"), "{said}");
    let said = answered(&rig, Some(&linked), "n\n");
    assert!(!said.contains("is a worktree of"), "{said}");
}

#[test]
fn tj_trust_has_no_option_for_everything() {
    let rig = Rig::untrusted();

    let refused = on_terminal(trusting(&rig, None).arg("--all"), "y\n");

    assert!(!refused.status.success());
    let said = stderr(&refused);
    assert!(said.contains("unexpected argument '--all'"), "{said}");
    assert!(!state(rig.root.path()).join("trust.json").exists());
}

#[test]
fn an_agent_with_a_terminal_cannot_trust_a_folder_by_starting_a_client() {
    let rig = Rig::untrusted();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    let session = Uuid::new_v4().to_string();
    for (name, value) in [
        ("CLAUDECODE", "1"),
        ("CODEX_THREAD_ID", session.as_str()),
        ("T3CODE_THREAD_ID", "thread"),
    ] {
        for mut start in [
            rig.command(&rig.project, None),
            rig.codex_command(&rig.project),
        ] {
            let refused = on_terminal(start.env(name, value), "y\n");

            assert!(!refused.status.success(), "{name}");
            let said = stderr(&refused);
            assert!(said.contains("you haven't trusted"), "{name}: {said}");
            assert!(!said.contains("Do you trust"), "{name}: {said}");
        }
    }
    assert!(!state(rig.root.path()).join("trust.json").exists());
}

#[test]
fn a_program_cannot_speak_for_another_process_s_relay() {
    let rig = Rig::new();
    let request = json!({
        "agent":"codex", "pid":std::os::unix::process::parent_id(),
        "launch":Uuid::new_v4(), "action":"Close"
    });
    let file = rig.path("request");
    fs::write(&file, request.to_string()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
    let refused = scratch(&mut command, rig.root.path())
        .args(["relay", "--protocol", "7"])
        .stdin(File::open(file).unwrap())
        .output()
        .unwrap();

    assert!(!refused.status.success());
    let said = stderr(&refused);
    assert!(said.contains("only the relay"), "{said}");
}

#[test]
fn tj_trust_takes_no_answer_from_an_agent_or_without_a_terminal() {
    let rig = Rig::untrusted();
    let session = Uuid::new_v4().to_string();
    for folder in [None, Some(rig.project.as_path())] {
        let mut inside = trusting(&rig, folder);
        inside
            .env("CLAUDECODE", "1")
            .env("CLAUDE_CODE_SESSION_ID", &session);

        let from_an_agent = on_terminal(&mut inside, "y\n");
        let without_a_terminal = trusting(&rig, folder)
            .stdin(Stdio::null())
            .output()
            .unwrap();

        for (refused, why) in [
            (from_an_agent, "not an agent"),
            (without_a_terminal, "asks on a terminal"),
        ] {
            assert!(!refused.status.success());
            assert!(stderr(&refused).contains(why), "{}", stderr(&refused));
        }
    }
    assert!(!state(rig.root.path()).join("trust.json").exists());
}

#[test]
fn a_task_or_next_action_that_is_blank_is_refused_before_anything_is_offered() {
    let rig = Rig::new();
    let sender = Uuid::new_v4().to_string();
    let lane = [
        "--title",
        "A task",
        "--lane",
        "L4",
        "--reason",
        "Ordinary work",
    ];
    for arguments in [
        vec!["  "],
        vec!["  ", "--next", "Review"],
        vec!["Task", "--next", "  "],
        vec!["Task", "--next", ""],
    ] {
        let output = rig.handoff(&sender, &[arguments.as_slice(), &lane].concat());

        assert!(!output.status.success(), "{arguments:?}");
        let said = stderr(&output);
        assert!(said.contains("blank"), "{arguments:?}: {said}");
        assert!(
            !rig.path("kitten-args").exists(),
            "{arguments:?} opened a tab"
        );
    }
}

#[test]
fn every_command_runs_while_an_older_build_holds_its_store() {
    type Run = fn(&Rig) -> Output;
    let commands: [(&str, Run); 8] = [
        ("claude", |rig| rig.claude(&rig.project, None)),
        ("ensure", |rig| tj(rig, &["ensure"])),
        ("sessions", |rig| tj(rig, &["sessions", "items"])),
        ("report", |rig| tj(rig, &["report"])),
        ("selection", |rig| {
            tj(
                rig,
                &["selection", "--github-api", rig.github.api().as_str()],
            )
        }),
        ("handoff", |rig| {
            rig.handoff(
                &Uuid::new_v4().to_string(),
                &[
                    "Task",
                    "--title",
                    "A task",
                    "--lane",
                    "L4",
                    "--reason",
                    "Ordinary work",
                ],
            )
        }),
        ("register", |rig| {
            forge(rig, "https://github.com/paper/widget/pull/17");
            register(rig, &Uuid::new_v4().to_string(), "Task")
        }),
        // It waits for a notice, so it is ended once it has updated the store.
        ("watch", |rig| {
            let mut watch = Command::new(env!("CARGO_BIN_EXE_tj"));
            scratch(&mut watch, rig.root.path());
            let mut watch = watch
                .args(["watch", "--host", "claude", "--once", "--thread"])
                .arg(Uuid::new_v4().to_string())
                .current_dir(&rig.project)
                .env("HOME", rig.path("home"))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            eventually("the watch never updated the store", || {
                stores::is_sealed(&state(rig.root.path()))
            });
            watch.kill().unwrap();
            watch.wait_with_output().unwrap()
        }),
    ];
    for (name, run) in commands {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        let state = state(rig.root.path());
        let _open = stores::Older::december_5(&state);

        let output = run(&rig);

        assert!(
            matches!(name, "watch")
                || output.status.code() == Some(if name == "claude" { EXIT } else { 0 }),
            "{name}: {}",
            stderr(&output)
        );
        assert!(stores::is_sealed(&state), "{name}: {}", stderr(&output));
    }
}

#[test]
fn the_command_that_updates_the_store_replaces_the_old_runtime_and_waits_are_still_polled() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let state = state(rig.root.path());
    fs::create_dir(rig.path("installed")).unwrap();
    let program = rig.path("installed/tj");
    copy_of_tj(&program);
    forge(&rig, "https://github.com/paper/widget/pull/17");
    let thread = Uuid::new_v4().to_string();
    let registered = output_of_a_copy(&mut registration(&rig, &program, &thread, "Task", 7));
    assert!(registered.status.success(), "{}", stderr(&registered));
    let started = || -> Vec<u32> {
        fs::read_to_string(state.join("store-runtime.log"))
            .unwrap()
            .lines()
            .filter_map(|line| line.strip_prefix("runtime ")?.split_once(" started on "))
            .map(|(process, _)| process.parse().unwrap())
            .collect()
    };
    let [old] = started().try_into().unwrap();

    // `tj` updates itself, to a build whose store has another name.
    stores::outdate(&state);
    let next = rig.path("installed/tj.next");
    copy_of_tj(&next);
    fs::rename(next, &program).unwrap();
    merge(&rig);
    let mut items = items_with_the_forge(&rig, &program);
    let updated = output_of_a_copy(&mut items);

    assert!(updated.status.success(), "{}", stderr(&updated));
    assert!(stores::is_sealed(&state));
    eventually("the old runtime stayed", || !runs(old));
    assert_eq!(started().len(), 2, "one runtime took over");
    eventually("the merge was never seen", || {
        Store::open(&state).unwrap().waits().unwrap().is_empty()
    });
}

/// `tj sessions items`, as the program `tj`, with the `gh` stand-in on the `PATH` it gives a runtime
/// it starts.
fn items_with_the_forge(rig: &Rig, tj: &Path) -> Command {
    let mut command = Command::new(tj);
    scratch(&mut command, rig.root.path());
    let path = std::env::join_paths(
        std::iter::once(rig.path("bin"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    command
        .args(["sessions", "items"])
        .env("PATH", path)
        .env("HOME", rig.path("home"));
    command
}

/// The runtimes that logged a start in the state folder `state`.
fn started(state: &Path) -> usize {
    fs::read_to_string(state.join("store-runtime.log"))
        .unwrap_or_default()
        .matches(" started on ")
        .count()
}

/// Another install's `tj`, as `tests/it/fixtures/older_runtime.rs` plays it in `role`, once it is
/// ready.
fn older_install(rig: &Rig, role: &str, socket: &str) -> Child {
    let fixture = rig.path(&format!("older-{role}"));
    stand_in("older_runtime", &fixture);
    let mut child = Command::new(fixture)
        .arg(role)
        .arg(socket)
        .current_dir(state(rig.root.path()))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    BufReader::new(child.stdout.as_mut().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert!(
        !ready.is_empty(),
        "the other install's {role} never started"
    );
    child
}

#[test]
fn another_install_s_runtime_on_the_replaced_store_is_ended_and_its_session_is_not() {
    ends_another_install_s_runtime(|state| {
        stores::outdate(state);
        // The `tj` that updated the store stopped before it reached the runtime.
        drop(Store::open(state).unwrap());
    });
}

#[test]
fn another_install_s_runtime_is_ended_though_no_store_was_replaced() {
    ends_another_install_s_runtime(|_| {});
}

/// Another install's runtime answers once `store` has made this build's store what it is to be:
/// `tj claude` ends it and starts one that polls the waits, and that install's session stays.
fn ends_another_install_s_runtime(store: impl FnOnce(&Path)) {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let state = state(rig.root.path());
    forge(&rig, "https://github.com/paper/widget/pull/17");
    let registered = register(&rig, &Uuid::new_v4().to_string(), "Task");
    assert!(registered.status.success(), "{}", stderr(&registered));
    let log = fs::read_to_string(state.join("store-runtime.log")).unwrap();
    let (_, socket) = log
        .lines()
        .next()
        .unwrap()
        .split_once(" started on ")
        .unwrap();
    drop(Reaper(rig.root.path()));
    store(&state);
    let mut runtime = older_install(&rig, "runtime", socket);
    let mut session = older_install(&rig, "session", socket);
    merge(&rig);

    let launched = rig.claude(&rig.project, None);

    let log = fs::read_to_string(state.join("store-runtime.log")).unwrap();
    assert_eq!(
        launched.status.code(),
        Some(EXIT),
        "{}\n{log}",
        stderr(&launched)
    );
    assert!(runtime.try_wait().unwrap().is_some());
    assert!(session.try_wait().unwrap().is_none());
    eventually("the merge was never seen", || {
        Store::open(&state).unwrap().waits().unwrap().is_empty()
    });
    session.kill().unwrap();
    session.wait().unwrap();
}

#[test]
fn an_update_with_no_runtime_running_starts_one() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let state = state(rig.root.path());
    let _open = stores::Older::december_5(&state);

    let updated = tj(&rig, &["sessions", "items"]);

    assert!(updated.status.success(), "{}", stderr(&updated));
    assert_eq!(started(&state), 1);
}

#[test]
fn a_command_starts_the_runtime_that_an_update_cut_short_left_waits_without() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let state = state(rig.root.path());
    forge(&rig, "https://github.com/paper/widget/pull/17");
    let registered = register(&rig, &Uuid::new_v4().to_string(), "Task");
    assert!(registered.status.success(), "{}", stderr(&registered));
    let log = fs::read_to_string(state.join("store-runtime.log")).unwrap();
    let (_, socket) = log
        .lines()
        .next()
        .unwrap()
        .split_once(" started on ")
        .unwrap();
    // The old runtime left as it read the seal, and the `tj` that wrote it was stopped.
    drop(Reaper(rig.root.path()));
    fs::remove_file(socket).unwrap();
    merge(&rig);

    let listed = items_with_the_forge(&rig, Path::new(env!("CARGO_BIN_EXE_tj")))
        .output()
        .unwrap();

    assert!(listed.status.success(), "{}", stderr(&listed));
    eventually("the merge was never seen", || {
        Store::open(&state).unwrap().waits().unwrap().is_empty()
    });
}

#[test]
fn a_runtime_on_this_build_s_store_stays_though_the_clock_was_set_back() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let state = state(rig.root.path());
    let _open = stores::Older::december_5(&state);
    let updated = tj(&rig, &["sessions", "items"]);
    assert!(updated.status.success(), "{}", stderr(&updated));
    super::open(&state.join(stores::FIRST))
        .batch_execute(
            "UPDATE __diesel_schema_migrations SET run_on = '2099-01-01 00:00:00.000' \
             WHERE version LIKE 'moved to %'",
        )
        .unwrap();

    let listed = tj(&rig, &["sessions", "items"]);

    assert!(listed.status.success(), "{}", stderr(&listed));
    assert_eq!(started(&state), 1);
}

#[test]
fn a_command_that_needs_nothing_of_the_runtime_has_it_read_no_wait() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    forge(&rig, "https://github.com/paper/widget/pull/17");
    fs::rename(rig.path("bin/gh"), rig.path("bin/gh-answers")).unwrap();
    fs::write(
        rig.path("bin/gh"),
        "#!/bin/sh\necho >> \"${0%/*}/reads\"\nexec \"${0%/*}/gh-answers\" \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(rig.path("bin/gh"), fs::Permissions::from_mode(0o755)).unwrap();
    let reads = || fs::read(rig.path("bin/reads")).map_or(0, |lines| lines.len());
    let registered = register(&rig, &Uuid::new_v4().to_string(), "Task");
    assert!(registered.status.success(), "{}", stderr(&registered));
    // `register`'s own, then the runtime's first round.
    eventually("the runtime never polled", || reads() >= 2);
    thread::sleep(Duration::from_secs(1));
    let before = reads();

    for _ in 0..4 {
        let listed = tj(&rig, &["sessions", "items"]);
        assert!(listed.status.success(), "{}", stderr(&listed));
        // Long enough for a round the command asked for.
        thread::sleep(Duration::from_millis(700));
    }

    // One round of the runtime's own, 15 seconds after its first, may fall in between.
    let more = reads() - before;
    assert!(more <= 1, "{more} reads for 4 commands");
}

/// Whether `process` runs, rather than having ended.
fn runs(process: u32) -> bool {
    let state = Command::new("ps")
        .args(["-o", "stat=", "-p", &process.to_string()])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&state.stdout);
    !state.trim().is_empty() && !state.trim_start().starts_with('Z')
}

/// Have the `gh` stand-in answer that the pull request [`forge`] made is merged.
fn merge(rig: &Rig) {
    let file = rig.path("bin/forge.json");
    let mut answer: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let pull = answer
        .pointer_mut("/data/repository/issue/closedByPullRequestsReferences/nodes/0")
        .unwrap();
    pull["state"] = json!("MERGED");
    pull["mergeCommit"] = json!({"oid": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"});
    fs::write(file, answer.to_string()).unwrap();
}

#[test]
fn a_watch_of_this_build_prints_why_it_ends_once_its_store_is_replaced() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let state = state(rig.root.path());
    let mut watch = Command::new(env!("CARGO_BIN_EXE_tj"));
    scratch(&mut watch, rig.root.path());
    let watch = watch
        .args(["watch", "--host", "claude", "--thread"])
        .arg(Uuid::new_v4().to_string())
        .current_dir(&rig.project)
        .env("HOME", rig.path("home"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    eventually("the watch never listened", || {
        fs::read_dir(&state).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| entry.file_name().to_string_lossy().starts_with("watch-"))
        })
    });

    stores::outdate(&state);
    let updated = tj(&rig, &["sessions", "items"]);

    assert!(updated.status.success(), "{}", stderr(&updated));
    let ended = watch.wait_with_output().unwrap();
    let message =
        "tj was updated: restart this session with tj recover, or update this tj if it is older";
    assert_eq!(
        String::from_utf8(ended.stdout.clone()).unwrap().trim(),
        message
    );
    assert!(!ended.status.success());
    assert!(stderr(&ended).contains(message), "{}", stderr(&ended));
}

/// A repository for a wait to be registered in: the rig's project, whose issue is closed by a
/// pull request at its head, as the `gh` stand-in answers.
pub(super) fn forge(rig: &Rig, issue_closed_by: &str) {
    stand_in("gh", &rig.path("bin/gh"));
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&rig.project)
        .output()
        .unwrap();
    let head = String::from_utf8(head.stdout).unwrap().trim().to_owned();
    let links = json!({"totalCount": 1, "nodes": [{
        "url": issue_closed_by, "headRefOid": head, "state": "OPEN", "mergeCommit": null
    }]});
    fs::write(
        rig.path("bin/forge.json"),
        json!({"data": {"repository": {"issue": {"closedByPullRequestsReferences": links}}}})
            .to_string(),
    )
    .unwrap();
}

/// `tj register` for the Codex thread `thread`, on the item `item`.
pub(super) fn register(rig: &Rig, thread: &str, item: &str) -> Output {
    register_issue(rig, thread, item, 7)
}

/// As [`register`], for the issue `number`.
fn register_issue(rig: &Rig, thread: &str, item: &str, number: u32) -> Output {
    registration(
        rig,
        Path::new(env!("CARGO_BIN_EXE_tj")),
        thread,
        item,
        number,
    )
    .output()
    .unwrap()
}

/// `tj register`, as the program `tj`, for the issue `number`.
fn registration(rig: &Rig, tj: &Path, thread: &str, item: &str, number: u32) -> Command {
    let mut command = Command::new(tj);
    scratch(&mut command, rig.root.path());
    let path = std::env::join_paths(
        std::iter::once(rig.path("bin"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    command
        .args([
            "register", "--host", "codex", "--thread", thread, "--item", item,
        ])
        .arg("--issue")
        .arg(format!("https://github.com/paper/widget/issues/{number}"))
        .current_dir(&rig.project)
        .env("PATH", path)
        .env("HOME", rig.path("home"));
    command
}

/// The launch that opens the handoff's recipient in the tests below.
const LAUNCH: &str = "019a0000-0000-7000-8000-0000000000aa";

/// A Codex session in `rig` hands the item `item` off, and the transfer's ID.
fn offer(rig: &Rig, item: &str) -> String {
    let sender = Uuid::new_v4().to_string();
    let offered = rig.handoff_as(
        &[("CODEX_THREAD_ID", &sender)],
        &[
            item,
            "--title",
            "Parser review",
            "--lane",
            "L4",
            "--reason",
            "Ordinary review",
        ],
    );
    assert!(offered.status.success(), "{}", stderr(&offered));
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    receipt["transfer"].as_str().unwrap().to_owned()
}

/// The claim a launch holds on `transfer` while its recipient opens, and the record in which it
/// says it is the process `holder` and started Codex in the rig's project. The record outlives
/// the claim when dropping the claim's file is all that is done.
fn claim(rig: &Rig, transfer: &str, holder: u32) -> File {
    let folder = state(rig.root.path()).join("transfers");
    fs::create_dir_all(&folder).unwrap();
    let claim = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(folder.join(format!("{transfer}.lock")))
        .unwrap();
    claim.lock().unwrap();
    fs::write(
        folder.join(format!("{transfer}.holder")),
        format!("{holder} {LAUNCH} 0 {}", rig.project.display()),
    )
    .unwrap();
    claim
}

/// A thread of the launch, as the Codex stand-in lists it.
struct Listed<'a> {
    id: &'a str,
    created_at: i64,
    /// The thread it is a copy of, which Codex says only in the copy's rollout.
    original: Option<&'a str>,
    /// The thread whose subagent it is.
    parent: Option<&'a str>,
}

impl<'a> Listed<'a> {
    /// A main thread.
    fn main(id: &'a str, created_at: i64) -> Self {
        Self {
            id,
            created_at,
            original: None,
            parent: None,
        }
    }

    /// A fork of `parent`.
    fn fork(id: &'a str, created_at: i64, parent: &'a str) -> Self {
        Self {
            original: Some(parent),
            ..Self::main(id, created_at)
        }
    }

    /// A subagent of `parent`.
    fn subagent(id: &'a str, created_at: i64, parent: &'a str) -> Self {
        Self {
            parent: Some(parent),
            ..Self::main(id, created_at)
        }
    }
}

/// Make the Codex stand-in list `threads` of the launch, newest first.
fn list_threads(rig: &Rig, threads: &[Listed]) {
    let listed: Vec<Value> = threads
        .iter()
        .map(|thread| {
            let rollout = rig.path(&format!("rollout-{}.jsonl", thread.id));
            let lines = [
                json!({"type": "session_meta", "payload": {
                    "id": thread.id, "forked_from_id": thread.original,
                }}),
                json!({"type": "response_item", "payload": {
                    "type": "message", "role": "developer",
                    "content": [{"type": "input_text", "text": format!("TJ managed launch {LAUNCH}")}],
                }}),
            ];
            fs::write(&rollout, lines.map(|line| format!("{line}\n")).concat()).unwrap();
            let mut listed = json!({
                "id": thread.id,
                "createdAt": thread.created_at,
                "cwd": rig.project,
                "path": rollout,
            });
            if let Some(parent) = thread.parent {
                listed["parentThreadId"] = json!(parent);
            }
            listed
        })
        .collect();
    fs::write(rig.path("list.json"), json!({"data": listed}).to_string()).unwrap();
}

#[test]
fn a_codex_recipient_opening_takes_its_handed_off_item_so_it_can_watch_its_pull_request() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    forge(&rig, "https://github.com/paper/widget/pull/17");
    let recipient = Uuid::new_v4().to_string();
    let item = "Review the parser change";
    let transfer = offer(&rig, item);

    // No recipient is opening: the thread is anyone's, so the item stays the sender's.
    let refused = register(&rig, &recipient, item);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("different owner"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(rig.status(item)["transfers"][0]["state"], "offered");

    // Another session registering meanwhile isn't that launch's: nothing of it runs under the
    // process that holds the claim.
    let mut another = Command::new("sleep").arg("600").spawn().unwrap();
    let held = claim(&rig, &transfer, another.id());
    list_threads(&rig, &[Listed::main(&recipient, 100)]);
    let intruder = register(&rig, &recipient, item);
    another.kill().unwrap();
    another.wait().unwrap();
    drop(held);
    assert!(!intruder.status.success());
    assert_eq!(rig.status(item)["transfers"][0]["state"], "offered");

    // The launch's Codex runs under it, as `tj mcp` does, and this is its first conversation.
    let held = claim(&rig, &transfer, std::process::id());
    let registered = register(&rig, &recipient, item);
    drop(held);

    assert!(registered.status.success(), "{}", stderr(&registered));
    let status = rig.status(item);
    assert_eq!(status["owner"], recipient.as_str());
    assert_eq!(status["transfers"][0]["state"], "accepted");
    assert_eq!(status["transfers"][0]["recipient"], recipient.as_str());
}

#[test]
fn a_codex_recipient_of_a_claude_session_s_handoff_takes_its_item_too() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    trust_codex(&rig);
    forge(&rig, "https://github.com/paper/widget/pull/17");
    limits::claude_at_limit(&rig, &["Fable"]);
    let recipient = Uuid::new_v4().to_string();
    let item = "Design the parser";
    let asked = [item, "--title=Parser", "--lane=L1", "--reason=Critical"];
    let sender = Uuid::new_v4().to_string();
    let offered = rig.handoff(&sender, &asked);
    assert!(offered.status.success(), "{}", stderr(&offered));
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    assert_eq!(receipt["lane"]["client"], "codex");
    list_threads(&rig, &[Listed::main(&recipient, 100)]);

    let transfer = receipt["transfer"].as_str().unwrap();
    let held = claim(&rig, transfer, std::process::id());
    let registered = register(&rig, &recipient, item);
    drop(held);

    assert!(registered.status.success(), "{}", stderr(&registered));
    let status = rig.status(item);
    assert_eq!(status["owner"], recipient.as_str());
    assert_eq!(status["client"], "codex");
    // The sender is told whose it is now, not that it is another client's.
    let again = rig.handoff(&sender, &asked);
    assert!(!again.status.success());
    let owned = format!("session {recipient} owns {item}");
    assert!(stderr(&again).contains(&owned), "{}", stderr(&again));
}

#[test]
fn each_item_of_a_handoff_of_several_waits_for_its_own_pull_request() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    forge(&rig, "https://github.com/paper/widget/pull/17");
    let recipient = Uuid::new_v4().to_string();
    let issues = [7, 8].map(|n| format!("https://github.com/paper/widget/issues/{n}"));
    let item = issues.join(" ");
    let transfer = offer(&rig, &item);
    list_threads(&rig, &[Listed::main(&recipient, 100)]);

    let held = claim(&rig, &transfer, std::process::id());
    for number in [7, 8] {
        let registered = register_issue(&rig, &recipient, &item, number);
        assert!(registered.status.success(), "{}", stderr(&registered));
    }
    drop(held);
    // Neither another session nor another issue gets in by the name of them all.
    let other = register_issue(&rig, &Uuid::new_v4().to_string(), &item, 7);
    assert!(!other.status.success());
    assert!(
        stderr(&other).contains("belongs to a different owner"),
        "{}",
        stderr(&other)
    );
    let ninth = register_issue(&rig, &recipient, &item, 9);
    assert!(
        stderr(&ninth).contains("is not one of the items"),
        "{}",
        stderr(&ninth)
    );

    assert_eq!(rig.status(&item)["owner"], recipient.as_str());
    let mut store = tj::sqlite::Store::open(&state(rig.root.path())).unwrap();
    let mut waits: Vec<String> = store
        .waits()
        .unwrap()
        .iter()
        .map(|wait| wait.issue().as_str().to_owned())
        .collect();
    waits.sort();
    assert_eq!(waits, issues);
}

#[test]
fn the_last_session_to_wait_for_an_issue_owns_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    forge(&rig, "https://github.com/paper/widget/pull/17");
    let mut store = tj::sqlite::Store::open(&state(rig.root.path())).unwrap();
    let handle = |thread: &str| Handle::new(Client::Codex, thread.parse().unwrap());
    let owner = |store: &mut tj::sqlite::Store| {
        let items = store.items().unwrap();
        assert_eq!(items.len(), 1);
        items[0].owner().unwrap()
    };
    let [first, second] = [(); 2].map(|()| Uuid::new_v4().to_string());

    let registered = register(&rig, &first, "parser");
    assert!(registered.status.success(), "{}", stderr(&registered));
    assert_eq!(owner(&mut store), handle(&first));

    // Another session takes the issue up under a name of its own.
    let registered = register(&rig, &second, "parser again");
    assert!(registered.status.success(), "{}", stderr(&registered));
    assert_eq!(owner(&mut store), handle(&second));
}

#[test]
fn only_the_first_conversation_of_a_recipient_s_codex_takes_the_item() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    forge(&rig, "https://github.com/paper/widget/pull/17");
    let item = "Review the parser change";
    let transfer = offer(&rig, item);
    let first = Uuid::new_v4().to_string();
    let later = Uuid::new_v4().to_string();
    let subagent = Uuid::new_v4().to_string();
    let fork = Uuid::new_v4().to_string();
    list_threads(
        &rig,
        &[
            Listed::fork(&fork, 400, &first),
            Listed::subagent(&subagent, 300, &first),
            // Started with `/new`, after the first, by the same launch.
            Listed::main(&later, 200),
            Listed::main(&first, 100),
        ],
    );

    let held = claim(&rig, &transfer, std::process::id());
    for thread in [&subagent, &fork, &later] {
        let refused = register(&rig, thread, item);
        assert!(!refused.status.success(), "{thread} took the item");
        assert!(
            stderr(&refused).contains("different owner"),
            "{thread}: {}",
            stderr(&refused)
        );
        assert_eq!(rig.status(item)["transfers"][0]["state"], "offered");
    }
    let registered = register(&rig, &first, item);
    drop(held);

    assert!(registered.status.success(), "{}", stderr(&registered));
    assert_eq!(rig.status(item)["owner"], first.as_str());
}

#[test]
fn a_claim_whose_lock_is_gone_gives_its_launch_s_codex_no_item() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    forge(&rig, "https://github.com/paper/widget/pull/17");
    let item = "Review the parser change";
    let transfer = offer(&rig, item);
    let first = Uuid::new_v4().to_string();
    list_threads(&rig, &[Listed::main(&first, 100)]);

    // The launch is gone but its record stays, and this process, standing in for the launch,
    // still has the registering process running under it.
    drop(claim(&rig, &transfer, std::process::id()));
    let refused = register(&rig, &first, item);

    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("different owner"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(rig.status(item)["transfers"][0]["state"], "offered");
}

/// Runs `tj claude` through a sleep that ends the turn of the conversation `/clear` had opened,
/// calls `after_waking` once the computer wakes, ends the session, and returns what that conversation
/// was told.
fn told_after_a_sleep(after_waking: impl FnOnce(&Rig, Uuid)) -> Vec<String> {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let mut session = rig
        .command(&rig.project, None)
        .env("STAND_IN_WAIT", "1")
        .spawn()
        .unwrap();
    eventually("Claude never started", || rig.path("pid").exists());
    let pid = fs::read_to_string(rig.path("pid")).unwrap();
    let pid: u32 = pid.trim().parse().unwrap();
    let started = chrono::Utc::now().timestamp_millis();
    let cleared = Uuid::new_v4();
    fs::create_dir_all(rig.path("claude/sessions")).unwrap();
    let record = |status: &str| {
        let record = json!({
            "pid": pid, "sessionId": cleared, "startedAt": started, "status": status,
        });
        let file = rig.path(&format!("claude/sessions/{pid}.json"));
        fs::write(file, record.to_string()).unwrap();
    };

    // Stopping `tj` for longer than any pause is what it sees of a sleep.
    record("busy");
    thread::sleep(Duration::from_secs(2));
    signal(session.id(), Signal::SIGSTOP);
    let error = json!({
        "type": "assistant", "sessionId": cleared, "isApiErrorMessage": true,
        "message": {"content": [{"type": "text", "text": "API Error"}]},
    });
    let transcript = rig.path(&format!("claude/projects/stand-in/{cleared}.jsonl"));
    fs::write(transcript, format!("{error}\n")).unwrap();
    record("shell");
    thread::sleep(Duration::from_secs(12));
    signal(session.id(), Signal::SIGCONT);
    after_waking(&rig, cleared);

    signal(session.id(), Signal::SIGTERM);
    session.wait().unwrap();
    told(&rig, cleared)
}

/// The messages waiting for the conversation `id`.
fn told(rig: &Rig, id: Uuid) -> Vec<String> {
    Store::open(&state(rig.root.path()))
        .unwrap()
        .pending_messages(Handle::new(Client::Claude, id))
        .unwrap()
        .iter()
        .map(|message| message.body().as_str().to_owned())
        .collect()
}

#[test]
fn a_session_whose_turn_a_sleep_broke_is_told_to_go_on_once() {
    let messages = told_after_a_sleep(|rig, id| {
        eventually("the session was told nothing", || !told(rig, id).is_empty());
        thread::sleep(Duration::from_secs(2));
    });

    assert_eq!(messages.len(), 1);
    assert!(messages[0].contains("went to sleep"));
}

#[test]
fn a_session_closed_soon_after_the_computer_woke_is_told_nothing() {
    let messages = told_after_a_sleep(|_, _| thread::sleep(Duration::from_secs(3)));

    assert_eq!(messages, Vec::<String>::new());
}

/// A pair of installed names, with stand-ins that report where they ran.
#[test]
fn app_probes_move_out_of_an_untrusted_repository_and_unknown_starts_are_refused() {
    let rig = Rig::untrusted();
    let path = rig.path_with(
        &["claude", "codex"],
        "#!/bin/sh\npwd -P\nprintf '%s\\n' \"$@\"\n",
    );
    let program = rig.path("bin/tj");
    copy_of_tj(&program);
    fs::copy(env!("CARGO_BIN_EXE_tj-agent"), rig.path("bin/tj-agent")).unwrap();
    let run = |name: &str, args: &[&str]| {
        let mut command = Command::new(rig.path("bin").join(name));
        scratch(&mut command, rig.root.path());
        command
            .current_dir(&rig.project)
            .env("HOME", rig.path("home"))
            .env("PATH", &path)
            .args(args);
        output_of_a_copy(&mut command)
    };
    let names = run("tj", &["agents"]);
    assert!(names.status.success(), "{names:?}");
    let project = rig.project.to_str().unwrap();
    for prompt in ["--cd=literal", "resume", "one question"] {
        let probe = run("tj-codex", &["exec", "--", prompt]);
        assert!(probe.status.success(), "{probe:?}");
        let args = String::from_utf8(probe.stdout).unwrap();
        assert_eq!(
            args.lines().skip(1).collect::<Vec<_>>(),
            ["exec", "--skip-git-repo-check", "--", prompt]
        );
    }
    for (name, args) in [
        ("tj-claude", vec!["auth", "status"]),
        (
            "tj-claude",
            vec!["--no-session-persistence", "--continue", "-p", "a title"],
        ),
        ("tj-codex", vec!["login", "status"]),
        ("tj-codex", vec!["exec", "--cd", project, "one question"]),
    ] {
        let output = run(name, &args);
        assert!(output.status.success(), "{output:?}");
        assert!(stderr(&output).contains("tj trust"), "{output:?}");
        let printed = String::from_utf8(output.stdout).unwrap();
        let cwd = Path::new(printed.lines().next().unwrap());
        assert_eq!(
            cwd.parent().unwrap(),
            fs::canonicalize(rig.path("state/tjentic")).unwrap()
        );
        assert!(!cwd.exists());
        if args[0] == "exec" {
            assert!(printed.contains("--skip-git-repo-check"));
            assert!(!printed.contains(project));
        }
    }
    for (name, args) in [
        ("tj-claude", vec!["-p", "--resume", "none"]),
        (
            "tj-claude",
            vec!["--input-format", "stream-json", "--continue"],
        ),
        (
            "tj-codex",
            vec!["app-server", "--listen", "ws://127.0.0.1:8080"],
        ),
        ("tj-codex", vec!["exec", "resume"]),
        ("tj-codex", vec!["mcp-server"]),
        ("tj-codex", vec!["-C", "relative", "exec", "one question"]),
    ] {
        let output = run(name, &args);
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(!output.stderr.is_empty(), "{output:?}");
    }
    super::trust_every_project(&rig.path("state/tjentic"));
    let probe = run("tj-codex", &["--version"]);
    assert!(probe.status.success(), "{probe:?}");
    let stdout = String::from_utf8(probe.stdout).unwrap();
    assert_eq!(
        Path::new(stdout.lines().next().unwrap()),
        fs::canonicalize(&rig.project).unwrap()
    );
}

fn check_claude_tools(arguments: &str) {
    let args: Vec<_> = arguments.split_terminator('\0').collect();
    let tools = args
        .windows(2)
        .find(|pair| pair[0] == "--mcp-config")
        .unwrap();
    let servers: Value = serde_json::from_str(tools[1]).unwrap();
    assert_eq!(servers["mcpServers"]["tj"]["args"], json!(["mcp", "--app"]));

    let mut denied: Vec<_> = args
        .iter()
        .filter_map(|arg| arg.strip_prefix("--disallowedTools=mcp__"))
        .collect();
    denied.sort_unstable();
    let mut expected = Vec::new();
    for server in ["t3-code", "t3-code-direct"] {
        for tool in [
            "delegate_task",
            "create_threads",
            "t3_thread_launch",
            "t3_thread_configure",
            "t3_thread_transfer",
        ] {
            expected.push(format!("{server}__{tool}"));
        }
    }
    expected.sort_unstable();
    assert_eq!(denied, expected);
}

/// Both stand-ins echo the exact input and emit a last line only after EOF.
#[test]
fn app_relays_preserve_unfamiliar_messages_and_drain_the_last_reply() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let path = rig.path_with(
        &["claude", "codex"],
        "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$RELAY_ARGS\"\ncat\nprintf 'finished\\n'\n",
    );
    let plain = rig.path("plain");
    fs::create_dir(&plain).unwrap();
    copy_of_tj(&rig.path("bin/tj"));
    fs::copy(env!("CARGO_BIN_EXE_tj-agent"), rig.path("bin/tj-agent")).unwrap();
    let run = |name: &str, args: &[&str], input: &str| {
        let arguments = rig.path("arguments");
        fs::write(&arguments, "").unwrap();
        let file = rig.path("input");
        fs::write(&file, input).unwrap();
        let mut command = Command::new(rig.path("bin").join(name));
        scratch(&mut command, rig.root.path())
            .current_dir(&plain)
            .env("HOME", rig.path("home"))
            .env("RELAY_ARGS", &arguments)
            .env("PATH", &path)
            .stdin(File::open(file).unwrap())
            .args(args);
        let output = output_of_a_copy(&mut command);
        assert!(output.status.success(), "{output:?}");
        if name == "tj-claude" {
            check_claude_tools(&fs::read_to_string(arguments).unwrap());
        }
        String::from_utf8(output.stdout).unwrap()
    };
    run("tj", &["agents"], "");
    // A JSON round trip would lose the spacing and CRLF.
    let wire = "  { \"method\":\"future/event\", \"type\":\"future\", \"params\":{} }\r\n";
    let echoed = format!("{wire}finished\n");
    assert_eq!(run("tj-codex", &["app-server"], wire), echoed);

    // Only the first user message may claim a handoff. A later quote stays ordinary text.
    let first = json!({
        "type":"user", "uuid":Uuid::new_v4(), "message":{"content":"ordinary first turn"}
    });
    let quote = json!({"type":"user","message":{"content":"TJ handoff example"}});
    let first_line = format!("{first}\n");
    let messages = format!("{wire}{first_line}{quote}\n");
    let initialize = json!({
        "type":"control_request", "request_id":"app",
        "request":{"subtype":"initialize","appendSystemPrompt":"from app","extra":{"future":true}}
    });
    // Claude needs one initialization, whether supplied by the app or inserted by TJ.
    for init in [String::new(), format!("{initialize}\n")] {
        let output = run(
            "tj-claude",
            &[
                "--input-format",
                "stream-json",
                "--session-id",
                &Uuid::new_v4().to_string(),
            ],
            &format!("{init}{messages}"),
        );
        let (first, rest) = output.split_once('\n').unwrap();
        let request: Value = serde_json::from_str(first).unwrap();
        assert_eq!(request["request"]["subtype"], "initialize");
        if !init.is_empty() {
            assert_eq!(request["request_id"], "app");
            assert_eq!(request["request"]["extra"], initialize["request"]["extra"]);
            assert!(
                request["request"]["appendSystemPrompt"]
                    .as_str()
                    .unwrap()
                    .starts_with("from app")
            );
        }
        // Claude says what became of a message only by its ID, so one without gets one.
        let (kept, rest) = rest.split_at(wire.len() + first_line.len());
        assert_eq!(kept, format!("{wire}{first_line}"));
        let (named, rest) = rest.split_once('\n').unwrap();
        let mut named: Value = serde_json::from_str(named).unwrap();
        let id = named.as_object_mut().unwrap().remove("uuid").unwrap();
        assert!(Uuid::parse_str(id.as_str().unwrap()).is_ok(), "{id}");
        assert_eq!(named, quote);
        assert_eq!(rest, "finished\n");
    }
}

#[test]
fn an_install_replaces_only_the_app_programs_tj_made() {
    let rig = Rig::new();
    copy_of_tj(&rig.path("bin/tj"));
    let agent = rig.path("bin/tj-agent");
    fs::copy(env!("CARGO_BIN_EXE_tj-agent"), &agent).unwrap();
    let [claude, codex] = ["bin/tj-claude", "bin/tj-codex"].map(|name| rig.path(name));
    let own = "#!/bin/sh\necho my own\n";
    fs::write(&claude, own).unwrap();
    let mut older = fs::read(&agent).unwrap();
    older.extend(b"an older build");
    fs::write(&codex, older).unwrap();
    let install = || {
        let mut command = Command::new(rig.path("bin/tj"));
        scratch(&mut command, rig.root.path())
            .env("HOME", rig.path("home"))
            .arg("agents");
        output_of_a_copy(&mut command)
    };

    let refused = install();
    assert!(!refused.status.success(), "{refused:?}");
    assert!(stderr(&refused).contains("isn't TJ's"), "{refused:?}");
    assert_eq!(fs::read_to_string(&claude).unwrap(), own);
    assert!(fs::read(&codex).unwrap() == fs::read(&agent).unwrap());

    fs::remove_file(&claude).unwrap();
    let installed = install();
    assert!(installed.status.success(), "{installed:?}");
    assert!(fs::read(&claude).unwrap() == fs::read(&agent).unwrap());
}

/// Supply replies a real pinned client wouldn't send, through the actual relay pipes.
fn relay_fixture(rig: &Rig, client: &str, script: &str, input: &str) -> Command {
    let path = rig.path_with(&[client], script);
    let plain = rig.path("plain");
    fs::create_dir(&plain).unwrap();
    // Outside bin, the copy uses the same development store and trust as the rig.
    let directory = rig.path("program");
    fs::create_dir(&directory).unwrap();
    copy_of_tj(&directory.join("tj"));
    let program = directory.join(format!("tj-{client}"));
    fs::copy(env!("CARGO_BIN_EXE_tj-agent"), &program).unwrap();
    let file = rig.path("input");
    fs::write(&file, input).unwrap();
    let mut command = Command::new(program);
    scratch(&mut command, rig.root.path())
        .current_dir(plain)
        .env("HOME", rig.path("home"))
        .env("PATH", path)
        .stdin(File::open(file).unwrap());
    command
}

#[test]
fn only_explicit_success_answers_the_relays_own_initialization() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let script = r#"#!/bin/sh
IFS= read -r init
id=$(printf '%s\n' "$init" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
cat >/dev/null
printf '  {"type":"control_response","response":{"request_id":"app","subtype":"future"}}\r\n'
printf '{"type":"control_response","response":{"request_id":"%s"%s}}\n' "$id" "$REPLY"
"#;
    let app = "  {\"type\":\"control_response\",\"response\":{\"request_id\":\"app\",\"subtype\":\"future\"}}\r\n";
    let input = "{\"type\":\"user\",\"message\":{\"content\":\"hello\"}}\n";
    let mut command = relay_fixture(&rig, "claude", script, input);
    let session = Uuid::new_v4();
    command.args([
        "--input-format",
        "stream-json",
        "--session-id",
        &session.to_string(),
    ]);
    for (reply, success) in [
        (r#","subtype":"success","response":{"extra":1}"#, true),
        (r#","subtype":"success""#, true),
        (r#","subtype":"success","response":false"#, false),
        (r#","subtype":"success","response":null"#, false),
        (r#","subtype":"success","response":[]"#, false),
        ("", false),
        (r#","subtype":"future""#, false),
        (r#","subtype":"success","error":"conflict""#, false),
        (r#","subtype":{"success":null}"#, false),
        (r#","subtype":"error","error":"refused""#, false),
    ] {
        let file = File::open(rig.path("input")).unwrap();
        let output = output_of_a_copy(command.env("REPLY", reply).stdin(file));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let rest = stdout
            .strip_prefix(app)
            .unwrap_or_else(|| panic!("{output:?}"));
        assert_eq!(output.status.success(), success, "{reply}: {output:?}");
        if success {
            assert_eq!(rest, "");
        } else {
            let error: Value = serde_json::from_str(rest).unwrap();
            assert_eq!(error["session_id"], json!(session));
            assert_eq!(error["is_error"], true);
        }
    }
}

#[test]
fn claude_gets_no_parent_markers_and_its_settings_stay_out_of_its_arguments() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let seen = rig.path("seen");
    let script = format!(
        r#"#!/bin/sh
cat >/dev/null
while [ "$1" != --settings ]; do printf '%s\n' "$1"; shift; done > '{0}'
cat "$2" > '{0}.settings'
shift 2
printf '%s\n' "$@" >> '{0}'
env > '{0}.env'
"#,
        seen.display()
    );
    let input = "{\"type\":\"user\",\"message\":{\"content\":\"hello\"}}\n";
    let mut command = relay_fixture(&rig, "claude", &script, input);
    let settings = rig.path("app-settings.json");
    fs::write(&settings, r#"{"env":{"TOKEN":"private value"}}"#).unwrap();
    let output = output_of_a_copy(
        command
            .env("CODEX_THREAD_ID", Uuid::new_v4().to_string())
            .env("TMUX", "/tmp/parent,1,0")
            .env("T3CODE_THREAD_ID", "thread")
            .args(["--input-format", "stream-json", "--session-id"])
            .arg(Uuid::new_v4().to_string())
            .arg("--settings")
            .arg(&settings),
    );
    assert!(output.status.success(), "{output:?}");

    let arguments = fs::read_to_string(&seen).unwrap();
    assert!(!arguments.contains("private value"), "{arguments}");
    let given: Value =
        serde_json::from_slice(&fs::read(seen.with_extension("settings")).unwrap()).unwrap();
    assert_eq!(given["env"]["TOKEN"], "private value");
    let environment = fs::read_to_string(seen.with_extension("env")).unwrap();
    let has = |name: &str| environment.lines().any(|line| line.starts_with(name));
    assert!(!has("CODEX_THREAD_ID=") && !has("TMUX="), "{environment}");
    assert!(has("T3CODE_THREAD_ID="), "{environment}");
}

#[test]
fn a_claude_chat_with_unreadable_settings_is_refused_naming_them() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let started = rig.path("started");
    let script = format!("#!/bin/sh\ncat >/dev/null; touch '{}'\n", started.display());
    let input = "{\"type\":\"user\",\"message\":{\"content\":\"hello\"}}\n";
    let mut command = relay_fixture(&rig, "claude", &script, input);
    let output = output_of_a_copy(
        command
            .args(["--input-format", "stream-json", "--session-id"])
            .arg(Uuid::new_v4().to_string())
            .args(["--settings", "{\"env\":"]),
    );

    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    let why = answer["result"].as_str().unwrap();
    assert_eq!(answer["is_error"], true);
    assert!(
        why.contains("--settings") && why.contains("line 1 column 7"),
        "{why}"
    );
    assert!(!started.exists());
}

#[test]
fn an_aborted_claude_turn_leaves_the_handoff_available_for_retry() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let item = "Check parser errors";
    let offered = rig.handoff(
        &Uuid::new_v4().to_string(),
        &[
            item,
            "--title=Parser",
            "--lane=L4",
            "--reason=Ordinary work",
        ],
    );
    assert!(offered.status.success(), "{}", stderr(&offered));
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    let transfer = receipt["transfer"].as_str().unwrap();
    let init =
        json!({"type":"control_request","request_id":"app","request":{"subtype":"initialize"}});
    let user = json!({"type":"user","message":{"content":format!("TJ handoff {transfer}")}});
    let script = "#!/bin/sh\ncat >/dev/null\nprintf '%s' \"$REPLIES\"\n";
    let mut command = relay_fixture(&rig, "claude", script, &format!("{init}\n{user}\n"));
    let session = Uuid::new_v4();
    command
        .current_dir(&rig.project)
        .env("TJ_TEST_GITHUB_API", rig.github.api().as_str())
        .args([
            "--input-format",
            "stream-json",
            "--session-id",
            &session.to_string(),
        ]);

    for reason in ["aborted_tools", "aborted_streaming", "completed"] {
        let prefix = if reason == "completed" {
            String::new()
        } else {
            let aborted = json!({"type":"assistant","session_id":session,"aborted":true,
                "parent_tool_use_id":null,"message":{"role":"assistant","content":[]}});
            format!("  {aborted}\r\n")
        };
        let result = json!({"type":"result","session_id":session,"subtype":"success",
            "is_error":false,"result":"","terminal_reason":reason,"extra":42});
        let replies = format!("{prefix}  {result}\r\n");
        let output = output_of_a_copy(
            command
                .env("REPLIES", &replies)
                .stdin(File::open(rig.path("input")).unwrap()),
        );
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, replies.as_bytes());
        let status = rig.status(item);
        if reason == "completed" {
            assert_eq!(status["owner"], json!(session));
            assert_eq!(status["transfers"][0]["state"], "accepted");
        } else {
            assert_eq!(status["transfers"][0]["state"], "offered", "{reason}");
        }
    }
}

#[test]
fn codex_requires_an_unsubscribe_status_for_the_matching_request() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let script = r#"#!/bin/sh
cat >/dev/null
printf '  {"id":-5,"method":"future/request"}\r\n'
printf '  {"id":0,"error":{"code":-1,"message":"refused"}}\r\n'
printf '  {"id":"-5","result":{"status":"notSubscribed","extra":1}}\r\n'
printf '{"id":-5,"result":{"status":"future"}}\n'
"#;
    let input = [json!(-5), json!("-5"), json!(0)]
        .map(|id| {
            format!(
                "{}\n",
                json!({"id":id,"method":"thread/unsubscribe","params":{"threadId":Uuid::new_v4()}})
            )
        })
        .concat();
    let output = output_of_a_copy(relay_fixture(&rig, "codex", script, &input).arg("app-server"));
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let rest = stdout
        .strip_prefix(concat!(
            "  {\"id\":-5,\"method\":\"future/request\"}\r\n",
            "  {\"id\":0,\"error\":{\"code\":-1,\"message\":\"refused\"}}\r\n",
            "  {\"id\":\"-5\",\"result\":{\"status\":\"notSubscribed\",\"extra\":1}}\r\n"
        ))
        .unwrap();
    let error: Value = serde_json::from_str(rest).unwrap();
    assert_eq!(error["id"], -5);
    assert_eq!(error["error"]["code"], -32602);
}
