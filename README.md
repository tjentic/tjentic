# TJentic

TJentic (`tj`) is an engineering governance runtime that delivers your project's standards to AI coding agents, tracks who owns each task and enforces rules that software can check.

<details>
<summary>How TJentic works today with Claude Code and Codex</summary>

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    you(["You"]):::outside
    repo[("Any repository")]:::outside
    subgraph boundary["TJentic"]
        tj["tj command"]:::inside
        runtime["Background runtime"]:::inside
        store[("SQLite store")]:::inside
    end
    market["Plugin marketplace"]:::outside
    client["Claude Code or Codex"]:::outside
    forge["GitHub and Azure Boards"]:::outside

    you -->|"1 choose plugins"| repo
    you -->|"2 run tj claude<br>or tj codex"| tj
    tj -->|"3 reads plugin<br>choices"| repo
    tj -->|"4 looks up pins"| market
    tj -->|"5 requests copies"| runtime
    tj -->|"6 records launch"| store
    tj -->|"7 loads plugins<br>and skills"| client
    client -->|"8 opens project"| repo
    client -->|"9 calls TJ tools"| tj
    tj -->|"10 creates items"| forge
    runtime -->|"11 follows<br>pull requests"| forge
    runtime -->|"12 sends notices"| client

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | You can choose plugins for any repository, or use none |
| 2 | Start in your project directory |
| 3 | TJ reads the project's selection from .claude/settings.json and .codex/config.toml. You can add personal choices for one clone |
| 4 | TJ looks up pinned commits for plugins from the supported marketplace only. The client decides whether to load plugins from other marketplaces according to its own settings |
| 5 | The runtime prepares a checked copy of each pinned plugin |
| 6 | TJ records the launch in your state folder once the selected plugins are ready |
| 7 | TJ starts the unmodified client with workflow tools and the selected plugins, including their skills and hooks. Codex needs a trusted folder to load the project selection |
| 8 | The client opens in your project directory |
| 9 | The agent can ask TJ to create a work item or follow a linked pull request. TJ records the owner and wait when the agent registers a pull request to watch |
| 10 | TJ creates items on GitHub through your GitHub CLI login or on Azure Boards through its REST API |
| 11 | TJ watches linked GitHub pull requests even after you close the tab |
| 12 | When a pull request needs attention, TJ notifies the owning session. Codex receives the notice when you next open the session through TJ |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "TJentic"
inside.tj = { name = "tj command" }
inside.runtime = { name = "Background runtime" }
inside.store = { name = "SQLite store", kind = "store" }
outside.you = { name = "You", kind = "person" }
outside.repo = { name = "Any repository", kind = "store" }
outside.client = { name = "Claude Code or Codex" }
outside.market = { name = "Plugin marketplace" }
outside.forge = { name = "GitHub and Azure Boards" }
moves = [
    { source = "you", target = "repo", what = "choose plugins", detail = "You can choose plugins for any repository, or use none" },
    { source = "you", target = "tj", what = "run tj claude or tj codex", detail = "Start in your project directory" },
    { source = "tj", target = "repo", what = "reads plugin choices", detail = "TJ reads the project's selection from .claude/settings.json and .codex/config.toml. You can add personal choices for one clone" },
    { source = "tj", target = "market", what = "looks up pins", detail = "TJ looks up pinned commits for plugins from the supported marketplace only. The client decides whether to load plugins from other marketplaces according to its own settings" },
    { source = "tj", target = "runtime", what = "requests copies", detail = "The runtime prepares a checked copy of each pinned plugin" },
    { source = "tj", target = "store", what = "records launch", detail = "TJ records the launch in your state folder once the selected plugins are ready" },
    { source = "tj", target = "client", what = "loads plugins and skills", detail = "TJ starts the unmodified client with workflow tools and the selected plugins, including their skills and hooks. Codex needs a trusted folder to load the project selection" },
    { source = "client", target = "repo", what = "opens project", detail = "The client opens in your project directory" },
    { source = "client", target = "tj", what = "calls TJ tools", detail = "The agent can ask TJ to create a work item or follow a linked pull request. TJ records the owner and wait when the agent registers a pull request to watch" },
    { source = "tj", target = "forge", what = "creates items", detail = "TJ creates items on GitHub through your GitHub CLI login or on Azure Boards through its REST API" },
    { source = "runtime", target = "forge", what = "follows pull requests", detail = "TJ watches linked GitHub pull requests even after you close the tab" },
    { source = "runtime", target = "client", what = "sends notices", detail = "When a pull request needs attention, TJ notifies the owning session. Codex receives the notice when you next open the session through TJ" },
]
```

</details>

</details>

**Anything that doesn't require AI judgement shouldn't be entrusted to AI judgement.**

Ask an agent to fix a bug. Finding the cause and deciding whether a patch fixes it take judgement. Loading the right version of your project's standards, keeping track of who owns the issue and checking that the latest commit passed review are jobs for software.

TJentic brings deterministic software and non-deterministic AI together. The goal is to take work from an issue to a verified change in any codebase, with your repository's rules in force even when you switch models, close a session or pick up the work in another tool.

## Get started

**TJentic is early in development.** Today it works with Claude Code and Codex. [Install TJentic](docs/sessions/README.md) and your preferred client, then run `tj claude` or `tj codex` from your project. The usual client opens with TJ's workflow tools.

## What needs judgement?

Suppose your project has a review skill that asks the reviewer to look for missing test cases.

- **Deliver the skill.** For each plugin TJ manages, it prepares a checked copy at the pinned version or stops the launch. Codex loads project and personal plugins only in trusted folders.
- **Review the fix.** The skill guides the agent as it looks for a case the patch missed. Two reviewers can reach different conclusions. Loading the skill can't guarantee that an agent follows it.
- **Require review of the latest commit.** [`tj review`](docs/workflows/README.md#review-a-pull-request) records a status on the exact commit it reviewed. If someone pushes another commit, the old review doesn't cover it. Your repository can require the new commit to pass review on GitHub before merging.

When an agent keeps making a mistake that code could prevent, that's a gap in TJentic.

## What we're building towards

Imagine reopening a task a week later. You can see who owns it, which work went to another agent, what changed and which checks still need to run. You can pick up where you left off without reconstructing the task from a chat transcript.

TJ should use the results of those checks to verify completion and merge automatically only when the repository allows it. We also want to measure how often agents finish tasks, which mistakes TJ prevents and where people still have to step in.

[Support for conversations started by apps and editors](designs/anywhere/requirements.md) is planned. An interface such as T3 Code would handle the conversation while TJ managed the engineering workflow.

See the [current limits](docs/architecture/README.md#current-limits) and [migration plan](plans/migration/PLAN.md).

## Who chooses the standards?

Any codebase can use TJentic with its own standards. Publishers write the skills. Your repository [selects plugins](docs/project-standards/README.md) in the client settings or uses none. Workflow policies such as [item ownership](docs/items/README.md#keep-an-item-with-its-owner) live separately in `.tjentic/config.toml`.

The [standards for developing TJentic](https://github.com/tjentic/standards) work in the native clients on their own, and TJ runs without them.

The goal is for you to choose standards from any publisher. Today TJ manages pinned versions from [one marketplace](docs/project-standards/README.md#project-selection). Run `tj selection` to see which plugins and commits your project uses.

## Follow work across sessions

- [Create a tracker item once](docs/items/README.md) and [keep it with its owner](docs/items/README.md#keep-an-item-with-its-owner). Your repository can tell TJ to refuse a second session's attempt to take work another session has open.
- [Hand off a task](docs/workflows/README.md). Choose the capability the work needs, called a lane, and explain why. TJ selects the model and effort.
- [Wait for a linked pull request](docs/workflows/README.md#wait-for-a-linked-pull-request) even after you close the tab. TJ tracks the commit you registered for the wait. If it changes, TJ leaves the item open and notifies the owner. Run `tj item status ITEM` in the item's worktree to see its owner, handoffs and pull request waits.
- [Find and resume a past conversation](docs/sessions/README.md#find-a-past-conversation) in its original directory.

## Contribute

Start with [what TJentic is, who owns what and what it never does](https://github.com/tjentic/standards/blob/main/plugins/tjentic/skills/conventions/overview/SKILL.md).

[How TJentic is built](docs/architecture/README.md) · [Contributor instructions](AGENTS.md)
