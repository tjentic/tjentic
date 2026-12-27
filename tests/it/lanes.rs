//! `tj lanes` against a real `config.toml` in a scratch user profile.

use std::{
    ffi::OsStr,
    fs,
    path::PathBuf,
    process::{Command, Output},
};

use tempfile::TempDir;

/// The folder under home that the settings variable names.
const SETTINGS: &str = "settings";

/// Where the settings folder is under home when no variable names one.
const UNDER_HOME: &str = if cfg!(windows) {
    "AppData/Roaming"
} else {
    ".config"
};

const DEFAULTS: &str = "\
lane  client  model   effort
L1    claude  fable   xhigh
L1    codex   astra   xhigh
L2    claude  opus    xhigh
L2    codex   astra   high
L3    claude  opus    high
L3    codex   sol     high
L4    claude  sonnet  high
L4    codex   terra   high
L5    claude  sonnet  medium
L5    codex   luna    high
L6    claude  sonnet  low
L6    codex   luna    medium
";

/// A scratch user profile, so that a run reads nothing of the real one.
struct Profile {
    home: TempDir,
}

impl Profile {
    fn new() -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
        }
    }

    /// The settings folder the variable usually names.
    fn folder(&self) -> PathBuf {
        self.home.path().join(SETTINGS)
    }

    /// Write TJ's `config.toml` in its settings folder under `folder` of home.
    fn write(&self, folder: &str, text: &str) -> PathBuf {
        let directory = self.home.path().join(folder).join(super::OWN);
        fs::create_dir_all(&directory).unwrap();
        let file = directory.join("config.toml");
        fs::write(&file, text).unwrap();
        file
    }

    /// `lanes` in the profile, with the settings variable set to `variable`.
    fn command(&self, variable: impl AsRef<OsStr>) -> Command {
        let mut command = super::tj(self.home.path());
        command
            .arg("lanes")
            .current_dir(self.home.path())
            .env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path())
            .env("XDG_CONFIG_HOME", variable.as_ref())
            .env("APPDATA", variable.as_ref());
        command
    }

    fn run(&self, variable: impl AsRef<OsStr>) -> Output {
        self.command(variable).output().unwrap()
    }

    /// The table a successful run prints.
    fn table(&self, variable: impl AsRef<OsStr>) -> String {
        let output = self.run(variable);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
}

#[test]
fn without_a_settings_file_the_default_ladder_is_printed() {
    let profile = Profile::new();

    assert_eq!(profile.table(profile.folder()), DEFAULTS);
}

#[test]
fn an_override_in_the_file_changes_only_that_lane_on_that_client() {
    let profile = Profile::new();
    profile.write(SETTINGS, "[lanes.codex.L3]\nmodel = \"terra\"\n");

    let expected = DEFAULTS.replace("L3    codex   sol     high", "L3    codex   terra   high");

    assert_eq!(profile.table(profile.folder()), expected);
}

#[test]
fn codex_l2_model_and_effort_can_be_overridden() {
    let profile = Profile::new();
    profile.write(
        SETTINGS,
        "[lanes.codex.L2]\nmodel = \"sol\"\neffort = \"xhigh\"\n",
    );

    let expected = DEFAULTS.replace("L2    codex   astra   high", "L2    codex   sol     xhigh");

    assert_eq!(profile.table(profile.folder()), expected);
}

#[test]
fn settings_of_other_features_are_ignored() {
    let profile = Profile::new();
    profile.write(
        SETTINGS,
        "merge = \"people\"\n[tracker]\ndefault = \"issues\"\n",
    );

    assert_eq!(profile.table(profile.folder()), DEFAULTS);
}

