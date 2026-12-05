# Design: `tj status`

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Requirements | [Requirements](requirements.md) |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318) |
| Follows | The [session lifecycle design](https://github.com/tjentic/tjentic/blob/c8ff16ff9c09d8975aaa4b724309fb3f81fd36f4/designs/session-lifecycle/design.md), accepted 3 Dec 2026. It already puts a `tj status` in core step 2i, covering finished sessions, kept worktrees and open items, with its rule that unknown is never finished. Its step 2i is in review in [#278](https://github.com/tjentic/tjentic/pull/278) and [#285](https://github.com/tjentic/tjentic/pull/285). This design adds the live sessions to that command, and takes "finished", endings and a session's own pull requests from it. It also follows the [Rust-only design](https://github.com/tjentic/tjentic/blob/7655285/designs/rust-only/design.md), accepted 4 Dec 2026, which lists `tj status` among the items whose build follows its stages: it is built in the Rust `tj`, with no Python. |
| Shares | The model with `tj dashboard` ([#319](https://github.com/tjentic/tjentic/issues/319), [its design](https://github.com/tjentic/tjentic/pull/322)), whose tab wrote a first draft of the model on 4 Dec 2026. Section 5 says what this design changes in it, and that tab has agreed. This tab builds the model, `tj status` and the stream; the #319 tab builds the screen on them (a decision for Tommy to check, listed on the pull request). |
| Code read | `main` at `f2ac792`; `rust-only` at `7655285`; #285 at `a45357e`; the lifecycle design at `c8ff16f`; the dashboard tab's draft; and, read only, the live store, Kitty's tabs, Claude 2.1.336's session files and the open pull requests' descriptions, 4 Dec 2026. The live store held no `session_links` and no `pr_waits` rows. |

### In 30 seconds

- `tj status` stays one command, and it only reads. A new **Sessions** section comes first: every session TJ launched, in every project, with its state, what it needs from Tommy, its own pull requests and when it last moved. The lifecycle's sections follow. `--json` prints the same data.
- One function, `domain::status::service::gather`, builds the model. `tj status` and `tj dashboard` both call it.
- Each session's state comes from its own client. Claude reports waiting in a status file TJ reads. Codex reports nothing until [core step 3](../core.md#63-step-3-codex-driver-and-relay), so it shows "unknown", and the plan records the gap.
- A pull request is shown for the session TJ recorded it for, or before step 2i for its item, by branch name. Decisions and design changes come from a block TJ's own tool writes, which Tommy ticks off. GitHub is read at most once a minute, whoever asks.
- Later, TJ's runtime streams each change to subscribers over its socket.

---

## 1. Where each field comes from

| Field | Source | Notes |
| --- | --- | --- |
| Which sessions | TJ's store, all projects: for each session, its last started launch, which is its tab by the lifecycle's rule; and each launch whose session hasn't bound yet. A launch another launch took over (`Detached`) isn't listed. | Only what TJ recorded is listed, so a plain `claude` tab isn't. On 4 Dec 2026, 6 of the 15 tabs running TJ's launcher were launched before version 7 replaced the store on 3 Dec, so they aren't listed; they go when closed, and the plan records the gap. |
| Its tab | The Kitty window id in the launcher's own environment (`KITTY_WINDOW_ID`, read from `/proc/<pid>/environ`), once the launcher is matched by PID and start time. No `kitten` call is needed. | Kitty is the only terminal TJ trusts ([lifecycle change log, 4 Dec 2026](https://github.com/tjentic/tjentic/blob/c8ff16ff9c09d8975aaa4b724309fb3f81fd36f4/designs/session-lifecycle/design.md#11-status-and-change-log)). `kitten @ ls` took 2.5 to 25 seconds on 4 Dec 2026, so it is used only for titles (next row). With no window id, as on Windows, the session shows without a tab. |
| Title | The launch's title in the store; else the Kitty tab's title from a shared titles cache, which `kitten @ ls` refreshes at most every 30 seconds under a lock; else the session's id | On 4 Dec 2026 no stored launch had a title, so today the tab's title shows |
| Project | The item's repository, when there is an item; else the GitHub repository the folder's remote names; else the folder, as `~/…` | |
| Item | The session's linked items in the store (`session_links`), as full URLs; else `<repo>#<n>` in the tab's title, matched to the project's repository and marked as taken from the title | On 4 Dec 2026 no session had a stored link |
| State, needs Tommy, since | Section 2 | |
| Last moved | The later of the client's last status change and the transcript's last change | Pull requests' events aren't counted: a bot or CI run would hide a stalled session from [#309](https://github.com/tjentic/tjentic/issues/309) |
| Its pull requests | From step 2i: the session's own pull requests that #285 records (`session_pulls`), whose repository IDs the cache's GraphQL resolves to names (`nodes(ids:)`). Before 2i: the pull request `watch_pull_request` recorded for the session's thread (`pr_waits`, one per item), and the item's pull requests found by branch name: a pull request of the item's repository whose head branch's last segment starts with the item's number followed by `-`, as `design/318-tj-status` does for #318. Those are the item's, not one session's, and are marked "by branch name". | Not cross-references, and not the folder's branch. On 4 Dec 2026 #318 and #319 each cross-referenced both #322 and #328, and all 9 stored launches shared one worktree. `pr_waits` held no rows, so without the branch-name rule no session would show a pull request before 2i. The rule relies on how branches are named, so the plan records it as a gap that 2i ends. |
| Draft, ready, merged, CI | One GraphQL request per repository for all listed sessions' and items' pull requests: state, draft, head, the head's check runs and statuses, each read by name, and the developer's latest review | `review` is never counted as CI |
| Review | Section 3 | |
| Decisions, design changes | Section 3 | |
| Azure Boards and plain-URL items | Shown with their URL and "not read", with no pull requests. Step 2l reads Azure state. | |
| Source health | Each source's last successful read and its last error | R9 |

---

## 2. State and what needs Tommy

### 2.1 States

The state is the first that holds:

| State | When |
| --- | --- |
| Ended | The launch's ending is one #285's `Ending::tab()` counts as a closed tab: `quit`, `tab-closed` or `finished`. Shown only with `--all`. |
| Stopped | The launch's ending is the lifecycle's `lost`, derived from its recorded process identity and never stored, as on `main` a launch with no ending whose launcher isn't running; or `Ending::tab()` counts its ending as stopped while open (`hangup`, `terminated`, `crashed`, and any ending of a cutover launch); or the ending is one TJ doesn't know, shown as "ending unknown". The model's `ending` field carries the lifecycle's own word, such as `lost`; "stopped" is the state that groups them. The default list hides a stopped session 7 days after it last moved and says how many it hid; `--all` shows them, and `tj recover` still reaches them. |
| Waiting | The client reports a permission prompt or a question |
| Running | The client reports it is busy, or running a command |
| Finished | The lifecycle records the session's work finished, from its facts, such as its pull request merging, and the client isn't known to be busy or waiting. A Codex session can be finished, with its activity shown as unknown beside it. Before step 2i, no session is finished. |
| Unknown | The client reports nothing TJ can read, and the work isn't recorded finished. Unknown work is never finished, as the lifecycle says. |
| Idle | The client reports its turn is over |

- **Liveness.** Before 2i, TJ checks the launcher with `session::Wrapper::is_running`, by PID and start time. From 2i, it uses the lifecycle's own check, by boot ID and start ticks, which a clock change can't move.
- **A process table TJ can't read** gives Unknown, never Stopped, as the `Processes` port says.
- **A gap before 2i.** A launcher may record `closed` for a client that was killed, the same as a quit, as the Python launcher does on `main`. Until 2i's endings tell the two apart, `closed` counts as Ended and that session isn't shown as stopped. The plan records the gap.

### 2.2 Waiting, per client

| Client | How TJ knows | Gap |
| --- | --- | --- |
| Claude | Claude writes `sessions/<pid>.json` in its settings folder for each interactive process. TJ finds the file by the Claude process that is the launcher's child, not by session id, which can change inside a tab. The file's fields: `status` is `busy`, `shell`, `waiting` or `idle`; `statusUpdatedAt` gives "waiting since"; `waitingFor` gives the reason, `permission prompt` or `input needed`, and any other value reads as "waiting, reason unknown". TJ trusts a file only when its `procStart`, in clock ticks since boot, equals the start ticks of that PID in `/proc/<pid>/stat`, so a killed Claude's last `waiting` never shows. TJ reads these files and never writes or hooks them. | The file is Claude's own and undocumented, so a release can change it; an unreadable file gives Unknown. TJ reads the settings folder `CLAUDE_CONFIG_DIR` names, else `~/.claude`, and the store doesn't record which folder a launch used, so a session under another folder shows Unknown. On Windows the file's format is unread, so Claude there is Unknown. The plan records each gap. TJ's Claude driver, which sees each prompt itself ([core step 6](../core.md#66-step-6-claude-driver-headless)), closes them. |
| Codex | Nothing: the Codex screen reports no activity TJ can read | Unknown, unless the lifecycle records its work finished, and the plan records the gap. In [core step 3](../core.md#63-step-3-codex-driver-and-relay), TJ's runtime connects to the app-server for each thread, and a connection that resumes a thread receives its pending `requestApproval` ([core design, decisions](../core.md#4-decisions)). That gives Waiting and its time. |

### 2.3 What needs Tommy

Needs Tommy holds only what he must do himself, as R5 says:

1. **The client is waiting.** For example: "permission prompt, waiting 14h".
2. **An open pull request has unresolved decisions.** For example: "decide 2 points on https://github.com/…/pull/328".
3. **A ready pull request has design changes not yet accepted.** For example: "accept 3 design changes on https://github.com/…/pull/285".

A pull request's need is shown once: on the session it belongs to, or, for one found by branch name, on its item's most recently moved session. A blocked or failed review is the agent's to fix, so it shows on the pull request and isn't a need.

The order is: needs first, longest wait first; then by state, in the table's order; then the longest still first.

---

## 3. Review and decisions

### 3.1 The review result

`tj review` writes its result into the `review` status description ([review gate 2.5](../review-gate/design.md#25-the-comment-and-the-status)). The model keeps each result with the counts it reports:

| Result | Counts |
| --- | --- |
| Passed | To fix, filed, not filed |
| Blocked | Blocking; its defects, standards findings and other findings |
| Unfinished | None; it keeps the reason |
| Running | None |
| Missing | None |

- **Parsing.** `Verdict::parse` sits beside the code that writes each description: `Display for Report` in the review domain, and the pending and abandoned descriptions in `github::pull`. A test writes every result, passes it through the same `fit` that cuts it to GitHub's 140 characters, and parses it back.
- **A description it can't read** gives that result with "counts unknown" (`Option` counts), never zero.
- **Unverified until review gate step 5.** An agent's shell holds the same `gh` login, so it could set a `review` status by hand. Until [review gate](../review-gate/design.md) step 5 moves the result to a check run from TJ's GitHub App, every result is marked unverified. From step 5, TJ reads only that App's check run, by its app ID. The plan records the gap.

### 3.2 Decisions and design changes

- **TJ's own block.** A new tool, `ask_on_pull_request`, in TJ's MCP server beside `watch_pull_request` and `create_item`, which the Rust-only design's stage 5c builds in Rust with `rmcp`, records a pull request's decisions and design changes. It writes them into the description as one block TJ owns, between `<!-- tj:asks -->` markers, as a task list: `- [ ] Decide: …` and `- [ ] Design change: …`. Tommy resolves an item by ticking it on GitHub. TJ counts only unticked items, so a need clears as soon as he answers. It works in every repository, whatever standards it selects, and no agent has to type a heading right ([D5](#7-for-tommy-to-decide)).
- **Parsing.** TJ reads the block with `pulldown-cmark`, with task lists on. A marker inside a code block is not a marker.
- **Pull requests without the block.** As a stopgap while agents still write these sections by hand, TJ counts the sections open pull requests use today, by exact heading forms in one constant: `For <name> to decide` (#322, #328), `Needs <name>` with one word after it (#151), `Asked of <name>` (#278), and headings beginning `Design changes` (#285, #151). It counts their top-level list items and table rows, or only unticked items if they are task lists. Such a count clears when the developer approves the pull request at its current head. The plan records the stopgap as a gap, removed once agents write through the tool.
- **No block and no section** means "no section", which differs from zero. It shows on the pull request and isn't a need.

---

## 4. The interface

### 4.1 The command

`tj status [SESSION] [--under DIR] [--all] [--json]`

- With no argument, it covers every project.
- `SESSION` is a launch id, a session id or a title. A title several sessions share lists them all.
- `--under DIR` narrows every section to what [L13](https://github.com/tjentic/tjentic/blob/c8ff16ff9c09d8975aaa4b724309fb3f81fd36f4/designs/session-lifecycle/design.md#4-decisions)'s scope covers from that folder: the sessions under it, with each covered repository's worktrees wherever they are.
- `--all` adds ended sessions, and stopped sessions hidden after 7 days.

**Text form.**

- The Sessions section comes first, needs first. Each session's block gives:
  - its title, project, state and item;
  - what it needs, and since when;
  - when it last moved;
  - one line per pull request: its URL, stage, CI, review result and counts, decisions and design changes.
- The sources that failed come next.
- The lifecycle's sections follow, as that design shows them.

**JSON form.** `--json` prints one object:

- `schema: 1` and `read_at`;
- `sources`: one `{name, read_at, error}` each;
- `sessions`: each with R2's fields, and `pulls`, each with R3's.

Every time is RFC 3339 UTC, and every item and pull request is a full URL. States, stages and results are lower-case words. Adding a field doesn't raise `schema`; changing or removing one does. Steps 3 and 4 add their fields this way.

**Hand-over and exit.**

- `tj status` is a command of the Rust `tj`, built on the Rust-only design's stage 3 command module, so it finds its folders and prints as every command does. It starts no session, so it doesn't update a build that is behind first.
- It exits 0 whenever it prints, failed sources included, and 2 when it can't print at all.
- Every section reads only, as the lifecycle already requires: "`tj status` never fetches and never writes" ([removal](https://github.com/tjentic/tjentic/blob/c8ff16ff9c09d8975aaa4b724309fb3f81fd36f4/designs/session-lifecycle/removal.md)).

### 4.2 The GitHub cache

- **The file.** Every reader shares `status-github.json` in TJ's state folder. It is keyed by pull request URL, and holds each pull request's last answer, the time of that answer, and each repository's last error.
- **Refreshing.** A refresh asks about the pull requests of every listed session in every project, whatever the reader's scope, so any reader's refresh serves all readers.
- **When.** A repository is refreshed at most once a minute, timed from its last attempt, whether that attempt answered, failed or timed out, so a slow repository isn't asked again by every reader. A reader that finds a repository due takes an OS lock on a file beside the cache (`File::try_lock`, as the runtime's lock does), checks again, and refreshes. It writes the cache atomically with `atomic-write-file`. A reader that finds the lock held uses what the cache holds.
- **Time budget.** One deadline of 1.5 seconds covers the whole gather. Repositories are asked in parallel, one `gh` process each. A repository that hasn't answered by then keeps its cached answer, marked stale, and its `gh` is stopped; its next attempt waits the minute.
- **Errors.** An answer with GraphQL errors and no data is a failure, whatever `gh` exits with. A rate-limited answer stops refreshes until GitHub's reset time.
- **Cost.** GitHub charges per query, about one point a repository, so even 20 repositories once a minute cost about 1,200 of the 5,000 points an hour that all `gh` use shares, whoever is reading.

### 4.3 The event stream

The stream comes after the one-shot form, on the runtime of [step 2f](../core.md#step-2f-tokio-and-the-runtime).

- **Subscribing.** A subscriber sends `hello` as a session does, then `subscribe_status { under, kitty_socket, claude_config }`, so the runtime reads the subscriber's terminal and Claude folder, not those of the session that started it.
- **The protocol number.** It isn't raised. This changes the rule in `ipc.rs` and `wire.rs`, which today raise it on any change the other side can't read: from this step, a new frame or field doesn't raise it, and each side ignores frames and fields it doesn't know. An older runtime still closes the connection on `subscribe_status`. A subscriber treats that close, a dropped connection or a `retiring` frame the same way: it reconnects after 1, 2, 4 and up to 30 seconds, calling `gather` itself every 2 seconds meanwhile.
- **What it receives.** The runtime answers with `status { model }`, the whole model as `--json` prints it. After that it sends:
  - `status_changed { session }` for each session whose fields changed;
  - `status_removed { id }` for one that left the scope;
  - `sources { … }` when a source's health changes.
- **The runtime's side.**
  - A subscriber counts as presence, so the runtime doesn't exit while one is connected.
  - While any subscriber is connected, the runtime runs `gather` every 2 seconds on tokio's blocking pool: one gather for each distinct terminal socket and Claude folder, each skipping a tick while it runs, with each subscriber's scope filtered from its result.
  - The titles cache and the GitHub cache bound the slow reads, so a gather never waits on `kitten @ ls`, or on `gh` past its deadline.

---

## 5. Rust design

| Question | Answer |
| --- | --- |
| Crates | The `tj` crate at the repository's root, as the Rust-only design's stage 1 left it. One new crate, `pulldown-cmark`. |
| Modules | `domain::status`: the model, state, needs and order. `domain::status::ports`: the ports. `domain::status::service`: `gather`. Adapters, each named for what it adapts: `sqlite::status`, a read-only query of current launches, links, waits and, from 2i, own pull requests and work; `history::claude`, existing, reads activity; `history::codex` returns Unknown; Kitty's tab listing, which goes in the `terminal` module [#287](https://github.com/tjentic/tjentic/pull/287) adds, or creates it if this merges first; `github::status`, pull requests through the cache. `cli::status` is the command, with `cli::status::json` owning the wire types, as `cli::sessions::json` does. `github::asks` writes and reads the asks block for the `ask_on_pull_request` tool in `tj mcp`. |
| Visibility | `domain::status` and its service are `pub`, for `cli::status` and `cli::dashboard`. Fields are private with getters. Wire and row types are private to their adapter. |
| Domain types | `status::Session` holds `launch: TypedUuid<Launch>`, `session: Option<session::Handle>`, `client: Client`, `title: Title`, `project: Project`, `window: Option<WindowId>`, `activity: Activity`, `moved_at: DateTime<Utc>`, `item: Option<LinkedItem>`, `pulls: Vec<Pull>`, `ending: Option<Ending>` and, from 2i, `work: Option<work::State>`. `Activity` is `Busy`, `Waiting { since, reason: Option<Prompt> }`, `Idle`, `Stopped` or `Unknown`; `Prompt` is `Permission` or `Question`. `WindowId` is Kitty's window id, a positive integer, checked when parsed. `LinkedItem` is a `tracker::Reference` with `from: Store` or `Title`. `Pull` holds a `forge::PullRef`, `Stage`, `Checks`, `Review`, `decisions: Section` and `design_changes: Section`. `Section` is `Absent` or `Listed { count }`. `Review` has one variant per result with `Option` counts and `verified: bool`. `Project` is a `forge::Repository` or a folder. `Model` holds `read_at`, `sources: Sources` and `sessions`. Each source has a `Health { read_at, error }`. No domain type derives serde. These replace the dashboard draft's `Tab`, `Item` and `status::Repository`. |
| Behaviour | `Session::state()`, `Session::needs()` and the order are methods on the model, since they read only its fields. `gather` is a free function, since it joins several ports. |
| Events | None in the domain: `tj status` reads and changes nothing. The stream's frames are a published contract in `ipc::wire`; both sides ignore frames and fields they don't know. |
| Ports | `Launches` (the store), `Activities` (one per client), `Tabs` (the terminal), `Pulls` (GitHub, through the cache), `Repositories` (`git` remotes), and the existing `Processes`. Each stands for an external boundary and has a fake in tests. `cli::status` reads the clock once and passes it in. |
| Storage | Reads only. `Store::open` resets a store from an older baseline, so `gather` never calls it. A new `ReadOnlyStore::open` opens `store.sqlite3` in SQLite's `mode=ro` and checks it with `baseline::Fit`: an exact fit reads; a newer or older baseline gives `ReadOnlyOpenError::OtherVersion { found }` and leaves the file untouched; no store yet gives `Ok(None)`; `Busy` and `Unavailable` cover the rest. `ReadOnlyStore` has only reads, so a write can't compile. No migration. |
| Errors | `gather` doesn't fail: each port's error goes into `Sources`. `LaunchesError` is `Store(ReadOnlyOpenError)` or `Query`. `PullsError` is `SignedOut`, `RateLimited { until }`, `Timeout` or `Failed`. `ActivityError`, `TabsError` and `RepositoriesError` each wrap their cause. |
| Panics | None beyond the crate's lint policy |
| Crate choice | For the description's Markdown, compared on crates.io on 4 Dec 2026: `pulldown-cmark` 0.13.6 (released 30 Oct 2026, 2,269 direct dependents), `comrak` 1.3.0 (3 Dec 2026, 352) and `markdown` 1.0.0 (Apr 2025, 245). TJ chooses `pulldown-cmark`: it is the most used, maintained, and has tables and task lists. No screen crate here; that is [#322](https://github.com/tjentic/tjentic/pull/322)'s choice. |
| Python | None. The Rust-only design removes the Python launcher in its stage 1, so there is no hand-over. |
| Toolchain | No change |

### 5.1 Tests

| Acceptance line | Test | Tier |
| --- | --- | --- |
| Lists each once | A session reopened in a new launch appears once, with the new launch's window id from its launcher's environment. A detached launch doesn't appear. An unbound launch does. A plain `claude` process doesn't. | Integration, real SQLite, fake processes |
| Claude waiting | The launcher's Claude child's file, with `status: waiting`, `procStart` equal to its start ticks and `waitingFor: permission prompt`, gives Waiting since `statusUpdatedAt`, for a permission prompt. A file whose `procStart` differs is ignored. | Unit, `history::claude` |
| Codex unknown | A Codex session gives Unknown while its work isn't recorded finished, and Finished, with activity unknown, once it is | Unit, `domain::status` |
| Stopped | A launch with no ending whose launcher isn't running gives Stopped with ending `lost`; one ended `quit` gives Ended; a cutover launch ended `closed` gives Stopped; an unknown ending gives Stopped, "ending unknown"; a process-table error gives Unknown; a stopped session 8 days still is hidden and counted | Unit |
| Review counts | Every result's description, after `fit`, parses back to its counts; an unreadable one gives counts unknown; every result is unverified | Unit, beside the writers |
| Decisions and design changes | Unticked items in TJ's block count and ticked ones don't, for both kinds; a marker in a code block doesn't count; each stopgap heading counts its list and table, and `## Needs a rebase` doesn't; the developer's approval at the head clears a stopgap count; no block or section gives `Absent`; a ready pull request with unaccepted design changes is a need, a draft one isn't; a pull request found by branch name shows its need once, on the item's most recently moved session | Unit |
| Same data | A fixed model's text and JSON name the same sessions and fields, every URL full; the JSON matches a checked file | Unit, `cli::status` |
| One refresh, fast | Ten `gather`s in a minute against a fake `gh` that counts calls make one call; a fake that sleeps 5 seconds still gives an answer in under 2, with that repository stale; a rate-limited answer names the source and keeps the last pull requests | Integration |
| Read-only store | A store of another version is left byte for byte unchanged and named in `Sources`; no store gives no sessions and no failure | Integration, real SQLite |
| Installed | The installed `tj status --json`, with a Claude tab at a permission prompt, shows it waiting, with its tab's title | Native, recorded in the pull request |

The stream's tests come with its step.

---

## 6. What could go wrong

| Failure | What happens |
| --- | --- |
| Claude changes its session file | An unreadable file gives Unknown and names the source. Nothing shows as running or idle unless TJ read it. |
| A reused PID after a reboot | Launchers and Claude are matched by start time too, so a new process doesn't match |
| Kitty's remote control is off, or the reader runs outside Kitty | Sessions show without tabs, and titles fall back to ids. The terminal source says why. |
| `gh` is signed out, rate-limited or offline | The last answers stay, with their time, and the GitHub source names the failure |
| A development build | It opens the store read-only and refuses another version, so it never replaces the live store |
| An agent sets a `review` status by hand | It shows as unverified until review gate step 5 |
| A pull request's description uses a heading not on the list | It shows "no section", not zero, and isn't a need. D5 and step 3b end this. |
| An agent reads every project | The model names only what TJ launched for this user, which any of that user's processes can already read. D3 asks about it. |

### 6.1 Running it

- **Tabs** need Kitty's remote control (`allow_remote_control` and `listen_on`), which TJ's handoffs already need.
- **Pull requests** need `gh` signed in.
- **Rolling back** is a revert. TJ writes only the cache file, which the reverted build ignores.

---

## 7. For Tommy to decide

All five are undecided.

| # | Decision | Options, and what each gives up | Recommendation |
| --- | --- | --- | --- |
| D1 | How `tj status` relates to the lifecycle's `tj status` | **One command.** This design's Sessions section comes first, then the lifecycle's sections. The lifecycle already says `tj status` never fetches or writes, so #285's `status`, which runs a look first, becomes read-only once the runtime runs the looks. **Two commands.** Nothing in #285 changes, but there are two status commands and two meanings of finished. | One command. Step 1 builds on `rust-only`. The lifecycle's sections become read-only only with or after the runtime's look, so no look is lost; that look is a lifecycle step the plan must schedule, owned by #285's author. |
| D2 | How TJ tells when Claude is waiting before its Claude driver exists | Read Claude's own `sessions/<pid>.json`, recording the gap. Or show Claude as Unknown until step 6, which gives up seeing prompts at all until then. | Read it. It is the only way TJ can see a 14-hour prompt today. |
| D3 | Default scope | Every project for every caller. Or the caller's own project when an agent inside a session calls it, which gives up nothing Tommy uses but adds a rule. | Every project. Tommy asked for every project, and the model names only what TJ launched. |
| D4 | The stream's transport | The runtime's socket. Or a WebSocket, a second transport. | The socket. No reader needs a WebSocket. |
| D5 | Where a pull request's decisions and design changes are written | **A TJ tool** writes them as a block TJ owns, and Tommy ticks each off. **A heading in the `dev` standards**, which only works where that optional standard is selected and agents type it right. | The TJ tool, in step 1. The heading stopgap counts today's pull requests until agents use it. |

---

## 8. Steps

| Step | What | State |
| --- | --- | --- |
| 1 | The model, `tj status` and `--json`, the read-only store, the titles and GitHub caches, the review and section parsers, `ask_on_pull_request`, the hand-over, `docs/sessions/`, and the plan's gaps. Built as a pull request into `rust-only` once the stages it uses have merged: 1 (the store), 3 (the command module) and 5c (`tj mcp`, for the tool), stacked on their open branches if they haven't, as the Rust-only design's delivery allows. Acceptance: section 5.1 apart from the stream. | Waiting for acceptance |
| 2 | The event stream (section 4.3), with its tests | Not started |
| 3 | Finished, endings and own pull requests from step 2i, and the lifecycle's sections read-only, with or after the runtime's look | Not started |
| 4 | Codex waiting, with core step 3's app-server connection | Not started |

This design was checked against the code and live data on 4 Dec 2026. It wasn't checked on Windows, and its Claude facts hold for Claude 2.1.336.

---

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed |
| 4 Dec 2026 | From the dashboard tab's review: the store is opened read-only and never rebuilt, and a blocked review is no longer a need for Tommy. |
| 4 Dec 2026 | From the first independent review: follows the lifecycle's `tj status`; launches matched to tabs by the launcher's process; stopped launchers and stale Claude files no longer live; a session's own pull requests, not cross-references; a GitHub cache; review counts per result; `pulldown-cmark`; unknown is never finished; the stream's handshake; "What could go wrong" and "Running it". |
| 4 Dec 2026 | "Recoverable" removed at Tommy's word: a listed session is stored, so it can always be reopened, and the field said nothing. |
| 4 Dec 2026 | From the third independent review and the dashboard's live run: before 2i, an item's pull requests are also found by branch name, since `pr_waits` was empty; tabs come from the launcher's `KITTY_WINDOW_ID`, and `kitten @ ls` only refreshes a titles cache, since it took up to 25 seconds; unrecorded tabs are no longer listed; decisions and design changes go through a TJ tool that writes a block Tommy ticks off (D5), with today's headings as a stopgap; endings follow #285's `Ending::tab()`; the cache times each repository from its last attempt under one deadline; the protocol rule changes so new frames are ignored, not refused; the lifecycle's own read-only rule is cited, and its read-only sections wait for the runtime's look (D1). |
| 4 Dec 2026 | Reconciled with the session lifecycle ([#151](https://github.com/tjentic/tjentic/pull/328#issuecomment-7425528151)): "finished" is the lifecycle's, from its facts, so a Codex session can be finished while its activity is unknown; a gone launcher's ending is the lifecycle's derived `lost`, shown under the state "stopped". |
| 5 Dec 2026 | Aligned with the accepted Rust-only design: built in the Rust `tj` on `rust-only`, after stages 1, 3 and 5c; no Python hand-over; the tool lives in `tj mcp`; the read-only open checks the store's baseline. |
| 4 Dec 2026 | From the second independent review: pull requests before 2i come only from `watch_pull_request`, not the folder's branch; every section of `tj status` reads only, so #285's look moves to the runtime (D1); decisions are found under today's headings with "no section" kept apart from zero, and a fixed section is proposed (D5); design changes are counted; each session is listed once, by its last launch, and stopped sessions leave after 7 days; endings follow the lifecycle's; "would reopen" waits for 2k; review results are unverified until review gate step 5; the protocol number isn't raised; the runtime gathers with the subscriber's environment, one gather at a time; the cache has a time budget and an OS lock. |

</details>
