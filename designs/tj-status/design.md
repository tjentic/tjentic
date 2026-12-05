# Design: `tj status`

| Fact | Value |
| --- | --- |
| Status | Proposed, 5 Dec 2026 |
| Requirements | [Requirements](requirements.md) |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318) |
| Follows | The [Rust-only design](../rust-only/design.md), accepted 4 Dec 2026, whose [boundary](../rust-only/design.md#1-boundary) puts `tj status` among the items whose build follows its stages, in the Rust `tj`. [Core](../core.md) for the runtime and its socket. |
| Departs from | [Core](../core.md) step 2f, in two rules, for Tommy to accept with this design: a reader's want holds the runtime alongside sessions and waits ([the runtime's GitHub fetch](#53-the-runtimes-github-fetch)), and the `ipc.rs` rule raises the protocol number only for frames a session sends or receives. |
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

## 1. Boundary

- **Inside:** the status model and `gather`; `tj status` and its JSON; the status requests in the runtime's poller and their cache file; the reader connection; the replaced-runtime check; the heading count; later, the event stream.
- **Outside:** the screen ([#319](https://github.com/tjentic/tjentic/issues/319)); asking Tommy ([#406](https://github.com/tjentic/tjentic/issues/406)); the lifecycle's records; recording launches, which the Rust launchers do ([D6](#8-for-tommy-to-decide)).
- **What it talks to:** TJ's store, read only; Claude's session files, read only; the process table; `git`, for remotes; the runtime, over its socket; GitHub, only from the runtime, through `gh`.

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    subgraph change["tj status (this design)"]
        reader["tj status, tj dashboard"]
        fetch["status requests in the runtime's poller"]
        cachefile[("status cache file")]
    end
    store[("TJ's store")]
    claude["Claude's session files"]
    procs["process table and git"]
    gh["GitHub, through gh"]
    launchers["Rust launchers"]
    launchers -->|"1 launch, tab, Claude process"| store
    reader -->|"2 launches, links, waits"| store
    reader -->|"3 Claude status"| claude
    reader -->|"4 liveness, remotes"| procs
    reader -->|"5 status_wanted"| fetch
    fetch -->|"6 pull-request queries"| gh
    fetch -->|"7 pull-request answers"| cachefile
    reader -->|"8 answers and their age"| cachefile
    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
    classDef boundary fill:#DDF4FF,stroke:#0B3D91,color:#0B3D91,stroke-width:3px
    class reader,fetch,cachefile inside
    class store,claude,procs,gh,launchers outside
    class change boundary
```

| Edge | What moves |
| --- | --- |
| 1 | The Rust launchers record each launch: its session, tab, Claude folder and Claude process ([D6](#8-for-tommy-to-decide)) |
| 2 | `gather` reads launches, links and waits from the store, opened read-only |
| 3 | Claude's `sessions/<pid>.json` for the recorded Claude process |
| 4 | Liveness and start times from the process table; each folder's remote from `git config` |
| 5 | A reader tells a running runtime status is wanted; it never starts one |
| 6 | The poller's round asks GitHub about every stored session's pull requests |
| 7 | The answers, their times and errors, written atomically |
| 8 | Readers read the cache and show each answer's age |

---

## 2. Where each field comes from

| Field | Source | Notes |
| --- | --- | --- |
| Which sessions | TJ's store, all projects: for each session, its latest launch that isn't `not-started`, which is its tab by the lifecycle's rule, even if a later resume detached it; and each launch whose session hasn't bound yet, while its launcher runs, shown as "not yet bound", since there is no conversation to reopen until it binds. A `not-started` launch, refused before it started, isn't listed: the launch before it decides the session's tab. | Only what TJ launched is listed, so a plain `claude` tab isn't. The Rust store starts empty at the switch, so sessions started before it aren't listed until `tj recover` reopens them. |
| Its tab | The launch's recorded terminal: its kind, Kitty's socket and the window id, keyed by socket and window together, since window ids repeat across Kitty instances | `launches.terminal_kind` and `terminal_id` already exist; the socket is new. The Rust launchers record it before the switch, if [D6](#8-for-tommy-to-decide) says so. |
| Title | The launch's title, which [#310](https://github.com/tjentic/tjentic/issues/310) makes the session's one name; else the session's stored title, which a launch without one keeps; else the session's id; else, for a launch not yet bound, the launch's id | No `kitten @ ls` call: it took 2.5 to 25 seconds on 4 Dec 2026 |
| Project | The first-linked item's repository, when there is an item; else the GitHub repository the folder's remote names; else the folder, as `~/…` | |
| Items | The session's linked items in the store (`session_links`), in the order they were linked; for a launch not yet bound, the launch's own item (`launches.reference`). Each as a full URL. | A session can have several items, and each brings its own pull requests and asks |
| State, needs, since | [State and what needs Tommy](#3-state-and-what-needs-tommy) | |
| Last moved | The later of the client's last status change and the transcript's last change, through the `Transcripts` port, for Claude and Codex alike; with neither, when the launch started | Pull requests' events aren't counted: a bot or CI run would hide a stalled session from [#309](https://github.com/tjentic/tjentic/issues/309) |
| Its pull requests | Until the lifecycle records a session's own pull requests: the pull request `watch_pull_request` recorded for the session (`pr_waits`), and each item's open pull requests found by branch name. An open pull request matches by branch name when its head repository is the item's repository, by GitHub's repository ID, not a fork's, and its head branch's last segment is the item's number followed by `-`, as `design/318-tj-status` is for #318. Those are the item's, not one session's, and are marked "by branch name". A recorded pull request belongs to the session that now owns its item, as the store's ownership says, so a handoff, including a wait in `rebind`, moves it to the new owner. The cache keeps every pull request it has matched to an item, by record or branch name, and the runtime keeps asking for each by number after it leaves the open list, until 30 days after it closes or merges. So a merged pull request stays with its session, with its asks cleared, and a second recorded pull request doesn't hide the first. Once the lifecycle records them, its links replace all of this. | Not cross-references: on 4 Dec 2026 #318 and #319 each cross-referenced both #322 and #328. Not the folder's branch: nine sessions shared one worktree that day. The branch-name rule relies on how branches are named, so the plan records it as a gap that the lifecycle's links end. |
| Draft, open, closed, merged, CI | What TJ's runtime last fetched ([the runtime's GitHub fetch](#53-the-runtimes-github-fetch)): state, draft, head, and the head's check runs and statuses by name. A pull request the runtime hasn't read, or whose answer can't be read, is shown with its URL and "not read". | `review` is never counted as CI |
| Review | [The review result](#41-the-review-result) | |
| Asks | [Asks](#42-asks) | |
| Azure Boards and plain-URL items | Shown with their URL and "not read", with no pull requests, until the lifecycle's step 2l reads Azure | |
| Source health | Each source's error on this read, the store's version included; for GitHub, which the runtime records, also its last success and the last answers | [R9](requirements.md#2-requirements). `tj status` writes nothing, so a local source's last success can't be kept; it is read afresh each time. |

---

## 3. State and what needs Tommy

### 3.1 States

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
- **The default list.** A session that needs Tommy is always listed, whatever its state. Otherwise a session ended by a known close shows only with `--all`; one ended `closed`, whose ending is unknown, is listed as a stopped session is, below; and a stopped session shows until it is reopened, until its work is recorded finished, or for 7 days after it last moved; after that only `--all` shows it, and the list says how many it hid, counting these in `hidden`. `tj recover` still reaches them.
- **A gap until the lifecycle's endings.** A launch ended `closed` may have been quit or had its client killed. Both show as Ended, "how it ended is unknown", and are listed and ordered as a stopped session is, for 7 days, so interrupted work doesn't drop out. The plan records the gap until the lifecycle's endings tell them apart.

### 3.2 Waiting, per client

| Client | How TJ knows | Gap |
| --- | --- | --- |
| Claude | The launcher records its Claude child's process id and start time when it starts it, in TJ's store, with the launch's other records ([D6](#8-for-tommy-to-decide)). TJ checks through the `Processes` port that the process with that id has that start time, then reads `sessions/<pid>.json` in the launch's recorded Claude folder. `status` is `busy`, `shell`, `waiting` or `idle`; `statusUpdatedAt` gives "waiting since"; `waitingFor` gives the reason, `permission prompt` or `input needed`, and any other value reads as "waiting, reason unknown". Matching by process, not by session id, keeps it right after `/clear` gives the tab a new session id. The launch stays bound to its first conversation, so its title and stored session stay that conversation's; `SESSION` also matches the recorded Claude process's current `sessionId`, and last moved reads that conversation's transcript. The plan records the rest as a gap that TJ's Claude driver ends. TJ reads the file and never writes or hooks it. | The file is Claude's own and undocumented, so a release can change it; an unreadable file gives Unknown. Its format on Windows is unread, so Claude there is Unknown. The plan records both gaps. TJ's Claude driver, which sees each prompt itself ([core step 6](../core.md#66-step-6-claude-driver-headless)), ends them. |
| Codex | Nothing: the Codex screen reports no activity TJ can read | Unknown, and the plan records the gap. In [core step 3](../core.md#63-step-3-codex-driver-and-relay), TJ's runtime connects to the app-server for each thread. A connection that resumes a thread receives its pending `requestApproval` ([core 3.8](../core.md#38-permission-prompts-in-subagents)), which gives Waiting and its time. |

### 3.3 What needs Tommy

Only what he must do himself, as [R5](requirements.md#2-requirements) says:

1. **The client is waiting.** For example: "permission prompt, waiting 14h".
2. **An open pull request has decisions he hasn't answered.** For example: "decide 2 points on https://github.com/tjentic/tjentic/pull/328".
3. **An open, ready pull request has design changes he hasn't accepted.** For example: "accept 3 design changes on https://github.com/tjentic/tjentic/pull/285".

A pull request's need is dated from when the runtime first saw its count above zero, kept in the cache and shown as "seen since"; a cache replaced for a new format restarts it. A pull request's need shows once: on the session it belongs to, or, for one found by branch name, on its item's most recently moved session. A blocked or failed review is the agent's to fix, so it shows on the pull request and isn't a need.

### 3.4 Order

The list's order is separate from the state table's precedence:

1. Sessions that need Tommy come first, longest wait first.
2. Then Running, Idle, Unknown, Stopped, including Ended with an unknown ending, and Finished, each the longest still first.
3. Sessions ended by a known close come last, under `--all`.

---

## 4. Review and asks

### 4.1 The review result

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

### 4.2 Asks

TJ has no way of its own yet for an agent to ask Tommy for a decision. [#406](https://github.com/tjentic/tjentic/issues/406) designs one, with its own record and answers. Until then, TJ counts the sections open pull requests use today:

- **Which headings.** One constant holds exact heading forms, where `<name>` is the developer's GitHub login or the first word of their GitHub profile name, which the runtime reads with `gh` and caches, matched without regard to case, so `## Needs testing` isn't one: `For <name> to decide` (#322, #328), `Needs <name>` (#151), `Asked of <name>` (#278), and headings beginning `Design changes` (#285, #151).
- **What counts.** TJ parses the description with `pulldown-cmark`, with tables and task lists on, so a heading in a code block isn't one. It counts the section's unticked task items, or, if it isn't a task list, its top-level list items and table rows.
- **When it clears.** The count clears when the items are ticked or the section is removed, or the pull request closes or merges. From core step 3 it also clears on Tommy's go-ahead at the head, which `tj approve` records in TJ.
- **No section** means "nothing asked", which differs from zero, and isn't a need.
- **A recorded gap.** Asks count only when agents type the heading right, and a rule asking agents to do that is a TJentic gap, as the vision says. The plan records it, and #406 ends it.

---

## 5. The interface

### 5.1 The command

`tj status [SESSION] [--under DIR] [--all] [--json]`

- **No argument.** It covers every project.
- **`SESSION`** is a launch id, a session id or a title. If several sessions share it, all of them are listed. A session named this way is shown whatever its state, hidden ones included.
- **`--under DIR`** narrows the list to what the lifecycle's [L13](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/design.md#4-decisions) scope covers from that folder: the sessions under it, with each covered repository's worktrees wherever they are.
- **`--all`** adds ended sessions, and stopped sessions hidden after 7 days.
- **Text form.** One block per session, in [the list's order](#34-order):
  - its title, project, state and items;
  - what it needs, and since when;
  - when it last moved;
  - one line per pull request: its URL, "by branch name" when matched so, stage, CI, review result and counts marked "unverified" until review gate step 5, open asks, and the answer's age; or its URL and "not read" with the reason.

  Then each source that failed, with when it last succeeded. The lifecycle's records follow once that design builds them.
- **Exit status.** It exits 0 when it prints, failed sources included. It exits 1 when `SESSION` matches nothing or it can't print. Usage errors keep `clap`'s 2, as every command does.
- **It never fetches, writes or starts anything that outlives it**, as the lifecycle requires: the only processes it runs are short `git` reads. It doesn't call `ensure`. If a runtime already answers, `tj status` tells it a reader wants status ([the runtime's GitHub fetch](#53-the-runtimes-github-fetch)); with none, it reads the cache and says so. It is a command of the Rust `tj`, on Rust-only stage 3's command module, and doesn't update a build that is behind first.

### 5.2 `--json`

One object:

- `schema: 1`, `read_at` and `hidden`;
- `sources`: one `{name, ok_at, error}` each;
- `sessions`: each with [R2](requirements.md#2-requirements)'s fields, and `pulls`, each with [R3](requirements.md#2-requirements)'s and `fetched_at`, or `read: false` with its reason.

Every time is RFC 3339 UTC, and every item and pull request is a full URL. States, stages and results are lower-case words. Adding a field doesn't raise `schema`; changing or removing one does. The lifecycle's records and core steps 3 and 4's "behind" fields are added this way.

### 5.3 The runtime's GitHub fetch

`tj status` never fetches, so TJ's runtime does. The fetch is part of each round of the runtime's existing wait poller, under its `store-poller.lock`, so the lifecycle's look later adds its questions to the same round rather than a second poller, as its [rules for watching GitHub](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/tabs-and-work.md#3-watching-for-it) say.

- **When status is wanted.**
  - Status requests run in every round the runtime runs, at most once a minute per repository, so the cache stays current while sessions or waits keep a runtime, and asks are dated near when they appear. Status is *wanted* while a reader has asked in the last 10 minutes or a subscriber is connected; the want adds the status cap and holds the runtime.
  - The want holds the runtime, so it doesn't exit in its idle grace meanwhile; the reader's connection doesn't.
  - Otherwise the runtime lives while a session is connected or a wait remains, as core step 2f says. On `rust-only` at `7655285`, `ensure` drops its connection, so with tabs running and no wait there may be no runtime, and pull requests go stale until a reader's want or a session holds one. `tj status` then shows the cache's age and names no runtime. The plan already records the gap, which [core step 3](../core.md#63-step-3-codex-driver-and-relay)'s session process, staying connected, ends.
- **How often.**
  - A new poller signal, `Want`, tells the poller status is wanted. Unlike `Poll`, it doesn't end the sleep at once or reset the back-off. While status is wanted, the poller sleeps until the earlier of its own interval and the moment the next repository falls due; this limit on the sleep is the *status cap*, and it lapses with the want. The back-off therefore never delays status. While the cap holds, waits may be polled up to once a minute.
  - Within a round, a repository's status request runs only when its last attempt, successful or not, started over 60 seconds ago, oldest attempt first. So each repository is asked at most once a minute however many readers ask and however often GitHub fails, as [R8](requirements.md#2-requirements) requires.
  - While answers fit in the round, each repository is refreshed every 60 seconds plus the round's length: about 70 to 95 seconds at 5 Dec 2026's timings. When they don't fit, the oldest are asked first, and each answer's age is shown.
  - The lifecycle's rules also slow looks as the GraphQL budget falls. Step 1 builds only the reserve's stop; the cap gives way to that slowing once the lifecycle's look brings it.
- **What it asks.**
  - For each repository: its open pull requests, through GraphQL's `pullRequests(states: OPEN)`, paged 100 at a time with each page counted against the budget, which the branch-name rule matches against; and each recorded pull request by number, open or not. Branch names are matched in TJ, since GitHub can't filter on a branch name's last segment.
  - It asks for the items and pull requests of every stored session that moved in the last 30 days, hidden and ended ones included, so a hidden session's new asks are still seen and its session listed; and for each cached pull request until 30 days after it closes or merges. A pull request not read for 30 days is dropped with its asks, so no session needs Tommy forever on a stale answer. The plan records the 30-day bound.
- **Waits as today.**
  - The round observes its pull-request waits as it does today, outside the status deadline. Status requests then run within a 60-second deadline of their own, so status adds at most that to a round or to the poller lock's hand-over.
  - A repository whose request misses the deadline keeps its last answer and is tried again a minute after its attempt started. On 5 Dec 2026 this repository's request took 1.3 to 11.8 seconds, and twice over 30.
- **The budget.** It spends from one budget across all repositories, and stops above a reserve of 1,000 points until GitHub's reset time, as the lifecycle's rules say.
- **Where it writes.**
  - The answers go to a cache file in TJ's cache folder, named with the state folder's key as [Rust-only 2.4](../rust-only/design.md#24-plugins-at-their-pins) names Codex copies, so a scratch state folder never shares the live file.
  - It is written atomically with `atomic-write-file`. It holds a format version, each repository's answer, its last attempt and success, when each pull request's asks were first seen above zero, and its last error, signed-out and rate-limited included. An answer with GraphQL errors and no data counts as a failure.
  - A reader that finds another format version reads no pull requests from it and names the version in `Sources`. A runtime that finds another version replaces the file with its own.
- **A replaced runtime.**
  - The runtime checks on its 1-second tick whether its program was replaced; today it checks only when a session greets. Once replaced, it stops counting readers' want, sends `retiring` to its stream subscribers and closes their connections, and sets a shared flag the poller thread reads before its status requests, so a replaced runtime writes no more status and no subscriber keeps a frozen view. It exits in its idle grace once no session is connected and no wait remains. A replaced runtime kept alive by waits polls them until a session greets it, retires it and starts the next, as [core step 2f](../core.md#step-2f-tokio-and-the-runtime) says.
  - The check lives in the library, as `processes::Program`, shared by the runtime and readers. Its answer is `processes::Replacement`: `Same`, `Replaced`, or `Unknown` with its cause.
    - **The runtime's own check** keeps today's method on every platform: the program's file ID recorded at start, compared with the file at its path now. `Upgrade` moves onto `Program::of_self`, and a file ID it couldn't record at start still means "not replaced", while a program file that is gone now means replaced, as today.
    - **A reader's check of another process** is `Program::of(pid)`. On Linux it compares the file ID of `/proc/<pid>/exe` with the file now at the peer's own program path, read from that link with " (deleted)" removed. Elsewhere it answers `Unknown`: no TJ path replaces a running `tj` on Windows today, since Rust-only's update refuses there ([2.7](../rust-only/design.md#27-install-and-self-update)), and macOS gives no peer process ID. Windows needs a method once the self-update design's open question on replacing a running program is answered.
- **How a reader asks.**
  - Every reader, `tj status`, the dashboard and the stream's subscribers, connects through one shared path, `ipc::link::Reader::connect`. It never starts a runtime, and refuses a peer running as another user, as `Connector` does. Before anything is sent, it reads the peer's process ID from the socket's credentials and checks it with `Program::of`, so no caller can greet an unchecked runtime.
  - If the peer was replaced, `connect` returns `Peer::Replaced` and nothing is sent; the caller reads the cache and names the older runtime in `Sources`, and the next command that ensures a runtime replaces it, as today. On `Unknown`, `connect` returns a reader on Windows, where nothing replaces a running `tj`, and elsewhere `Peer::Unchecked`, which the caller names in `Sources`. Otherwise it returns `Peer::Reader`, the only value with `want`. That keeps a runtime from before step 1 from treating any reader as a session and retiring without a successor, against core step 2f. An install between the check and the greeting can still do it; that window is milliseconds, happens once, and is accepted.
  - Otherwise `Reader::want` sends a new first frame, `reader_hello`, then `status_wanted`. A runtime built with step 1 counts the reader for the fetch but not as a session: the reader doesn't start a round at once or make the runtime retire. A runtime from before step 1 can't decode `reader_hello`, so it closes the connection without welcoming a session, sending `Poll` or restarting its idle grace; the reader reads the cache and names the older runtime. Connecting and wanting share one 500-millisecond deadline, so a runtime that accepts the connection but never answers can't hold `tj status` past it; the reader then reads the cache and names the runtime as not answering.
  - `reader_hello`, `status_wanted` and the stream's frames are new frames that no session sends or receives. Step 1 rewords the rule in `ipc.rs` to say a frame of that kind doesn't raise `PROTOCOL`: an older runtime closes the connection on it, and the reader goes on without it.
- **The lifecycle's repository rule** applies to every match: GitHub's repository ID, renames, and the head repository.
- **Later.** Step 3 moves these facts into the lifecycle's records in the store, and the cache file goes.

### 5.4 The event stream

The stream comes after the one-shot form, on the runtime of [step 2f](../core.md#step-2f-tokio-and-the-runtime):

- **Subscribing.** A subscriber connects through `Reader::connect`, as [the runtime's GitHub fetch](#53-the-runtimes-github-fetch) says, sends `reader_hello`, then `subscribe_status { under }`.
- **No protocol bump.** No session sends or receives these frames, so under the rule as step 1 rewords it, the protocol number isn't raised. An older runtime closes the connection on `subscribe_status`. A subscriber treats that close, a dropped connection or `retiring` the same way: it reconnects after 1, 2, 4 and up to 30 seconds, and calls `gather` itself every 2 seconds meanwhile.
- **What it receives.** The runtime answers with `status { overview }`, the whole model as `--json` prints it. After that it sends:
  - `status_changed { session }` for each session whose fields changed;
  - `status_removed { id }` for one that left the scope;
  - `sources { … }` when a source's health changes.
- **The runtime's side.** It runs `gather` every 2 seconds on tokio's blocking pool, one at a time, skipping a tick while one runs, and filters each subscriber's scope from the result.

---

## 6. Rust design

| Question | Answer |
| --- | --- |
| Crates | The `tj` crate at the repository's root. One new crate, `pulldown-cmark`. |
| Modules | `domain::status`: the model, its state, needs and order. `domain::status::ports`: the ports. `domain::status::service`: `gather`. Adapters, each named for what it adapts: `sqlite::status` reads current launches, links and waits, read-only; `history::claude`, existing, reads a recorded Claude process's status file; `history::codex` returns Unknown for activity and reads its rollout file's last change; `github::fetch`, the poller's round and its cache file. `processes::Program`, the program-replacement check shared with the runtime. `cli::status` is the command, with `cli::status::json` owning its wire types; it sends `status_wanted` through `ipc::link`'s reader connection before calling `gather`. |
| Visibility | `domain::status` and its service are `pub`, for `cli::status` and `cli::dashboard`. Fields are private with getters. Wire and row types are private to their adapter. |
| Domain types | `status::Overview` holds `read_at`, `sources`, `sessions` and `hidden`, the count of sessions the default list left out. `status::Session` holds `launch: TypedUuid<Launch>`, `session: Option<session::Handle>`, `client: Client`, `title: Title`, `project: Project`, `place: Option<Place>`, `liveness: Liveness`, `activity: Activity`, `ending: Option<EndReason>`, `moved_at: DateTime<Utc>`, `items: Vec<tracker::Reference>`, `pulls: Vec<Pull>`, and, once the lifecycle builds it, its work. `state()` returns `status::State`, the table in 3.1. `Place` is where the tab is, a Kitty socket and a `WindowId`, a positive integer checked when parsed; it isn't the lifecycle's `session::Tab`, which says how a tab ended. `Liveness` is `Running`, `Gone` or `Unknown`. `Activity` is `Busy`, `Waiting { since, reason: Option<Prompt> }`, `Idle` or `Unknown`; `Prompt` is `Permission` or `Question`. `Pull` holds a `forge::PullRef`, `matched: Recorded` or `ByBranch`, and `read: Read`, which is `NotRead { reason }` or `Read(Facts)`. `Facts` holds `fetched_at`, the answer's time, `forge::State`, `draft`, `Checks`, `review: Option<review::Verdict>` with `verified`, and `asks: Asks`. `Asks` is `NoneAsked` or `Open { decisions, design_changes, since }`. `Project` is a `forge::Repository` or a folder. No domain type derives serde. |
| Entities, aggregates, state | None new: the model is a read-only view, built whole by `gather` and never changed after. `status::State` is derived, with no transitions. Launches and sessions stay the store's entities. |
| Names | Types are named for what they are in their module: `status::Session`, `status::Pull`, `status::Place`, `processes::Program`, `processes::Replacement`, `ipc::link::Reader`. No category word. |
| Wire and row types | `sqlite::status`'s row types convert to domain types in the adapter, each through a fallible constructor; `github::fetch`'s GraphQL response and cache file types are serde structs private to it, converted at its edge; `cli::status::json` converts the model to its wire types. |
| Values | `WindowId::new` refuses zero with `WindowIdError::NotPositive`; `Title` and `tracker::Reference` keep their existing constructors. |
| Wiring | `cli::status` reads the clock, the state and cache folders and the arguments, builds `sqlite::status`, the activity readers, `github::fetch`'s cache reader, the `git` remote reader and `processes`, and passes them to `gather`. The runtime builds the fetch's GitHub client and passes it to the poller. |
| Behaviour | `Session::state()`, `needs()` and the order are methods on the model, since they read only its fields. `gather` is a free function, since it joins several ports. |
| Events | None in the domain: `tj status` reads and changes nothing. The stream's frames are a published contract in `ipc::wire`. |
| Ports | `Launches` (the store), `Activities` (one per client), `Transcripts` (one per client: the last change time of a session's transcript, Claude's project log or Codex's rollout file), `Fetched` (the cache file), `Repositories` (each folder's `origin` remote, read with `git -C <folder> config --get remote.origin.url`, which resolves a worktree's common config as the branch's other Git reads do, with `worktree::REPOSITORY_VARIABLES` removed from its environment as they are; one read per distinct folder, run together under one 1-second limit, after which any `git` still running is killed and reaped, and a folder that misses it shows as a folder), and the existing `Processes`. Telling the runtime a reader wants status isn't a port of `gather`, which also runs inside the runtime: `cli::status` and the dashboard do it. Each stands for an external boundary and has a fake in tests. Callers read the clock once and pass it in. |
| Storage | `gather` never calls `Store::open`, which resets a store from an older baseline. It uses a new `ReadOnlyStore::open`, which takes the store's shared lock as `Store::open` does, so no reset runs during a read, and opens `store.sqlite3` in SQLite's `mode=ro`. It then checks `baseline::Fit`. `Current` reads. `Behind`, `Older` and `Newer` give `OtherVersion { found }`, reported in `Sources` with how it is fixed: "the next session start migrates it" for `Behind`. The file is left untouched. No store yet gives `Ok(None)`. A held exclusive lock gives `Busy`. `ReadOnlyStore` has only reads, so a write can't compile. `tj status` adds no tables or columns. The launch's Kitty socket, Claude folder and Claude process are recorded by the Rust launchers in the store's baseline before the switch, if [D6](#8-for-tommy-to-decide) says so, so landing `tj status` after the switch changes no baseline and resets nothing. With [D6](#8-for-tommy-to-decide)'s forward-migration option, they come by forward migration once the store is forward-only. |
| Errors | `gather` doesn't fail: each port's error goes into `Sources`. `LaunchesError` is `Store(ReadOnlyOpenError)` or `Query`. `FetchedError` is `Unreadable`, `Corrupt` or `OtherFormat { found }`, and a missing file is `Ok(None)`. `FetchError`, in the runtime, is `SignedOut`, `RateLimited { until }`, `Timeout` or `Failed`. `ActivityError` and `RepositoriesError` wrap their cause. `ReaderConnectError`, from `Reader::connect`, is `Refused`, `TimedOut` or `OtherUser`. `WantError`, from `Reader::want`, is `Closed`, `OtherProtocol`, `Retiring` or `TimedOut`. A replaced or unchecked runtime isn't an error but a `Peer` answer, which the caller names in `Sources`; `tj status` names it in `Sources` and carries on. |
| Panics | None beyond the crate's lint policy |
| Crate choice | For the description's Markdown, compared on crates.io on 4 Dec 2026: `pulldown-cmark` 0.13.6 (30 Oct 2026, 2,269 direct dependents), `comrak` 1.3.0 (3 Dec 2026, 352) and `markdown` 1.0.0 (Apr 2025, 245). `pulldown-cmark` is the most used, is maintained, and has tables and task lists. The screen's crate is [#322](https://github.com/tjentic/tjentic/pull/322)'s. |
| Toolchain | No change. The `python` plugin's checklist doesn't apply: there is no Python. |

### 6.1 Tests

| Acceptance line | Test | Tier |
| --- | --- | --- |
| Lists each once | A session reopened in a new launch appears once, with the new launch's place. A detached launch doesn't appear, unless the resume that detached it ended `not-started`, when the detached launch is the session's tab, and an unbound launch does, with its launch id as title, its launch's item, and its start as last moved. A session linked to two items shows both, with both items' pull requests. | Integration, real SQLite |
| Narrowing and lookup | `--under` covers a repository's worktree outside the folder. A title two sessions share lists both. An ended session named by id is shown. An unknown id exits 1. | Integration |
| Claude waiting | The recorded Claude process's file with `status: waiting` and `waitingFor: permission prompt` gives Waiting since `statusUpdatedAt`, for a permission prompt, also after its `sessionId` changes. A recorded id now held by a process with another start time is ignored. | Unit, `history::claude` |
| Codex | Unknown while its work isn't recorded finished; Finished, with activity unknown, once it is | Unit, `domain::status` |
| Stopped and ended | A `not-started` launch isn't listed. A `closed` launch is listed for 7 days. A Codex session used yesterday, launched 8 days ago, stays listed. A launch with no ending and a gone launcher gives Stopped, `lost`. A closed-tab ending gives Ended. `closed` gives Ended, "how it ended is unknown". A process-table error gives Unknown. A session stopped 8 days is hidden and counted, unless it needs Tommy. | Unit |
| Order | Needs first, longest wait first; then Running, Idle, Unknown, Stopped, Finished | Unit |
| Review counts | Every result's description, after `fit`, parses back to its counts. An unreadable one gives counts unknown, and every result is unverified. | Unit, `github::pull` |
| Asks | Each heading form counts its unticked items, list or table. `## Needs a rebase` and `## Needs testing` don't count, and neither does a heading in a code block. Ticking, removing the section, or the pull request merging clears it. No section gives "nothing asked". | Unit |
| Branch rule | `design/318-tj-status` matches #318. `fix/310-names` doesn't match #31. A fork's branch doesn't match. A branch-matched pull request that merges stays with its session, its asks cleared, for 30 days, then is dropped. A page past the first 100 open pull requests still matches. Its need shows once. | Unit |
| Same data | A fixed model's text and JSON name the same sessions and fields, every URL full; the JSON matches a checked file | Unit, `cli::status` |
| Twenty sessions | With 20 sessions across 5 repositories, `tj status` answers in under 2 seconds ([R8](requirements.md#2-requirements)) | Integration, real store and processes |
| Older runtime | A runtime from before step 1 closes on `reader_hello` without polling; a replaced runtime sends `retiring` to its subscribers | Integration |
| Attribution | After a handoff, a recorded pull request and its need show on the new owner. A merged pull request stays with its session for 30 days. | Integration, fake `gh` |
| Reader deadline | A runtime that accepts the connection and never answers leaves `tj status` answering from the cache within 2 seconds | Integration |
| Hidden needs | A session hidden after 7 days whose pull request gains a decision is listed again after the next round. A pull request with no cached answer shows "not read". | Integration, fake `gh` |
| Never starts or fetches | With no runtime, `tj status` starts none, runs no `gh`, leaves no process behind, answers from the cache with its age, and leaves the store and the state folder unchanged | Integration, real processes |
| One fetch, fast answer | Ten readers in a minute cause one status request per repository. `Want` shortens a 120-second sleep without resetting the back-off, and the cap lapses 10 minutes after the last reader. A repository that always misses the round's deadline doesn't keep the others from refreshing. The want holds the runtime after the reader disconnects. A reader doesn't greet a runtime whose program was replaced, and names it (Linux only, as core step 2f's replacement tests are Unix only). On Linux, `Program::of` gives `Same` for this process and `Unknown` for an exited process ID, and `Program::of_self` sees a copy renamed into place; these tests are Linux only, as Windows can't rename over a running program. A replaced runtime stops counting readers' want and exits once no session or wait holds it. A reader doesn't make a runtime built with step 1 retire, or wake its poller. A failing repository is asked at most once a minute. A round that takes 20 seconds doesn't delay any reader past 2 seconds. A rate-limited answer names the source and when it last succeeded, and the last pull requests stay. A scratch state folder gets its own cache file. | Integration, fake `gh` |
| Cache format | A cache of another format version gives no pull requests and names its version; the runtime replaces it with its own. | Unit, `github::fetch` |
| Read-only store | A store of another baseline, and a behind one, are left byte for byte unchanged and named in `Sources`. No store gives no sessions and no failure. | Integration, real SQLite |
| Installed | The installed `tj status --json`, with a Claude tab at a permission prompt, shows it waiting, with its tab's title, against real `gh` | Native, recorded in the pull request |

Later steps' acceptance cases:

| Step | Acceptance line | Test | Tier |
| --- | --- | --- | --- |
| 2 | A subscriber receives a session's change without asking again ([R7](requirements.md#2-requirements)) | A subscriber gets `status`, then `status_changed` within 2 seconds of a session's state changing, and `status_removed` when one leaves its scope | Integration, real runtime |
| 2 | An older runtime | A subscriber to a runtime that closes on `subscribe_status` falls back to `gather` every 2 seconds and reconnects | Integration |
| 3 | The lifecycle's records | A recorded pull-request link replaces the branch-name match; a lifecycle ending gives its state | Unit, with the lifecycle's records |
| 4 | Codex waiting | A pending `requestApproval` on a resumed thread gives Waiting, with its time | Integration, fake app-server |

---

## 7. What could go wrong

| Failure | What happens |
| --- | --- |
| Claude changes its session file | An unreadable file gives Unknown and names the source. Nothing shows as running or idle unless TJ read it. |
| A reused PID after a reboot | Launchers and Claude are matched by start time too, so a new process doesn't match |
| GitHub is slow, signed out, rate-limited or offline | Readers answer from the cache at once, and the source names the failure and the last success. The fetch stops above the reserve. |
| No runtime is running | `tj status` starts none, shows the cache's last answers with their age, and says no runtime is fetching |
| A development build | It opens the store read-only, refuses another baseline, and starts no runtime, so it never resets the live store |
| An agent sets a `review` status by hand | It shows as unverified until review gate step 5 |
| An agent rewrites a description | Its asks are counted as the description now stands. #406 ends this. |
| A cache format change, or a lost cache | The cache isn't TJ's record of anything: every pull request is read again from GitHub, except merged ones only the cache remembered and the time asks were first seen, which restart. Accepted, since the lifecycle's records replace the cache in step 3. |
| No runtime runs for a while | Pull requests and asks changed meanwhile are seen at the next round; a pull request that opened and merged unseen, found only by branch name, is missed until the lifecycle's records |
| A source fails partway | Each source fails alone into `Sources`; a round's failed repository keeps its last answer, and a re-run repeats only reads |
| Alerting | `tj status` alerts no one; a stalled session's alert is [#309](https://github.com/tjentic/tjentic/issues/309)'s |
| Readers TJ doesn't know | `--json` carries `schema`, and a reader of another protocol is refused, so a script sees a change rather than wrong data |
| What it depends on | Stages 5a and 5b record the launch details ([D6](#8-for-tommy-to-decide)); `gh` signed in where the runtime runs |
| An agent reads every project | The model names only what TJ launched for this user, which any of that user's processes can already read. [D3](#8-for-tommy-to-decide) asks about it. |

### 7.1 Running it

- **Pull requests** need `gh` signed in where the runtime runs.
- **Rolling back** is a revert: the cache file is left unused, and the store is untouched. If [D6](#8-for-tommy-to-decide) takes its forward-migration option, the launch details arrive as a forward migration, and a rollback reverts the code and keeps the migration.

---

## 8. For Tommy to decide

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

## 9. Steps

| Step | What | State |
| --- | --- | --- |
| 1 | The model, `tj status` and `--json`, the read-only store, the poller's GitHub round and its cache, the review parser, the heading count, `docs/sessions/`, and the plan's gaps. It depends on Rust-only stages 1, 3, 5a and 5b, with the launch details [D6](#8-for-tommy-to-decide) names, and lands as [D1](#8-for-tommy-to-decide) decides. Acceptance: [the tests](#61-tests) apart from the stream. | Waiting for acceptance |
| 2 | The event stream ([the event stream](#54-the-event-stream)), with its tests | Not started |
| 3 | The lifecycle's records: its endings, its pull-request links in place of the branch rule, its GitHub facts in place of the cache file, finished work, and its sections, as its parts build them | Not started; follows the lifecycle |
| 4 | Codex waiting, with core step 3's app-server connection | Not started |

This design was checked against `rust-only`'s code and live data on 5 Dec 2026. It wasn't checked on Windows, and its Claude facts hold for Claude 2.1.336.

---

<details>
<summary>Change log</summary>

Each line is a change to the approach; review passes are listed in the pull request.

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed: a read-only status model shared with `tj dashboard`, with Claude's waiting read from its session files and Codex's recorded as a gap |
| 4 Dec 2026 | The store is opened read-only and never rebuilt; a blocked review isn't a need for Tommy |
| 4 Dec 2026 | A session's pull requests come from its records and the item's branch names, not cross-references or the folder's branch; review counts are parsed per result and unverified until review gate step 5 |
| 4 Dec 2026 | "Recoverable" removed at Tommy's word: a listed session is stored, so it can always be reopened |
| 4 Dec 2026 | "Finished" and "stopped" follow the session lifecycle's facts ([#151](https://github.com/tjentic/tjentic/pull/328#issuecomment-7425528151)) |
| 5 Dec 2026 | Built in the Rust `tj`, following the accepted Rust-only design, with no Python hand-over |
| 5 Dec 2026 | Anchored on the lifecycle design rather than its closed pull requests; GitHub reads move from `tj status` to the runtime's poller and a cache file; tabs and Claude come from the launch's records, not `/proc` |
| 5 Dec 2026 | Asking Tommy moves to [#406](https://github.com/tjentic/tjentic/issues/406); `tj status` counts today's headings until then, never starts a runtime, and never greets one whose program was replaced |
| 5 Dec 2026 | The launch details are recorded before the switch, so nothing resets the live store ([D6](#8-for-tommy-to-decide)) |
| 5 Dec 2026 | A session can have several items; an unread pull request is shown as not read; the runtime fetches for hidden sessions too, so their needs surface; branch names are matched against all open pull requests |
| 5 Dec 2026 | A reader opens with a frame an older runtime refuses; a replaced runtime closes its subscribers; recorded pull requests follow their item's owner, and the cache keeps matched pull requests 30 days after they close; a session's tab is its latest started launch even if detached |
| 5 Dec 2026 | Status requests run in every round, not only while wanted; cached pull requests are asked for by number until 30 days after they close; the fetch's scope is sessions that moved in 30 days; unbound launches are listed only while their launcher runs |

</details>
