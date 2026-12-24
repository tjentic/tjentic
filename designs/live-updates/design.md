# Design: a publisher's merge reaches every running session

| Fact | Value |
| --- | --- |
| Status | Proposed, 22 Dec 2026; [following an update of `tj`](#8-following-an-update-of-tj) proposed 24 Dec 2026 |
| Requirements | [Requirements](requirements.md), accepted 22 Dec 2026; goal 7 and its done-when lines proposed 24 Dec 2026 |
| Item | [#54](https://github.com/tjentic/tjentic/issues/54) and [#55](https://github.com/tjentic/tjentic/issues/55), core steps 4a and 4b; [#641](https://github.com/tjentic/tjentic/issues/641) |
| Principle | Every plugin a publisher merges reaches every running and every new session within about 2 minutes, from one shared copy on the machine, and nothing you typed is lost. An update of `tj` reaches them too: no session is closed for it, none holds it back and none loses a record |

### In 30 seconds

- A publisher's merge starts the marketplace's pin job, which opens that publisher's pin pull request; it merges on CI alone, in about 2 minutes.
- GitHub tells TJ's notifier, and the notifier tells each machine's `tj runtime` over the one connection it keeps open. While nothing changes, nothing is asked.
- The runtime fetches each new copy once. `tj claude` types `/reload-plugins --force` into Claude's screen when Claude is idle and its box is empty, and its gateway adds changed always-on skills to the next request.
- New sessions start on the newest copies; a running Codex session updates at its next launch until core step 3.
- An update of `tj` itself reaches running sessions too. The new build builds its store beside the old one, takes every record and closes the old one to writes, and each running session restarts its own `tj` processes in place when Claude is idle.

## 1. How it fits together

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    publisher["Publisher"]:::outside
    marketplace[("Marketplace on GitHub")]:::outside
    notifier["TJ's notifier"]:::outside
    subgraph boundary["TJ on your machine"]
        runtime["tj runtime"]:::inside
        copies[("Shared plugin copies")]:::inside
        claude["tj claude"]:::inside
        codex["tj codex"]:::inside
    end
    anthropic["Anthropic"]:::outside

    publisher -->|"1 starts the pin job"| marketplace
    marketplace -->|"2 push webhook"| notifier
    notifier -->|"3 moved"| runtime
    runtime -->|"4 one read"| marketplace
    runtime -->|"5 new copies once"| copies
    runtime -->|"6 moved"| claude
    runtime -->|"7 moved"| codex
    claude -->|"8 requests, plus<br>changed<br>always-on skills"| anthropic

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | A merge starts tj pins move, which opens a pin pull request that merges on CI |
| 2 | GitHub tells the notifier the default branch moved |
| 3 | Over the one connection each runtime keeps open; nothing is asked while nothing changes |
| 4 | The runtime reads the new pins itself |
| 5 | Each changed plugin is fetched once |
| 6 | When Claude is idle and its box empty, TJ types /reload-plugins --force |
| 7 | At its next launch, or through the relay once core step 3 builds it |
| 8 | The gateway adds changed always-on skills as one system message |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "TJ on your machine"
inside.runtime = { name = "tj runtime", kind = "service" }
inside.copies = { name = "Shared plugin copies", kind = "store" }
inside.claude = { name = "tj claude", kind = "service" }
inside.codex = { name = "tj codex", kind = "service" }
outside.publisher = { name = "Publisher", kind = "service" }
outside.marketplace = { name = "Marketplace on GitHub", kind = "store" }
outside.notifier = { name = "TJ's notifier", kind = "service" }
outside.anthropic = { name = "Anthropic", kind = "service" }
moves = [
    { source = "publisher", target = "marketplace", what = "starts the pin job", detail = "A merge starts tj pins move, which opens a pin pull request that merges on CI" },
    { source = "marketplace", target = "notifier", what = "push webhook", detail = "GitHub tells the notifier the default branch moved" },
    { source = "notifier", target = "runtime", what = "moved", detail = "Over the one connection each runtime keeps open; nothing is asked while nothing changes" },
    { source = "runtime", target = "marketplace", what = "one read", detail = "The runtime reads the new pins itself" },
    { source = "runtime", target = "copies", what = "new copies once", detail = "Each changed plugin is fetched once" },
    { source = "runtime", target = "claude", what = "moved", detail = "When Claude is idle and its box empty, TJ types /reload-plugins --force" },
    { source = "runtime", target = "codex", what = "moved", detail = "At its next launch, or through the relay once core step 3 builds it" },
    { source = "claude", target = "anthropic", what = "requests, plus changed always-on skills", detail = "The gateway adds changed always-on skills as one system message" },
]
```

</details>

**Your decisions.** Everything after this section is detail, which the independent review checks against these and the principle.

| # | Decision | Why yours | Proposed |
| --- | --- | --- | --- |
| 1 | TJ types `/reload-plugins --force` into Claude's screen | Reverses [D4](../core.md#decisions-before-building) and a principle | Decided by you, 20 Dec 2026; this pull request rewrites D4, `AGENTS.md` and `VISION.md` to match |
| 2 | `tj claude` runs Claude in a pseudo-terminal TJ owns, whenever it has a terminal | What you see and press | Yes: it looks and behaves the same |
| 3 | Claude's model requests, with your sign-in, pass through TJ on your machine to the address Claude would have used | Your credentials | Yes, after your sign-in check. Remote Control is off; Bedrock and Vertex sessions take changed always-on skills at their next launch |
| 4 | Two GitHub Apps move pins: one starts the pin job, one opens pin pull requests | Credentials | Yes. The first can also stop the marketplace's workflows, since GitHub has nothing narrower; the second posts no status and can't change workflows |
| 5 | Pin pull requests merge on CI alone, one per publisher, where the marketplace grants it and requires a check; Renovate stops moving these pins | Merge authority | Yes. A required check proves each pin moves forward on its publisher's default branch |
| 6 | TJ runs a notifier on Cloudflare, with a third App that only receives pushes, installed on the marketplace and its publishers | A service and its secrets | Yes. The no-service choice is a workaround on GitHub's Event Streams preview ([§4](#4-being-told-of-a-move)) |
| 7 | Running Codex sessions update at their next launch until core step 3 builds the relay | A gap in the principle | Yes |
| 8 | Running sessions follow an update of `tj` by themselves: each restarts its own `tj` processes in place when Claude is idle, with Claude, your draft and the tab untouched | What runs in your tabs | Yes. On Unix; a Windows install doesn't update while a `tj` runs |
| 9 | A changed store is built beside the old one and takes every record. The old one is closed to writes, not emptied, which ends the reset that started each new baseline empty | Your data, and the reset you allowed while the schema is in development | Yes: carry every table. Built first, in its own pull request, because [#641](https://github.com/tjentic/tjentic/issues/641) blocks every store command today |
| 10 | A session that can't follow keeps its conversation, is refused store work with a message and shows in `tj sessions`; TJ never ends it. That is every session open when this ships, and `tj codex` until core step 3 | A gap in the principle | Yes. You restart each when it suits you |

**What being told costs**, per machine:

| | Working on plugins, about 5 merges a day | Ordinary day, no merges |
| --- | --- | --- |
| Requests to GitHub | 5 marketplace reads, plus the new copies | None |
| Connection | One, idle between messages, with a keep-alive every few minutes | The same |
| Money | $0 on Cloudflare's free plan; $5 a month on its paid plan | The same |

---

## 2. A worked example

1. **10:00:00, a pull request merges in publisher `agent`**, changing its `lanes` skill.
   - Its caller workflow starts the marketplace's pin job, and sends no data.
2. **10:00:40, `tj pins move` runs** and pushes branch `tj/pins/agent` with `agent`'s pin moved to the new head.
   - It opens "Pin agent at 68581e6" and arms auto-merge.
3. **10:01:40, the pull request merges**: CI passed, including the `pins` check, which found `68581e6` on `agent`'s default branch and ahead of the old pin, and posted `review`.
4. **10:01:42, GitHub's `push` webhook reaches the notifier**, which sends `{marketplace, commit}` to every connected runtime that follows the marketplace.
   - Each runtime reads the marketplace once, fetches `agent` at `68581e6` once, and sends `Moved` to its sessions.
5. **Each session acts.**
   - **Session A, idle:** TJ checks the new copy, holds your keys, re-points the session's `agent` link, types `/reload-plugins --force`, reads the screen again, and presses Enter. Claude records `Reloaded: …` with no errors, and the gateway sees the next request list the new `lanes`.
   - **Session B, mid-turn:** it waits for the turn to end, then does the same.
   - **If `lanes` is always-on:** the next request of each session carries the new text once, saying it replaces the old.
   - **A running Codex session:** takes `agent` at its next launch.
6. **The old copy goes** once no running process holds it.

---

## 3. Publishing pins

| Part | Design | Why |
| --- | --- | --- |
| Trigger | Each publisher's default branch runs a caller of a reusable workflow, which starts the marketplace's `pins` workflow with the dispatch App's token. The key sits in a `dispatch` environment that only the default branch can use, and the caller uses only GitHub's own actions, pinned by commit | GitHub has no permission narrower than `actions: write` for starting a workflow, so the key is kept where few workflows can read it |
| Pin job | `concurrency: pins`, never cancelled; it installs `tj` from a release whose digest the workflow pins, restoring no cache, runs `tj pins move`, and runs again every 5 minutes to catch a missed start | One run at a time, and no file a pull request's job could save is ever run |
| `tj pins move` | For each publisher the marketplace lists, it reads the default-branch head through GitHub's API. Where that differs from the pin, it writes both manifests on branch `tj/pins/<plugin>`, from the default branch, and opens or reuses that publisher's pull request. When the default branch moves, it writes each open one again on top. Only when the marketplace's `.tjentic/config.toml` says `merge = "agents"` and its ruleset requires at least one check does it arm auto-merge, or, where auto-merge isn't available, wait for CI and merge the exact head itself; otherwise it leaves the pull request open and says why. It closes a pull request whose change is already merged | One pull request per publisher, so one that fails CI holds back only its own publisher; TJ never merges without a grant and a passed required check, as the vision says |
| The `pins` check | `tj pins check`, a required CI job on `pull_request` (opened, synchronize, reopened and edited, so a new base runs it again), installs `tj` the same way and reads the pull request through the API at the event's head commit, never checking it out. In every pull request it fails unless the base is the default branch and each changed or added pin is a commit on its publisher's default branch, compared against the default branch's current manifests. For a pull request the pins App opened it also fails unless only existing plugins' `sha` fields change, each moving forward from the current pin. When it finishes it reads the pull request again and fails if the head has moved. The ruleset requires branches to be up to date before merging and binds the required CI checks, `pins` included, to GitHub Actions; `review` stays unbound. The pins App has only `contents: write` and `pull_requests: write`: no `statuses`, `checks` or `workflows` | Whoever opens it, no pull request merges a pin that was never merged in its publisher. A leaked pins key can open a pull request, but not pass this check against an old base or head, change the workflow, post a status or run its own code in the job. `pull_request` runs in public repositories without the Actions event policy `pull_request_target` needs |
| No review | When the `pins` job passes a pull request the pins App opened, it posts the required `review` status on the head commit it read, with the workflow's own token, as Renovate posts it on its own updates since [renovate-config#25](https://github.com/tommystandards/renovate-config/pull/25) and [#26](https://github.com/tommystandards/renovate-config/pull/26). Anyone else's pull request still needs `tj review`. `tj review` and Renovate post `review` as they do now | A pin needs CI, not review: it points only at commits reviewed and merged in their publisher |
| Held back | The notifier also receives each publisher's pushes. When a publisher's head stays unpinned for 15 minutes, it tells the runtimes, and `tj sessions` shows "`agent` is behind its publisher since 10:00" | A red pin pull request is never silent |
| Renovate | It stops moving the marketplace's pins | Two movers would race. It rewrote [marketplace#55](https://github.com/tommystandards/marketplace/pull/55) 12 times from 20 to 22 Dec as publishers moved |

---

## 4. Being told of a move

| Option | Told within | What runs | Verdict |
| --- | --- | --- | --- |
| **Notifier: a GitHub App's `push` webhook to a Cloudflare Worker, which tells each machine over a WebSocket** | 1 to 3 s (not measured) | A Worker and a Durable Object | **Chosen**: it subscribes to the event needed, works for any owner who installs the App, and is no preview |
| GitHub Event Streams, through a pull request kept open whose head is the default branch | Seconds | Nothing hosted | A preview that may change at short notice, pull requests only, 24-hour subscriptions; the standing pull request is a workaround |
| ntfy or smee, a public channel the webhook posts to | Seconds | Nothing | The channel name is its only secret; a free service with no guarantee |
| `gh webhook forward` | Seconds | Nothing | One forwarder per repository; GitHub says not for production |
| A self-hosted Actions runner on each machine | Seconds | A runner per machine | Runs workflow code on your machine |
| Asking on a timer | The interval | Nothing | You rejected it: 17,280 requests a day per machine |

| Part | Design | Why |
| --- | --- | --- |
| The notifier App | Its own App, not TJ's: the `push` event and `contents: read`, which GitHub requires for `push`. Owners install it on a marketplace and its publishers only. The Worker holds its webhook secret, never its private key | No other repository sends it anything, and a leak of the Worker's secrets can forge hints, nothing more |
| Filter | The Worker keeps a push only when its `ref` is the repository's default branch | `tj/pins/*` pushes wake nobody |
| Message | `{marketplace, commit}`. The runtime treats it as a hint and reads the default branch itself, with your `gh` login | A false message causes one read, never unmerged code |
| Subscribe | A session sends `Follow` with its repository's declared marketplace to the runtime, which keeps one WebSocket to the notifier for all it follows. The notifier serves public marketplaces only, and limits connections per address and in total | It reveals nothing not already public, and one client can't use up the plan |
| Catch-up | The notifier keeps each marketplace's last commit and sends it on connect and reconnect; the runtime reads only when it differs from its own | A move made while asleep or offline arrives once |
| A lost webhook | A scheduled workflow in the notifier's repository holds the notifier App's key and every 5 minutes asks GitHub for failed deliveries and requests them again | One check for everyone, and the key stays out of Cloudflare |
| Without the notifier | A private marketplace ([#463](https://github.com/tjentic/tjentic/issues/463)), or one whose owner hasn't installed the App, updates at each session's next launch, and `tj sessions` says live updates are off for it and why | No hidden timer |
| A move | The runtime reads the manifest at the new commit and fetches each changed copy once under `revisions.lock`. The store's commit for that marketplace moves only once every copy it needs is on disk; a failed download is tried again after 30 seconds, 2 minutes and 10 minutes. Then the runtime sends `Moved {marketplace, commit}` to each follower | An offline launch always finds the copies its commit needs |
| Several marketplaces | The store keeps one row per marketplace, read by the repository each session declares ([#535](https://github.com/tjentic/tjentic/pull/535)) | One project's move never changes another's pins |

---

## 5. Claude: reloading plugins

| Part | Design | Why |
| --- | --- | --- |
| When it applies | When `tj claude`'s standard input and output are a terminal. Otherwise, as in the native cases, Claude runs as today, still through the gateway, and headless reloads wait for core step 6's `reload_plugins` request | There is no screen to type into |
| Processes | `tj claude` keeps your terminal, the store and the gateway, and starts a hidden `tj pty` child that owns a pseudo-terminal; on Unix a hidden `tj` leader leads it and starts Claude in its own process group | Ctrl+Z broke with Claude as the pseudo-terminal's leader; the leader fixed it (spike, 2.1.354) |
| Copying | Two threads copy your keys in and Claude's output out unchanged; the output also feeds a screen model. Resizes pass through; the screen model never answers terminal queries | Your terminal answers Claude's queries, as today |
| Terminal restore | Each of the two processes watches the other. Whichever survives writes a fixed reset (main screen, mouse and paste modes off, cursor shown) and restores your settings | `kill -9` of either left the alternate screen and mouse reporting on (tested for the child) |
| Plugin slots | Claude gets `--plugin-dir <session>/plugins/<slot>` for each plugin and four spare slots, each a link TJ points at a copy, or at an empty plugin TJ writes: a symbolic link on Unix, a junction on Windows | A plugin a pin newly needs takes a spare slot; a dropped one points at the empty plugin. Past four, `tj sessions` says a restart is needed |
| Checking the copy | Before a reload, TJ reads the new copy's manifest and skills as `revisions` does at launch; a copy that fails isn't loaded | A broken revision never reaches the session |
| The gate | All hold: Claude's `sessions/<pid>.json` says `idle` with no `waitingFor`; the screen shows the box between its border lines with the `❯` prompt (not `!` shell mode) and no dialog; no character in the box is undimmed, so a dimmed suggestion counts as empty; vim mode is off or `-- INSERT --` shows; you pressed nothing for 300 ms | The record once said `idle` with a permission prompt open (tested) |
| Typing | TJ holds your keys, reads the gate again, re-points the slots, and writes `/reload-plugins --force`. 400 ms later it reads the screen and record again: only if the box holds exactly that text, the record says `idle` and no dialog shows does it press Enter. Otherwise it deletes the text with backspaces if the box still shows it, points the slots back and records why. Your held keys go in, in order, once the reload is confirmed or has failed | Nothing is typed into a dialog you didn't see, and no key of yours lands inside TJ's command |
| Confirming | Within 60 seconds Claude's conversation file gets a `local_command` row starting `Reloaded:`, with no plugin errors, and the next request the gateway sees lists the new copy's skills. On errors or a refusal, TJ points the slots back and reloads the old copies the same way | A reload that loaded a broken plugin never counts as done |
| Shown | Each session's update state, wanted commit and reason go in the store's `updates` table, and `tj sessions` shows "update waiting since …, because …" | You can see a session that's behind |
| Not used | A key binding for the reload kept a draft, but Claude reads key bindings only from your own `keybindings.json` | TJ would have to edit your file |

---

## 6. Claude: always-on skills through the gateway

| Part | Design | Why |
| --- | --- | --- |
| Where | `tj claude` serves `http://127.0.0.1:<port>/s/<random>` on a thread of its own, and passes it as `env.ANTHROPIC_BASE_URL` in `--settings`, which outranks project and user settings. It forwards every request and streamed answer unchanged to the address Claude would have used: `ANTHROPIC_BASE_URL` from your environment or your user settings, in Claude's own order, else `https://api.anthropic.com`. Managed settings outrank `--settings`, so where they set `ANTHROPIC_BASE_URL` Claude would never reach TJ: `tj claude` then starts no gateway, and `tj sessions` says always-on changes wait for the next launch. A project's own `.claude/settings.json` or `settings.local.json` counts only once Claude's own record says you trusted that folder; otherwise TJ ignores its address and `tj sessions` says so | Your provider and your employer's gateway keep working, the native rig's stand-in model stays the target, and an untrusted repository can't choose where your sign-in goes |
| Not used | With `CLAUDE_CODE_USE_BEDROCK` or `CLAUDE_CODE_USE_VERTEX`, `tj claude` starts no gateway, and `tj sessions` says always-on changes wait for the next launch | Those requests are signed, so TJ can't change them |
| Only its own conversation | Only requests whose `x-claude-code-session-id` is this session's, its subagents' included, get changes; any other program that reaches the address, such as a nested `claude`, is forwarded unchanged. `tj`'s own reviews drop a TJ gateway address from their environment. A program that outlives the session loses the address, which the risks record | Programs started from the session stay apart from it |
| Adding | When a session's always-on skills change, its next main request gets one `system` message after the newest message, opening "TJ's always-on skills changed. These replace the always-on skills above and any earlier change", then the current text and the names of skills no longer in force. Later requests carry it at the same place | Swapping `system` makes Anthropic's current models refuse earlier thinking; adding kept the cache (tested) |
| After `/compact` | When the history no longer holds it, the current text goes in again after the newest message | Compaction drops it (tested) |
| Subagents | A subagent's requests get the current subagent skills as a system message after their first message | Claude never sends `--append-subagent-system-prompt-file` to an interactive subagent (2.1.348, 2.1.354) |
| Resume | The store's `applied_rules` keeps each conversation's exact appended text, TJ's hint included. A resume starts Claude with it, and the gateway adds any difference. A conversation with no row is resumed as today, once, and recorded from then on | `system` stays as it started wherever TJ knows it |
| Untouched | `count_tokens`, auxiliary requests and every header, including `anthropic-beta` and `safeguards` answers | Auto mode stays on with a subscription |
| Logs | Only failures: the path, status and error. Never a body or a header | A routine request leaves no line |

---

## 7. Codex

Until core step 3, a running Codex session keeps its plugins and rules, and its next launch takes the newest copies. Core step 3 builds the relay; this design adds the switch to it, at a turn's end:

1. The app-server runs with `thread_unload_delay_secs = 0` on every `thread/start` and resume.
2. The relay holds the screen's requests, and holds back `thread/closed` and the `notLoaded` status, or Codex's screen exits and drops the draft.
3. It unsubscribes every connection, waits for `thread/closed`, and resumes the thread on the screen's own connection with the new plugin `config`, both hook hashes (`trusted_hash`, `trusted_content_hash`) and `developerInstructions`.
4. It releases the held requests. The first `turn/start` after the switch carries the new rules as `additionalContext`, since Codex applies new instructions fully only after its next compaction.

Tested with Codex 0.172.0: about a second; the draft, and a prompt typed during the switch, both survived.

---

## 8. Following an update of `tj`

`tj` updates itself before it starts a session or a review ([install and self-update](../rust-only/design.md#27-install-and-self-update)), and the runtime retires when its program is replaced ([core](../core.md#starting-and-stopping-the-runtime)). This section adds what the store and the open sessions do then.

Today every session holds the store's lock for its whole life. A build with a changed store can't open it until all of them exit, and then starts it empty ([when the store is reset](../../docs/sessions/README.md#when-the-store-is-reset), [#641](https://github.com/tjentic/tjentic/issues/641)).

**An example.** `tj review` in one tab updates `tj` while three sessions run.

1. **14:00:00, `tj review` finds `tj` behind**, rebuilds it and starts again as the new build, whose store has a new table.
   - It reaches the runtime, which finds its program replaced, tells its sessions and exits.
2. **14:00:01, the new build finds no store of its own** and builds `store-20261224000000.sqlite3` beside `store-20261220000000.sqlite3`.
   - One transaction **seals** the old store, so it refuses every later write, and **carries** every row across. The review goes on: nothing waited for a session.
3. **Each session follows.**
   - **Session A, idle:** `tj claude` writes down what only it holds, its **hand-over**, the new `tj` checks it, and `tj claude` **restarts in place** as the new build: the same process in the same tab. Claude and the draft in its box are untouched.
   - **Session B, mid-turn:** it follows when the turn ends. A wait its agent registers meanwhile lands in the new store, because `tj mcp` restarts in place before the call.
   - **Session C, a `tj codex` session:** it can't follow until core step 3. It keeps its conversation, and `tj sessions` shows:

     ```text
     codex 7c1e9a52  build 4e312943, can't follow since 14:00: tj codex can't restart in place yet. Restart it: tj recover 7c1e9a52
     ```
4. **The old store stays**, sealed, as the copy of what the old build held.

**The store.**

| Part | Design | Why |
| --- | --- | --- |
| One file for each schema | The store is `store-<version>.sqlite3` in TJ's state folder, named for the newest migration its build embeds. A build opens only the file of its own version, and a file's tables never change once it is built. `store.sqlite3`, the store of every build before this design, counts as the oldest | No process meets a schema it wasn't built for, whatever it keeps open |
| No lock for life | Having the store open takes no lock. Only a `tj` that must build its store takes `store.build.lock`, while it builds; another `tj` starting then waits for it, up to 10 seconds, and finds the store built | The lock every session held for its life is what kept a new build out. A `tj` now waits only for another builder, never for a session |
| Built beside the old one | A `tj` with no store of its version reaches the runtime first, so an older build's runtime retires; a runtime that finds its store sealed retires too. It then opens its new file with the newest older store, if there is one, attached, and one transaction over both files builds the schema, seals the old store and carries its rows. Both files use SQLite's rollback journal, as every store `tj` has made does, so SQLite commits the two as one. A builder that finds the older store in another journal mode refuses it, naming the mode, since a stop halfway could then seal one file and not build the other | The transaction waits only for a write in progress, up to 10 seconds. No write falls between the seal and the copy. A builder stopped halfway leaves the old store in use, unsealed, and the new file empty (tested, with a builder killed mid-transaction) |
| Every row is carried | Each table is copied by column name, with its `AUTOINCREMENT` counter; a column only the new schema has takes its default, and foreign keys are checked at the commit. Where the new schema lacks a table or column of the old one, or needs a rename, a split or a tighter rule, the change ships a `carry.sql` beside its migration, which runs in the same transaction in place of the copy of the tables it names. A row that won't load, or a lacking table or column that `carry.sql` doesn't cover, fails the build: the new `tj` refuses the store, naming the table, and the old store stays in use | Sessions' item links, waits, handoffs, messages, holds and copies are rows like any other, and a store that started empty is how they were lost. Nothing is dropped unless a change says so |
| The seal | The old store gets, on every table, triggers that refuse each insert, update and delete with "this store was replaced by store-<version>.sqlite3 for a newer build of tj: run the command again, or restart this session". A `sealed` table in it names its successor and the time. Reads still work | SQLite enforces it, not the process, so it holds for a build that knows nothing of it, the sessions open today included (tested: a connection opened before the seal is refused at its next write, an upsert and an `INSERT OR IGNORE` included, and a refused write leaves no journal) |
| Holds and copies | The rows of `copies`, `copy_files` and `loaded` are carried like the rest, so the new runtime's sweep still vouches for every folder a running session loads, by the process and start time that hold it | These are the rows the lifelong lock protected ([plugins at their pins](../rust-only/design.md#24-plugins-at-their-pins)) |
| An older build afterwards | A build whose own store is sealed, or that finds a store newer than its own, refuses it, naming the newer version, as a build refuses a newer store today. No build builds from a newer store | A rollback can't split the records between two stores |
| Old stores | A sealed store is the copy of what its build held, so the reset's own `.bak` copy goes. The copy an update takes before it builds stays as it is. The `tj` that builds a store then removes sealed ones beyond the three newest, but never `store.sqlite3`, which a build from before this design would make again, empty. Removing a sealed store that a process still has open harms nothing, since its writes were refused already | No pile of old stores, and a copy from before each update for the rollback |

**The sessions.** A session's long-lived `tj` processes are `tj claude`, `tj pty` and its leader, and the two Claude starts, `tj watch` and `tj mcp`. `tj recover` with a session opens one as `tj claude` does. This part is for Unix; the last rows say what Windows and `tj codex` do.

| Part | Design | Why |
| --- | --- | --- |
| Told | Every command that checks for an update then reaches the running runtime, as a launch does today. An older build's runtime retires and tells each session, which also notices when its link to the runtime closes. On that, and before each store job, a long-lived `tj` checks whether the file at its program's path is still the one it started from, by file identity, as the runtime does. A write the seal refuses means the same | The runtime notifies sessions, as for a pin move. A process that missed the message still finds out before it next touches the store |
| When | `tj claude` follows when Claude's record says `idle`, no model request is passing through the gateway, no typed reload is under way and its own store job, if one runs, has finished. A draft, a dialog or a waiting prompt doesn't hold it back | Nothing is typed and the screen isn't touched, so only work in flight matters. A busy session follows when its turn ends |
| The hand-over | `tj claude` writes `handover.json` in the session's folder, readable by you alone. It holds a format number and what neither the store nor that folder holds: the launch and its `tj pty` child, the descriptors of its channel to `tj pty` and of the gateway's listening socket, the gateway's address and upstream, your saved terminal settings, and the screen model as `vt100`'s `state_formatted` writes it | The new build reads everything else where it already is: the slots in the folder, and the process groups, the update state and `applied_rules` in the store |
| Checked first | Holding the install's update lock, the old process runs the installed program as `tj adopt --check <file>`. That reads the hand-over as the real start would and exits 0 only if it can take every part. On anything else the session stays on its build and removes the file | Replacing a process can't be undone, so the new build says yes before the old one lets go, and no update lands between the answer and the jump |
| In place | The thread that started the session's children clears close-on-exec on the handed-over descriptors, through `nix`'s safe calls, and replaces the process with `tj adopt <file>` by `exec`. The process ID, its start time, the terminal and its children stay. The signals that end a session are blocked across the jump and handled once `tj adopt` is ready. `tj adopt` removes the file, opens its own store, building it if it is the first, reaches the runtime, sends `Follow` and `Hold` again and records in `updates` that the session runs this build | The shell, `tj pty`, Claude and the holds all still see the same process. Linux signals a child when the thread that started it exits, and `exec` ends every other thread (tested: the child survived only when its starting thread made the call) |
| The gateway across the jump | The old process stops accepting requests, checks once more that none is passing through, and only then jumps. Its listening socket is handed over, so a request that arrives meanwhile waits in the socket's queue for the new process. The gateway answers every request with `Connection: close`, so Claude keeps no idle connection for the jump to break | No request is lost or cut |
| After the jump | A `tj adopt` that can't open its store or reach the runtime still copies keys and output and forwards model requests unchanged, and shows as unable to follow | Your conversation outlives TJ's own trouble |
| `tj pty` and its leader | They open no store and speak only to `tj claude`, over a channel with a number of its own. A new `tj claude` that speaks their number leaves them running. One that doesn't asks each to restart in place the same way, keeping the pseudo-terminal's descriptor | They only copy bytes, so most updates leave them alone |
| `tj watch` and `tj mcp` | Each opens the store for one job at a time and checks its program before each. Replaced, it restarts in place between jobs, with its pipes to the client and `tj watch`'s subscription lock kept. `tj mcp` waits until no call is running and its reader holds no unread byte, hands over the client's `initialize`, starts through `rmcp`'s `serve_directly`, which skips the handshake, and tells the client its tool list changed | The client started them, so nothing else can replace them, and they do the session's store work |
| `tj codex` | Until core step 3 it can't follow. Its records are carried, its `tj mcp` follows as above, and the session shows as waiting for a restart. The relay of core step 3 brings its hand-over | Nothing in `tj codex` owns Codex's connection yet: the gap of decision 7 |
| Windows | The store is built beside the old one there too. No session follows, because nothing updates there while a `tj` runs: a Windows install is updated by hand once every `tj` is closed ([install and self-update](../rust-only/design.md#27-install-and-self-update)) | Windows can't replace a running program |
| A session that can't follow | TJ never ends it, and it keeps its conversation. The seal refuses its own store writes, and a notice for it waits in the new store. The new runtime finds it: a launch the store holds as running whose process is alive, and which greeted the runtime as another build or never greeted it. The runtime records the session, its build and the reason in `updates`, with one `Report`, and `tj sessions` shows it with the `tj recover` that restarts it. The cases: a session whose build can't restart in place, as every build before delivery step F, a hand-over the new build refused, and `tj codex` until core step 3 | It is never silent and never in the way, and you restart it when it suits you |

---

## 9. What could go wrong

| Risk | What is done |
| --- | --- |
| The pins App's key leaks | Its holder can open pull requests, never merge one: the App posts no status and can't change workflows, and the `pins` check, which runs no code from the pull request, fails anything but existing pins moving forward on their publishers' default branches |
| The dispatch App's key leaks | Its holder can start, stop or disable the marketplace's workflows, and so freeze pins. The key is readable only by default-branch workflows in a `dispatch` environment, and a freeze shows in `tj sessions` as plugins behind their publishers |
| The notifier's secrets leak | The webhook secret can forge hints, which cause reads; the Worker holds no App key |
| Strangers connect to the notifier | They learn only public commits; connection limits keep the plan's allowance for real machines |
| The notifier is down | Sessions keep what they have; the next message or reconnect brings the newest commit, and new sessions read the marketplace at launch |
| One publisher's head fails the marketplace's CI | Only its own pull request stays red; `tj sessions` shows it behind after 15 minutes |
| A download fails | The marketplace's commit doesn't move until every copy is on disk, so launches use the last complete one |
| A broken revision | TJ's check refuses it before the reload; Claude's errors point the slots back; the session shows the update waiting |
| Claude's screen layout changes in a new version | When the screen model can't find the box, TJ types nothing and shows the update waiting; a native case runs on each pinned Claude version |
| A dialog opens while TJ types | Enter is pressed only after a second read of the screen and record |
| An untrusted repository names a model address in its settings | TJ ignores it until you trust the folder in Claude, so your sign-in goes only where you chose |
| A program started in a session outlives it | Its model requests fail once the gateway's address is gone |
| The gateway fails | It is in `tj claude`, so it fails only with its own session; Claude's own retries apply |
| `tj claude` and `tj pty` are killed at once | Nothing of TJ is left to restore your terminal; `reset` does |
| Kitty's keyboard protocol | TJ types plain text, which every keyboard mode reads the same; a native case runs in kitty |
| Windows | ConPTY is untested; the Windows native cases in §10 must pass before release |
| A `tj` is stopped while it builds its store | The transaction over both files rolls back: the old store stays in use, unsealed, and the next `tj` builds again |
| A row won't load into the new schema | The build fails whole and the new `tj` refuses the store, naming the table. The old store and its sessions carry on, and CI carries a full store of the previous schema on every schema change, so it fails there first |
| A process of an older build writes after the seal | SQLite refuses the write with the seal's message, whichever build the process is, so nothing it writes reaches either store |
| The new build can't take a session's hand-over | `tj adopt --check` says so before the old process lets go. The session stays on its build and shows why |
| The new build fails after the jump | It still copies keys and output and forwards requests. If it dies, `tj pty` restores your terminal as for any death of `tj claude`, and `tj recover` reopens the conversation |
| A session from before this design reads its sealed store for notices | Its notices wait in the new store until it is restarted, and `tj sessions` shows it can't follow |
| Sessions that can't follow pile up | Each shows with its reason, and none holds back an update or a store command |
| A development build opens your real store | It builds its own beside yours and seals yours, so your installed `tj` refuses it until the [rollback](#11-running-it). Scratch folders stay the rule ([verify a contribution](../../AGENTS.md#verify-a-contribution)) |

---

## 10. Tests

"Native, terminal" runs `tj claude` inside a pseudo-terminal the test owns: `tmux` on Unix, ConPTY through `portable-pty` on Windows. Both run in CI.

| Case | Done when | Tier |
| --- | --- | --- |
| A merge to a disposable publisher is pinned in a disposable marketplace within about 2 minutes | 1 | Live GitHub, in the marketplace's CI |
| `tj pins move` with nothing changed opens nothing, reuses an open pull request, and writes one again when the default branch moves | 1 | Integration, fake GitHub |
| The `pins` check fails any pull request whose pin is not on its publisher's default branch, or whose base isn't the default branch; for a pins App pull request it also fails a pin moved back, a changed source and any other file; it runs again when the base changes and fails when the head moved during the run | 1 | Integration, fake GitHub |
| `tj pins move` leaves a pull request open where the ruleset requires no check | 1 | Integration, fake GitHub |
| Without `merge = "agents"` in the marketplace's `.tjentic/config.toml`, a pin pull request stays open | 1 | Integration, fake GitHub |
| An idle `tj claude` reloads within 10 seconds of a move, and its next request lists the new skill | 1 | Native, terminal |
| A draft, a dialog, a waiting permission prompt or `!` shell mode gets no typing, and the box is unchanged | 2 | Native, terminal |
| A dimmed suggestion in an empty box doesn't stop the reload | 2 | Native, terminal |
| A dialog that opens after TJ types gets no Enter, the typed text is removed, and a key pressed meanwhile arrives after it | 2 | Native, terminal |
| A mid-turn session reloads when its turn ends | 3 | Native, terminal |
| A changed always-on skill reaches the next request of the session and of a subagent, saying it replaces the old; earlier requests are byte-for-byte unchanged | 4 | Native, stand-in model |
| A resume keeps `system` as it started; one with no stored text is recorded | 4 | Native, stand-in model |
| `tj claude` without a terminal still adds a changed always-on skill | 4 | Native, stand-in model |
| A nested `claude` started from the session reaches its model unchanged | 4 | Native, stand-in model |
| An untrusted folder's `.claude/settings.json` address is ignored, and the gateway forwards to your own | 4 | Native, stand-in model |
| Managed settings that name an address start no gateway, and `tj sessions` says so | 4 | Native, stand-in model |
| Two projects: each reloads only what it selects; an unchanged marketplace causes no request | 5 | Native, fake notifier |
| A push to a branch other than the default wakes nobody | 5 | Notifier tests |
| A webhook with the wrong signature is refused; a false message causes one read and no reload | 5 | Notifier tests |
| A broken revision, a reload with plugin errors and a refused reload each keep the old copies, record a report and show in `tj sessions` | 6 | Native, terminal |
| A pin pull request that fails CI holds back only its publisher, and `tj sessions` shows it behind | 6 | Integration, fake notifier |
| A runtime that reconnects after a move reads once; one that reconnects with nothing moved reads nothing | 7 | Integration, fake notifier |
| A download that fails leaves the store's commit where it was, and an offline launch starts | 7 | Integration, real files |
| `kill -9` of `tj pty`, and of `tj claude`, each leave your terminal usable | 7 | Native, terminal |
| A session loads one copy of each selected plugin, the pinned one; a pin that newly needs a plugin loads it in a spare slot | 8 | Native, terminal |
| A project that names a plugin the marketplace doesn't list fails to launch, and a reload naming it fails, each naming the plugin and the file | 8 | Integration, real files |
| Codex: the relay switch keeps the draft and a prompt typed during it; hooks run after a pin changes them; a thread mid-turn finishes on the old folder, which stays until no `loaded` row names it; after `/compact` and an automatic compaction the first request carries the new conventions and none of the old | 9 | Native, terminal, in core step 3 |
| Two projects declaring different marketplaces each follow their own | 10 | Integration, fake notifier |
| With a process of the previous schema's build holding its store open, a `tj` with a new schema runs a store command at once. The older process's next write fails with the seal's message, and neither store holds it | 11 | Integration, real SQLite, two processes |
| The same with `store.sqlite3` and its lock held shared, as every build before this design holds it for a session's life | 11 | Integration, real SQLite, two processes |
| A `tj` killed while it builds leaves the old store taking writes, and the next `tj` builds the new one. Two that start at once build one store | 11 | Integration, real SQLite, real processes |
| A store of the previous schema with a row in every table is carried whole, its `AUTOINCREMENT` counters included. A copy a running process holds is still on disk after the new runtime's sweep | 12 | Integration, real SQLite and files, from a checked-in store of the previous schema |
| A row that won't load, and a table or column the new schema lacks that `carry.sql` doesn't cover, each fail the build, name the table and leave the old store unsealed. An older store in write-ahead-log mode fails it too, naming the mode | 12 | Integration, real SQLite |
| An idle `tj claude` restarts in place within 10 seconds of its program being replaced. Its process ID is the same, Claude and `tj pty` still run, the draft in the box is unchanged and the next model request passes the gateway | 13 | Native, terminal |
| A mid-turn session restarts in place when its turn ends, and no streamed answer is cut | 13 | Native, terminal |
| `tj mcp` restarts in place between calls: a call in flight finishes first, and the next one writes to the new store with no second `initialize`. `tj watch` prints a notice recorded after the update | 13 | Native, stand-in model |
| A hand-over the new build refuses leaves the session on its build, typing and forwarding as before, and `tj sessions` shows it with the reason | 14 | Native, terminal |
| A session of a build that can't restart in place, and a `tj codex` session, each keep their conversation. Their own store writes fail with the seal's message, and `tj sessions` shows each with the `tj recover` that restarts it | 14 | Native, both clients |
| A build that finds its own store sealed, or a newer one beside it, refuses the store and names the newer version | 14 | Integration, real SQLite |

---

## 11. Running it

1. **You** run the real sign-in check in [PR #614](https://github.com/tjentic/tjentic/pull/614)'s description. If it fails, this design comes back to you.
2. **You** create the dispatch and pins Apps and install them on the marketplace; you put the dispatch key in each publisher's `dispatch` environment and the pins key in the marketplace's `pins` environment.
3. **You** create the notifier App and the Cloudflare Worker in your account, and install the App on the marketplace and its publishers.
4. **You** bind the marketplace's required CI checks to GitHub Actions, leaving `review` unbound, and limit its `pins` environment to the default branch; once a pull request that ran the `pins` check has merged, you add `pins` to the required checks.
5. An agent merges the marketplace's workflow and `pins` check, each publisher's caller, and the notifier, then ships `tj`.
6. Nobody does anything for the store or the open sessions. The first `tj` with delivery step S builds its store beside `store.sqlite3` and seals that. The sessions open then were started before `tj` could restart in place, so `tj sessions` lists them as unable to follow, and you restart each when it suits you.

**Rollback:** disable the marketplace's `pins` workflow and turn Renovate back on; a `tj` release from before this change runs Claude as today.

An earlier build refuses a store newer than its own. To go back to one, install it pinned, move the newer `store-<version>.sqlite3` aside, and put the copy the update took before it built in place of the earlier build's store, as [keep TJentic current](../../docs/sessions/README.md#keep-tjentic-current) says today. What was recorded after that copy is lost.

---

## 12. Delivery

| Step | Repository | Holds | Needs |
| --- | --- | --- | --- |
| S | tjentic, its own pull request, first | The store of [§8](#8-following-an-update-of-tj): one file for each schema, the carry, the seal, no lock for life, and sessions that can't follow shown, for which it adds the `updates` table that A extends, with the cases of done-when 11, 12 and 14 that need no restart in place, and the docs' store pages. It closes [#641](https://github.com/tjentic/tjentic/issues/641), which blocks every store command today. Until F, a running session can't follow an update that changes the store, and says so | Nothing |
| A | tjentic, one pull request | `tj pins move`, `tj pins check`, being told, the pseudo-terminal, the gateway and their cases; `core.md` already rewritten here | [#535](https://github.com/tjentic/tjentic/pull/535) merged; your steps 1 to 4 for the live cases |
| B | marketplace | The `pins` workflow and check, `.tjentic/config.toml`, Renovate no longer moving its pins | A released |
| C | each publisher | The caller workflow | B |
| D | notifier, a new repository | The Worker and its redelivery workflow; its language, Rust through `workers-rs` or TypeScript, compared at build | Your step 3 |
| E | tjentic | The Codex switch | Core step 3 |
| F | tjentic, in A's pull request | The restart in place of [§8](#8-following-an-update-of-tj): `tj adopt` and the hand-overs, first for `tj watch` and `tj mcp`, then for `tj claude` and `tj pty`, with the cases of done-when 13 and 14 | S; A's pseudo-terminal and gateway, which `tj claude` hands over |

---

## 13. Rust checklist

| Item | Answer |
| --- | --- |
| Crates | One package, `tj`, unchanged |
| Modules | New: `pty` (the pseudo-terminal and held keys), `pty::screen` (the input box from the screen model), `pty::leader` (Unix job control), `gateway` (forwarding and adding skills), `notifier` (the connection to TJ's notifier), `claude::record` (Claude's `sessions/<pid>.json`), `claude::reload` (the gate, typing and confirming), `marketplace::pins` and `cli::pins`. Changed: `ipc::wire`, `cli::runtime`, `claude`, `revisions`, `sqlite`. For [§8](#8-following-an-update-of-tj), new: `sqlite::carry` (finding the store an older build left, carrying its rows and sealing it), `handover` (the file a restarting process writes and its successor reads) and `cli::adopt`. `update::program` takes the file-identity check that `cli::runtime` holds today. Changed too: `ipc::link`, `cli::launch`, `cli::mcp` and `cli`'s `watch` |
| Visibility | Everything `pub(crate)`; `cli` exposes only the `pins` subcommands and the hidden `pty` and `adopt` |
| Wiring | `main` reads the clock and folders as today. `tj claude` starts the gateway's thread and the `tj pty` child; the runtime builds one `notifier::Feed`. `tj adopt` builds a session's parts around the descriptors its hand-over names, in place of starting them |
| Names | `pty::Pty`, `pty::screen::Input`, `notifier::Feed`, `claude::record::Status`, `claude::reload::Gate`, `gateway::Gateway`, `domain::plugin::Move`, `domain::plugin::Slot`, `sqlite::carry::Predecessor`, `sqlite::carry::Seal`, `handover::Handover`, `update::program::Program`, `domain::session::Following` |
| Values | `domain::plugin::Move`: a marketplace, its commit and the pins that changed, from `Move::between(old, new)`, which can't fail. `Slot`: a slot's name and the copy it points at. `Seal`: a sealed store's successor and the time, read from its `sealed` table |
| Entities | `domain::standards::Applied`, a conversation's appended text and each change added since, keyed by its `session::Handle` and rebuilt by `Applied::restore`; `domain::plugin::Update`, a session's update state, keyed the same way; `domain::session::Following`, how far a session has followed an update of `tj`, keyed the same way |
| Aggregates | `Update` is the root of a session's update: its state changes only through its methods. `Applied` holds its texts by value |
| State | `Update`'s state: `Current`, `Waiting { commit, reason }`, `Typed { at }`, `Failed { reason }`; transitions `moved`, `typed`, `confirmed` and `failed` return results. `Following`'s state: `Current`, `Waiting { build }`, `Unable { build, reason }`; transitions `replaced`, `restarted` and `refused` return results |
| Behaviour | The gate is a method on `Gate`; the box test on `Input`; adding skills on `gateway::Request`; the carry and the seal on `Predecessor`; whether this program was replaced on `Program`; writing and taking a hand-over on `Handover` |
| Events | None raised into a store; the runtime sends `Moved` over the socket |
| Ports | `domain::plugin::ports::Feed`, the boundary of being told a marketplace moved, with `notifier::Feed` and a fake in tests. Claude's record and conversation file are files read directly, tested with real files, as the hand-over is; [§8](#8-following-an-update-of-tj) adds no port, and its store cases run on real SQLite |
| Wire types | `ipc::wire` frames `Follow`, `Moved`, `Release`; the gateway reads a request as a map of `RawValue` and rewrites only `messages`; `claude::record::Wire` converts to `Status`; `handover::Wire`, JSON with a format number, converts to `Handover`, and an unknown number is refused |
| Storage | Diesel and SQLite. The development baseline gains `applied_rules` and `updates`, and the `marketplace` table becomes one row per marketplace. One transaction per write; a missing row is `None`, a busy store is unavailable and retried as today; `Applied::restore` and `Update::restore` rebuild through their live checks. For [§8](#8-following-an-update-of-tj), the store is `store-<version>.sqlite3`, and `Lease` and the shared lock go. Building it is one transaction over the new file and the attached older store. `updates` also keeps each session's build and why it can't follow, restored by `Following::restore`. A write the seal refuses is an outcome of its own, so a caller follows the update where it would have reported a failure |
| Errors | `FeedError`, `MoveError` (pins), `PtyError`, `ReloadError`, `GatewayError`, each with only its outcomes; lower errors cross as a named variant with `#[source]`. For [§8](#8-following-an-update-of-tj): `CarryError` (a row that won't load, or a lacking table or column nothing covers, each naming the table), `HandoverError` (an unknown format, a missing part, a closed descriptor) and `AdoptError`. `OpenError::InUse` goes, since no opener waits for another process's lock; `OpenError::Building` is a builder that outlasts the wait, and `StorageError::Sealed` a write the seal refused |
| Panics | None new |
| Dependencies | Read from crates.io on 23 Dec 2026, as latest release, date and direct dependents. Pseudo-terminal: `portable-pty` 0.9.0, Feb 2025, 891, chosen as the only one for both platforms, its `unsafe` kept out of `tj`, which forbids it; `pty-process` 0.5.4, 57, is Unix only. Screen model: `vt100` 0.18.1, Oct 2026, 462, chosen over `alacritty_terminal` 0.26.0 (110) and `termwiz` 0.23.3 (51), both whole terminals. Gateway server: `hyper` 1.13.1, Dec 2026, 6,778, chosen over `axum` 0.8.9 (12,289), whose routing the gateway doesn't need, and `tiny_http` 0.12.0, 2022. Client: `reqwest` 0.13.5, Sep 2026, 35,714, which step 4a already plans, over `ureq` 3.6.0, which can't stream on tokio. WebSocket: `tokio-tungstenite` 0.30.0, Jul 2026, 4,490, chosen over `fastwebsockets` 0.10.0 (64) and `async-tungstenite` 0.35.0 (232). [§8](#8-following-an-update-of-tj) adds none: `nix` 0.32, `rmcp` 3.16.0 and `file-id` are already dependencies, and `nix` gains its `fs` feature for close-on-exec |
| Tests | [§10](#10-tests); unit tests for the gate, `Input`, the request rewrite, `Move`, `Following`'s transitions and the hand-over's format; the rest in `tests/it` |
| Toolchain | Unchanged; no `unsafe` in `tj` |

---

## 14. Open questions

- [ ] Your real sign-in check passes (owner: Tommy)
- [ ] Kitty, Windows ConPTY and spare slots behave as tested on Linux (owner: the builder of step A)
- [ ] `tj claude` restarts in place under a real Claude, with its channel to `tj pty`, the gateway's socket and the screen handed over (owner: the builder of step F)
- [ ] Claude lists `tj mcp`'s tools again when told the list changed, and `serve_directly` serves it with no second handshake (owner: the builder of step F)

Not verified: Windows, the gateway against the real API, the publishing path end to end, the notifier's delivery time, GitHub's redelivery API, and Claude loading a plugin through a re-pointed spare slot. Code read at `f495708c`, 22 Dec 2026.

For [§8](#8-following-an-update-of-tj), not verified: the restart in place end to end, and `tj mcp`'s restart under Claude. Tested on 24 Dec 2026 with SQLite 3.54.1 on Linux 7.3.6: the seal and the carry in one transaction over two files, a builder killed halfway, each form of write against the seal, and a child outliving its parent's `exec`. No `tj` on `main` has made a store in another journal mode than the rollback journal: its history was searched on 24 Dec 2026. `vt100` 0.18.1 and `rmcp` 3.16.0 were read for `state_formatted` and `serve_directly`. Store and launch code read on `main` at `ed58633e`, 24 Dec 2026.
