import json
import shutil
import subprocess
from collections.abc import Sequence
from pathlib import Path

import pytest

from tjentic.cli import main
from tjentic.errors import TjenticError
from tjentic.hosts.claude import plugins as claude
from tjentic.hosts.codex import plugins as codex
from tjentic.hosts.host import Host
from tjentic.plugins.catalog import Marketplace
from tjentic.plugins.worktree import Selection, Worktrees, session_selection
from tjentic.standards import verify

BOTH = ["captions@editorial", "voice@editorial"]


def _git(directory: Path, *args: str) -> str:
    return subprocess.run(
        [
            "git",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "-c",
            "commit.gpgsign=false",
            *args,
        ],
        cwd=directory,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    ).stdout.strip()


def _declare(
    root: Path, plugins: Sequence[str], markets: dict[str, str] | None = None
) -> None:
    """Write both hosts' settings, declaring a Git source for each named market."""
    markets = markets or {}
    (root / ".claude").mkdir(exist_ok=True)
    (root / ".codex").mkdir(exist_ok=True)
    (root / ".claude/settings.json").write_text(
        json.dumps(
            {
                "enabledPlugins": dict.fromkeys(plugins, True),
                "extraKnownMarketplaces": {
                    name: {"source": {"source": "git", "url": url}}
                    for name, url in markets.items()
                },
            }
        ),
        encoding="utf-8",
    )
    (root / ".codex/config.toml").write_text(
        "".join(
            f'[marketplaces.{name}]\nsource_type = "git"\nsource = "{url}"\n'
            for name, url in markets.items()
        )
        + "".join(f'[plugins."{key}"]\nenabled = true\n' for key in plugins),
        encoding="utf-8",
    )


def _commit(root: Path, message: str) -> None:
    _git(root, "add", ".")
    _git(root, "commit", "-qm", message)


def _selection(checkout: Path, host: Host) -> Selection:
    select = codex.selected if host is Host.CODEX else claude.selected
    return session_selection(checkout, select, {})


@pytest.fixture
def adopted(editorial: Path) -> Path:
    primary = editorial
    _git(primary, "commit", "--allow-empty", "-qm", "Before adoption")
    _git(primary, "tag", "before-adoption")
    _commit(primary, "Adopt the contributor standards")
    return primary


@pytest.fixture
def moved(tmp_path: Path) -> Path:
    """A repository whose default branch moved to another marketplace."""
    project = tmp_path / "project"
    subprocess.run(
        ["git", "init", "-q", "--initial-branch=trunk", str(project)], check=True
    )
    _declare(project, ["rust@tjentic-project"], {"tjentic-project": "./old"})
    _commit(project, "Select the project's own copies")
    _git(project, "tag", "before-move")
    _declare(
        project,
        ["dev@tjentic", "rust@tjentic"],
        {"tjentic": "https://example.org/market.git"},
    )
    _commit(project, "Select the central marketplace")
    return project


def _branch(repository: Path, start: str) -> Path:
    checkout = repository.parent / "branch"
    _git(repository, "worktree", "add", "-q", "-b", "work", str(checkout), start)
    return checkout


@pytest.mark.parametrize("host", list(Host))
def test_branch_cut_before_the_selection_changed_loads_the_default_selection(
    moved: Path, host: Host
) -> None:
    checkout = _branch(moved, "before-move")
    selection = _selection(checkout, host)
    assert selection.plugins == ["dev@tjentic", "rust@tjentic"]
    assert selection.dropped == ("rust@tjentic-project",)
    assert selection.catalog is not None
    assert selection.catalog.marketplaces == {
        "tjentic": Marketplace("https://example.org/market.git")
    }
    assert not _git(checkout, "status", "--porcelain")


@pytest.mark.parametrize("committed", [True, False])
@pytest.mark.parametrize("host", list(Host))
def test_branch_keeps_its_own_addition_beside_the_default_selection(
    moved: Path, host: Host, committed: bool
) -> None:
    checkout = _branch(moved, "before-move")
    _declare(
        checkout,
        ["rust@tjentic-project", "draft@workshop"],
        {"workshop": "https://example.org/workshop.git"},
    )
    if committed:
        _commit(checkout, "Try a workshop plugin")
    selection = _selection(checkout, host)
    assert selection.plugins == ["dev@tjentic", "draft@workshop", "rust@tjentic"]
    assert selection.catalog is not None
    assert selection.catalog.marketplaces["workshop"] == Marketplace(
        "https://example.org/workshop.git"
    )


@pytest.mark.parametrize("host", list(Host))
def test_replaced_marketplace_is_never_selected(moved: Path, host: Host) -> None:
    checkout = _branch(moved, "trunk")
    _declare(checkout, ["dev@tjentic", "style@tjentic-python"])
    selection = _selection(checkout, host)
    assert "style@tjentic-python" not in selection.plugins
    assert selection.dropped == ("style@tjentic-python",)


@pytest.mark.parametrize("committed", [True, False])
@pytest.mark.parametrize("host", list(Host))
def test_branch_removal_waits_until_it_is_merged(
    adopted: Path, host: Host, committed: bool
) -> None:
    checkout = _branch(adopted, "trunk")
    _declare(checkout, ["captions@editorial"])
    if committed:
        _commit(checkout, "Drop the voice plugin")
    assert _selection(checkout, host).plugins == BOTH
    if committed:
        _git(adopted, "merge", "-q", "work")
        assert _selection(checkout, host).plugins == ["captions@editorial"]


@pytest.mark.parametrize("host", list(Host))
def test_merged_removal_reaches_a_branch_that_still_names_the_plugin(
    adopted: Path, host: Host
) -> None:
    checkout = _branch(adopted, "trunk")
    _declare(adopted, [])
    _commit(adopted, "Select nothing")
    selection = _selection(checkout, host)
    assert selection.catalog is None
    assert selection.dropped == tuple(BOTH)


