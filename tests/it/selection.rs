//! `tj selection` against real repositories and worktrees, and the marketplace on a local
//! GitHub, in a scratch user profile.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use easy_ext::ext;
use tempfile::TempDir;
use url::Url;

use crate::local_github::{GitHub, settings};

/// The marketplace's commit on the local GitHub.
const MARKETPLACE: &str = "ffffffffffffffffffffffffffffffffffffffff";

/// The fixture marketplace: each plugin, the digit its pin repeats and what it depends on.
const PLUGINS: [(&str, char, &str); 7] = [
    ("alpha", '1', ""),
    ("beta", '2', r#""example""#),
    ("gamma", '3', ""),
    ("kappa", '4', ""),
    ("omega", '5', ""),
    ("example", '6', ""),
    ("zeta", '7', ""),
];

#[ext(PathExt)]
pub(super) impl Path {
    /// Write this file, creating the folders above it.
    fn put(&self, text: &str) {
        fs::create_dir_all(self.parent().unwrap()).unwrap();
        fs::write(self, text).unwrap();
    }

    /// Enable the same identities in both clients' settings under this folder.
    fn enable(&self, identities: &[&str]) {
        self.enable_claude(identities);
        self.enable_codex(identities);
    }

    fn enable_claude(&self, identities: &[&str]) {
        self.join(".claude")
            .join("settings.json")
            .put(&settings(identities));
    }

    fn enable_codex(&self, identities: &[&str]) {
        let tables: Vec<String> = identities
            .iter()
            .map(|identity| format!("[plugins.\"{identity}\"]\nenabled = true\n"))
            .collect();
        self.join(".codex")
            .join("config.toml")
            .put(&tables.concat());
    }
}

/// A scratch user profile and a local GitHub holding the marketplace, so that a run reads
/// nothing of the real one.
pub(super) struct Profile {
    pub(super) home: TempDir,
    pub(super) github: GitHub,
}

impl Profile {
    pub(super) fn new() -> Self {
        let profile = Self {
            home: tempfile::tempdir().unwrap(),
            github: GitHub::start(),
        };
        profile.path("gitconfig").put("");
        profile.github.manifest(MARKETPLACE, &Self::manifest());
        for (name, digit, _) in PLUGINS {
            let manifest = format!(r#"{{"name": "{name}"}}"#);
            let files = [(".claude-plugin/plugin.json", &*manifest)];
            let pin = digit.to_string().repeat(40);
            profile.github.publish(name, &pin, &files, &[]);
        }
        profile
    }

    /// The fixture marketplace's manifest.
    fn manifest() -> String {
        let entries: Vec<String> = PLUGINS
            .iter()
            .map(|(name, digit, dependencies)| {
                format!(
                    r#"{{"name": "{name}", "source": {{"source": "git-subdir", "url": "https://github.com/tjentic/{name}-standards.git", "path": "plugins/{name}", "sha": "{}"}}, "dependencies": [{dependencies}]}}"#,
                    digit.to_string().repeat(40)
                )
            })
            .collect();
        format!(r#"{{"name": "acme", "plugins": [{}]}}"#, entries.join(","))
    }

    pub(super) fn path(&self, relative: &str) -> PathBuf {
        self.home.path().join(relative)
    }

    /// `program` with this profile in place of the user's.
    pub(super) fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        super::scratch(&mut command, self.home.path())
            .current_dir(self.home.path())
            .env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path())
            .env("XDG_CONFIG_HOME", self.path(".config"))
            .env("APPDATA", self.path(".config"))
            .env("GIT_CONFIG_GLOBAL", self.path("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_INDEX_FILE");
        command
    }

    fn git(&self, directory: &Path, arguments: &[&str]) -> String {
        let output = self
            .command("git")
            .arg("-C")
            .arg(directory)
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// A new repository on `main` with no commit yet.
    pub(super) fn repository(&self, name: &str) -> PathBuf {
        let root = self.path(name);
        fs::create_dir(&root).unwrap();
        self.git(&root, &["init", "-q", "-b", "main"]);
        root
    }

    pub(super) fn commit(&self, root: &Path) {
        self.git(root, &["add", "-A"]);
        self.git(root, &["commit", "-q", "--allow-empty", "-m", "Change"]);
    }

    /// A new worktree of the repository at `root`, on a new branch at its current commit.
    fn worktree(&self, root: &Path, branch: &str) -> PathBuf {
        let worktree = self.path(branch);
        let location = worktree.to_str().unwrap();
        self.git(root, &["worktree", "add", "-q", "-b", branch, location]);
        worktree
    }

    /// `selection`, run from `directory`.
    fn selection(&self, directory: &Path) -> Command {
        let mut command = self.command(env!("CARGO_BIN_EXE_tj"));
        command
            .arg("selection")
            .arg("--github-api")
            .arg(self.github.api().as_str())
            .current_dir(directory);
        command
    }

    fn run(&self, directory: &Path) -> Output {
        self.selection(directory).output().unwrap()
    }

    /// What a successful run prints, and what it says it left out.
    pub(super) fn printed(&self, directory: &Path) -> (String, String) {
        let output = self.run(directory);
        let errors = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{errors}");
        (String::from_utf8(output.stdout).unwrap(), errors)
    }

    /// The plugins a successful run lists.
    fn selected(&self, directory: &Path) -> Vec<String> {
        let (table, _) = self.printed(directory);
        let mut lines = table.lines();
        let header = lines.next().unwrap();
        if header == "this project selects no plugins" {
            return Vec::new();
        }
        assert!(header.starts_with("plugin"), "{table}");
        lines
            .map(|line| line.split_whitespace().next().unwrap().to_owned())
            .collect()
    }

    /// Why a run is refused. It prints no selection.
    fn refusal(&self, directory: &Path) -> String {
        let output = self.run(directory);
        assert!(!output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout), "");
        String::from_utf8(output.stderr).unwrap()
    }
}

/// A settings file's path as a message about the checkout shows it.
fn shown(folder: &str, file: &str) -> String {
    Path::new(folder).join(file).display().to_string()
}

#[test]
fn two_repositories_select_differently_from_one_profile() {
    let profile = Profile::new();
    let first = profile.repository("first");
    first.enable(&["example@acme", "alpha@acme"]);
    profile.commit(&first);
    let second = profile.repository("second");
    second.enable(&["omega@acme"]);
    profile.commit(&second);

    assert_eq!(profile.selected(&first), ["alpha", "example"]);
    assert_eq!(profile.selected(&second), ["omega"]);
}

#[test]
fn two_repositories_each_load_the_pins_of_the_marketplace_they_declare() {
    let profile = Profile::new();
    let beta = "b".repeat(40);
    {
        let mut github = profile.github.state();
        github.heads.insert(
            "/repos/beta/marketplace/commits/HEAD".to_owned(),
            beta.clone(),
        );
        github.manifests.insert(
            beta.clone(),
            r#"{"name": "beta", "plugins": [{"name": "example", "source": "./"}]}"#.to_owned(),
        );
        let published = format!("tjentic/example-standards/{}", "6".repeat(40));
        let tarball = github.tarballs[&published].clone();
        let own = format!("beta/marketplace/{beta}");
        github.tarballs.insert(own, tarball);
    }
    let first = profile.repository("first");
    first.enable(&["example@acme"]);
    profile.commit(&first);
    let second = profile.repository("second");
    second.join(".claude").join("settings.json").put(
        r#"{"extraKnownMarketplaces": {"beta": {"source": {"source": "github", "repo": "beta/marketplace"}}},
            "enabledPlugins": {"example@beta": true}}"#,
    );
    profile.commit(&second);

    // Read twice, so that neither repository's read replaces the other's.
    for _ in 0..2 {
        for (root, pin) in [(&first, "6".repeat(40)), (&second, beta.clone())] {
            let (table, notes) = profile.printed(root);
            assert!(table.contains("example") && table.contains(&pin), "{table}");
            assert_eq!(notes, "");
        }
    }
}

#[test]
fn each_plugin_is_printed_with_its_pin_and_what_selects_it() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["beta@acme"]);
    profile.commit(&root);
    let nested = root.join("src");
    fs::create_dir(&nested).unwrap();

    let (table, left_out) = profile.printed(&nested);

    let columns = |line: &str| -> Vec<String> {
        line.split("  ")
            .map(str::trim)
            .filter(|column| !column.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines.len(), 3, "{table}");
    assert_eq!(columns(lines[0]), ["plugin", "pin", "selected by"]);
    assert_eq!(
        columns(lines[1]),
        [
            "beta".to_owned(),
            "2".repeat(40),
            ".claude/settings.json at main-worktree/HEAD".to_owned()
        ]
    );
    assert_eq!(
        columns(lines[2]),
        [
            "example".to_owned(),
            "6".repeat(40),
            "needed by beta".to_owned()
        ]
    );
    assert_eq!(left_out, "");
}

