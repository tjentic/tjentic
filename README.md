# TJentic

TJentic (`tj`) is a runtime that enforces engineering rules for Claude Code and Codex so your workflow doesn't depend on what an AI agent remembers.

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    repo[("Any repository")]:::outside
    market["Plugin marketplace"]:::outside
    you(["You"]):::outside
    subgraph boundary["TJentic"]
        tj["tj command"]:::inside
        runtime["Background runtime"]:::inside
        store[("SQLite store")]:::inside
    end
    client["Claude Code or Codex"]:::outside
    forge["GitHub and Azure Boards"]:::outside

    repo -->|"1 selects plugins"| market
    you -->|"2 run tj claude<br>or tj codex"| tj
    tj -->|"3 reads plugin<br>choices"| repo
    tj -->|"4 checks versions"| market
    tj -->|"5 requests copies"| runtime
    tj -->|"6 records launch"| store
    tj -->|"7 starts client<br>with skills"| client
    client -->|"8 calls TJ tools"| tj
    tj -->|"9 creates items"| forge
    runtime -->|"10 follows<br>pull requests"| forge
    runtime -->|"11 sends notices"| client

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | Each project chooses its own plugins or none. It can set workflow rules separately in &grave;.tjentic/config.toml&grave; |
| 2 | Start in your project directory |
| 3 | TJ reads your project’s selection from &grave;.claude/settings.json&grave; and &grave;.codex/config.toml&grave;. You can add personal choices for one clone |
| 4 | TJ looks up pinned commits for plugins from the supported marketplace only. Other project plugins are skipped. The client handles personal plugins from other marketplaces |
| 5 | The runtime prepares a checked copy of each pinned plugin |
| 6 | TJ records the launch in your state folder once the selected plugins are ready |
| 7 | TJ starts the unmodified client with workflow tools and selected skills. Codex needs a trusted folder to load the skills |
| 8 | The agent can ask TJ to create a work item or follow a linked pull request. TJ records the owner and wait when the agent registers a pull request to watch |
| 9 | TJ creates items on GitHub through your GitHub CLI login or on Azure Boards through its REST API |
| 10 | TJ watches linked GitHub pull requests even after you close the tab |
| 11 | When a pull request needs attention, TJ notifies the owning session. Codex receives the notice when you next open the session through TJ |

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
    { source = "repo", target = "market", what = "selects plugins", detail = "Each project chooses its own plugins or none. It can set workflow rules separately in `.tjentic/config.toml`" },
    { source = "you", target = "tj", what = "run tj claude or tj codex", detail = "Start in your project directory" },
    { source = "tj", target = "repo", what = "reads plugin choices", detail = "TJ reads your project’s selection from `.claude/settings.json` and `.codex/config.toml`. You can add personal choices for one clone" },
    { source = "tj", target = "market", what = "checks versions", detail = "TJ looks up pinned commits for plugins from the supported marketplace only. Other project plugins are skipped. The client handles personal plugins from other marketplaces" },
    { source = "tj", target = "runtime", what = "requests copies", detail = "The runtime prepares a checked copy of each pinned plugin" },
    { source = "tj", target = "store", what = "records launch", detail = "TJ records the launch in your state folder once the selected plugins are ready" },
    { source = "tj", target = "client", what = "starts client with skills", detail = "TJ starts the unmodified client with workflow tools and selected skills. Codex needs a trusted folder to load the skills" },
    { source = "client", target = "tj", what = "calls TJ tools", detail = "The agent can ask TJ to create a work item or follow a linked pull request. TJ records the owner and wait when the agent registers a pull request to watch" },
    { source = "tj", target = "forge", what = "creates items", detail = "TJ creates items on GitHub through your GitHub CLI login or on Azure Boards through its REST API" },
    { source = "runtime", target = "forge", what = "follows pull requests", detail = "TJ watches linked GitHub pull requests even after you close the tab" },
    { source = "runtime", target = "client", what = "sends notices", detail = "When a pull request needs attention, TJ notifies the owning session. Codex receives the notice when you next open the session through TJ" },
]
```

</details>

## Get started

[Install TJentic](docs/sessions/README.md) and your preferred client. In a terminal, run `tj claude` or `tj codex` from your project. The usual client opens with TJ's workflow tools.

[Support for conversations started by apps and editors](designs/anywhere/requirements.md) is planned. The app, such as T3 Code, would still handle the conversation while TJ managed the workflow.

## What needs judgement?

**Does this patch fix the bug?** An AI agent can trace the failure, explore alternatives and weigh the evidence. That judgement is non-deterministic. Two reviews of the same patch can reach different conclusions.

**Is this the commit we reviewed?** Comparing commit IDs is deterministic. [`tj review`](docs/workflows/README.md#review-a-pull-request) posts a `review` status on the exact commit it reviewed. A repository can require that status to pass on GitHub before a pull request can merge.

Skills guide the agent's judgement. TJ can load a skill, but it can't guarantee the agent will follow it. When code could prevent a recurring mistake, that's a gap in the software.

## Who chooses the standards?

TJentic works in any codebase. Publishers write the skills. Your repository [selects plugins](docs/project-standards/README.md) or uses none. The [standards for developing TJentic](https://github.com/tjentic/standards) work in the native clients on their own, and TJ runs without them.

The goal is for any publisher to supply your standards. Today TJ manages pinned versions from [one marketplace](docs/project-standards/README.md#project-selection). Run `tj selection` to see which plugins and commits your project uses.

## Follow work across sessions

- [Create a tracker item once](docs/items/README.md) and [keep it with its owner](docs/items/README.md#keep-an-item-with-its-owner). Your repository can tell TJ to refuse a second session's attempt to take work another session has open.
- [Hand off a task](docs/workflows/README.md). Choose the capability the work needs, called a lane, and explain why. TJ selects the model and effort.
- [Wait for a linked pull request](docs/workflows/README.md#wait-for-a-linked-pull-request) even after you close the tab. TJ tracks the commit you registered for the wait. If it changes, TJ leaves the item open and notifies the owner. Run `tj item status ITEM` in the item's worktree to see its owner, handoffs and pull request waits.
- [Find and resume a past conversation](docs/sessions/README.md#find-a-past-conversation) in its original directory.

**Longer-term goals** include verifying that work is complete, merging automatically where a repository permits it and measuring how effectively agents finish tasks. See the [current limits](docs/architecture/README.md#current-limits) and [migration plan](plans/migration/PLAN.md).

## Contribute

Start with [what TJentic is, who owns what and what it never does](https://github.com/tjentic/standards/blob/main/plugins/tjentic/skills/conventions/overview/SKILL.md).

[How TJentic is built](docs/architecture/README.md) · [Contributor instructions](AGENTS.md)
