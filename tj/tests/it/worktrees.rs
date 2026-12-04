//! A repository's worktrees, read and restored with real Git on real folders.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use tj_listener::{
    domain::session::ports::{Folder, Repositories, Restoration, RestoreError, Worktrees},
    worktree::repository::{Places, Repository},
};

/// Whether two paths name one place, though the folder of either may be gone.
fn same_place(left: &Path, right: &Path) -> bool {
    let resolve = |path: &Path| match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => parent.canonicalize().map(|parent| parent.join(name)).ok(),
        _ => None,
    };
    resolve(left).is_some() && resolve(left) == resolve(right)
}

/// `git` in `directory`, which may fail: its output.
fn git_output(directory: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .arg("-C")
        .arg(directory)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .unwrap()
}

/// `path`, resolved, without the `\\?\` prefix Windows adds, which Git can't use.
fn plain(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap()
}

/// The branch the worktree at `folder` holds.
fn branch_of(repository: &Repository, folder: &Path) -> Option<String> {
    match repository.inspect(folder).unwrap() {
        Folder::Worktree(checkout) => checkout.branch,
        other => panic!("{other:?}"),
    }
}

/// A worktree on a new branch `name`, at `folder`.
fn add(primary: &Path, folder: &Path, name: &str) {
    git(
        primary,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            name,
            folder.to_str().unwrap(),
        ],
    );
}

/// A repository with one commit and a `.worktrees` folder, and the folder it sits in.
fn repository(root: &Path) -> PathBuf {
    let primary = root.join("primary");
    std::fs::create_dir(&primary).unwrap();
    std::fs::create_dir(primary.join(".worktrees")).unwrap();
    git(&primary, &["init", "-q"]);
    git(
        &primary,
        &["commit", "-q", "--allow-empty", "-m", "Initial"],
    );
    plain(&primary)
}

#[test]
fn only_a_registered_worktree_is_restored_and_a_forgotten_folder_is_told_so() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let repository = Repository::discover(&primary).unwrap();
    // A deleted nested repository or submodule, a folder under `.worktrees/` Git forgot and one
    // beside the checkout are no worktree Git registers.
    for elsewhere in [
        primary.join("vendor/lib"),
        primary.join(".worktrees/forgotten"),
        primary.parent().unwrap().join("primary.worktrees/old"),
        primary.parent().unwrap().join("unrelated"),
    ] {
        assert_eq!(
            repository.restore(&elsewhere).unwrap(),
            Restoration::Forgotten
        );
        assert!(!elsewhere.exists(), "{}", elsewhere.display());
    }
    // A folder Git registers a worktree at is its own, wherever it is, though it is gone.
    let registered = tmp.path().join("registered-elsewhere");
    add(&primary, &registered, "topic");
    std::fs::remove_dir_all(&registered).unwrap();
    assert_eq!(
        repository.restore(&registered).unwrap(),
        Restoration::Restored
    );
    assert_eq!(
        branch_of(&repository, &registered).as_deref(),
        Some("topic")
    );
}

fn git(directory: &Path, args: &[&str]) {
    let output = git_output(directory, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
}

#[test]
fn a_registration_that_is_locked_is_refused_and_one_that_is_not_is_restored() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let folder = primary.join(".worktrees/topic");
    add(&primary, &folder, "topic");
    git(&primary, &["worktree", "lock", folder.to_str().unwrap()]);
    std::fs::remove_dir_all(&folder).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    let error = repository.restore(&folder).unwrap_err();
    assert!(matches!(error, RestoreError::Locked(_)), "{error}");
    assert!(!folder.exists());
    git(&primary, &["worktree", "unlock", folder.to_str().unwrap()]);
    assert_eq!(repository.restore(&folder).unwrap(), Restoration::Restored);
}

#[test]
fn two_missing_worktrees_outside_worktrees_are_both_restored_in_one_run() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    // Registered worktrees elsewhere, as under a temporary folder a reboot clears.
    let first = plain(tmp.path()).join("elsewhere-a");
    let second = plain(tmp.path()).join("elsewhere-b");
    add(&primary, &first, "first");
    add(&primary, &second, "second");
    std::fs::remove_dir_all(&first).unwrap();
    std::fs::remove_dir_all(&second).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    assert_eq!(repository.restore(&first).unwrap(), Restoration::Restored);
    // Restoring the first left the second's registration for its own turn.
    assert_eq!(repository.restore(&second).unwrap(), Restoration::Restored);
    assert_eq!(branch_of(&repository, &first).as_deref(), Some("first"));
    assert_eq!(branch_of(&repository, &second).as_deref(), Some("second"));
}

