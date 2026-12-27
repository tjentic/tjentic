# TJentic

TJentic opens Claude Code and Codex in your terminal or in T3 Code. You can resume a conversation, hand off a task or follow a linked pull request after you close the tab.

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    You([You]):::outside
    subgraph TJ[TJentic]
        Tj[tj command<br>and TJ's tools]:::inside
        Store[(TJ's store)]:::inside
    end
    Client[Claude Code or Codex,<br>unmodified]:::outside
    Market[Plugin marketplace]:::outside
    Forge[GitHub and Azure Boards]:::outside

    You -->|1 terminal or app command| Tj
    Tj -->|2 launches it with TJ's tools| Client
    Client -->|3 tool calls| Tj
    Tj -->|4 records sessions,<br>items and waits| Store
    Tj -->|5 creates items, follows<br>linked pull requests| Forge
    Tj -->|6 notices| Client
    Tj -->|7 copies the repository's<br>plugins at their pins| Market

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | You start each session in your project from a terminal or app |
| 2 | The client runs unchanged, with TJ's tools and instructions added through its own options |
| 3 | The agent creates tracker items and waits on pull requests through TJ's tools |
| 4 | TJ's store, one SQLite database in your state folder |
| 5 | Through your own `gh` sign-in, and Azure Boards' REST API |
| 6 | A notice reaches the session when a watched pull request needs attention |
| 7 | As each session starts, TJ loads a copy of each plugin the repository or your clone's personal layer selects, at the marketplace's pin; with none selected, it reads no pins |

[How TJentic is built](docs/architecture/README.md) has the detail.

To work on TJentic, read [what it is, who it's for and what it never does](https://github.com/tjentic/standards/blob/main/plugins/tjentic/skills/conventions/overview/SKILL.md) first.

After [installing TJentic](docs/sessions/README.md#install-tjentic), run `tj setup` in your project. It checks the commands and the project's plugins and prepares local T3 Code providers. Start with `tj claude`, `tj codex` or a [new chat in T3 Code](docs/sessions/README.md#start-a-chat-in-t3-code).

- [Set up a new computer](docs/sessions/README.md#set-up-a-new-computer)
- [Find and resume a past conversation](docs/sessions/README.md#find-a-past-conversation)
- [Create a tracker item once](docs/items/README.md)
- [Run a local check or hand off a task](docs/workflows/README.md)
- [Wait for a linked pull request](docs/workflows/README.md#wait-for-a-linked-pull-request)
- [Set up contributor plugins](docs/project-standards/README.md)

[Architecture](docs/architecture/README.md) · [Migration plan](plans/migration/PLAN.md) · [Contributor instructions](AGENTS.md)
