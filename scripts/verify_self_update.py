# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""Verify that an installed tj updates itself before it starts a session.

Installs tj with a real `uv tool install` from a local clone at commit A, adds commit B
to the clone's `main`, then runs the installed `tj claude` with a stand-in `claude` on
PATH. Everything lives in scratch folders, so nothing touches your real install or
data. uv's, Cargo's and Rust's own caches and TMPDIR are passed through when set, which
saves downloads and keeps builds out of a small /tmp. The clone holds this checkout's
commits, so commit your changes first.
"""

import json
import os
import sqlite3
import subprocess
import sys
import time
from collections.abc import Mapping
from contextlib import closing
from pathlib import Path

from native_hosts.process import scratch

PASSED_THROUGH = (
    "PATH",
    "TMPDIR",
    "UV_CACHE_DIR",
    "UV_PYTHON_INSTALL_DIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "CARGO_TARGET_DIR",
)
STAND_IN = """\
#!{python}
import json
import os
import sys
import time
from pathlib import Path

with Path({log!r}).open("a", encoding="utf-8") as log:
    entry = {{"argv": sys.argv[1:], "parent": os.getppid(), "time": time.time()}}
    print(json.dumps(entry), file=log)
"""


def git(*arguments: str | Path, cwd: Path) -> str:
    return subprocess.run(
        [
            "git",
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            *map(str, arguments),
        ],
        cwd=cwd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    ).stdout.strip()


def scratch_environment(root: Path, inherited: Mapping[str, str]) -> dict[str, str]:
    """An environment whose every user folder is under `root`."""
    folders = {
        "HOME": "home",
        "XDG_STATE_HOME": "state",
        "XDG_CACHE_HOME": "cache",
        "XDG_CONFIG_HOME": "config",
        "XDG_DATA_HOME": "data",
        "LOCALAPPDATA": "localappdata",
        "CLAUDE_CONFIG_DIR": "claude",
        "CODEX_HOME": "codex",
        "UV_TOOL_DIR": "tools",
        "UV_TOOL_BIN_DIR": "bin",
        # The runtime's socket, so it stays in the scratch folder too.
        "XDG_RUNTIME_DIR": "run",
    }
    environment = {name: str(root / folder) for name, folder in folders.items()}
    for folder in environment.values():
        Path(folder).mkdir(parents=True, exist_ok=True)
    for name in PASSED_THROUGH:
        if name in inherited:
            environment[name] = inherited[name]
    environment["PATH"] = os.pathsep.join(
        (str(root / "bin"), str(root / "stand-ins"), inherited["PATH"])
    )
    return environment


def installed_commit(environment: dict[str, str]) -> str:
    """The commit the installed tj was built from, from its install record."""
    python = Path(environment["UV_TOOL_DIR"]) / "tjentic" / "bin" / "python"
    code = (
        "import importlib.metadata as m, json;"
        "print(json.loads(m.distribution('tjentic').read_text('direct_url.json'))"
        "['vcs_info']['commit_id'])"
    )
    return subprocess.run(
        [python, "-I", "-c", code],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    ).stdout.strip()


def require(condition: bool, message: str) -> None:
    if not condition:
        raise AssertionError(message)


def verify(root: Path, inherited: Mapping[str, str]) -> None:
    checkout = Path(__file__).resolve().parents[1]
    environment = scratch_environment(root, inherited)
    source = root / "source"
    git("clone", "-q", checkout, source, cwd=root)
    git("checkout", "-q", "-B", "main", cwd=source)
    first = git("rev-parse", "HEAD", cwd=source)
    url = f"git+{source.as_uri()}@main"
    subprocess.run(
        ["uv", "tool", "install", "--python", sys.executable, url],
        cwd=root,
        env=environment,
        check=True,
    )
    require(installed_commit(environment) == first, "the install is not at commit A")

    state = Path(environment["XDG_STATE_HOME"]) / "tjentic"
    subprocess.run(
        [
            Path(environment["UV_TOOL_BIN_DIR"]) / "tj-listener",
            "--state",
            state,
            "init",
        ],
        env=environment,
        check=True,
    )
    with closing(sqlite3.connect(state / "workflows.sqlite3")) as db:
        version = db.execute("PRAGMA user_version").fetchone()[0]
    require(version > 0, "the listener created no workflow database")

    git("commit", "--allow-empty", "-qm", "Commit B", cwd=source)
    second = git("rev-parse", "HEAD", cwd=source)

    log = root / "stand-in.log"
    stand_in = root / "stand-ins" / "claude"
    stand_in.parent.mkdir()
    stand_in.write_text(
        STAND_IN.format(python=sys.executable, log=str(log)), encoding="utf-8"
    )
    stand_in.chmod(0o755)
    project = root / "project"
    project.mkdir()
    git("init", "-q", cwd=project)

    started = time.time()
    tj = subprocess.Popen(
        [Path(environment["UV_TOOL_BIN_DIR"]) / "tj", "claude"],
        cwd=project,
        env=environment,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
    )
    output, errors = tj.communicate(timeout=1500)
    print(errors, file=sys.stderr)
    print(f"tj ran for {time.time() - started:.0f} seconds and exited {tj.returncode}")
    require(tj.returncode == 0, f"tj claude exited {tj.returncode}: {output}")
    require(
        f"is behind main at {source.as_uri()} ({second[:7]})" in errors,
        "tj didn't say it was behind",
    )
    require(f"updated to {second[:7]}. Starting tj claude." in errors, "no update")
    require(installed_commit(environment) == second, "the install is not at commit B")
    copies = sorted(state.glob("workflows.sqlite3.2*.bak"))
    require(len(copies) == 1, f"expected one database copy, found {copies}")
    require(copies[0].name.endswith(f".{first[:12]}.bak"), "the copy isn't of build A")
    with closing(sqlite3.connect(copies[0])) as copy:
        require(
            copy.execute("PRAGMA user_version").fetchone()[0] == version,
            "the copy has another schema version",
        )
    starts = [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()]
    require(len(starts) == 1, f"expected one stand-in start, found {starts}")
    # The process was replaced, not restarted: the client's parent is the original pid.
    require(starts[0]["parent"] == tj.pid, "the stand-in wasn't started by the process")
    record = Path(environment["UV_TOOL_DIR"]).glob(
        "tjentic/lib/python*/site-packages/tjentic-*.dist-info/direct_url.json"
    )
    require(
        starts[0]["time"] > max(path.stat().st_mtime for path in record),
        "the stand-in started before the new build was installed",
    )
    print(f"Updated from {first[:7]} to {second[:7]} and started the stand-in claude.")


def main() -> None:
    with scratch("tj-self-update-") as directory:
        verify(directory, os.environ)


if __name__ == "__main__":
    main()
