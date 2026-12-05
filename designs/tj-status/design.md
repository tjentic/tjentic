# Design: `tj status`

| Fact | Value |
| --- | --- |
| Status | Proposed, 5 Dec 2026 |
| Requirements | [Requirements](requirements.md) |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318) |
| Follows | The [Rust-only design](../rust-only/design.md), accepted 4 Dec 2026: `tj status` is one of the items whose build follows its stages, in the Rust `tj`. [Core](../core.md) for the runtime and its socket. |
| Agrees with | The [session lifecycle design](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/design.md), proposed again on 4 Dec 2026 for Tommy's acceptance. It builds after the Rust-only switch, leaves `tj status`'s command and output to #318, and says `tj status` never fetches and never writes. This design follows its tab endings, its rule for which pull requests are a session's, and its rules for watching GitHub, so that its parts later add records to this command rather than a second one. |
| Shares | The model with `tj dashboard` ([#319](https://github.com/tjentic/tjentic/issues/319), [its design](https://github.com/tjentic/tjentic/pull/322)). #318 builds the model, `tj status` and the stream; #319 builds the screen on them. |
| Code read | `rust-only` at `7655285`; the lifecycle design at `214c005`; Claude 2.1.336's session files and the live process table, read only; GitHub's GraphQL timings for tjentic/tjentic, 5 Dec 2026 |

### In 30 seconds

- `tj status` lists every session TJ launched, in every project: its state, what it needs from Tommy and since when, its pull requests and when it last moved. `--json` prints the same. One function, `gather`, builds the model, and `tj dashboard` calls it too.
- `tj status` only reads: TJ's store, the clients' own status, and what TJ's runtime last fetched from GitHub. It never fetches or writes, so it answers in under 2 seconds whatever GitHub does.
- Claude reports a waiting prompt in a status file TJ reads. Codex reports nothing until [core step 3](../core.md#63-step-3-codex-driver-and-relay), so it shows "unknown", and the plan records the gap.
- Agents ask Tommy for decisions through a TJ tool. TJ records each ask and posts it as a comment he ticks off on GitHub, so a need clears when he answers.
- Later, the runtime streams each change to subscribers over its socket.

---

## 1. Where each field comes from

| Field | Source | Notes |
| --- | --- | --- |
| Which sessions | TJ's store, all projects: for each session, its last started launch, which is its tab by the lifecycle's rule; and each launch whose session hasn't bound yet. A launch another launch took over (`Detached`) isn't listed. | Only what TJ launched is listed, so a plain `claude` tab isn't. The Rust store starts empty at the switch, so sessions started before it aren't listed until `tj recover` reopens them. |
| Its tab | The launch's recorded terminal: its kind, Kitty's socket and the window id, keyed by socket and window together, since window ids repeat across Kitty instances | The launch records these. `launches.terminal_kind` and `terminal_id` already exist; the socket is new. If [Rust-only stage 5a](../rust-only/design.md#6-delivery) doesn't record it, step 1 adds it (section 5). |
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
| Source health | Each source's last success and its last error, the runtime's GitHub fetch included | R9 |

---

## 2. State and what needs Tommy

### 2.1 States

Two things are read separately: whether the launch's launcher is still running, and what the client reports. The state is the first row that holds:

| State | When |
| --- | --- |
| Ended | The launch has an ending the lifecycle counts as a closed tab (its [tab endings](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/tabs-and-work.md#11-the-tab)) |
| Stopped | The launch has an ending the lifecycle counts as stopped while open; or it has no ending and its launcher isn't running, which the lifecycle calls `lost`; or its ending is one TJ doesn't know, shown as "ending unknown". The model's `ending` field carries the lifecycle's own word. |
| Waiting | The client reports a permission prompt or a question |
| Running | The client reports it is busy, or running a command |
| Finished | The lifecycle records the session's work finished, and the client isn't known to be busy or waiting. A Codex session can be finished, with its activity shown as unknown beside it. Until the lifecycle records work, no session is finished. |
| Unknown | The client reports nothing TJ can read, or TJ can't read the process table |
| Idle | The client reports its turn is over |

- **Liveness** is the launcher's PID and start time through `session::Wrapper::is_running`, or the lifecycle's own check once it is built.
- **An unknown process table** gives Unknown, never Stopped, as the `Processes` port says.
- **Ended and stopped sessions in the default list.** Ended sessions show only with `--all`. A stopped session shows until it is reopened, until its work is recorded finished, or for 7 days after it last moved; after that only `--all` shows it, and the list says how many it hid. `tj recover` still reaches them.

### 2.2 Waiting, per client

| Client | How TJ knows | Gap |
| --- | --- | --- |
| Claude | `history::claude::Profile::running` finds the running Claude process for the session in the launch's recorded Claude folder. Claude writes `sessions/<pid>.json` for it. `status` is `busy`, `shell`, `waiting` or `idle`; `statusUpdatedAt` gives "waiting since"; `waitingFor` gives the reason, `permission prompt` or `input needed`, and any other value reads as "waiting, reason unknown". `Profile::running` checks the process's start time, so a killed Claude's last `waiting` never shows. TJ reads the file and never writes or hooks it. | The file is Claude's own and undocumented, so a release can change it; an unreadable file gives Unknown. The plan records the gap, and TJ's Claude driver, which sees each prompt itself ([core step 6](../core.md#66-step-6-claude-driver-headless)), ends it. |
| Codex | Nothing: the Codex screen reports no activity TJ can read | Unknown, and the plan records the gap. In [core step 3](../core.md#63-step-3-codex-driver-and-relay), TJ's runtime connects to the app-server for each thread. A connection that resumes a thread receives its pending `requestApproval` ([core 3.8](../core.md#38-permission-prompts-in-subagents)), which gives Waiting and its time. |

### 2.3 What needs Tommy

Only what he must do himself, as R5 says:

1. **The client is waiting.** For example: "permission prompt, waiting 14h".
2. **A pull request has decisions he hasn't answered.** For example: "decide 2 points on https://github.com/tjentic/tjentic/pull/328".
3. **A ready pull request has design changes he hasn't accepted.** For example: "accept 3 design changes on https://github.com/tjentic/tjentic/pull/285".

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

- **`review::Verdict`** is that type, in the review domain. Its parser lives beside `Display for Report` and reads the pending and abandoned descriptions `github::pull` writes too. A test writes every result, cuts it with the same `fit` to GitHub's 140 characters, and parses it back.
- **A description it can't read** gives that result with its counts unknown, never zero.
- **Unverified until review gate step 5.** An agent's shell holds the same `gh` login, so it could set a `review` status by hand. Until [review gate](../review-gate/design.md) step 5 moves the result to a check run from TJ's GitHub App, every result is marked unverified. From then, TJ reads only that App's check run, by its app ID. The plan records the gap.

### 3.2 Asking Tommy

- **The tool.** `ask_tommy` in `tj mcp`, the MCP server that Rust-only stage 5c builds with `rmcp`, takes a pull request and a list of asks, each a decision or a design change with its text.
- **TJ's record.** TJ records each ask in its store first: the pull request, the kind, the text, when it was asked and the asking session. This record is what counts.
- **The comment.** TJ then posts the open asks as one comment of its own on the pull request, a task list between `<!-- tj:asks -->` markers, and records the comment's id. Tommy ticks an item on GitHub to answer it.
- **Later calls merge.** An ask whose text is already recorded keeps its tick. A new one is added. Asks are never removed by a call. TJ reads the comment just before it writes, so a tick Tommy made a moment earlier is kept.
- **Reading the answers.** The runtime's fetch (section 4.3) reads the comment by its id. An ask is answered when its item is ticked.
  - If the comment was deleted or its items edited away, the recorded asks stay open, and the need says "asks comment removed".
  - Agents rewrite pull request descriptions routinely, but not TJ's comment, so nothing an agent does to the description loses an ask.
- **Errors.** `AskError` is `NotFound` (no such pull request), `TooLong` (over GitHub's 65,536 characters), `Conflict` (the comment changed during the write, retried once), `SignedOut` or `Failed` with `gh`'s cause.
- **Why a tool and not a heading.** It works in every repository, whatever standards it selects, and no agent has to type a heading right (D5).

### 3.3 Pull requests that ask by heading

As a stopgap while agents still write these sections by hand, TJ also counts the sections open pull requests use today:

- **Which headings.** One constant holds exact heading forms, where `<name>` is any single word: `For <name> to decide` (#322, #328), `Needs <name>` (#151), `Asked of <name>` (#278), and headings beginning `Design changes` (#285, #151).
- **What counts.** TJ parses the description with `pulldown-cmark`, with tables and task lists on, so a heading in a code block isn't one. It counts the section's unticked task items, or, if it isn't a task list, its top-level list items and table rows. The count clears when the items are ticked or the section is removed. From core step 3, Tommy's approval through TJ's App at the head also clears it.
- **No asks and no section** means "nothing asked", which differs from zero, and isn't a need.
- **Retiring it.** The plan records the stopgap as a gap. It is removed once agents ask through `ask_tommy`.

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
- **It never fetches and never writes**, as the lifecycle requires. It is a command of the Rust `tj`, on Rust-only stage 3's command module. It starts no session, so it doesn't update a build that is behind first.

### 4.2 `--json`

One object:

- `schema: 1` and `read_at`;
- `sources`: one `{name, ok_at, error}` each;
- `sessions`: each with R2's fields, and `pulls`, each with R3's.

Every time is RFC 3339 UTC, and every item and pull request is a full URL. States, stages and results are lower-case words. Adding a field doesn't raise `schema`; changing or removing one does. The lifecycle's records and core steps 3 and 4's "behind" fields are added this way.

### 4.3 The runtime's GitHub fetch

`tj status` never fetches, so TJ's runtime does. Its fetch follows the lifecycle's [rules for watching GitHub](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/tabs-and-work.md#3-watching-for-it), so that the lifecycle's look later extends the same request rather than adding a second poller:

- **What it asks.** One GraphQL request per repository, for every listed session's and item's pull requests and every recorded asks comment.
- **The budget.** It spends from one budget across all repositories, and stops above a reserve of 1,000 points until GitHub's reset time.
- **The cadence.** It refreshes each repository at most once a minute, while a reader has asked in the last 10 minutes or a subscriber is connected.
- **One run at a time.** Each refresh runs to completion within 60 seconds. On 5 Dec 2026 this repository's request took 1.3 to 11.8 seconds, and twice over 30.
- **Where it writes.** The answers go to `status-github.json` in TJ's cache folder, written atomically with `atomic-write-file`. They hold each repository's answer, its time, and its last error, signed-out and rate-limited included. An answer with GraphQL errors and no data counts as a failure.
- **How a reader asks.** `tj status` sends `status_wanted` to the runtime, through `ensure`, as sessions reach it. It doesn't wait for the fetch. It reads the cache and names its age. With no runtime, it shows the cache's last answers and names the source.
- **The lifecycle's repository rule** applies to every match: GitHub's repository ID, renames, and the head repository.

### 4.4 The event stream

The stream comes after the one-shot form, on the runtime of [step 2f](../core.md#step-2f-tokio-and-the-runtime):

- **Subscribing.** A subscriber sends `hello`, then `subscribe_status { under }`.
- **No protocol bump.** No session sends or receives these frames, so they are compatible under core's rule and the protocol number isn't raised. An older runtime closes the connection on `subscribe_status`. A subscriber treats that close, a dropped connection or `retiring` the same way: it reconnects after 1, 2, 4 and up to 30 seconds, and calls `gather` itself every 2 seconds meanwhile.
- **What it receives.** The runtime answers with `status { overview }`, the whole model as `--json` prints it. After that it sends:
  - `status_changed { session }` for each session whose fields changed;
  - `status_removed { id }` for one that left the scope;
  - `sources { … }` when a source's health changes.
- **The runtime's side.**
  - A subscriber counts as presence, so the runtime doesn't exit while one is connected.
  - The runtime runs `gather` every 2 seconds on tokio's blocking pool, one at a time, skipping a tick while one runs, and filters each subscriber's scope from the result.

---

## 5. Rust design

| Question | Answer |
| --- | --- |
| Crates | The `tj` crate at the repository's root. One new crate, `pulldown-cmark`. |
| Modules | `domain::status`: the model, its state, needs and order. `domain::status::ports`: the ports. `domain::status::service`: `gather`. `domain::asks`, with its ports and service: recording and merging asks. Adapters, each named for what it adapts: `sqlite::status` reads current launches, links, waits and asks, read-only; `sqlite::asks` records asks; `history::claude`, existing, reads activity; `history::codex` returns Unknown; `github::fetch`, the runtime's GitHub fetch and its cache file; `github::asks`, the asks comment. `cli::status` is the command, with `cli::status::json` owning its wire types. `mcp` gains `ask_tommy`. |
| Visibility | `domain::status`, `domain::asks` and their services are `pub`, for `cli::status`, `cli::dashboard` and `mcp`. Fields are private with getters. Wire and row types are private to their adapter. |
| Domain types | `status::Overview` holds `read_at`, `sources` and `sessions`. `status::Session` holds `launch: TypedUuid<Launch>`, `session: Option<session::Handle>`, `client: Client`, `title: Title`, `project: Project`, `tab: Option<Tab>`, `liveness: Liveness`, `activity: Activity`, `ending: Option<EndReason>`, `moved_at: DateTime<Utc>`, `item: Option<tracker::Reference>`, `pulls: Vec<Pull>`, and, once the lifecycle builds it, its work. `state()` returns `status::State`, the table in 2.1. `Liveness` is `Running`, `Gone` or `Unknown`. `Activity` is `Busy`, `Waiting { since, reason: Option<Prompt> }`, `Idle` or `Unknown`; `Prompt` is `Permission` or `Question`. `Tab` is a Kitty socket and a `WindowId`, a positive integer checked when parsed. `Pull` holds a `forge::PullRef`, `forge::State`, `draft`, `Checks`, `review: Option<review::Verdict>` with `verified`, `asks: Asks` and `matched: Recorded` or `ByBranch`. `Asks` is `NoneAsked` or `Open { decisions, design_changes, comment_removed }`. `Project` is a `forge::Repository` or a folder. `asks::Ask` holds its pull request, `Kind` (`Decision` or `DesignChange`), text, time and asking session. No domain type derives serde. |
| Behaviour | `Session::state()`, `needs()` and the order are methods on the model, since they read only its fields. `gather` and `asks::service::ask` are free functions, since each joins several ports. |
| Events | None in the domain: `tj status` reads and changes nothing, and an ask is read back through the store. The stream's frames are a published contract in `ipc::wire`. |
| Ports | `Launches` and `AskRecords` (the store), `Activities` (one per client), `Fetched` (the cache file), `AsksComment` (GitHub), `Repositories` (`git` remotes), and the existing `Processes`. Each stands for an external boundary and has a fake in tests. Callers read the clock once and pass it in. |
| Storage | `gather` never calls `Store::open`, which resets a store from an older baseline. It uses a new `ReadOnlyStore::open`, which takes the store's shared lock as `Store::open` does, so no reset runs during a read, and opens `store.sqlite3` in SQLite's `mode=ro`. It then checks `baseline::Fit`. `Current` reads. `Behind`, meaning migrations to apply, asks the runtime, which opens the store normally and migrates it forward, then reads once more. `Older` or `Newer` gives `OtherVersion { found }` and leaves the file untouched. No store yet gives `Ok(None)`. A held exclusive lock gives `Busy`. `ReadOnlyStore` has only reads, so a write can't compile. Writes for asks go through `Store` in `sqlite::asks`, one transaction per call. Step 1's migration adds the `asks` table, and the launch's Kitty socket and Claude folder if Rust-only stage 5a hasn't, under the [store's rules while in development](../rust-only/design.md#28-the-store). |
| Errors | `gather` doesn't fail: each port's error goes into `Sources`. `LaunchesError` is `Store(ReadOnlyOpenError)` or `Query`. `FetchedError` is `Unreadable` or `Corrupt`, and a missing file is `Ok(None)`. `FetchError`, in the runtime, is `SignedOut`, `RateLimited { until }`, `Timeout` or `Failed`. `ActivityError` and `RepositoriesError` wrap their cause. `AskError` is in section 3.2. |
| Panics | None beyond the crate's lint policy |
| Crate choice | For the description's Markdown, compared on crates.io on 4 Dec 2026: `pulldown-cmark` 0.13.6 (30 Oct 2026, 2,269 direct dependents), `comrak` 1.3.0 (3 Dec 2026, 352) and `markdown` 1.0.0 (Apr 2025, 245). `pulldown-cmark` is the most used, is maintained, and has tables and task lists. The screen's crate is [#322](https://github.com/tjentic/tjentic/pull/322)'s. |
| Toolchain | No change |

### 5.1 Tests

| Acceptance line | Test | Tier |
| --- | --- | --- |
| Lists each once | A session reopened in a new launch appears once, with the new launch's tab. A detached launch doesn't appear, and an unbound launch does. | Integration, real SQLite |
| Narrowing and lookup | `--under` covers a repository's worktree outside the folder. A title two sessions share lists both. An unknown id exits 1. | Integration |
| Claude waiting | A running Claude's file with `status: waiting` and `waitingFor: permission prompt` gives Waiting since `statusUpdatedAt`, for a permission prompt. A file of a process with another start time is ignored. | Unit, `history::claude` |
| Codex | Unknown while its work isn't recorded finished; Finished, with activity unknown, once it is | Unit, `domain::status` |
| Stopped and ended | A launch with no ending and a gone launcher gives Stopped, `lost`. A closed-tab ending gives Ended, and an unknown ending gives Stopped, "ending unknown". A process-table error gives Unknown. A session stopped 8 days is hidden and counted. | Unit |
| Order | Needs first, longest wait first; then Running, Idle, Unknown, Stopped, Finished | Unit |
| Review counts | Every result's description, after `fit`, parses back to its counts. An unreadable one gives counts unknown, and every result is unverified. | Unit, `domain::review` |
| Asks | A call records and posts. A second call keeps a tick and adds a new ask. A tick answers an ask. A deleted comment leaves the asks open, marked removed. An oversized call is refused. | Integration, real SQLite, fake `gh` |
| Heading stopgap | Each heading form counts its unticked items, list or table. `## Needs a rebase` doesn't count, and neither does a heading in a code block. Ticking clears it. A section with no asks gives "nothing asked". | Unit |
| Branch rule | `design/318-tj-status` matches #318. `fix/310-names` doesn't match #31. A fork's branch doesn't match. A merged pull request still matches. Its need shows once. | Unit |
| Same data | A fixed model's text and JSON name the same sessions and fields, every URL full; the JSON matches a checked file | Unit, `cli::status` |
| One fetch, fast answer | Ten readers in a minute cause one fetch. A fetch that takes 20 seconds doesn't delay any reader past 2 seconds. A rate-limited answer names the source and when it last succeeded, and the last pull requests stay. | Integration, fake `gh` |
| Read-only store | A store of another baseline is left byte for byte unchanged and named in `Sources`. A behind store is migrated by the runtime, then read. No store gives no sessions and no failure. | Integration, real SQLite |
| Installed | The installed `tj status --json`, with a Claude tab at a permission prompt, shows it waiting, with its tab's title, against real `gh` | Native, recorded in the pull request |

The stream's tests come with its step.

---

## 6. What could go wrong

| Failure | What happens |
| --- | --- |
| Claude changes its session file | An unreadable file gives Unknown and names the source. Nothing shows as running or idle unless TJ read it. |
| A reused PID after a reboot | Launchers and Claude are matched by start time too, so a new process doesn't match |
| GitHub is slow, signed out, rate-limited or offline | Readers answer from the cache at once, and the source names the failure and the last success. The fetch stops above the reserve. |
| A development build | It opens the store read-only and refuses another baseline, so it never resets the live store |
| An agent sets a `review` status by hand | It shows as unverified until review gate step 5 |
| An agent rewrites a description | Asks live in TJ's store and TJ's own comment, so nothing is lost. A deleted comment leaves the asks open, marked removed. |
| Tommy ticks while TJ writes the comment | TJ reads the comment just before it writes and keeps every tick it finds. If the comment changed during the write, TJ retries once. |
| An agent reads every project | The model names only what TJ launched for this user, which any of that user's processes can already read. D3 asks about it. |

### 6.1 Running it

- **Pull requests** need `gh` signed in where the runtime runs.
- **Asking** posts comments on GitHub, which a revert doesn't take back. A revert stops new asks, and the comments stay as a record.
- **Rolling back** `tj status` is a revert. The cache file and the `asks` table are left unused, and the store's development rules reset the table with the next baseline.

---

## 7. For Tommy to decide

All five are undecided.

| # | Decision | Options, and what each gives up | Recommendation |
| --- | --- | --- | --- |
| D1 | When it is built | **After Rust-only's switch, into `main`,** as the lifecycle reads "items whose build follows these stages". That gives up having it before the switch. **Into `rust-only` once stages 1, 3, 5a, 5b and 5c have merged,** so it ships with the switch, which adds an item outside the stages to the branch. | After the switch, as the lifecycle does, so both build on the same ground. The dashboard runs from a branch build until then ([#322](https://github.com/tjentic/tjentic/pull/322)). |
| D2 | How TJ tells when Claude is waiting before its Claude driver exists | Read Claude's own `sessions/<pid>.json`, recording the gap. Or show Claude as Unknown until core step 6, which gives up seeing prompts at all until then. | Read it. It is the only way TJ can see a 14-hour prompt now. |
| D3 | Default scope | Every project for every caller. Or the caller's own project when an agent inside a session calls it, which adds a rule. | Every project. Tommy asked for every project, and the model names only what TJ launched. |
| D4 | The stream's transport | The runtime's socket. Or a WebSocket, a second transport. | The socket. No reader needs a WebSocket. |
| D5 | How agents ask Tommy | **`ask_tommy`,** with TJ's record and a comment he ticks off. **A heading in the optional `dev` standards,** which only works where it is selected and agents type it right. | `ask_tommy`, with today's headings counted until agents use it |

---

## 8. Steps

| Step | What | State |
| --- | --- | --- |
| 1 | The model, `tj status` and `--json`, the read-only store, the runtime's GitHub fetch and cache, the review parser, `ask_tommy` and its record, the heading stopgap, `docs/sessions/`, and the plan's gaps. It depends on Rust-only stages 1, 3, 5a, 5b and 5c, and lands as D1 decides. Acceptance: section 5.1 apart from the stream. | Waiting for acceptance |
| 2 | The event stream (section 4.4), with its tests | Not started |
| 3 | The lifecycle's records: its endings, its pull-request links in place of the branch rule, finished work, and its sections, as its parts build them | Not started; follows the lifecycle |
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
| 4 Dec 2026 | From the second independent review: pull requests come from `watch_pull_request`, not the folder's branch; every section reads only; decisions found under today's headings, "no section" kept apart from zero; design changes counted; each session listed once, by its last launch; endings follow the lifecycle's; review results unverified until review gate step 5; the cache has a time budget and an OS lock. |
| 4 Dec 2026 | "Recoverable" removed at Tommy's word: a listed session is stored, so it can always be reopened, and the field said nothing. |
| 4 Dec 2026 | From the third independent review and the dashboard's live run: an item's pull requests are also found by branch name, since `pr_waits` was empty; `kitten @ ls` was too slow for every read; decisions go through a TJ tool. |
| 4 Dec 2026 | Reconciled with the session lifecycle ([#151](https://github.com/tjentic/tjentic/pull/328#issuecomment-7425528151)): "finished" is the lifecycle's, so a Codex session can be finished while its activity is unknown; a gone launcher's ending is the lifecycle's `lost`, shown as "stopped". |
| 5 Dec 2026 | Aligned with the accepted Rust-only design: built in the Rust `tj`, no Python hand-over, the tool in `tj mcp`, the read-only open checked against the store's baseline. |
| 5 Dec 2026 | From the fourth independent review: anchored on the lifecycle design, whose earlier pull requests closed unmerged, rather than on their code; `tj status` never fetches, and the runtime's GitHub fetch follows the lifecycle's watching rules, so slow GitHub never delays a reader; asks live in TJ's store and a comment TJ owns, which description rewrites can't lose, and clear when ticked; the launch records its tab and Claude folder, and `Profile::running` finds Claude, instead of reading `/proc`; the protocol rule is unchanged; a behind store is migrated by the runtime; the display order is separate from precedence; exit codes follow the other commands; D1 asks whether it is built before or after the switch. |

</details>