/// A repository where `rebasing` is stopped on a conflict while rebasing `topic`, so Git lists
/// it as detached, and `gone` held `topic` and then switched away from it. Returns both folders.
fn rebase_holding_topic(primary: &Path) -> (PathBuf, PathBuf) {
    let gone = primary.join(".worktrees/gone");
    add(primary, &gone, "topic");
    git(&gone, &["switch", "-q", "-c", "elsewhere"]);
    let rebasing = primary.join(".worktrees/rebasing");
    git(
        primary,
        &["worktree", "add", "-q", rebasing.to_str().unwrap(), "topic"],
    );
    std::fs::write(rebasing.join("f"), "topic").unwrap();
    git(&rebasing, &["add", "f"]);
    git(&rebasing, &["commit", "-q", "-m", "On topic"]);
    std::fs::write(primary.join("f"), "main").unwrap();
    git(primary, &["add", "f"]);
    git(primary, &["commit", "-q", "-m", "On main"]);
    // The rebase stops on a conflict, and the worktree is listed as detached, not on `topic`.
    let stopped = git_output(&rebasing, &["rebase", "main"]);
    assert!(!stopped.status.success(), "{stopped:?}");
    (gone, rebasing)
}

/// The folders Git registers, by `worktree list`.
fn registered(primary: &Path) -> String {
    let listed = git_output(primary, &["worktree", "list", "--porcelain"]);
    String::from_utf8_lossy(&listed.stdout).into_owned()
}

#[test]
fn a_registered_folder_deleted_beside_a_rebase_keeps_its_registration_and_what_it_held() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let (gone, _) = rebase_holding_topic(&primary);
    std::fs::remove_dir_all(&gone).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    let before = registered(&primary);
    assert_eq!(repository.restore(&gone).unwrap(), Restoration::Restored);
    // It comes back on what it held, `elsewhere`, and never on the recorded `topic`.
    assert_eq!(branch_of(&repository, &gone).as_deref(), Some("elsewhere"));
    assert_eq!(registered(&primary).matches("worktree ").count(), 3);
    assert!(registered(&primary).contains("branch refs/heads/elsewhere"));
    assert!(before.contains("prunable"), "{before}");
    assert!(!registered(&primary).contains("prunable"));
}

#[test]
fn a_registered_folder_comes_back_on_its_own_branch_with_its_staged_files() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let folder = primary.join(".worktrees/topic");
    add(&primary, &folder, "topic");
    std::fs::write(folder.join("kept"), "committed").unwrap();
    git(&folder, &["add", "kept"]);
    git(&folder, &["commit", "-q", "-m", "Kept"]);
    git(&folder, &["switch", "-q", "-c", "topic-2"]);
    std::fs::create_dir(folder.join("dir")).unwrap();
    std::fs::write(folder.join("dir/staged"), "staged").unwrap();
    git(&folder, &["add", "dir/staged"]);
    std::fs::write(folder.join("untracked"), "gone").unwrap();
    let repository = Repository::discover(&primary).unwrap();
    let Folder::Worktree(before) = repository.inspect(&folder).unwrap() else {
        panic!("not a worktree");
    };
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(repository.restore(&folder).unwrap(), Restoration::Restored);
    let Folder::Worktree(after) = repository.inspect(&folder).unwrap() else {
        panic!("not a worktree");
    };
    // The same worktree, on the branch it moved to, with what the index held.
    assert_eq!(after, before);
    assert_eq!(after.branch.as_deref(), Some("topic-2"));
    assert_eq!(
        std::fs::read_to_string(folder.join("kept")).unwrap(),
        "committed"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("dir/staged")).unwrap(),
        "staged"
    );
    assert!(!folder.join("untracked").exists());
    assert_eq!(registered(&primary).matches("worktree ").count(), 2);
}

