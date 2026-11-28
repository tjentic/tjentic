"""Drive a disposable native Claude Code profile."""

import json
from pathlib import Path

from native_hosts.process import run, write
from native_hosts.registry import Client, Damage, Project

name = Client.CLAUDE


def profile_record(env: dict[str, str]) -> Path:
    return Path(env["CLAUDE_CONFIG_DIR"]) / "plugins/installed_plugins.json"


def configure(home: Path, url: str, env: dict[str, str]) -> None:
    env.update(
        {
            "CLAUDE_CONFIG_DIR": str(home / ".claude"),
            "ANTHROPIC_BASE_URL": url,
            "ANTHROPIC_API_KEY": "fixture-only",
            "DISABLE_AUTOUPDATER": "1",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
            "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",
            "API_RETRY_MAX": "0",
        }
    )


def trust_projects(env: dict[str, str], *projects: Path) -> None:
    """Claude accepts its project-scoped install in this noninteractive profile."""


def select(case: Project, publisher: Path, external_url: str | None) -> None:
    settings: dict[str, object] = {"enabledPlugins": {case.identity: True}}
    if external_url:
        settings["extraKnownMarketplaces"] = {
            case.market: {"source": {"source": "git", "url": external_url}}
        }
        write(
            publisher / ".claude-plugin/marketplace.json",
            json.dumps(
                {
                    "name": case.market,
                    "owner": {"name": "Fixture"},
                    "plugins": [{"name": case.plugin, "source": "./"}],
                }
            ),
        )
    write(case.root / ".claude/settings.json", json.dumps(settings))


def prompt_command(prompt: str) -> list[str]:
    return ["claude", "-p", "--model", "claude-sonnet-4-5", "--max-turns", "1", prompt]


def authorize(project: Path, env: dict[str, str]) -> bool:
    """Claude enables the selected hooks with its native project install."""
    return True


def damage(first: Project, second: Project, env: dict[str, str]) -> Damage:
    session = env | {"CLAUDECODE": "1"}
    listing = run(second.root, session, "claude", "plugin", "list", "--json")
    (install,) = (
        row
        for row in json.loads(listing.stdout)
        if row["id"] == second.identity and row.get("projectPath") == str(second.root)
    )
    package = Path(install["installPath"])
    if b"\r\n" not in (package / "read_rule.py").read_bytes():
        raise AssertionError("Claude did not install the publisher's CRLF script")
    (package / "hooks/hooks.json").unlink()
    return Damage(second.root, session, "Incomplete installed plugin")
