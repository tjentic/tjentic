//! A repository's worktrees, read and recreated with real Git on real folders.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use tj_listener::{
    domain::session::ports::{Folder, RecreateError, Recreation, RestoreError, Worktrees},
    worktree::repository::Repository,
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
    let resolved = path.canonicalize().unwrap();
    match resolved
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
    {
        Some(text) => PathBuf::from(text),
        None => resolved,
    }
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
fn a_missing_worktree_is_recreated_from_its_local_branch_and_the_branch_stays_put() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let folder = primary.join(".worktrees/topic");
    git(
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "topic",
            folder.to_str().unwrap(),
        ],
    );
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "Work"]);
    let tip = Command::new("git")
        .arg("-C")
        .arg(&primary)
        .args(["rev-parse", "topic"])
        .output()
        .unwrap()
        .stdout;
    std::fs::remove_dir_all(&folder).unwrap();
    // Git has forgotten the folder, as it does once it prunes.
    git(&primary, &["worktree", "prune"]);
    let repository = Repository::discover(&primary).unwrap();
    assert_eq!(repository.inspect(&folder).unwrap(), Folder::Missing);
    assert_eq!(repository.restore(&folder).unwrap(), None);
    assert_eq!(
        repository.recreate(&folder, "topic").unwrap(),
        Recreation::Local("topic".to_owned())
    );
    assert_eq!(branch_of(&repository, &folder), Some("topic".to_owned()));
    let after = Command::new("git")
        .arg("-C")
        .arg(&primary)
        .args(["rev-parse", "topic"])
        .output()
        .unwrap()
        .stdout;
    assert_eq!(tip, after);
}

#[test]
fn a_branch_held_by_a_worktree_that_exists_is_not_checked_out_twice() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let held = primary.join(".worktrees/held");
    git(
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "topic",
            held.to_str().unwrap(),
        ],
    );
    let repository = Repository::discover(&primary).unwrap();
    let error = repository
        .recreate(&primary.join(".worktrees/other"), "topic")
        .unwrap_err();
    assert!(matches!(error, RecreateError::CheckedOut { .. }), "{error}");
}

#[test]
fn a_branch_held_by_a_registered_worktree_is_never_checked_out_again_whatever_its_state() {
    for lock in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let primary = repository(tmp.path());
        let held = primary.join(".worktrees/held");
        add(&primary, &held, "topic");
        if lock {
            git(&primary, &["worktree", "lock", held.to_str().unwrap()]);
        }
        // Its folder is gone, as when its drive is unmounted, and Git still registers it.
        std::fs::remove_dir_all(&held).unwrap();
        let repository = Repository::discover(&primary).unwrap();
        let other = primary.join(".worktrees/other");
        let error = repository.recreate(&other, "topic").unwrap_err();
        assert!(
            matches!(&error, RecreateError::CheckedOut { at, .. } if same_place(at, &held)),
            "locked: {lock}: {error}"
        );
        assert!(!other.exists(), "locked: {lock}");
        // Its own folder is written again where Git registers it, unless the registration is
        // locked.
        let restored = repository.restore(&held);
        assert_eq!(restored.is_err(), lock, "{restored:?}");
    }
}

#[test]
fn only_a_registered_worktree_or_a_folder_under_worktrees_is_recreated() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    git(&primary, &["branch", "feature"]);
    let repository = Repository::discover(&primary).unwrap();
    // A deleted nested repository or submodule is not a worktree of this one.
    for elsewhere in [
        primary.join("vendor/lib"),
        primary.join(".worktrees/nested/deeper"),
        primary.parent().unwrap().join("unrelated"),
    ] {
        assert_eq!(repository.restore(&elsewhere).unwrap(), None);
        let error = repository.recreate(&elsewhere, "feature").unwrap_err();
        assert!(matches!(error, RecreateError::NotItsOwn(_)), "{error}");
        assert!(!elsewhere.exists(), "{}", elsewhere.display());
    }
    // A folder Git registers a worktree at is its own, wherever it is, though it is gone.
    let registered = tmp.path().join("registered-elsewhere");
    add(&primary, &registered, "topic");
    std::fs::remove_dir_all(&registered).unwrap();
    assert_eq!(
        repository.restore(&registered).unwrap(),
        Some(Recreation::Restored)
    );
    assert_eq!(
        branch_of(&repository, &registered).as_deref(),
        Some("topic")
    );
    let placed = primary.join(".worktrees/new");
    assert_eq!(
        repository.recreate(&placed, "feature").unwrap(),
        Recreation::Local("feature".to_owned())
    );
    // The old sibling folder of a checkout is one TJ placed worktrees in too.
    git(&primary, &["branch", "older"]);
    let siblings = primary.parent().unwrap().join("primary.worktrees");
    std::fs::create_dir(&siblings).unwrap();
    assert_eq!(
        repository.recreate(&siblings.join("old"), "older").unwrap(),
        Recreation::Local("older".to_owned())
    );
}

