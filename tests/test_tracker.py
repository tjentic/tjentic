import re
import subprocess
from pathlib import Path

import pytest

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.listener import listener_path
from tjentic.references import Repository
from tjentic.tracker import create, create_arguments, github_repositories
from tjentic.watch.native import Watch


def test_create_arguments_keep_dash_values_and_send_the_description_separately(
    tmp_path: Path,
) -> None:
    arguments, description = create_arguments(
        tmp_path,
        {
            "title": "-1 is not a flag",
            "description": "Steps:\n--verbose",
            "tracker": "boards",
            "parent": "#7",
            "request_id": "d963e766-4cf3-4f22-97c3-a975374935df",
            "fields": {"attribution": "TechOps", "area": "Web=Front"},
        },
    )
    assert arguments == [
        "create",
        f"--directory={tmp_path}",
        "--title=-1 is not a flag",
        "--description-file=-",
        "--tracker=boards",
        "--parent=#7",
        "--request-id=d963e766-4cf3-4f22-97c3-a975374935df",
        "--field=attribution=TechOps",
        "--field=area=Web=Front",
    ]
    assert description == "Steps:\n--verbose"


@pytest.mark.parametrize(
    ("request_", "message"),
    [
        ({}, "needs a title"),
        ({"title": 7}, "Expected text for title"),
        ({"title": "Fix", "fields": ["area=web"]}, "Expected fields"),
        ({"title": "Fix", "fields": {"area": 1}}, "Expected fields"),
        ({"title": "Fix", "fields": {"area=web": "x"}}, "is not a field name"),
        ({"title": "Fix", "session": "x"}, "Unknown item properties: session"),
    ],
)
def test_create_arguments_reject_requests_outside_the_schema(
    tmp_path: Path, request_: dict[str, object], message: str
) -> None:
    with pytest.raises(TjenticError, match=message):
        create_arguments(tmp_path, request_)


def _project(root: Path, selection: str | None) -> Path:
    subprocess.run(["git", "init", "-q", str(root)], check=True)
    if selection is not None:
        (root / ".tjentic").mkdir()
        (root / ".tjentic" / "tracker.toml").write_text(selection, encoding="utf-8")
    return root


@pytest.mark.parametrize(
    ("selection", "message"),
    [
        (None, "this project selects no tracker"),
        (
            '[trackers.issues]\nprovider = "github"\nrepository = "paper/widget"\n',
            'must say `create = "allow"`',
        ),
    ],
)
def test_create_reports_the_selection_before_recording_or_sending(
    tmp_path: Path, selection: str | None, message: str
) -> None:
    project = _project(tmp_path / "project", selection)
    state = tmp_path / "state"
    watch = Watch(Host.CODEX, state, tmp_path, listener_path(), tmp_path / "config")
    with pytest.raises(TjenticError, match=message):
        create(watch, project, {"title": "Fix the login"})
    assert not (state / "workflows.sqlite3").exists()


def test_create_sends_an_azure_credential_only_to_an_approved_server(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.delenv("AZURE_DEVOPS_EXT_PAT", raising=False)
    # An empty Azure CLI profile, so a developer's own sign-in is never used.
    monkeypatch.setenv("AZURE_CONFIG_DIR", str(tmp_path / "azure"))
    # A closed loopback port, so nothing could leave this machine.
    url = "http://127.0.0.1:9/contoso"
    project = _project(
        tmp_path / "project",
        '[trackers.boards]\nprovider = "azure-devops"\norganization = "contoso"\n'
        f'project = "Web"\nwork_item_type = "Task"\nurl = "{url}"\n'
        'create = "allow"\n',
    )
    state = tmp_path / "state"
    watch = Watch(Host.CODEX, state, tmp_path, listener_path(), tmp_path / "config")
    with pytest.raises(
        TjenticError, match=re.escape(f'run `tj item allow "{url}"` once')
    ):
        create(watch, project, {"title": "Rotate the key"})
    approve: list[str | Path] = [listener_path(), "--state", state, "items"]
    approve += [f"--config={watch.config}", "allow", url]
    subprocess.run(approve, check=True, capture_output=True)
    assert f'"{url}"' in (watch.config / "azure.toml").read_text(encoding="utf-8")
    # Approved, it goes on to need a credential.
    with pytest.raises(TjenticError, match="no Azure Boards credential is available"):
        create(watch, project, {"title": "Rotate the key"})


def test_the_selected_github_repositories_come_from_the_trackers_file(
    tmp_path: Path,
) -> None:
    assert github_repositories(tmp_path) == ()
    project = _project(
        tmp_path / "project",
        '[trackers.issues]\nprovider = "github"\nrepository = "Paper/Widget"\n'
        '[trackers.boards]\nprovider = "azure-devops"\norganization = "contoso"\n',
    )
    assert github_repositories(project) == (Repository("paper", "widget"),)
    selection = project / ".tjentic" / "tracker.toml"
    selection.write_text("[", encoding="utf-8")
    with pytest.raises(TjenticError, match=r"Cannot read .*tracker\.toml"):
        github_repositories(project)
    # A selection of another shape names no GitHub repository.
    for odd in (
        "trackers = 5\n",
        "[trackers]\nissues = 5\n",
        "[trackers.a]\nprovider = 5\n",
    ):
        selection.write_text(odd, encoding="utf-8")
        assert github_repositories(project) == ()
