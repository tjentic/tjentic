"""Accept two unrelated projects sharing a disposable native host profile."""

import json
import subprocess
from collections.abc import Callable, Sequence
from dataclasses import replace
from pathlib import Path
from typing import TYPE_CHECKING

from native_hosts.process import run, write
from native_hosts.registry import Fixture, Project

if TYPE_CHECKING:
    from verify_native_startup import Capture

type Rules = dict[str, str]
type Request = Callable[
    [Fixture, Path, dict[str, str], "Capture", Rules, int, Rules], None
]
type Blocked = Callable[
    [Fixture, Path, dict[str, str], "Capture", subprocess.CompletedProcess[str]], None
]


def _commit(repo: Path, env: dict[str, str], message: str) -> None:
    run(repo, env, "git", "add", ".")
    run(
        repo,
        env,
        "git",
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--quiet",
        "-m",
        message,
    )


def retire_selection(repo: Path, env: dict[str, str]) -> None:
    """Commit settings that name only a replaced marketplace, as old branches do."""
    identity = "old-rules@tjentic-project"
    write(
        repo / ".claude/settings.json",
        json.dumps({"enabledPlugins": {identity: True}}),
    )
    write(
        repo / ".codex/config.toml",
        f"[plugins.{json.dumps(identity)}]\nenabled = true\n",
    )
    _commit(repo, env, "Select the retired copies")


def _publisher(temp: Path, plugin: str) -> Path:
    return temp / (plugin + "-publisher")


def _project(
    temp: Path,
    env: dict[str, str],
    hosts: Sequence[Fixture],
    *,
    repository: str,
    market: str,
    plugin: str,
    document: str,
    rule: str,
    matcher: bool = False,
) -> Project:
    publisher = _publisher(temp, plugin)
    run(temp, env, "git", "init", "--quiet", str(publisher))
    write(
        publisher / ".claude-plugin/plugin.json",
        json.dumps(
            {"name": plugin, "description": f"Session instructions for {plugin}"}
        ),
    )
    write(publisher / document, rule)
    write(
        publisher / "read_rule.py",
        "import json\nimport sys\nfrom pathlib import Path\n"
        "body = (Path(__file__).parent / sys.argv[1]).read_text(encoding='utf-8')\n"
        "print(json.dumps({'hookSpecificOutput': "
        "{'hookEventName': 'SessionStart', 'additionalContext': body}}))\n",
    )
    hook = {
        "type": "command",
        "command": f'python -I "${{CLAUDE_PLUGIN_ROOT}}/read_rule.py" "{document}"',
    }
    group = {"hooks": [hook], **({"matcher": "startup"} if matcher else {})}
    write(
        publisher / "hooks/hooks.json",
        json.dumps({"hooks": {"SessionStart": [group]}}),
    )
    repo = temp / repository
    run(temp, env, "git", "init", "--quiet", str(repo))
    retire_selection(repo, env)
    case = Project(repo, market, plugin, document, rule)
    # Both native marketplace CLIs accept HTTPS Git sources. Git serves this
    # synthetic publisher from disk in the disposable user's profile.
    url = f"https://fixture.example.invalid/{market}.git"
    run(
        temp,
        env,
        "git",
        "config",
        "--global",
        f"url.{publisher.as_uri()}.insteadOf",
        url,
    )
    # The consumer has only native settings. The publisher hosts its catalog.
    write(publisher / ".gitattributes", "read_rule.py text eol=crlf\n")
    for host in hosts:
        host.select(case, publisher, url)
    _commit(publisher, env, "Publish local startup rule")
    _commit(repo, env, "Select the project plugin")
    return case


def verify_project_switches(
    temp: Path,
    env: dict[str, str],
    server: "Capture",
    control: Path,
    previous_rules: Rules,
    hosts: Sequence[Fixture],
    check_request: Request,
    *,
    check_blocked: Blocked | None = None,
) -> None:
    first = _project(
        temp,
        env,
        hosts,
        repository="shipping-desk",
        market="quayside",
        plugin="berth-log",
        document="dispatch/shift-card.note",
        rule="Record the berth number beside every departure entry.",
    )
    second = _project(
        temp,
        env,
        hosts,
        repository="letterbox",
        matcher=True,
        market="studio-tools",
        plugin="house-voice",
        document="notes/house-style.txt",
        rule="Address me as Rowan and sign each letter with a sunflower.",
    )
    # A worktree whose branch was cut before the project selected its plugin.
    old = temp / "shipping-desk-old"
    run(first.root, env, "git", "worktree", "add", "-q", "--detach", str(old), "HEAD~1")
    for host in hosts:
        host.trust_projects(env, first.root, second.root)
        if host.name == "claude":
            # Codex trusts a worktree through its main worktree; Claude asks for each.
            host.trust_projects(env, old)
        for case in (first, second):
            run(case.root, env, "tj", "plugins", "update", "--host", host.name)
            if not host.authorize(case.root, env):
                raise AssertionError(f"{host.name} accepted unreviewed fixture hooks")

        # Keep each native install receipt intact while losing a selected file.
        damage = host.damage(first, second, env)
        result = run(
            damage.project, damage.session, "tj", "plugins", "check", check=False
        )
        if not result.returncode or damage.diagnostic not in result.stderr:
            raise AssertionError(f"{host.name} damaged installation: {result}")
        if check_blocked is not None:
            check_blocked(host, damage.project, env, server, result)
        run(damage.project, damage.session, "tj", "plugins", "update")
        host.authorize(damage.project, damage.session)
        for repo, selected, excluded in (
            (first.root, first.rules, second.rules),
            (second.root, second.rules, first.rules),
            (first.root, first.rules, second.rules),
            (old, first.rules, second.rules),
            (control, {}, first.rules | second.rules),
        ):
            if repo != control:
                run(repo, env, "tj", "plugins", "check", "--host", host.name)
            check_request(
                host, repo, env, server, selected, 1, excluded | previous_rules
            )

        # The publisher moves on, and the old worktree repairs the shared install.
        first = replace(first, rule=f"Record the tide for every {host.name} departure.")
        publisher = _publisher(temp, first.plugin)
        write(publisher / first.document, first.rule)
        _commit(publisher, env, "Publish a newer rule")
        run(old, env, "tj", "plugins", "update", "--host", host.name)
        # A native client reviews hooks only where its own settings enable them.
        host.authorize(first.root, env)
        for repo in (first.root, old):
            run(repo, env, "tj", "plugins", "check", "--host", host.name)
            check_request(
                host, repo, env, server, first.rules, 1, second.rules | previous_rules
            )
        if run(old, env, "git", "status", "--porcelain").stdout:
            raise AssertionError(f"{host.name} changed the old worktree's files")
