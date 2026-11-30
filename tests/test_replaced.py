import json
import sys
from argparse import Namespace
from pathlib import Path
from types import SimpleNamespace

import pytest

from tjentic import standards
from tjentic.hosts.claude import plugins as claude
from tjentic.hosts.codex import plugins as codex
from tjentic.hosts.host import Host
from tjentic.plugins.catalog import Catalog
from tjentic.plugins.replaced import is_replaced

# A stateful stand-in for the `claude plugin` commands that retirement uses.
FAKE_CLAUDE = """\
import json, os, sys
from pathlib import Path

state_path = Path(os.environ["FAKE_STATE"])
state = json.loads(state_path.read_text())
args = sys.argv[1:]
with Path(os.environ["FAKE_CALLS"]).open("a") as log:
    log.write(json.dumps({"args": args, "cwd": os.getcwd()}) + "\\n")
assert args[0] == "plugin" and args[-1] == "--json"
command = args[1:-1]
if command == ["marketplace", "list"]:
    print(json.dumps([{"name": name} for name in state["marketplaces"]]))
elif command[:2] == ["marketplace", "remove"]:
    name = command[2]
    state["marketplaces"].remove(name)
    state["plugins"] = [
        row for row in state["plugins"] if not row["id"].endswith("@" + name)
    ]
    print("{}")
elif command == ["list"]:
    print(json.dumps(state["plugins"]))
elif command[0] == "uninstall":
    identity, scope = command[1], command[command.index("--scope") + 1]
    here = [
        row for row in state["plugins"]
        if row["id"] == identity and row["scope"] == scope
        and row.get("projectPath", os.getcwd()) == os.getcwd()
    ]
    if not here:
        sys.exit("not installed at this scope")
    state["plugins"].remove(here[0])
    print("{}")
else:
    sys.exit("unexpected " + " ".join(args))
state_path.write_text(json.dumps(state))
"""

FAKE_CODEX = """\
import json, os, sys
from pathlib import Path

with Path(os.environ["FAKE_CALLS"]).open("a") as log:
    log.write(json.dumps({"args": sys.argv[1:], "cwd": os.getcwd()}) + "\\n")
print("{}")
"""


def fake_host(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, script: str
) -> tuple[Path, dict[str, str]]:
    source = tmp_path / "host.py"
    source.write_text(script, encoding="utf-8")
    calls = tmp_path / "calls.log"
    monkeypatch.setattr(Host, "command", lambda host: [sys.executable, str(source)])
    return calls, {
        "FAKE_STATE": str(tmp_path / "state.json"),
        "FAKE_CALLS": str(calls),
        "CLAUDE_CONFIG_DIR": str(tmp_path / "claude"),
        "CODEX_HOME": str(tmp_path / "codex"),
    }


@pytest.mark.parametrize(
    ("identity", "replaced"),
    [
        ("agent@tjentic-project", True),
        ("rust@tjentic-rust", True),
        ("python@tjentic-python", True),
        ("learning@tjentic-learning", True),
        ("agent@tjentic", False),
        ("plug@bystander", False),
        ("python@tjentic-python-extra", False),
    ],
)
def test_is_replaced_names_only_the_retired_marketplaces(
    identity: str, replaced: bool
) -> None:
    assert is_replaced(identity) is replaced


def test_claude_retirement_removes_every_replaced_install_and_nothing_else(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    calls, environment = fake_host(tmp_path, monkeypatch, FAKE_CLAUDE)
    root, sibling = tmp_path / "root", tmp_path / "sibling"
    deleted = tmp_path / "worktrees" / "deleted"
    root.mkdir()
    sibling.mkdir()
    rows = [
        {"id": "agent@tjentic-project", "scope": "user"},
        {"id": "agent@tjentic-project", "scope": "local", "projectPath": str(sibling)},
        # An install can outlive its marketplace, here in a deleted worktree.
        {"id": "python@tjentic-python", "scope": "local", "projectPath": str(deleted)},
        {"id": "agent@tjentic", "scope": "local", "projectPath": str(root)},
        {"id": "plug@bystander", "scope": "user"},
    ]
    state = tmp_path / "state.json"
    state.write_text(
        json.dumps(
            {
                "marketplaces": ["tjentic-project", "tjentic", "bystander"],
                "plugins": rows,
            }
        ),
        encoding="utf-8",
    )
    claude.retire_replaced(root, environment)
    after = json.loads(state.read_text(encoding="utf-8"))
    assert after["marketplaces"] == ["tjentic", "bystander"]
    assert [row["id"] for row in after["plugins"]] == [
        "agent@tjentic",
        "plug@bystander",
    ]
    uninstall = [
        json.loads(line)
        for line in calls.read_text(encoding="utf-8").splitlines()
        if "uninstall" in line
    ]
    assert [(call["args"][2], call["cwd"]) for call in uninstall] == [
        ("python@tjentic-python", str(deleted))
    ]
    assert not (tmp_path / "worktrees").exists()


def test_codex_retirement_removes_what_the_config_records(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    calls, environment = fake_host(tmp_path, monkeypatch, FAKE_CODEX)
    profile = tmp_path / "codex"
    profile.mkdir()
    (profile / "config.toml").write_text(
        '[marketplaces.tjentic-project]\nsource_type = "local"\nsource = "/old"\n'
        '[marketplaces.bystander]\nsource_type = "local"\nsource = "/other"\n'
        '[plugins."agent@tjentic-project"]\nenabled = true\n'
        '[plugins."python@tjentic-python"]\nenabled = false\n'
        '[plugins."agent@tjentic"]\nenabled = true\n'
        '[plugins."plug@bystander"]\nenabled = true\n',
        encoding="utf-8",
    )
    codex.retire_replaced(tmp_path, environment)
    commands = [
        json.loads(line)["args"]
        for line in calls.read_text(encoding="utf-8").splitlines()
    ]
    assert commands == [
        ["plugin", "remove", "agent@tjentic-project", "--json"],
        ["plugin", "remove", "python@tjentic-python", "--json"],
        ["plugin", "marketplace", "remove", "tjentic-project", "--json"],
    ]


def test_codex_retirement_does_nothing_without_a_profile_config(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    calls, environment = fake_host(tmp_path, monkeypatch, FAKE_CODEX)
    codex.retire_replaced(tmp_path, environment)
    assert not calls.exists()


def test_update_retires_replaced_plugins_before_it_installs(
    editorial: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    order: list[str] = []

    def resolve(catalog: Catalog, *_: object, **__: object) -> Catalog:
        order.append("resolve")
        return catalog

    adapter = SimpleNamespace(
        HOST=Host.CLAUDE,
        selected=lambda root, directory, read: claude.selected(root, directory),
        retire_replaced=lambda root, environment: order.append("retire"),
        resolve=resolve,
        update=lambda *_: order.append("update"),
    )
    monkeypatch.setattr(standards, "_ADAPTERS", {Host.CLAUDE: adapter})
    arguments = Namespace(host=Host.CLAUDE, plugins_action="update", dry_run=False)
    standards.run(arguments, editorial, {"CLAUDE_CONFIG_DIR": str(editorial.parent)})
    assert order == ["retire", "resolve", "update"]