#[test]
fn a_detached_registered_folder_comes_back_detached_with_its_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let folder = primary.join(".worktrees/detached");
    git(
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            folder.to_str().unwrap(),
        ],
    );
    git(
        &folder,
        &["commit", "-q", "--allow-empty", "-m", "Only here"],
    );
    let tip = git_output(&folder, &["rev-parse", "HEAD"]).stdout;
    std::fs::remove_dir_all(&folder).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    assert_eq!(repository.restore(&folder).unwrap(), Restoration::Restored);
    assert_eq!(branch_of(&repository, &folder), None);
    assert_eq!(git_output(&folder, &["rev-parse", "HEAD"]).stdout, tip);
}

#[test]
fn a_registered_folder_whose_index_is_mid_merge_is_refused_with_nothing_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let (_, rebasing) = rebase_holding_topic(&primary);
    let before = registered(&primary);
    std::fs::remove_dir_all(&rebasing).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    let error = repository.restore(&rebasing).unwrap_err();
    assert!(matches!(error, RestoreError::Unmerged(_)), "{error}");
    assert!(!rebasing.exists());
    // Git still registers it, and its rebase state is where it was.
    let after = registered(&primary);
    assert_eq!(
        after.matches("worktree ").count(),
        before.matches("worktree ").count()
    );
    let administrative = primary.join(".git/worktrees/rebasing");
    assert!(administrative.join("rebase-merge").exists());
}

#[test]
fn a_folder_is_held_by_the_repository_whose_git_folder_it_shares_named_by_a_checkout_that_is_not_bare()
 {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    // A bare repository holds no checkout, so its first worktree stands in.
    let bare = plain(tmp.path()).join("bare.git");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            "--bare",
            primary.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    let linked = plain(tmp.path()).join("linked");
    git(
        &bare,
        &["worktree", "add", "-q", linked.to_str().unwrap(), "HEAD"],
    );
    let repository = Repository::discover(&primary).unwrap();
    let held = Places::new(tmp.path()).holding(&linked);
    assert_eq!(held.checkout(), Some(plain(&linked)));
    // A folder of the repository itself is another repository than the bare clone.
    assert_ne!(Places::new(tmp.path()).holding(&primary).key(), held.key());
    assert_eq!(
        Places::new(tmp.path()).holding(&primary).key(),
        repository.key()
    );
    // A checkout in the folder, or below it, is one the folder covers; one outside it is not.
    assert!(held.has_checkout_under(tmp.path()));
    assert!(!held.has_checkout_under(&primary));
    // A folder no repository holds is held by none, and a deleted worktree in the layout is
    // held by the repository whose checkout it was beside.
    assert_eq!(Places::new(tmp.path()).holding(tmp.path()).key(), None);
    let deleted = primary.join(".worktrees/deleted");
    assert_eq!(
        Places::new(tmp.path()).holding(&deleted).key(),
        repository.key()
    );
}

#[test]
fn a_registration_with_a_relative_path_is_found_and_restored() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let folder = primary.join(".worktrees/relative");
    let added = git_output(
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            "--relative-paths",
            "-b",
            "relative",
            folder.to_str().unwrap(),
        ],
    );
    if !added.status.success() {
        // A Git older than 2.48 has no relative paths to read.
        eprintln!("skipped: {}", String::from_utf8_lossy(&added.stderr));
        return;
    }
    let gitdir = std::fs::read_to_string(primary.join(".git/worktrees/relative/gitdir")).unwrap();
    assert!(Path::new(gitdir.trim_end()).is_relative(), "{gitdir}");
    std::fs::remove_dir_all(&folder).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    assert_eq!(repository.restore(&folder).unwrap(), Restoration::Restored);
    assert_eq!(branch_of(&repository, &folder).as_deref(), Some("relative"));
    // Its `.git` file is in the form the registration has, so the two point at each other.
    let pointer = std::fs::read_to_string(folder.join(".git")).unwrap();
    assert!(pointer.starts_with("gitdir: ../"), "{pointer}");
}

