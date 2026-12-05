# Design: `tj status`

| Fact | Value |
| --- | --- |
| Status | Proposed, 5 Dec 2026 |
| Requirements | [Requirements](requirements.md) |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318) |
| Follows | The [Rust-only design](../rust-only/design.md), accepted 4 Dec 2026, whose [boundary](../rust-only/design.md#1-boundary) puts `tj status` among the items whose build follows its stages, in the Rust `tj`. [Core](../core.md) for the runtime and its socket. |
| Agrees with | The [session lifecycle design](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/design.md), proposed again on 4 Dec 2026 for Tommy's acceptance. It builds after the Rust-only switch, leaves `tj status`'s command and output to #318, and says `tj status` never fetches and never writes. This design follows its tab endings, its rule for which pull requests are a session's, and its rules for watching GitHub, so that its parts later add records to this command rather than a second one. |
| Shares | The model with `tj dashboard` ([#319](https://github.com/tjentic/tjentic/issues/319), [its design](https://github.com/tjentic/tjentic/pull/322)). #318 builds the model, `tj status` and the stream; #319 builds the screen on them. |
| Code read | `rust-only` at `7655285`; the lifecycle design at `214c005`; Claude 2.1.336's session files and the live process table, read only; GitHub's GraphQL timings for tjentic/tjentic, 5 Dec 2026 |

### In 30 seconds

- `tj status` lists every session TJ launched, in every project: its state, what it needs from Tommy and since when, its pull requests and when it last moved. `--json` prints the same. One function, `gather`, builds the model, and `tj dashboard` calls it too.
- `tj status` only reads: TJ's store, the clients' own status, and what TJ's runtime last fetched from GitHub. It never fetches, never writes, and starts nothing that outlives it, so it answers in under 2 seconds whatever GitHub does.
- Claude reports a waiting prompt in a status file TJ reads. Codex reports nothing until [core step 3](../core.md#63-step-3-codex-driver-and-relay), so it shows "unknown", and the plan records the gap.
- Decisions a pull request asks of Tommy are counted from its description until TJ's own way to ask ([#406](https://github.com/tjentic/tjentic/issues/406)) replaces it.
- Later, the runtime streams each change to subscribers over its socket.

---

## 1. Where each field comes from

| Field | Source | Notes |
| --- | --- | --- |
| Which sessions | TJ's store, all projects: for each session, its last started launch, which is its tab by the lifecycle's rule; and each launch whose session hasn't bound yet. A launch another launch took over (`Detached`), or one refused before it started (`not-started`), isn't listed: the launch before it decides the session's tab, as the lifecycle says. | Only what TJ launched is listed, so a plain `claude` tab isn't. The Rust store starts empty at the switch, so sessions started before it aren't listed until `tj recover` reopens them. |
| Its tab | The launch's recorded terminal: its kind, Kitty's socket and the window id, keyed by socket and window together, since window ids repeat across Kitty instances | `launches.terminal_kind` and `terminal_id` already exist; the socket is new. The Rust launchers record it before the switch, if D6 says so. |
| Title | The launch's title, which [#310](https://github.com/tjentic/tjentic/issues/310) makes the session's one name; else the session's id | No `kitten @ ls` call: it took 2.5 to 25 seconds on 4 Dec 2026 |
| Project | The item's repository, when there is an item; else the GitHub repository the folder's remote names; else the folder, as `~/…` | |
| Item | The session's linked items in the store (`session_links`), as full URLs | |
| State, needs, since | Section 2 | |
| Last moved | The later of the client's last status change and the transcript's last change | Pull requests' events aren't counted: a bot or CI run would hide a stalled session from [#309](https://github.com/tjentic/tjentic/issues/309) |
| Its pull requests | Until the lifecycle records a session's own pull requests: the pull request `watch_pull_request` recorded for the session (`pr_waits`), and the item's pull requests found by branch name. A pull request matches by branch name when its head repository is the item's repository, by GitHub's repository ID, not a fork's, and its head branch's last segment is the item's number followed by `-`, as `design/318-tj-status` is for #318. Those are the item's, not one session's, and are marked "by branch name". Once the lifecycle records them, its links replace both. | Not cross-references: on 4 Dec 2026 #318 and #319 each cross-referenced both #322 and #328. Not the folder's branch: nine sessions shared one worktree that day. The branch-name rule relies on how branches are named, so the plan records it as a gap that the lifecycle's links end. |
| Draft, open, closed, merged, CI | What TJ's runtime last fetched (section 4.3): state, draft, head, and the head's check runs and statuses by name | `review` is never counted as CI |
| Review | Section 3.1 | |
| Asks | Section 3.2 | |
| Azure Boards and plain-URL items | Shown with their URL and "not read", with no pull requests, until the lifecycle's step 2l reads Azure | |
| Source health | Each source's last success and its last error, the runtime's GitHub fetch and the store's version included | R9 |

---

## 2. State and what needs Tommy

### 2.1 States

Two things are read separately: whether the launch's launcher is still running, and what the client reports. The state is the first row that holds:

| State | When |
| --- | --- |
| Ended | The launch has an ending the lifecycle counts as a closed tab (its [tab endings](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/tabs-and-work.md#11-the-tab)); or an ending the lifecycle reads as unknown, never as a close or a stop, such as `closed`, shown as "how it ended is unknown" |
| Stopped | The launch has an ending the lifecycle counts as stopped while open; or it has no ending and its launcher isn't running, which the lifecycle calls `lost`. The model's `ending` field carries the lifecycle's own word. |
| Waiting | The client reports a permission prompt or a question |
| Running | The client reports it is busy, or running a command |
| Finished | The lifecycle records the session's work finished, and the client isn't known to be busy or waiting. A Codex session can be finished, with its activity shown as unknown beside it. Until the lifecycle records work, no session is finished. |
| Unknown | The client reports nothing TJ can read, or TJ can't read the process table |
| Idle | The client reports its turn is over |

- **Liveness** is the launcher's PID and start time through `session::Wrapper::is_running`, or the lifecycle's own check once it is built.
- **An unknown process table** gives Unknown, never Stopped, as the `Processes` port says.
- **The default list.** A session that needs Tommy is always listed, whatever its state. Otherwise ended sessions show only with `--all`, and a stopped session shows until it is reopened, until its work is recorded finished, or for 7 days after it last moved; after that only `--all` shows it, and the list says how many it hid. `tj recover` still reaches them.
- **A gap until the lifecycle's endings.** A launch ended `closed` may have been quit or had its client killed. Both show as Ended, "how it ended is unknown", and the plan records the gap until the lifecycle's endings tell them apart.

### 2.2 Waiting, per client

| Client | How TJ knows | Gap |
| --- | --- | --- |
| Claude | The launcher records its Claude child's process id and start time when it starts it, in TJ's store, with the launch's other records (D6). TJ checks through the `Processes` port that the process with that id has that start time, then reads `sessions/<pid>.json` in the launch's recorded Claude folder. `status` is `busy`, `shell`, `waiting` or `idle`; `statusUpdatedAt` gives "waiting since"; `waitingFor` gives the reason, `permission prompt` or `input needed`, and any other value reads as "waiting, reason unknown". Matching by process, not by session id, keeps it right after `/clear` gives the tab a new session id. TJ reads the file and never writes or hooks it. | The file is Claude's own and undocumented, so a release can change it; an unreadable file gives Unknown. Its format on Windows is unread, so Claude there is Unknown. The plan records both gaps. TJ's Claude driver, which sees each prompt itself ([core step 6](../core.md#66-step-6-claude-driver-headless)), ends them. |
| Codex | Nothing: the Codex screen reports no activity TJ can read | Unknown, and the plan records the gap. In [core step 3](../core.md#63-step-3-codex-driver-and-relay), TJ's runtime connects to the app-server for each thread. A connection that resumes a thread receives its pending `requestApproval` ([core 3.8](../core.md#38-permission-prompts-in-subagents)), which gives Waiting and its time. |

### 2.3 What needs Tommy

Only what he must do himself, as R5 says:

1. **The client is waiting.** For example: "permission prompt, waiting 14h".
2. **An open pull request has decisions he hasn't answered.** For example: "decide 2 points on https://github.com/tjentic/tjentic/pull/328".
3. **An open, ready pull request has design changes he hasn't accepted.** For example: "accept 3 design changes on https://github.com/tjentic/tjentic/pull/285".

A pull request's need shows once: on the session it belongs to, or, for one found by branch name, on its item's most recently moved session. A blocked or failed review is the agent's to fix, so it shows on the pull request and isn't a need.

### 2.4 Order

The list's order is separate from the state table's precedence:

1. Sessions that need Tommy come first, longest wait first.
2. Then Running, Idle, Unknown, Stopped and Finished, each the longest still first.
3. Ended sessions come last, under `--all`.

---

## 3. Review and asks

### 3.1 The review result

`tj review` writes its result into the `review` status's description ([review gate 2.5](../review-gate/design.md#25-the-comment-and-the-status)). The model keeps each result with the counts it reports:

| Result | Counts |
| --- | --- |
| Passed | To fix, filed, not filed |
| Blocked | Blocking; its defects, standards findings and other findings |
| Unfinished | None; it keeps the reason |
| Running | None |
| Missing | None |

- **`review::Verdict`** is that type, in the review domain. Its parser reads the descriptions `Display for Report` writes and the pending and abandoned ones `github::pull` writes. The round-trip test lives in `github::pull`, beside its private `fit`: it writes every result, cuts it to GitHub's 140 characters, and parses it back.
- **A description it can't read** gives that result with its counts unknown, never zero.
- **Unverified until review gate step 5.** An agent's shell holds the same `gh` login, so it could set a `review` status by hand. Until [review gate](../review-gate/design.md) step 5 moves the result to a check run from TJ's GitHub App, every result is marked unverified. From then, TJ reads only that App's check run, by its app ID. The plan records the gap.

### 3.2 Asks

TJ has no way of its own yet for an agent to ask Tommy for a decision. [#406](https://github.com/tjentic/tjentic/issues/406) designs one, with its own record and answers. Until then, TJ counts the sections open pull requests use today:

- **Which headings.** One constant holds exact heading forms, where `<name>` is any single word: `For <name> to decide` (#322, #328), `Needs <name>` (#151), `Asked of <name>` (#278), and headings beginning `Design changes` (#285, #151).
- **What counts.** TJ parses the description with `pulldown-cmark`, with tables and task lists on, so a heading in a code block isn't one. It counts the section's unticked task items, or, if it isn't a task list, its top-level list items and table rows.
- **When it clears.** The count clears when the items are ticked or the section is removed, or the pull request closes or merges. From core step 3 it also clears on Tommy's go-ahead at the head, which `tj approve` records in TJ.
- **No section** means "nothing asked", which differs from zero, and isn't a need.
- **A recorded gap.** Asks count only when agents type the heading right, and a rule asking agents to do that is a TJentic gap, as the vision says. The plan records it, and #406 ends it.

---

## 4. The interface

### 4.1 The command

`tj status [SESSION] [--under DIR] [--all] [--json]`

- **No argument.** It covers every project.
- **`SESSION`** is a launch id, a session id or a title. If several sessions share it, all of them are listed.
- **`--under DIR`** narrows the list to what the lifecycle's [L13](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/design.md#4-decisions) scope covers from that folder: the sessions under it, with each covered repository's worktrees wherever they are.
- **`--all`** adds ended sessions, and stopped sessions hidden after 7 days.
- **Text form.** One block per session, in section 2.4's order:
  - its title, project, state and item;
  - what it needs, and since when;
  - when it last moved;
  - one line per pull request: its URL, stage, CI, review result and counts, and open asks.

  Then each source that failed, with when it last succeeded. The lifecycle's records follow once that design builds them.
- **Exit status.** It exits 0 when it prints, failed sources included. It exits 1 when `SESSION` matches nothing or it can't print. Usage errors keep `clap`'s 2, as every command does.
- **It never fetches, writes or starts anything that outlives it**, as the lifecycle requires: the only processes it runs are short `git` reads. It doesn't call `ensure`. If a runtime already answers, `tj status` tells it a reader wants status (section 4.3); with none, it reads the cache and says so. It is a command of the Rust `tj`, on Rust-only stage 3's command module, and doesn't update a build that is behind first.

### 4.2 `--json`

One object:

- `schema: 1` and `read_at`;
- `sources`: one `{name, ok_at, error}` each;
- `sessions`: each with R2's fields, and `pulls`, each with R3's.

Every time is RFC 3339 UTC, and every item and pull request is a full URL. States, stages and results are lower-case words. Adding a field doesn't raise `schema`; changing or removing one does. The lifecycle's records and core steps 3 and 4's "behind" fields are added this way.

### 4.3 The runtime's GitHub fetch

`tj status` never fetches, so TJ's runtime does. The fetch is part of each round of the runtime's existing wait poller, under its `store-poller.lock`, so the lifecycle's look later adds its questions to the same round rather than a second poller, as its [rules for watching GitHub](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/tabs-and-work.md#3-watching-for-it) say.

- **When status is wanted.**
  - Status is wanted while a reader has asked in the last 10 minutes or a subscriber is connected. Status requests run only while it is wanted.
  - The want holds the runtime, so it doesn't exit in its idle grace meanwhile; the reader's connection doesn't.
- **How often.**
  - A new poller signal, `Want`, caps the poller's interval at 60 seconds until the want lapses, where it now backs off to 2 minutes while waits remain. Unlike `Poll`, it doesn't end the sleep at once or reset the back-off: the current sleep ends at most 60 seconds after the round that started it. While the cap holds, waits are also polled up to twice as often.
  - Within a round, a repository's status request runs only when its last attempt, successful or not, started over 60 seconds ago, oldest attempt first. So each repository is asked at most once a minute however many readers ask and however often GitHub fails, as R8 requires.
  - While answers fit in the round, each repository is refreshed once its 60 seconds have passed and the next round starts: 60 to 90 seconds plus the round's length, about 70 to 120 seconds at 5 Dec 2026's timings. When they don't fit, the oldest are asked first, and each answer's age is shown.
  - The lifecycle's rules also slow looks as the GraphQL budget falls. Step 1 builds only the reserve's stop; the cap gives way to that slowing once the lifecycle's look brings it.
- **What it asks.** One GraphQL request per repository, for every listed session's and item's pull requests.
- **Waits first.**
  - The round observes its pull-request waits first, then the status requests, all within one 60-second deadline for the round. So status never delays a wait or the poller lock's hand-over by more than that.
  - A repository whose request misses the deadline keeps its last answer and is tried again a minute after its attempt started. On 5 Dec 2026 this repository's request took 1.3 to 11.8 seconds, and twice over 30.
- **The budget.** It spends from one budget across all repositories, and stops above a reserve of 1,000 points until GitHub's reset time, as the lifecycle's rules say.
- **Where it writes.**
  - The answers go to a cache file in TJ's cache folder, named with the state folder's key as [Rust-only 2.4](../rust-only/design.md#24-plugins-at-their-pins) names Codex copies, so a scratch state folder never shares the live file.
  - It is written atomically with `atomic-write-file`. It holds a format version, each repository's answer, its last attempt and success, and its last error, signed-out and rate-limited included. An answer with GraphQL errors and no data counts as a failure.
  - A reader that finds another format version reads no pull requests from it and names the version in `Sources`. A runtime that finds another version replaces the file with its own.
- **A replaced runtime.**
  - The runtime checks on its 1-second tick whether its program was replaced; today it checks only when a session greets. Once replaced, it stops counting readers' want and sets a shared flag the poller thread reads before its status requests, so a replaced runtime writes no more status. It exits in its idle grace once no session is connected and no wait remains. A replaced runtime kept alive by waits polls them until a session greets it, retires it and starts the next, as [core step 2f](../core.md#step-2f-tokio-and-the-runtime) says.
  - The check lives in the library, as `processes::Program`, shared by the runtime and readers. Its answer is `processes::Replacement`: `Same`, `Replaced`, or `Unknown` with its cause.
    - **The runtime's own check** keeps today's method on every platform: the program's file ID recorded at start, compared with the file at its path now. `Upgrade` moves onto `Program::of_self`, and a file ID it couldn't record at start still means "not replaced", while a program file that is gone now means replaced, as today.
    - **A reader's check of another process** is `Program::of(pid)`. On Linux it compares the file ID of `/proc/<pid>/exe` with the file now at the peer's own program path, read from that link with " (deleted)" removed. Elsewhere it answers `Unknown`: no TJ path replaces a running `tj` on Windows today, since Rust-only's update refuses there ([2.7](../rust-only/design.md#27-install-and-self-update)), and macOS gives no peer process ID. Windows needs a method once the self-update design's open question on replacing a running program is answered.
- **How a reader asks.**
  - Every reader, `tj status`, the dashboard and the stream's subscribers, connects through one shared path, `ipc::link::Reader::connect`. It never starts a runtime, gives up after 500 milliseconds, and refuses a peer running as another user, as `Connector` does. Before anything is sent, it reads the peer's process ID from the socket's credentials and checks it with `Program::of`, so no caller can greet an unchecked runtime.
  - If the peer was replaced, `connect` returns `Peer::Replaced` and nothing is sent; the caller reads the cache and names the older runtime in `Sources`, and the next command that ensures a runtime replaces it, as today. On `Unknown`, `connect` returns a reader on Windows, where nothing replaces a running `tj`, and elsewhere `Peer::Unchecked`, which the caller names in `Sources`. Otherwise it returns `Peer::Reader`, the only value with `want`. That keeps a runtime from before step 1 from treating any reader as a session and retiring without a successor, against core step 2f. An install between the check and the greeting can still do it; that window is milliseconds, happens once, and is accepted.
  - Otherwise `Reader::want` greets as a reader, `hello { reader: true }`, then sends `status_wanted`. A runtime built with step 1 counts the reader for the fetch but not as a session: the reader doesn't start a round at once or make the runtime retire.
  - `status_wanted` and the stream's frames are new frames that no session sends or receives. Step 1 rewords the rule in `ipc.rs` to say a frame of that kind doesn't raise `PROTOCOL`: an older runtime closes the connection on it, and the reader goes on without it.
- **The lifecycle's repository rule** applies to every match: GitHub's repository ID, renames, and the head repository.
- **Later.** Step 3 moves these facts into the lifecycle's records in the store, and the cache file goes.

### 4.4 The event stream

The stream comes after the one-shot form, on the runtime of [step 2f](../core.md#step-2f-tokio-and-the-runtime):

- **Subscribing.** A subscriber connects through `Reader::connect`, as section 4.3 says, greets as a reader, then sends `subscribe_status { under }`.
- **No protocol bump.** No session sends or receives these frames, so under the rule as step 1 rewords it, the protocol number isn't raised. An older runtime closes the connection on `subscribe_status`. A subscriber treats that close, a dropped connection or `retiring` the same way: it reconnects after 1, 2, 4 and up to 30 seconds, and calls `gather` itself every 2 seconds meanwhile.
- **What it receives.** The runtime answers with `status { overview }`, the whole model as `--json` prints it. After that it sends:
  - `status_changed { session }` for each session whose fields changed;
  - `status_removed { id }` for one that left the scope;
  - `sources { … }` when a source's health changes.
- **The runtime's side.** It runs `gather` every 2 seconds on tokio's blocking pool, one at a time, skipping a tick while one runs, and filters each subscriber's scope from the result.

---

## 5. Rust design

| Question | Answer |
| --- | --- |
| Crates | The `tj` crate at the repository's root. One new crate, `pulldown-cmark`. |
| Modules | `domain::status`: the model, its state, needs and order. `domain::status::ports`: the ports. `domain::status::service`: `gather`. Adapters, each named for what it adapts: `sqlite::status` reads current launches, links and waits, read-only; `history::claude`, existing, reads a recorded Claude process's status file; `history::codex` returns Unknown; `github::fetch`, the poller's round and its cache file. `processes::Program`, the program-replacement check shared with the runtime. `cli::status` is the command, with `cli::status::json` owning its wire types; it sends `status_wanted` through `ipc::link`'s reader connection before calling `gather`. |
| Visibility | `domain::status` and its service are `pub`, for `cli::status` and `cli::dashboard`. Fields are private with getters. Wire and row types are private to their adapter. |
| Domain types | `status::Overview` holds `read_at`, `sources` and `sessions`. `status::Session` holds `launch: TypedUuid<Launch>`, `session: Option<session::Handle>`, `client: Client`, `title: Title`, `project: Project`, `place: Option<Place>`, `liveness: Liveness`, `activity: Activity`, `ending: Option<EndReason>`, `moved_at: DateTime<Utc>`, `item: Option<tracker::Reference>`, `pulls: Vec<Pull>`, and, once the lifecycle builds it, its work. `state()` returns `status::State`, the table in 2.1. `Place` is where the tab is, a Kitty socket and a `WindowId`, a positive integer checked when parsed; it isn't the lifecycle's `session::Tab`, which says how a tab ended. `Liveness` is `Running`, `Gone` or `Unknown`. `Activity` is `Busy`, `Waiting { since, reason: Option<Prompt> }`, `Idle` or `Unknown`; `Prompt` is `Permission` or `Question`. `Pull` holds a `forge::PullRef`, `forge::State`, `draft`, `Checks`, `review: Option<review::Verdict>` with `verified`, `asks: Asks` and `matched: Recorded` or `ByBranch`. `Asks` is `NoneAsked` or `Open { decisions, design_changes }`. `Project` is a `forge::Repository` or a folder. No domain type derives serde. |
| Behaviour | `Session::state()`, `needs()` and the order are methods on the model, since they read only its fields. `gather` is a free function, since it joins several ports. |
| Events | None in the domain: `tj status` reads and changes nothing. The stream's frames are a published contract in `ipc::wire`. |
| Ports | `Launches` (the store), `Activities` (one per client), `Fetched` (the cache file), `Repositories` (each folder's `origin` remote, read with `git -C <folder> config --get remote.origin.url`, which resolves a worktree's common config as the branch's other Git reads do, with `worktree::REPOSITORY_VARIABLES` removed from its environment as they are; one read per distinct folder, run together under one 1-second limit, after which any `git` still running is killed and reaped, and a folder that misses it shows as a folder), and the existing `Processes`. Telling the runtime a reader wants status isn't a port of `gather`, which also runs inside the runtime: `cli::status` and the dashboard do it. Each stands for an external boundary and has a fake in tests. Callers read the clock once and pass it in. |
| Storage | `gather` never calls `Store::open`, which resets a store from an older baseline. It uses a new `ReadOnlyStore::open`, which takes the store's shared lock as `Store::open` does, so no reset runs during a read, and opens `store.sqlite3` in SQLite's `mode=ro`. It then checks `baseline::Fit`. `Current` reads. `Behind`, `Older` and `Newer` give `OtherVersion { found }`, reported in `Sources` with how it is fixed: "the next session start migrates it" for `Behind`. The file is left untouched. No store yet gives `Ok(None)`. A held exclusive lock gives `Busy`. `ReadOnlyStore` has only reads, so a write can't compile. `tj status` adds no tables or columns. The launch's Kitty socket, Claude folder and Claude process are recorded by the Rust launchers in the store's baseline before the switch, if D6 says so, so landing `tj status` after the switch changes no baseline and resets nothing. With D6's forward-migration option, they come by forward migration once the store is forward-only. |
| Errors | `gather` doesn't fail: each port's error goes into `Sources`. `LaunchesError` is `Store(ReadOnlyOpenError)` or `Query`. `FetchedError` is `Unreadable`, `Corrupt` or `OtherFormat { found }`, and a missing file is `Ok(None)`. `FetchError`, in the runtime, is `SignedOut`, `RateLimited { until }`, `Timeout` or `Failed`. `ActivityError` and `RepositoriesError` wrap their cause. `ReaderConnectError`, from `Reader::connect`, is `Refused`, `TimedOut` or `OtherUser`. `WantError`, from `Reader::want`, is `Closed`, `OtherProtocol` or `Retiring`. A replaced or unchecked runtime isn't an error but a `Peer` answer, which the caller names in `Sources`; `tj status` names it in `Sources` and carries on. |
| Panics | None beyond the crate's lint policy |
| Crate choice | For the description's Markdown, compared on crates.io on 4 Dec 2026: `pulldown-cmark` 0.13.6 (30 Oct 2026, 2,269 direct dependents), `comrak` 1.3.0 (3 Dec 2026, 352) and `markdown` 1.0.0 (Apr 2025, 245). `pulldown-cmark` is the most used, is maintained, and has tables and task lists. The screen's crate is [#322](https://github.com/tjentic/tjentic/pull/322)'s. |
| Toolchain | No change |

### 5.1 Tests

| Acceptance line | Test | Tier |
| --- | --- | --- |
| Lists each once | A session reopened in a new launch appears once, with the new launch's place. A detached launch doesn't appear, and an unbound launch does. | Integration, real SQLite |
| Narrowing and lookup | `--under` covers a repository's worktree outside the folder. A title two sessions share lists both. An unknown id exits 1. | Integration |
| Claude waiting | The recorded Claude process's file with `status: waiting` and `waitingFor: permission prompt` gives Waiting since `statusUpdatedAt`, for a permission prompt, also after its `sessionId` changes. A recorded id now held by a process with another start time is ignored. | Unit, `history::claude` |
| Codex | Unknown while its work isn't recorded finished; Finished, with activity unknown, once it is | Unit, `domain::status` |
| Stopped and ended | A `not-started` launch isn't listed. A launch with no ending and a gone launcher gives Stopped, `lost`. A closed-tab ending gives Ended. `closed` gives Ended, "how it ended is unknown". A process-table error gives Unknown. A session stopped 8 days is hidden and counted, unless it needs Tommy. | Unit |
| Order | Needs first, longest wait first; then Running, Idle, Unknown, Stopped, Finished | Unit |
| Review counts | Every result's description, after `fit`, parses back to its counts. An unreadable one gives counts unknown, and every result is unverified. | Unit, `github::pull` |
| Asks | Each heading form counts its unticked items, list or table. `## Needs a rebase` doesn't count, and neither does a heading in a code block. Ticking, removing the section, or the pull request merging clears it. No section gives "nothing asked". | Unit |
| Branch rule | `design/318-tj-status` matches #318. `fix/310-names` doesn't match #31. A fork's branch doesn't match. A merged pull request still matches. Its need shows once. | Unit |
| Same data | A fixed model's text and JSON name the same sessions and fields, every URL full; the JSON matches a checked file | Unit, `cli::status` |
| Never starts or fetches | With no runtime, `tj status` starts none, runs no `gh`, leaves no process behind, answers from the cache with its age, and leaves the store and the state folder unchanged | Integration, real processes |
| One fetch, fast answer | Ten readers in a minute cause one status request per repository. `Want` shortens a 120-second sleep without resetting the back-off, and the cap lapses 10 minutes after the last reader. A repository that always misses the round's deadline doesn't keep the others from refreshing. The want holds the runtime after the reader disconnects. A reader doesn't greet a runtime whose program was replaced, and names it (Linux only, as core step 2f's replacement tests are Unix only). On Linux, `Program::of` gives `Same` for this process and `Unknown` for an exited process ID, and `Program::of_self` sees a copy renamed into place; these tests are Linux only, as Windows can't rename over a running program. A replaced runtime stops counting readers' want and exits once no session or wait holds it. A reader doesn't make a runtime built with step 1 retire, or wake its poller. A failing repository is asked at most once a minute. A round that takes 20 seconds doesn't delay any reader past 2 seconds. A rate-limited answer names the source and when it last succeeded, and the last pull requests stay. A scratch state folder gets its own cache file. | Integration, fake `gh` |
| Cache format | A cache of another format version gives no pull requests and names its version; the runtime replaces it with its own. | Unit, `github::fetch` |
| Read-only store | A store of another baseline, and a behind one, are left byte for byte unchanged and named in `Sources`. No store gives no sessions and no failure. | Integration, real SQLite |
| Installed | The installed `tj status --json`, with a Claude tab at a permission prompt, shows it waiting, with its tab's title, against real `gh` | Native, recorded in the pull request |

The stream's tests come with its step.

---

## 6. What could go wrong

| Failure | What happens |
| --- | --- |
| Claude changes its session file | An unreadable file gives Unknown and names the source. Nothing shows as running or idle unless TJ read it. |
| A reused PID after a reboot | Launchers and Claude are matched by start time too, so a new process doesn't match |
| GitHub is slow, signed out, rate-limited or offline | Readers answer from the cache at once, and the source names the failure and the last success. The fetch stops above the reserve. |
| No runtime is running | `tj status` starts none, shows the cache's last answers with their age, and says no runtime is fetching |
| A development build | It opens the store read-only, refuses another baseline, and starts no runtime, so it never resets the live store |
| An agent sets a `review` status by hand | It shows as unverified until review gate step 5 |
| An agent rewrites a description | Its asks are counted as the description now stands. #406 ends this. |
| An agent reads every project | The model names only what TJ launched for this user, which any of that user's processes can already read. D3 asks about it. |

### 6.1 Running it

- **Pull requests** need `gh` signed in where the runtime runs.
- **Rolling back** is a revert: the cache file is left unused, and the store is untouched. If D6 takes its forward-migration option, the launch details arrive as a forward migration, and a rollback reverts the code and keeps the migration.

---

## 7. For Tommy to decide

All six are undecided.

| # | Decision | Options, and what each gives up | Recommendation |
| --- | --- | --- | --- |
| D1 | When it is built | **After Rust-only's switch, into `main`,** as the [Rust-only boundary](../rust-only/design.md#1-boundary) says: items with their own designs build after its stages. It lands before the lifecycle's 2i cases that observe it. That gives up having it before the switch. **Into `rust-only` once stages 1, 3, 5a, 5b and 5c have merged,** so it ships with the switch. That departs from the accepted Rust-only design and adds an item outside its stages to the branch. | After the switch, as the Rust-only design says and the lifecycle does. The dashboard runs from a branch build until then ([#322](https://github.com/tjentic/tjentic/pull/322)). |
| D2 | How TJ tells when Claude is waiting before its Claude driver exists | Read Claude's own `sessions/<pid>.json` for the process TJ recorded, noting the gap. Or show Claude as Unknown until core step 6, which gives up seeing prompts at all until then. | Read it. It is the only way TJ can see a 14-hour prompt now. |
| D3 | Default scope | Every project for every caller. Or the caller's own project when an agent inside a session calls it, which adds a rule. | Every project. Tommy asked for every project, and the model names only what TJ launched. |
| D4 | The stream's transport | The runtime's socket. Or a WebSocket, a second transport. | The socket. No reader needs a WebSocket. |
| D5 | How asks are found until [#406](https://github.com/tjentic/tjentic/issues/406) | Count today's headings, recording the gap. Or show no asks until #406, which leaves decisions unseen. | Count today's headings |
| D6 | Where the launch's tab and Claude process are recorded | **In the Rust launchers before the switch,** which departs from the accepted Rust-only design. **By forward migration after it,** which needs the whole store forward-only first. **In a baseline change at landing,** which resets Tommy's live store once. Details below. | Before the switch: a few fields, and nothing resets the live store |


<details>
<summary>D6 in detail</summary>

- **In the Rust launchers, stages 5a and 5b, in the store's baseline before the switch.** Stage 5a's `tj claude` records the Kitty socket, the Claude folder, and the Claude child's process id and start time; stage 5b's `tj codex` records the Kitty socket only. This departs from the accepted Rust-only design: its [boundary](../rust-only/design.md#1-boundary) puts `tj status` outside its stages, and this adds those fields to 5a's and 5b's scope. If Tommy accepts it, a change to the Rust-only design adds them to its launch record and baseline ([2.3](../rust-only/design.md#23-starting-a-session), [2.8](../rust-only/design.md#28-the-store)) and to 5a's and 5b's acceptance cases, before 5a starts; it hadn't on 5 Dec 2026.
- **After the switch, by forward migration.** This needs the whole store to migrate forward only from when `tj status` lands, since any baseline change after the switch resets the whole store. That is the lifecycle's own open question, [a forward-only store from 2i](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/design.md#8-open-questions), answered earlier.
- **In a baseline change when `tj status` lands.** This resets Tommy's live store once: every session, wait, item link and transfer, kept only in the `.bak` copy, and every session has to close for the reset to run. Rejected for that cost.
- **If D1 builds `tj status` into `rust-only`,** step 1 adds the fields to the baseline itself and D6 falls away.

</details>

---

## 8. Steps

| Step | What | State |
| --- | --- | --- |
| 1 | The model, `tj status` and `--json`, the read-only store, the poller's GitHub round and its cache, the review parser, the heading count, `docs/sessions/`, and the plan's gaps. It depends on Rust-only stages 1, 3, 5a and 5b, with the launch details D6 names, and lands as D1 decides. Acceptance: section 5.1 apart from the stream. | Waiting for acceptance |
| 2 | The event stream (section 4.4), with its tests | Not started |
| 3 | The lifecycle's records: its endings, its pull-request links in place of the branch rule, its GitHub facts in place of the cache file, finished work, and its sections, as its parts build them | Not started; follows the lifecycle |
| 4 | Codex waiting, with core step 3's app-server connection | Not started |

This design was checked against `rust-only`'s code and live data on 5 Dec 2026. It wasn't checked on Windows, and its Claude facts hold for Claude 2.1.336.

---

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed |
| 4 Dec 2026 | From the dashboard tab's review: the store is opened read-only and never rebuilt, and a blocked review is no longer a need for Tommy. |
| 4 Dec 2026 | From the first independent review: follows the lifecycle's `tj status`; launches matched to tabs by the launcher's process; stopped launchers and stale Claude files no longer live; a session's own pull requests, not cross-references; a GitHub cache; review counts per result; `pulldown-cmark`; unknown is never finished; the stream's handshake; "What could go wrong" and "Running it". |
| 4 Dec 2026 | From the second independent review: pull requests before 2i come only from `watch_pull_request`, not the folder's branch; every section of `tj status` reads only, so #285's look moves to the runtime (D1); decisions are found under today's headings with "no section" kept apart from zero, and a fixed section is proposed (D5); design changes are counted; each session is listed once, by its last launch, and stopped sessions leave after 7 days; endings follow the lifecycle's; "would reopen" waits for 2k; review results are unverified until review gate step 5; the protocol number isn't raised; the runtime gathers with the subscriber's environment, one gather at a time; the cache has a time budget and an OS lock. |
| 4 Dec 2026 | "Recoverable" removed at Tommy's word: a listed session is stored, so it can always be reopened, and the field said nothing. |
| 4 Dec 2026 | From the third independent review and the dashboard's live run: before 2i, an item's pull requests are also found by branch name, since `pr_waits` was empty; tabs come from the launcher's `KITTY_WINDOW_ID`, and `kitten @ ls` only refreshes a titles cache, since it took up to 25 seconds; unrecorded tabs are no longer listed; decisions and design changes go through a TJ tool that writes a block Tommy ticks off (D5), with today's headings as a stopgap; endings follow #285's `Ending::tab()`; the cache times each repository from its last attempt under one deadline; the protocol rule changes so new frames are ignored, not refused; the lifecycle's own read-only rule is cited, and its read-only sections wait for the runtime's look (D1). |
| 4 Dec 2026 | Reconciled with the session lifecycle ([#151](https://github.com/tjentic/tjentic/pull/328#issuecomment-7425528151)): "finished" is the lifecycle's, from its facts, so a Codex session can be finished while its activity is unknown; a gone launcher's ending is the lifecycle's derived `lost`, shown under the state "stopped". |
| 5 Dec 2026 | Aligned with the accepted Rust-only design: built in the Rust `tj` on `rust-only`, after stages 1, 3 and 5c; no Python hand-over; the tool lives in `tj mcp`; the read-only open checks the store's baseline. |
| 5 Dec 2026 | From the fourth independent review: anchored on the lifecycle design, whose earlier pull requests closed unmerged, rather than on their code; `tj status` never fetches, and the runtime's GitHub fetch follows the lifecycle's watching rules, so slow GitHub never delays a reader; asks live in TJ's store and a comment TJ owns, which description rewrites can't lose, and clear when ticked; the launch records its tab and Claude folder, and `Profile::running` finds Claude, instead of reading `/proc`; the protocol rule is unchanged; a behind store is migrated by the runtime; the display order is separate from precedence; exit codes follow the other commands; D1 asks whether it is built before or after the switch. |
| 5 Dec 2026 | From the fifth independent review: asking Tommy moves to its own item, [#406](https://github.com/tjentic/tjentic/issues/406), and `tj status` counts today's headings until then, so it only reads again; it never starts a runtime; a behind store is reported, not migrated; the fetch is a round of the existing wait poller, its cache keyed by state folder; Claude is found by the process the launcher recorded, so waiting survives `/clear`; `closed` is Ended with how unknown; a session with a need is always listed; D1 cites the Rust-only boundary. |
| 5 Dec 2026 | From the sixth independent review: the launch details go into stage 5a's baseline before the switch (D6), since a later baseline resets the live store; each repository is fetched at most once a minute inside the poller's round, with waits first and one deadline for the round; a reader greets as a reader, which never starts, wakes or retires a runtime, and the `ipc.rs` rule is reworded in step 1; `not-started` launches aren't listed; telling the runtime moves out of `gather`; remotes are read without running `git`. |
| 5 Dec 2026 | From the seventh independent review: D6 states that it departs from the Rust-only design and what accepting it changes there, and its other option needs the whole store forward-only; a runtime from before step 1 retires once on a reader, and that window is accepted; each repository's floor counts from its last attempt, oldest first, and the poller's interval is capped at 60 seconds while status is wanted; the want, not the connection, holds the runtime; the cache file carries a format version; remotes are read with a short `git config` call. |
| 5 Dec 2026 | From the eighth independent review: a reader doesn't greet a runtime whose program was replaced, so no runtime retires without a successor; a `Want` signal caps the poller's interval at 60 seconds without resetting its back-off, giving way to a low GraphQL budget, and the refresh claim states its real bound; the cache's format version has an error and a writer's rule; `git` reads share one 1-second limit; D6 names 5b's single field, lists a reset at landing as rejected, and moves its detail below the table. |
| 5 Dec 2026 | From the ninth independent review: the replacement check is one library function, `processes::Program`, shared with the runtime, with its Linux and Windows methods and a closed answer when it can't tell; `ipc::link::Reader::connect` returns the peer before greeting; `Want` is unlike `Poll`; the refresh bound is stated; step 1 rewords the `ipc.rs` rule; a replaced runtime checks on its tick and stops writing status; section 4.3 is split into sub-bullets. |
| 5 Dec 2026 | From the tenth independent review: the runtime's own replacement check keeps its recorded file ID on every platform; a reader checks another process only on Linux, and `Program` answers `Same`, `Replaced` or `Unknown` for each caller to decide; the Windows timestamp method is dropped, since nothing replaces a running `tj` there; connecting and wanting have separate errors; the poller checks for replacement before its status requests; the refresh bound covers the uncapped interval. |
| 5 Dec 2026 | From the eleventh independent review: every reader, the dashboard and subscribers included, goes through `Reader::connect`, which checks the peer before anything is sent and returns `Peer::Reader`, `Replaced` or `Unchecked`; the answer type is `processes::Replacement`; the poller reads a flag the tick sets; the refresh bound is 60 to 90 seconds plus the round. |

</details>
