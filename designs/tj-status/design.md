# Design: `tj status`

| Fact | Value |
| --- | --- |
| Status | Proposed, 5 Dec 2026 |
| Requirements | [Requirements](requirements.md) |
| Sub-design | [`tj status` in TJ's runtime](runtime.md): the GitHub fetch, readers, a replaced runtime and the event stream |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318) |
| Follows | The [Rust-only design](../rust-only/design.md), accepted 4 Dec 2026, whose [boundary](../rust-only/design.md#1-boundary) puts `tj status` among the items built after its stages, in the Rust `tj`. [Core](../core.md) for the runtime. |
| Departs from | [Core](../core.md) step 2f, in two rules [the sub-design](runtime.md) names; and, if Tommy chooses it, the Rust-only design's stage scope ([D6](#8-for-tommy-to-decide)) |
| Agrees with | The [session lifecycle design](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/design.md), proposed again on 4 Dec 2026, which leaves `tj status`'s command and output to #318 and says it never fetches and never writes. This design follows its tab endings, its rule for a session's pull requests and its rules for watching GitHub, so its parts later add records to this command. |
| Shares | The model with `tj dashboard` ([#319](https://github.com/tjentic/tjentic/issues/319)). #318 builds the model, `tj status` and the stream; #319 builds the screen. |
| Code read | `rust-only` at `7655285`; the lifecycle design at `214c005`; Claude 2.1.336's session files and the live process table, read only; GitHub's GraphQL timings, 5 Dec 2026 |

### In 30 seconds

- `tj status` lists every session TJ launched, in every project: its state, what it needs from Tommy and since when, its pull requests and when it last moved. `--json` prints the same. One function, `gather`, builds the model, and `tj dashboard` calls it too.
- It only reads: TJ's store, the clients' own status, and what TJ's runtime last fetched from GitHub. It never fetches, writes or starts a runtime, so it answers in under 2 seconds whatever GitHub does.
- Claude reports a waiting prompt in a file TJ reads. Codex reports nothing until [core step 3](../core.md#63-step-3-codex-driver-and-relay), so it shows "unknown", and the plan records the gap.
- Decisions a pull request asks of Tommy are counted from its description until [#406](https://github.com/tjentic/tjentic/issues/406) gives TJ its own way to ask.

---

## 1. Boundary

- **Inside:** the model and `gather`; `tj status` and its JSON; the heading count; and, in [the sub-design](runtime.md), the runtime's status requests and cache file, the reader connection, the replaced-runtime check and the event stream.
- **Outside:** the screen ([#319](https://github.com/tjentic/tjentic/issues/319)); asking Tommy ([#406](https://github.com/tjentic/tjentic/issues/406)); the lifecycle's records; recording launches, which the Rust launchers do ([D6](#8-for-tommy-to-decide)).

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
    launchers -->|"1 launch, tab, client process"| store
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
| 1 | Each launch: its session, Kitty tab, client folder and Claude process ([D6](#8-for-tommy-to-decide)) |
| 2 | Launches, links and waits, from the store opened read-only |
| 3 | `sessions/<pid>.json` for the recorded Claude process |
| 4 | Liveness and start times; each folder's remote, from `git config` |
| 5 | A reader tells a running runtime status is wanted; it never starts one |
| 6 | Every stored session's pull requests, at most once a minute per repository |
| 7 | The answers, their times and errors |
| 8 | The answers and each one's age |

---

## 2. Where each field comes from

| Field | Source |
| --- | --- |
| Which sessions | TJ's store, every project. Only what TJ launched, so a plain `claude` tab isn't listed. The Rust store starts empty at the switch. |
| Its tab | The launch's recorded terminal kind, Kitty socket and window ID, keyed by socket and window together, since window IDs repeat across Kitty instances. No `kitten @ ls`: it took 2.5 to 25 seconds on 4 Dec 2026. |
| Title | The launch's title ([#310](https://github.com/tjentic/tjentic/issues/310)); else the session's stored title; else the session's ID; else, unbound, the launch's ID |
| Items | The session's linked items (`session_links`), in the order linked; unbound, the launch's own item (`launches.reference`). Each brings its own pull requests and asks. |
| Project | The first item's repository; else the repository the folder's `origin` names; else the folder, as `~/…` |
| State, needs, since | [Section 3](#3-state-and-what-needs-tommy) |
| Last moved | The later of the client's last status change and its transcript's last change, Claude's project log or Codex's rollout file; with neither, the launch's start |
| Its pull requests | [2.2](#22-a-sessions-pull-requests) |
| Pull request facts | What the runtime last fetched ([runtime 1](runtime.md#1-the-github-fetch)): state, draft, head, and the head's check runs and statuses by name, `review` never counted as CI. One the runtime hasn't read, or can't, is shown with its URL and "not read". |
| Review, asks | [Section 4](#4-review-and-asks) |
| Azure Boards and plain URLs | Shown with their URL and "not read" until the lifecycle's step 2l reads Azure |
| Source health | Each source's error on this read, the store's version included. For GitHub, also its last success and the last answers. `tj status` writes nothing, so a local source's last success isn't kept. |

### 2.1 Which launch is a session's tab

- **A session's tab** is its latest launch that isn't `not-started`, even if a later resume detached it, by the lifecycle's rule. A `not-started` launch was refused before it started; the launch before it decides.
- **An unbound launch** is listed only while its launcher runs, as "not yet bound", since there is no conversation to reopen until it binds.

### 2.2 A session's pull requests

Until the lifecycle records a session's own pull requests:

- **Recorded:** the pull request `watch_pull_request` recorded for the session's item (`pr_waits`). It belongs to the session that now owns the item, so a handoff, a wait in `rebind` included, moves it to the new owner.
- **By branch name:** each item's open pull requests whose head repository is the item's, by GitHub's repository ID, and whose head branch's last segment is the item's number then `-`, as `design/318-tj-status` is for #318. They are the item's, marked "by branch name".
- **Kept:** the runtime keeps asking for each matched pull request until 30 days after it closes or merges, so a merged one stays with its session, its asks cleared, and a second recorded one doesn't hide the first.
- **Why not others:** not cross-references, since on 4 Dec 2026 #318 and #319 each cross-referenced both #322 and #328; not the folder's branch, since nine sessions shared one worktree that day.
- **A gap.** The branch rule relies on how branches are named. The plan records it, and the lifecycle's links end it.

---

## 3. State and what needs Tommy

### 3.1 States

The launcher's liveness and the client's report are read separately. The state is the first row that holds:

| State | When |
| --- | --- |
| Ended | An ending the lifecycle counts as a closed tab ([its tab endings](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/tabs-and-work.md#11-the-tab)); or one it reads as unknown, such as `closed`, shown as "how it ended is unknown" |
| Stopped | An ending the lifecycle counts as stopped while open; or no ending and a gone launcher, the lifecycle's `lost`. `ending` carries the lifecycle's word. |
| Waiting | The client reports a permission prompt or a question |
| Running | The client reports it is busy or running a command |
| Finished | The lifecycle records the work finished, and the client isn't known to be busy or waiting. A Codex session can be finished, its activity unknown. |
| Unknown | The client reports nothing TJ can read, or the process table can't be read |
| Idle | The client reports its turn is over |

- **Liveness** is the launcher's PID and start time, through `session::Wrapper::is_running`, or the lifecycle's check once built. An unreadable process table gives Unknown, never Stopped.
- **A gap until the lifecycle's endings.** `closed` may be a quit or a killed client, so both show "how it ended is unknown". The plan records it.

### 3.2 Waiting, per client

- **Claude.**
  - The launcher records its Claude child's process ID and start time ([D6](#8-for-tommy-to-decide)). TJ checks that process still has that start time, then reads `sessions/<pid>.json` in the launch's recorded Claude folder. It never writes or hooks the file.
  - `status` is `busy`, `shell`, `waiting` or `idle`. `statusUpdatedAt` gives "waiting since". `waitingFor` gives `permission prompt` or `input needed`; any other value reads as "waiting, reason unknown".
  - Matching by process keeps it right after `/clear` gives the tab a new conversation. The launch stays bound to its first one; `SESSION` also matches the process's current `sessionId`, and last moved reads that conversation's transcript.
  - **Gaps.** The file is Claude's own and undocumented, so a release can change it, and an unreadable file gives Unknown. Its Windows format is unread, so Claude there is Unknown. TJ's [Claude driver](../core.md#66-step-6-claude-driver-headless) ends both.
- **Codex** reports nothing TJ can read, so it is Unknown, and the plan records the gap. In [core step 3](../core.md#63-step-3-codex-driver-and-relay) the runtime connects to each thread's app-server, and a resumed thread's pending `requestApproval` ([core 3.8](../core.md#38-permission-prompts-in-subagents)) gives Waiting and its time.

### 3.3 What needs Tommy

Only what he must do himself, as [R5](requirements.md#2-requirements) says:

1. **The client is waiting.** "permission prompt, waiting 14h".
2. **An open pull request has decisions he hasn't answered.** "decide 2 points on https://github.com/tjentic/tjentic/pull/328".
3. **An open, ready pull request has design changes he hasn't accepted.** "accept 3 design changes on https://github.com/tjentic/tjentic/pull/285".

- **Since when.** A pull request's need dates from when the runtime first saw its count above zero, shown as "seen since".
- **Once.** A pull request's need shows on the session it belongs to; one found by branch name shows on its item's most recently moved session within the list's scope, after narrowing by `SESSION`, `--under` or a subscriber's scope.
- **Not a need.** A blocked or failed review is the agent's to fix; it shows on the pull request.

### 3.4 Order and the default list

1. Sessions that need Tommy, longest wait first, whatever their state.
2. Running, Idle, Unknown, then Stopped, with Ended of unknown ending, then Finished; each the longest still first.
3. Sessions ended by a known close, under `--all` only.

- **Hidden.** A stopped session, or one ended of unknown ending, is listed for 7 days after it stopped: its ending's time, or for a `lost` launch, the current boot's start if the launch predates it, else its last move. Then only `--all` shows it, and the list counts it in `hidden`. Reopening it, or its work being recorded finished, also ends the listing. `tj recover` still reaches it.

---

## 4. Review and asks

### 4.1 The review result

`tj review` writes its result into the `review` status's description ([review gate 2.5](../review-gate/design.md#25-the-comment-and-the-status)).

| Result | Counts |
| --- | --- |
| Passed | To fix, filed, not filed |
| Blocked | Blocking; defects, standards findings, other findings |
| Unfinished | None; the reason |
| Running, Missing | None |

- **`review::Verdict`** is that type, in the review domain. Its parser reads what `Display for Report` writes and the pending and abandoned descriptions `github::pull` writes. A round-trip test in `github::pull`, beside its private `fit`, writes every result, cuts it to 140 characters, and parses it back.
- **An unreadable description** gives the result with its counts unknown, never zero.
- **Unverified until review gate step 5.** An agent's shell holds the same `gh` login and could set the status by hand. Until [review gate](../review-gate/design.md) step 5 moves it to a check run from TJ's GitHub App, every result is marked unverified; from then TJ reads only that App's check run.

### 4.2 Asks

Until [#406](https://github.com/tjentic/tjentic/issues/406), TJ counts the sections open pull requests use today:

- **Headings.** One constant holds the forms, where `<name>` is the developer's GitHub login or the first word of their profile name, matched without regard to case: `For <name> to decide` (#322, #328), `Needs <name>` (#151), `Asked of <name>` (#278), and headings beginning `Design changes` (#285, #151). `## Needs testing` isn't one.
- **Counting.** `pulldown-cmark` parses the description, with tables and task lists on, so a heading in a code block isn't one. TJ counts the section's unticked task items; else its top-level list items and table rows; else, for a section with only prose or subheadings, at least one, shown "1+".
- **Clearing.** The count clears when the items are ticked, the section is removed, or the pull request closes or merges. From core step 3, Tommy's go-ahead at the head, which `tj approve` records, also clears it.
- **No section** is "nothing asked", which differs from zero, and isn't a need.
- **A gap.** Asks count only when agents type the heading right. The plan records it, and #406 ends it.

---

## 5. The command

### 5.1 `tj status [SESSION] [--under DIR] [--all] [--json]`

- **No argument:** every project.
- **`SESSION`:** a launch ID, a session ID, a title, or a Claude process's current conversation ID. Every session that matches is listed, whatever its state.
- **`--under DIR`:** what the lifecycle's [L13](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/design.md#4-decisions) scope covers from that folder: the sessions under it, and each covered repository's worktrees wherever they are.
- **`--all`:** adds the sessions [3.4](#34-order-and-the-default-list) hides.
- **Text form:** a table, as every command prints ([Rust-only 2.1](../rust-only/design.md#21-one-entry-who-is-calling)), in [3.4](#34-order-and-the-default-list)'s order:
  - one row per session: title, project, state, need and since when, last moved, items;
  - under it, one row per pull request: its URL, "by branch name" when so, stage, CI, review result and counts marked "unverified", open asks, and the answer's age; or "not read" and why;
  - then each failed source, with its last success where known, and how many sessions were hidden.
- **Exit status:** 0 when it prints, failed sources included; 1 when `SESSION` matches nothing or it can't print; `clap`'s 2 for usage errors.
- **It never fetches, writes or starts a runtime**, as the lifecycle requires; its only processes are short `git` reads. It tells a runtime already running that status is wanted ([runtime 2](runtime.md#2-readers)), and doesn't update a build that is behind first.

### 5.2 `--json`

- One object: `schema: 1`, `read_at`, `hidden`; `sources`, each `{name, ok_at, error}`; `sessions`, each with [R2](requirements.md#2-requirements)'s fields and `pulls`, each with [R3](requirements.md#2-requirements)'s and `fetched_at`, or `read: false` and its reason.
- Times are RFC 3339 UTC; items and pull requests are full URLs; states, stages and results are lower-case words.
- Adding a field keeps `schema`; changing or removing one raises it. The lifecycle's records and core steps 3 and 4's "behind" fields are added this way.

---

## 6. Rust design

| Question | Answer |
| --- | --- |
| Crates | The `tj` crate at the repository's root. One new crate, `pulldown-cmark`. |
| Modules | `domain::status`: the model, state, needs and order; `::ports`; `::service`, with `gather`. Adapters: `sqlite::status`, the store read-only; `history::claude`, a recorded Claude process's file and transcript; `history::codex`, the rollout file's last change; `github::fetch` ([runtime 5](runtime.md#5-rust-design)). `cli::status`, the command, with `cli::status::json` owning its wire types. |
| Visibility | `domain::status` and its service are `pub`, for `cli::status` and `cli::dashboard`. Fields private with getters; wire and row types private to their adapter. |
| Names | Named for what each is in its module: `status::Session`, `status::Pull`, `status::Place`. No category word. |
| Types | `status::Overview`: `read_at`, `sources`, `sessions`, `hidden`. `status::Session`: `launch: TypedUuid<Launch>`, `session: Option<session::Handle>`, `client`, `title: Title`, `project: Project`, `place: Option<Place>`, `liveness: Liveness`, `activity: Activity`, `ending: Option<EndReason>`, `moved_at`, `items: Vec<tracker::Reference>`, `pulls: Vec<Pull>`, later its work. `state()` returns `status::State`, [3.1](#31-states)'s table. |
| More types | `Place`: a Kitty socket and a `WindowId`, which `WindowId::new` checks is positive, else `WindowIdError::NotPositive`; not the lifecycle's `session::Tab`, which says how a tab ended. `Liveness`: `Running`, `Gone`, `Unknown`. `Activity`: `Busy`, `Waiting { since, reason: Option<Prompt> }`, `Idle`, `Unknown`; `Prompt`: `Permission`, `Question`. `Pull`: a `forge::PullRef`, `matched: Recorded` or `ByBranch`, and `read`, `NotRead { reason }` or `Read(Facts)`. `Facts`: `fetched_at`, `forge::State`, `draft`, `Checks`, `review: Option<review::Verdict>` with `verified`, `asks: Asks`. `Asks`: `NoneAsked` or `Open { decisions, design_changes, at_least, since }`. `Project`: a `forge::Repository` or a folder. |
| Entities and state | None new: the model is a read-only view, built whole by `gather`. `State` is derived, with no transitions. |
| Behaviour | `state()`, `needs()` and the order are methods on the model. `gather` is a free function, since it joins several ports. No domain events. |
| Ports | `Launches` (the store), `Activities` and `Transcripts` (one each per client), `Fetched` (the cache file), `Repositories`, and the existing `Processes`. Each has a fake in tests. Callers read the clock once and pass it in. |
| Remotes | `Repositories` runs `git -C <folder> config --get remote.origin.url`, which resolves a worktree's common config, with `worktree::REPOSITORY_VARIABLES` removed as the branch's other Git reads do: one read per distinct folder, together under one 1-second limit, after which any still running is killed and reaped. A folder that misses it shows as a folder. |
| Wire and row types | `sqlite::status`'s rows convert through fallible constructors in the adapter; `cli::status::json` converts the model to its wire types. No domain type derives serde. |
| Storage | `gather` never calls `Store::open`, which resets an older store. A new `ReadOnlyStore::open` takes the store's shared lock, so no reset runs during a read, and opens `store.sqlite3` in `mode=ro`. It checks `baseline::Fit`: `Current` reads; `Behind`, `Older` and `Newer` give `OtherVersion { found }`, named in `Sources`, "the next session start migrates it" for `Behind`; no store gives `Ok(None)`; a held exclusive lock gives `Busy`. It has only reads, so a write can't compile. `tj status` adds no table or column. |
| Errors | `gather` doesn't fail: each port's error goes into `Sources`. `LaunchesError`: `Store(ReadOnlyOpenError)` or `Query`. `ActivityError`, `TranscriptError` and `RepositoriesError` wrap their cause. The runtime's errors are in [runtime 5](runtime.md#5-rust-design). |
| Wiring | `cli::status` reads the clock, the state and cache folders and the arguments, builds the adapters and passes them to `gather`. |
| Panics | None beyond the crate's lint policy |
| Crate choice | For Markdown, compared on crates.io on 4 Dec 2026: `pulldown-cmark` 0.13.6 (30 Oct 2026, 2,269 direct dependents), `comrak` 1.3.0 (3 Dec 2026, 352), `markdown` 1.0.0 (Apr 2025, 245). `pulldown-cmark` is the most used, maintained, and has tables and task lists. |
| Toolchain | No change. The `python` checklist doesn't apply: there is no Python. |

### 6.1 Tests

The runtime's tests are in [runtime 6](runtime.md#6-tests).

| Acceptance line | Test | Tier |
| --- | --- | --- |
| Lists each once | A reopened session appears once, with its new place. A detached launch doesn't appear, unless the resume that detached it ended `not-started`. | Integration, real SQLite |
| Unbound and items | An unbound launch with a running launcher appears with its launch ID, its item and its start as last moved; with its launcher gone it doesn't. A session with two items shows both, with both items' pull requests. | Integration, real SQLite |
| Narrowing and lookup | `--under` covers a repository's worktree outside the folder. A shared title lists both sessions. An ended session named by ID is shown. A conversation ID after `/clear` finds its tab. An unknown ID exits 1. | Integration |
| Claude waiting | A recorded process's file with `waiting` and `permission prompt` gives Waiting since `statusUpdatedAt`, after its `sessionId` changes too. A recorded ID now held by another start time is ignored. | Unit, `history::claude` |
| Codex | Unknown until its work is recorded finished; then Finished, activity unknown. Last moved follows its rollout file. | Unit |
| Stopped and ended | `lost` gives Stopped. A closed-tab ending gives Ended, hidden by default. `closed` gives Ended, "how it ended is unknown", listed 7 days after it stopped. A session idle 8 days that stops today is listed. One stopped 8 days ago is hidden and counted, unless it needs Tommy. A process-table error gives Unknown. | Unit |
| Order | Needs first, longest first; then Running, Idle, Unknown, Stopped, Finished | Unit |
| Needs | A branch-matched need shows once, on the item's most recently moved session within a narrowed scope. A need is dated from when it was first seen. | Unit |
| Attribution | After a handoff a recorded pull request and its need show on the new owner. A merged one stays 30 days, asks cleared. | Integration, fake `gh` |
| Hidden needs | A hidden session whose pull request gains a decision is listed after the next round. A pull request with no answer shows "not read". | Integration, fake `gh` |
| Review counts | Every result, after `fit`, parses back to its counts. An unreadable one gives counts unknown. Every result is unverified. | Unit, `github::pull` |
| Asks | Each form counts its unticked items, list or table. A prose-only section counts "1+". `## Needs a rebase`, `## Needs testing` and a heading in a code block don't count. Ticking, removing or merging clears it. No section gives "nothing asked". | Unit |
| Branch rule | `design/318-tj-status` matches #318. `fix/310-names` doesn't match #31. A fork's branch doesn't. A match past the first 100 open pull requests is found. | Unit |
| Same data | A fixed model's table and JSON carry the same sessions and fields, every URL full; the JSON matches a checked file | Unit, `cli::status` |
| Twenty sessions | 20 sessions across 5 repositories answer in under 2 seconds ([R8](requirements.md#2-requirements)) | Integration, real store and processes |
| Read-only store | Another baseline, and a behind one, are left byte for byte unchanged and named. No store gives no sessions and no failure. | Integration, real SQLite |
| Installed | The installed `tj status --json`, with a Claude tab at a permission prompt, shows it waiting with its title, against real `gh` | Native, recorded in the pull request |

---

## 7. What could go wrong

[The sub-design](runtime.md#7-what-could-go-wrong) covers GitHub, the cache and the runtime.

| Failure | What happens |
| --- | --- |
| Claude changes its session file | An unreadable file gives Unknown and names the source; nothing shows running or idle unless read |
| A PID is reused after a reboot | Launchers and Claude are matched by start time too |
| A development build | It opens the store read-only, refuses another baseline and starts no runtime, so it never resets the live store |
| An agent sets a `review` status by hand | It shows unverified until review gate step 5 |
| An agent rewrites a description | Its asks are counted as it now stands; #406 ends this |
| A source fails partway | Each source fails alone into `Sources`, and a re-run repeats only reads |
| Alerting | `tj status` alerts no one; [#309](https://github.com/tjentic/tjentic/issues/309) flags stalled sessions |
| Unknown readers | `--json` carries `schema`, so a script sees a change rather than misreading |
| It depends on | The launchers recording launch details ([D6](#8-for-tommy-to-decide)); `gh` signed in where the runtime runs |
| An agent reads every project | It names only what TJ launched for this user, which that user's processes can already read ([D3](#8-for-tommy-to-decide)) |

### 7.1 Running it

- **Rolling back** is a revert. The cache file is left unused and the store untouched. If [D6](#8-for-tommy-to-decide) takes its forward-migration option, a rollback reverts the code and keeps the migration.

---

## 8. For Tommy to decide

All six are undecided.

| # | Decision | Options, and what each gives up | Recommendation |
| --- | --- | --- | --- |
| D1 | When it is built | **After the Rust-only switch, into `main`,** as the [Rust-only boundary](../rust-only/design.md#1-boundary) says; it lands before the lifecycle's 2i cases that observe it. **Into `rust-only` once stages 1, 3, 5a, 5b and 5c merge,** which departs from that design. | After the switch. The dashboard runs from a branch build until then. |
| D2 | How TJ tells Claude is waiting before its Claude driver | Read Claude's `sessions/<pid>.json`, recording the gap; or show Claude as Unknown until core step 6 | Read it: the only way to see a 14-hour prompt now |
| D3 | Default scope | Every project for every caller; or an agent's own project, which adds a rule | Every project, as Tommy asked |
| D4 | The stream's transport | The runtime's socket; or a WebSocket, a second transport | The socket |
| D5 | Asks until [#406](https://github.com/tjentic/tjentic/issues/406) | Count today's headings, recording the gap; or show none, leaving decisions unseen | Count the headings |
| D6 | Where launch details are recorded | **In the Rust launchers before the switch,** departing from the Rust-only design; **by forward migration after it,** needing a forward-only store; **in a baseline change at landing,** resetting Tommy's live store once | Before the switch |

<details>
<summary>D6 in detail</summary>

- **In the Rust launchers, stages 5a and 5b, in the baseline before the switch.**
  - `tj claude` records the Kitty socket, the Claude folder, and the Claude child's process ID and start time. `tj codex` records the Kitty socket and its `CODEX_HOME`.
  - This departs from the Rust-only design, whose [boundary](../rust-only/design.md#1-boundary) puts `tj status` outside its stages: it adds these fields to 5a's and 5b's scope.
  - If Tommy accepts it, a change to the Rust-only design adds them to its launch record and baseline ([2.3](../rust-only/design.md#23-starting-a-session), [2.8](../rust-only/design.md#28-the-store)) and to 5a's and 5b's acceptance cases, before 5a starts. It hadn't on 5 Dec 2026.
- **After the switch, by forward migration.** Any baseline change after the switch resets the whole store, so this needs the store forward-only from `tj status`'s landing: the lifecycle's own open question, [a forward-only store from 2i](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/design.md#8-open-questions), answered earlier.
- **In a baseline change at landing.** It resets Tommy's live store once: every session, wait, item link and transfer, kept only in the `.bak` copy, and every session must close first. Rejected for that cost.
- **If D1 builds it into `rust-only`,** step 1 adds the fields to the baseline itself, and D6 falls away.

</details>

---

## 9. Steps

| Step | What | State |
| --- | --- | --- |
| 1 | The model, `tj status` and `--json`, the read-only store, the runtime's fetch, cache and reader, the review parser, the heading count, `docs/sessions/`, and the plan's gaps. Depends on Rust-only stages 1, 3, 5a and 5b with [D6](#8-for-tommy-to-decide)'s launch details; lands as [D1](#8-for-tommy-to-decide) decides. Acceptance: [6.1](#61-tests) and [runtime 6](runtime.md#6-tests) apart from the stream. | Waiting for acceptance |
| 2 | [The event stream](runtime.md#4-the-event-stream) | Not started |
| 3 | The lifecycle's records: its endings, its pull-request links in place of the branch rule, its GitHub facts in place of the cache file, finished work. Acceptance: a recorded link replaces a branch match, and a lifecycle ending gives its state. | Follows the lifecycle |
| 4 | Codex waiting, with core step 3's app-server connection. Acceptance: a pending `requestApproval` on a resumed thread gives Waiting with its time. | Not started |

Checked against `rust-only`'s code and live data on 5 Dec 2026. Not checked on Windows; the Claude facts hold for Claude 2.1.336.

---

<details>
<summary>Change log</summary>

Each line is a change to the approach; review passes are in the pull request.

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed: a read-only status model shared with `tj dashboard`, Claude's waiting read from its session files, Codex's recorded as a gap |
| 4 Dec 2026 | The store opened read-only and never rebuilt; a blocked review isn't a need |
| 4 Dec 2026 | A session's pull requests come from its records and its items' branch names; review counts parsed per result, unverified until review gate step 5 |
| 4 Dec 2026 | "Recoverable" removed at Tommy's word |
| 4 Dec 2026 | "Finished" and "stopped" follow the lifecycle's facts ([#151](https://github.com/tjentic/tjentic/pull/328#issuecomment-7425528151)) |
| 5 Dec 2026 | Built in the Rust `tj`, following the accepted Rust-only design |
| 5 Dec 2026 | Anchored on the lifecycle design; GitHub reads move to the runtime's poller and a cache file; tabs and Claude come from the launch's records |
| 5 Dec 2026 | Asking Tommy moves to [#406](https://github.com/tjentic/tjentic/issues/406); `tj status` never starts a runtime nor greets a replaced one |
| 5 Dec 2026 | Launch details recorded before the switch ([D6](#8-for-tommy-to-decide)) |
| 5 Dec 2026 | Several items per session; unread pull requests shown as not read; the fetch covers hidden sessions and keeps matched pull requests 30 days after they close; pull requests follow their item's owner |
| 5 Dec 2026 | The runtime parts move to [a sub-design](runtime.md); status requests use the poller's own cadence, with no signal of their own; reader frames carry a version; the text form is a table |

</details>