#[test]
fn a_personal_selection_applies_to_its_repository_and_worktrees_only() {
    let profile = Profile::new();
    let mine = profile.repository("mine");
    mine.enable(&["example@acme"]);
    profile.commit(&mine);
    let worktree = profile.worktree(&mine, "feature");
    let other = profile.repository("other");
    other.enable(&["example@acme"]);
    profile.commit(&other);
    mine.join(".git")
        .join("tjentic")
        .join("config.toml")
        .put("plugins = [\"zeta@acme\"]\n");
    profile
        .path(".config")
        .join(super::OWN)
        .join("config.toml")
        .put("plugins = [\"omega@acme\"]\n[plugins.\"omega@acme\"]\n");

    assert_eq!(profile.selected(&mine), ["example", "zeta"]);
    assert_eq!(profile.selected(&worktree), ["example", "zeta"]);
    assert_eq!(profile.selected(&other), ["example"]);
    assert_eq!(profile.git(&mine, &["status", "--porcelain"]), "");
}

#[test]
fn a_personal_plugin_from_another_marketplace_is_named_and_not_pinned() {
    let profile = Profile::new();
    let root = profile.repository("mine");
    root.enable(&["example@acme"]);
    profile.commit(&root);
    root.join(".git")
        .join("tjentic")
        .join("config.toml")
        .put("plugins = [\"notes@journal\"]\n");

    assert_eq!(profile.selected(&root), ["example"]);
    let (_, notes) = profile.printed(&root);
    assert!(notes.contains("notes@journal"), "{notes}");
}

