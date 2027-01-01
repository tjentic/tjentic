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
| 4 | TJ looks up pinned commits in the marketplace the repository declares. The client decides whether to load plugins from other marketplaces according to its own settings |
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
    { source = "tj", target = "market", what = "looks up pins", detail = "TJ looks up pinned commits in the marketplace the repository declares. The client decides whether to load plugins from other marketplaces according to its own settings" },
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

## Get started

[Install TJentic](docs/sessions/README.md#install-tjentic) and your preferred client. Run [`tj setup`](docs/sessions/README.md#set-up-a-new-computer) in your project to check the client and the project's plugins and prepare local T3 Code providers.

Start a session with `tj claude`, `tj codex` or a [new chat in T3 Code](docs/sessions/README.md#start-a-chat-in-t3-code).

## What needs judgement?

**Does this patch fix the bug?** An AI agent can trace the failure, explore alternatives and weigh the evidence. That judgement is non-deterministic. Two reviews of the same patch can reach different conclusions.

**Is this the commit we reviewed?** Comparing commit IDs is deterministic. [`tj review`](docs/workflows/README.md#review-a-pull-request) posts a `review` status on the exact commit it reviewed. A repository can require that status to pass on GitHub before a pull request can merge.

Skills guide the agent's judgement. TJ can load a skill, but it can't guarantee the agent will follow it. When code could prevent a recurring mistake, that's a gap in the software.

## Who chooses the standards?

TJentic works in any codebase. Publishers write the skills. Your repository [selects plugins](docs/project-standards/README.md) in the client settings or uses none. Workflow policies such as [item ownership](docs/items/README.md#keep-an-item-with-its-owner) live separately in `.tjentic/config.toml`.

The [standards for developing TJentic](https://github.com/tjentic/standards) work in the native clients on their own, and TJ runs without them.

Any publisher can supply your standards: TJ loads them at the versions pinned by [the marketplace your repository declares](docs/project-standards/README.md#project-selection). Run `tj selection` to see which plugins and commits your project uses.

## Follow work across sessions

- [Create a tracker item once](docs/items/README.md) and [keep it with its owner](docs/items/README.md#keep-an-item-with-its-owner). Your repository can tell TJ to refuse a second session's attempt to take work another session has open.
- [Run each piece of work on the right model](docs/lanes/README.md). The agent judges the capability it needs, called a lane, before it starts. TJ then runs it in the same tab, a subagent or a new tab, on the model and effort of that lane.
- [Hand off a task](docs/workflows/README.md) to a new tab or chat yourself.
- [Wait for a linked pull request](docs/workflows/README.md#wait-for-a-linked-pull-request) even after you close the tab. TJ tracks the commit you registered for the wait. If it changes, TJ leaves the item open and notifies the owner. Run `tj item status ITEM` in the item's worktree to see its owner, handoffs and pull request waits.
- [Find and resume a past conversation](docs/sessions/README.md#find-a-past-conversation) in its original directory.

**Longer-term goals** include verifying that work is complete, merging automatically where a repository permits it and measuring how effectively agents finish tasks. See the [current limits](docs/architecture/README.md#current-limits) and [migration plan](plans/migration/PLAN.md).

## Contribute

Start with [what TJentic is, who owns what and what it never does](https://github.com/tjentic/standards/blob/main/plugins/tjentic/skills/conventions/overview/SKILL.md).

[How TJentic is built](docs/architecture/README.md) · [Contributor instructions](AGENTS.md)