#[test]
fn a_worktree_made_again_at_the_same_path_is_another_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let folder = primary.join(".worktrees/topic");
    add(&primary, &folder, "topic");
    let repository = Repository::discover(&primary).unwrap();
    let identity = |repository: &Repository| match repository.inspect(&folder).unwrap() {
        Folder::Worktree(checkout) => checkout.identity,
        other => panic!("{other:?}"),
    };
    let first = identity(&repository);
    assert_eq!(first, identity(&repository));
    std::fs::remove_dir_all(&folder).unwrap();
    git(&primary, &["worktree", "prune"]);
    std::thread::sleep(std::time::Duration::from_millis(50));
    add(&primary, &folder, "other");
    let second = identity(&repository);
    assert!(!first.is_same_as(&second), "{first:?} {second:?}");
}

#[cfg(unix)]
#[test]
fn a_worktree_is_made_in_a_partial_clone_by_fetching_the_files_it_lacks() {
    let tmp = tempfile::tempdir().unwrap();
    let upstream = repository(tmp.path());
    git(&upstream, &["config", "uploadpack.allowFilter", "true"]);
    git(
        &upstream,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    git(&upstream, &["switch", "-q", "-c", "fix/7"]);
    std::fs::write(upstream.join("only-here"), "contents the clone lacks").unwrap();
    git(&upstream, &["add", "only-here"]);
    git(&upstream, &["commit", "-q", "-m", "Add a file"]);
    git(&upstream, &["switch", "-q", "main"]);
    let clone = tmp.path().join("clone");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            &format!("file://{}", upstream.display()),
            clone.to_str().unwrap(),
        ],
    );
    let clone = plain(&clone);
    std::fs::create_dir(clone.join(".worktrees")).unwrap();
    let repository = Repository::discover(&clone).unwrap();
    let folder = clone.join(".worktrees/fix-7");
    assert_eq!(
        repository.recreate(&folder, "fix/7").unwrap(),
        Recreation::Remote("origin/fix/7".to_owned())
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("only-here")).unwrap(),
        "contents the clone lacks"
    );
}

#[test]
fn a_branch_that_exists_nowhere_is_not_invented() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let repository = Repository::discover(&primary).unwrap();
    let folder = primary.join(".worktrees/gone");
    let error = repository.recreate(&folder, "nowhere").unwrap_err();
    assert!(matches!(error, RecreateError::NoBranch(_)), "{error}");
    assert!(!folder.exists());
    assert!(matches!(
        repository.recreate(&folder, "--detach").unwrap_err(),
        RecreateError::NoBranch(_)
    ));
}

#[test]
fn a_remote_branch_becomes_a_tracking_local_one_and_other_folders_are_told_apart() {
    let tmp = tempfile::tempdir().unwrap();
    let upstream = repository(tmp.path());
    git(&upstream, &["branch", "fix/42"]);
    let clone = tmp.path().join("clone");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            upstream.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let clone = plain(&clone);
    std::fs::create_dir(clone.join(".worktrees")).unwrap();
    let repository = Repository::discover(&clone).unwrap();
    let folder = clone.join(".worktrees/fix-42");
    assert_eq!(
        repository.recreate(&folder, "fix/42").unwrap(),
        Recreation::Remote("origin/fix/42".to_owned())
    );
    assert_eq!(branch_of(&repository, &folder), Some("fix/42".to_owned()));
    // A plain folder, and another repository's worktree, are not this repository's.
    let plain = clone.join(".worktrees/plain");
    std::fs::create_dir_all(&plain).unwrap();
    assert_eq!(repository.inspect(&plain).unwrap(), Folder::Other);
    assert_eq!(repository.inspect(&upstream).unwrap(), Folder::Other);
    assert_eq!(
        repository.repository_of(&upstream.join(".worktrees/gone")),
        Some(upstream)
    );
    assert_eq!(repository.repository_of(&clone.join("anything")), None);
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
    assert_eq!(
        repository.restore(&folder).unwrap(),
        Some(Recreation::Restored)
    );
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
    assert_eq!(
        repository.restore(&first).unwrap(),
        Some(Recreation::Restored)
    );
    // Restoring the first left the second's registration for its own turn.
    assert_eq!(
        repository.restore(&second).unwrap(),
        Some(Recreation::Restored)
    );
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
fn a_branch_that_another_worktree_is_rebasing_is_not_checked_out_again() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let (gone, rebasing) = rebase_holding_topic(&primary);
    // Git has forgotten the deleted folder, so it is made again, and Git's own check refuses
    // `topic`, which the rebasing worktree holds.
    std::fs::remove_dir_all(&gone).unwrap();
    git(&primary, &["worktree", "prune"]);
    let repository = Repository::discover(&primary).unwrap();
    let error = repository.recreate(&gone, "topic").unwrap_err();
    assert!(matches!(error, RecreateError::Git { .. }), "{error}");
    assert!(!gone.exists());
    // The rebasing worktree was left as it was.
    assert!(registered(&primary).contains("rebasing"));
    assert!(rebasing.join("f").exists());
}