#[test]
fn a_repository_with_only_a_personal_selection_needs_no_committed_file() {
    let profile = Profile::new();
    let root = profile.repository("employer");
    profile.commit(&root);
    assert_eq!(profile.selected(&root), [""; 0]);

    root.join(".git")
        .join("tjentic")
        .join("config.toml")
        .put("plugins = [\"zeta@acme\"]\n[marketplaces]\nacme = \"acme/marketplace\"\n");

    assert_eq!(profile.selected(&root), ["zeta"]);
}

#[test]
fn client_lists_that_differ_are_refused_naming_the_plugin_and_both_files() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable_claude(&["alpha@acme", "example@acme"]);
    root.enable_codex(&["alpha@acme"]);

    let refusal = profile.refusal(&root);

    for part in [
        "example@acme".to_owned(),
        shown(".claude", "settings.json"),
        shown(".codex", "config.toml"),
    ] {
        assert!(refusal.contains(&part), "{part}: {refusal}");
    }
}

#[test]
fn an_unlisted_plugin_is_refused_naming_it_and_the_file() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["rsut@acme"]);

    let refusal = profile.refusal(&root);

    assert!(refusal.contains("no plugin rsut"), "{refusal}");
    assert!(
        refusal.contains(&shown(".claude", "settings.json")),
        "{refusal}"
    );
}

#[test]
fn a_clones_own_marketplace_pins_its_plugins_where_the_repository_declares_none() {
    let profile = Profile::new();
    let root = profile.repository("employer");
    profile.commit(&root);
    let layer = root.join(".git").join("tjentic").join("config.toml");
    let plugins = "plugins = [\"zeta@acme\"]\n";
    layer.put(plugins);

    // Nobody declares it, so the client loads the plugin as its own settings say.
    let (table, notes) = profile.printed(&root);
    assert!(table.contains("selects no plugins"), "{table}");
    assert!(notes.contains("zeta@acme"), "{notes}");

    layer.put(&format!(
        "{plugins}[marketplaces]\nacme = \"acme/marketplace\"\n"
    ));
    assert_eq!(profile.selected(&root), ["zeta"]);

    // It replaces the repository's declaration of that name.
    root.enable(&["example@acme"]);
    layer.put(&format!(
        "{plugins}[marketplaces]\nacme = \"clone/marketplace\"\n"
    ));
    profile.github.state().heads.insert(
        "/repos/clone/marketplace/commits/HEAD".to_owned(),
        MARKETPLACE.to_owned(),
    );
    assert_eq!(profile.selected(&root), ["example", "zeta"]);
    let read = profile
        .github
        .requests("/repos/clone/marketplace/commits/HEAD");
    assert_eq!(read.first(), Some(&200));
}

#[test]
fn a_marketplace_only_the_branch_declares_is_named_as_unvouched_for() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["example@acme"]);
    profile.commit(&root);
    let branch = profile.worktree(&root, "feature");
    let settings = branch.join(".claude").join("settings.json");
    let moved = fs::read_to_string(&settings)
        .unwrap()
        .replace("acme/marketplace", "fork/marketplace");
    settings.put(&moved);
    profile.github.state().heads.insert(
        "/repos/fork/marketplace/commits/HEAD".to_owned(),
        MARKETPLACE.to_owned(),
    );

    let (table, notes) = profile.printed(&branch);

    assert!(table.contains("example"), "{table}");
    assert!(
        notes.contains("only this branch takes the marketplace acme from fork/marketplace"),
        "{notes}"
    );
    let (_, notes) = profile.printed(&root);
    assert!(!notes.contains("only this branch"), "{notes}");
}

