import json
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
from tjentic.plugins.worktree import Selection, session_selection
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
    select = codex.settings if host is Host.CODEX else claude.settings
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


def test_inherited_git_location_never_reads_another_repository(
    moved: Path, tmp_path: Path
) -> None:
    other = tmp_path / "other"
    subprocess.run(["git", "init", "-q", str(other)], check=True)
    _declare(other, ["theirs@tjentic"])
    _commit(other, "Another repository")
    select = claude.settings
    inherited = {"GIT_DIR": str(other / ".git"), "GIT_WORK_TREE": str(other)}
    selection = session_selection(moved, select, inherited)
    assert selection.plugins == ["dev@tjentic", "rust@tjentic"]


@pytest.mark.parametrize("remote", ["origin", "team/mirror"])
def test_a_remote_head_that_names_a_missing_branch_refuses_with_its_repair(
    adopted: Path, remote: str
) -> None:
    _git(adopted, "remote", "add", remote, "https://example.org/project.git")
    head = f"refs/remotes/{remote}/HEAD"
    _git(adopted, "symbolic-ref", head, f"refs/remotes/{remote}/gone")
    with pytest.raises(TjenticError, match=f"git remote set-head {remote} --auto"):
        _selection(adopted, Host.CODEX)


@pytest.mark.parametrize(
    "remote", ["../publisher", "/srv/publisher", "https://example.org/publisher.git"]
)
def test_a_remote_named_by_where_it_was_fetched_from_is_passed_over(
    adopted: Path, remote: str
) -> None:
    _git(adopted, "config", f"remote.{remote}.url", remote)
    assert _selection(adopted, Host.CODEX).plugins == BOTH


def test_a_marketplace_the_default_branch_leaves_to_the_host_is_named_for_removal(
    adopted: Path,
) -> None:
    checkout = _branch(adopted, "trunk")
    _declare(checkout, BOTH, {"editorial": "https://example.org/own.git"})
    _commit(checkout, "Declare the marketplace")
    _git(adopted, "merge", "-q", "work")
    _declare(adopted, BOTH)
    _commit(adopted, "Leave the marketplace to the host")
    selection = _selection(checkout, Host.CODEX)
    assert selection.checkout_edits == ["remove the declaration of editorial"]


def test_a_remote_with_a_slash_in_its_name_gives_the_default_branch(
    adopted: Path,
) -> None:
    _git(adopted, "remote", "add", "team/mirror", "https://example.org/project.git")
    published = "refs/remotes/team/mirror/trunk"
    _git(adopted, "update-ref", published, "HEAD")
    _git(adopted, "symbolic-ref", "refs/remotes/team/mirror/HEAD", published)
    checkout = _branch(adopted, "before-adoption")
    _git(adopted, "switch", "-q", "--detach", "before-adoption")
    _git(adopted, "branch", "-f", "trunk", "before-adoption")
    assert _selection(checkout, Host.CLAUDE).plugins == BOTH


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


@pytest.mark.parametrize("host", list(Host))
def test_unreadable_merge_base_keeps_every_plugin_the_checkout_names(
    moved: Path, host: Host
) -> None:
    for name in (".claude/settings.json", ".codex/config.toml"):
        (moved / name).write_text("not [valid", encoding="utf-8")
    _commit(moved, "Break the settings")
    _git(moved, "tag", "broken")
    _declare(moved, ["dev@tjentic"])
    _commit(moved, "Repair them")
    checkout = _branch(moved, "broken")
    _declare(checkout, ["draft@workshop"])
    assert _selection(checkout, host).plugins == ["dev@tjentic", "draft@workshop"]


@pytest.mark.parametrize("adds", [True, False])
@pytest.mark.parametrize("host", list(Host))
def test_unknown_merge_base_takes_a_declaration_only_for_the_branchs_own_plugin(
    moved: Path, host: Host, adds: bool
) -> None:
    checkout = _branch(moved, "trunk")
    _git(checkout, "switch", "-q", "--orphan", "alone")
    candidate = "https://example.org/candidate.git"
    own = ["draft@tjentic"] if adds else []
    _declare(checkout, ["dev@tjentic", *own], {"tjentic": candidate})
    _commit(checkout, "Start again")
    catalog = _selection(checkout, host).catalog
    assert catalog is not None
    expected = candidate if adds else "https://example.org/market.git"
    assert catalog.marketplaces["tjentic"] == Marketplace(expected)


