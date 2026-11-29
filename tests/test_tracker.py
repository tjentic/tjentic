import subprocess
from pathlib import Path

import pytest

from tjentic.errors import TjenticError
from tjentic.listener import listener_path
from tjentic.tracker import create, create_arguments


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
        "items",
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
    with pytest.raises(TjenticError, match=message):
        create(listener_path(), state, project, {"title": "Fix the login"})
    assert not (state / "workflows.sqlite3").exists()