#[test]
fn a_branch_in_a_clone_whose_main_worktree_has_no_commit_vouches_for_nothing() {
    for remote in [true, false] {
        let profile = Profile::new();
        let upstream = profile.repository("upstream");
        upstream.enable(&["example@acme"]);
        profile.commit(&upstream);
        let clone = profile.repository("clone");
        if remote {
            profile.git(&clone, &["remote", "add", "origin", "../upstream"]);
        }
        // By its path, so that no version of Git records the remote's default branch.
        profile.git(&clone, &["fetch", "-q", "../upstream", "main:feature"]);
        let branch = profile.path("feature");
        profile.git(
            &clone,
            &["worktree", "add", "-q", branch.to_str().unwrap(), "feature"],
        );

        // Then on a new branch with no commit, which keeps that one's files.
        for orphan in [false, true] {
            if orphan {
                profile.git(&branch, &["checkout", "-q", "--orphan", "new"]);
            }
            let (table, notes) = profile.printed(&branch);

            assert!(table.contains("example"), "{table}");
            assert!(
                notes.contains("Codex runs none of its plugins' hooks"),
                "remote: {remote}, orphan: {orphan}: {notes}"
            );
        }
    }
}

#[test]
fn a_project_whose_only_plugin_has_a_name_tj_cannot_hold_reads_no_marketplace() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["my_tool@acme"]);

    let (table, notes) = profile.printed(&root);

    assert!(table.contains("selects no plugins"), "{table}");
    assert!(notes.contains("can't pin my_tool@acme"), "{notes}");
    assert_eq!(profile.github.requests("/"), [0; 0]);
}

#[test]
fn a_plugin_the_marketplace_gives_no_pin_is_left_to_the_client_and_named() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["loose@acme", "my_tool@acme"]);
    profile.github.manifest(
        MARKETPLACE,
        r#"{"name": "acme", "plugins": [
            {"name": "example", "source": "./plugins/example"},
            {"name": "my_tool", "source": "./plugins/my_tool"},
            {"name": "loose", "source": {"source": "github", "repo": "acme/loose"},
             "dependencies": ["example"]}]}"#,
    );

    let (table, notes) = profile.printed(&root);

    // A plugin in the marketplace's own repository is pinned at the marketplace's commit.
    assert!(
        table.contains(MARKETPLACE) && table.contains("needed by loose"),
        "{table}"
    );
    assert_eq!(profile.selected(&root), ["example"]);
    assert!(
        notes.contains("can't pin loose@acme, since its entry names no commit"),
        "{notes}"
    );
    assert!(notes.contains("can't pin my_tool@acme"), "{notes}");
}

#[test]
fn an_old_branch_loads_the_default_branchs_selection_and_its_own_additions() {
    let profile = Profile::new();
    let main = profile.repository("project");
    main.enable(&["example@old", "gamma@acme"]);
    profile.commit(&main);
    let old = profile.worktree(&main, "old");
    main.enable(&["example@acme", "gamma@acme", "alpha@acme"]);
    profile.commit(&main);
    // The branch adds two plugins, one from another marketplace, and removes `gamma`.
    old.enable(&["example@old", "omega@acme", "kappa@elsewhere"]);

    for committed in [false, true] {
        if committed {
            profile.commit(&old);
        }

        let (_, left_out) = profile.printed(&old);

        assert_eq!(
            profile.selected(&old),
            ["alpha", "example", "gamma", "omega"]
        );
        assert_eq!(left_out.lines().count(), 1, "{left_out}");
        assert!(left_out.contains("kappa@elsewhere"), "{left_out}");
    }
}

#[test]
fn an_uncommitted_removal_waits_for_the_merge_and_an_addition_does_not() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["example@acme"]);
    profile.commit(&root);

    root.enable(&["omega@acme"]);

    assert_eq!(profile.selected(&root), ["example", "omega"]);
}

#[test]
fn a_repository_without_commits_uses_the_checkouts_selection() {
    let profile = Profile::new();
    let root = profile.repository("new");
    root.enable(&["example@acme"]);

    assert_eq!(profile.selected(&root), ["example"]);
}

#[test]
fn a_branch_with_a_history_of_its_own_adds_all_it_enables() {
    let profile = Profile::new();
    let main = profile.repository("project");
    main.enable(&["example@acme"]);
    profile.commit(&main);
    let apart = profile.worktree(&main, "apart");
    profile.git(&apart, &["switch", "-q", "--orphan", "unrelated"]);
    apart.enable(&["omega@acme"]);
    assert_eq!(profile.selected(&apart), ["example", "omega"]);

    profile.commit(&apart);

    assert_eq!(profile.selected(&apart), ["example", "omega"]);
}

