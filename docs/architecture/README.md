# TJentic core architecture

TJentic's core is one Rust program, `tj`. It starts Claude Code and Codex for you, controls each one through that client's own interface, and runs the harness both of them share.

```mermaid
flowchart TB
    You([You]):::outside -->|1 start tj codex or tj claude, then type| Clients
    subgraph TJ[TJentic, the tj program]
        subgraph Clients[Claude Code and Codex, unmodified]
            CT[Codex terminal]:::inside
            CA[Codex app-server]:::inside
            CC[Claude Code]:::inside
        end
        XD[Codex driver]:::inside
        CD[Claude driver]:::inside
        subgraph Harness[Harness]
            Sessions[Sessions]:::inside
            Runtime[Background runtime]:::inside
            Messaging[Messaging]:::inside
            Tools[TJ's tools]:::inside
        end
        CT -->|2 your turns, relayed| XD
        XD <-->|3 app-server JSON-RPC| CA
        CD <-->|4 stream-json control, launch settings| CC
        XD & CD <-->|5 tool calls, turn events, reloads| Harness
    end
    Runtime -->|6 asks whether a branch moved| Pub[Standards publishers]:::outside
    Harness -->|7 pin updates, pull requests, work items| Forge[GitHub and Azure Boards]:::outside
    Clients -->|8 read and edit files| Repos[Your repositories and worktrees]:::outside
    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | You start a session with `tj codex` or `tj claude` and type in that client's own screen. Nothing else is started by hand. |
| 2 | Codex's terminal talks to its app-server only through TJ's relay, which adds TJ's tools and standards ([decision 4.1](#41-relay-codexs-terminal)). |
| 3 | The Codex driver controls the app-server over its JSON-RPC protocol, typed from the pinned version's schema ([3.2](#32-codex-driver)). |
| 4 | The Claude driver controls Claude Code with stream-json control messages when TJ runs it headless, and with launch settings while Claude's own screen is shown ([3.3](#33-claude-driver), [decision 4.2](#42-how-claudes-conversation-is-shown)). |
| 5 | Drivers hand the harness every tool call and turn event, and the harness tells drivers to reload, deliver a message or start a child. |
| 6 | The background runtime asks GitHub, every few seconds, whether a selected publisher's default branch moved ([3.4](#34-live-updates-and-pins)). |
| 7 | TJ opens and merges pin updates with your own `gh`, waits on pull requests and creates tracker items. |
| 8 | Claude Code and Codex work in your repository's worktrees, as they do without TJ. |

| Fact | Value |
| --- | --- |
| Status | Proposed 29 Nov 2026, waiting for Tommy's approval. No code is written until he approves. |
| Owner | Tommy (maintainer) |
| Scope | The core: the `tj` program, the Codex and Claude drivers, and the harness behind them |
| Decided before this page | [Full control of Claude and Codex](../../plans/migration/PLAN.md#full-control-of-claude-and-codex) and [Core rebuild](../../plans/migration/PLAN.md#core-rebuild) |
| Clients checked | Claude Code 2.1.332 and Codex 0.172.0, with throwaway profiles and a loopback model, 29 Nov 2026 (marked ✔) |
| Standards followed | `rust-standards@9b78177` and `agent-standards@36c631e` (this repository's pins), `documentation-standards@67d98d4` (its main branch, which this repository does not yet select) |

### In 30 seconds

- **One program, one process per session.** `tj codex` and `tj claude` each run one session and its driver. A background `tj runtime` serves every session: it watches publishers, moves pins, waits on pull requests and routes messages.
- **Codex is driven through its app-server, and its terminal is relayed.** TJ starts the app-server on a socket it owns. Codex's own terminal connects through TJ, which adds TJ's tools and standards to every thread ✔.
- **Claude is driven with stream-json.** Claude's own screen stays for your main conversation until TJ's ACP view is as good. A running Claude screen has no reload control point ✔, so that gap is recorded, not worked around.
- **A merge reaches running sessions.** The runtime notices a publisher's merge within seconds, opens and merges the pin update once its checks pass, then reloads every open session: `plugin/install` for Codex, `reload_plugins` for Claude ✔.
- **TJ chooses every subagent's lane.** Native spawning is off in both clients, and TJ's delegate tools keep everything Codex's own subagent tools offer. You can open any subagent, watch it and type to it from its own view.

---

## 1. How TJ runs

TJ is several ordinary programs (processes) on your machine. Each one has one job, so a crash in one session cannot take down another.

| Process | Started by | Runs until | Owns |
| --- | --- | --- | --- |
| `tj codex` or `tj claude` (a **session process**) | You, in a terminal tab | The session ends or you close the tab | One session: its driver, its client processes, the Codex relay and the answers to TJ's tools |
| `tj runtime` (the **background runtime**) | The first session process, when none is running | No session is open and no pull-request wait remains | The change feed, publisher copies, pin updates, pull-request waits and messages between sessions |
| Claude Code and Codex | The session process, in a process group of their own | Their session process ends | Unchanged client behaviour |

```mermaid
flowchart TB
    Term[codex --remote]:::theirs -->|1 WebSocket on TJ's socket| Relay
    subgraph SX[tj codex: one session]
        Relay[Relay]:::ours
        XD[Codex driver]:::ours
    end
    Relay -->|2 forwards, adds TJ's tools and standards| AS[codex app-server]:::theirs
    XD -->|3 own connection: reloads, children, messages| AS
    subgraph SC[tj claude: one session]
        CD[Claude driver]:::ours
    end
    CD -->|4 stdin and stdout, or launch flags| CL[claude]:::theirs
    RT[tj runtime]:::ours <-->|5 local socket| SX
    RT <-->|5 local socket| SC
    RT -->|6 conditional requests, pin pull requests| GH[GitHub]:::theirs
    classDef ours fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef theirs fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | Codex's terminal speaks JSON-RPC over a WebSocket. TJ gives it TJ's socket instead of the app-server's ✔. |
| 2 | The relay passes every message through, except that it adds TJ's tools and standards to the terminal's `thread/start` and answers TJ's own tool calls itself ✔. |
| 3 | The driver keeps its own connection for reloads, child threads and delivering messages ✔. |
| 4 | Headless, Claude reads stream-json on stdin and writes it on stdout. While Claude's own screen is shown, TJ controls it only through launch flags. |
| 5 | A **local socket** is an address on your machine that two processes use to talk, like a phone line that never leaves the house (a Unix socket on Linux, a named pipe on Windows). Sessions register here and receive new revisions and messages. |
| 6 | The runtime asks GitHub whether a branch moved, opens pin updates and merges them. |

Every TJ process reads and writes one SQLite database, `workflows.sqlite3`, which already holds sessions, launches, worktree claims, item requests and pull-request waits.

A **process group** (a Windows job object) is how the operating system ends a program together with every program it started. TJ puts each client in its own group, so closing a session never leaves an orphaned app-server or subagent running.

---

## 2. Crates, modules and the domain model

