"""A local GitHub for `tj review`: a bare repository with one pull request, a clone
of it, and fake `gh`, `claude` and `codex` on PATH."""

import json
import os
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

import pytest

FIXTURES = Path(__file__).parent / "fixtures"
REPOSITORY = "tjentic/demo"
URL = f"https://github.com/{REPOSITORY}.git"
GIT = ("git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid")
FINDINGS: dict[str, object] = {"findings": [], "dismissed": [], "gaps": []}

posix = pytest.mark.skipif(
    sys.platform == "win32", reason="the fake clients are scripts with a shebang"
)


def git(directory: Path, *args: str) -> str:
    return subprocess.run(
        [*GIT, *args],
        cwd=directory,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()


def commit(directory: Path, files: dict[str, str], message: str) -> str:
    for name, text in files.items():
        path = directory / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    git(directory, "add", "--all")
    git(directory, "commit", "--quiet", "-m", message)
    return git(directory, "rev-parse", "HEAD")


@dataclass
class Forge:
    """A local GitHub: a bare repository with one pull request, a clone of it, and
    fake `gh`, `claude` and `codex` on PATH."""

    root: Path
    bare: Path
    clone: Path
    other: Path
    base: str
    head: str
    environment: dict[str, str]
    scenario: dict[str, object] = field(default_factory=dict)

    @property
    def gh_log(self) -> Path:
        return self.root / "gh.log"

    @property
    def client_log(self) -> Path:
        return self.root / "client.log"

    def answer(self, **scenario: object) -> None:
        """Set how the fake clients answer the next review."""
        self.scenario = {"log": str(self.client_log), "findings": FINDINGS, **scenario}
        (self.root / "reviewer.json").write_text(
            json.dumps(self.scenario), encoding="utf-8"
        )

    def publish(self, files: dict[str, str]) -> str:
        """Push a new head to the pull request, as GitHub would show it."""
        work = self.root / "author"
        git(work, "checkout", "--quiet", "feature")
        self.head = commit(work, files, "Another change")
        git(
            work,
            "push",
            "--quiet",
            "--force",
            str(self.bare),
            "feature:refs/pull/7/head",
        )
        self._write_gh()
        return self.head

    def configure(self, text: str) -> None:
        """Commit TJ's settings to the base branch."""
        work = self.root / "author"
        git(work, "checkout", "--quiet", "main")
        self.base = commit(work, {".tjentic/config.toml": text}, "Settings")
        git(work, "push", "--quiet", str(self.bare), "main")
        self._write_gh()

    def _write_gh(self, repository: str = REPOSITORY) -> None:
        pull = {
            "number": 7,
            "url": f"https://github.com/{REPOSITORY}/pull/7",
            "baseRefName": "main",
            "baseRefOid": self.base,
            "headRefOid": self.head,
        }
        scenario = {"pull": pull, "repository": repository, "log": str(self.gh_log)}
        (self.root / "gh.json").write_text(json.dumps(scenario), encoding="utf-8")

    def clone_of(self, repository: str) -> None:
        self._write_gh(repository)

    def refuse_comments(self) -> None:
        """Make GitHub refuse every comment, as it does one over its size limit."""
        path = self.root / "gh.json"
        scenario = json.loads(path.read_text(encoding="utf-8"))
        path.write_text(json.dumps({**scenario, "refuse_comments": True}), "utf-8")

    def calls(self) -> list[dict[str, object]]:
        if not self.client_log.is_file():
            return []
        lines = self.client_log.read_text(encoding="utf-8").splitlines()
        return [json.loads(line) for line in lines]

    def posts(self) -> list[dict[str, object]]:
        if not self.gh_log.is_file():
            return []
        lines = self.gh_log.read_text(encoding="utf-8").splitlines()
        return [json.loads(line) for line in lines]

    def statuses(self) -> list[dict[str, str]]:
        found = []
        for post in self.posts():
            status = post.get("status")
            if isinstance(status, dict):
                found.append({str(key): str(value) for key, value in status.items()})
        return found

    def comments(self) -> list[str]:
        return [str(post["comment"]) for post in self.posts() if "comment" in post]


def build_forge(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Forge:
    bare = tmp_path / "github.git"
    subprocess.run(
        ["git", "init", "--quiet", "--bare", "-b", "main", str(bare)], check=True
    )
    author = tmp_path / "author"
    author.mkdir()
    git(author, "init", "--quiet", "-b", "main")
    base = commit(author, {"README.md": "demo\n", "app.py": "x = 1\n"}, "Base")
    git(author, "push", "--quiet", str(bare), "main")
    git(author, "checkout", "--quiet", "-b", "feature")
    head = commit(author, {"app.py": "x = 2\n", "feature.py": "y = 1\n"}, "Change")
    git(author, "push", "--quiet", str(bare), "feature:refs/pull/7/head")
    git(author, "checkout", "--quiet", "main")
    base = commit(author, {"later.md": "on main\n"}, "Later on main")
    git(author, "push", "--quiet", str(bare), "main")
    clone = tmp_path / "clone"
    subprocess.run(["git", "clone", "--quiet", str(bare), str(clone)], check=True)
    other = tmp_path / "other"
    git(clone, "worktree", "add", "--quiet", "-b", "elsewhere", str(other))
    commit(other, {"unrelated.py": "z = 3\n"}, "Unrelated work")
    bin_folder = tmp_path / "bin"
    bin_folder.mkdir()
    for name, source in (
        ("gh", "review_gh.py"),
        ("claude", "review_client.py"),
        ("codex", "review_client.py"),
    ):
        script = bin_folder / name
        text = (FIXTURES / source).read_text(encoding="utf-8")
        script.write_text(f"#!{sys.executable}\n{text}", encoding="utf-8")
        script.chmod(0o755)
    path = os.pathsep.join((str(bin_folder), *os.get_exec_path()))
    monkeypatch.setenv("PATH", path)
    for marker in (
        "CLAUDECODE",
        "CLAUDE_CODE_SESSION_ID",
        "CODEX_THREAD_ID",
        "TJ_HOST",
    ):
        monkeypatch.delenv(marker, raising=False)
    environment = {
        "PATH": path,
        "FAKE_GH": str(tmp_path / "gh.json"),
        "FAKE_REVIEWER": str(tmp_path / "reviewer.json"),
        # The pull request's repository URL reads from the local bare repository.
        "GIT_CONFIG_COUNT": "1",
        "GIT_CONFIG_KEY_0": f"url.{bare.as_uri()}.insteadOf",
        "GIT_CONFIG_VALUE_0": URL,
    }
    found = Forge(tmp_path, bare, clone, other, base, head, environment)
    found._write_gh()
    found.answer()
    return found
