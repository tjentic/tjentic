# TJentic

TJentic opens Claude Code and Codex in your terminal. You can resume a conversation, hand off a task or follow a linked pull request after you close the tab.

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
        Listener[tj-listener]:::inside
        Store[(Session and<br>workflow database)]:::inside
    end
    Client[Claude Code or Codex,<br>unmodified]:::outside
    Market[Plugin marketplace]:::outside
    Forge[GitHub and Azure Boards]:::outside
    Kitty[Kitty window]:::outside
    System[logind and systemd]:::outside

    You -->|1 tj claude or tj codex| Tj
    Tj -->|2 launches it with TJ's tools| Client
    Client -->|3 tool calls| Tj
    Tj -->|4 sessions, items, waits| Listener
    Listener -->|5 records them| Store
    Listener -->|6 creates items, follows<br>linked pull requests| Forge
    Listener -->|7 notices| Client
    Client -->|8 installs the repository's<br>plugins at their pins| Market
    Tj -->|9 asks whether the system or<br>login session is stopping| System
    Listener -->|10 tj recover --open opens<br>a tab for each session| Kitty

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | You start each session from your project's directory |
| 2 | The client runs unchanged, with TJ's tools and instructions added through its own options |
| 3 | The agent creates tracker items and waits on pull requests through TJ's tools |
| 4 | The Python `tj` hands the store, recovery, trackers and waits to the Rust `tj-listener` |
| 5 | One SQLite database in your state folder |
| 6 | Through your own `gh` sign-in, and Azure Boards' REST API |
| 7 | A notice reaches the session when a watched pull request needs attention |
| 8 | `tj plugins update` installs the plugins the repository selects, at the marketplace's pins |
| 9 | When a session's terminal hangs up on Linux, the launcher asks logind through `busctl` and systemd through `systemctl`, to tell a closed tab from a logout or shutdown |
| 10 | `tj recover --open` reopens the sessions that were open at a shutdown or a crash, each in a tab of your Kitty window |

[How TJentic is built](docs/architecture/README.md) has the detail.

Read the [vision](VISION.md) first: what TJentic is, who it's for and what it never does.

With TJentic and your preferred native CLI installed, run `tj claude` or `tj codex` from your project. The native session opens in that directory with TJentic's workflow tools.

- [Install TJentic and open or resume a session](docs/sessions/README.md)
- [Find and resume a past conversation](docs/sessions/README.md#find-a-past-conversation)
- [Create a tracker item once](docs/items/README.md)
- [Run a local check or hand off a task](docs/workflows/README.md)
- [Wait for a linked pull request](docs/workflows/README.md#wait-for-a-linked-pull-request)
- [Set up contributor plugins](docs/project-standards/README.md)

[Vision](VISION.md) · [Architecture](docs/architecture/README.md) · [Migration plan](plans/migration/PLAN.md) · [Contributor instructions](AGENTS.md)
