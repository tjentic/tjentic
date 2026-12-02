"""A fake installed `tj` for the update tests.

A local bare repository stands in for GitHub, a fake `uv` and stand-in clients sit on
PATH, and the install is laid out as uv lays it out.
"""

import json
import os
import sqlite3
import subprocess
import sys
from contextlib import closing, suppress
from dataclasses import dataclass, field
from datetime import datetime
from importlib.metadata import PathDistribution
from pathlib import Path
from typing import Any, NoReturn

import pytest

from tjentic.cli import main
from tjentic.update import Installation, require_current

posix = pytest.mark.skipif(
    sys.platform == "win32", reason="the fake uv is a script with a shebang"
)
GIT = ("git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid")
SESSION_MARKERS = ("CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID", "TJ_HOST")

FAKE_UV = """\
#!{python}
import json
import os
import subprocess
import sys
import time
from pathlib import Path

root = Path({root!r})
state = Path(os.environ["XDG_STATE_HOME"])
call = {{
    "argv": sys.argv[1:],
    "cwd": os.getcwd(),
    "environment": {{
        name: os.environ.get(name)
        for name in ("TMPDIR", "CARGO_TARGET_DIR", "UV_TOOL_DIR", "GIT_SSH_COMMAND")
    }},
    "copies": sorted(path.name for path in state.glob("*/workflows.sqlite3.2*.bak")),
}}
with (root / "uv.log").open("a", encoding="utf-8") as log:
    print(json.dumps(call), file=log)
mode = "build"
if (root / "uv-mode").exists():
    mode = (root / "uv-mode").read_text(encoding="utf-8")
if mode == "fail":
    sys.exit(2)
if mode == "unchanged":
    sys.exit(0)
if mode == "hold":
    (root / "uv-started").write_text("", encoding="utf-8")
    deadline = time.monotonic() + 30
    while not (root / "uv-release").exists() and time.monotonic() < deadline:
        time.sleep(0.02)
listing = subprocess.run(
    ["git", "ls-remote", {source!r}, "refs/heads/main"],
    capture_output=True, text=True, check=True,
).stdout
record = Path({record!r})
data = json.loads(record.read_text(encoding="utf-8"))
data["vcs_info"]["commit_id"] = listing.split()[0]
record.write_text(json.dumps(data), encoding="utf-8")
"""

FAKE_CLIENT = """\
#!{python}
import json
import sys
from pathlib import Path

with Path({log!r}).open("a", encoding="utf-8") as log:
    print(json.dumps(sys.argv[1:]), file=log)
"""


def git(*arguments: str | Path, cwd: Path) -> str:
    return subprocess.run(
        [*GIT, *map(str, arguments)],
        cwd=cwd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    ).stdout.strip()


def dist_info(root: Path) -> Path:
    return root / "site-packages" / "tjentic-0.0.0.dist-info"


def install_at(root: Path, record: dict[str, object] | None) -> Installation:
    """An installed `tj` as uv lays it out: its metadata, environment and scripts."""
    metadata = dist_info(root)
    environment = root / "tools" / "tjentic"
    (environment / "bin").mkdir(parents=True, exist_ok=True)
    metadata.mkdir(parents=True, exist_ok=True)
    if record is not None:
        (metadata / "direct_url.json").write_text(json.dumps(record), encoding="utf-8")
    return Installation.read(PathDistribution(metadata), environment / "bin")


class Replaced(Exception):  # noqa: N818
    """The process was replaced, which a real `os.execv` never returns from."""


def write_database(state: Path, rows: int) -> None:
    """A workflow database at schema version 3 holding `rows` rows."""
    state.mkdir(parents=True, exist_ok=True)
    with closing(sqlite3.connect(state / "workflows.sqlite3")) as db:
        db.execute("CREATE TABLE marks(n INTEGER)")
        db.executemany("INSERT INTO marks VALUES(?)", [(n,) for n in range(rows)])
        db.execute("PRAGMA user_version=3")
        db.commit()


