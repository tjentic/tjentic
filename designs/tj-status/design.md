# Design: `tj status`

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Requirements | [Requirements](requirements.md) |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318) |
| Shares | The session model with `tj dashboard` ([#319](https://github.com/tjentic/tjentic/issues/319), [its design](https://github.com/tjentic/tjentic/pull/322)), whose tab wrote its first version on 4 Dec 2026 at Tommy's word. This design takes that model and says what it changes. |
| Code read | `main` at `f2ac792`, and the dashboard tab's unpushed `design/319-dashboard` worktree, 4 Dec 2026 |

### In 30 seconds

- One function, `status::gather`, builds the model: every TJ session, joined to its terminal tab, its client's own activity, its tracker item and that item's pull requests. `tj status` prints it, `tj status --json` serialises it, and `tj dashboard` calls the same function. Nothing else holds session state.
- TJ's store says which sessions exist. Today's store misses tabs launched before it recorded launches, so a terminal tab running Claude or Codex that the store doesn't know still shows, marked "not recorded by TJ".
- Claude tells TJ when it is waiting for you, through the status it writes for each process. Codex tells TJ nothing until TJ's runtime connects to its app-server in [core step 3](../core.md#63-step-3-codex-driver-and-relay), so a Codex session's state is "unknown" until then, and the plan records the gap.
- GitHub is read once per repository per minute, in one GraphQL query, however many sessions or readers there are.
- Later, the runtime holds the model and streams each change to subscribers over the socket it already has, so the dashboard stops refreshing on a timer.

---

## 1. Where each field comes from

| Field | Source today | Notes |
| --- | --- | --- |
| Which sessions exist | TJ's store: `sessions` joined to the open `launches`, all projects, since the store is one per user | Unioned with the terminal's tabs whose foreground process is Claude or Codex and that no stored launch names, as `recorded: false`. This covers the 9 of 17 open tabs that older launches never recorded (4 Dec 2026). |
| Project | The session's folder's `origin` remote on GitHub, as `owner/name`; the folder, as `~/…`, without one | Read once per folder per gather |
| Tab title | The launch's `title` in the store; else the terminal's tab title | Kitty's `kitten @ ls` today. Windows Terminal and tmux report no titles TJ can read; the step that adds each records it. |
| Item | The session's `session_links` in the store, as a full URL; else `<repo>#<n>` in the tab title, matched to the folder's repository | The model says which (`item_from: store` or `title`), since a title can be wrong |
| State | Section 2 | |
| Needs Tommy, since | Section 2 | |
| Last moved | The later of the transcript's last change and the client's last status report | Ticks from the stored time; no extra read |
| Recoverable | The transcript exists and its folder does, by [#151](https://github.com/tjentic/tjentic/issues/151)'s rule (L13): a session is covered from its folder or any folder above it, with its repository's worktrees wherever they are | |
| Pull requests | GitHub GraphQL, one query per repository for all its sessions' items: each item's state and its linked pull requests, open or merged | Through your own `gh`, as [the review gate](../review-gate/design.md) reads GitHub |
| Draft, ready or merged | The same query | |
| CI | The head's check runs and statuses, without the `review` context | |
| Review result and counts | The head's `review` status, which only `tj review` sets ([review gate 2.5](../review-gate/design.md#25-the-comment-and-the-status)) | The counts are parsed from its description by a parser beside the code that writes it, so the two can't drift (section 4). |
| Decisions for Tommy | The pull request's description: the top-level list items under a heading containing "for Tommy", such as `## For Tommy to decide` | A description with no such heading counts none |
| Source health | Each source's last successful read and its last error | R8 |

## 2. State and "waiting for Tommy"

The state is the first of these that holds:

| State | When |
| --- | --- |
| Ended | The store records the session ended. Hidden unless `--all`; merged and closed work drops off. |
| Waiting for Tommy | The client says it waits on a permission prompt or a question |
| Running | The client says it is busy |
| Finished, safe to close | Not busy, and its item is closed or all its pull requests merged |
| Idle | The client says its turn is over |
| Stopped | The tab is open and the client has exited |
| Unknown | The client tells TJ nothing |

| Client | How TJ knows today | Gap and when it closes |
| --- | --- | --- |
| Claude | Claude writes `sessions/<pid>.json` in its settings folder for each interactive process: `status` is `busy`, `shell`, `waiting` or `idle`, and `statusUpdatedAt` is when it changed, which is the "waiting since" time. TJ already reads this file to find a running conversation (`history::claude::Profile::running`). It reads it, and never writes or hooks it. | The file is Claude's own and undocumented, so a release can change it. TJ treats a missing or unreadable status as Unknown, never Running. The plan records the gap; TJ's own Claude driver, which sees each `can_use_tool` request ([core step 6](../core.md#66-step-6-claude-driver-headless)), closes it. |
| Codex | Nothing: the Codex screen reports no activity TJ can read | Unknown, and the plan records it. In [core step 3](../core.md#63-step-3-codex-driver-and-relay) TJ's runtime holds a connection to the app-server for each thread; a connection that resumes a thread receives its pending `requestApproval` (tested 30 Nov 2026, [core design](../core.md)), which gives Waiting and its time. |

Needs Tommy holds only what Tommy must do, in order: the client is waiting ("answer its prompt in its tab"); an open pull request lists decisions ("decide 2 points on <URL>"). A blocked or failed review is the agent's to fix, not Tommy's, so it shows on the pull request and not as a need. A session that needs Tommy sorts first, then by state, then the longest still first, as the dashboard's draft already does.

## 3. The interface

- `tj status [SESSION] [--under DIR] [--all] [--json]`. With no argument it covers every project. `SESSION` is a launch id, a native session id or a tab title, as `tj recover <session>` takes them. `--under DIR` narrows to the sessions L13 covers from that folder. `--all` adds ended sessions.
- The text form is one block per session, needs-Tommy first: title, project, state, item URL, the reason and since when, last moved, each pull request's URL, stage, CI, review and counts and decisions, then any source that failed.
- `--json` prints one object: `{"schema": 1, "read_at", "sources": [{"name", "read_at", "error"}], "sessions": [...]}`, each session holding R2's fields and its `pulls` holding R3's. Every timestamp is RFC 3339 UTC; every item and pull request is a full URL; states and stages are lower-case words. A field is added without raising `schema`, and a change to one raises it.
- The Python `tj` hands `status` to `tj-listener status`, as it does `review`, until [core step 8](../core.md#68-step-8-cutover-to-one-tj). It starts nothing, so it doesn't update a build that is behind first.

### The event stream

Built after the one-shot form, on the runtime of [step 2f](../core.md#step-2f-tokio-and-the-runtime):

- A client sends `subscribe_status { under }` on the runtime's socket. The runtime answers with `status { model }`, the whole model as `--json` prints it, then `status_changed { session }` for each session whose fields changed and `status_removed { id }` for one that left the scope.
- The runtime gathers local sources every 2 seconds and GitHub every 60 seconds while any subscriber is connected, and stops when none is, so ten viewers cost one set of reads. A source error is a change to `sources`, sent like any other.
- The frames join `ipc::wire`'s enum. An older runtime ignores `subscribe_status`, so a subscriber that gets no `status` within 2 seconds falls back to calling `status::gather` itself on a timer, which is also what the dashboard does until this ships.

## 4. Rust design

| Question | Answer |
| --- | --- |
| Crates | The existing `tj-listener` package. No new crate: `gh` is already the GitHub client, `serde_json` serialises, `chrono` stamps. The screen's crate is the dashboard's choice ([#322](https://github.com/tjentic/tjentic/pull/322)), not this command's. |
| Modules | `domain::status` (the dashboard tab's): the model, the state and needs rules and the order, plus the ports below. `status`: `gather`, which joins the ports into the model. Adapters, each named for what it adapts: `sqlite::sessions` (existing) lists sessions and links; `history::claude` (existing) reads activity; `history::codex` returns Unknown; `terminal::kitty` (the dashboard's) lists tabs; `github::activity` (the dashboard's) reads items and pull requests. `cli::status` is the command, with `cli::status::json` owning the wire types, as `cli::sessions::json` does. |
| Domain types | The dashboard's `Tab`, `Activity`, `State`, `Item`, `Pull`, `Stage`, `Checks`, `Review`. This design adds to them, which their author has agreed to hear about first: `Tab` gains `launch: Option<TypedUuid<Launch>>`, the store's launch id, `client: Client`, `recorded: bool` (false for a tab the store doesn't know), `item_from: ItemSource`, and `waiting_since: Option<DateTime<Utc>>`; `State` gains `Ended`; `Review::Passed` and `Blocked` carry a `Verdict { blocking, to_fix, filed }` instead of only text. `Sources` holds each source's `Health { read_at, error }`. No domain type derives serde. |
| Review counts | The review gate's `Report` writes the status description. A `Verdict::parse` beside it reads the same counts back, and a test writes every outcome and parses it back. A description it can't read gives `Review` with no counts, shown as "counts unknown", never as zero. |
| Ports | `Sessions` (the store), `Activities` (per client), `Terminal` (tabs), `Tracker` (items and pull requests): each an external boundary with a fake in tests. The clock is read once in `cli::status` and passed in. |
| Errors | `gather` doesn't fail. Each source's failure, the store's included, is recorded in `Sources` and the model keeps what the other sources give (R8): with no store, the terminal's tabs still show, as unrecorded. `cli::status` exits 0 and the text form names each failed source. |
| Panics | None beyond the crate's lint policy. |
| Storage | Reads only, through the existing session queries. `Store::open` builds its schema and replaces a database of another version, so a development build of an always-open dashboard would replace the live store within seconds. `gather` uses a new `Store::open_read_only`: SQLite's `mode=ro`, which `sqlite` already uses for its own reads, and a refusal, as an `OpenError` variant, of any `user_version` other than this build's. The refusal reaches `Sources` as "TJ's store is from another build". No migration. |
| Tests | Unit, in `domain::status`: each state rule, needs-Tommy order and the sort; a Claude `waiting` with its time gives Waiting since then; a missing status file gives Unknown, never Running. Unit, in the review module: every `Report` outcome's description parses back to its counts. Unit, in `cli::status::json`: a fixed model serialises to a checked JSON file, every URL full. Integration, in `tests/it`: `gather` over a real SQLite store with fakes for the terminal, Claude's files and `gh`, covering a recorded session, an unrecorded tab, a linked item, a title-only item, a `gh` failure that keeps the last pull requests and names the source, `--under` scoping, and a store of another schema version left byte for byte unchanged and reported in `Sources`. Native, after build: the installed `tj status --json` with a Claude tab at a permission prompt shows it waiting. The event stream's cases come with its step. |
| Toolchain | No change. |

## 5. Steps

1. **The model and `tj status --json`, today.** Built on the dashboard tab's branch once it is pushed, or merged with it: the store as the list of sessions, the additions in section 4, the review parser, the text and JSON forms, the Python hand-over and `docs/sessions/` updated. The plan records the Claude and Codex gaps.
2. **The event stream** on the runtime, section 3.
3. **Codex waiting**, with core step 3's app-server connection.

## 6. For Tommy to decide

| # | Decision | Recommendation |
| --- | --- | --- |
| D1 | Which sessions `tj status` lists: TJ's store, plus terminal tabs running a client that the store doesn't know, marked "not recorded by TJ"; or only the terminal's tabs, as the dashboard's draft does | Store plus unrecorded tabs. The store is TJ's own record and the acceptance criterion names it; the tabs cover launches that predate it. |
| D2 | Reading Claude's own `sessions/<pid>.json` for "waiting" until TJ's Claude driver exists | Accept, as a read only, recorded as a gap. It is the only way TJ can see the 14-hour prompt today. |
| D3 | Default scope: every project, with `--under DIR` to narrow; or the current folder, as `tj recover`'s L13 does | Every project. Status is for the overview; `--under .` gives recover's scope. |
| D4 | The event stream over the runtime's existing socket, built after the one-shot form | Accept. A WebSocket adds a second transport for no reader that needs one. |

## 7. Change log

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed |
| 4 Dec 2026 | From the dashboard tab's review: the store is opened read-only and never rebuilt, and a blocked review is no longer a need for Tommy. |