### 2.1 Workspace

[Rust project layout](https://github.com/tjentic/rust-standards/blob/9b78177ffc0f7898dabef2f4817686fc1b65a6ec/standards/convention/project-layout.md) asks for one package unless a concrete reason splits it. The Codex protocol types are that reason: they are generated, large and change only when the pinned Codex changes, so a separate crate keeps them from recompiling with every edit to TJ.

```text
Cargo.toml                 # [workspace] only
rust-toolchain.toml        # exact toolchain, as the listener pins today
clients.toml               # the pinned client versions: Codex 0.172.0, Claude Code 2.1.332
crates/
  tj/                      # the program: domain, drivers, runtime and adapters
    src/lib.rs
    src/main.rs
    tests/it/main.rs       # the one integration-test binary
  codex-schema/            # Rust types generated from the pinned Codex's JSON schema
    schema/                # `codex app-server generate-json-schema --experimental` output, committed
    build.rs               # typify turns the schema into Rust at build time
    src/lib.rs
```

`clients.toml` is the one place a client version is written. The schema generator, the native CI install and TJ's start-up version check all read it. Today CI pins Claude Code 2.1.296 while the machine runs 2.1.332; one file ends that drift.

### 2.2 Modules of `tj`

The layout follows the standard: a `domain` module holds the model, its ports and use cases, and every other top-level module is an adapter named for what it adapts. The domain does no I/O: no files, network or processes.

| Module | Kind | Holds | From |
| --- | --- | --- | --- |
| `main.rs` | Composition root | Reads arguments, environment and the clock, builds the adapters and calls the domain | New |
| `domain` | Domain | Areas in [2.3](#23-domain-model) | Listener's `domain`, extended |
| `cli` | Adapter | `clap` commands: `claude`, `codex`, `open`, `recover`, `sessions`, `item`, `report`, `status`, hidden `runtime` and `mcp` | Listener's `cli`, extended |
| `codex` | Adapter | Codex driver: app-server process, connection, relay, schema conversions | New |
| `claude` | Adapter | Claude driver: headless stream-json process, screen launch, control messages | New |
| `acp` | Adapter | TJ's ACP agent side, serving a Claude session to an ACP client | New, step 6 |
| `mcp` | Adapter | TJ's tools as an MCP server for Claude | Rewrites Python `watch/tools.py` |
| `ipc` | Adapter | The local socket between session processes and the runtime | New |
| `github` | Adapter | Issues, pull-request links, pin updates and the change feed | Listener's `github`, extended |
| `azure` | Adapter | Azure Boards work items | Listener, kept |
| `sqlite` | Adapter | The Diesel store and its migrations | Listener, kept |
| `history` | Adapter | Reading Claude and Codex transcripts for recovery | Listener, kept |
| `processes` | Adapter | Process table and process groups | Listener, extended |
| `git` | Adapter | Publisher mirrors and the plugin directories TJ owns | New |
| `workspace`, `worktree` | Adapter | A project's Git worktrees | Listener, kept |
| `project`, `config` | Adapter | A project's checked-in selections, and your files under `~/.config/tjentic` | Listener's `project`, extended |
| `terminal` | Adapter | Opening a tab (Kitty first) for `tj open` | Rewrites Python `hosts/terminal.py` |

To read the code, start at `main.rs`, then `domain/session/service.rs` (the loop every session runs), then one driver: `codex.rs`.

### 2.3 Domain model

Each area is a module under `domain`, named for its concept. Types take the clearest noun and let the module supply the context, so it is `lane::Setting`, not `LaneSetting`.

| Area | Main types | What it decides | Kind |
| --- | --- | --- | --- |
| `client` | `Client` (`Claude`, `Codex`) | Which client a session runs on. Each member answers its own facts, such as its executable and profile variable. | Enum, replacing the listener's `owner::Host` |
| `session` | `Session`, `Launch`, `Handle`, `Placement`, `Wrapper`, `Link`, `Claim` | One conversation, the TJ process holding it, its worktree and tracker links. Refuses a second writer. | Entities and values, kept |
| `driver` | `Driver` (port), `Event`, `Thread`, `Turn` | What TJ needs from any client ([3.1](#31-one-driver-port)) | Port and values |
| `lane` | `Lane` (`L1` to `L6`), `Setting` (model and effort), `Ladder`, `Assessment` | Which model and effort delegated work gets. An unknown lane is an error, never a fallback. | Enum and values |
| `plugin` | `Selection`, `Publisher`, `Plugin`, `Pin`, `Revision`, `Loaded`; ports `Feed` and `Pins` | Which plugins a project selects and at which pin; what each session has loaded | Values and ports |
| `standards` | `Conventions`, `Delivered` | The convention text put in front of the model, delivered once per revision | Values |
| `tool` | `Tool` (closed set), `Call`, `Output` | TJ's tools, their names and input schemas: one list for both clients | Enum and values |
| `delegation` | `Delegation` (aggregate root), `Child`, `child::State` | A session's children: start, message, follow-up, wait, interrupt, list, close | Aggregate |
| `message` | `Message`, `Recipient`, `Outcome` | A message to a session: stored, submitted, refused or unknown | Values, absorbing the listener's `delivery` |
| `report` | `Report` | An error with its session, versions, command and output | Entity |
| `item`, `tracker`, `forge`, `wait`, `owner`, `id`, `slug` | As today | Tracker items, references and pull-request waits | Kept |

A child's life is a state enum, as the domain-design standard asks. Each transition is a `&mut self` method on `Delegation` that returns an error when the move is not allowed, such as messaging a closed child.

```mermaid
stateDiagram-v2
    [*] --> Running: delegate
    Running --> Running: send_message (steers the turn)
    Running --> Idle: turn ends
    Idle --> Running: followup_task or send_message
    Running --> Idle: interrupt_agent
    Idle --> Closed: close_agent
    Closed --> Idle: resume_agent
```

The two port traits below are sketches for reading, not final code. The pinned Rust 1.95 allows `async fn` in a trait, and generics pick the implementation at compile time.

```rust
// domain/driver/ports.rs
/// What TJ needs from a client. The Codex and Claude adapters implement it.
pub(crate) trait Driver {
    /// Start or resume the session with TJ's plugins, standards and tools.
    async fn open(&mut self, start: &Start) -> Result<Opened, OpenError>;
    /// The next thing the client did: a tool call, a turn ending, a child's progress or an error.
    async fn next(&mut self) -> Option<Event>;
    /// Answer one of TJ's tool calls.
    async fn answer(&mut self, call: &tool::Call, output: tool::Output) -> Result<(), AnswerError>;
    /// Load new plugin revisions and their conventions into the running session.
    async fn reload(&mut self, loaded: &plugin::Loaded, conventions: &standards::Conventions)
        -> Result<(), ReloadError>;
    /// Deliver a message to the main thread or a child.
    async fn deliver(&mut self, to: Thread, message: &message::Message) -> message::Outcome;
}

// domain/plugin/ports.rs
/// Where TJ learns that a followed publisher branch moved. GitHub conditional requests first;
/// a hosted webhook relay can replace it without changing anything else.
pub(crate) trait Feed {
    async fn moved(&mut self, branches: &[Branch]) -> Result<Vec<Moved>, FeedError>;
}
```

### 2.4 Dependencies

Every general-purpose need is met by a maintained crate, as [dependency selection](https://github.com/tjentic/rust-standards/blob/9b78177ffc0f7898dabef2f4817686fc1b65a6ec/standards/convention/dependency-selection.md) requires. The facts below were read from crates.io on 29 Nov 2026. "Dependents" counts crates that depend on it directly.

| Need | Choice | Compared | Observed |
| --- | --- | --- | --- |
| Async runtime | `tokio` | None comparable; `rmcp` and the ACP SDK both require it | 1.54.1, 85 492 dependents |
| WebSocket for the relay | `tokio-tungstenite` | `async-tungstenite` (219), `fastwebsockets` (63), `tokio-websockets` (51) | 0.30.0, 4 089 dependents |
| Local socket on Linux and Windows | `interprocess` | `parity-tokio-ipc` (no release since 2021), `tipsy` (1 dependent) | 2.4.10, 302 dependents |
| Process groups and job objects | `process-wrap` | `command-group`, the same authors' predecessor, no release since 2023 | 11.0.0, 147 dependents |
| Codex wire types | `typify`, from the pinned schema | OpenAI's `codex-app-server-protocol` at release commit `3d86e43` (pulls in about 15 internal Codex crates); `codex-codes` (tracks Codex 0.169) | 0.10.2, 292 dependents |
| Claude wire types | `claude-codes`, see [open question 7](#7-open-questions) | `claude-agent-sdk` (last release 2025; the repository it names is gone), `claude-agent-sdk-rs` 0.6.4 (Feb 2026), `cc-sdk` 0.8.1 (Apr 2026) | 2.1.333, 1 dependent |
| MCP server for TJ's tools | `rmcp` (official) | — | 3.12.0, 2 659 dependents |
| ACP agent side | `agent-client-protocol` (official) | — | 5.6.1, 180 dependents |
| HTTP | `ureq`, kept | `reqwest` (async) | 3.5.2; one HTTP client, run on tokio's blocking pool |
| Store, CLI, errors, IDs | `diesel`, `clap`, `thiserror`, `anyhow`, `newtype-uuid`, kept | — | Decided in [the store record](../../plans/migration/STORE.md#diesel) |

Async code stays at the edges: drivers, the relay, the runtime's loops and the session loop. Domain values and their transitions are plain synchronous Rust, which is easier to read and test. Diesel is synchronous, so the store runs on tokio's blocking pool.

---

## 3. The drivers

### 3.1 One driver port

Both drivers implement `Driver`. The session loop never asks which client it has.

| Operation | Codex (app-server) | Claude, headless (stream-json) | Claude's own screen |
| --- | --- | --- | --- |
| Start | `codex app-server --listen unix://…`, then `codex --remote` through the relay ✔ | `claude -p --input-format stream-json --output-format stream-json --verbose --permission-prompt-tool stdio`, then `initialize` ✔ | `claude` with launch flags |
| Standards | `developerInstructions`, added to the terminal's `thread/start` ✔ | `initialize.appendSystemPrompt` ✔ | `--append-system-prompt` |
| Later standards | `thread/inject_items` with role `developer` ✔ | A context block on the next user message TJ sends | No control point |
| Plugins | `plugin/install` from TJ's local marketplace ✔ | `--plugin-dir` on a directory TJ owns ✔ | `--plugin-dir` |
| Reload | `plugin/install` again, then `skills/list` with `forceReload` ✔ | Update the directory in place, then `reload_plugins` ✔ | No control point ✔ |
| TJ's tools | `dynamicTools`; calls arrive as `item/tool/call` ✔ | An SDK MCP server: `sdkMcpServers`, calls as `mcp_message` ✔ | `--mcp-config` naming `tj mcp` |
| Lane of a child | `thread/start` with the lane's model and effort, or `thread/settings/update` ✔ | `--model` and `--effort` on the child, or `set_model` and `apply_flag_settings` ✔ | Through TJ's delegate tools only |
| Interrupt | `turn/interrupt` | `interrupt` ✔ | — |
| Errors | JSON-RPC errors, `error` notifications, exit status, and the `report` tool | Control errors, `result` errors, exit status, and `report` | Exit status and `report` |

### 3.2 Codex driver

**Starting.** `tj codex` records the launch, as `tj codex` does today, then starts `codex app-server --listen unix://<path>` in its own process group. It disables native subagents with `--disable multi_agent --disable multi_agent_v2`: turning off only the first leaves the v2 tools on ✔. The driver connects first, sends `initialize` with `experimentalApi: true` (needed for `thread/settings/update`) ✔, then starts Codex's own terminal as `codex --remote unix://<relay path>` in the same tab.

**The relay.** Codex's terminal speaks JSON-RPC over a WebSocket on the socket's `/rpc` path ✔. The relay accepts that connection, opens its own to the app-server and forwards every message both ways, with three exceptions:

- It adds TJ's tools to the terminal's `thread/start` and `thread/resume`, beside the terminal's own `codex_tui` tools, never instead of them ✔. It recognises the main thread by `threadSource: "user"`, because the terminal also starts a hidden title thread ✔.
- It adds the selected standards as `developerInstructions` ✔.
- It answers calls to TJ's tools itself and does not forward them. Codex sends a dynamic tool call to every subscribed connection and takes the first answer ✔, so forwarding would make TJ and the terminal race.

**Typing.** `crates/codex-schema` holds the schema that `codex app-server generate-json-schema --experimental --out schema` prints for the pinned version: 189 client methods ✔. `typify` turns it into Rust at build time. Only the `codex` adapter sees these types; it converts them into domain values at the edge. A CI job regenerates the schema from the pinned Codex and fails on any difference, as CI already does for Diesel's `schema.rs`.

**Live updates.** For each changed plugin the driver runs `plugin/install` from TJ's local marketplace directory, then `skills/list` with `forceReload: true`, then puts changed convention text in with `thread/inject_items` ✔. Re-running `plugin/install` refreshed an installed plugin ✔. `plugin/reconcile` returned `changedPlugins: []` in every test and is not used ✔. Codex sends only skill names, descriptions and paths to the model; the model reads a skill's body when it uses it ✔. That is why convention text goes in through `inject_items`.

**Messages.** The driver delivers a message with `turn/start` when the thread is idle and `turn/steer` while a turn runs. A passive notice that must not start a turn goes in with `thread/inject_items`, which the model sees before the next user message ✔.

**Errors.** A JSON-RPC error, an `error` notification, a schema mismatch or an unexpected exit becomes a `Report`. A schema mismatch names the method, the pinned version and the installed version.

### 3.3 Claude driver

Anthropic publishes no Rust SDK, so TJ speaks Claude's stream-json control protocol itself. Its types follow `@anthropic-ai/claude-agent-sdk@0.3.332`, the TypeScript SDK built for Claude Code 2.1.332, which defines 41 control request subtypes ✔. Native CI against the real client catches drift.

**Headless.** The driver starts `claude -p` in stream-json mode with `--permission-prompt-tool stdio`, `--plugin-dir` for each selected plugin and `--disallowedTools Agent`, then sends `initialize`:

- `appendSystemPrompt` carries the standards and TJ's instructions. It replaces any `--append-system-prompt` flag rather than adding to it, so the driver uses one or the other ✔.
- `sdkMcpServers` declares TJ's tools. Claude asks for each call with a `can_use_tool` control request, then sends the MCP call as `mcp_message`, and TJ's answer reaches the model as a tool result ✔. The tools are deferred: the model finds them by name and loads them on first use ✔.
- `forwardSubagentText: true` makes every child message carry `parent_tool_use_id` and `agent_id`, with `task_started`, `task_progress` and `task_notification` events ✔, so a view can show children at work.

**Live updates.** TJ owns each session's plugin directory. Claude cannot unload a plugin directory, and adding a second revision loads both ([plan](../../plans/migration/PLAN.md#full-control-of-claude-and-codex) ✔), so the driver replaces the files at the same path and sends `{"subtype": "reload_plugins"}`. The reply lists the loaded commands, agents and plugins with an `error_count`, and the next request carried the changed skill description and the new skill ✔. Without the reload, nothing changed after 15 seconds ✔. Changed convention text goes in a context block at the start of the next user message the driver sends.

**Lanes.** With an `ask` rule for `Agent`, Claude sends `can_use_tool` and accepts an `updatedInput` that changes the subagent's `model` and `effort`; without the rule, the call bypasses TJ ✔. That control works, but stream-json has no way to send a message to a running native subagent ✔ (a user message carrying its `agent_id` still went to the main conversation). Your requirement to message a subagent directly therefore needs TJ-driven children, so the Claude driver delegates the same way as Codex ([3.5](#35-lanes-and-delegation)) and disallows the native `Agent` tool.

**Errors.** `SendFeedback` is not offered to an API-key profile ✔. The driver still passes `--disallowedTools SendFeedback` for subscription profiles, and offers `report` instead.

**Claude's own screen.** Until TJ's view takes over ([decision 4.2](#42-how-claudes-conversation-is-shown)), `tj claude` starts the interactive `claude` with `--plugin-dir`, `--append-system-prompt`, `--mcp-config` naming `tj mcp` (a small stdio server that forwards to the session process), `--disallowedTools Agent SendFeedback` and permission rules that allow TJ's tools. Three things were checked and found missing in the interactive terminal:

| Missing | Checked |
| --- | --- |
| Live reload | Edited skills were still the old ones about 50 seconds later. Only `/reload-plugins`, typed by a person, loaded them ✔. |
| Permission routing | `--permission-prompt-tool` is ignored without `-p` ✔. |
| Pushing a message in | The hidden `--channels` flag reported "Channels are not currently available" ✔. |

TJ's existing `tj watch` monitor already delivers pull-request notices into Claude's screen ([PR #5](https://github.com/tjentic/tjentic/pull/5)). It is an adapter inside the client, which the plan wants to leave behind, so it stays only while Claude's own screen does ([open question 3](#7-open-questions)).

### 3.4 Live updates and pins

A publisher's merge reaches every open session without a restart and without a person. The pin, not the publisher's branch, decides what a session loads, so a running session and a fresh clone agree.

```mermaid
sequenceDiagram
    participant P as Publisher on GitHub
    participant R as tj runtime
    participant Pr as Project on GitHub
    participant S as Session process
    participant C as Claude or Codex
    R->>P: GET commits/main, If-None-Match (every 5 s)
    P-->>R: 304 unchanged, free
    Note over P: a pull request merges
    R->>P: GET commits/main, If-None-Match
    P-->>R: 200 with revision B
    R->>Pr: open the pin update to B (your own gh)
    Pr-->>R: required checks pass
    R->>Pr: merge the exact head
    R->>R: fetch B into TJ's publisher mirror
    R->>S: plugin p is now at B
    S->>C: Codex: plugin/install, skills/list, inject_items
    S->>C: Claude: replace the directory, reload_plugins
    C-->>S: the next turn sees B
```

| Part | Design |
| --- | --- |
| Port | `plugin::ports::Feed`, one trait for "a followed branch moved". The runtime polls each distinct publisher branch once, whatever the number of sessions. |
| First adapter | `github::Feed` sends `GET /repos/{owner}/{repo}/commits/{branch}` with the last `ETag` in `If-None-Match`. A 304 answer does not count against the rate limit (checked 29 Nov 2026). The token comes from `gh auth token`, so it is yours. |
| Back-off | A 401 re-reads the token. A 403 or 429 waits for `retry-after` or `x-ratelimit-reset`. A network failure keeps the last known state, retries with back-off and records one `Report`, not one per poll. |
| Later adapter | A hosted webhook relay implements the same `Feed`. Nothing else changes. |
| Pin updates | For every repository TJ has opened a session in whose default branch selects the publisher, the runtime commits the new `sha` to `.claude-plugin/marketplace.json` on a branch through GitHub's API, opens the pull request with your `gh`, and merges the exact head once the required checks pass. It never touches a local checkout. An open pin update from TJ or Renovate for the same plugin is reused, not duplicated. |
| Fallback | Renovate, set up for the whole organisation from [tj-agents/renovate-config@b4877a0](https://github.com/tj-agents/renovate-config/blob/b4877a0cdb07fc11bc32bfcf9878396ed8300d38/default.json), makes the same update when no TJ is running. |
| What a session loads | A session in a worktree loads each selected plugin at the pin on the project's default branch, unless its own branch changed that pin since it branched, in which case the branch's pin wins ([open question 2](#7-open-questions)). |
| At launch | A session loads its pinned revisions from TJ's own copies and fetches a missing one itself. Nothing waits for `tj plugins update`, which goes. |
| Copies | `git` keeps one bare mirror per publisher under `$XDG_STATE_HOME/tjentic/publishers/` and writes each revision's plugin tree once. Writing the pinned tree directly took seconds where the clients' own installers took minutes ([agent#197](https://github.com/tj-agents/agent/pull/197)). |
| When | A driver applies a reload between turns, never while you type: the relay never touches the composer, so an unsent draft survives. This keeps the rule of TJ Agents' [update gate](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/update/gate.rs) without its guesswork, because the driver sees turns directly. |

A pin moved by hand is a defect. On 29 Nov 2026 the lane rules merged in agent-standards reached no session, because nothing moved the agent-standards pin ([PR #28](https://github.com/tjentic/tjentic/pull/28)). That failure is an acceptance case in [step 3](#63-step-3-runtime-live-updates-and-pins).

### 3.5 Lanes and delegation

TJ, not the agent, chooses the lane. A delegate call carries the task, and TJ assesses it on the L6 lane with the selected agent-standards' `lanes` rules, records the `Assessment` with its reason, and starts the child on the chosen lane's model and effort. The `Ladder` maps each lane to a model and effort per client, with defaults in code and overrides in `~/.config/tjentic/lanes.toml`, as today. An unknown lane is an error, as in TJ Agents' [lane resolver](https://github.com/tj-agents/agent/blob/475d4d591c5b1e2963c7ea5feb281d7aad52d7e0/.agents/agent/resources/lanes/resolve.py).

Native spawning is off in both clients, and TJ's delegate tools replace it. They keep everything Codex 0.172.0's own subagent tools offer. The plan's names (`sendMessage`, `followupTask` and so on) are Codex's optional v2 set; the default set is v1 ✔.

| Codex v1 (default) | Codex v2 (`multi_agent_v2`) | TJ tool | Codex driver | Claude driver |
| --- | --- | --- | --- | --- |
| `spawn_agent` | `spawn_agent` (with `model`, `reasoning_effort`) | `delegate` (no model: TJ chooses) | `thread/start` on the lane, then `turn/start` | A headless `claude -p` child on the lane |
| `send_input` | `send_message` | `send_message` | `turn/steer` while running, else `turn/start` | A user message on the child's stdin |
| — | `followup_task` | `followup_task` | `turn/start` after the turn ends | The next user message |
| `wait_agent` | `wait_agent` (`timeout_ms`) | `wait_agent` | Waits for `turn/completed` | Waits for the child's `result` |
| — | `interrupt_agent` | `interrupt_agent` | `turn/interrupt` | `interrupt` |
| — | `list_agents` | `list_agents` | From `Delegation` | From `Delegation` |
| `close_agent`, `resume_agent` | — | `close_agent`, `resume_agent` | Stop following, `thread/resume` | End the process, `--resume` |

A child gets TJ's tools except the delegate set, so delegation is one level deep until a need for more appears. The terminal's own `codex_tui` tools pass through the relay; if one of them can start work on another thread, the relay leaves it out so every child stays on a lane (checked in step 2).

### 3.6 Opening a subagent

You can open any subagent, watch it work and type to it from its own view, without going through the main thread.

| Where | Open it | Watch it | Type to it |
| --- | --- | --- | --- |
| Codex's screen, native subagent | `alt+→` and `alt+←` cycle Main and each subagent ✔. The `←` command center lists only top-level threads ✔. | Live, mid-turn ✔ | Enter steers the running turn, or starts a new turn when idle; nothing reaches the main thread ✔ |
| Claude's screen, native subagent | Down, select it, Enter ✔ | Live ✔ | The "Message @name" box reaches only that child ✔ |
| A TJ child on Codex | `tj open <child>` opens a tab running `codex resume <id> --remote <relay>` ✔ | Live, mid-turn ✔ | Steers or starts a turn, as above ✔; the parent's terminal is unaffected ✔ |
| A TJ child on Claude | `tj open <child>` opens an ACP client on `tj acp --session <child>` | Every child message, through `forwardSubagentText`-style events | A prompt in that view becomes a user message on the child's stdin |

Two findings shape this. A thread TJ starts cannot be marked as a child: `thread/start` has no parent field, and a TJ thread did not appear in the terminal's `alt+→` cycle ✔. And ACP v1 lets a client cancel a child session but not prompt it, so TJ serves each Claude child to the ACP client as a session of its own.

### 3.7 TJ's tools and errors

`tool::Tool` is the closed list of TJ's tools, each with its name, description and input schema. The Codex driver serves it as `dynamicTools`, and the Claude driver serves it through MCP. A call becomes a `tool::Call` and its answer a `tool::Output`, whatever the client.

| Tool | Does | Core step |
| --- | --- | --- |
| `delegate` and the six tools in [3.5](#35-lanes-and-delegation) | Start and manage children on TJ's lanes | 4 and 6 |
| `report` | Records an error with session, `tj` and client versions, command and output, and offers an issue in this repository through `tj item create` | 1 |
| `create_item` | Creates a tracker item once, as today | 2 |
| `watch_pull_request` | Registers a pull-request wait, as today | 2 |

Drivers record their own failures as a `Report` too, so an error reaches the record even when the model never calls `report`. `tj report` lists them. Inside the code, each fallible operation returns its own `thiserror` enum, and only `main` and the command dispatch use `anyhow`, as the [error-handling standard](https://github.com/tjentic/rust-standards/blob/9b78177ffc0f7898dabef2f4817686fc1b65a6ec/standards/convention/error-handling.md) asks.

<details>
<summary>How the ✔ claims were checked</summary>

Each check ran on 29 Nov 2026 against the installed Claude Code 2.1.332 and Codex 0.172.0. `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `XDG_STATE_HOME` pointed at empty scratch folders, a loopback HTTP server stood in for the model and logged every request, and terminals ran inside `tmux`. No `tj` ran.

| Claim | Evidence |
| --- | --- |
| Codex schema and methods | `generate-json-schema --experimental` printed 189 client methods, including `plugin/install`, `skills/list`, `thread/inject_items`, `thread/settings/update`, `turn/steer` and `turn/interrupt`. The dynamic tool call is the server request `item/tool/call`. |
| Codex transport | `--listen` takes `stdio://`, `unix://`, `unix://PATH`, `ws://IP:PORT` and `off`. `--remote` takes `ws://`, `wss://` and `unix://`. The Unix socket answers with an HTTP 101 WebSocket upgrade. A second connection sees a thread's events after `thread/resume`. |
| Codex relay | A 62-line prototype relay added `dynamicTools` and `developerInstructions` to the terminal's `thread/start`, answered its own tool without forwarding, and sent its own `inject_items` and `turn/start`, which the terminal displayed. |
| Codex reload | A plain skill folder change sent `skills/changed` within milliseconds and the next turn listed it. A plugin change sent nothing until `plugin/install` ran again. |
| Codex instructions and lanes | `developerInstructions` and `inject_items` reached the next request in the given role. `thread/settings/update` changed the next request's model and `reasoning.effort`. `--disable multi_agent` removed `multi_agent_v1`; the v2 `collaboration` tools need `--disable multi_agent_v2`. |
| Codex attach before a first turn | `thread/resume` still answers "no rollout found". An `inject_items` right after `thread/start` creates the rollout, after which the terminal attached with the thread's tools. The relay makes this unnecessary. |
| Codex subagent views | Covered in [3.6](#36-opening-a-subagent); the loopback log showed each typed message only in the subagent's requests. |
| Claude `initialize` | Fields include `hooks`, `sdkMcpServers`, `agents`, `jsonSchema`, `systemPrompt`, `appendSystemPrompt` and `forwardSubagentText`. |
| Claude lanes | An `ask` rule produced `can_use_tool`; `updatedInput` with another agent type or model and effort changed the child's request. |
| Claude reload | `reload_plugins` answered with `error_count: 0`; the next request listed the changed and the new skill, and the skill's body was new. |
| Claude control | `set_model`, `apply_flag_settings` with `effortLevel`, and `interrupt` each took effect on the next request. |
| Claude interactive | No skill reload without `/reload-plugins`; `--permission-prompt-tool` unused; channels unavailable; the subagent view's message box reached only the child. |

</details>

---

## 4. Decisions

### 4.1 Relay Codex's terminal

**Recommendation: relay.** Codex's terminal connects to TJ's socket, and TJ forwards to the app-server.

| Choice | Chosen | Rejected because |
| --- | --- | --- |
| Relay the terminal through TJ | Yes | — |
| Let the terminal connect to the app-server directly, with TJ on a second connection | No | Codex sends each dynamic tool call to every subscribed connection and takes the first answer ✔, so TJ and the terminal would race. TJ also could not add its tools to a thread the terminal starts, and attaching to a TJ-started thread needs the `inject_items` workaround ✔. |

<details>
<summary>What relaying costs</summary>

| Cost | Answer |
| --- | --- |
| TJ must speak the terminal's WebSocket transport | `tokio-tungstenite`; checked with a working relay ✔ |
| A protocol change can break the relay | The relay rewrites only `thread/start`, `thread/resume` and TJ's tool calls, typed from the pinned schema; CI regenerates the schema on every client upgrade |
| Windows | Whether Codex's `unix://` works on Windows is unchecked ([open question 6](#7-open-questions)) |
| Socket paths | Codex maps every `unix://` path to a link under `/tmp/codex-daemon-<uid>/` ✔; TJ creates the relay socket itself and gives the app-server a short path |

</details>

### 4.2 How Claude's conversation is shown

**Recommendation: keep Claude's own screen for your main conversation until TJ's view is as good, and send subagents through TJ's delegate tools now.** TJ's view is an [Agent Client Protocol](https://agentclientprotocol.com) (ACP) agent built on the official Rust SDK, drawn by an existing ACP client.

| Option | Main conversation | Subagents: open, watch, type | Lanes | A merge reaches the session |
| --- | --- | --- | --- | --- |
| A. Claude's screen with native subagents | Claude's screen | Claude's screen ✔ | Not enforced: the agent chooses | No control point ✔ |
| **B. Claude's screen with TJ's delegate (recommended now)** | Claude's screen | `tj open` in an ACP client | TJ chooses | Children yes; main conversation no |
| C. TJ's ACP view (recommended once as good) | ACP client | ACP client | TJ chooses | Yes, `reload_plugins` ✔ |

B keeps the screen you know for the conversation you type in, and makes TJ choose every lane now: TJ's principles call a wrong lane a TJ gap. It gives up Claude's own subagent view, which A keeps. Its child view is the first piece of C, so nothing is built twice. A's only advantage over B is that view. If you prefer it until C, say so; lanes then stay the agent's choice in Claude's screen.

The gap that remains in B is real: a running Claude screen gets no reload, so a merge reaches it only when it is next started ✔. TJ records this in the plan as a client gap and shows which sessions lag in `tj status`. C closes it.

<details>
<summary>When TJ's view is as good: the switch criteria</summary>

Switch your main conversation to C when one ACP client, run through `tj claude`, passes all of these against Claude's own screen with the same project:

- Resume a past conversation in its recorded worktree.
- Show tool calls, diffs and permission prompts, and answer a permission prompt.
- Run slash commands and show plans.
- Show every child live, and send a child a message from its own view.
- Keep an unsent draft across a reload.
- Reload a merged publisher change with no restart.

Candidate clients are the plan's terminal clients, [Nori CLI](https://github.com/tilework-tech/nori-cli) and [Toad](https://github.com/batrachianai/toad), and [CodeCompanion.nvim](https://github.com/olimorris/codecompanion.nvim) in Neovim. None has been tried yet ([open question 4](#7-open-questions)). [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) is the reference for mapping stream-json to ACP; using it would take the control channel away from TJ.

</details>

---

## 5. What moves, what is rewritten, what is dropped

Code that moves is rewritten to the selected standards in the same change, and every new or moved function and type is checked against them before its pull request leaves draft. Tommy's choices in the [TJ Agents move-over list](https://claude.ai/artifact/QPxUzPUV6CWveFcvLcrv26) were still empty on 29 Nov 2026, so this section follows its recommendations and changes when he decides.

### 5.1 From TJentic at `5f2ee7d`

| Code | Path at [`5f2ee7d`](https://github.com/tjentic/tjentic/tree/5f2ee7d6416e285e7f5cf670cd116e08dd7d2b1f) | Decision |
| --- | --- | --- |
| Session store, launches, claims, Agent Store import | `listener/src/sqlite*`, `listener/src/domain/session.rs` | **Kept**, moved to `crates/tj`; already reviewed against the standards ([store record](../../plans/migration/STORE.md#standards-evidence)) |
| Recovery: transcripts, process table, worktrees | `listener/src/history/`, `processes.rs`, `workspace.rs`, `worktree.rs`, `cli/recover.rs` | **Kept** |
| Tracker items and adapters | `listener/src/domain/item*`, `domain/tracker.rs`, `github/issues.rs`, `azure*`, `project.rs`, `cli/items.rs` | **Kept**, and reviewed against the standards when moved, which the store record says has not happened yet |
| Pull-request waits | `listener/src/domain/wait.rs`, `forge.rs`, `owner.rs`, `github.rs`, `cli.rs` (`workflow serve`) | **Kept**; `serve` becomes `tj runtime` |
| Notice delivery | `listener/src/domain/delivery.rs`, `listener/src/hosts/*/watch.rs` | **Redesigned** as `message`, delivered by drivers |
| Launcher and host adapters | `src/tjentic/sessions/`, `src/tjentic/hosts/` | **Rewritten** as the two drivers; Python removed at cutover |
| Plugin selection and install | `src/tjentic/plugins/`, `hosts/*/plugins.py` | **Redesigned** as `plugin`; TJ no longer writes the clients' shared plugin registries, which is what let a stale worktree record shadow a new pin |
| Start-up registration check | `src/tjentic/plugins/startup.py` | **Dropped** with the SessionStart hooks |
| Lane table and assessment | `src/tjentic/workflows/lanes.py` | **Redesigned** as `lane`; `lanes.toml` and the `lane_decisions` table kept |
| MCP tool server | `src/tjentic/watch/tools.py` | **Rewritten** as `tool` and `mcp` |
| Claude monitor plugin | `src/tjentic/watch/plugin/` | **Kept only while Claude's own screen is** ([open question 3](#7-open-questions)) |
| Handoff and recipients | `src/tjentic/workflows/handoff.py`, `recipient.py` | **Rewritten** at cutover, with the routing cases from the closed [PR #11](https://github.com/tjentic/tjentic/pull/11) |
| Workflow runner and checks | `src/tjentic/workflows/runner.py`, `checks.py` | [Open question 8](#7-open-questions) |
| Native CI rig | `scripts/verify_native_*.py`, `scripts/native_hosts/` | **Kept** |

### 5.2 From TJ Agents

| Idea | Source | Decision |
| --- | --- | --- |
| An unknown lane is an error, never a fallback | [lane resolver@475d4d5](https://github.com/tj-agents/agent/blob/475d4d591c5b1e2963c7ea5feb281d7aad52d7e0/.agents/agent/resources/lanes/resolve.py) | **Kept** in `Lane::parse` |
| A client's whole process tree ends with it | [tj_hook.rs@7d650f8](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/bin/tj_hook.rs), [process.rs@7d650f8](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/process.rs) | **Kept**, rewritten on `process-wrap` |
| Reload between turns, never into your typing | [update gate@7d650f8](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/update/gate.rs) | **Kept**; the driver sees turns, so no guessing |
| Write the pinned tree directly | [agent#197](https://github.com/tj-agents/agent/pull/197) | **Kept** in `git` |
| One message route with explicit outcomes and no fallback | [message.rs@7d650f8](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/message.rs) | **Kept** in `message` |
| Codex `--remote`: same terminal, draft kept, next turn sees the new skill | [cli#172](https://github.com/tj-agents/cli/pull/172) | **Kept** as an acceptance case |
| Organisation-wide pin updates | [renovate-config@b4877a0](https://github.com/tj-agents/renovate-config/blob/b4877a0cdb07fc11bc32bfcf9878396ed8300d38/default.json) | **Kept** as the fallback |
| SessionStart binding, `TJ_*` variables, procedural hooks, typing `/reload-plugins` into the composer, reload through a shared daemon, polling relays, the bot identity | [Why TJ Agents broke](../../plans/migration/PLAN.md#full-control-of-claude-and-codex) | **Dropped** |

---

## 6. Build order

Each step ends with an installed build that passes its acceptance cases on Linux, with the Rust gate green on Windows and Ubuntu, before the next step starts. Every step's pull request is reviewed with the Rust standards as a primary dimension. "Native" means the real installed client against a loopback model with throwaway profiles.

| Step | Builds | Depends on |
| --- | --- | --- |
| 0 | Workspace, rulesets, CI | — |
| 1 | Shared domain and `tj runtime` skeleton | 0 |
| 2 | Codex driver and relay | 1 |
| 3 | Runtime live updates and pins | 2 |
| 4 | Delegation on Codex and `tj open` | 2 |
| 5 | Claude driver, headless | 1 |
| 6 | Claude's own screen, Claude delegation and the ACP child view | 5 |
| 7 | Cutover to one `tj` | 3, 4, 6 |

### 6.1 Step 0: workspace, rulesets and CI

Move `listener/` into `crates/tj` with no behaviour change; the installed binary keeps the name `tj-listener` until step 7, so the Python `tj` keeps working. Add `clients.toml` and provision branch rulesets on every TJentic repository.

| Case | Passes when |
| --- | --- |
| Nothing moved changed behaviour | Every existing Rust and Python test passes unchanged, and the native recovery and item-creation jobs pass |
| Rulesets hold | A pull request without passing required checks cannot merge on any `tjentic/*` repository |
| One client pin | CI installs the versions in `clients.toml`, so Claude Code is no longer 2.1.296 in CI |

### 6.2 Step 1: shared domain and the runtime skeleton

Add the `client`, `lane`, `plugin`, `standards`, `tool`, `report` and `message` areas, process groups, the `ipc` socket and `tj runtime` built from the listener's `serve`.

| Case | Passes when |
| --- | --- |
| Unknown lane | `Lane::parse("L7")` and a `lanes.toml` with an unknown lane are refused, naming it |
| Two-repo selection | Two unrelated fixture repositories with different selections produce different `Selection`s from the same profile |
| Same standards as today | The convention text TJ builds for a pin equals what the publisher's hook prints today for that pin |
| Report | A recorded `Report` holds session, `tj` and client versions, command and output |
| Containment | Ending a session process ends a dummy client and its grandchildren; a test process, not a model |
| Runtime reconnect | A session process re-registers after the runtime restarts, and no message is delivered twice |

### 6.3 Step 2: Codex driver and relay

`tj codex` in Rust: app-server, relay, standards, TJ's tools and the existing recovery rules.

| Case | Passes when |
| --- | --- |
| Codex `--remote` ([cli#172](https://github.com/tj-agents/cli/pull/172)) | Same terminal, the draft kept, and the next turn sees a newly installed skill |
| Standards once | The first request carries each selected publisher's text once, and an unselected control repository gets none |
| Tools | `create_item` and `watch_pull_request` round-trip from the terminal; the terminal never sees TJ's tool calls |
| Recovery | The six steps of the [native recovery harness](../../plans/migration/STORE.md#installed-acceptance) pass for Codex |
| Close | Closing the tab ends the launch and the app-server's process group |
| No stray spawning | No `codex_tui` tool or native tool starts work outside TJ |

### 6.4 Step 3: runtime live updates and pins

The `Feed` port with its GitHub adapter, pin updates, publisher mirrors and Codex reloads.

| Case | Passes when |
| --- | --- |
| Live pins A to B | A selected plugin moves from A to B in an open session beside an unchanged control plugin |
| No change | An unchanged publisher causes no reload and no request beyond the 304s |
| Failed reload | A broken revision B keeps A loaded, records a `Report` and retries at the next revision |
| Open draft | An unsent draft in the terminal survives the reload |
| Second project | A session in a second project with another selection reloads only its own plugins |
| Reconnect | After the runtime restarts, or the network drops and returns, the next move still arrives once |
| A merge reaches a running session | The 29 Nov 2026 failure: a merge to agent-standards opens TJentic's pin update, which merges once checks pass, and an open Codex session uses the new `lanes` rules with no restart ([PR #28](https://github.com/tjentic/tjentic/pull/28)) |
| No duplicate pin updates | With Renovate's update already open, TJ reuses it |
| Free polling | 304 answers leave `x-ratelimit-remaining` unchanged |

### 6.5 Step 4: delegation on Codex and `tj open`

| Case | Passes when |
| --- | --- |
| TJ's lane | The child runs on the assessed lane's model and effort when the parent asked for another |
| Every native feature | `send_message` steers a running child, `followup_task` starts its next turn, `wait_agent` returns on finish and on timeout, `interrupt_agent` stops its turn, `list_agents` shows each child's state, and `close_agent` and `resume_agent` round-trip |
| Independent and dependent work | Two independent investigations run at once, and a step that needs the first one's result waits for it |
| Open a child | `tj open <child>` attaches a second terminal; it watches mid-turn and its messages reach only the child |

### 6.6 Step 5: Claude driver, headless

| Case | Passes when |
| --- | --- |
| Standards once | `appendSystemPrompt` carries each selected publisher's text once, and none in an unselected control |
| A merge reaches a running session | The step 3 merge case passes for an open headless Claude session, through `reload_plugins` |
| Tools | TJ's tools round-trip through `mcp_message` |
| Native spawning off | The native `Agent` tool is absent, and `delegate` is offered |
| Errors | A failed control request and an unexpected exit each produce a `Report` |

### 6.7 Step 6: Claude's own screen, Claude delegation and the ACP child view

| Case | Passes when |
| --- | --- |
| Recovery | The six recovery harness steps pass for Claude's own screen |
| TJ's lane | A Claude child runs on Haiku at low effort when the parent asked for Opus, the check the plan first ran with `can_use_tool` |
| Every native feature | The step 4 table, for Claude children |
| Open a child | `tj open <child>` shows the child live in the chosen ACP client, and a prompt there reaches only the child |
| Recorded gap | The plan records that a running Claude screen gets no reload, and `tj status` marks such a session as behind its pin |

### 6.8 Step 7: cutover to one `tj`

The Rust `tj` replaces the Python package; publishers drop their SessionStart hooks and the bundled hook launcher.

| Case | Passes when |
| --- | --- |
| Fresh install | A fresh clone installs on Linux and Windows with clean profiles and no legacy source access |
| Standards discovery | Two unrelated repositories with different selections, opened from the installed `tj` with the same profile, each get their own publishers' content on the first request |
| Without TJ | Each publisher's skills still work in plain Claude Code and Codex |
| Handoff | The routing cases from the closed [PR #11](https://github.com/tjentic/tjentic/pull/11) pass on the Rust handoff |
| One command | Only `tj` is on your path; `tj-listener` is gone |
| Done | Both clients run under the core, every function and type follows the selected Rust standards, and Tommy has read and understood each step |

---

## 7. Open questions

- [ ] **1. Claude wire types** (owner: Tommy). *Recommendation:* use `claude-codes` for the stream-json types and send upstream the pieces TJ needs that it lacks: `reload_plugins`, and `initialize`'s `agents`, `sdkMcpServers` and `appendSystemPrompt`. Pin it to a commit until they are released. It is maintained (commits every day, versioned to the Claude Code release it tracks, Apache-2.0) but has one dependent, so the fallback is TJ's own types under `claude/`, written from the 2.1.332 SDK definitions.
- [ ] **2. May a session load a publisher's change before its pin moves?** (owner: Tommy). *Recommendation:* no. Follow the pin, so a session and a fresh clone always agree, and make the pin update fast instead: give a pin-only change a short required check, the native standards delivery check, rather than TJentic's full 15-minute run. A branch that deliberately changes a pin loads its own pin.
- [ ] **3. Claude's monitor plugin** (owner: Tommy). *Recommendation:* keep `tj watch` only while Claude's own screen is used, for pull-request notices and changed convention text, and delete it with the screen. Also check the messaging socket Claude 2.1.332 reports (`messaging_socket_path`, `--messaging-socket-path`) in step 6: if it is a supported way to put a message into a running session, it replaces the monitor.
- [ ] **4. Which ACP client draws TJ's view** (owner: Tommy). *Recommendation:* try Nori CLI, Toad and CodeCompanion.nvim in step 6 against the switch criteria in [4.2](#42-how-claudes-conversation-is-shown), and keep whichever passes; you already live in Neovim.
- [ ] **5. A client version TJ was not built for** (owner: Tommy). *Recommendation:* start anyway, warn once and record a `Report`, rather than refuse, so an automatic client update never stops your work. Native CI on the new version decides when `clients.toml` moves.
- [ ] **6. Codex's socket on Windows** (owner: Tommy). *Recommendation:* check `unix://` on Windows in step 2; Windows 10 and later have Unix sockets. If Codex refuses it, use a `ws://127.0.0.1` port that only the session process knows, and record the weaker isolation.
- [ ] **7. Where merge authority is read from** (owner: Tommy). *Recommendation:* one checked-in file per repository beside `.tjentic/tracker.toml`, read by the pin updater and the later `merge` tool, with the repository's ruleset enforcing the checks.
- [ ] **8. `tj workflow` at cutover** (owner: Tommy). *Recommendation:* retire it at step 7 unless you still use it; finish, wait and hold come back on the drivers afterwards.

---

## 8. Glossary

| Word | Meaning |
| --- | --- |
| ACP | Agent Client Protocol: a JSON-RPC protocol between an agent and a program that draws its conversation |
| App-server | Codex's JSON-RPC server, which its own terminal also uses |
| Child | A subagent TJ started for a session through `delegate` |
| Client | Claude Code or Codex |
| Conditional request | An HTTP request that sends the last `ETag`; GitHub answers 304 when nothing changed |
| Driver | TJ's code that controls one client through that client's own interface |
| Harness | Sessions, the background runtime, messaging and TJ's tools, shared by both drivers |
| Lane | A capability rung from L1 to L6 that sets a child's model and effort |
| MCP | Model Context Protocol, through which Claude calls tools a server provides |
| Pin | The exact publisher commit a project selects, in `.claude-plugin/marketplace.json` |
| Port | A trait in the domain for something outside it, such as a client or GitHub |
| Process group | The set of processes the operating system ends together; a job object on Windows |
| Publisher | A repository of standards plugins that also work without TJ |
| Relay | TJ's pass-through between Codex's terminal and its app-server |
| Runtime | The background `tj runtime` process shared by every session |
| Selection | The plugins a project chooses, with their pins |
| Session | One conversation with Claude or Codex, named by client and native ID |
| Stream-json | Claude Code's JSON-lines protocol on stdin and stdout when run with `-p` |
| Thread | Codex's word for a conversation; a session's main thread or a child |
| Turn | One request from you or TJ and everything the model does to answer it |
| WebSocket | A two-way message connection that starts as an HTTP request |

Sources, read 29 Nov 2026: [migration plan](../../plans/migration/PLAN.md), [store record](../../plans/migration/STORE.md), [TJ Agents sources](../../plans/migration/SOURCES.md), [contributor principles](../../AGENTS.md), [rust-standards@9b78177](https://github.com/tjentic/rust-standards/tree/9b78177ffc0f7898dabef2f4817686fc1b65a6ec/standards/convention), [documentation-standards@67d98d4](https://github.com/tjentic/documentation-standards/tree/67d98d4a1769b09e79749dae3f17d5d77b6144f9/standards/convention), [ACP v1 schema](https://github.com/agentclientprotocol/agent-client-protocol/tree/main/schema/v1), [Codex 0.172.0 release](https://github.com/openai/codex/releases/tag/rust-v0.172.0), [`claude-codes`](https://github.com/meawoppl/rust-code-agent-sdks), [TJ Agents move-over list](https://claude.ai/artifact/QPxUzPUV6CWveFcvLcrv26), [pin movement](https://github.com/tjentic/tjentic/pull/29), and the installed Claude Code 2.1.332 and Codex 0.172.0.