#[test]
fn the_remotes_default_branch_counts_unless_the_local_one_already_holds_it() {
    let profile = Profile::new();
    let upstream = profile.repository("upstream");
    upstream.enable(&["example@acme"]);
    profile.commit(&upstream);
    let clone = profile.path("clone");
    profile.git(profile.home.path(), &["clone", "-q", "upstream", "clone"]);
    let selected_by = |directory: &Path| profile.printed(directory).0;

    // The local branch is behind.
    upstream.enable(&["example@acme", "alpha@acme"]);
    profile.commit(&upstream);
    profile.git(&clone, &["fetch", "-q"]);
    assert_eq!(profile.selected(&clone), ["alpha", "example"]);
    assert!(selected_by(&clone).contains("at origin/main"));

    // The local branch holds a removal that isn't pushed yet.
    profile.git(&clone, &["merge", "-q", "--ff-only", "origin/main"]);
    clone.enable(&["example@acme"]);
    profile.commit(&clone);
    assert_eq!(profile.selected(&clone), ["example"]);
    assert!(selected_by(&clone).contains("at main\n"));
    let feature = profile.worktree(&clone, "feature");
    assert_eq!(profile.selected(&feature), ["example"]);

    // The two have diverged, so the local branch no longer holds the remote's.
    upstream.enable(&["example@acme", "alpha@acme", "omega@acme"]);
    profile.commit(&upstream);
    profile.git(&clone, &["fetch", "-q"]);
    assert_eq!(profile.selected(&feature), ["alpha", "example", "omega"]);
}

#[test]
fn the_default_is_origins_or_the_only_remotes_or_else_the_primary_worktrees() {
    let profile = Profile::new();
    let upstream = profile.repository("upstream");
    upstream.enable(&["example@acme"]);
    profile.commit(&upstream);
    let fork = profile.repository("fork");
    fork.enable(&["omega@acme"]);
    profile.commit(&fork);
    profile.git(
        profile.home.path(),
        &["clone", "-q", "-o", "company", "upstream", "clone"],
    );
    let clone = profile.path("clone");
    let branch = profile.worktree(&clone, "feature");
    clone.enable(&["alpha@acme"]);
    profile.commit(&clone);
    profile.git(&branch, &["merge", "-q", "--ff-only", "main"]);

    // One remote: its default branch, which the local `main` holds with its own commit.
    assert_eq!(profile.selected(&branch), ["alpha"]);

    // A second remote, neither named `origin`: the primary worktree's commit.
    profile.git(&clone, &["remote", "add", "other", "../fork"]);
    profile.git(&clone, &["fetch", "-q", "other"]);
    profile.git(&clone, &["remote", "set-head", "other", "main"]);
    assert_eq!(profile.selected(&branch), ["alpha"]);
    let (table, notes) = profile.printed(&branch);
    assert!(table.contains("at main-worktree/HEAD"), "{table}");
    // That is a guess, which vouches for no plugin's hooks.
    assert!(
        notes.contains("Codex runs none of its plugins' hooks"),
        "{notes}"
    );

    // `origin` wins over the others.
    profile.git(&clone, &["remote", "rename", "other", "origin"]);
    assert_eq!(profile.selected(&branch), ["alpha", "omega"]);
    let (table, notes) = profile.printed(&branch);
    assert!(table.contains("at origin/main"), "{table}");
    assert!(!notes.contains("hooks"), "{notes}");

    // A `HEAD` that names no branch names no default, so `company`'s is the only one left.
    let commit = "refs/remotes/origin/main";
    let head = "refs/remotes/origin/HEAD";
    profile.git(&clone, &["update-ref", "--no-deref", head, commit]);
    assert_eq!(profile.selected(&branch), ["alpha"]);
    assert!(profile.printed(&branch).0.contains("at main\n"));
}

#[test]
fn a_remote_head_that_names_a_gone_branch_is_refused_with_the_repair() {
    for single_branch in [false, true] {
        let profile = Profile::new();
        let upstream = profile.repository("upstream");
        upstream.enable(&["example@acme"]);
        profile.commit(&upstream);
        let url = Url::from_directory_path(&upstream).unwrap();
        let mut clone = vec!["clone", "-q", url.as_str(), "clone"];
        if single_branch {
            clone.push("--single-branch");
        }
        profile.git(profile.home.path(), &clone);
        let clone = profile.path("clone");
        let feature = profile.worktree(&clone, "feature");
        feature.enable(&["example@acme", "omega@acme"]);
        profile.commit(&feature);
        // The remote renames its default branch, and a prune removes the old one.
        profile.git(&upstream, &["branch", "-m", "trunk"]);
        profile.git(&clone, &["remote", "prune", "origin"]);

        let refusal = profile.refusal(&feature);

        for part in [
            "refs/remotes/origin/HEAD names refs/remotes/origin/main",
            "`git fetch origin`",
            "`git remote set-head origin --auto`",
            // Double quotes reach Git as `*` from cmd.exe too, which keeps single ones.
            "`git remote set-branches origin \"*\"` first",
        ] {
            assert!(refusal.contains(part), "{part}: {refusal}");
        }

        if single_branch {
            profile.git(&clone, &["remote", "set-branches", "origin", "*"]);
        }
        profile.git(&clone, &["fetch", "-q", "origin"]);
        profile.git(&clone, &["remote", "set-head", "origin", "--auto"]);
        assert_eq!(profile.selected(&feature), ["example", "omega"]);
    }
}

