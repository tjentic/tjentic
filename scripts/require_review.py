"""Require the `review` status in every public `tjentic/*` repository's default branch.

Each repository's governing ruleset gets `{"context": "review"}` among its required
status checks, and the Renovate app (ID 2740) as its one bypass actor, for pull
requests only, so Renovate's pin pull requests still merge unattended. The ruleset as
it was before the change is saved in `~/.cache/tjentic/rulesets/<repository>.json`,
and `--restore` writes it back. Run it as a repository administrator, after
`tj review` is released. `--dry-run` shows what would change and writes nothing.
"""

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Any

from verify_rulesets import (
    ORGANIZATION,
    RENOVATE_BYPASS,
    REVIEW,
    active_rulesets,
    public_repositories,
)

WRITABLE = ("name", "target", "enforcement", "conditions", "rules", "bypass_actors")


def saved_in() -> Path:
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    return cache / "tjentic" / "rulesets"


def writable(ruleset: dict[str, Any]) -> dict[str, Any]:
    """The fields of a ruleset that the update call accepts."""
    return {key: ruleset[key] for key in WRITABLE if key in ruleset}


def with_review(ruleset: dict[str, Any]) -> dict[str, Any]:
    """The ruleset requiring `review`, with Renovate as its one bypass actor."""
    changed = writable(ruleset)
    rules = []
    for rule in changed["rules"]:
        if rule["type"] == "required_status_checks":
            parameters = rule["parameters"]
            checks = parameters["required_status_checks"]
            if all(check["context"] != REVIEW for check in checks):
                checks = [*checks, {"context": REVIEW}]
            rule = {
                **rule,
                "parameters": {**parameters, "required_status_checks": checks},
            }
        rules.append(rule)
    changed["rules"] = rules
    changed["bypass_actors"] = [RENOVATE_BYPASS]
    return changed


def put(repository: str, ruleset_id: int, body: dict[str, Any]) -> None:
    subprocess.run(
        [
            "gh",
            "api",
            "-X",
            "PUT",
            f"repos/{ORGANIZATION}/{repository}/rulesets/{ruleset_id}",
            "--input",
            "-",
        ],
        input=json.dumps(body),
        text=True,
        encoding="utf-8",
        check=True,
        capture_output=True,
    )


def governing(repository: str, branch: str) -> dict[str, Any]:
    rulesets = [
        ruleset
        for ruleset in active_rulesets(repository, branch)
        if any(rule["type"] == "required_status_checks" for rule in ruleset["rules"])
    ]
    if len(rulesets) != 1:
        raise SystemExit(
            f"{repository}: expected one active ruleset requiring status checks on "
            f"{branch}, found {len(rulesets)}"
        )
    return rulesets[0]


def require(repository: str, branch: str, *, dry_run: bool) -> None:
    ruleset = governing(repository, branch)
    changed = with_review(ruleset)
    if writable(ruleset) == changed:
        print(f"{repository}: already requires {REVIEW}")
        return
    saved = saved_in() / f"{repository}.json"
    if saved.exists():
        raise SystemExit(
            f"{repository}: {saved} holds a ruleset that was never restored. "
            "Run --restore, or delete it, first."
        )
    if dry_run:
        print(f"{repository}: would require {REVIEW} on ruleset {ruleset['id']}")
        return
    saved.parent.mkdir(parents=True, exist_ok=True)
    saved.write_text(json.dumps(ruleset, indent=2), encoding="utf-8")
    put(repository, ruleset["id"], changed)
    print(f"{repository}: requires {REVIEW}; was saved in {saved}")


def restore(repository: str) -> None:
    saved = saved_in() / f"{repository}.json"
    if not saved.exists():
        print(f"{repository}: nothing saved")
        return
    ruleset = json.loads(saved.read_text(encoding="utf-8"))
    put(repository, ruleset["id"], writable(ruleset))
    saved.unlink()
    print(f"{repository}: restored")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument(
        "--restore", action="store_true", help="write back the saved rulesets"
    )
    parser.add_argument("--dry-run", action="store_true", help="write nothing")
    arguments = parser.parse_args()
    for repository in public_repositories():
        if arguments.restore:
            restore(repository["name"])
        else:
            require(repository["name"], repository["branch"], dry_run=arguments.dry_run)
    return 0


if __name__ == "__main__":
    sys.exit(main())