#[test]
fn a_registered_folder_deleted_beside_a_rebase_keeps_its_registration_and_what_it_held() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    let (gone, _) = rebase_holding_topic(&primary);
    std::fs::remove_dir_all(&gone).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    let before = registered(&primary);
    assert_eq!(
        repository.restore(&gone).unwrap(),
        Some(Recreation::Restored)
    );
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
    assert_eq!(
        repository.restore(&folder).unwrap(),
        Some(Recreation::Restored)
    );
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
    assert_eq!(
        repository.restore(&folder).unwrap(),
        Some(Recreation::Restored)
    );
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

#[cfg(unix)]
#[test]
fn a_worktree_that_git_made_and_then_failed_on_is_still_reported_as_made() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    git(&primary, &["branch", "topic"]);
    // A hook that refuses the checkout after Git has made the folder.
    let hooks = tmp.path().join("hooks");
    std::fs::create_dir(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(
        &primary,
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );
    let repository = Repository::discover(&primary).unwrap();
    let folder = primary.join(".worktrees/topic");
    let error = repository.recreate(&folder, "topic").unwrap_err();
    assert!(
        matches!(
            &error,
            RecreateError::Created { recreation, .. }
                if *recreation == Recreation::Local("topic".to_owned())
        ),
        "{error}"
    );
    assert!(folder.exists());
}

#[test]
fn another_repository_is_named_by_its_first_checkout_that_is_not_bare() {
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
    assert_eq!(repository.repository_of(&linked), Some(plain(&linked)));
    // A folder of the repository itself is not another repository.
    assert_eq!(repository.repository_of(&primary), None);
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
    assert_eq!(
        repository.restore(&folder).unwrap(),
        Some(Recreation::Restored)
    );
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
    assert_eq!(
        repository.restore(&folder).unwrap(),
        Some(Recreation::Restored)
    );
    assert!(!leftover.exists());
    assert!(!folder.join("stale").exists());
    assert_eq!(
        std::fs::read_to_string(folder.join("kept")).unwrap(),
        "committed"
    );
}

#[test]
fn nothing_is_made_where_the_folder_that_would_hold_it_is_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let primary = repository(tmp.path());
    // A registered worktree whose whole parent is gone, as when a drive is not mounted.
    let parent = plain(tmp.path()).join("drive");
    std::fs::create_dir(&parent).unwrap();
    let registered = parent.join("registered");
    add(&primary, &registered, "registered");
    std::fs::remove_dir_all(&parent).unwrap();
    // And a folder Git forgot, under a `.worktrees` that is not there.
    git(&primary, &["branch", "forgotten"]);
    let forgotten = primary.join(".worktrees/forgotten");
    std::fs::remove_dir(primary.join(".worktrees")).unwrap();
    let repository = Repository::discover(&primary).unwrap();
    let error = repository.restore(&registered).unwrap_err();
    assert!(matches!(error, RestoreError::NoParent(_)), "{error}");
    assert!(!parent.exists());
    let error = repository.recreate(&forgotten, "forgotten").unwrap_err();
    assert!(matches!(error, RecreateError::NoParent(_)), "{error}");
    assert!(!primary.join(".worktrees").exists());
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
        Some(Recreation::Restored)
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
