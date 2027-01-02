# How TJentic is built

TJentic is two Rust programs from one crate. `tj` holds its launchers, store, recovery, handoffs, trackers, pull-request waits and reviews. `tj-agent`, installed as `tj-claude` and `tj-codex`, is what [an app starts](#chats-in-apps) in place of a client. `install.sh` and `install.ps1` install both, and every command that starts a session or a review updates it first.

To be taught this page a piece at a time, with questions, use the [list of what there is to know](../../learning/concepts.toml), which a learning tool such as [tommystandards/learning](https://github.com/tommystandards/learning) reads.

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    You([You or an agent's shell]):::outside
    App[An app, such as T3 Code]:::outside
    subgraph TJ[TJentic]
        Tj[tj]:::inside
        Relay[tj-agent<br>one per app process]:::inside
        Runtime[tj runtime<br>background runtime]:::inside
        Store[(TJ's store)]:::inside
    end
    Client[Claude Code or Codex,<br>unmodified]:::outside
    Forge[GitHub and Azure Boards]:::outside

    You -->|1 tj claude, codex, handoff, recover,<br>item, review, register, watch| Tj
    Tj -->|2 reads and writes| Store
    Tj -->|3 creates items, posts a review's<br>comment and status| Forge
    Tj -->|4 ensure and register connect over<br>a local socket, starting it if none answers| Runtime
    Runtime -->|5 reads each waited issue's<br>linked pull requests| Forge
    Runtime -->|6 notices| Client
    Tj -->|7 runs a review's two<br>headless passes| Client
    Client -->|8 calls TJ's tools<br>through tj mcp| Tj
    App <-->|9 the client's own<br>protocol| Relay
    Relay <-->|10 the same messages, with<br>the project's standards| Client
    Relay -->|11 asks for settings and<br>records each chat| Tj

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | `tj` runs from a shell or a session. `main` resolves once who is calling, from the client's own markers, and TJ's folders and the clients' profiles, from the environment; no command takes a folder as a flag. `sessions` shows recorded sessions, their links and claims, `recover` finds saved conversations, `item` creates, shows and edits a work item with its fields, gives it to the session that does its work and lists the open ones with their owners, `register` records a wait on a linked pull request, `mcp` serves those two as the `create_item` and `watch_pull_request` tools to the session that starts it, `review` reviews a pull request, `lanes`, `selection` and `report` print what TJ knows, and `usage` prints what each client says its plan has left. |
| 2 | Every command uses one SQLite store, as [where state lives](#where-state-lives) says. |
| 3 | GitHub issues are created through the developer's own `gh`, and Azure Boards work items through its REST API. `tj review` reads the pull request and posts its comment and `review` status through the same `gh`, files each finding outside the change that doesn't block as an item, as far as it can, and fetches its base and head with `git` over HTTPS. |
| 4 | `ensure`, and `register` and the `watch_pull_request` tool after they record a wait, connect to the runtime over its local socket and start it when none answers ([the runtime](#the-runtime)). Every other command that opens the store reaches a runtime that is already running, and starts one when it updated the store or finds waits that none polls. When none can be reached they go on with a warning, but `tj watch`, which ensures the runtime first, fails, since it waits for notices only a runtime sends. The runtime inherits none of the starting `tj`'s output, so whatever reads `tj register`'s, `tj watch`'s or `tj mcp`'s output to its end needn't wait for the runtime, on Windows too ([#391](https://github.com/tjentic/tjentic/issues/391)). |
| 5 | The runtime reads each waited issue's closing pull requests through `gh`, when a session connects, then after 15 seconds and at doubling intervals up to two minutes while waits remain. |
| 6 | For Claude, `tj watch` prints each notice as a line of JSON. A Codex notice is held until the session is next opened through TJ, which adds it to the session's first prompt. A message telling a session that an item was filed for it goes the same two ways. While another process holds the store locked, `tj watch` keeps trying. |
| 7 | `tj review` runs the session's agent or the one named in a shell. The agent's native reviewer goes first, then TJ's brief with the selected conventions. Claude gets only Read, Grep and Glob in the detached repository. Codex receives the change as text without an execution environment. |
| 8 | Each session `tj claude` or `tj codex` opens runs `tj mcp` as its `tj` MCP server. Its `create_item` and `watch_pull_request` tools run `tj item create`'s and `tj register`'s use cases for the calling conversation, from the session's folder. Its `usage` tool answers what `tj usage --json` prints. Its `write_note` tool saves a [memory note](../sessions/README.md#memory-notes) once GitHub says that what replaces it is open. It has the installed `tj` answer each call, as `tj mcp --call`, so a session open since before an update uses the new build's gates and store. Before the client starts, the launch itself asks GitHub about every note's replacement and archives the notes whose replacement shipped. |
| 9 | The app starts `tj-claude` or `tj-codex` where it would start the client, and speaks the client's own protocol to it. |
| 10 | `tj-agent` runs the unmodified client and passes the messages on, adding the project's standards, plugins and tools as a chat opens ([chats in apps](#chats-in-apps)). |
| 11 | `tj-agent` runs `tj relay` for each thing it needs from the store, since only the installed `tj` opens it. |

---

## What runs

| Process | Started by | Lives until |
| --- | --- | --- |
| `tj <command>` | You, or an agent's shell | The command finishes |
| `claude -p`, a review pass | `tj review`, in the review's repository | The pass finishes, its deadline passes or the review is stopped |
| `claude -p`, asked for its account's limits | `tj handoff` | It answers, or 30 seconds pass |
| `tj runtime` | `tj claude`, `codex`, `ensure`, `register` or `watch`, or `tj mcp`'s `watch_pull_request`, when nothing answers on the runtime's socket, and any command that updated the store, or finds waits in it and no runtime, detached in a session of its own on Linux, or on Windows with no console window, and out of the tab's job where that job allows it, so closing a tab can end it otherwise. It holds the runtime's lock, so one runs for each state folder. It takes its starter's environment without one session's own variables: a client's markers and session variables, every `CODEX_*` but `CODEX_HOME`, and `TJ_*`. On Windows no `tj` lets a child inherit its standard handles, so the runtime never holds its starter's output pipes. | 30 seconds pass with no session connected and no wait left, a session finds its program replaced by an update, it reads that an update has replaced its store, a `tj` whose store is another, and not itself replaced, ends it, or it [obeys](#who-may-end-a-tj) a signal to end |
| `tj-agent`, as `tj-claude` or `tj-codex` | An app, in place of `claude` or `codex` | The client exits, after the app closes its input |
| `tj relay` | `tj-agent`, for each thing it reads from or records in the store | It answers |
| `tj watch` | A Claude session | The session ends |
| `tj mcp` | Each Claude or Codex session TJ opens, as its `tj` MCP server, from the session's folder | The session closes its input |
| `tj mcp --call` | `tj mcp`, for each tool call, from the program an update replaces, or another `tj mcp --call` whose tool updated TJ | It answers. One that waits for a subagent stops waiting once the call is cancelled or the session closes |
| `tj hook` | Each Claude or Codex session TJ opens, in a terminal or an app, with a skill or in a repository that refuses code nobody judged, before a call that may write a file, run a command or use a server's tool, with each message but those of an app's Codex chat, once Claude has answered every call of a reply, after a compaction, and as a copy of a conversation starts | It answers, or 20 seconds pass |
| `codex app-server` | `tj codex`, to read Codex's settings, hooks and models and find the thread a launch started, `tj recover` and `tj sessions link`, to read Codex's saved threads, and `tj handoff`, to read its account's limits, through the `codex` program `tj codex` finds | That command finishes |

### The runtime

`tj runtime` is one process per state folder that every session reaches over a local socket. A session connects and says first which protocol it speaks; when nothing answers, it starts the runtime and tries again for up to 5 seconds. Two sessions starting at once both start one, one wins the lock and the other exits. Only the lock holder removes a socket file a killed runtime left. When a session connects after an update replaced the runtime's program, the runtime tells every open session it is leaving and exits, and that session starts the new build's runtime, so an update needs no other step. The command that brings the store to a new schema starts the new build's runtime itself, so waits are polled again at once. If a `tj` was stopped before it could, the next command that opens the store and finds waits does. A runtime says which store it uses. One that uses another than the `tj` reaching it, as another install's can, is ended by that `tj`, which then starts its own; no session is ended, and a `tj` whose own store a later build has replaced ends no runtime. A runtime also leaves by itself once it reads that its store was sealed. When a runtime a session started fails, the session shows that runtime's own error. A session of another protocol is refused with "restart for updates". The runtime exits 30 seconds after the last session leaves when no wait remains, when its poller stops, and when its state folder is replaced, leaving the socket's path to that folder's runtime, or removed, taking its socket with it. When its socket file is gone, as when the end of a login session removes its folder, it binds again where a session would look and keeps polling. On Windows a pipe's name stays taken while a session holds its end, so a new runtime that finds it taken by one that has gone listens under a name of its own and records that in `store-runtime.pipe`. Leaving, it releases its socket and lock first, so a session arriving then starts the next runtime at once. Its poller holds `store-poller.lock`, so it waits for the previous runtime's poller to finish rather than poll beside it. `XDG_RUNTIME_DIR` naming a folder that doesn't exist counts as unset.

### Keeping the computer awake

Each hold on idle sleep belongs to the `tj` process that runs the work, so it goes with that process, however it ends.

- `tj claude` reads every half second whether its Claude is `busy`, from the record Claude keeps of its process, and holds while it is.
- An idle computer sleeps in the second its last hold goes, so holds have to overlap. A review that an agent ran asks the runtime to hold for 15 seconds before it lets go of its own, which covers the time until that agent's next turn. An update leaves one gap: the build it starts takes a hold of its own only once its work begins, so a computer that has long been idle can fall asleep in between, and the work begins when it wakes.
- `tj` notices a sleep by a gap in the clock: a thread notes the time every second, and more than 10 seconds between two notes is a sleep.

### Process groups

A session process starts each child in a process group of its own on Unix, an interactive client's in TJ's session and every other child's in a session it leads, or alone in a job on Windows, and records the group in the store's `process_groups` table under itself. The interactive client gets the terminal's foreground, and TJ takes it back with the terminal's settings when the client is ended, also after it crashed in raw mode. Ctrl+Z stops the client and TJ's job together, and `fg` gives the client the terminal again. Ending a session, on a signal it [obeys](#who-may-end-a-tj), once its terminal has gone on Unix, and after its client exits, sends `SIGTERM` to each group, waits up to 5 seconds, then sends `SIGKILL` to what's left and to each descendant it listed, so a child that left its group with `setsid` ends too, unless its parent had exited before the session ended, leaving nothing to link it to the session; a signal while it ends changes nothing. A process that still runs after `SIGKILL` is reported. A [restart](../sessions/README.md#restart-a-session) ends the client the same way on Unix, and on Windows sends it Ctrl+Break, which reaches only its own process group, and waits up to 5 seconds before ending the job, so the client saves its conversation first. On Linux each child gets `SIGTERM` when its session process dies, and the runtime's reaper ends the recorded groups of every session process that no longer runs, when it starts, whenever a session leaves, every 30 seconds and as it leaves, never ending a runtime or a group whose ID has since become another's. On Windows a job ends with everything in it when its session process dies. `tj claude` and `tj codex` start their clients this way ([Rust-only switch](../../designs/rust-only/design.md#213-process-groups-and-the-terminal)).

### Who may end a `tj`

On Linux a `tj` that runs a client, `tj watch`, `tj mcp`, `tj review`, an update and the runtime take `SIGHUP`, `SIGINT`, `SIGQUIT` and `SIGTERM` with the ID of the process that sent them, and `processes::asker` decides each:

| Sender | Answer |
| --- | --- |
| Linux itself, or none named | It ends |
| Another `tj`, by its program's name | It ends: that is TJ's own work |
| A session's agent: the nearest of the sender and the programs above it that has `CLAUDE_CODE_SESSION_ID`, `CLAUDECODE` or `CODEX_THREAD_ID` among its variables, or that is a `tj` reached from the client it runs | It ends when it belongs to that session, and otherwise keeps running and stores a message for the agent |
| Any other program, while it or what started it runs | It ends |
| One that Linux no longer knows, or that has exited with nothing above it that shares its terminal session, so what is there may only have taken it in | `SIGHUP` ends it, and the others don't, except a `tj watch` or `tj mcp` whose client has gone |

A `tj` belongs to an agent's session when it was started by that session's commands, runs under its client, or runs that client. When the shell that ran `kill` has gone, or `/clear` has given the agent's commands another conversation, the store says which session its client's `tj` runs; a store that can't be read refuses, and so does a new Codex thread, whose ID TJ learns only as it ends. The runtime belongs to one only while the command that started it still runs, and never through a `tj claude`, `codex`, `watch` or `mcp`, which run as long as their session. The first request obeyed counts, and an ending session ignores later ones. `tj watch` and `tj mcp` have nothing to put in order, so an accepted signal ends them at once.

A client's tmux gets its `TMUX_TMPDIR` in `$XDG_RUNTIME_DIR/tjentic/tmux-<part of the conversation's ID>`, or in `tmux/` of the state folder without that variable. TJ makes it again if it goes while the client runs, since tmux would then use your server, and removes it as the session ends, unless a server still listens there. The [session safety design](../../designs/session-safety/design.md) gives the reasons.

## Chats in apps

A **host** is where the session runs. A terminal opens a tab or window through `terminal.rs`. An app such as T3 Code opens a thread through `app.rs`. A T3 environment identifies the machine the thread runs on. Changing agents in the same T3 project can keep both the host and the environment.

The **agent** determines the protocol. For example, a Claude chat and a Codex chat in T3 Code both use `app/t3code.rs`. Claude uses `agents/claude/protocol.rs` for its stream of JSON messages. Codex uses `agents/codex/protocol.rs` for its app-server requests and replies.

The app starts `tj-agent` under the name `tj-claude` or `tj-codex`. Both use the same relay. It forwards unchanged messages byte for byte and drains replies after the app closes its input. A user message to Claude that has no ID gets one, because Claude says only by ID whether it is done with a message, and a restart waits for that. Each client's adapter recognises the messages TJ needs to change or answer. Claude has one conversation per process. Codex can open several in the same process, so TJ follows each request ID to the thread ID in the reply. A failed open leaves no active launch.

For a new client, use `agents/relay/threads.rs` to open, resume or fork a conversation and prepare each turn. The adapter supplies the client's conversation ID and folder, and decides which reply confirms the change. Claude gets the ID at launch and checks the first assistant message or result for a handoff. Codex matches each reply to a request in `agents/codex/protocol/requests.rs`. When a turn delivers changed standards, a resume of that thread must wait for the reply. Other threads can keep working.

The client can save new standards in its history before it replies. TJ clears the previous fingerprint before sending a replacement and records the new one when the client confirms the turn. If the chat closes first, the next launch sends the current selection even if the project switched back to its original standards. A late reply belongs to the old launch.

For each start or resume, the relay runs the installed `tj` over private pipes. That command checks for updates, checks trust before Git discovery and uses the same project preparation as a terminal launch. It hands back the settings and plugin paths, then exits. Only the installed command opens the store, and it acts for no process but the one that started it. The relay holds file locks outside the copies, so even a sweep from a replacement store leaves an open chat's copies alone.

A tool call uses the client's conversation ID to find the current folder.

A handoff asks that conversation's relay to open a chat over a private socket:

- The request names a recorded transfer and nothing else. The relay asks the installed `tj` for the offer, which answers only when that chat made it and it still waits for a recipient. Only the relay keeps T3 Code's tool access, in memory.
- The recipient claims the transfer from its first message using the same store transaction as a terminal recipient. When the client has started but TJ can't record that, the transfer stays reserved to that chat, which must reopen before it can go on.
- Claude keeps a first message it couldn't answer, as after an API error, so TJ records which conversation has the assignment, and that conversation's next turn takes the transfer. Claude saves a message only as it starts on it, so when a chat that ended reopens, TJ drops an assignment the saved conversation doesn't have. If the transfer was cancelled or went to another chat meanwhile, TJ refuses one turn and says so, and the user can then go on without that work.
- TJ holds what the user sends next until Claude has started on the handoff, or has ended the turn that failed to. The first message it then sends takes the transfer. If TJ has to end the chat first, it says that Claude never got those messages.
- When you withdraw the message that carries a handoff before Claude starts on it, the chat goes on without that work, and another chat can take it. An interrupt that clears Claude's queue also drops the messages TJ holds, and its answer names them.

An open chat keeps the plugins and standards it started with until it is resumed or [restarted](../sessions/README.md#restart-a-session). Its relay does a restart once no turn runs, behind the same connection to the app, and holds what the app sends until then:

| Client | What the relay does |
| --- | --- |
| Claude | Ends the client and starts another on the same conversation. It then gets what the app had set in the first: its model, permission mode, tool servers and settings |
| Codex | Has Codex unload the one thread and load it again, because the app-server can serve other chats. Codex saved the thread's model, effort and permissions itself |

An open chat's folder and plugins change only in these ways:

- A Codex chat can move to any folder you trust. An app can't add plugin or skill folders to it.
- An app can't give an open Claude chat another project folder, whose files nobody checked.
- A plugin or settings folder an app gives Claude, for a chat or a one-off question, needs the same yes as a folder a chat starts in.
- After a resume, the next Codex turn brings the changed standards. Codex starts queued messages by itself, so TJ refuses to queue one before that turn, or while the resume waits for Codex's answer. For one queued before the resume, TJ gives the running thread the standards itself, through `thread/inject_items`, and holds a message the app sends meanwhile until Codex answers. If Codex refuses them, that message's turn brings them. When Codex starts a queued message as it opens a saved thread, that turn reads them from its second model request on.
- A compaction takes an open Codex chat back to the standards Codex loaded it with, so TJ then gives it the changed ones again. It can have them twice until the next compaction.

The host and client determine the arguments for `tj mcp`. In T3 Code, `app/t3code/tools.rs` names the tools TJ knows and says which ones would let an agent choose a model outside its lane. Claude's adapter turns those restrictions into command-line flags. Codex's adapter applies them to the chat's tool settings. Scheduling and ordinary messages remain available.

The relay can ask T3 Code for its catalog, launch or copy a chat, configure a thread or send a message. The Rust request types require a verified model selection to launch or configure a thread. TJ checks the provider, model and effort against the live catalog before it can build that selection. The T3 Code tests check the names and arguments that actually reach the server.

## Where state lives

| Place | Holds | Read and written by |
| --- | --- | --- |
| `store-<newest migration>-<digest>.sqlite3` in `$XDG_STATE_HOME/tjentic/`, or `%LOCALAPPDATA%\tjentic\` on Windows | Native sessions, launches, tracker links, worktree claims, items and their worktree identities, item requests, handoffs with their offers, recipient launches and lane decisions, agents' judgements of work, the subagents they started, the restarts sessions are due, which conversations called TJ from each tab, pull-request waits and their decisions, messages with their receipts, reports, plugin holds by process and launch, and the process groups session processes started | `tj`, which builds it from `migrations/`, or from a copy of an older build's store, which it then seals and keeps beside a backup. It refuses a store with a migration it lacks. It never opens `workflows.sqlite3`, the Python build's database. |
| The same folder | The runtime's `store-runtime.log`, and `store-runtime.lock`, the runtime's lock, which holds its socket's path, or on Windows `store-runtime.pipe`, which holds its pipe's; the poller's `store-poller.lock`, `store.update.lock`, held only while a `tj` makes or updates the store, `store.sqlite3.lock`, held shared meanwhile so a build from before 25 December 2026 can't reset the store, `store.sqlite3.items.lock`, held while an item request is worked on, and while a `tj` updates the store, `revisions.lock`, held while the runtime writes or clears plugin copies, one `watch-*.lock` per subscribed session, and one `deliveries/<host>-<conversation>.lock` per session a review notice went to, held while it is sent, so a notice for a session waits for a later round while another runtime is still sending to it | `tj` |
| `launches/<launch>/lanes.md` in the state folder | What the session's agents judge lanes by, as its plugins stood when it started. It goes when the launch ends. | `tj claude`, `tj codex`, `tj recover` and a chat's relay; `tj lane`, `tj handoff` and `tj mcp` read it |
| `subagents/` in the state folder | What a running subagent's own `tj` and client wrote, for when it fails | `tj claude`, `tj codex` and a chat's relay, which start them; a chat's own subagent removes its file, and `wait` reads that of one that crashed |
| `trust.json` in the state folder | What the user trusts for all clients: every project on the computer, folders with everything in them, and single repositories and folders | `tj trust`, `tj setup` and terminal starts replace the file under a lock. App starts only read it. |
| `revision-locks/` in the state folder | A lock file per plugin copy or Codex marketplace folder | Relays hold shared locks. The runtime takes an exclusive lock before deleting a copy. |
| `skills-checked/` in the state folder | For each file an agent shipped, by its path and content, the skills each agent that shipped it held. One untouched for 90 days is removed. | TJ's hook writes them, and it and `tj review` read them |
| `lessons/` in the state folder | An empty file for each pull request whose lesson was offered, so it is offered once | `tj review` |
| `transfers/` in the state folder | For each handoff, a lock and a holder record while its recipient opens, `<transfer>.tab`, which records that a judged handoff's tab opened so a repeat opens no second one, and the script its tab runs, named by a random ID. A script holds the sender's folders and `PATH`, and the next handoff after a day removes it. | `tj handoff`, `tj claude`, `tj codex` |
| `launches/<launch>/` in the state folder | A launch's instructions, and, where the session has a skill or the repository refuses code nobody judged, `skills.json`, which says what each covers, a `had-*` file for each agent with the skills it has had, what a warning named to it and the calls it was stopped for once, a `written-*` file for each with the files it has to ship, `saved`, the files the launch's agents saved, and an empty `failed-*` file for each different failure the hook has recorded. Removed when the launch ends. | `tj claude`, `tj codex`, `tj recover`, the relay, `tj hook`; Claude reads the instructions |
| `$XDG_RUNTIME_DIR/tjentic/`, or `tjentic-<user number>/` in the temporary folder when that is unset, or in `/tmp` when the temporary folder can't hold it, mode 0700 | `runtime-<key>.sock`, the runtime's socket, where `<key>` comes from the state folder's path, so each state folder has its own runtime. `chat-<chat>.sock` for each open app chat, where `<chat>` comes from the ID of its launch. On Windows the sockets are the named pipes `\\.\pipe\tjentic-<user SID>-runtime-<key>`, or that name with a random ending, and `\\.\pipe\tjentic-<user SID>-chat-<chat>`. | `tj runtime` and `ensure`; the relays, and for a chat's `tj handoff`, `tj lane`, `tj restart`, `tj fork` and `tj mcp` |
| `tmux-<part of a conversation's ID>/` in `$XDG_RUNTIME_DIR/tjentic/`, or `tmux/<part of a conversation's ID>/` in the state folder when that variable is unset or names another user's folder | The sockets of the tmux servers that session's agent starts | `tj claude`, `tj codex` and `tj recover` make it, and remove it as the session ends. One stays when a server still listens there or the `tj` was killed outright. |
| `revisions/<plugin>/<generation>-<short commit>/` and `revisions-staging/` in the state folder | TJ's own copy of each pinned plugin revision, which Claude's `--plugin-dir` and reviews read, and the folder a copy is unpacked in before it moves into place whole. The store's `copies` and `copy_files` record what each copy holds, `loaded` which running process holds it, and `marketplaces` the commit TJ last read of each marketplace, by its repository and `ref`, with its manifest. | Only `tj runtime`, which checks a copy against its record before each hold, replaces one that differs from the pin, and deletes a copy no process holds unless it is the newest of its plugin |
| `plugins/cache/tj-<key>-<generation>/<plugin>/<short commit>/` and `plugins/tj-staging-<key>/` in a Codex profile | A Codex copy of a revision, under a marketplace name of its own that carries the state folder's key, so state folders sharing one profile never touch each other's | Only `tj runtime`, which copies it from TJ's own copy |
| `~/.config/tjentic/`, or `%APPDATA%\tjentic\` | `config.toml`, whose `[lanes]` table `tj lanes`, `tj handoff` and `tj review` read, whose `[claude]` table every interactive launch of Claude Code reads, and whose `[terminal]` table `tj handoff` reads | `tj lanes`, `tj handoff`, `tj review`, `tj claude`, `tj recover` |
| The repository | `.claude/settings.json` and `.codex/config.toml`, which select its plugins; `.tjentic/tracker.toml`, which selects its trackers; `.tjentic/config.toml`, whose `items` setting the `require-item` workflow reads in CI, whose `[review]` table `tj review` reads at the base branch, refusing the old `review` and `review-documents` keys, whose `[lanes]` table `tj claude`, `tj codex` and `tj recover` read on the main branch for the skill agents judge lanes by, and whose `parts` and `needs` `tj item` and TJ's `create_item` tool read on the main branch and `tj review` at the base branch, whose `[lessons]` table `tj review` reads at the base branch, and whose `[gates]` table `tj item create`, `tj sessions link`, `tj register`, a handoff's recipient, TJ's `create_item` and `watch_pull_request` tools and TJ's hook read on the main branch, and `tj review` at the base branch for `[gates.skills.unchecked]`; and the design file a work item names, which `tj item` requires on the main branch | `tj` |
| The clone's Git folder | `tjentic/config.toml`, the personal layer's extra plugins and marketplaces | `tj selection`, `tj claude`, `tj codex`, `tj handoff`, `tj review` |
| The clone's Git folder, or TJ's state folder for a folder outside Git | `tjentic/memory/`, or `memory/<key>/`: the memory notes and their index in `notes/`, and those that left in `archive/<date>/` | `tj claude`, `tj codex`, `tj handoff`'s recipient, `tj recover`, `tj mcp`; Claude and Codex read the notes |
| `reviews/` in TJ's cache folder (`~/.cache/tjentic`, or `%LOCALAPPDATA%\tjentic\cache` on Windows) | One folder per running review: the new repository and the passes' state, removed when the review ends | `tj review` |
| Each client's own profile | The settings, answers and installed plugins that `tj handoff` reads to choose a client. The installed plugins, where a session takes the always-on skills of a personal plugin from another marketplace, the saved conversations recovery reads, Codex's record of the folders it trusts, and, until a clone's memory notes are made, Claude's user settings and its own notes. TJ changes one value there, `hasTrustDialogAccepted` in Claude's `.claude.json`, under Claude's own lock, for a repository or folder [your yes to TJ](../sessions/README.md#the-agents-own-questions) covers. | The client, `tj claude`, `tj handoff`, `tj codex`, `tj recover`, `tj mcp` |

### A development build's folders

A `tj` with a new migration updates the store the first time it opens it and seals the old one, which the installed `tj` then refuses. So a development build, a `tj` that runs from the folder Cargo built it in, never uses the installed one's folders. A build you install yourself does, wherever you install it: before you run one from a branch, point the variables above and `CLAUDE_CONFIG_DIR` and `CODEX_HOME` at empty scratch folders, or it may update your real store.

- **Its own folders** are named `tjentic-development` wherever the table above says `tjentic` for the state, settings or cache folder, whether or not a variable such as `XDG_STATE_HOME` is set. All of a user's development builds share them; set the variables to give one run folders of its own.
- **Its clients' profiles** are `profiles/.claude` and `profiles/.codex` in that state folder, where you sign in once. Codex's database goes there too. Set `CLAUDE_CONFIG_DIR` or `CODEX_HOME` to use another profile.
- **`tj` in a session it starts** is the development build, which comes first on the client's `PATH`.
- **TJ knows one by what Cargo leaves beside the program:** its `.cargo-lock` file or `examples` folder. A program in a folder named `bin`, where `cargo install` puts every one, always counts as installed, and so does a build copied out of Cargo's folder. A `tj` that can't find its own program refuses to run.
- **A repository's own files** stay shared, including the clone's memory notes and personal plugins in its Git folder. A development build that makes the notes first copies Claude's own from your usual profile, as an installed `tj` does.
- **Locks in the state folder** don't hold between the two, so don't review one pull request with both at once.

---

## Module map

### The Rust crate

The crate is `tj`, at the repository's root. Each library module and each `domain` module is documented where it is declared or by its own `//!` comment, saying what it owns, and `cargo doc` shows it; this table is the map.

| Module | Owns |
| --- | --- |
| `cli`, in the binary | Each subcommand: `claude` and `codex`, which open a session through `session::startup`, `lane`, `fork`, `restart`, `handoff`, `recover`, `sessions`, `item`, `lanes`, `selection`, `skills`, `report`, `review`, and the workflow commands `init`, `ensure`, `reconcile`, `register` and `watch`, with the hidden `runtime` in `cli::runtime`, the hidden `subagent`, which runs one to its end, the hidden `mcp`, TJ's tools, in `cli::mcp`, and the hidden `hook`, which a client runs before a tool call, in `cli::hook` |
| `domain::session`, `tab`, `owner`, `id`, `slug` | Native sessions, what their tabs are called, TJ launches, tracker links and worktree claims, and `Caller`, who runs a command: its client and conversation, if any; in `domain::session::restart` a restart a session is due and what came of it, in `domain::session::fork` a copy of a conversation, and in `domain::session::spent` the tokens one used on each model |
| `domain::wait`, `forge`, `delivery` | Waits on a linked pull request, GitHub identities, which `tj` names in its text by their full URL, and the notices recorded for an exact session, with the text each is given |
| `domain::item`, `tracker` | Work items and their fields, creating one once across lost replies, restarts and concurrent callers, and reading one back and checking its fields; in `domain::item::description` its Markdown sections; provider-scoped item references; in `domain::item::handoff` an item's owner and each offer of it to a recipient; and in `domain::item::assignment` which session a filed item goes to and what that session is told |
| `domain::part`, `priority` | The parts a repository lists, which a work item affects and needs, and a work item's priority, `P1` to `P3` |
| `domain::client`, `lane` | `Client`, the only client type, its model families and efforts, the lanes that map onto them, and in `domain::lane::judgement` an agent's judgement of a piece of work: who asked, by which call, its one answer and what TJ does with it |
| `domain::subagent` | A subagent TJ started for a session, its state and its result |
| `domain::usage` | The limits a client's account is at, and where work opens when its lane's model is at one |
| `domain::plugin`, `standards` | Plugin names, a project's selection, the marketplace's pins, and the skill text built from a plugin revision: a review's conventions and a session's always-on skills; in `domain::standards::step` what an agent is about to write, run and use, in `domain::standards::moment` the moments and the steps that show each, in `domain::standards::coverage` what of a step, a message or a finished change a skill covers, and in `domain::standards::proof` whether a skill's two examples agree with that |
| `domain::report` | Reports: errors recorded with their session, the `tj` and client versions, the command and its output, numbered by the store |
| `domain::message` | Messages: text for one session, named by its sender so sending again stores nothing new, pending until the session's driver records a receipt |
| `domain::note` | Memory notes: each one's replacement and how far it has come, what a session is told of them, and the use cases that save one and check them all at a start |
| `domain::review` | A review of a pull request's exact head: each changed path's `Subject` and the procedure it gives, the `Reviewer` on its stated lane, its findings and status, what the review applies and what it held, the ports for GitHub, the passes, the checkout and the backlog where findings outside the change are filed, and the use case from `pending` to the result |
| `sqlite` | The store: opening it, with `sqlite::baseline`, the embedded migrations and those a database records, and `sqlite::upgrade`, which brings an older build's store to this build's schema; waits, their eligibility and receipts, sessions, item requests, reports and messages; `sqlite::lock`, waiting out another process's lock; and `sqlite::worker`, the thread that owns a store connection so async code awaits it |
| `ipc` | The local socket between sessions and the runtime: where a state folder's runtime listens (`endpoint`), the runtime's side (`listener`), a session's side, which starts the runtime when none answers (`link`), how a command reaches a state folder's runtime (`runtime`), and the frames, JSON lines that open with each side's protocol number |
| `awake` | Holding off the computer's idle sleep, with GNOME's own hold in `awake::gnome`: for a review, for as long as a session works, and for a short handover; and noticing that the computer slept |
| `github`, `azure` | GitHub Issues and closing pull requests through `gh`, a reviewed pull request's reading, comment and status in `github::pull`, with the filing of its findings outside the change in `github::pull::filing`, what replaces memory notes, in any repository, in `github::replacements`, the open pull requests and issues of a clone's repository in `github::open`, read a page at a time in `github::pages`, and Azure Boards through its REST API, with the servers the user approved |
| `agents::claude`, `agents::codex` | Each client's driver: the screen TJ starts it with, on TJ's plugins at their pins, its always-on skills and tools; what the account has left, in each `usage`, which `agents::usage` asks for either client; for Claude what would stop a session nobody watches from opening, in `questions`, and in `questions::consent` how your yes to TJ becomes Claude's own answer in its `.claude.json`; for Codex its app-server and models, and where Codex loads a personal plugin's skills from, as its `skills/list` says; and in each `watch`, how a notice or a message reaches its session: a JSON line for Claude's monitor, and `codex queue` for Codex once TJ checks the thread before a wake, which it doesn't yet, so what is for a Codex session waits for its next start through TJ |
| `session::startup`, `session::context` | Each launch selects its host once, holds the plugins at their pins, records the launch, runs the client's screen and holds any handoff claim. The agent driver is independent of the host. In `session::startup::restart` a client that is due a restart is closed and opened again, `session::startup::subagents` starts and ends a session's subagents, its `chat` starts one beside an app's chat, and `session::startup::headless` runs one |
| `session::presence` | A fresh view of which sessions are still open when a command needs it |
| `session::open`, `agents::records` | The conversation a tab has open now, also after `/clear`, and which earlier ones it goes on from; and what each client's own records say of a conversation: what it last ran with and what it spent |
| `agents::trust` | The folders the user trusts for every client, asked about before Git or a client runs in one, with what a folder's `.git` says of its repository read in `agents::trust::repository` |
| `worktree` | Finding the worktree a folder is in, with Git run without the variables that would name another |
| `agents::relay` | `stream` runs the message loop for both clients. `threads` owns the open conversations, their trusted folders and pending changes. Only the relay uses `chat` to hold plugin leases, do what the chat's own `tj` commands and tools ask, such as a handoff, a restart or a subagent, and commit a claim after the client accepts it. The installed command runs `service` to access the store. |
| `agents::hook` | TJ's hook, which both clients run before a call and with a message: the file a launch leaves for it, what it is given, and what it says of a failure; in `hook::call` what a call is about to do; in `hook::kept` the scripts agents saved and the files an agent answers for; and in `hook::ship` which files a push or a review ships. TJ's relay asks it about a message in an app's Codex chat |
| `skills` | Which skills some work needs, and, in `skills::held`, which of them an agent has had. The hook, the relay, `tj skills for` and, for a pull request's files, `tj review` ask it, and it knows of no client, hook or gate |
| `agents::notices` | What each client's `watch` provides |
| `app` | Selects the app for the current thread. `socket` carries what a chat's own `tj` commands and tools ask, such as a handoff, a restart, a change of model or a subagent, from the installed command to the chat's live relay. |
| `app::t3code` | A nonempty `T3CODE_THREAD_ID` identifies a T3 Code thread. TJ leaves the host terminal's title alone. TJ records the thread ID with the session in SQLite and reads its activity through T3 Code's CLI in `presence`. `tools` restricts the available tools, `model` selects the provider and model, and `rpc` calls the local tool server. The ownership gate asks `Ownership` for the recorded owner and `Activity` whether that session is open. |
| `terminal` | The tab or window a handoff opens for its recipient: `terminal::system`, the user's default terminal on each system, `terminal::tmux`, `terminal::kitty` and `terminal::ghostty`, which open a tab beside the sender's, and `terminal::template`, the user's own command, with `terminal::stay` starting a command that is the terminal itself under no session; and in tmux and Kitty, what a running session's tab is called; and in `terminal::recover` the saved conversations `tj recover` lists and opens again |
| `history` | Claude's and Codex's saved conversations, in each client's profile |
| `notes` | A clone's memory notes on disk: the first copy of Claude's own, each note with its index line, and the archive; in `notes::claude` where Claude keeps its own notes and the settings that give it TJ's; and in `notes::session` the notes a session starts with, checked first |
| `project`, `project::selection`, `project::pinned`, `project::skills`, `project::items`, `project::lanes`, `project::review`, `project::parts`, `project::settings`, `project::design` | `.tjentic/tracker.toml`, the `[review]` table of `.tjentic/config.toml` at a commit, the skill its `[lanes]` table names on the main branch with that skill's text at its pin, the plugins selected by both clients' settings and the personal layer, each with its pin, those plugins' skills, the tracker items that text names in the project, the `parts` and `needs` of `.tjentic/config.toml` on the main branch or at a commit, and whether a design is committed on the main branch |
| `gates`, `gates::items::duplicates`, `gates::items::ownership`, `gates::lanes::code`, `gates::pull_requests::overlap`, `gates::skills::unread`, `gates::skills::unchecked` | The `[gates]` table of `.tjentic/config.toml`, read on the main branch, and by `tj review` at the base branch, which says whether TJ refuses, warns of or lets through what breaks each rule; and a rule to a file, such as filing an item like one already in the tracker, a session taking an item another open session owns, a session writing code while its work was judged for design or review, a pull request that doesn't say whether it is stacked on an earlier one with the same files, an agent taking a step before it has the skills that cover it, or a pull request with a file that no agent holding its skills checked. Each gate has a table under its feature, such as `[gates.items.ownership]`, and a matching file such as `src/gates/items/ownership.rs` |
| `lessons`, `project::lessons` | The one lesson `tj review` offers on a pull request whose review passed, with what keeps that it was offered; and the skill that teaches it, which the `[lessons]` table of `.tjentic/config.toml` names at the base branch |
| `plugins::marketplace` | The marketplace's manifest, and `plugins::marketplace::remote`, its pins read from GitHub at each start that has a plugin to load |
| `plugins::revisions`, `plugins::format`, `plugins::upstream`, `plugins::claude` | A plugin revision's tree on disk, or a client's install of a plugin, and the conventions, task skills, always-on skills and what the others cover, read from it, with the skills whose keys TJ can't use; what in a publisher's skills breaks the [format](../skill-format/README.md); reading the pins and holding the copies for a command; and Claude's record of its installs, which holds the personal layer's plugins from other marketplaces |
| `review`, `review::adapter`, `review::selection`, `review::brief`, `review::claude` | Running each pass under a deadline, the agents TJ ships, choosing one, the instructions and schema for the second pass, and Claude Code's confined headless protocol |
| `config` | The user's `config.toml` and its `[lanes]`, `[claude]` and `[terminal]` tables |
| `development` | Whether this `tj` is a development build, and starting a client on the profiles only such a build uses |
| `folders` | `Folders`: TJ's state, settings and cache folders and both clients' profiles, from the platform's variables and the home folder, which `main` resolves once; and folders created for their user alone |
| `worktree`, `workspace` | A Git worktree, its filesystem identity and its default branch's files, the review's repository (`worktree::Detached`), and a project's worktrees |
| `shell` | A Bash command read without running it: the files it writes and the commands it runs |
| `processes`, `command`, `escape`, `excerpt` | The process table and the children a session starts, who asked a `tj` to end (`processes::asker`), a process that outlives the one that started it (`processes::detached`), commands run to completion or stopped when asked, text made safe for the terminal, and excerpts for error messages |

The domain modules do no I/O. The adapters around them do. The binary wires both together, and `session::startup` does for each session it opens.

### Adding a review agent

Start with the [review gate's boundary](../../designs/review-gate/design.md#22-the-reviewer) and the [test agent](../../tests/it/review/adapter.rs). A name passed to `--host` selects an adapter that ships with TJ. It never names a program to run.

1. Implement [`Adapter`](../../src/review/adapter.rs) in `src/review/<agent>.rs`. Give the agent a short lowercase name. Map TJ's [lane](../lanes/README.md#change-a-lanes-model-or-effort) to a model and effort. Keep aliases, discovery and any permitted substitutes in the adapter. Distinguish an explicit model from a default, even when they name the same model.
2. Verify the caller and the chosen account before sending the change. Resolve an alias once in `readiness`. Pass the resolved model to `prepare` and check that both passes run with that model and effort. Refuse an unsupported profile, unknown identity or unsafe settings. Keep sign-in details and diagnostics local.
3. Return a [`Confined`](../../src/review/adapter.rs) only when both passes can see just the detached review inputs. Check the client's effective tools, settings, file mentions and instructions. Test hostile files outside the checkout and in the pull request. Respect the deadline and interruption, including child processes. Give an agent without file access the complete required material as text and set `in_prompt`.
4. Require the agent's dedicated native review command or API. Reject a missing operation in `prepare`. In `Confined::review`, invoke it for `Candidate::reviewed_range()` and verify completion and the result against the agent's protocol. Return the native evidence as text. A failure, ordinary reply, wrong range or malformed result must stop the attempt before `judge`.
5. For the second pass use TJ's brief and schema and unwrap just the original JSON document. Parsing and re-encoding it can hide duplicate keys. TJ checks the findings, conventions, earlier verdicts and unread files, checks the checkout and publishes against the reviewed head. The adapter receives no forge or status port.
6. Exercise the [review fixtures](../../tests/it/review.rs) for unavailable and unconfirmed native reviews as well as clean, blocking, malformed, failed, interrupted and stale reviews and a saved publication. The synthetic agent uses its own comparison API with both client programs and profiles absent. Register a production adapter in `review::adapter::adapters` only once confinement and the selection path are verified.

### Selecting Codex for review

[TJ selects the adapter](../../src/review/selection.rs) without starting a client. A saved publication needs no probe. For a new Codex review, the same adapter instance checks the [managed login and workspace](../../src/review/codex/account.rs) and both passes. A Codex caller also needs its thread in the current account's index and a matching [open turn and tool call](../../src/review/selection/codex.rs). TJ ignores the thread's next model setting and reads no model from T3 Code's display.

TJ sends `notify=[]` before each Codex process starts and requires the effective list to be empty. It leaves the profile file alone. The client owns the login. Probes and passes start without inherited credentials or caller markers. Account checks confirm the binding at the time of each probe. They cannot establish historical billing identity. The automated tests use synthetic sign-ins and a signed-out client with a local service.

### Large Codex review inputs

The [Codex adapter](../../src/review/codex.rs) verifies two complete inputs.

- The native reviewer receives one request.
- Codex 0.172.0 accepts 1,048,576 Unicode characters in a standards turn. TJ sends any earlier text as [ordered messages](../../src/review/codex/server/history.rs) in a private thread. TJ verifies the earlier messages and acknowledgment, compares the instructions with a separate local thread, then checks the final input before accepting the answer.
- Each prompt has a 4 MiB UTF-8 limit. TJ runs the model at the largest context Codex lists for it. A change that exceeds it still forces compaction. If either limit prevents complete delivery, split the change and retry.

---

## Current limits

- Reports are recorded by a launch that can't be bound to its conversation; step 3's `report` tool adds the agent's own. `tj report` lists what is recorded.
- TJ wakes no Codex session: a Codex notice waits for the session's next start through TJ.
- Only filing an item for another session, a sleep that broke a Claude session's turn, and a refused request to end another session send a message. `tj watch` gives it to a Claude session, and a Codex session gets it in its first prompt when next opened. The runtime also delivers a session's pending messages when the session connects naming its conversation, and records each receipt. Review notices go through their own outbox, not `messages`.
- The runtime's poll of pull-request waits blocks, on a thread of its own.
- Nothing reads `merge` in `.tjentic/config.toml`. Agents merge with their own `gh`, and the repository's ruleset decides what may merge.

## Why it is built this way

The Python `tj` came first, and TJ's core was rebuilt in Rust beside it. The [Rust-only switch](../../designs/rust-only/design.md) removed Python and built what it did in Rust, and the [core design](../../designs/core.md) records the rebuild, its build order and the options it weighed.
