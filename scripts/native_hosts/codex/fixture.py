"""Drive a disposable native Codex profile through its own hook review."""

import json
from pathlib import Path
from uuid import uuid4

import pexpect

from native_hosts.process import run, write
from native_hosts.registry import BlockedLaunch, Client, Damage, Project

name = Client.CODEX
prompt_marker = "Ask Codex to do anything"
messages_field = "input"


def profile_record(env: dict[str, str]) -> Path:
    return Path(env["CODEX_HOME"]) / "config.toml"


def configure(home: Path, url: str, env: dict[str, str]) -> None:
    env["CODEX_HOME"] = str(home / ".codex")
    write(
        profile_record(env),
        # A newer Codex release would otherwise open an update prompt that takes the
        # pinned client's keystrokes.
        "check_for_update_on_startup = false\n"
        'model = "gpt-5-codex"\nmodel_provider = "fixture"\n'
        '[model_providers.fixture]\nname = "fixture"\nwire_api = "responses"\n'
        f'base_url = "{url}/v1"\n'
        "requires_openai_auth = false\nsupports_websockets = false\n"
        "request_max_retries = 0\nstream_max_retries = 0\n",
    )


def trust_projects(env: dict[str, str], *projects: Path) -> None:
    with profile_record(env).open("a", encoding="utf-8") as config:
        for project in projects:
            config.write(
                f'\n[projects.{json.dumps(str(project))}]\ntrust_level = "trusted"\n'
            )


def select(case: Project, publisher: Path, url: str) -> None:
    config = (
        f"[plugins.{json.dumps(case.identity)}]\nenabled = true\n"
        f"\n[marketplaces.{json.dumps(case.market)}]\n"
        f'source_type = "git"\nsource = {json.dumps(url)}\n'
    )
    write(publisher / ".codex-plugin/plugin.json", json.dumps({"name": case.plugin}))
    write(
        publisher / ".agents/plugins/marketplace.json",
        json.dumps(
            {
                "name": case.market,
                "interface": {"displayName": case.market},
                "plugins": [
                    {
                        "name": case.plugin,
                        "source": {"source": "local", "path": "./"},
                        "category": "Productivity",
                        "policy": {
                            "installation": "AVAILABLE",
                            "authentication": "ON_INSTALL",
                        },
                    }
                ],
            }
        ),
    )
    write(case.root / ".codex/config.toml", config)


def authorize(
    project: Path, env: dict[str, str], on_blocked: BlockedLaunch | None = None
) -> bool:
    status = run(project, env, "tj", "plugins", "check", "--host", name, check=False)
    if not status.returncode:
        return False
    if not any(f"or {state}." in status.stderr for state in ("modified", "untrusted")):
        raise AssertionError(status.stderr)
    if on_blocked is not None:
        on_blocked(status)
    # Only this isolated profile's selected publisher hooks are reviewed.
    with pexpect.spawn(
        "codex",
        ["--no-alt-screen", "--no-daemon"],
        cwd=str(project),
        env=env,
        encoding="utf-8",
        timeout=30,
        dimensions=(50, 150),
    ) as terminal:
        terminal.expect_exact("Review hooks")
        terminal.send("2")
        terminal.send("\r")
        terminal.expect_exact("Trusting hooks")
        terminal.expect_exact("Ask Codex to do anything")
    return True


def damage(first: Project, second: Project, env: dict[str, str]) -> Damage:
    # The marketplace's own clone holds the document too. Damage the installed copy.
    (document,) = (Path(env["CODEX_HOME"]) / "plugins/cache").rglob(first.document)
    document.unlink()
    return Damage(
        first.root,
        env | {"CODEX_THREAD_ID": str(uuid4())},
        "differ from its Git revision",
    )
