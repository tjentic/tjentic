"""A `gh` double for `tj review`: one pull request, its comments and its statuses.

The scenario file names the pull request `gh pr view` returns, the repository the
current clone is, and the log each comment and status is appended to.
"""

import json
import os
import sys
from pathlib import Path


def main() -> int:
    scenario = json.loads(Path(os.environ["FAKE_GH"]).read_text(encoding="utf-8"))
    args = sys.argv[1:]
    log = Path(scenario["log"])
    if args[:2] == ["pr", "view"]:
        print(json.dumps(scenario["pull"]))
        return 0
    if args[:2] == ["repo", "view"]:
        print(json.dumps({"nameWithOwner": scenario["repository"]}))
        return 0
    if args[0] == "api" and args[1].endswith("/comments"):
        body = sys.stdin.read()
        if scenario.get("refuse_comments"):
            print("HTTP 422: Validation Failed", file=sys.stderr)
            return 1
        with log.open("a", encoding="utf-8") as stream:
            print(json.dumps({"comment": body, "path": args[1]}), file=stream)
        count = sum(1 for _ in log.open(encoding="utf-8"))
        print(json.dumps({"html_url": f"{scenario['pull']['url']}#comment-{count}"}))
        return 0
    if args[0] == "api" and "/statuses/" in args[1]:
        fields = dict(value.split("=", 1) for value in args[3::2])
        with log.open("a", encoding="utf-8") as stream:
            status = {"commit": args[1].rsplit("/", 1)[1], **fields}
            print(json.dumps({"status": status}), file=stream)
        print("{}")
        return 0
    print(f"unexpected gh call: {args}", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
