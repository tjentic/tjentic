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
        Watcher[tj-listener runtime<br>background runtime]:::inside
        Store[(workflows.sqlite3)]:::inside
    end
    Client[Claude Code or Codex,<br>unmodified]:::outside
    Market[Plugin marketplace<br>tjentic/marketplace]:::outside
    Forge[GitHub and Azure Boards]:::outside
    Kitty[Kitty window]:::outside
    System[logind and systemd]:::outside

    You -->|1 tj claude, tj codex,<br>tj handoff, tj item, tj review| Tj
    Tj -->|2 launches it with TJ's<br>tools and instructions| Client
    Client -->|3 tool calls| Tools
    Tools -->|4 create an item,<br>register a wait| Listener
    Tj -->|5 sessions, recovery,<br>items, ensure the runtime| Listener
    Listener -->|6 reads and writes| Store
    Listener -->|7 creates items, posts a review's<br>comment and status| Forge
    Listener -->|8 ensure and register connect over<br>a local socket, starting it if none answers| Watcher
    Watcher -->|9 reads each waited issue's<br>linked pull requests| Forge
    Watcher -->|10 notices| Client
    Client -->|11 installs the pinned plugins,<br>when tj plugins update asks| Market
    Listener -->|12 runs a review's two<br>headless passes| Client
    Tj -->|13 asks whether the system or<br>login session is stopping| System
    Listener -->|14 tj recover --open opens<br>a tab for each session| Kitty
    Kitty -->|15 each tab runs<br>tj recover --resume| Tj

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | You start every session with `tj claude` or `tj codex`. `tj handoff`, `tj workflow`, `tj recover`, `tj sessions`, `tj item`, `tj plugins` and `tj review` run from a shell or from the agent's own shell. |
| 2 | `tj claude` starts Claude Code's own screen with `--mcp-config` for TJ's tool server, `--plugin-dir` for TJ's monitor plugin, `--disallowedTools=SendFeedback`, `--disallowedTools=Bash(gh api *statuses*)` and an appended system prompt. `tj codex` starts Codex's terminal with TJ's tool server as an MCP server. For a new session it first reads Codex's configuration through `codex app-server` and adds TJ's text to the developer instructions; for a resumed one it adds the text to the thread through `codex app-server`. `tj handoff` and `tj workflow` drive `codex app-server` over standard input and output to start and message threads. |
| 3 | The client calls `create_item` and `watch_pull_request` on the tool server, which runs as `python -m tjentic.watch.tools`. |
| 4 | The tool server runs `tj-listener items` to create an item and `tj-listener register` to record a wait on a linked pull request. |
| 5 | `tj` runs `tj-listener` subcommands: `sessions` to record a launch and lease its native session, `recover` to find saved conversations or, with `--open`, to reopen sessions, `worktree` for a worktree's identity, `review` to review a pull request, and `ensure`, before every session starts or resumes, which reaches the background runtime (8). |
| 6 | Both programs use one SQLite database, as [where state lives](#where-state-lives) says. |
| 7 | GitHub issues are created through the developer's own `gh`, and Azure Boards work items through its REST API. `tj-listener review` reads the pull request and posts its comment and `review` status through the same `gh`, files each finding outside the change that doesn't block as an item the same way `tj item create` does, as far as it can, and fetches its base and head with `git` over HTTPS. |
| 8 | `ensure`, before every session starts or resumes, and `register`, after it records a wait, connect to the runtime over its local socket and start it when none answers ([the runtime](#the-runtime)). When none can be reached they go on with a warning, but `tj watch` fails, since it waits for notices only a runtime sends. |
| 9 | The runtime reads each waited issue's closing pull requests through `gh`, when a session connects, then after 15 seconds and at doubling intervals up to two minutes while waits remain. |
| 10 | For Claude, the monitor plugin runs `tj watch`, which prints each notice as a line of JSON into the conversation. For Codex, the runtime runs `codex queue` to add the notice to the thread. |
| 11 | `tj plugins update` installs the plugins the checkout selects, at the marketplace's pins, with each client's own plugin commands. `tj claude` and `tj codex` refuse to launch when an installed copy doesn't match its pin. |
| 12 | `tj-listener review` runs Claude's `claude -p` twice in a new repository holding only the pull request's commits: `/code-review`, then TJ's brief with the selected conventions. Claude gets only Read, Grep and Glob, and loads no settings, hooks or MCP servers. Codex is refused until it can be confined the same way. |
| 13 | When a session's terminal hangs up on Linux, the launcher in `tj claude` or `tj codex` asks logind whether the system is preparing to shut down or the login session is closing, through `busctl`, and systemd whether the system is stopping, through `systemctl is-system-running`, allowing each one second, to tell a closed tab from a logout or shutdown ([how a terminal's ending is recorded](../sessions/README.md#how-a-tj-terminals-ending-is-recorded)). |
| 14 | `tj-listener recover --open` asks Kitty, with `kitten @ ls` and `kitten @ launch` over the socket in `KITTY_LISTEN_ON`, to open one tab for each session in the window `KITTY_WINDOW_ID` names. It first brings back a deleted worktree where Git still registers it: its folder is written again in place from its own index with `git checkout-index`, keeping the registration, and a worktree moved by hand is reported instead. A folder Git has forgotten is reported, not made again. A lock file in the repository's Git folder allows one `--open` at a time. |
| 15 | Each tab runs the installed `tj recover --resume SESSION_UUID --pause-on-error`, in the session's recorded folder with the state and client folders of the `tj` that opened it. The launcher records the launch and, once its client has run for a few seconds, that it started, which `tj-listener recover --open` waits for. |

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
| `tj-listener runtime` | `tj-listener ensure` or `register` when nothing answers on the runtime's socket, detached in a session of its own on Linux, or on Windows with no console window, and out of the tab's job where that job allows it, so closing a tab can end it otherwise. It holds the runtime's lock, so one runs for each state folder. | 30 seconds pass with no session connected and no wait left, or a session finds its program replaced by an update |
| `tj watch` | Claude's monitor plugin, in a Claude session `tj` launched | The session ends |
| `codex app-server daemon` | `tj-listener`, before it queues a notice for a Codex thread | Codex stops it |

### The runtime

`tj-listener runtime` is one process per state folder that every session reaches over a local socket. A session connects and says first which protocol it speaks; when nothing answers, it starts the runtime and tries again for up to 5 seconds. Two sessions starting at once both start one, one wins the lock and the other exits. Only the lock holder removes a socket file a killed runtime left. When a session connects after an update replaced the runtime's program, the runtime tells every open session it is leaving and exits, and that session starts the new build's runtime, so an update needs no other step. A session of another protocol is refused with "restart for updates". The runtime exits 30 seconds after the last session leaves when no wait remains, when its poller stops, and when its state folder is replaced, leaving the socket's path to that folder's runtime, or removed, taking its socket with it. When its socket file is gone, as when the end of a login session removes its folder, it binds again where a session would look and keeps polling. Leaving, it releases its socket and lock first, so a session arriving then starts the next runtime at once. Its poller holds `pr-listener.lock`, so it waits for the previous runtime's poller, or a `serve` from a build before the runtime, to finish rather than poll beside it. `XDG_RUNTIME_DIR` naming a folder that doesn't exist counts as unset.

## Where state lives

| Place | Holds | Read and written by |
| --- | --- | --- |
| `workflows.sqlite3` in `$XDG_STATE_HOME/tjentic/`, or `%LOCALAPPDATA%\tjentic\` on Windows | Native sessions, launches and how each ended, tracker links, item requests, pull-request waits, their decisions and delivery receipts, reports, and messages with their receipts | `tj-listener`, which writes them and builds their tables. It copies an older database beside it, then upgrades it in place from version 7 on and replaces anything older, or builds beside Python's tables when only those exist. `tj workflow status` reads the waits. |
| The same database | Handoffs, workflow items, checks, deliveries and lane decisions | The Python `tj`, from `src/tjentic/workflows/schema.sql` |
| The same folder | The runtime's `runtime.log`, the poller's `pr-listener.lock`, the database's `workflows.sqlite3.replace.lock`, `runtime.lock`, the runtime's lock, which holds its socket's path, one `watch-*.lock` per subscribed session, and one `deliveries/<host>-<conversation>.lock` per session a review notice went to, held while it is sent, so a notice for a session waits for a later round while another runtime is still sending to it | `tj-listener` |
| `$XDG_RUNTIME_DIR/tjentic/`, or `tjentic-<user number>/` in the temporary folder when that is unset, or in `/tmp` when the temporary folder can't hold it, mode 0700 | `runtime-<key>.sock`, the runtime's socket, where `<key>` comes from the state folder's path, so each state folder has its own runtime. On Windows the socket is the named pipe `\\.\pipe\tjentic-<user SID>-runtime-<key>`. | `tj-listener runtime` and `ensure` |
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
| `cli`, in the binary | Each subcommand: `worktree`, `recover`, `sessions`, `items`, `lanes`, `selection`, `report`, `review`, and the workflow commands `init`, `ensure`, `reconcile`, `register` and `watch`, with the hidden `runtime` in `cli::runtime` |
| `hosts`, in the binary | Delivering a notice to each client: a JSON line for Claude's monitor, `codex queue` for Codex |
| `domain::session`, `owner`, `id`, `slug` | Native sessions, TJ launches, how each launch ended and its tab, tracker links, and the use case that reopens the sessions whose tab stopped while open (`domain::session::service`), with the ports it needs for the process table, the records, the worktrees, the terminal's tabs and the clock |
| `domain::wait`, `forge`, `delivery` | Waits on a linked pull request, GitHub identities, which `tj-listener` names in its text by their full URL, and the notices recorded for an exact session, with the text each is given |
| `domain::item`, `tracker` | Creating a tracker item once across lost replies, restarts and concurrent callers, and provider-scoped item references |
| `domain::client`, `lane` | The two clients, their model families and efforts, and the lanes that map onto them |
| `domain::plugin`, `standards` | Plugin names, a project's selection, the marketplace's pins, and the convention text built from a plugin revision |
| `domain::report` | Reports: errors recorded with their session, the `tj` and client versions, the command and its output, numbered by the store |
| `domain::message` | Messages: text for one session, named by its sender so sending again stores nothing new, pending until the session's driver records a receipt |
| `domain::review` | A review of a pull request's exact head: its findings and status, what the review applies and what it held, the ports for GitHub, the passes, the checkout and the backlog where findings outside the change are filed, and the use case from `pending` to the result |
| `sqlite` | The database: its schema baseline, waits, receipts, sessions, item requests, reports and messages, and `sqlite::worker`, the thread that owns a store connection so async code awaits it |
| `ipc` | The local socket between sessions and the runtime: where a state folder's runtime listens (`endpoint`), the runtime's side (`listener`), a session's side, which starts the runtime when none answers (`link`), and the frames, JSON lines that open with each side's protocol number |
| `github`, `azure` | GitHub Issues and closing pull requests through `gh`, a reviewed pull request's reading, comment and status in `github::pull`, with the filing of its findings outside the change in `github::pull::filing`, and Azure Boards through its REST API, with the servers the user approved |
| `history` | Claude's and Codex's saved conversations, and which of them a session can still be resumed from or has open outside TJ (`history::Hosts`) |
| `project`, `project::selection`, `project::review` | `.tjentic/tracker.toml`, the `review` settings of `.tjentic/config.toml` at a commit, and the plugins selected by both clients' settings and the personal layer |
| `marketplace` | The marketplace's manifest, read from a copy of its repository |
| `revisions` | A plugin revision's tree on disk, and the conventions and task skills read from it |
| `headless`, `headless::claude` | Claude's headless mode as a review runs it: one confined pass under a deadline, and in `headless::claude` the second pass's brief, its settled decisions and the diff's path |
| `config` | The user's `config.toml` and its `[lanes]` table |
| `worktree`, `workspace` | A Git worktree, its filesystem identity and its default branch's files, the review's repository (`worktree::Detached`), a project's worktrees, and a repository's registered worktrees, which `tj recover --open` inspects, and writes again where Git still registers them (`worktree::repository`) |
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
- Nothing sends a message outside the tests. The runtime delivers a session's pending messages when the session connects naming its conversation, and records each receipt, but the Python launcher's `ensure` names none and disconnects at once. Review notices go through the listener's own outbox, not `messages`.
- The runtime's poll of pull-request waits and its Codex notices block, on a thread of their own.
- A new `tj handoff` opens its recipient in a Kitty tab, and refuses outside Kitty.
- Nothing reads `merge` in `.tjentic/config.toml`. Agents merge with their own `gh`, and the repository's ruleset decides what may merge.

## Why it is built this way

The Python `tj` came first, and TJ's core is being rebuilt in Rust. Meanwhile `tj` stays the command you run, and calls `tj-listener` for the parts already in Rust. The [core design](../../designs/core.md) records the rebuild, its build order and the options it weighed.
