import io
import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from collections.abc import Mapping
from dataclasses import dataclass, replace
from pathlib import Path

import pytest

from tjentic.errors import TjenticError
from tjentic.hosts.claude import plugins as claude
from tjentic.hosts.codex import plugins as codex
from tjentic.hosts.codex.server import codex_server
from tjentic.hosts.host import Host
from tjentic.plugins.catalog import Catalog, PackageSource
from tjentic.plugins.conventions import Convention
from tjentic.plugins.publisher import published_head, published_tree
from tjentic.plugins.startup import Installation, StartupError, read_object
from tjentic.plugins.tree import TreeError
from tjentic.plugins.worktree import ReadSettings, session_selection
from tjentic.standards import verified, verify

IDENTITY = "team@project"


def save(path: Path, value: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value), encoding="utf-8")


def git(directory: Path, *args: str) -> str:
    return subprocess.run(
        [
            "git",
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            *args,
        ],
        cwd=directory,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    ).stdout.strip()


def publish(market: Path, source: dict[str, str]) -> None:
    """Publish the team plugin from the marketplace both native hosts read."""
    save(
        market / ".claude-plugin/marketplace.json",
        {"name": "project", "plugins": [{"name": "team", "source": source}]},
    )
    git(market, "add", ".")
    git(market, "commit", "-qm", "publish")


def pin(checkout: Path, source: dict[str, str]) -> None:
    publish(checkout.parent / "marketplace", source)


@pytest.fixture
def checkout(tmp_path: Path) -> Path:
    project = tmp_path / "project"
    project.mkdir()
    git(project, "init", "-q")
    plugin = tmp_path / "plugin"
    handlers = [{"type": "command", "command": word} for word in ("first", "second")]
    save(
        plugin / "hooks" / "hooks.json",
        {"hooks": {"SessionStart": [{"hooks": handlers}]}},
    )
    save(plugin / ".claude-plugin/plugin.json", {"name": "team"})
    git(plugin, "init", "-q")
    git(plugin, "add", ".")
    git(plugin, "commit", "-qm", "plugin")
    market = tmp_path / "marketplace"
    git(tmp_path, "init", "-q", str(market))
    source = {
        "source": "url",
        "url": plugin.as_uri(),
        "sha": git(plugin, "rev-parse", "HEAD"),
    }
    publish(market, source)
    save(
        tmp_path / "profile/plugins/known_marketplaces.json",
        {"project": {"installLocation": str(market)}},
    )
    save(project / ".claude" / "settings.json", {"enabledPlugins": {IDENTITY: True}})
    (project / ".codex").mkdir()
    (project / ".codex" / "config.toml").write_text(
        '[plugins."team@project"]\nenabled=true\n', encoding="utf-8"
    )
    return project


def environment(checkout: Path) -> dict[str, str]:
    profile = checkout.parent / "profile"
    git_executable = shutil.which("git")
    assert git_executable is not None
    path = [str(Path(git_executable).parent), os.defpath]
    system = {}
    if os.name == "nt":
        # Git for Windows launches its transport through a child process.
        cmd = shutil.which("cmd.exe")
        assert cmd is not None
        system_dir = Path(cmd).parent
        path.insert(1, str(system_dir))
        system = {"SYSTEMROOT": str(system_dir.parent), "COMSPEC": cmd}
    return {
        **system,
        "PATH": os.pathsep.join(path),
        "TMP": str(checkout.parent),
        "TEMP": str(checkout.parent),
        "HOME": str(profile),
        "CLAUDE_CONFIG_DIR": str(profile),
        "CODEX_HOME": str(profile),
        "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_ALLOW_PROTOCOL": "file",
    }


def codex_fixture(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
    mode: str,
    registered: list[tuple[Path, str]] | None = None,
    skill: Path | None = None,
    matcher: str | None = None,
) -> None:
    plugin = checkout.parent / "plugin"
    if registered is None:
        registered = [
            (plugin / "hooks/hooks.json", word) for word in ("first", "second")
        ]
    rows = [
        {
            "key": name,
            "command": name,
            "source": "plugin",
            "pluginId": IDENTITY,
            "eventName": "sessionStart",
            "sourcePath": str(path),
            "handlerType": "command",
            "enabled": mode != "disabled",
            "async": False,
            "matcher": matcher,
            "trustStatus": mode if mode in ("untrusted", "modified") else "trusted",
        }
        for path, name in registered
    ]
    if mode == "partial":
        rows.pop()
    if mode == "alias":
        rows.extend([{**row, "pluginId": "legacy@other"} for row in rows])
    source = checkout.parent / "codex.py"
    source.write_text(
        "import json, sys\n"
        "from pathlib import Path\n"
        "with Path('server.log').open('a') as log:\n"
        " print(json.dumps(sys.argv[1:]), file=log)\n"
        "for line in sys.stdin:\n"
        " m = json.loads(line)\n"
        " if 'id' not in m: continue\n"
        " result = json.loads(Path('wire.json').read_text())[m['method']]\n"
        " print(json.dumps({'id': m['id'], 'result': result}),flush=True)\n",
        encoding="utf-8",
    )
    save(
        checkout / "wire.json",
        {
            "initialize": {},
            "config/read": {"config": {"features": {"hooks": mode != "off"}}},
            "plugin/list": {
                "marketplaces": [
                    {
                        "name": "project",
                        "path": str(
                            checkout.parent
                            / "marketplace/.claude-plugin/marketplace.json"
                        ),
                    }
                ]
            },
            "plugin/installed": {
                "marketplaces": [
                    {
                        "plugins": [
                            {
                                "id": IDENTITY,
                                "installed": True,
                                "enabled": mode != "plugin-off",
                            }
                        ]
                    }
                ]
            },
            "skills/list": {
                "data": [
                    {
                        "cwd": str(checkout),
                        "skills": (
                            [
                                {
                                    "pluginId": IDENTITY,
                                    "enabled": True,
                                    "path": str(skill),
                                }
                            ]
                            if skill is not None
                            else []
                        ),
                    }
                ]
            },
            "hooks/list": {
                "data": [{"cwd": str(checkout), "hooks": rows, "errors": []}]
            },
        },
    )
    monkeypatch.setattr(Host, "command", lambda host: [sys.executable, str(source)])