#[test]
fn a_remote_with_a_slash_in_its_name_has_a_default_branch() {
    let profile = Profile::new();
    let upstream = profile.repository("upstream");
    upstream.enable(&["example@acme"]);
    profile.commit(&upstream);
    profile.git(
        profile.home.path(),
        &["clone", "-q", "-o", "team/fork", "upstream", "clone"],
    );
    let clone = profile.path("clone");
    profile.git(&clone, &["switch", "-q", "-c", "feature"]);
    profile.git(&clone, &["branch", "-q", "-D", "main"]);
    clone.enable(&["omega@acme"]);
    profile.commit(&clone);

    let (table, _) = profile.printed(&clone);

    assert_eq!(profile.selected(&clone), ["example", "omega"]);
    assert!(table.contains("at team/fork/main"), "{table}");
}

#[test]
fn a_partial_clone_missing_a_settings_file_says_how_to_fetch_it() {
    let profile = Profile::new();
    let upstream = profile.repository("upstream");
    upstream.enable(&["example@acme"]);
    profile.commit(&upstream);
    profile.git(&upstream, &["config", "uploadpack.allowFilter", "true"]);
    profile.git(
        &upstream,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let url = Url::from_directory_path(&upstream).unwrap();
    profile.git(
        profile.home.path(),
        &["clone", "-q", "--filter=blob:none", url.as_str(), "clone"],
    );
    let clone = profile.path("clone");
    // The default branch moves, and a fetch brings the commit without its files' contents.
    upstream.enable(&["example@acme", "alpha@acme"]);
    profile.commit(&upstream);
    profile.git(&clone, &["fetch", "-q"]);
    let commit = profile.git(&clone, &["rev-parse", "origin/main"]);

    for file in [".claude/settings.json", ".codex/config.toml"] {
        let wanted = format!("{}:{file}", commit.trim_end());

        let refusal = profile.refusal(&clone);

        assert!(
            refusal.contains(&format!("`git show {wanted}` fetches it")),
            "{refusal}"
        );
        profile.git(&clone, &["show", &wanted]);
    }
    assert_eq!(profile.selected(&clone), ["alpha", "example"]);
}

#[test]
fn a_file_broken_where_the_branch_left_counts_as_enabling_nothing_there() {
    let profile = Profile::new();
    let main = profile.repository("project");
    main.join(".claude").join("settings.json").put("{");
    main.enable_codex(&["example@acme"]);
    profile.commit(&main);
    let old = profile.worktree(&main, "old");
    main.enable(&["example@acme", "alpha@acme"]);
    profile.commit(&main);
    old.enable(&["example@acme", "omega@acme"]);
    profile.commit(&old);

    let (_, notes) = profile.printed(&old);

    assert_eq!(profile.selected(&old), ["alpha", "example", "omega"]);
    assert!(
        notes.contains("could not read .claude/settings.json at ")
            && notes.contains("counts as holding nothing"),
        "{notes}"
    );
}

#[test]
fn a_remote_named_by_its_url_is_passed_over() {
    let profile = Profile::new();
    let upstream = profile.repository("upstream");
    upstream.enable(&["example@acme"]);
    profile.commit(&upstream);
    profile.git(profile.home.path(), &["clone", "-q", "upstream", "clone"]);
    let clone = profile.path("clone");
    // Git lists a remote for any setting under its name, such as one a partial fetch from a
    // URL writes.
    profile.git(
        &clone,
        &[
            "config",
            "remote.https://example.invalid/x.git.prune",
            "true",
        ],
    );

    let (table, _) = profile.printed(&clone);

    assert!(table.contains("at main\n"), "{table}");
}

#[test]
fn a_refusal_after_an_unreadable_old_file_names_that_file() {
    for (inherited, added, refused) in [
        // The clients differ, because only Claude counts `gamma` as the branch's own.
        ("gamma@acme", "gamma@acme", "gamma@acme is enabled in"),
        // Both add a plugin that the marketplace doesn't list.
        ("alpha@acme", "gone@acme", "no plugin gone"),
    ] {
        let profile = Profile::new();
        let main = profile.repository("project");
        main.join(".claude").join("settings.json").put("{");
        main.enable_codex(&["example@acme", inherited]);
        profile.commit(&main);
        let old = profile.worktree(&main, "old");
        main.enable(&["example@acme"]);
        profile.commit(&main);
        old.enable_claude(&["example@acme", added]);
        if added != inherited {
            old.enable_codex(&["example@acme", added]);
        }

        let refusal = profile.refusal(&old);

        assert!(
            refusal.contains(refused)
                && refusal.contains("could not read .claude/settings.json at "),
            "{refusal}"
        );
    }
}

#[test]
fn a_refusal_names_an_unreadable_old_file_only_where_it_could_be_the_cause() {
    let profile = Profile::new();
    let main = profile.repository("project");
    main.enable_claude(&["example@acme"]);
    main.join(".codex").join("config.toml").put("[");
    profile.commit(&main);
    let old = profile.worktree(&main, "old");
    main.enable(&["example@acme"]);
    profile.commit(&main);

    // Counting more Codex plugins as the branch's own can't make Codex lack one.
    old.enable_claude(&["example@acme", "alpha@acme"]);
    old.enable_codex(&["example@acme"]);
    let refusal = profile.refusal(&old);
    assert!(
        refusal.contains("alpha@acme is enabled in") && !refusal.contains("could not read"),
        "{refusal}"
    );

    // It can make Claude lack one.
    old.enable_claude(&["example@acme"]);
    old.enable_codex(&["example@acme", "alpha@acme"]);
    let refusal = profile.refusal(&old);
    assert!(
        refusal.contains("alpha@acme is enabled in")
            && refusal.contains("could not read .codex/config.toml at "),
        "{refusal}"
    );

    // The personal layer's mistakes have nothing to do with it.
    old.enable(&["example@acme"]);
    main.join(".git")
        .join("tjentic")
        .join("config.toml")
        .put("plugins = [\"example\"]\n");
    let refusal = profile.refusal(&old);
    assert!(
        refusal.contains("is not one plugin of one marketplace")
            && !refusal.contains("could not read"),
        "{refusal}"
    );
}

#[test]
fn a_broken_committed_file_is_refused_naming_it_and_the_commit() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.join(".claude").join("settings.json").put("{");
    profile.commit(&root);

    let refusal = profile.refusal(&root);

    assert!(
        refusal.contains(".claude/settings.json at main-worktree/HEAD"),
        "{refusal}"
    );
}

