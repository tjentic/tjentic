# Working on TJentic

Keep shared contributor instructions here. The root `CLAUDE.md` imports this file with `@AGENTS.md`.

## Migrating from TJ Agents

At the start of a migration task, read the current checkpoint and the handoff for the assigned capability in `~/Documents/tjterm/PLAN.md`. On a machine without the private plan, use the portable decisions in the [repository plan](plans/migration/PLAN.md) and the checkpoint supplied with the assignment. Include the current decision, legacy comparison and acceptance case when handing work to another agent.

TJentic will replace TJ Agents. Treat the months of research, design notes, incident reports, tests and working code in TJ Agents as migration sources. The rebuild addresses design decisions that repeatedly caused bugs. For example, coupling terminal lifecycle and machine setup to optional plugins made basic session operations depend on which plugins happened to be installed. TJentic owns terminal launch, session identity and injected workflow tools. Publishers own their optional standards and each project selects what it uses.

Evaluate each user-visible capability on its own merits. Establish who still needs it, trace the user action through TJ Agents, and inspect its tests and known failures. Reuse an implementation that fits TJentic. Preserve a useful outcome with a different implementation when the old dependencies caused problems. Record the evidence and reason for keeping, redesigning, deferring or retiring it. Independent capabilities can proceed in parallel. When several depend on the same interface, settle that contract first. For behavior shared by Claude and Codex, exercise the installed command on each host and record any difference.

In the PR or handoff, identify the standards the author received or read before editing and the evidence for that timing. Record later review and native acceptance tests separately. Mark missing evidence as unknown. At a major merge, update the checkpoint with the before-and-after result and next action.

Keep host selection in one place. When Claude and Codex implement the same operation differently, put the implementations in matching files under their host directories. Share the caller and the observable acceptance case across hosts.

## Verify a contribution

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
