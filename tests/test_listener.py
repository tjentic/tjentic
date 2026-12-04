import os
import subprocess
import sysconfig
from pathlib import Path
from uuid import uuid4

from tjentic.listener import Worktree


def test_linked_worktree_matches_existing_python_bindings(tmp_path: Path) -> None:
    primary = tmp_path / "primary"
    subprocess.run(["git", "init", "-q", primary], check=True)
    subprocess.run(
        [
            "git",
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "first",
        ],
        cwd=primary,
        check=True,
    )
    linked = tmp_path / "linked café"
    subprocess.run(
        ["git", "worktree", "add", "--detach", linked], cwd=primary, check=True
    )
    nested = linked / "component"
    nested.mkdir()
    tree = Worktree.discover(nested)
    git_dir = Path(
        subprocess.check_output(
            ["git", "rev-parse", "--absolute-git-dir"],
            cwd=linked,
            text=True,
            encoding="utf-8",
        ).rstrip("\n")
    )
    previous = git_dir.stat()
    assert tree == Worktree(
        linked.resolve(), git_dir, str(previous.st_dev), str(previous.st_ino)
    )
    assert tree.git_dir != Worktree.discover(primary).git_dir


def test_installed_status_and_finish_reach_the_listener_with_tjs_state(
    tmp_path: Path,
) -> None:
    repository = tmp_path / "repository"
    subprocess.run(["git", "init", "-q", repository], check=True)
    state = tmp_path / "state"
    environment = {
        **os.environ,
        "XDG_STATE_HOME": str(state),
        "LOCALAPPDATA": str(state),
    }
    environment.pop("GH_REPO", None)
    tj = Path(sysconfig.get_path("scripts")) / ("tj.exe" if os.name == "nt" else "tj")

    # No remote, so `gh` can't name a repository and the look says so.
    status = subprocess.run(
        [tj, "status"],
        cwd=repository,
        env=environment,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    assert status.returncode == 0, status.stderr
    assert "Couldn't ask GitHub" in status.stdout
    assert (state / "tjentic" / "workflows.sqlite3").is_file()

    session = f"claude:{uuid4()}"
    finish = subprocess.run(
        [tj, "finish", session, "--summary", "Done"],
        cwd=repository,
        env=environment,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    assert finish.returncode == 1
    assert f"session {session} is not recorded" in finish.stderr