@pytest.mark.parametrize("host", list(Host))
def test_default_declaration_wins_where_the_branch_never_changed_it(
    tmp_path: Path, host: Host
) -> None:
    project = tmp_path / "project"
    subprocess.run(
        ["git", "init", "-q", "--initial-branch=trunk", str(project)], check=True
    )
    old, new = "https://example.org/old.git", "https://example.org/new.git"
    _declare(project, [], {"tjentic": old})
    _commit(project, "Declare the marketplace")
    checkout = _branch(project, "trunk")
    _declare(checkout, ["extra@tjentic"], {"tjentic": old})
    _declare(project, ["core@tjentic"], {"tjentic": new})
    _commit(project, "Move the marketplace")
    catalog = _selection(checkout, host).catalog
    assert catalog is not None
    assert catalog.marketplaces == {"tjentic": Marketplace(new)}


@pytest.mark.parametrize("host", list(Host))
def test_branch_declaration_applies_to_plugins_only_the_default_selects(
    moved: Path, host: Host
) -> None:
    checkout = _branch(moved, "trunk")
    candidate = "https://example.org/candidate.git"
    _declare(checkout, [], {"tjentic": candidate})
    catalog = _selection(checkout, host).catalog
    assert catalog is not None
    assert catalog.marketplaces["tjentic"] == Marketplace(candidate)


@pytest.mark.parametrize("host", list(Host))
def test_inherited_local_marketplace_is_read_from_the_main_worktree(
    tmp_path: Path, host: Host
) -> None:
    project = tmp_path / "project"
    subprocess.run(
        ["git", "init", "-q", "--initial-branch=trunk", str(project)], check=True
    )
    _git(project, "commit", "--allow-empty", "-qm", "Before the marketplace")
    checkout = _branch(project, "trunk")
    (project / ".claude").mkdir()
    (project / ".claude/settings.json").write_text(
        json.dumps(
            {
                "enabledPlugins": {"voice@house": True},
                "extraKnownMarketplaces": {
                    "house": {"source": {"source": "directory", "path": "./market"}}
                },
            }
        ),
        encoding="utf-8",
    )
    (project / ".codex").mkdir()
    (project / ".codex/config.toml").write_text(
        '[marketplaces.house]\nsource_type = "local"\nsource = "./market"\n'
        '[plugins."voice@house"]\nenabled = true\n',
        encoding="utf-8",
    )
    _commit(project, "Add a local marketplace")
    catalog = _selection(checkout, host).catalog
    assert catalog is not None
    assert catalog.marketplaces == {
        "house": Marketplace(str(project / "market"), local=True)
    }
    own = _selection(project, host).catalog
    assert own is not None
    assert own.marketplaces == {"house": Marketplace("./market", local=True)}


def test_unused_declaration_of_an_unknown_kind_does_not_refuse(moved: Path) -> None:
    settings = moved / ".claude/settings.json"
    data = json.loads(settings.read_text(encoding="utf-8"))
    data["extraKnownMarketplaces"]["later"] = {"source": {"source": "npm"}}
    settings.write_text(json.dumps(data), encoding="utf-8")
    assert _selection(moved, Host.CLAUDE).plugins == ["dev@tjentic", "rust@tjentic"]
    data["enabledPlugins"]["voice@later"] = True
    settings.write_text(json.dumps(data), encoding="utf-8")
    with pytest.raises(TjenticError, match="unsupported marketplace source npm"):
        _selection(moved, Host.CLAUDE)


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


def _select_personally(repository: Path, text: str) -> None:
    layer = Path(_git(repository, "rev-parse", "--absolute-git-dir")) / "tjentic"
    layer.mkdir(exist_ok=True)
    (layer / "config.toml").write_text(text, encoding="utf-8")