#[test]
fn what_an_earlier_restore_left_beside_the_folder_is_replaced_and_never_the_worktree() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let folder = primary.join(".worktrees/topic");
    add(&primary, &folder, "topic");
    std::fs::write(folder.join("kept"), "committed").unwrap();
    git(&folder, &["add", "kept"]);
    std::fs::remove_dir_all(&folder).unwrap();
    // A run cut off while it wrote its files left half a folder beside the worktree's place.
    let leftover = primary.join(".worktrees/topic.tj-restoring");
    std::fs::create_dir(&leftover).unwrap();
    std::fs::write(leftover.join("stale"), "half").unwrap();
    let repository = Repository::discover(&primary).unwrap();
    assert_eq!(repository.inspect(&folder).unwrap(), Folder::Missing);
    assert_eq!(repository.restore(&folder).unwrap(), Restoration::Restored);
    assert!(!leftover.exists());
    assert!(!folder.join("stale").exists());
    assert_eq!(
        std::fs::read_to_string(folder.join("kept")).unwrap(),
        "committed"
    );
}

#[test]
fn nothing_is_written_where_the_folder_that_would_hold_it_is_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    // A registered worktree whose whole parent is gone, as when a drive is not mounted.
    let parent = plain(tmp.path()).join("drive");
    std::fs::create_dir(&parent).unwrap();
    let registered = parent.join("registered");
    add(&primary, &registered, "registered");
    std::fs::remove_dir_all(&parent).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    let error = repository.restore(&registered).unwrap_err();
    assert!(matches!(error, RestoreError::NoParent(_)), "{error}");
    assert!(!parent.exists());
}

#[test]
fn restoring_one_worktree_leaves_another_stale_registration_and_its_folder_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let restored = primary.join(".worktrees/restored");
    let stale = primary.join(".worktrees/stale");
    add(&primary, &restored, "restored");
    add(&primary, &stale, "stale");
    std::fs::remove_dir_all(&restored).unwrap();
    std::fs::remove_dir_all(&stale).unwrap();
    // Git still registers `stale`, and its path holds an unrelated plain folder now.
    std::fs::create_dir(&stale).unwrap();
    std::fs::write(stale.join("mine"), "not a worktree").unwrap();
    let repository = Repository::discover(&primary).unwrap();
    assert_eq!(
        repository.restore(&restored).unwrap(),
        Restoration::Restored
    );
    // Git's own repair would have written a `.git` file into it.
    assert!(!stale.join(".git").exists());
    assert_eq!(
        std::fs::read_to_string(stale.join("mine")).unwrap(),
        "not a worktree"
    );
    assert_eq!(
        branch_of(&repository, &restored).as_deref(),
        Some("restored")
    );
}

#[test]
fn a_worktree_moved_by_hand_is_reported_where_it_went_and_nothing_is_written_at_its_old_path() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let old = primary.join(".worktrees/a");
    let new = primary.join(".worktrees/b");
    add(&primary, &old, "topic");
    std::fs::write(new.parent().unwrap().join("note"), "unrelated").unwrap();
    // `mv .worktrees/a .worktrees/b`, with no `git worktree repair`.
    std::fs::rename(&old, &new).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    let error = repository.restore(&old).unwrap_err();
    assert!(
        matches!(&error, RestoreError::Moved(at) if same_place(at, &new)),
        "{error}"
    );
    assert!(error.to_string().contains("git worktree repair"), "{error}");
    assert!(!old.exists());
    // What was found is untouched, and still registered under its old path.
    assert_eq!(
        std::fs::read_to_string(new.join(".git"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    assert!(registered(&primary).contains("worktrees/a"));
}

#[test]
fn the_repair_command_for_a_moved_worktree_is_quoted_for_a_shell() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let old = primary.join(".worktrees/a");
    let new = primary.join(".worktrees/b c; echo");
    add(&primary, &old, "topic");
    std::fs::rename(&old, &new).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    let error = repository.restore(&old).unwrap_err();
    // Pasted into a shell, the path is one word, and not a command after a semicolon.
    let said = error.to_string();
    let quote = if cfg!(windows) { '"' } else { '\'' };
    assert!(
        said.contains(&format!("git worktree repair {quote}")),
        "{said}"
    );
    assert!(said.ends_with(&format!("b c; echo{quote}`")), "{said}");
    assert!(!said.contains(r"\\?\"), "{said}");
}
