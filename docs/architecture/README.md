# How TJentic is built

TJentic is one installed package with two programs: `tj`, a Python command you run, and `tj-listener`, a Rust program that `tj` calls for its store, recovery, trackers, pull-request waits and reviews. Claude Code and Codex run unmodified: `tj` launches them with TJ's tools and instructions added through each client's own options.

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    You([You]):::outside
    subgraph TJ[TJentic installation]
        Tj[tj<br>Python command]:::inside
        Tools[TJ's tool server<br>tjentic.watch.tools]:::inside
        Listener[tj-listener<br>Rust]:::inside
        Watcher[tj-listener serve<br>background watcher]:::inside
        Store[(workflows.sqlite3)]:::inside
    end
    Client[Claude Code or Codex,<br>unmodified]:::outside
    Market[Plugin marketplace<br>tjentic/marketplace]:::outside
    Forge[GitHub and Azure Boards]:::outside
    Kitty[Kitty window]:::outside

    You -->|1 tj claude, tj codex,<br>tj handoff, tj item, tj review| Tj
    Tj -->|2 launches it with TJ's<br>tools and instructions| Client
    Client -->|3 tool calls| Tools
    Tools -->|4 create an item,<br>register a wait| Listener
    Tj -->|5 sessions, recovery,<br>items, start the watcher| Listener
    Listener -->|6 reads and writes| Store
    Listener -->|7 creates items, posts a review's<br>comment and status| Forge
    Watcher -->|8 reads each waited issue's<br>linked pull requests| Forge
    Watcher -->|9 notices| Client
    Client -->|10 installs the pinned plugins,<br>when tj plugins update asks| Market
    Listener -->|11 runs a review's two<br>headless passes| Client
    Listener -->|12 tj recover opens<br>a tab for each session| Kitty
    Kitty -->|13 each tab runs<br>tj recover ID --pause-on-error| Tj

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | You start every session with `tj claude` or `tj codex`. `tj handoff`, `tj workflow`, `tj recover`, `tj sessions`, `tj item`, `tj plugins` and `tj review` run from a shell or from the agent's own shell. |
| 2 | `tj claude` starts Claude Code's own screen with `--mcp-config` for TJ's tool server, `--plugin-dir` for TJ's monitor plugin, `--disallowedTools=SendFeedback`, `--disallowedTools=Bash(gh api *statuses*)` and an appended system prompt. `tj codex` starts Codex's terminal with TJ's tool server as an MCP server. For a new session it first reads Codex's configuration through `codex app-server` and adds TJ's text to the developer instructions; for a resumed one it adds the text to the thread through `codex app-server`. `tj handoff` and `tj workflow` drive `codex app-server` over standard input and output to start and message threads. |
| 3 | The client calls `create_item` and `watch_pull_request` on the tool server, which runs as `python -m tjentic.watch.tools`. |
| 4 | The tool server runs `tj-listener items` to create an item and `tj-listener register` to record a wait on a linked pull request. |
| 5 | `tj` runs `tj-listener` subcommands: `sessions` to record a launch and lease its native session, `recover` to search saved conversations (`--search`), list unfinished work (`--list`) or reopen sessions in tabs (nothing at all, or `--open`), or to name the session an ID or title means, which `tj` then resumes in its own terminal, `worktree` for a worktree's identity, `review` to review a pull request, and `ensure`, which starts the background watcher while any wait is outstanding. |
| 6 | Both programs use one SQLite database, as [where state lives](#where-state-lives) says. |
| 7 | GitHub issues are created through the developer's own `gh`, and Azure Boards work items through its REST API. `tj-listener review` reads the pull request and posts its comment and `review` status through the same `gh`, files each finding outside the change that doesn't block as an item the same way `tj item create` does, as far as it can, and fetches its base and head with `git` over HTTPS. |
| 8 | The watcher reads each waited issue's closing pull requests through `gh`, at once, then after 15 seconds and at doubling intervals up to two minutes, and exits once no wait is left. |
| 9 | For Claude, the monitor plugin runs `tj watch`, which prints each notice as a line of JSON into the conversation. For Codex, the watcher runs `codex queue` to add the notice to the thread. |
| 10 | `tj plugins update` installs the plugins the checkout selects, at the marketplace's pins, with each client's own plugin commands. `tj claude` and `tj codex` refuse to launch when an installed copy doesn't match its pin. |
| 11 | `tj-listener review` runs Claude's `claude -p` twice in a new repository holding only the pull request's commits: `/code-review`, then TJ's brief with the selected conventions. Claude gets only Read, Grep and Glob, and loads no settings, hooks or MCP servers. Codex is refused until it can be confined the same way. |
| 12 | `tj-listener recover` asks Kitty, with `kitten @ ls` and `kitten @ launch` over the socket in `KITTY_LISTEN_ON`, to open one tab for each session its form chooses in the window `KITTY_WINDOW_ID` names: every session with unfinished work when given nothing, or with `--open` every session whose tab stopped while open. The sessions are those that ran in the current folder or below, and every session of a repository with a checkout there, grouped by repository (the Git folder its worktrees share); each repository's sessions are handled in turn. For each, it first brings back a deleted worktree where Git still registers it: its folder is written again in place from its own index with `git checkout-index`, keeping the registration, and a worktree moved by hand is reported instead. A folder Git has forgotten is reported, not made again. A lock file in the repository's Git folder is held while the repository's sessions are handled, so another run's repository is reported and left to it. |
| 13 | Each tab runs the installed `tj recover SESSION_UUID --pause-on-error`, which resumes the session in the tab, in the session's recorded folder with the state and client folders of the `tj` that opened it. The launcher records the launch and, once its client has run for a few seconds, that it started, which `tj-listener recover` waits for. |

---

## What runs

| Process | Started by | Lives until |
| --- | --- | --- |
| `tj` | You, or an agent's shell | The command finishes. For `tj claude` and `tj codex`, the client's terminal closes. |
| Claude Code or Codex's terminal | `tj claude` or `tj codex`, in the directory the session belongs to | You close it |
| `codex app-server` | `tj` for each Codex operation that needs it, over standard input and output | That operation finishes |
| TJ's tool server | The client, from the MCP options `tj` gave it | The client exits |
| `tj-listener <command>` | `tj` or the tool server | The command finishes |
| `claude -p`, a review pass | `tj-listener review`, in the review's repository | The pass finishes, its deadline passes or the review is stopped |
| `tj-listener serve` | `tj-listener ensure` or `register`, detached in its own process group, holding `pr-listener.lock` so only one runs | No wait is left |
| `tj watch` | Claude's monitor plugin, in a Claude session `tj` launched | The session ends |
| `codex app-server daemon` | `tj-listener`, before it queues a notice for a Codex thread | Codex stops it |

## Where state lives

| Place | Holds | Read and written by |
| --- | --- | --- |
| `workflows.sqlite3` in `$XDG_STATE_HOME/tjentic/`, or `%LOCALAPPDATA%\tjentic\` on Windows | Native sessions, launches and how each ended, tracker links, item requests, pull-request waits, their decisions and delivery receipts, reports, and messages with their receipts | `tj-listener`, which writes them and builds their tables. It copies an older database beside it, then upgrades it in place from version 7 on and replaces anything older, or builds beside Python's tables when only those exist. `tj workflow status` reads the waits. |
| The same database | Handoffs, workflow items, checks, deliveries and lane decisions | The Python `tj`, from `src/tjentic/workflows/schema.sql` |
| The same folder | `pr-listener.lock`, the watcher's `pr-listener.log`, and one `watch-*.lock` per subscribed session | `tj-listener` |
| `~/.config/tjentic/`, or `%APPDATA%\tjentic\` | `lanes.toml`, which the Python `tj` reads for each lane's model and effort, and `config.toml`, whose `[lanes]` table `tj-listener lanes` and `tj-listener review` read | `tj`, `tj-listener lanes`, `tj-listener review` |
| The repository | `.claude/settings.json` and `.codex/config.toml`, which select its plugins; `.tjentic/tracker.toml`, which selects its trackers; `.tjentic/config.toml`, whose `items` setting the `require-item` workflow reads in CI and whose `review` and `review-documents` settings `tj-listener review` reads at the base branch | `tj`, `tj-listener` |
| The clone's Git folder | `tjentic/config.toml`, the personal layer's extra plugins | `tj-listener selection` |
| `tjentic/reviews/` in the user's cache folder | One folder per running review: the new repository and the passes' state, removed when the review ends | `tj-listener review` |
| Each client's own profile | The installed plugins, and the saved conversations recovery reads | The client, `tj plugins update`, `tj-listener recover` |

A `tj-listener` built for a newer schema copies the database beside itself the first time it opens it, then upgrades it in place from version 7 on or replaces an older one. The installed `tj` may then refuse the upgraded database, so the [contributor instructions](../../AGENTS.md#verify-a-contribution) say how to point a development build at scratch folders.

---

## Module map

### The Rust crate, `tj/`

The crate is `tj-listener`, built into the Python wheel by `setuptools-rust` and installed beside `tj`. Each library module and each `domain` module is documented where it is declared or by its own `//!` comment, saying what it owns, and `cargo doc` shows it; this table is the map.

| Module | Owns |
| --- | --- |
| `cli`, in the binary | Each subcommand: `worktree`, `recover`, `sessions`, `items`, `lanes`, `selection`, `report`, `review`, and the workflow commands `init`, `ensure`, `serve`, `reconcile`, `register` and `watch` |
| `hosts`, in the binary | Delivering a notice to each client: a JSON line for Claude's monitor, `codex queue` for Codex |
| `domain::session`, `owner`, `id`, `slug` | Native sessions, TJ launches, how each launch ended and its tab, tracker links, and the use case that reopens the sessions whose tab stopped while open (`domain::session::service`), with the ports it needs for the process table, the records, the worktrees, the terminal's tabs and the clock |
| `domain::wait`, `forge`, `delivery` | Waits on a linked pull request, GitHub identities, which `tj-listener` names in its text by their full URL, and the notices recorded for an exact session, with the text each is given |
| `domain::item`, `tracker` | Creating a tracker item once across lost replies, restarts and concurrent callers, and provider-scoped item references |
| `domain::client`, `lane` | The two clients, their model families and efforts, and the lanes that map onto them |
| `domain::plugin`, `standards` | Plugin names, a project's selection, the marketplace's pins, and the convention text built from a plugin revision |
| `domain::report` | Reports: errors recorded with their session, the `tj` and client versions, the command and its output, numbered by the store |
| `domain::message` | Messages: text for one session, named by its sender so sending again stores nothing new, pending until the session's driver records a receipt |
| `domain::review` | A review of a pull request's exact head: its findings and status, what the review applies and what it held, the ports for GitHub, the passes, the checkout and the backlog where findings outside the change are filed, and the use case from `pending` to the result |
| `sqlite` | The database: its schema baseline, waits, receipts, sessions, item requests, reports and messages |
| `github`, `azure` | GitHub Issues and closing pull requests through `gh`, a reviewed pull request's reading, comment and status in `github::pull`, with the filing of its findings outside the change in `github::pull::filing`, and Azure Boards through its REST API, with the servers the user approved |
| `history` | Claude's and Codex's saved conversations, and which of them a session can still be resumed from or has open outside TJ (`history::Hosts`) |
| `project`, `project::selection`, `project::review` | `.tjentic/tracker.toml`, the `review` settings of `.tjentic/config.toml` at a commit, and the plugins selected by both clients' settings and the personal layer |
| `marketplace` | The marketplace's manifest, read from a copy of its repository |
| `revisions` | A plugin revision's tree on disk, and the conventions and task skills read from it |
| `headless`, `headless::claude` | Claude's headless mode as a review runs it: one confined pass under a deadline, and in `headless::claude` the second pass's brief, its settled decisions and the diff's path |
| `config` | The user's `config.toml` and its `[lanes]` table |
| `worktree`, `workspace` | A Git worktree, its filesystem identity and its default branch's files, the review's repository (`worktree::Detached`), a project's worktrees, and a repository's registered worktrees, which `tj recover` inspects, and writes again where Git still registers them (`worktree::repository`) |
| `terminal`, `clock` | The Kitty window TJ opens tabs in, through `kitten @`, and the system clock that the wait for reopened tabs reads |
| `processes`, `child`, `escape`, `excerpt` | The process table, child processes run to completion or stopped when asked, text made safe for the terminal, and excerpts for error messages |

The domain modules do no I/O. The adapters around them do, and the binary wires both together.

### The Python package, `src/tjentic/`

| Module | Owns |
| --- | --- |
| `cli` | The `tj` command and its subcommands |
| `sessions` | Launching and resuming `tj claude` and `tj codex`, the session lease, and the `codex app-server` client |
| `hosts` | Each client's plugin commands, terminal launch and the options that add TJ's tools |
| `standards`, `plugins` | `tj plugins update` and `tj plugins check`: the checkout's selection, the installed copies checked against the publisher's tree, and replaced marketplaces |
| `watch` | TJ's tool server, the wrapper that calls `tj-listener`, the check before a Codex notice, and Claude's monitor plugin |
| `workflows` | `tj handoff` and `tj workflow`: lanes, checks, deliveries and the recipient's launch |
| `review` | `tj review`: checks the plugins and runs `tj-listener review` with them |
| `tracker`, `listener` | Creating items through `tj-listener items`, and finding the installed `tj-listener` |
| `folders`, `locking`, `terminal`, `errors` | TJ's state and settings folders, file locks, Kitty tabs for handoffs, the wait for a key that keeps a failed tab on screen, and errors |

---

## Current limits

- `tj-listener lanes` and `tj-listener selection` work on their own, but `tj` doesn't call them. `tj handoff` and `tj workflow` take lanes from the Python `lanes.toml`, and plugin selection from the Python `plugins` module.
- Only `tj-listener review` calls `revisions` and `domain::standards`, to brief the reviewer. A session's conventions reach the model through the plugins each client loads itself.
- Nothing records a report outside the tests: step 3's driver and `report` tool will. `tj-listener report` lists what is recorded.
- Nothing sends a message or records its receipt outside the tests: the runtime and step 3's driver will. Review notices still go through the listener's own outbox, not `messages`.
- A new `tj handoff` opens its recipient in a Kitty tab, and refuses outside Kitty.
- Nothing reads `merge` in `.tjentic/config.toml`. Agents merge with their own `gh`, and the repository's ruleset decides what may merge.

## Why it is built this way

The Python `tj` came first, and TJ's core is being rebuilt in Rust. Meanwhile `tj` stays the command you run, and calls `tj-listener` for the parts already in Rust. The [core design](../../designs/core.md) records the rebuild, its build order and the options it weighed.