def test_a_personal_selection_applies_to_its_clone_and_worktrees_only(
    adopted: Path, tmp_path: Path
) -> None:
    _select_personally(
        adopted, 'plugins = ["notes@journal"]\n[tracker]\ndefault = "issues"\n'
    )
    other = tmp_path / "other"
    _git(tmp_path, "init", "-q", "--initial-branch=trunk", str(other))
    _declare(other, BOTH)
    _commit(other, "Adopt the contributor standards")

    for checkout in (adopted, _branch(adopted, "HEAD")):
        selection = session_selection(checkout, claude.settings, {}, personal=True)
        assert selection.plugins == sorted([*BOTH, "notes@journal"])
        assert selection.catalog is not None
        # The client already knows the marketplace; the project declares none.
        assert selection.catalog.marketplaces["journal"] is None
        assert _selection(checkout, Host.CLAUDE).plugins == BOTH
    assert session_selection(other, claude.settings, {}, personal=True).plugins == BOTH


def test_a_branch_cannot_redirect_a_personal_plugins_marketplace(
    adopted: Path,
) -> None:
    _select_personally(adopted, 'plugins = ["notes@journal"]\n')
    checkout = _branch(adopted, "HEAD")
    _declare(checkout, BOTH, {"journal": "https://example.org/elsewhere.git"})

    selection = session_selection(checkout, claude.settings, {}, personal=True)

    assert selection.catalog is not None
    assert selection.catalog.marketplaces["journal"] is None


def test_a_personal_plugin_does_not_hide_an_unmigrated_project(
    tmp_path: Path,
) -> None:
    _git(tmp_path, "init", "-q", "--initial-branch=trunk")
    (tmp_path / ".tjentic").mkdir()
    (tmp_path / ".tjentic/standards.toml").write_text("standards = []\n")
    _select_personally(tmp_path, 'plugins = ["notes@journal"]\n')

    selection = session_selection(tmp_path, claude.settings, {}, personal=True)

    assert selection.plugins == ["notes@journal"]
    with pytest.raises(TjenticError, match="Migrate"):
        selection.require_native()


def test_a_file_in_place_of_the_personal_layers_folder_is_refused(
    adopted: Path,
) -> None:
    folder = Path(_git(adopted, "rev-parse", "--absolute-git-dir")) / "tjentic"
    folder.write_text("", encoding="utf-8")
    with pytest.raises(TjenticError, match=r"expected a folder|Not a directory"):
        session_selection(adopted, claude.settings, {}, personal=True)


@pytest.mark.parametrize(
    ("text", "error"),
    [
        ('plugins = "notes@journal"\n', "expected plugins to be a list"),
        ('plugins = ["notes"]\n', "plugin@marketplace"),
        ("plugins = [\n", "Invalid"),
        ('plugins = ["rust@tjentic-rust"]\n', "rust@tjentic-rust, from a replaced"),
    ],
)
def test_a_personal_layer_tj_cannot_use_is_refused_naming_the_file(
    adopted: Path, text: str, error: str
) -> None:
    _select_personally(adopted, text)
    with pytest.raises(TjenticError, match=error) as refused:
        session_selection(adopted, claude.settings, {}, personal=True)
    assert str(Path("tjentic", "config.toml")) in str(refused.value)


def test_a_marketplace_shared_with_the_project_follows_the_projects_rule(
    tmp_path: Path,
) -> None:
    project = tmp_path / "project"
    _git(tmp_path, "init", "-q", "--initial-branch=trunk", str(project))
    _declare(project, ["voice@editorial"], {"editorial": "https://example.org/a.git"})
    _commit(project, "Adopt the contributor standards")
    _select_personally(project, 'plugins = ["notes@editorial"]\n')
    checkout = _branch(project, "HEAD")
    _declare(checkout, ["voice@editorial"], {"editorial": "https://example.org/b.git"})

    selection = session_selection(checkout, claude.settings, {}, personal=True)

    assert selection.plugins == ["notes@editorial", "voice@editorial"]
    assert selection.catalog is not None
    # The host keeps one source per marketplace, so it follows the project's rule.
    assert selection.catalog.marketplaces["editorial"] == Marketplace(
        "https://example.org/b.git"
    )


def test_a_broken_link_in_place_of_the_personal_layer_is_refused(
    adopted: Path, tmp_path: Path
) -> None:
    folder = Path(_git(adopted, "rev-parse", "--absolute-git-dir")) / "tjentic"
    folder.mkdir()
    try:
        (folder / "config.toml").symlink_to(tmp_path / "moved.toml")
    except OSError:
        pytest.skip("this system can't create a symbolic link")
    with pytest.raises(TjenticError, match="links to nothing"):
        session_selection(adopted, claude.settings, {}, personal=True)
