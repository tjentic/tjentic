"""Install the client versions pinned in `clients.toml` and check what was installed."""

import subprocess
import sys
import tomllib
from pathlib import Path

PACKAGES = {"codex": "@openai/codex", "claude": "@anthropic-ai/claude-code"}


def main() -> None:
    prefix = Path(sys.argv[1])
    pins = tomllib.loads(
        (Path(__file__).resolve().parents[1] / "clients.toml").read_text(
            encoding="utf-8"
        )
    )
    if pins.keys() != PACKAGES.keys():
        raise SystemExit(f"clients.toml must pin exactly {sorted(PACKAGES)}.")
    specs = [f"{PACKAGES[client]}@{pins[client]}" for client in PACKAGES]
    subprocess.run(
        ["npm", "install", "--prefix", prefix, "--no-audit", "--no-fund", *specs],
        check=True,
    )
    # npm 12 blocks install scripts by default, which leaves Claude Code's native
    # binary uninstalled. Running its postinstall again changes nothing where npm
    # already ran it.
    subprocess.run(
        ["node", "install.cjs"],
        cwd=prefix / "node_modules" / PACKAGES["claude"],
        check=True,
    )
    for client, version in pins.items():
        reported = subprocess.run(
            [prefix / "node_modules" / ".bin" / client, "--version"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
        ).stdout
        print(reported.strip())
        if version not in reported.split():
            raise SystemExit(f"{client} reports {reported!r}, not {version}.")


if __name__ == "__main__":
    main()
