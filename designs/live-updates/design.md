# Design: a publisher's merge reaches every running session

| Fact | Value |
| --- | --- |
| Status | Proposed, 22 Dec 2026 |
| Requirements | [Requirements](requirements.md), accepted 22 Dec 2026 |
| Item | [#54](https://github.com/tjentic/tjentic/issues/54) and [#55](https://github.com/tjentic/tjentic/issues/55), core steps 4a and 4b |
| Principle | Every plugin a publisher merges reaches every running and every new session within about 2 minutes, from one shared copy on the machine, and nothing you typed is lost |

### In 30 seconds

- A publisher's merge starts the marketplace's pin job, which opens that publisher's pin pull request; it merges on CI alone, in about 2 minutes.
- GitHub tells TJ's notifier, and the notifier tells each machine's `tj runtime` over the one connection it keeps open. While nothing changes, nothing is asked.
- The runtime fetches each new copy once. `tj claude` types `/reload-plugins --force` into Claude's screen when Claude is idle and its box is empty, and its gateway adds changed always-on skills to the next request.
- New sessions start on the newest copies; a running Codex session updates at its next launch until core step 3.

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

## 8. What could go wrong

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
| Windows | ConPTY is untested; the Windows native cases in §9 must pass before release |

---

## 9. Tests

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

---

## 10. Running it

1. **You** run the real sign-in check in [PR #614](https://github.com/tjentic/tjentic/pull/614)'s description. If it fails, this design comes back to you.
2. **You** create the dispatch and pins Apps and install them on the marketplace; you put the dispatch key in each publisher's `dispatch` environment and the pins key in the marketplace's `pins` environment.
3. **You** create the notifier App and the Cloudflare Worker in your account, and install the App on the marketplace and its publishers.
4. **You** bind the marketplace's required CI checks to GitHub Actions, leaving `review` unbound, and limit its `pins` environment to the default branch; once a pull request that ran the `pins` check has merged, you add `pins` to the required checks.
5. An agent merges the marketplace's workflow and `pins` check, each publisher's caller, and the notifier, then ships `tj`.

**Rollback:** disable the marketplace's `pins` workflow and turn Renovate back on; a `tj` release from before this change runs Claude as today.

---

## 11. Delivery

| Step | Repository | Holds | Needs |
| --- | --- | --- | --- |
| A | tjentic, one pull request | `tj pins move`, `tj pins check`, being told, the pseudo-terminal, the gateway and their cases; `core.md` already rewritten here | [#535](https://github.com/tjentic/tjentic/pull/535) merged; your steps 1 to 4 for the live cases |
| B | marketplace | The `pins` workflow and check, `.tjentic/config.toml`, Renovate no longer moving its pins | A released |
| C | each publisher | The caller workflow | B |
| D | notifier, a new repository | The Worker and its redelivery workflow; its language, Rust through `workers-rs` or TypeScript, compared at build | Your step 3 |
| E | tjentic | The Codex switch | Core step 3 |

---

## 12. Rust checklist

| Item | Answer |
| --- | --- |
| Crates | One package, `tj`, unchanged |
| Modules | New: `pty` (the pseudo-terminal and held keys), `pty::screen` (the input box from the screen model), `pty::leader` (Unix job control), `gateway` (forwarding and adding skills), `notifier` (the connection to TJ's notifier), `claude::record` (Claude's `sessions/<pid>.json`), `claude::reload` (the gate, typing and confirming), `marketplace::pins` and `cli::pins`. Changed: `ipc::wire`, `cli::runtime`, `claude`, `revisions`, `sqlite` |
| Visibility | Everything `pub(crate)`; `cli` exposes only the `pins` and hidden `pty` subcommands |
| Wiring | `main` reads the clock and folders as today. `tj claude` starts the gateway's thread and the `tj pty` child; the runtime builds one `notifier::Feed` |
| Names | `pty::Pty`, `pty::screen::Input`, `notifier::Feed`, `claude::record::Status`, `claude::reload::Gate`, `gateway::Gateway`, `domain::plugin::Move`, `domain::plugin::Slot` |
| Values | `domain::plugin::Move`: a marketplace, its commit and the pins that changed, from `Move::between(old, new)`, which can't fail. `Slot`: a slot's name and the copy it points at |
| Entities | `domain::standards::Applied`, a conversation's appended text and each change added since, keyed by its `session::Handle` and rebuilt by `Applied::restore`; `domain::plugin::Update`, a session's update state, keyed the same way |
| Aggregates | `Update` is the root of a session's update: its state changes only through its methods. `Applied` holds its texts by value |
| State | `Update`'s state: `Current`, `Waiting { commit, reason }`, `Typed { at }`, `Failed { reason }`; transitions `moved`, `typed`, `confirmed` and `failed` return results |
| Behaviour | The gate is a method on `Gate`; the box test on `Input`; adding skills on `gateway::Request` |
| Events | None raised into a store; the runtime sends `Moved` over the socket |
| Ports | `domain::plugin::ports::Feed`, the boundary of being told a marketplace moved, with `notifier::Feed` and a fake in tests. Claude's record and conversation file are files read directly, tested with real files |
| Wire types | `ipc::wire` frames `Follow`, `Moved`, `Release`; the gateway reads a request as a map of `RawValue` and rewrites only `messages`; `claude::record::Wire` converts to `Status` |
| Storage | Diesel and SQLite. The development baseline gains `applied_rules` and `updates`, and the `marketplace` table becomes one row per marketplace. One transaction per write; a missing row is `None`, a busy store is unavailable and retried as today; `Applied::restore` and `Update::restore` rebuild through their live checks |
| Errors | `FeedError`, `MoveError` (pins), `PtyError`, `ReloadError`, `GatewayError`, each with only its outcomes; lower errors cross as a named variant with `#[source]` |
| Panics | None new |
| Dependencies | Read from crates.io on 23 Dec 2026, as latest release, date and direct dependents. Pseudo-terminal: `portable-pty` 0.9.0, Feb 2025, 891, chosen as the only one for both platforms, its `unsafe` kept out of `tj`, which forbids it; `pty-process` 0.5.4, 57, is Unix only. Screen model: `vt100` 0.18.1, Oct 2026, 462, chosen over `alacritty_terminal` 0.26.0 (110) and `termwiz` 0.23.3 (51), both whole terminals. Gateway server: `hyper` 1.13.1, Dec 2026, 6,778, chosen over `axum` 0.8.9 (12,289), whose routing the gateway doesn't need, and `tiny_http` 0.12.0, 2022. Client: `reqwest` 0.13.5, Sep 2026, 35,714, which step 4a already plans, over `ureq` 3.6.0, which can't stream on tokio. WebSocket: `tokio-tungstenite` 0.30.0, Jul 2026, 4,490, chosen over `fastwebsockets` 0.10.0 (64) and `async-tungstenite` 0.35.0 (232) |
| Tests | [§9](#9-tests); unit tests for the gate, `Input`, the request rewrite and `Move`; the rest in `tests/it` |
| Toolchain | Unchanged; no `unsafe` in `tj` |

---

## 13. Open questions

- [ ] Your real sign-in check passes (owner: Tommy)
- [ ] Kitty, Windows ConPTY and spare slots behave as tested on Linux (owner: the builder of step A)

Not verified: Windows, the gateway against the real API, the publishing path end to end, the notifier's delivery time, GitHub's redelivery API, and Claude loading a plugin through a re-pointed spare slot. Code read at `f495708c`, 22 Dec 2026.
