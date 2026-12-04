# Design: `tj status`

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Requirements | [Requirements](requirements.md) |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318) |
| Follows | The [session lifecycle design](https://github.com/tjentic/tjentic/blob/docs/150-session-lifecycle/designs/session-lifecycle/design.md), accepted 3 Dec 2026, which already puts a `tj status` in core step 2i: finished sessions, kept worktrees and open items, with its rule that unknown is never finished. Its step 2i is in review in [#278](https://github.com/tjentic/tjentic/pull/278) and [#285](https://github.com/tjentic/tjentic/pull/285). This design adds the live sessions to that command, and takes "finished" and a session's own pull requests from it. |
| Shares | The model with `tj dashboard` ([#319](https://github.com/tjentic/tjentic/issues/319), [its design](https://github.com/tjentic/tjentic/pull/322)), whose tab wrote a first draft of the model on 4 Dec 2026. Section 5 lists what this design changes in it; that tab has agreed to the changes. |
| Code read | `main` at `f2ac792`; `feature/150-step-2i-work` ([#285](https://github.com/tjentic/tjentic/pull/285)); the dashboard tab's draft; the live store, Kitty's tabs and Claude 2.1.336's session files, read only, 4 Dec 2026 |

### In 30 seconds

- `tj status` stays one command. The session lifecycle's sections stay as that design says. This design adds a **Sessions** section first: every session TJ launched, in every project, with its state, what it needs from Tommy, its own pull requests and when it last moved. `--json` prints the same data.
- One function, `domain::status::service::gather`, builds the model. `tj status`, `tj status --json` and `tj dashboard` all call it.
- TJ's store lists the sessions. Each is matched to its Kitty tab by its launcher's process and start time. A session whose launcher has stopped is shown as stopped, never as running.
- Claude reports when it is waiting for you in a status file it writes for each process. TJ reads that file only. Codex reports nothing TJ can read until [core step 3](../core.md#63-step-3-codex-driver-and-relay), so a Codex session shows "unknown" until then, and the plan records the gap.
- GitHub is read at most once a minute, whoever asks, through a shared cache in TJ's state folder.
- Later, TJ's runtime streams each change to subscribers over its socket.

---

## 1. Where each field comes from

| Field | Source | Notes |
| --- | --- | --- |
| Which sessions | TJ's store: every launch not recorded ended, with its session if bound, all projects. The store is one per user. | A launch is listed even before its session binds, as a Codex launch is until its thread does. Sessions TJ didn't launch, such as a plain `claude` tab, are not listed. On 4 Dec 2026 three of 18 Claude tabs were plain `claude`, two of them personal. |
| Its tab | The Kitty window whose foreground processes include the launch's launcher, by PID and start time, through `session::Wrapper::is_running` | Kitty is the only terminal TJ trusts ([lifecycle, 4 Dec 2026](https://github.com/tjentic/tjentic/blob/docs/150-session-lifecycle/designs/session-lifecycle/design.md#11-status-and-change-log)). With no tab found, as outside Kitty, on Windows or with Kitty's remote control off, the session still shows, with no tab. |
| Title | The launch's title in the store; else the Kitty tab's title; else the session's id | On 4 Dec 2026 no stored launch had a title, so the tab's title is what shows today |
| Project | The item's repository when there is an item; else the GitHub repository the folder's remote names, as #285's look resolves it; else the folder, as `~/…` | |
| Item | The session's linked items in the store (`session_links`), as full URLs; else `<repo>#<n>` in the tab's title, matched to the project's repository, marked as from the title | On 4 Dec 2026 no session had a stored link, so the title is the only source today |
| State | Section 2 | |
| Needs Tommy, since | Section 2 | |
| Last moved | The latest of: the client's last status change, the transcript's last change, and the newest event on the session's pull requests | |
| Recoverable | The transcript exists and the session's folder or recorded worktree does, by the lifecycle's [L13](https://github.com/tjentic/tjentic/blob/docs/150-session-lifecycle/designs/session-lifecycle/design.md#4-decisions) scope | Until step 2k ships L13's forms, `tj recover` reaches it by search |
| Its pull requests | With step 2i, the session's own pull requests, which #285 records (`session_pulls`). Until then, the open or merged pull requests whose head branch is the branch checked out in the session's folder. | Never the issue's cross-references: on 4 Dec 2026 #318 and #319 each listed both #322 and #328, so #319's tab would have shown #318's decisions |
| Draft, ready, merged, CI | One GraphQL request per repository for all its sessions' pull requests: state, draft, head, and the head's check runs and statuses, each read by name | `review` is read by name from both statuses and check runs, and is never counted as CI, so [review gate](../review-gate/design.md) step 5's move to a check run doesn't change this |
| Review | The head's `review` status or check run: its state and its description | Section 3 |
| Decisions | The pull request's description | Section 3 |
| Azure Boards and plain-URL items | Shown with their URL and "not read", with no pull requests. Step 2l reads Azure state. | |
| Source health | Each source's last successful read and its last error | R9 |

---

## 2. State and what needs Tommy

The state is the first that holds:

| State | When |
| --- | --- |
| Ended | The store records the launch ended. Shown only with `--all`. |
| Stopped | The launcher isn't running: the client was killed, or the tab closed without TJ seeing it (the lifecycle's "stopped while open") |
| Waiting | The client reports it waits on a permission prompt or a question |
| Running | The client reports it is busy, or running a command |
| Unknown | The client reports nothing TJ can read. An unknown session is never finished. |
| Finished | The client reports it is idle, and step 2i records the session's work finished. Before 2i, no session is finished. |
| Idle | The client reports its turn is over |

| Client | How TJ knows | Gap |
| --- | --- | --- |
| Claude | Claude writes `sessions/<pid>.json` in its settings folder for each interactive process. `status` is `busy`, `shell`, `waiting` or `idle`; `statusUpdatedAt` is when it changed, so it gives "waiting since"; `waitingFor` says `permission prompt` or `input needed`, which gives the one-line reason. TJ reads a file only when its `procStart` matches that PID's start time, so a killed Claude's last `waiting` never shows. TJ already reads these files to find a running conversation (`history::claude::Profile::running`). It reads, and never writes or hooks them. | The file is Claude's own and undocumented, so a release can change it: an unreadable file gives Unknown. TJ reads the settings folder named by `CLAUDE_CONFIG_DIR`, else `~/.claude`. The store doesn't record which folder a launch used, so a session under another folder shows Unknown. The plan records both gaps. TJ's Claude driver, which sees each prompt itself ([core step 6](../core.md#66-step-6-claude-driver-headless)), closes them. |
| Codex | Nothing: the Codex screen reports no activity TJ can read | Unknown, and the plan records it. In [core step 3](../core.md#63-step-3-codex-driver-and-relay) TJ's runtime connects to the app-server for each thread. A connection that resumes a thread receives its pending `requestApproval` (tested 30 Nov 2026, [core design](../core.md#4-decisions)), which gives Waiting and its time. |

Needs Tommy holds only what he must do, as R5 says:

1. **The client is waiting.** For example: "permission prompt, waiting 14h" or "question, waiting 3m".
2. **An open pull request lists decisions.** For example: "decide 2 points on https://github.com/…/pull/328".

A blocked or failed review is the agent's to fix, so it shows on its pull request and not as a need. The order is: what needs Tommy first, longest wait first; then by state, in the table's order; then longest still first.

---

## 3. Review counts and decisions

- **Review.** `tj review` writes its result into the status description ([review gate 2.5](../review-gate/design.md#25-the-comment-and-the-status)). Each result reports different counts, so the model keeps them as they are:
  - **Passed:** to fix, filed and not filed.
  - **Blocked:** blocking, and its defects and standards findings.
  - **Unfinished**, with the reason.
  - **Running.**
  - **Missing.**
- **Parsing it.** `Verdict::parse` lives beside the review's `Display for Report`. A test writes every result and parses it back.
- **A description it can't read.** That includes one written by another build, or set by hand with `gh`, since agents' shells can set statuses. It gives the result's state with "counts unknown", never zero.
- **Decisions.** TJ parses the description with `pulldown-cmark` and finds the first heading that begins with "For" and contains "decide", such as `## For Tommy to decide`. It counts that section's top-level list items and table rows. A heading inside a code block is not a heading. A description with no such section counts none.
- **Who writes the section.** Today an agent writes it, by the same convention the dashboard's design and this one use. From step 3b, TJ's `pull_request` tool writes and checks the description, so the section becomes TJ's own.

---

## 4. The interface

- `tj status [SESSION] [--under DIR] [--all] [--json]`
  - With no argument, it covers every project.
  - `SESSION` is a launch id, a session id or a title. A title that names several sessions lists them all.
  - `--under DIR` narrows the list to the sessions the lifecycle's L13 covers from that folder.
  - `--all` adds ended sessions.
- **Text form.** A **Sessions** section comes first, needs-Tommy first. Each session takes one block:
  - the title, project, state and item;
  - what it needs, and since when;
  - when it last moved;
  - one line per pull request, with its URL, stage, CI, review and counts, and decisions.

  Any source that failed comes next. The lifecycle's sections follow, as that design shows them.
- **`--json`.** One object:
  - `schema: 1`, `read_at`;
  - `sources`: one `{name, read_at, error}` each;
  - `sessions`: each with R2's fields, and `pulls`, each with R3's.

  Every time is RFC 3339 UTC, and every item and pull request is a full URL. States, stages and review results are lower-case words. A new field doesn't raise `schema`; changing or removing one does. Steps 3 and 4 add their "behind" fields this way.
- **Hand-over.** The Python `tj` hands `status` to `tj-listener status`, as #285 already does. It starts no session, so it doesn't update a build that is behind first.
- **Exit status.** It exits 0 whenever it prints, failed sources included, and 2 when it can't print at all.

### The GitHub cache

- **What it holds.** Every reader shares `status-github.json` in TJ's state folder. It holds the last answer for each repository, the time of that answer, and the last error.
- **When it refreshes.** A reader whose cached answer is under a minute old uses it. Otherwise the reader takes a lock beside the file, refreshes, and writes the file atomically with `atomic-write-file`, which TJ already uses. A reader that finds the lock held uses what the file holds.
- **Errors.** A GraphQL answer with errors and no data is a failure, whatever `gh` exits with. A rate-limited answer stops refreshes until GitHub's reset time.
- **Cost.** One question per pull request, so 20 sessions cost about 20 of the 5,000 points an hour that all `gh` use shares. Once a minute, that is about 1,200 points an hour, whoever is reading.

### The event stream

The stream comes after the one-shot form. It runs on the runtime of [step 2f](../core.md#step-2f-tokio-and-the-runtime):

1. **Connecting.** A subscriber sends `hello` as any session does, then `subscribe_status { under }`. The frame raises the runtime's protocol number. An older runtime closes the connection on it, and the subscriber then falls back to calling `gather` every 2 seconds. It does the same when the connection drops. Until the stream ships, that is the dashboard's way.
2. **What it receives.** The runtime answers with `status { model }`, which is the whole model as `--json` prints it. After that it sends `status_changed { session }` for each session whose fields changed, `status_removed { id }` for one that left the scope, and `sources { … }` when a source's health changes.
3. **The runtime's side.** A subscriber counts as presence, so the runtime doesn't exit while one is connected, and the dashboard starts the runtime through `ensure`. While any subscriber is connected, the runtime runs `gather` every 2 seconds on tokio's blocking pool, since `gather` waits on SQLite, `kitten`, files and the GitHub cache. That way a slow read never holds up message delivery.

---

## 5. Rust design

| Question | Answer |
| --- | --- |
| Crates | The existing `tj-listener` package. One new crate, `pulldown-cmark`, for decisions (below). |
| Modules | `domain::status`: the model, the state and needs rules and the order. `domain::status::ports`: the port traits. `domain::status::service`: `gather`, which joins the ports into the model. Adapters, each named for what it adapts: `sqlite::status` lists unended launches with their sessions, links and own pull requests, read-only; `history::claude` reads activity (existing module); `history::codex` returns Unknown; `terminal::kitty` lists tabs and their foreground processes (the dashboard's draft); `github::status` reads pull requests through the cache. `cli::status` is the command, with `cli::status::json` owning the wire types, as `cli::sessions::json` does. |
| Visibility | `domain::status` and its service are `pub`, for `cli::status` and `cli::dashboard`. Adapters' wire and row types are private to their module. |
| Domain types | `status::Session`: `launch: TypedUuid<Launch>`, `session: Option<session::Handle>`, `client: Client`, `title: Title`, `project: Project`, `tab: Option<TabId>`, `activity: Activity`, `moved_at`, `item: Option<LinkedItem>`, `pulls: Vec<Pull>`, `recoverable: bool`, `ended: Option<DateTime<Utc>>`. `Activity` is `Busy`, `Waiting { since, reason: Prompt }`, `Idle`, `Stopped` or `Unknown`; `Prompt` is `Permission` or `Question`. `LinkedItem` is an item reference plus `from: Store` or `Title`. `Pull` holds a `forge::PullRef`, `Stage`, `Checks`, `Review` and `decisions: u32`. `Review` has one variant per result, each with the counts it really has (section 3). `Project` holds a `forge::Repository` or a folder. `Model` holds `read_at`, `sources: Sources` and `sessions`. `Sources` holds each source's `Health { read_at, error }`. Each type uses the existing `forge` and `tracker` types for URLs and repositories, so a full URL is a type and not a `String`. No domain type derives serde. These replace the dashboard draft's `Tab`, `Item` and `status::Repository`; that tab agreed on 4 Dec 2026. |
| Behaviour | `Session::state()`, `Session::needs()` and the order are methods on the model, since they read only its fields. `gather` is a free function in the service, since it joins several ports. |
| Ports | `Launches` (the store), `Activities` (one per client), `Tabs` (the terminal), `Pulls` (GitHub, through the cache), `Repositories` (`git` remotes), `Processes` (the existing process-table port). Each stands for an external boundary and has a fake in tests. `cli::status` reads the clock once and passes it in. |
| Storage | Reads only. `Store::open` builds its schema, so a development build of an always-open dashboard would replace the live store. `gather` opens the store with a new `Store::open_read_only`, in SQLite's `mode=ro`, with its own `ReadOnlyOpenError`: `Missing`, which means nothing is recorded yet and is not a failure; `Busy`; `OtherVersion { found }`, for any `user_version` but this build's, which leaves the file untouched; and `Unavailable`. A new query in `sqlite::status` lists unended launches. No migration. With step 2i the store is at version 8, and the same query reads `session_pulls` and work states. |
| Errors | `gather` doesn't fail. Each port's error, `ReadOnlyOpenError` included, is recorded in `Sources`, and the model keeps what the other sources give. Each port names its own error enum (`LaunchesError`, `ActivityError`, `TabsError`, `PullsError`), with the cause as its source. |
| Panics | None beyond the crate's lint policy |
| Crate choice | For the description's Markdown, compared on crates.io on 4 Dec 2026: `pulldown-cmark` 0.13.6 (released 30 Oct 2026, 2,269 direct dependents), `comrak` 1.3.0 (3 Dec 2026, 352) and `markdown` 1.0.0 (Apr 2025, 245). TJ chooses `pulldown-cmark`, the most depended on and actively maintained, for tables and code blocks, which hand-written line matching gets wrong. No screen crate: that is the dashboard's ([#322](https://github.com/tjentic/tjentic/pull/322)). |
| Python | `src/tjentic/cli.py` already hands `status` over in #285. If this design builds first, the hand-over comes with it, under the same test. |
| Toolchain | No change |

### Tests

| Acceptance line | Test | Tier |
| --- | --- | --- |
| Lists each session once | A stored launch whose launcher is a Kitty window's foreground process appears once, with that tab; one with no tab appears with none; a plain `claude` tab doesn't appear | Integration, real SQLite, fake tabs and processes |
| Waiting, Claude | A `sessions/<pid>.json` with `status: waiting`, a matching `procStart` and `waitingFor: permission prompt` gives Waiting since `statusUpdatedAt`, with the Permission reason | Unit, `history::claude` |
| Codex unknown | A Codex session gives Unknown, never Finished, even with a closed item | Unit, `domain::status` |
| Stopped | A launch whose launcher isn't running gives Stopped; a status file whose `procStart` doesn't match is ignored | Unit and integration |
| Review counts | Every `Report` result's description parses back to its counts; an unreadable one gives counts unknown | Unit, beside `Report` |
| Decisions | A list and a table under `## For Tommy to decide` count their items and rows; a `#` line in a code block isn't a heading; a cross-referencing pull request of another item isn't the session's | Unit |
| Same data | A fixed model's text and JSON name the same sessions and fields, every URL full; the JSON matches a checked file | Unit, `cli::status` |
| One refresh | Ten `gather`s in a minute against a fake `gh` that counts calls make one call; a rate-limited answer is a failed source and the last pull requests stay | Integration |
| Read-only store | A store of another version is left byte for byte unchanged and named in `Sources`; a missing store gives no sessions and no failure | Integration, real SQLite |
| Installed | The installed `tj status --json`, with a Claude tab at a permission prompt, shows it waiting, with its tab title and its pull requests | Native, recorded in the pull request |

The stream's tests come with its step.

---

## 6. What could go wrong

| Failure | What happens |
| --- | --- |
| Claude changes its session file | An unreadable file gives Unknown and the source's error. Nothing shows as running or idle that TJ didn't read. |
| A reused PID after a reboot | A launcher, or Claude, is matched by PID and start time together, so the new process doesn't match |
| Kitty's remote control is off, or `tj status` runs outside Kitty | Sessions show without tabs and titles fall back to the session id. The terminal source's error says why. |
| `gh` is signed out, rate-limited, or there is no network | The pull requests from the last good answer stay, with its time, and the GitHub source names the failure |
| A development build | It opens the store read-only and refuses another version, so it never replaces the live store |
| An agent reads every project | The model holds only what TJ launched for this user, and is already readable by any process of that user. D3 asks whether an agent's call should default to its own project. |

### Running it

`tj status` needs Kitty's remote control for tabs (`allow_remote_control` and a `listen_on` socket, which TJ's handoffs already need), and `gh` signed in for pull requests. Rolling back is a revert. It writes only the GitHub cache file, which a revert leaves unused.

---

## 7. For Tommy to decide

| # | Decision | Options | Recommendation |
| --- | --- | --- | --- |
| D1 | How `tj status` relates to the session lifecycle's `tj status` (step 2i, in #285) | **One command:** this design's Sessions section comes first and the lifecycle's sections follow; "finished" and a session's own pull requests come from 2i. **Two commands:** this one under another name. That avoids waiting on #285, but means two status commands with two meanings of finished. | One command. To ship today, step 1 builds on `main`, with no Finished state and with pull requests matched by branch. Whichever of it and #285 merges second takes in the other's part, and the second pull request lists what it changed. |
| D2 | Reading Claude's own `sessions/<pid>.json` for "waiting" until TJ's Claude driver exists | Read it, recording the gap. Or show Claude as Unknown until step 6. | Read it, as a read only, with the gap recorded. It is the only way TJ can see a 14-hour prompt today. |
| D3 | Default scope | Every project for everyone. Or every project for Tommy, and the caller's own project when an agent inside a session calls it. | Every project for everyone. Tommy asked for every project; an agent already has the same access to the store, and the JSON names only what TJ launched. |
| D4 | The event stream's transport | The runtime's existing socket, after the one-shot form. Or a WebSocket. | The socket. A WebSocket adds a second transport that no reader needs. |
| D5 | How decisions are found | A heading beginning "For" and containing "decide", parsed as Markdown, until TJ's `pull_request` tool writes the section in step 3b. Or wait for 3b. | The heading now. Waiting leaves decisions unseen for days. |

---

## 8. Steps

1. **The model, `tj status` and `--json`, today.** Built on `main` or on #285, whichever merges first. It includes the read-only open, the GitHub cache, the review parser, the decisions count, the text and JSON forms and the Python hand-over. It updates `docs/sessions/`, and the plan records the Claude and Codex gaps.
2. **The event stream** on the runtime, as section 4 describes.
3. **Finished and own pull requests from step 2i**, if step 1 merged before #285.
4. **Codex waiting**, with core step 3's app-server connection.

This design was checked against the code on 4 Dec 2026, but not on Windows, and its Claude facts hold for Claude 2.1.336.

---

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed |
| 4 Dec 2026 | From the dashboard tab's review: the store is opened read-only and never rebuilt, and a blocked review is no longer a need for Tommy. |
| 4 Dec 2026 | From the independent review: follows the session lifecycle's `tj status` (D1). Sessions come only from TJ's launches, matched to tabs by the launcher's process. Stopped launchers and stale Claude files no longer show as live. A session's pull requests are its own, not cross-references. A GitHub cache meets R8 and R9. Review counts are kept per result. Decisions are parsed with `pulldown-cmark`. Unknown is never finished. Adds the event stream's handshake and presence, and the sections "What could go wrong" and "Running it". |

</details>