#[test]
fn another_marketplaces_identity_reaches_the_terminal_escaped() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["ru\\u001bst@elsewhere"]);

    let (_, left_out) = profile.printed(&root);

    assert!(left_out.contains(r"ru\u{1b}st@elsewhere"), "{left_out:?}");
    assert!(!left_out.contains('\u{1b}'), "{left_out:?}");
}

#[test]
fn the_directory_decides_the_repository_whatever_git_is_pointed_at() {
    let profile = Profile::new();
    let named = profile.repository("named");
    named.enable(&["example@acme"]);
    profile.commit(&named);
    let other = profile.repository("other");
    other.enable(&["omega@acme"]);
    profile.commit(&other);

    // As in a Git hook of the other repository.
    let output = profile
        .selection(&named)
        .env("GIT_DIR", other.join(".git"))
        .env("GIT_COMMON_DIR", other.join(".git"))
        .env("GIT_WORK_TREE", &other)
        .env("GIT_OBJECT_DIRECTORY", other.join(".git").join("objects"))
        .output()
        .unwrap();

    let table = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && table.contains("\nexample "),
        "{table}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!table.contains("omega"), "{table}");
}

#[test]
fn a_folder_outside_git_is_refused_by_name() {
    let profile = Profile::new();
    let folder = profile.path("plain");
    fs::create_dir(&folder).unwrap();

    let refusal = profile.refusal(&folder);

    assert!(refusal.contains(&folder.display().to_string()), "{refusal}");
}

#[test]
fn a_project_that_selects_nothing_needs_no_marketplace() {
    let profile = Profile::new();
    let root = profile.repository("project");
    profile.github.state().down = true;

    assert_eq!(profile.selected(&root), Vec::<String>::new());
}

#[test]
fn a_manifest_saved_with_a_byte_order_mark_is_read() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["example@acme"]);
    profile.github.manifest(
        "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
        &format!("\u{feff}{}", Profile::manifest()),
    );

    assert_eq!(profile.selected(&root), ["example"]);
}

#[test]
fn a_marketplace_tj_cannot_read_and_never_read_is_refused() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["example@acme"]);
    profile.github.state().manifests.clear();

    let refusal = profile.refusal(&root);

    assert!(
        refusal.contains("cannot read the acme marketplace, and TJ has never read it"),
        "{refusal}"
    );
}

