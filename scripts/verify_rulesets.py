"""Check that every public `tjentic/*` repository's default branch has a ruleset.

A pull request must be required, force pushes and deletion must be forbidden, and the
required checks must be ones that ran on the repository's latest merged pull request,
so a required check that never runs cannot lock the repository. The rules come from
GitHub's ruleset API, which any token can read for a public repository, so CI's own
`GITHUB_TOKEN` is enough. Private repositories can't have rulesets on this plan, and
CI's token doesn't see them, so TJ's merge check refuses them instead.
"""

import json
import subprocess
import sys
from itertools import chain

ORGANIZATION = "tjentic"
REQUIRED_RULES = {"pull_request", "non_fast_forward", "deletion"}


def api(path: str) -> object:
    """The JSON that `gh api` returns for a GET of `path`, across every page."""
    output = subprocess.run(
        ["gh", "api", "--paginate", "--slurp", path],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    ).stdout
    pages = json.loads(output)
    if all(isinstance(page, list) for page in pages):
        return list(chain.from_iterable(pages))
    return pages[0]


def public_repositories() -> list[dict[str, str]]:
    repositories = api(f"orgs/{ORGANIZATION}/repos?type=public&per_page=100")
    return [
        {"name": repo["name"], "branch": repo["default_branch"]}
        for repo in repositories
        if not repo["archived"]
    ]


def required_checks(rules: list[dict[str, object]]) -> set[str]:
    status_rules = [rule for rule in rules if rule["type"] == "required_status_checks"]
    checks = chain.from_iterable(
        rule["parameters"]["required_status_checks"] for rule in status_rules
    )
    return {check["context"] for check in checks}


def checks_that_ran(repository: str, branch: str) -> set[str] | None:
    """The check names on the latest merged pull request's head, or None if none."""
    pulls = api(
        f"repos/{ORGANIZATION}/{repository}/pulls"
        f"?state=closed&base={branch}&sort=updated&direction=desc&per_page=30"
    )
    merged = next((pull for pull in pulls if pull["merged_at"]), None)
    if merged is None:
        return None
    sha = merged["head"]["sha"]
    prefix = f"repos/{ORGANIZATION}/{repository}/commits/{sha}"
    runs = api(f"{prefix}/check-runs?per_page=100")["check_runs"]
    statuses = api(f"{prefix}/status")["statuses"]
    return {run["name"] for run in runs} | {status["context"] for status in statuses}


def problems_with(repository: str, branch: str) -> list[str]:
    rules = api(f"repos/{ORGANIZATION}/{repository}/rules/branches/{branch}")
    present = {rule["type"] for rule in rules}
    problems = [
        f"{branch} has no {missing} rule"
        for missing in sorted(REQUIRED_RULES - present)
    ]
    required = required_checks(rules)
    if not required:
        problems.append(f"{branch} requires no status check")
        return problems
    ran = checks_that_ran(repository, branch)
    if ran is not None:
        problems += [
            f"{branch} requires {check!r}, which did not run on its latest "
            "merged pull request"
            for check in sorted(required - ran)
        ]
    return problems


def main() -> int:
    failed = 0
    for repo in public_repositories():
        problems = problems_with(repo["name"], repo["branch"])
        failed += bool(problems)
        status = "; ".join(problems) if problems else "holds"
        print(f"{ORGANIZATION}/{repo['name']}: {status}")
        for problem in problems:
            print(f"::error::{ORGANIZATION}/{repo['name']}: {problem}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