#[test]
fn a_bad_lanes_table_is_refused_naming_the_file_and_what_is_wrong() {
    for (text, named) in [
        (
            "[lanes.codex.L7]\nmodel = \"sol\"\n",
            &["codex lane", r#"unknown lane "L7""#][..],
        ),
        (
            "[lanes.codex.L3]\nmodel = \"\"\n",
            &[
                "model of codex lane L3",
                r#""" is not a codex model family"#,
            ],
        ),
        (
            "[lanes.codex.L3]\nmodel = \"gpt-6.1-sol\"\n",
            &[
                "model of codex lane L3",
                r#""gpt-6.1-sol" is not a codex model family: expected one of astra, sol, terra, luna"#,
            ],
        ),
        (
            "[lanes.claude.L2]\nmodel = \"sol\"\n",
            &[
                "model of claude lane L2",
                r#""sol" is not a claude model family: expected one of opus, sonnet, haiku, fable"#,
            ],
        ),
        (
            "[lanes.claude.L4]\neffort = \"\"\n",
            &["effort of claude lane L4", "the effort is empty"],
        ),
        (
            "[lanes.gemini.L1]\nmodel = \"pro\"\n",
            &[r#"unknown client "gemini""#],
        ),
        ("[lanes.gemini]\n", &[r#"unknown client "gemini""#]),
        (
            "[lanes.codex.L3]\ntier = \"sol\"\n",
            &["cannot parse the lanes", "tier"],
        ),
    ] {
        let profile = Profile::new();
        let file = profile.write(SETTINGS, text);

        let output = profile.run(profile.folder());

        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{text}");
        assert!(output.stdout.is_empty(), "{text}");
        assert!(error.contains(&file.display().to_string()), "{error}");
        for part in named {
            assert!(error.contains(part), "{part}: {error}");
        }
    }
}

#[test]
fn a_settings_file_that_cannot_be_read_is_refused_by_name() {
    let profile = Profile::new();
    let file = profile.folder().join(super::OWN).join("config.toml");
    fs::create_dir_all(&file).unwrap();

    let output = profile.run(profile.folder());

    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{error}");
    assert!(output.stdout.is_empty(), "{error}");
    assert!(
        error.contains(&format!("cannot read {}", file.display())),
        "{error}"
    );
}

#[test]
fn a_closed_output_is_an_error_and_not_a_panic() {
    let profile = Profile::new();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);

    let output = profile
        .command(profile.folder())
        .stdout(writer)
        .output()
        .unwrap();

    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(error.contains("cannot print the lanes"), "{error}");

    // As `lanes 2>&1 | true` does, with nowhere left to report the error.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);

    let status = profile
        .command(profile.folder())
        .stdout(writer.try_clone().unwrap())
        .stderr(writer)
        .status()
        .unwrap();

    assert_eq!(status.code(), Some(1));
}

#[test]
fn an_empty_or_relative_settings_variable_falls_back_to_the_folder_under_home() {
    let profile = Profile::new();
    profile.write(UNDER_HOME, "[lanes.claude.L6]\nmodel = \"haiku\"\n");
    // The run starts in home, so a relative value would reach this file.
    profile.write("relative", "[lanes.claude.L6]\nmodel = \"fable\"\n");

    for variable in ["", "relative"] {
        let table = profile.table(variable);

        assert!(
            table.contains("L6    claude  haiku   low\n"),
            "{variable:?}: {table}"
        );
    }
}

#[test]
fn a_file_in_place_of_a_folder_above_the_settings_file_is_refused_by_name() {
    let profile = Profile::new();
    let folder = profile.folder().join(super::OWN);
    fs::create_dir_all(profile.folder()).unwrap();
    fs::write(&folder, "settings").unwrap();

    let output = profile.run(profile.folder());

    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{error}");
    assert!(output.stdout.is_empty(), "{error}");
    assert!(
        error.contains(&format!(
            "cannot read {}: {} is a file where a folder belongs",
            folder.join("config.toml").display(),
            folder.display()
        )),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn a_link_to_a_missing_target_on_the_way_to_the_file_is_refused_by_name() {
    for depth in 0..3 {
        let profile = Profile::new();
        let file = profile.folder().join(super::OWN).join("config.toml");
        let link = file.ancestors().nth(depth).unwrap();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(profile.home.path().join("missing"), link).unwrap();

        let output = profile.run(profile.folder());

        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{error}");
        assert!(output.stdout.is_empty(), "{error}");
        assert!(
            error.contains(&format!(
                "cannot read {}: {} is a symbolic link to a missing target",
                file.display(),
                link.display()
            )),
            "{error}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_a_missing_target_above_the_settings_folder_is_refused_by_name() {
    let profile = Profile::new();
    let link = profile.home.path().join("dotfiles");
    std::os::unix::fs::symlink(profile.home.path().join("missing"), &link).unwrap();
    let folder = link.join("config");

    let output = profile.run(&folder);

    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{error}");
    assert!(output.stdout.is_empty(), "{error}");
    assert!(
        error.contains(&format!(
            "cannot read {}: {} is a symbolic link to a missing target",
            folder.join(super::OWN).join("config.toml").display(),
            link.display()
        )),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn a_linked_settings_folder_without_the_file_gives_the_defaults() {
    let profile = Profile::new();
    let target = profile.home.path().join("elsewhere");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(profile.folder()).unwrap();
    std::os::unix::fs::symlink(&target, profile.folder().join(super::OWN)).unwrap();

    assert_eq!(profile.table(profile.folder()), DEFAULTS);
}

#[test]
fn control_characters_from_the_file_never_reach_the_terminal() {
    for text in [
        // An unknown key, which the TOML library quotes as it decodes it.
        "[lanes.codex.L3]\n\"a\\u001b[2Jb\\u0007\\rc\\fd\\u007fe\\u009b31m\" = 1\n",
        // Raw control characters, which the TOML library quotes in its excerpt of the file.
        "[lanes.codex.L3]\nmodel = \"so\u{1b}[2Jl\u{7}\u{8}\r\"\n",
    ] {
        let profile = Profile::new();
        let file = profile.write(SETTINGS, text);

        let output = profile.run(profile.folder());

        let error = String::from_utf8(output.stderr).unwrap();
        assert!(!output.status.success(), "{error}");
        assert!(error.contains(&file.display().to_string()), "{error}");
        assert!(
            !error.chars().any(|c| c.is_control() && c != '\n'),
            "{error:?}"
        );
    }
}

#[test]
fn line_endings_and_tabs_in_the_file_are_printed_as_they_are() {
    for (text, kept) in [
        (
            "[lanes.codex.L3]\r\ntier = \"sol\"\r\n",
            "tier = \"sol\"\r\n",
        ),
        ("[lanes.codex.L3]\n\ttier = \"sol\"\n", "\ttier = \"sol\"\n"),
    ] {
        let profile = Profile::new();
        let file = profile.write(SETTINGS, text);

        let output = profile.run(profile.folder());

        let error = String::from_utf8(output.stderr).unwrap();
        assert!(!output.status.success(), "{error}");
        // Without the path, whose separators on Windows can look like escapes.
        let error = error.replace(&file.display().to_string(), "");
        assert!(error.contains(kept), "{error:?}");
        assert!(
            !error.contains(r"\r") && !error.contains(r"\t"),
            "{error:?}"
        );
    }
}

#[test]
fn the_help_says_which_file_is_read() {
    let profile = Profile::new();

    let output = profile
        .command(profile.folder())
        .arg("--help")
        .output()
        .unwrap();

    let help = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{help}");
    assert!(
        help.contains("Only the [lanes] table of tjentic/config.toml"),
        "{help}"
    );
}