#[test]
fn offline_the_pins_tj_last_read_are_used_and_named() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.enable(&["example@acme"]);
    profile.commit(&root);
    assert_eq!(profile.selected(&root), ["example"]);
    profile.github.state().down = true;

    let (table, notes) = profile.printed(&root);

    assert!(table.contains(&"6".repeat(40)), "{table}");
    assert!(
        notes.contains(&format!(
            "used the acme marketplace at {MARKETPLACE}, as TJ last read it"
        )),
        "{notes}"
    );
}

#[cfg(unix)]
#[test]
fn a_committed_link_in_place_of_a_settings_file_is_refused() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.join("shared.json").put("{}");
    fs::create_dir(root.join(".claude")).unwrap();
    std::os::unix::fs::symlink("../shared.json", root.join(".claude/settings.json")).unwrap();
    profile.commit(&root);
    let branch = profile.worktree(&root, "branch");
    fs::remove_file(branch.join(".claude/settings.json")).unwrap();

    let refusal = profile.refusal(&branch);

    assert!(
        refusal.contains(".claude/settings.json at main-worktree/HEAD")
            && refusal.contains(".claude/settings.json is a link"),
        "{refusal}"
    );
}

#[cfg(unix)]
#[test]
fn a_committed_link_in_place_of_a_settings_folder_is_refused_whatever_is_behind_it() {
    // Settings behind it, none, and a folder out of the repository.
    for (target, file) in [
        ("shared", "shared/settings.json"),
        ("shared", "shared/skill"),
        ("../outside", "../outside/settings.json"),
    ] {
        let profile = Profile::new();
        let main = profile.repository("project");
        main.join(file).put("{}");
        std::os::unix::fs::symlink(target, main.join(".claude")).unwrap();
        profile.commit(&main);
        let branch = profile.worktree(&main, "branch");
        fs::remove_file(branch.join(".claude")).unwrap();

        let refusal = profile.refusal(&branch);

        assert!(
            refusal.contains(".claude/settings.json at main-worktree/HEAD")
                && refusal.contains(": .claude is a link"),
            "{target}: {refusal}"
        );
    }
}

#[test]
fn a_committed_submodule_in_place_of_a_settings_folder_is_refused() {
    let profile = Profile::new();
    let main = profile.repository("project");
    profile.commit(&main);
    let commit = profile.git(&main, &["rev-parse", "HEAD"]);
    let entry = format!("160000,{},.claude", commit.trim_end());
    profile.git(&main, &["update-index", "--add", "--cacheinfo", &entry]);
    profile.git(&main, &["commit", "-q", "-m", "Add a submodule"]);
    let branch = profile.worktree(&main, "branch");

    let refusal = profile.refusal(&branch);

    assert!(
        refusal.contains(".claude/settings.json at main-worktree/HEAD")
            && refusal.contains(": .claude is a link or a submodule"),
        "{refusal}"
    );
}

#[test]
fn a_file_in_place_of_a_settings_folder_is_refused() {
    // As a checkout without symbolic link support writes a link.
    let profile = Profile::new();
    let root = profile.repository("project");
    root.join(".claude").put(".agents");

    let refusal = profile.refusal(&root);

    assert!(
        refusal.contains(".claude is a file where a folder belongs"),
        "{refusal}"
    );
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_a_checkouts_settings_is_refused_by_name() {
    for (link, target) in [
        (".claude", "outside"),
        (".claude", "outside/empty"),
        (".claude/settings.json", "outside/settings.json"),
        (".codex/config.toml", "missing"),
    ] {
        let profile = Profile::new();
        profile.path("outside/settings.json").put("{}");
        fs::create_dir(profile.path("outside/empty")).unwrap();
        let root = profile.repository("project");
        let path = root.join(link);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(profile.path(target), &path).unwrap();

        let refusal = profile.refusal(&root);

        assert!(
            refusal.contains(&format!("{link} is a symbolic link")),
            "{target}: {refusal}"
        );
    }
}

#[test]
fn a_file_in_place_of_the_personal_layers_folder_is_refused() {
    let profile = Profile::new();
    let root = profile.repository("project");
    root.join(".git").join("tjentic").put("settings");

    let refusal = profile.refusal(&root);

    assert!(
        refusal.contains(&shown("tjentic", "config.toml"))
            && refusal.contains("tjentic is a file where a folder belongs"),
        "{refusal}"
    );
}

#[cfg(unix)]
#[test]
fn a_broken_link_in_place_of_the_personal_layer_is_refused() {
    let profile = Profile::new();
    let root = profile.repository("project");
    let link = root.join(".git/tjentic/config.toml");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(profile.path("missing"), &link).unwrap();

    let refusal = profile.refusal(&root);

    assert!(
        refusal.contains("symbolic link to a missing target")
            && refusal.contains(".git/tjentic/config.toml"),
        "{refusal}"
    );
}
