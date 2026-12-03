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
    api,
    public_repositories,
)

WRITABLE = ("name", "target", "enforcement", "conditions", "rules", "bypass_actors")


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
    """Update a ruleset, failing with GitHub's own reason when it refuses."""
    done = subprocess.run(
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
        capture_output=True,
        check=False,
    )
    if done.returncode != 0:
        raise SystemExit(
            f"{repository}: GitHub refused the update: {done.stderr or done.stdout}"
        )


def requires_checks(ruleset: dict[str, Any]) -> bool:
    return "required_status_checks" in {rule["type"] for rule in ruleset["rules"]}


def governing(repository: str, branch: str) -> dict[str, Any]:
    rulesets = [
        ruleset
        for ruleset in active_rulesets(repository, branch)
        if requires_checks(ruleset)
    ]
    if len(rulesets) != 1:
        raise SystemExit(
            f"{repository}: expected one active ruleset requiring status checks on "
            f"{branch}, found {len(rulesets)}"
        )
    return rulesets[0]


def require(repository: str, branch: str, folder: Path, *, dry_run: bool) -> None:
    ruleset = governing(repository, branch)
    changed = with_review(ruleset)
    if writable(ruleset) == changed:
        print(f"{repository}: already requires {REVIEW}")
        return
    saved = folder / f"{repository}.json"
    if saved.exists():
        raise SystemExit(
            f"{repository}: {saved} holds a ruleset that was never restored. "
            "Restore it, or delete it, first."
        )
    if dry_run:
        print(f"{repository}: would require {REVIEW} on ruleset {ruleset['id']}")
        return
    saved.parent.mkdir(parents=True, exist_ok=True)
    saved.write_text(json.dumps(ruleset, indent=2), encoding="utf-8")
    try:
        put(repository, ruleset["id"], changed)
    except SystemExit:
        # A lost reply may hide an update that GitHub applied, so the save goes only if
        # the ruleset is still as it was.
        if writable(governing(repository, branch)) == writable(ruleset):
            saved.unlink()
        raise
    print(f"{repository}: requires {REVIEW}; was saved in {saved}")


def restore(saved: Path, *, dry_run: bool, force: bool) -> None:
    repository = saved.stem
    ruleset = json.loads(saved.read_text(encoding="utf-8"))
    current = api(f"repos/{ORGANIZATION}/{repository}/rulesets/{ruleset['id']}")
    if writable(current) != with_review(ruleset) and not force:
        raise SystemExit(
            f"{repository}: its ruleset changed after the rollout, so restoring "
            "would undo that change. Check it, then use "
            "--restore --force REPOSITORY to restore this one anyway."
        )
    if dry_run:
        print(f"{repository}: would restore ruleset {ruleset['id']}")
        return
    put(repository, ruleset["id"], writable(ruleset))
    saved.unlink()
    print(f"{repository}: restored")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument(
        "--restore", action="store_true", help="write back the saved rulesets"
    )
    parser.add_argument("--dry-run", action="store_true", help="write nothing")
    parser.add_argument(
        "--force",
        nargs="+",
        default=[],
        metavar="REPOSITORY",
        help="restore these rulesets although they changed since the rollout",
    )
    arguments = parser.parse_args()
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    folder = cache / "tjentic" / "rulesets"
    if arguments.force and not arguments.restore:
        parser.error("--force applies only with --restore")
    unsaved = set(arguments.force) - {path.stem for path in folder.glob("*.json")}
    if unsaved:
        parser.error(f"--force names repositories with no save: {sorted(unsaved)}")
    if arguments.restore:
        # Every save, whatever became of its repository, so none is skipped unseen. A
        # refusal or a failure for one repository leaves the others to go on.
        failed = 0
        for saved in sorted(folder.glob("*.json")):
            try:
                restore(
                    saved,
                    dry_run=arguments.dry_run,
                    force=saved.stem in arguments.force,
                )
            except (SystemExit, subprocess.CalledProcessError) as error:
                print(f"{saved.stem}: not restored: {error}", file=sys.stderr)
                failed += 1
        return 1 if failed else 0
    for repository in public_repositories():
        require(
            repository["name"], repository["branch"], folder, dry_run=arguments.dry_run
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
