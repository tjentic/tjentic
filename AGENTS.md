# Working on TJentic

Keep shared contributor instructions here. The root `CLAUDE.md` imports this file with `@AGENTS.md`.

## Migrating from TJ Agents

TJentic will replace TJ Agents. Preserve the value of its research, incidents, tests and working code. TJentic owns managed sessions and injects workflow tools into Claude and Codex. Standards publishers own their rules, and each project chooses which to load.

For migration work, start with the [current checkpoint](plans/migration/PLAN.md#current-checkpoint). Use the capability’s legacy behavior and failures to decide what to keep or redesign. Independent capabilities can proceed in parallel once their shared interfaces are settled. Keep decisions, evidence and the next action in the tracked plan so another contributor can continue from a fresh clone.

## Verify a contribution

Keep shared fixes and project configuration in Git. When a change requires machine setup, ship the steps through the repo’s installer (`install.sh` on Unix and `install.ps1` on Windows). Verify from a fresh clone with a clean user profile.

Run the checks from the TJentic checkout.

```sh
uv sync --locked
uv run --locked ruff format --check
uv run --locked ruff check
uv run --locked mypy
uv run --locked pytest
uv build --wheel
uv run --locked tj plugins update --help
```

Verify the installed entry point when a change affects a provider or a user’s terminal.

When implementing a generic requirement, treat named examples as test cases. During review, trace each restriction to the requirement or an upstream contract and exercise a valid case the request never named.

For standards discovery, open two unrelated repositories with different plugin selections using the same native profile. Check the first request from the installed command against each repository’s selected publisher content.