@pytest.mark.parametrize("host", list(Host))
def test_branch_changes_a_marketplace_declaration_for_itself(
    moved: Path, host: Host
) -> None:
    checkout = _branch(moved, "trunk")
    _declare(
        checkout,
        ["dev@tjentic", "rust@tjentic"],
        {"tjentic": "https://example.org/candidate.git"},
    )
    catalog = _selection(checkout, host).catalog
    assert catalog is not None
    assert catalog.marketplaces["tjentic"] == Marketplace(
        "https://example.org/candidate.git"
    )


@pytest.mark.parametrize("host", list(Host))
def test_unrelated_history_keeps_everything_the_checkout_names(
    adopted: Path, host: Host
) -> None:
    checkout = _branch(adopted, "trunk")
    _git(checkout, "switch", "-q", "--orphan", "alone")
    _declare(checkout, ["draft@workshop"])
    _commit(checkout, "Start again")
    assert _selection(checkout, host).plugins == sorted([*BOTH, "draft@workshop"])


@pytest.mark.parametrize("nested", [True, False])
@pytest.mark.parametrize("host", list(Host))
def test_pre_adoption_worktree_selects_the_adopted_plugins(
    adopted: Path,
    tmp_path: Path,
    nested: bool,
    host: Host,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    checkout = (adopted / ".worktrees" if nested else tmp_path) / "old"
    _git(adopted, "worktree", "add", "-q", "--detach", str(checkout), "before-adoption")
    child = checkout / "listener"
    child.mkdir()
    monkeypatch.chdir(child)
    assert main(["plugins", "update", "--dry-run", "--host", host]) == 0
    printed = capsys.readouterr().out
    assert all(identity in printed for identity in BOTH)
    assert not _git(checkout, "status", "--porcelain")


def test_remote_default_outranks_an_older_primary_and_local_branch(
    adopted: Path,
    tmp_path: Path,
) -> None:
    _git(adopted, "update-ref", "refs/remotes/origin/trunk", "HEAD")
    _git(
        adopted, "symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk"
    )
    checkout = tmp_path / "sibling"
    _git(adopted, "worktree", "add", "-q", "--detach", str(checkout), "before-adoption")
    _git(adopted, "switch", "-q", "--detach", "before-adoption")
    _git(adopted, "branch", "-f", "trunk", "before-adoption")
    assert _selection(checkout, Host.CODEX).plugins == BOTH


def test_local_default_selection_applies_before_it_is_pushed(
    adopted: Path,
    tmp_path: Path,
) -> None:
    _git(adopted, "update-ref", "refs/remotes/origin/trunk", "before-adoption")
    _git(
        adopted, "symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk"
    )
    checkout = tmp_path / "sibling"
    _git(adopted, "worktree", "add", "-q", "--detach", str(checkout), "before-adoption")
    assert _selection(checkout, Host.CLAUDE).plugins == BOTH


def test_branch_can_add_a_plugin_while_keeping_the_default_selection(
    adopted: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    checkout = tmp_path / "sibling"
    _git(adopted, "worktree", "add", "-q", "--detach", str(checkout))
    settings = checkout / ".claude/settings.json"
    selection = json.loads(settings.read_bytes())
    selection["enabledPlugins"]["archived@editorial"] = True
    settings.write_text(json.dumps(selection), encoding="utf-8")
    monkeypatch.chdir(checkout)
    assert main(["plugins", "update", "--dry-run", "--host", "claude"]) == 0
    assert "archived@editorial" in capsys.readouterr().out


def test_worktrees_hold_their_own_directories_only(
    adopted: Path, tmp_path: Path
) -> None:
    sibling = tmp_path / "sibling"
    _git(adopted, "worktree", "add", "-q", "--detach", str(sibling))
    nested = adopted / "vendor"
    _git(adopted, "init", "-q", str(nested))
    deleted = tmp_path / "deleted"
    _git(adopted, "worktree", "add", "-q", "--detach", str(deleted))
    shutil.rmtree(deleted)
    (sibling / "docs").mkdir()
    worktrees = Worktrees.of(sibling, {})
    assert worktrees.roots[0] == adopted
    assert worktrees.holds(adopted)
    assert worktrees.holds(sibling / "docs")
    assert not worktrees.holds(nested)
    assert not worktrees.holds(deleted)
    assert not worktrees.holds(tmp_path)


def test_unrelated_project_with_no_policy_can_launch(tmp_path: Path) -> None:
    _git(tmp_path, "init", "-q", "--initial-branch=trunk")
    verify(Host.CODEX, tmp_path, {})
    _git(tmp_path, "commit", "--allow-empty", "-qm", "An unrelated repo")
    verify(Host.CLAUDE, tmp_path, {})


def test_corrupt_worktree_metadata_cannot_bypass_the_selection(tmp_path: Path) -> None:
    (tmp_path / ".git").write_text("gitdir: missing/metadata\n", encoding="utf-8")
    with pytest.raises(TjenticError, match="Cannot identify the Git worktree"):
        verify(Host.CODEX, tmp_path, {})


def test_default_subdirectory_selection_can_narrow_the_root_selection(
    adopted: Path,
) -> None:
    child = adopted / "captions-only"
    config = child / ".codex/config.toml"
    config.parent.mkdir(parents=True)
    config.write_text(
        '[plugins."voice@editorial"]\nenabled = false\n', encoding="utf-8"
    )
    _commit(adopted, "Select captions in this subdirectory")
    assert _selection(child, Host.CODEX).plugins == ["captions@editorial"]
