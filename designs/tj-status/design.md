# Design: `tj status`

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026 |
| Requirements | [Requirements](requirements.md) |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318) |
| Shares | Its model with `tj dashboard` ([#322](https://github.com/tjentic/tjentic/pull/322)): this design builds the model, `tj status` and the stream; #322 draws the screen |
| Code read | `main` at `68a6d2fb`, 23 Dec 2026 |

### In 30 seconds

- `tj status` lists every session TJ started: its state, what it needs from Tommy and since when, its pull requests and when it last moved. `--json` prints the same.
- It only reads files: TJ's store, Claude's own status files and a cache the runtime writes. It never asks GitHub, so it answers in under 2 seconds.
- TJ's background runtime, which runs while any TJ session does, asks GitHub about every session's pull requests at most once a minute per repository.
- Claude says when it waits at a prompt; Codex doesn't yet, so a Codex session shows "unknown".

---

## 1. How it works

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    launchers["tj claude and tj codex"]:::outside
    store[("TJ's store")]:::outside
    subgraph boundary["tj status"]
        reader["tj status and tj dashboard"]:::inside
        fetch["GitHub job in TJ's runtime"]:::inside
        cache[("Status cache file")]:::inside
    end
    claude[("Claude's session files")]:::outside
    github["GitHub"]:::outside

    launchers -->|"1 record tab and<br>Claude process"| store
    reader -->|"2 sessions,<br>items, waits"| store
    reader -->|"3 waiting or busy"| claude
    fetch -->|"4 pull requests,<br>once a minute"| github
    fetch -->|"5 answers and errors"| cache
    reader -->|"6 answers and<br>their age"| cache

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | Each launch records its Kitty tab and, for Claude, the Claude process it started |
| 2 | The reader opens the store read-only for sessions, their items and the pull requests they wait on |
| 3 | The reader reads whether the recorded Claude process is busy, idle or waiting, and since when |
| 4 | The runtime asks GitHub about every session's pull requests, at most once a minute per repository |
| 5 | It writes the answers, when it got them and any error |
| 6 | The reader shows each answer with its age, and never asks GitHub itself |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "tj status"
inside.reader = { name = "tj status and tj dashboard" }
inside.fetch = { name = "GitHub job in TJ's runtime" }
inside.cache = { name = "Status cache file", kind = "store" }
outside.launchers = { name = "tj claude and tj codex" }
outside.store = { name = "TJ's store", kind = "store" }
outside.claude = { name = "Claude's session files", kind = "store" }
outside.github = { name = "GitHub" }
moves = [
    { source = "launchers", target = "store", what = "record tab and Claude process", detail = "Each launch records its Kitty tab and, for Claude, the Claude process it started" },
    { source = "reader", target = "store", what = "sessions, items, waits", detail = "The reader opens the store read-only for sessions, their items and the pull requests they wait on" },
    { source = "reader", target = "claude", what = "waiting or busy", detail = "The reader reads whether the recorded Claude process is busy, idle or waiting, and since when" },
    { source = "fetch", target = "github", what = "pull requests, once a minute", detail = "The runtime asks GitHub about every session's pull requests, at most once a minute per repository" },
    { source = "fetch", target = "cache", what = "answers and errors", detail = "It writes the answers, when it got them and any error" },
    { source = "reader", target = "cache", what = "answers and their age", detail = "The reader shows each answer with its age, and never asks GitHub itself" },
]
```

</details>

---

## 2. An example

1. **A Claude tab stops at a permission prompt at 09:12.**
   - Claude writes `"status": "waiting"` and `"waitingFor": "permission prompt"` to its own `sessions/<pid>.json`.
2. **Its pull request asks Tommy two things.**
   - The runtime's next round reads it from GitHub and writes the answer to the cache.
3. **Tommy runs `tj status` at 11:40.** It reads the store, that file and the cache, and prints:

   ```text
   Session          Project          State    Needs you                         Moved
   status-design    tjentic/tjentic  waiting  permission prompt, since 2h 28m   2h 28m ago
     https://github.com/tjentic/tjentic/pull/328  ready  CI passed  review passed (0 to fix)  decide 2 points  read 40s ago
   dashboard        tjentic/tjentic  running                                    12s ago
   GitHub: read 40s ago
   ```

4. **He answers the prompt and ticks both points.** The next read shows the tab running and nothing needing him.

---

## 3. What it shows

### 3.1 Each field's source

| Field | Source |
| --- | --- |
| Which sessions | TJ's store: only what TJ started, so a plain `claude` tab isn't listed |
| Title | The launch's title; else the session's stored title; else its ID |
| Items | The session's linked items, as `tj sessions` lists them |
| Project | The first item's repository; else the folder's `origin` remote; else the folder |
| Last moved | The later of the client's last status change and its conversation file's last change |
| Pull requests | The one the session waits on through `watch_pull_request`, and each open one whose branch's last segment starts with the item's number and `-`, such as `design/318-tj-status`. Kept 30 days after it closes or merges. |
| Pull request facts | The cache: draft or ready, CI, the `review` result and asks ([section 4](#4-review-result-and-asks)). One not yet read shows "not read". |
| Sources | Each source that failed on this read; for GitHub, also when it last succeeded |

Matching by branch name is a gap until the [session lifecycle](https://github.com/tjentic/tjentic/pull/151) records a session's own pull requests. The plan records it.

### 3.2 States

The first row that holds decides:

| State | When |
| --- | --- |
| Ended | The launch records an ending |
| Stopped | No ending, and the launcher process is gone (matched by process ID and start time) |
| Waiting | The client says it waits at a permission prompt or a question |
| Running | The client says it is busy |
| Idle | The client says its turn is over |
| Unknown | The client says nothing TJ can read, or the process table can't be read |

- **Claude.** TJ reads `sessions/<pid>.json` for the Claude process the launch recorded, as `tj recover` already reads those files. TJ only reads it. The file is Claude's own and undocumented, so an unreadable one gives Unknown, and the plan records the gap until TJ's [Claude driver](../core.md#66-step-6-claude-driver-headless).
- **Codex** says nothing TJ can read, so it is Unknown until [core step 3](../core.md#63-step-3-codex-driver-and-relay) connects to each thread's app server.

### 3.3 What needs Tommy, and the order

Only what he must do himself:

1. The client waits at a prompt or question: "permission prompt, since 2h 28m".
2. An open pull request asks him decisions he hasn't answered: "decide 2 points on <URL>".

The list shows what needs Tommy first, longest first; then running, idle, unknown and stopped sessions. A stopped session drops out after 7 days, and an ended one shows only with `--all`.

---

## 4. Review result and asks

- **Review result.** `tj review` writes its result and counts into the `review` status's description ([review gate](../review-gate/design.md)). TJ parses it back; an unreadable one gives the result with counts unknown, never zero. Every result is marked unverified until the review gate moves the status to TJ's own GitHub App, since an agent's `gh` could set it by hand.
- **Asks, until [#406](https://github.com/tjentic/tjentic/issues/406).** TJ counts the unticked task items, or else the list items and table rows, under headings such as `For <name> to decide` or `Needs <name>` in the pull request's description, where `<name>` is the developer's GitHub login or first name. A ticked item, a removed section or a closed pull request clears it. The plan records the gap: asks count only when agents type the heading right.

---

## 5. GitHub, through the runtime

- **When.** TJ's runtime runs while any TJ session holds its connection, as it does today. Each round of its wait poller also asks GitHub about each repository's pull requests, if that repository was last tried over 60 seconds ago. All status requests in a round share one 60-second deadline, and stop while GitHub's remaining budget is under 1,000 points.
- **The cache file.** Written atomically in TJ's cache folder, named for the state folder, so a scratch state folder never shares the live one. It holds each repository's answer, its last attempt, last success and error, and when each pull request's asks were first seen.
- **Readers never start anything.** `tj status` reads the cache file. With no runtime running, it shows the last answers and their age.
- **The stream.** A subscriber connects to the runtime's socket and gets the whole model, then each session that changed. It never starts a runtime and never greets one whose program was replaced, since that greeting makes it retire. With no runtime, it reads every 2 seconds itself.

---

## 6. Decisions

| # | Decision | Options | Recommendation |
| --- | --- | --- | --- |
| D1 | How TJ tells Claude is waiting before its Claude driver | Read Claude's `sessions/<pid>.json`, recording the gap; or show Claude as unknown until core step 6 | **Read it.** It is the only way to see a 14-hour prompt now, and TJ already reads those files. Undecided. |
| D2 | Asks until #406 | Count today's headings, recording the gap; or show none | **Count the headings.** Showing none leaves decisions unseen. Undecided. |
| D3 | The stream's transport | The runtime's existing socket; or a WebSocket | **The socket**: no second transport. Undecided. |
| D4 | Who sees every project | Every caller, agents included; or an agent sees only its own project | **Every caller**, as Tommy asked on 4 Dec 2026. It names only what TJ started for this user. Decided. |

---

## 7. What could go wrong

| Risk | What is done |
| --- | --- |
| Claude changes its session file | An unreadable file gives Unknown and names the source; nothing shows running unless read |
| A process ID is reused | Launchers and Claude are matched by start time too |
| GitHub is slow, signed out or rate-limited | Readers answer from the cache at once, naming the failure and its last success |
| An agent sets `review` by hand | Every result shows unverified until the review gate's App |
| The cache file is lost | Every pull request is read again; only merged ones it alone remembered are lost |
| A script misreads a change | `--json` carries `schema: 1`; changing or removing a field raises it |
| A development build opens the live store | It opens it read-only and refuses another baseline, so it never resets it |

---

## 8. Tests

| Done when | Test | Kind |
| --- | --- | --- |
| 1 | A reopened session is listed once; a folder and a name narrow the list | Integration, real SQLite |
| 2 | A Claude file with `waiting` and `permission prompt` gives Waiting since `statusUpdatedAt`; a Codex session gives Unknown | Unit |
| 3 | A gone launcher gives Stopped; an unreadable process table gives Unknown | Unit |
| 4 | Every review result parses back to its counts; ticking an ask clears it; a heading inside a code block doesn't count | Unit |
| 5 | A fixed model's table and JSON hold the same sessions and fields, every URL full | Unit |
| 6 | 20 sessions across 5 repositories answer in under 2 seconds, with a GitHub round taking 20 seconds | Integration |
| 7 | Ten readers in a minute cause one request per repository; a rate-limited answer is named and the last answers stay | Integration, fake GitHub |
| 8 | A subscriber gets a change within 2 seconds; with no runtime it reads by itself | Integration, real runtime |
| All | The installed `tj status --json` shows a real Claude tab at a permission prompt as waiting | By hand, recorded in the pull request |

---

## 9. Running it and delivery

| Step | What | Needs |
| --- | --- | --- |
| 1 | Launches record their Kitty tab and Claude process; the model, `tj status` and `--json`; the runtime's GitHub job and cache; `docs/sessions/`; the plan's gaps | Tommy's acceptance |
| 2 | The stream | Step 1 |
| 3 | The lifecycle's endings, finished work and pull-request links in place of the branch rule | [#151](https://github.com/tjentic/tjentic/pull/151) built |
| 4 | Codex waiting, from core step 3's app-server connection | Core step 3 |

- **The cost.** Step 1 adds fields to the store's baseline, so the first run of that build resets the live store once, keeping a copy, as every baseline change does while the schema is in development ([when the store is reset](../../docs/sessions/README.md#when-the-store-is-reset)).
- **Rollback.** Install the earlier build and restore that copy. The cache file is left unused.

---

## 10. Rust checklist

| Item | Answer |
| --- | --- |
| Crates | The `tj` crate. One new dependency, `pulldown-cmark`, for the asks: compared on 4 Dec 2026 with `comrak` and `markdown`, it was the most used and maintained, with tables and task lists |
| Modules | `domain::status`: the model, states, needs and order, with `gather`. `cli::status`: the command and its JSON wire types. `github::status`: the runtime's job and the cache file. `history::claude` gains the waiting read. `sqlite` gains a read-only open. |
| Types | `status::Overview`, `status::Session`, `status::Pull`, `status::State`, `status::Activity` (`Busy`, `Waiting { since, prompt }`, `Idle`, `Unknown`) |
| Ports | `Launches` (the store), `Activities` (per client), `Fetched` (the cache file) and the existing `Processes`, each with a fake in tests. The clock is read once and passed in. |
| Errors | `gather` doesn't fail: each port's error goes into the model's sources. Each adapter has its own error enum with only its outcomes. |
| Storage | Read-only: a new open in `mode=ro` under the store's shared lock, which refuses another baseline instead of resetting it. The launch record gains the Kitty socket and window and the Claude process ID and start time. |
| Wire types | No domain type derives serde; `cli::status` and `github::status` own theirs |
| Toolchain | Unchanged |

---

## 11. Open questions

- [ ] D1 to D3 above (owner: Tommy).

Not verified: Windows, and Claude's session file beyond 2.1.336. Code read at `68a6d2fb`, 23 Dec 2026.
