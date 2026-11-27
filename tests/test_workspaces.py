from pathlib import Path

from tjterm.workspaces import Workspace


def test_nested_repository_keeps_its_own_sessions(tmp_path: Path) -> None:
    inner = tmp_path / "nested"
    inner.mkdir()
    (inner / ".git").mkdir()
    workspace = Workspace(tmp_path, frozenset({tmp_path}))
    assert workspace.contains(tmp_path / "component")
    assert not workspace.contains(inner / "component")


def test_plain_directory_matches_its_own_sessions(tmp_path: Path) -> None:
    workspace = Workspace.discover(tmp_path)
    assert workspace.contains(tmp_path)
    assert not workspace.contains(tmp_path.parent)