@dataclass
class Rig:
    """An installed `tj` built from a local repository, with a fake `uv` on PATH."""

    root: Path
    source: Path
    work: Path
    first: str
    private: Path
    base: Installation
    environment: dict[str, str]
    replacements: list[tuple[str, list[str]]] = field(default_factory=list)

    @property
    def installation(self) -> Installation:
        """The install as its record reads now."""
        return self.base.reread()

    @property
    def dist_info(self) -> Path:
        return dist_info(self.root / "install")

    @property
    def state(self) -> Path:
        return self.private / "xdg_state_home" / "tjentic"

    @property
    def cache(self) -> Path:
        return self.private / "xdg_cache_home"

    def advance(self) -> str:
        """Commit to the source's `main`, and return the new commit."""
        git("commit", "--allow-empty", "-qm", "next", cwd=self.work)
        git("push", "-q", "origin", "main", cwd=self.work)
        return git("rev-parse", "HEAD", cwd=self.work)

    def install(self, commit: str) -> None:
        """Record that the install was built from `commit`."""
        record = self.dist_info / "direct_url.json"
        data = json.loads(record.read_text(encoding="utf-8"))
        data["vcs_info"]["commit_id"] = commit
        record.write_text(json.dumps(data), encoding="utf-8")

    def set_uv(self, mode: str) -> None:
        (self.root / "uv-mode").write_text(mode, encoding="utf-8")

    def uv_calls(self) -> list[dict[str, Any]]:
        log = self.root / "uv.log"
        if not log.exists():
            return []
        return [
            json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()
        ]

    def client_starts(self) -> list[list[str]]:
        log = self.root / "clients.log"
        if not log.exists():
            return []
        return [
            json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()
        ]

    def replace(self, program: str, argv: list[str]) -> NoReturn:
        self.replacements.append((program, argv))
        raise Replaced

    def run(self, *arguments: str) -> int | None:
        """Run `tj`, and return its status, or None if it replaced itself."""
        try:
            return main(
                list(arguments), installation=self.installation, replace=self.replace
            )
        except Replaced:
            return None

    def require(self, now: datetime, state: Path | None = None) -> None:
        """Check this build for `tj claude` at `now`, as the entry point does."""
        with suppress(Replaced):
            require_current(
                self.installation,
                ["claude"],
                self.environment,
                state or self.state,
                now,
                self.replace,
            )

    def spawn(self, name: str, *arguments: str) -> subprocess.Popen[bytes]:
        """Run `tj` in another process, with its own state folder."""
        environment = {
            **self.environment,
            "XDG_STATE_HOME": str(self.root / f"state-{name}"),
        }
        installation = self.installation
        with (self.root / f"{name}.err").open("wb") as errors:
            return subprocess.Popen(
                [
                    sys.executable,
                    str(Path(__file__).parent / "fixtures" / "launch.py"),
                    str(self.dist_info),
                    str(installation.scripts),
                    str(self.root / f"{name}.replaced"),
                    *arguments,
                ],
                env=environment,
                stderr=errors,
            )


def build_rig(
    tmp_path: Path, private_state: Path, monkeypatch: pytest.MonkeyPatch
) -> Rig:
    """Install `tj` at the first commit of a local repository."""
    source = tmp_path / "source.git"
    work = tmp_path / "work"
    git("init", "-q", "--bare", "--initial-branch=main", source, cwd=tmp_path)
    git("init", "-q", "--initial-branch=main", work, cwd=tmp_path)
    git("remote", "add", "origin", source, cwd=work)
    git("commit", "--allow-empty", "-qm", "first", cwd=work)
    git("push", "-q", "origin", "main", cwd=work)
    first = git("rev-parse", "HEAD", cwd=work)
    root = tmp_path / "rig"
    root.mkdir()
    base = install_at(
        root / "install",
        {
            "url": source.as_uri(),
            "vcs_info": {
                "vcs": "git",
                "requested_revision": "main",
                "commit_id": first,
            },
        },
    )
    (base.venv / "uv-receipt.toml").write_text("[tool]\n", encoding="utf-8")
    bin_folder = root / "bin"
    bin_folder.mkdir()
    record = dist_info(root / "install") / "direct_url.json"
    clients = str(root / "clients.log")
    scripts = {
        "uv": FAKE_UV.format(
            python=sys.executable,
            root=str(root),
            source=source.as_uri(),
            record=str(record),
        ),
        "claude": FAKE_CLIENT.format(python=sys.executable, log=clients),
        "codex": FAKE_CLIENT.format(python=sys.executable, log=clients),
    }
    for name, text in scripts.items():
        script = bin_folder / name
        script.write_text(text, encoding="utf-8")
        script.chmod(0o755)
    environment = {
        "PATH": os.pathsep.join((str(bin_folder), *os.get_exec_path())),
        "XDG_STATE_HOME": str(private_state / "xdg_state_home"),
        "XDG_CACHE_HOME": str(private_state / "xdg_cache_home"),
        "LOCALAPPDATA": str(private_state / "localappdata"),
    }
    monkeypatch.setenv("PATH", environment["PATH"])
    for marker in SESSION_MARKERS:
        monkeypatch.delenv(marker, raising=False)
    return Rig(root, source, work, first, private_state, base, environment)