@pytest.mark.parametrize(
    ("mode", "message"),
    [
        ("modified", "modified"),
        ("untrusted", "untrusted"),
        ("disabled", "disabled"),
        ("partial", "Incomplete"),
        ("off", "Enable"),
        ("plugin-off", "disabled"),
        ("alias", "both register"),
    ],
)
def test_check_startup_rejects_inactive_codex_hooks(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
    mode: str,
    message: str,
) -> None:
    codex_fixture(checkout, monkeypatch, mode)
    with codex_server(checkout, environment(checkout)) as server:
        assert codex.installed_revision(server, checkout, IDENTITY) == git(
            checkout.parent / "plugin", "rev-parse", "HEAD"
        )
    with pytest.raises(TjenticError, match=message):
        verify(Host.CODEX, checkout, environment(checkout))


def test_check_startup_accepts_complete_trusted_codex_hooks(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    codex_fixture(checkout, monkeypatch, "trusted")
    verify(Host.CODEX, checkout, environment(checkout))


def test_verified_returns_the_checked_codex_install_of_each_plugin(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    codex_fixture(checkout, monkeypatch, "trusted")

    installs = verified(Host.CODEX, checkout, environment(checkout))

    assert list(installs) == ["team@project"]
    assert installs["team@project"].root.is_dir()


def selected_catalog(checkout: Path, read: ReadSettings) -> Catalog:
    catalog = session_selection(checkout, read, environment(checkout)).catalog
    assert catalog is not None
    return catalog


def resolve_claude(checkout: Path) -> Catalog:
    catalog = selected_catalog(checkout, claude.settings)
    return claude.resolve(catalog, checkout, environment(checkout), refresh=False)


def claude_fixture(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
    projects: list[Path],
    policy: str = "enabled",
    commands: tuple[str, ...] = ("first", "second"),
    matcher: str = "",
    current: Path | None = None,
) -> None:
    """List one local record per project; only `current` holds the pinned commit."""
    plugin = checkout.parent / "plugin"
    installed = checkout.parent / "native-claude-cache"
    shutil.copytree(
        plugin, installed, ignore=shutil.ignore_patterns(".git"), dirs_exist_ok=True
    )
    published_tree(
        Host.CLAUDE,
        resolve_claude(checkout),
        IDENTITY,
        git(plugin, "rev-parse", "HEAD"),
        environment(checkout),
        acquire=True,
    )
    rows = [
        {
            "id": IDENTITY,
            "scope": "local",
            "enabled": True,
            "projectPath": str(project),
            "installPath": str(installed),
        }
        for project in projects
    ]
    save(
        checkout.parent / "profile" / "plugins" / "installed_plugins.json",
        {
            "plugins": {
                IDENTITY: [
                    {
                        **row,
                        "gitCommitSha": git(plugin, "rev-parse", "HEAD")
                        if row["projectPath"] == str(current or checkout)
                        else "0" * 40,
                    }
                    for row in rows
                ]
            },
        },
    )
    modes: dict[str, dict[str, object]] = {
        "get_hooks_listing": {
            "hooks": [
                {
                    "source": "pluginHook",
                    "event": "SessionStart",
                    "type": "command",
                    "pluginName": IDENTITY,
                    "matcher": matcher,
                    "commandText": word,
                }
                for word in commands
            ],
            "policy": {
                "allDisabled": policy == "allDisabled",
                "managedOnly": policy == "managedOnly",
                "disabledByPolicy": False,
            },
        },
        "get_settings": {"sources": []},
    }
    if policy == "partial":
        modes["get_hooks_listing"]["hooks"] = []
    source = checkout.parent / "claude.py"
    source.write_text(
        "import sys,json\n"
        "if '--bare' in sys.argv:\n"
        " request = json.loads(sys.stdin.readline())\n"
        f" result={modes!r}[request['request']['subtype']]\n"
        " response={'request_id':'tj','subtype':'success','response':result}\n"
        " print(json.dumps({'type':'control_response','response':response}))\n"
        f"else: print({json.dumps(rows)!r})\n",
        encoding="utf-8",
    )
    monkeypatch.setattr(Host, "command", lambda host: [sys.executable, str(source)])


@pytest.mark.parametrize(
    ("setting", "message"),
    [
        ("allDisabled", "restrict"),
        ("managedOnly", "restrict"),
        ("partial", "Incomplete"),
    ],
)
def test_check_startup_blocks_restricted_claude_hooks(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
    setting: str,
    message: str,
) -> None:
    claude_fixture(checkout, monkeypatch, [checkout], setting)
    with pytest.raises(TjenticError, match=message):
        verify(Host.CLAUDE, checkout, environment(checkout))


def test_check_startup_rejects_another_claude_project(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    other = checkout.parent / "unrelated"
    other.mkdir()
    claude_fixture(checkout, monkeypatch, [other])
    with pytest.raises(TjenticError, match="missing"):
        verify(Host.CLAUDE, checkout, environment(checkout))


def worktrees(checkout: Path) -> tuple[Path, Path]:
    """A branch cut before the selection and a sibling that has it."""
    git(checkout, "commit", "--allow-empty", "-qm", "before the selection")
    stale, sibling = checkout.parent / "stale", checkout.parent / "sibling"
    git(checkout, "worktree", "add", "--detach", str(stale))
    git(checkout, "add", ".")
    git(checkout, "commit", "-qm", "select the team plugin")
    git(checkout, "worktree", "add", "--detach", str(sibling))
    return stale, sibling


def test_check_startup_accepts_a_claude_install_recorded_for_a_sibling_worktree(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    stale, sibling = worktrees(checkout)
    claude_fixture(stale, monkeypatch, [sibling], current=sibling)
    verify(Host.CLAUDE, stale, environment(stale))

    installs = verified(Host.CLAUDE, stale, environment(stale))
    assert list(installs) == ["team@project"]


@pytest.mark.parametrize("current", ["first", "own"])
def test_check_startup_reads_the_first_claude_record_of_the_repository(
    checkout: Path, monkeypatch: pytest.MonkeyPatch, current: str
) -> None:
    _, sibling = worktrees(checkout)
    holder = checkout if current == "first" else sibling
    claude_fixture(sibling, monkeypatch, [checkout, sibling], current=holder)
    if current == "first":
        verify(Host.CLAUDE, sibling, environment(sibling))
    else:
        with pytest.raises(TjenticError, match="found 0000"):
            verify(Host.CLAUDE, sibling, environment(sibling))


def test_check_startup_skips_the_claude_record_of_a_deleted_worktree(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    stale, sibling = worktrees(checkout)
    deleted = checkout.parent / "deleted"
    claude_fixture(stale, monkeypatch, [deleted, sibling], current=sibling)
    verify(Host.CLAUDE, stale, environment(stale))


@pytest.mark.parametrize("layout", ["bare", "separate"])
def test_check_startup_shares_claude_installs_only_where_claude_does(
    checkout: Path, monkeypatch: pytest.MonkeyPatch, layout: str
) -> None:
    git(checkout, "add", ".")
    git(checkout, "commit", "-qm", "select the team plugin")
    clone = checkout.parent / "clone"
    options = (
        ["--bare"]
        if layout == "bare"
        else [f"--separate-git-dir={checkout.parent / 'metadata'}"]
    )
    git(checkout.parent, "clone", "-q", *options, str(checkout), str(clone))
    first, second = checkout.parent / "first", checkout.parent / "second"
    for worktree in (first, second):
        git(clone, "worktree", "add", "-q", "--detach", str(worktree))
    if layout == "bare":
        claude_fixture(second, monkeypatch, [first], current=first)
        verify(Host.CLAUDE, second, environment(second))
    else:
        claude_fixture(clone, monkeypatch, [first], current=first)
        with pytest.raises(TjenticError, match="missing"):
            verify(Host.CLAUDE, clone, environment(clone))
        claude_fixture(clone, monkeypatch, [clone])
        verify(Host.CLAUDE, clone, environment(clone))


@pytest.mark.skipif(os.name == "nt", reason="POSIX directory permissions")
def test_check_startup_skips_a_claude_record_it_cannot_read(
    checkout: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    stale, sibling = worktrees(checkout)
    private = checkout.parent / "private"
    (private / "project").mkdir(parents=True)
    claude_fixture(stale, monkeypatch, [private / "project", sibling], current=sibling)
    private.chmod(0)
    try:
        verify(Host.CLAUDE, stale, environment(stale))
    finally:
        private.chmod(0o700)


@dataclass(frozen=True, slots=True)
class NativeInstalls:
    """A disposable Claude profile whose plugin commands record what TJ runs."""

    checkout: Path
    scenario: Path

    @property
    def publisher(self) -> Path:
        return self.checkout.parent / "plugin"

    @property
    def registry(self) -> Path:
        return self.checkout.parent / "profile/plugins/installed_plugins.json"

    def register(
        self, project: Path, revision: str, version: str, **extra: object
    ) -> None:
        installed = self.checkout.parent / "profile/plugins/cache" / revision
        shutil.copytree(
            self.publisher,
            installed,
            ignore=shutil.ignore_patterns(".git"),
            dirs_exist_ok=True,
        )
        records = self.records()
        records.append(
            {
                "scope": "local",
                "projectPath": str(project),
                "installPath": str(installed),
                "gitCommitSha": revision,
                "version": version,
            }
            | extra
        )
        save(self.registry, {"plugins": {IDENTITY: records}})

    def records(self) -> list[dict[str, object]]:
        if not self.registry.is_file():
            return []
        data = json.loads(self.registry.read_text(encoding="utf-8"))
        return list(data["plugins"][IDENTITY])

    def refuse(self, command: str, project: Path) -> None:
        settings = json.loads(self.scenario.read_text(encoding="utf-8"))
        save(self.scenario, settings | {f"refuse_{command}": str(project)})

    def commands(self) -> list[str]:
        log = self.scenario.with_suffix(".log")
        if not log.is_file():
            return []
        return [
            json.loads(line)[0] for line in log.read_text(encoding="utf-8").splitlines()
        ]


def update_claude(directory: Path) -> None:
    selected = selected_catalog(directory, claude.settings)
    catalog = claude.resolve(selected, directory, environment(directory), refresh=False)
    claude.update(catalog, directory, [IDENTITY], environment(directory))


@pytest.fixture
def installs(checkout: Path, monkeypatch: pytest.MonkeyPatch) -> NativeInstalls:
    scenario = checkout.parent / "claude.json"
    native = NativeInstalls(checkout, scenario)
    cache = checkout.parent / "profile/plugins/cache"
    save(
        scenario,
        {
            "registry": str(native.registry),
            "publisher": str(native.publisher),
            "cache": str(cache),
        },
    )
    fake = Path(__file__).parent / "fixtures/claude.py"
    monkeypatch.setattr(
        Host, "command", lambda host: [sys.executable, str(fake), str(scenario)]
    )
    return native


@pytest.mark.parametrize(
    ("registered", "commands"),
    [
        (None, ["install"]),
        ("disabled", ["install", "update"]),
        ("older version", ["update"]),
        ("same version", ["update", "uninstall", "install"]),
        ("damaged", ["update", "uninstall", "install"]),
        ("no receipt", ["update"]),
    ],
)
def test_claude_update_repairs_the_copy_claude_loads_for_the_repository(
    checkout: Path,
    installs: NativeInstalls,
    registered: str | None,
    commands: list[str],
) -> None:
    stale, sibling = worktrees(checkout)
    head = git(installs.publisher, "rev-parse", "HEAD")
    if registered == "damaged":
        installs.register(sibling, head, head)
        installed = checkout.parent / "profile/plugins/cache" / head
        (installed / "hooks/hooks.json").write_text("{}", encoding="utf-8")
    elif registered == "disabled":
        installs.register(sibling, "0" * 40, "old", scope="project", enabled=False)
    elif registered == "no receipt":
        installs.register(sibling, "0" * 40, "old", gitCommitSha=None)
    elif registered:
        version = head if registered == "same version" else "old"
        installs.register(sibling, "0" * 40, version)
    update_claude(stale)
    assert installs.commands() == commands
    installed_now = claude.installation(stale, IDENTITY, environment(stale))
    assert installed_now is not None
    assert installed_now.revision == head
    if registered:
        assert installs.records()[0]["projectPath"] == str(sibling)


def test_claude_update_keeps_every_worktrees_copy_in_claudes_order(
    checkout: Path, installs: NativeInstalls
) -> None:
    stale, sibling = worktrees(checkout)
    head = git(installs.publisher, "rev-parse", "HEAD")
    for project in (sibling, stale):
        installs.register(project, "0" * 40, head)
    update_claude(stale)
    assert installs.commands() == [
        "update",
        "uninstall",
        "uninstall",
        "install",
        "install",
    ]
    assert [record["projectPath"] for record in installs.records()] == [
        str(sibling),
        str(stale),
    ]


@pytest.mark.parametrize("ref", ["main", None])
@pytest.mark.parametrize("behind", [True, False])
def test_claude_update_reinstalls_an_unpinned_plugin_only_when_it_is_behind(
    checkout: Path, installs: NativeInstalls, ref: str | None, behind: bool
) -> None:
    stale, sibling = worktrees(checkout)
    publisher = installs.publisher
    git(publisher, "branch", "-M", "main")
    save(publisher / ".claude-plugin/plugin.json", {"name": "team", "version": "1"})
    git(publisher, "commit", "-qam", "version one")
    old = git(publisher, "rev-parse", "HEAD")
    installs.register(sibling, old, "1")
    if behind:
        git(publisher, "commit", "-qm", "same version", "--allow-empty")
    source = {"source": "url", "url": publisher.as_uri()}
    pin(checkout, source | ({"ref": ref} if ref else {}))
    update_claude(stale)
    assert installs.commands() == (["update", "uninstall", "install"] if behind else [])
    assert installs.records()[0]["gitCommitSha"] == git(publisher, "rev-parse", "HEAD")


@pytest.mark.parametrize("scope", ["project", "user"])
def test_claude_update_leaves_a_shared_install_listed_behind_a_local_one(
    checkout: Path, installs: NativeInstalls, scope: str
) -> None:
    stale, sibling = worktrees(checkout)
    head = git(installs.publisher, "rev-parse", "HEAD")
    installs.register(sibling, "0" * 40, head)
    installs.register(stale, "1" * 40, "old", scope=scope)
    before = installs.records()
    with pytest.raises(
        TjenticError, match=f"claude plugin uninstall team@project --scope {scope}"
    ):
        update_claude(stale)
    assert installs.commands() == ["update"]
    assert installs.records() == before


def test_claude_update_restores_the_copies_it_removed_when_a_removal_fails(
    checkout: Path, installs: NativeInstalls
) -> None:
    stale, sibling = worktrees(checkout)
    head = git(installs.publisher, "rev-parse", "HEAD")
    for project in (sibling, stale):
        installs.register(project, "0" * 40, head)
    installs.refuse("uninstall", stale)
    with pytest.raises(TjenticError, match="Claude plugin command failed: uninstall"):
        update_claude(stale)
    assert installs.commands() == ["update", *["uninstall"] * 2, *["install"] * 2]
    assert {record["projectPath"] for record in installs.records()} == {
        str(sibling),
        str(stale),
    }


def test_claude_update_reads_native_output_that_is_not_utf8(
    checkout: Path, installs: NativeInstalls
) -> None:
    stale, _ = worktrees(checkout)
    settings = json.loads(installs.scenario.read_text(encoding="utf-8"))
    save(installs.scenario, settings | {"noisy": True})
    update_claude(stale)
    assert installs.commands() == ["install"]


@pytest.mark.parametrize("removal_fails", [False, True])
def test_claude_update_reports_each_copy_it_could_not_restore(
    checkout: Path,
    installs: NativeInstalls,
    capsys: pytest.CaptureFixture[str],
    removal_fails: bool,
) -> None:
    stale, sibling = worktrees(checkout)
    head = git(installs.publisher, "rev-parse", "HEAD")
    for project in (sibling, stale):
        installs.register(project, "0" * 40, head)
    installs.refuse("install", sibling)
    if removal_fails:
        installs.refuse("uninstall", stale)
    expected = f"If {sibling} lacks the plugin, run `claude plugin install"
    with pytest.raises(TjenticError, match=re.escape(expected)) as failure:
        update_claude(stale)
    message = str(failure.value)
    assert "publisher unreachable" in message
    assert ("removal refused \N{REPLACEMENT CHARACTER}." in message) is removal_fails
    announced = capsys.readouterr().err
    assert "claude plugin install team@project --scope local` in each of" in announced
    assert [record["projectPath"] for record in installs.records()] == [str(stale)]


class HungUpTerminal(io.StringIO):
    """Accept the announcement, then fail as a closed terminal does."""

    def write(self, text: str) -> int:
        if "lacks the plugin" in text:
            raise OSError("Input/output error")
        return super().write(text)


def test_claude_update_keeps_restoring_when_it_can_no_longer_report(
    checkout: Path, installs: NativeInstalls, monkeypatch: pytest.MonkeyPatch
) -> None:
    stale, sibling = worktrees(checkout)
    head = git(installs.publisher, "rev-parse", "HEAD")
    for project in (sibling, stale):
        installs.register(project, "0" * 40, head)
    installs.refuse("install", sibling)
    monkeypatch.setattr(sys, "stderr", HungUpTerminal())
    with pytest.raises(TjenticError, match="lacks the plugin"):
        update_claude(stale)
    assert [record["projectPath"] for record in installs.records()] == [str(stale)]


@pytest.mark.parametrize("during", ["uninstall", "install"])
@pytest.mark.parametrize("restore_fails", [False, True])
def test_claude_update_leaves_an_interrupted_repair_recoverable(
    checkout: Path,
    installs: NativeInstalls,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    during: str,
    restore_fails: bool,
) -> None:
    stale, sibling = worktrees(checkout)
    head = git(installs.publisher, "rev-parse", "HEAD")
    for project in (sibling, stale):
        installs.register(project, "0" * 40, head)
    if restore_fails:
        installs.refuse("install", sibling)
    run = subprocess.run
    interrupted: list[list[str]] = []

    def interrupt(
        command: list[str], **options: object
    ) -> subprocess.CompletedProcess[str]:
        result: subprocess.CompletedProcess[str] = run(command, **options)  # type: ignore[call-overload]
        if during in command and options.get("cwd") == stale and not interrupted:
            interrupted.append(command)
            raise KeyboardInterrupt("stopped")  # After Claude has acted.
        return result

    monkeypatch.setattr("tjentic.hosts.claude.plugins.subprocess.run", interrupt)
    with pytest.raises(KeyboardInterrupt, match="stopped"):
        update_claude(stale)
    announced = capsys.readouterr().err
    assert "claude plugin install team@project" in announced
    assert (f"If {sibling} lacks the plugin" in announced) is restore_fails
    restored = {record["projectPath"] for record in installs.records()}
    assert str(stale) in restored
    assert (str(sibling) in restored) is not restore_fails


def test_check_startup_reports_a_claude_install_without_a_registry_entry(
    checkout: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    claude_fixture(checkout, monkeypatch, [checkout])
    registry = checkout.parent / "profile/plugins/installed_plugins.json"
    save(registry, {"plugins": {}})
    with pytest.raises(TjenticError, match="no matching Git install receipt"):
        verify(Host.CLAUDE, checkout, environment(checkout))


def test_claude_update_removes_nothing_when_claudes_state_cannot_be_read(
    checkout: Path, installs: NativeInstalls, monkeypatch: pytest.MonkeyPatch
) -> None:
    stale, sibling = worktrees(checkout)
    head = git(installs.publisher, "rev-parse", "HEAD")
    installs.register(sibling, head, head)

    def unreadable(path: Path) -> dict[str, object]:
        if path == installs.registry:
            raise StartupError(f"Cannot read {path}.")
        return read_object(path)

    monkeypatch.setattr("tjentic.hosts.claude.plugins.read_object", unreadable)
    with pytest.raises(TjenticError, match="Cannot read"):
        update_claude(stale)
    assert installs.commands() == []


@pytest.mark.parametrize("failure", [TjenticError, OSError])
def test_claude_update_brings_other_plugins_current_when_one_publisher_fails(
    checkout: Path,
    installs: NativeInstalls,
    monkeypatch: pytest.MonkeyPatch,
    failure: type[Exception],
) -> None:
    stale, _ = worktrees(checkout)
    selected = resolve_claude(stale)
    gone = "gone@project"
    catalog = replace(
        selected,
        revisions={gone: None, **selected.revisions},
        sources={gone: PackageSource((checkout / "gone").as_uri(), "")},
    )
    head = published_head

    def read(identity: str, source: PackageSource, env: Mapping[str, str]) -> str:
        if identity == gone and failure is OSError:
            raise OSError("publisher folder is gone")
        return head(identity, source, env)

    monkeypatch.setattr("tjentic.hosts.claude.plugins.published_head", read)
    with pytest.raises(TjenticError, match="gone@project: "):
        claude.update(catalog, stale, [gone, IDENTITY], environment(stale))
    assert claude.installation(stale, IDENTITY, environment(stale)) is not None


@pytest.mark.parametrize(
    "ref", [None, "release", "light", "annotated", "refs/heads/release"]
)
def test_published_head_reads_the_commit_a_floating_source_names(
    checkout: Path, ref: str | None
) -> None:
    publisher = checkout.parent / "plugin"
    git(publisher, "branch", "release")
    git(publisher, "tag", "light")
    git(publisher, "tag", "-a", "annotated", "-m", "a tag object")
    head = git(publisher, "rev-parse", "HEAD")
    source = PackageSource(publisher.as_uri(), "", ref)
    assert published_head(IDENTITY, source, environment(checkout)) == head
    with pytest.raises(TreeError, match="current commit"):
        published_head(
            IDENTITY,
            PackageSource(publisher.as_uri(), "", "missing"),
            environment(checkout),
        )


def test_check_startup_ignores_an_inherited_git_directory(
    checkout: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    other = checkout.parent / "unrelated"
    git(checkout.parent, "init", "-q", str(other))
    claude_fixture(checkout, monkeypatch, [other], current=other)
    inherited = {"GIT_DIR": str(checkout / ".git"), "GIT_WORK_TREE": str(checkout)}
    inherited = environment(checkout) | inherited
    assert claude.installation(checkout, IDENTITY, inherited) is None


@pytest.mark.parametrize("scope", ["project", "user"])
def test_claude_update_names_a_shared_install_it_cannot_replace(
    checkout: Path, installs: NativeInstalls, scope: str
) -> None:
    stale, sibling = worktrees(checkout)
    head = git(installs.publisher, "rev-parse", "HEAD")
    installs.register(sibling, "0" * 40, head, scope=scope)
    before = installs.records()
    with pytest.raises(
        TjenticError, match=f"claude plugin uninstall team@project --scope {scope}"
    ):
        update_claude(stale)
    assert installs.commands() == ["update"]
    assert installs.records() == before


def test_check_startup_asks_codex_for_the_selection_a_stale_branch_lacks(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    stale, _ = worktrees(checkout)
    save_trust(checkout.parent / "profile", checkout)
    codex_fixture(stale, monkeypatch, "trusted")
    verify(Host.CODEX, stale, environment(stale))
    started = (stale / "server.log").read_text(encoding="utf-8").splitlines()
    assert started
    for line in started:
        selection = [arg for arg in json.loads(line) if arg.startswith("plugins=")]
        assert [tomllib.loads(arg)["plugins"] for arg in selection] == [
            {"team@project": {"enabled": True}}
        ]


def save_trust(profile: Path, project: Path) -> None:
    profile.mkdir(parents=True, exist_ok=True)
    (profile / "config.toml").write_text(
        f'[projects.{json.dumps(str(project))}]\ntrust_level = "trusted"\n',
        encoding="utf-8",
    )


def test_check_startup_rejects_modified_codex_package(
    checkout: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    codex_fixture(checkout, monkeypatch, "trusted")
    manifest = checkout.parent / "plugin" / "hooks" / "hooks.json"
    manifest.write_text("{}", encoding="utf-8")
    with pytest.raises(TjenticError, match="differ from its Git revision"):
        verify(Host.CODEX, checkout, environment(checkout))
    with codex_server(checkout, environment(checkout)) as server:
        assert codex.installed_revision(server, checkout, IDENTITY) is None


def repin(checkout: Path) -> None:
    publisher = checkout.parent / "plugin"
    git(publisher, "add", ".")
    git(publisher, "commit", "-qm", "publish new layout")
    pin_publisher(checkout)


def pin_publisher(checkout: Path) -> None:
    """Pin the marketplace to the publisher's current commit."""
    publisher = checkout.parent / "plugin"
    pin(
        checkout,
        {
            "source": "url",
            "url": publisher.as_uri(),
            "sha": git(publisher, "rev-parse", "HEAD"),
        },
    )


@pytest.mark.parametrize(
    "registered_source", ["declared", "wrong", "partial", "untrusted"]
)
def test_codex_uses_its_declared_hook_sources(
    checkout: Path, monkeypatch: pytest.MonkeyPatch, registered_source: str
) -> None:
    publisher = checkout.parent / "plugin"
    primary = publisher / ".codex-plugin/hooks.json"
    other = publisher / "native/company/start.json"
    custom = '"$PLUGIN_ROOT"/read company-policy'
    paths = [primary, other]
    save(
        publisher / ".codex-plugin/plugin.json",
        {
            "name": "team",
            "hooks": [f"./{path.relative_to(publisher).as_posix()}" for path in paths],
        },
    )
    for path, command in ((primary, custom), (other, "other")):
        save(
            path,
            {
                "hooks": {
                    "SessionStart": [
                        {"hooks": [{"type": "command", "command": command}]}
                    ]
                }
            },
        )
    repin(checkout)
    path = publisher / "hooks/hooks.json" if registered_source == "wrong" else primary
    native = [(path, custom), (other, "other")]
    mode = "untrusted" if registered_source == "untrusted" else "trusted"
    codex_fixture(
        checkout,
        monkeypatch,
        mode,
        native[:1] if registered_source == "partial" else native,
    )
    if registered_source == "declared":
        verify(Host.CODEX, checkout, environment(checkout))
    else:
        with pytest.raises(TjenticError, match=r"untrusted|Incomplete"):
            verify(Host.CODEX, checkout, environment(checkout))


def test_claude_verifies_exec_arguments_and_merged_inline_hooks(
    checkout: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    publisher = checkout.parent / "plugin"
    hook = {
        "type": "command",
        "command": "${CLAUDE_PLUGIN_ROOT}/reader",
        "args": ["rules for this team"],
    }
    save(
        publisher / ".claude-plugin/plugin.json",
        {"name": "team", "hooks": {"SessionStart": [{"hooks": [hook]}]}},
    )
    repin(checkout)
    for command in (
        "${CLAUDE_PLUGIN_ROOT}/reader rules for this team",
        "${CLAUDE_PLUGIN_ROOT}/reader",
    ):
        claude_fixture(
            checkout, monkeypatch, [checkout], commands=("first", "second", command)
        )
        if command.endswith("team"):
            verify(Host.CLAUDE, checkout, environment(checkout))
        else:
            with pytest.raises(TjenticError, match="Incomplete"):
                verify(Host.CLAUDE, checkout, environment(checkout))


@pytest.mark.parametrize("host", list(Host))
def test_skill_only_install_is_verified_without_a_startup_hook(
    checkout: Path, monkeypatch: pytest.MonkeyPatch, host: Host
) -> None:
    publisher = checkout.parent / "plugin"
    (publisher / "hooks/hooks.json").unlink()
    (publisher / "hooks").rmdir()
    skill = publisher / "skills/team/SKILL.md"
    skill.parent.mkdir(parents=True)
    skill.write_text("A team skill.", encoding="utf-8")
    repin(checkout)
    if host is Host.CODEX:
        codex_fixture(checkout, monkeypatch, "trusted", [], skill)
    else:
        claude_fixture(checkout, monkeypatch, [checkout], commands=())
    verify(host, checkout, environment(checkout))
    if host is Host.CODEX:
        codex_fixture(checkout, monkeypatch, "trusted", [])
    else:
        claude_fixture(checkout, monkeypatch, [], commands=())
    with pytest.raises(TjenticError, match="missing"):
        verify(host, checkout, environment(checkout))


@pytest.mark.parametrize(
    "receipt_state", ["native", "wrong revision", "extra untracked"]
)
def test_codex_validates_native_marketplace_acquisition_receipt(
    checkout: Path, monkeypatch: pytest.MonkeyPatch, receipt_state: str
) -> None:
    plugin = checkout.parent / "plugin"
    source = "https://registry.invalid/team.git"
    git(plugin, "remote", "add", "origin", source)
    revision = git(plugin, "rev-parse", "HEAD")
    save(
        plugin / ".codex-marketplace-install.json",
        {
            "source_type": "git",
            "source": source,
            "ref_name": None,
            "sparse_paths": [],
            "revision": "0" * 40 if receipt_state == "wrong revision" else revision,
        },
    )
    if receipt_state == "extra untracked":
        (plugin / "unexpected").write_text("extra", encoding="utf-8")
    codex_fixture(checkout, monkeypatch, "trusted")
    if receipt_state == "native":
        verify(Host.CODEX, checkout, environment(checkout))
    else:
        with pytest.raises(TjenticError, match="differ from its Git revision"):
            verify(Host.CODEX, checkout, environment(checkout))


@pytest.mark.parametrize("host", list(Host))
@pytest.mark.parametrize("registered", ["startup", "resume"])
def test_preflight_preserves_the_publishers_session_matcher(
    checkout: Path, monkeypatch: pytest.MonkeyPatch, host: Host, registered: str
) -> None:
    publisher = checkout.parent / "plugin"
    path = publisher / "hooks/hooks.json"
    package = json.loads(path.read_text(encoding="utf-8"))
    package["hooks"]["SessionStart"][0]["matcher"] = "startup"
    save(path, package)
    git(publisher, "commit", "-qam", "Run the publisher commands on a new session")
    pin_publisher(checkout)
    if host is Host.CODEX:
        codex_fixture(checkout, monkeypatch, "trusted", matcher=registered)
    else:
        claude_fixture(checkout, monkeypatch, [checkout], matcher=registered)
    if registered == "startup":
        verify(host, checkout, environment(checkout))
    else:
        with pytest.raises(TjenticError, match="Incomplete native SessionStart"):
            verify(host, checkout, environment(checkout))


def test_claude_blocks_missing_default_hook_from_pinned_install(
    checkout: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    claude_fixture(checkout, monkeypatch, [checkout], commands=())
    (checkout.parent / "native-claude-cache/hooks/hooks.json").unlink()
    with pytest.raises(TjenticError, match="Incomplete installed plugin"):
        verify(Host.CLAUDE, checkout, environment(checkout))


def test_floating_codex_package_requires_the_declared_remote_and_ref(
    checkout: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    source = "https://example.org/team/selected.git"
    plugin = checkout.parent / "plugin"
    git(plugin, "branch", "-M", "main")
    git(plugin, "remote", "add", "origin", "https://example.org/another.git")
    pin(checkout, {"source": "url", "url": source, "ref": "release"})
    codex_fixture(checkout, monkeypatch, "trusted")
    with pytest.raises(TjenticError, match="different Git source"):
        verify(Host.CODEX, checkout, environment(checkout))
    git(plugin, "remote", "set-url", "origin", source)
    with pytest.raises(TjenticError, match="needs release"):
        verify(Host.CODEX, checkout, environment(checkout))
    git(plugin, "tag", "release", "HEAD")
    verify(Host.CODEX, checkout, environment(checkout))


def test_claude_proof_verifies_the_selected_publisher_branch_offline(
    checkout: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    publisher = checkout.parent / "plugin"
    first = git(publisher, "rev-parse", "HEAD")
    git(publisher, "branch", "first", first)
    git(publisher, "switch", "-c", "second")
    (publisher / "team.rule").write_text("second", encoding="utf-8")
    git(publisher, "add", ".")
    git(publisher, "commit", "-qm", "other publisher branch")
    git(publisher, "switch", "first")
    source = {"source": "url", "url": publisher.as_uri(), "ref": "first"}
    pin(checkout, source)
    claude_fixture(checkout, monkeypatch, [checkout])
    offline = {**environment(checkout), "GIT_ALLOW_PROTOCOL": ""}
    verify(Host.CLAUDE, checkout, offline)

    pin(checkout, {**source, "ref": "second"})
    with pytest.raises(TjenticError, match="Missing publisher tree"):
        verify(Host.CLAUDE, checkout, offline)
    catalog = resolve_claude(checkout)
    with pytest.raises(TjenticError, match="does not match publisher ref second"):
        published_tree(
            Host.CLAUDE, catalog, IDENTITY, first, environment(checkout), acquire=True
        )
    with pytest.raises(TjenticError, match="Missing publisher tree"):
        verify(Host.CLAUDE, checkout, offline)


def publish_subdirectory(checkout: Path) -> Path:
    """Pin the team plugin from a publisher subdirectory that Codex copies."""
    publisher = checkout.parent / "publisher"
    package = publisher / "plugins" / "team"
    shutil.copytree(
        checkout.parent / "plugin", package, ignore=shutil.ignore_patterns(".git")
    )
    (publisher / "README.md").write_text("Publisher", encoding="utf-8")
    git(publisher, "init", "-q")
    git(publisher, "add", ".")
    git(publisher, "commit", "-qm", "publish team")
    remote = checkout.parent / "publisher.git"
    git(checkout.parent, "clone", "-q", "--bare", str(publisher), str(remote))
    pin(
        checkout,
        {
            "source": "git-subdir",
            "url": remote.as_uri(),
            "path": "plugins/team",
            "sha": git(publisher, "rev-parse", "HEAD"),
        },
    )
    installed = checkout.parent / "profile/plugins/cache/project/team/local"
    shutil.copytree(package, installed)
    return installed


def update_codex(checkout: Path) -> None:
    catalog = selected_catalog(checkout, codex.settings)
    catalog = codex.resolve(catalog, checkout, environment(checkout), refresh=True)
    codex.update(catalog, checkout, [IDENTITY], environment(checkout))


def test_codex_proves_a_pinned_publisher_subdirectory_offline(
    checkout: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    installed = publish_subdirectory(checkout)
    hooks = installed / "hooks/hooks.json"
    codex_fixture(
        checkout, monkeypatch, "trusted", [(hooks, "first"), (hooks, "second")]
    )
    offline = {**environment(checkout), "GIT_ALLOW_PROTOCOL": ""}
    with pytest.raises(TjenticError, match="Run tj plugins update --host codex"):
        verify(Host.CODEX, checkout, offline)
    update_codex(checkout)
    verify(Host.CODEX, checkout, offline)


@pytest.mark.parametrize("change", ["modified", "extra", "missing"])
def test_codex_refuses_a_changed_publisher_subdirectory_copy(
    checkout: Path, monkeypatch: pytest.MonkeyPatch, change: str
) -> None:
    installed = publish_subdirectory(checkout)
    hooks = installed / "hooks/hooks.json"
    codex_fixture(
        checkout, monkeypatch, "trusted", [(hooks, "first"), (hooks, "second")]
    )
    update_codex(checkout)
    manifest = installed / ".claude-plugin/plugin.json"
    if change == "modified":
        manifest.write_text('{"name": "other"}', encoding="utf-8")
    elif change == "extra":
        (installed / "unexpected").write_text("extra", encoding="utf-8")
    else:
        manifest.unlink()
    offline = {**environment(checkout), "GIT_ALLOW_PROTOCOL": ""}
    with pytest.raises(TjenticError, match=r"differs from|Incomplete installed"):
        verify(Host.CODEX, checkout, offline)
    catalog = selected_catalog(checkout, codex.settings)
    catalog = codex.resolve(catalog, checkout, offline, refresh=False)
    revision = catalog.revisions[IDENTITY]
    assert revision is not None
    tree = published_tree(
        Host.CODEX, catalog, IDENTITY, revision, offline, acquire=False
    )
    with codex_server(checkout, offline) as server:
        # Update reinstalls a copy that no longer matches its publisher.
        assert codex.installed_revision(server, checkout, IDENTITY, tree) is None


@pytest.mark.skipif(sys.platform == "win32", reason="Windows paths hold no line break")
def test_a_checkout_whose_path_has_a_line_break_is_its_own_settings_root(
    tmp_path: Path,
) -> None:
    checkout = tmp_path / "two\nlines"
    subprocess.run(["git", "init", "-q", str(checkout)], check=True)
    assert claude._settings_root(checkout, {}) == checkout.resolve()


def installed(root: Path, skills: Mapping[str, bytes]) -> Installation:
    for relative, content in skills.items():
        path = root / "skills" / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    return Installation(root, "0" * 40)


def test_installation_conventions_are_each_convention_skill_without_frontmatter(
    tmp_path: Path,
) -> None:
    install = installed(
        tmp_path,
        {
            "conventions/naming/SKILL.md": b"---\nname: naming\n---\nN",
            "conventions/naming/reference.md": b"not a convention",
            "conventions/empty/notes.md": b"no SKILL.md",
            "conventions/README.md": b"a file, not a folder",
            "tasks/review/SKILL.md": b"a task",
        },
    )

    assert install.conventions("python") == [Convention("python", "naming", "N")]


def test_installation_conventions_read_a_crlf_checkout_as_published(
    tmp_path: Path,
) -> None:
    skill = b"---\r\nname: naming\r\n---\r\nOne\r\nTwo\r\n"
    install = installed(tmp_path, {"conventions/naming/SKILL.md": skill})

    assert install.conventions("python") == [
        Convention("python", "naming", "One\nTwo\n")
    ]


def test_installation_without_conventions_has_none(tmp_path: Path) -> None:
    install = installed(tmp_path, {"tasks/quiz/SKILL.md": b"Q"})

    assert install.conventions("learning") == []


@pytest.mark.parametrize(
    ("folder", "content"), [("naming", b"\xff"), ("bad name", b"text")]
)
def test_installation_conventions_refuse_an_unreadable_skill(
    folder: str, content: bytes, tmp_path: Path
) -> None:
    install = installed(tmp_path, {f"conventions/{folder}/SKILL.md": content})

    with pytest.raises(StartupError, match=r"Cannot read .*SKILL\.md"):
        install.conventions("rust")


def test_update_refreshes_a_marketplace_only_the_client_declares(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    profile = tmp_path / "profile"
    save(
        profile / "plugins/known_marketplaces.json",
        {"journal": {"installLocation": str(tmp_path / "journal")}},
    )
    catalog = Catalog.project(
        tmp_path, {"notes@journal", "notes@unknown"}, publishers={}
    )
    assert catalog is not None
    commands: list[tuple[str, ...]] = []

    def unreachable(_where: Path, _environment: object, *args: str) -> None:
        commands.append(args)
        raise TjenticError("Claude plugin command failed: the host is unreachable.")

    monkeypatch.setattr(claude, "_plugin_command", unreachable)

    with pytest.raises(TjenticError, match="Missing marketplace"):
        claude.resolve(
            catalog, tmp_path, {"CLAUDE_CONFIG_DIR": str(profile)}, refresh=True
        )

    # TJ can't add a marketplace the project doesn't declare, and a failed refresh
    # leaves the copy Claude has.
    assert commands == [("marketplace", "update", "journal")]
    assert "Could not refresh marketplace journal" in capsys.readouterr().err
