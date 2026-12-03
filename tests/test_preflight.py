import asyncio
import json
import sqlite3
import subprocess
import sys
import threading
from contextlib import closing
from pathlib import Path
from unittest.mock import MagicMock
from uuid import UUID

import pytest

from tjentic import standards
from tjentic.errors import TjenticError
from tjentic.listener import Worktree
from tjentic.watch.preflight import verify


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_offline_check_validates_the_exact_thread_directory_and_worktree_binding(
    tmp_path: Path,
) -> None:
    root = tmp_path / "project"
    subprocess.run(["git", "init", "-q", str(root)], check=True)
    child = root / "nested"
    child.mkdir()
    profile = tmp_path / "profile"
    owner = UUID("019a0000-0000-7000-8000-000000000001")
    metadata = root / ".git"
    stat = metadata.stat()
    with closing(sqlite3.connect(tmp_path / "workflows.sqlite3")) as db, db:
        db.executescript(
            "CREATE TABLE items (id, worktree, git_dir);"
            "CREATE TABLE worktree_ids (item, device, inode);"
        )
        db.execute(
            "INSERT INTO items VALUES('widget-id',?,?)", (str(root), str(metadata))
        )
        db.execute(
            "INSERT INTO worktree_ids VALUES('widget-id',?,?)",
            (str(stat.st_dev), str(stat.st_ino)),
        )
    response = tmp_path / "scenario.json"
    response.write_text(
        json.dumps({"thread": {"id": str(owner), "cwd": str(child), "updatedAt": 1}}),
        encoding="utf-8",
    )
    command = [
        sys.executable,
        str(Path(__file__).parent / "fixtures/codex.py"),
        str(response),
    ]
    environment = {"CODEX_HOME": str(profile)}
    asyncio.run(verify(tmp_path, "widget-id", owner, command, environment))
    (root / ".tjentic").mkdir()
    (root / ".tjentic/standards.toml").write_text("standards = []", encoding="utf-8")
    with pytest.raises(TjenticError, match="Migrate to native SessionStart"):
        asyncio.run(verify(tmp_path, "widget-id", owner, command, environment))
    unrelated = tmp_path / "unrelated"
    subprocess.run(["git", "init", "-q", str(unrelated)], check=True)
    response.write_text(
        json.dumps(
            {"thread": {"id": str(owner), "cwd": str(unrelated), "updatedAt": 1}}
        ),
        encoding="utf-8",
    )
    with pytest.raises(TjenticError, match="registered worktree"):
        asyncio.run(verify(tmp_path, "widget-id", owner, command, environment))
    requests = [
        json.loads(line)["method"]
        for line in response.with_suffix(".log")
        .read_text(encoding="utf-8")
        .splitlines()
    ]
    assert requests == ["initialize", "initialized", "thread/read"] * 3


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_check_waits_for_a_lock_held_longer_than_sqlites_default(
    tmp_path: Path,
) -> None:
    path = tmp_path / "workflows.sqlite3"
    with closing(sqlite3.connect(path, check_same_thread=False)) as holder:
        holder.execute("CREATE TABLE items (id, worktree, git_dir)")
        holder.execute("BEGIN EXCLUSIVE")
        # Python's sqlite3 gives up after five seconds unless told otherwise.
        release = threading.Timer(6, holder.commit)
        release.start()
        try:
            with pytest.raises(TjenticError, match="Unknown workflow item"):
                asyncio.run(
                    verify(tmp_path, "absent", UUID(int=1), [sys.executable], {})
                )
        finally:
            release.join()


@pytest.mark.allow_hosts(["127.0.0.1"])
@pytest.mark.parametrize("differs", [None, "plugins", "marketplace"])
def test_wake_is_refused_where_the_folders_settings_differ_from_the_selection(
    stale_branch: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    differs: str | None,
) -> None:
    monkeypatch.setattr(standards, "verify", MagicMock())
    main = stale_branch.parent / "project"
    folder = stale_branch if differs == "plugins" else main
    if differs == "marketplace":
        # The same plugins, from a source the default branch moved after this one left.
        folder = stale_branch.parent / "behind"
        git = ["git", "-c", "user.name=F", "-c", "user.email=f@example.org"]
        git += ["-c", "commit.gpgsign=false"]
        subprocess.run(
            [*git, "worktree", "add", "-q", str(folder)], cwd=main, check=True
        )
        config = main / ".codex/config.toml"
        moved = config.read_text(encoding="utf-8").replace(".org/", ".org/moved/")
        config.write_text(moved, encoding="utf-8")
        subprocess.run([*git, "commit", "-qam", "Move"], cwd=main, check=True)
    tree = Worktree.discover(folder)
    owner = UUID("019a0000-0000-7000-8000-000000000001")
    with closing(sqlite3.connect(tmp_path / "workflows.sqlite3")) as db, db:
        db.executescript(
            "CREATE TABLE items (id, worktree, git_dir);"
            "CREATE TABLE worktree_ids (item, device, inode);"
        )
        db.execute(
            "INSERT INTO items VALUES('widget-id',?,?)",
            (str(tree.root), str(tree.git_dir)),
        )
        db.execute(
            "INSERT INTO worktree_ids VALUES('widget-id',?,?)",
            (tree.device, tree.inode),
        )
    response = tmp_path / "scenario.json"
    response.write_text(
        json.dumps({"thread": {"id": str(owner), "cwd": str(folder), "updatedAt": 1}}),
        encoding="utf-8",
    )
    command = [
        sys.executable,
        str(Path(__file__).parent / "fixtures/codex.py"),
        str(response),
    ]
    environment = {"CODEX_HOME": str(tmp_path / "codex-profile")}
    check = verify(tmp_path, "widget-id", owner, command, environment)
    if differs is None:
        asyncio.run(check)
    else:
        edits = (
            "declare tjentic as the default branch does"
            if differs == "marketplace"
            else "enable rust@tjentic; disable rust@tjentic-project"
        )
        with pytest.raises(TjenticError, match=edits):
            asyncio.run(check)
