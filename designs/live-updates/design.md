# Design: a publisher's merge reaches every running session

| Fact | Value |
| --- | --- |
| Status | Proposed, 22 Dec 2026 |
| Requirements | [Requirements](requirements.md), accepted 22 Dec 2026 |
| Item | [#54](https://github.com/tjentic/tjentic/issues/54), core step 4a, with [#55](https://github.com/tjentic/tjentic/issues/55), core step 4b |
| Principle | Every plugin a publisher merges reaches every running session and every new session within about 2 minutes, from one shared copy on the machine, and nothing you typed is lost |

### In 30 seconds

- A publisher's merge starts the marketplace's pin job, a `tj` command, which opens one pin pull request. It merges itself once the checks and TJ's review by code pass: about 2 minutes.
- Each machine's `tj runtime` asks the marketplace every 5 seconds, which costs nothing while it is unchanged. On a move it fetches each new plugin copy once, into the shared folder, and tells every session.
- `tj claude` runs Claude in a terminal TJ owns. When Claude is idle and its input box is empty, TJ points the session at the new copies, types `/reload-plugins --force` and checks Claude's "Reloaded" line.
- Each `tj claude` passes Claude's model requests on to Anthropic. Changed always-on skills go into the next request as one added system message, so the conversation's start never changes.
- New sessions start on the newest copies. A running Codex session switches through the relay once core step 3 builds it.

## 1. How it fits together

```mermaid
flowchart LR
    Pub[Publisher merge] -->|dispatch| Job[Marketplace pin job:<br>tj pins move]
    Job -->|one pull request| PR[Pin pull request]
    PR -->|CI, review by code,<br>auto-merge| Main[(Marketplace<br>default branch)]
    Runtime[tj runtime] -->|every 5 s,<br>free when unchanged| Main
    Runtime -->|new copies once| Shelf[(Shared copies)]
    Runtime -->|moved| Claude[tj claude]
    Runtime -->|moved| Codex[tj codex]
    Claude -->|types /reload-plugins --force<br>when idle, box empty| Screen[Claude's screen]
    Claude -->|adds changed always-on skills| API[Anthropic]
    Codex -->|relay switch at turn end,<br>from core step 3| Server[Codex app-server]
```

**Your decisions.** Everything below §1 is detail, checked by the independent review against this table and the principle.

| # | Decision | Why it is yours | Proposed |
| --- | --- | --- | --- |
| 1 | TJ types `/reload-plugins --force` into Claude's screen | Reverses [decision D4](../core.md#decisions-before-building) and, for this case, the principle against reaching into a client | Decided by you, 20 Dec 2026. This change rewrites D4, the principle in `AGENTS.md` and the known gap in `VISION.md` |
| 2 | `tj claude` runs Claude inside a terminal TJ owns, a pseudo-terminal, instead of handing it your terminal | What you see and press | Yes. It looks and behaves the same; [§5](#5-claude-reloading-plugins) lists what was tested |
| 3 | Claude's model requests, with your sign-in, pass through TJ on `127.0.0.1` | Your credentials | Yes, once your one real sign-in check passes. Costs: Remote Control is off in `tj claude`, and server-managed settings aren't fetched |
| 4 | Two GitHub Apps of yours, each key a GitHub secret: one may only start the marketplace's pin job, one may only push a branch and open pull requests there | Credentials | Yes. Neither can merge past the checks |
| 5 | The marketplace merges pin pull requests by itself once checks and the `review` status from TJ's App pass; Renovate stops moving these pins | Merge authority | Yes. It replaces [decision D7](../core.md#decisions-before-building) and core step 4b's plan |
| 6 | Running Codex sessions take new pins at their next launch until core step 3 builds the relay | A gap in the principle | Yes. New Codex sessions are never behind |

---

## 2. A worked example

1. **10:00:00, a pull request merges in a publisher**, changing the `lanes` skill in plugin `agent`.
   - The publisher's dispatch workflow starts the marketplace's pin job. It sends no data.
2. **10:00:40, the pin job runs `tj pins move`.**
   - It reads the default-branch head of every publisher the marketplace lists, writes both manifests, and pushes branch `tj/pins`.
   - It opens or updates the pull request "Pin agent at 68581e6" and arms auto-merge.
3. **10:01:40, the pull request merges** once CI and TJ's `review` status pass.
4. **10:01:45, each machine's runtime sees the move.**
   - Its 5-second request answers 200 instead of 304.
   - It fetches `agent` at `68581e6` once, into `revisions/agent/<generation>-68581e6/`, and sends "moved" to every session.
5. **Each session acts on the move.**
   - **Session A, idle:** TJ re-points the session's `agent` link to the new copy, types `/reload-plugins --force` and Enter, and Claude's conversation file records `Reloaded: 11 plugins …`. The next request lists the new `lanes`.
   - **Session B, mid-turn:** it waits for the turn to end, then does the same.
   - **If `lanes` is always-on:** the next request of each session carries the new text once, as a system message after the newest message.
   - **A running Codex session:** keeps `agent` until its next launch, until core step 3.
6. **The old copy goes** once no running process holds it.

---

## 3. Publishing pins

| Part | Design | Why |
| --- | --- | --- |
| Trigger | Each publisher's default branch runs a six-line caller of a reusable workflow, which dispatches the marketplace's `pins` workflow with the dispatch App's token. A schedule every 5 minutes catches up any missed dispatch | A dispatch carries no data, so a leaked key can only start a job that reads default branches |
| Pin job | `concurrency: pins`, never cancelled. It installs `tj` at the commit its workflow pins, from the Actions cache, and runs `tj pins move` | One run at a time, so two merges make one pull request |
| `tj pins move` | Reads every listed publisher's default-branch head, writes both manifests with GitHub's API on branch `tj/pins`, then opens or reuses the pull request. It arms auto-merge only when the marketplace's `.tjentic/config.toml` says `merge = "agents"`, and closes the pull request when nothing changed. It never uses a local checkout | Only commits on default branches become pins, the requirements' constraint |
| Review | The marketplace's ruleset requires `review` from TJ's App ([#376](https://github.com/tjentic/tjentic/issues/376), designed in [#377](https://github.com/tjentic/tjentic/pull/377)), which passes a pin-only pull request by code | Auto-merge never merges past a person's check without a check by code |
| Renovate | Its bypass leaves the ruleset, and it stops moving these pins | Renovate's rebuilds kept clearing the `review` status ([marketplace#55](https://github.com/tommystandards/marketplace/pull/55)) |

---

## 4. Following the marketplace

| Part | Design | Why |
| --- | --- | --- |
| Subscribe | A session sends `Follow` with its repository's declared marketplace when it connects to the runtime. The runtime keeps one `Feed` per followed marketplace while any session follows it | One request per marketplace per machine, whatever the number of sessions |
| Poll | `github::Feed` sends `GET /repos/{owner}/{name}/commits/{branch}` with `Accept: application/vnd.github.sha` and the last `ETag`, every 5 seconds | A 304 is free against the rate limit; 5 seconds measured at 1.3% of the secondary limit |
| Back-off | As [core §3.4](../core.md#34-live-updates-and-pins) says: 401 re-reads the token; 403 and 429 wait; a network failure keeps the last state and records one report | Offline, a session keeps what it has |
| A move | The runtime reads the manifest at the new commit, keeps it in the store, fetches each changed plugin's copy once under `revisions.lock`, then sends `Moved { commit }` to every follower | Copies are fetched once, never per session |
| Catch-up | On connect, and after the runtime restarts, a session compares the marketplace commit it holds with the runtime's, so a move made while it was away arrives once | Done-when 7 |

---

## 5. Claude: reloading plugins

| Part | Design | Why |
| --- | --- | --- |
| Processes | `tj claude` keeps your terminal and starts a hidden `tj relay` child. The relay owns a pseudo-terminal; on Unix a hidden `tj` leader leads it and starts Claude in its own process group in the foreground | Ctrl+Z broke with Claude as the pseudo-terminal's leader; the leader fixed it (spike, Claude 2.1.354) |
| Relay | Two blocking threads copy your keys in and Claude's output out unchanged, and the output also feeds a screen model. Window size changes pass through; the screen model never answers terminal queries | Your terminal answers Claude's queries, as today |
| Terminal restore | If the relay dies, `tj claude` writes a fixed reset (main screen, mouse and paste modes off, cursor shown) and restores your settings | After `kill -9` of the relay, the terminal kept the alternate screen and mouse reporting (tested) |
| Stable folders | Claude gets `--plugin-dir <session>/plugins/<plugin>`, a link TJ re-points to the new copy just before the reload: a symbolic link on Unix, a junction on Windows | A reload re-reads `--plugin-dir`; a symbolic link worked (tested 2.1.353) |
| The gate | All must hold: Claude's `sessions/<pid>.json` says `idle` with no `waitingFor`; the screen shows the input box with no dialog and every line in it empty; vim mode is off or `-- INSERT --` shows; you pressed nothing for 300 ms. TJ reads both again right before writing | The record once said `idle` with a permission prompt still open (tested), so the screen check is needed too |
| Typing | TJ holds your keys, writes `/reload-plugins --force`, then Enter 400 ms later, then releases your held keys in order | Held keys arrived 804 ms later in the spike; `--force` stops Claude refusing a reload that changes plugin MCP tools |
| Confirming | Within 10 seconds Claude's conversation file gets a `local_command` row starting `Reloaded:`. Anything else is a failure | A refusal is also a `local_command` row, so the prefix decides |
| Not used | A key binding for the reload kept a draft, but Claude reads key bindings only from your own `keybindings.json` | TJ would have to edit your file |

---

## 6. Claude: always-on skills through the gateway

| Part | Design | Why |
| --- | --- | --- |
| Where | The relay serves `http://127.0.0.1:<port>`, and Claude starts with `ANTHROPIC_BASE_URL` set to it. It forwards every request and streamed answer unchanged, headers included, to `https://api.anthropic.com` | One gateway per session dies with its session; one in the runtime would break every session's requests when the runtime restarts for a newer build |
| Adding | When a session's always-on skills change, the next main-conversation request gets them once as a `system` message after the newest message. Later requests carry it at the same place | Swapping `system` makes Anthropic's current models refuse the conversation's earlier thinking; adding kept the cache (tested) |
| After `/compact` | When the history no longer holds the added message, the current skills go in again after the newest message | Compaction drops it (tested) |
| Subagents | A subagent's requests (`x-claude-code-request-class: subagent`) carry the current subagent skills as a system message after their first message | Claude never sends `--append-subagent-system-prompt-file` to an interactive subagent (2.1.348, 2.1.354) |
| Resume | A resume starts Claude with the always-on text the conversation started with, which the store keeps, and the gateway adds every change since | Today's resume rewrites `system` mid-conversation |
| Untouched | `count_tokens`, auxiliary requests and every header, including `anthropic-beta` and `safeguards` answers | Auto mode stays on with a subscription |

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
| A broken revision | The session keeps the old copy, records a report, shows the update as waiting, and tries again at the next move |
| Claude's screen layout changes in a new version | The screen model reads the box only between its two border lines. When it can't find the box, TJ types nothing and shows the update as waiting. A native case runs on every pinned Claude version |
| Typing into a draft or a dialog | The gate reads both again right before writing, and holds your keys while it writes |
| The gateway is down or slow | It is in the relay, so it fails only with its own session. It adds no retries; Claude's own retries apply |
| Your sign-in through the gateway | Forwarded unchanged, never stored or logged. Logs hold path, status and timing only |
| A dispatch key leaks | It can only start the pin job, which reads default branches |
| The pin job builds `tj` cold | About 3 minutes once per `tj` pin; cached after |
| Deleting a copy still in use | A copy goes only once no running process's `loaded` row names it |
| Kitty's keyboard protocol | TJ types plain text, which every keyboard mode reads the same. A native case runs in kitty |
| Windows | ConPTY is untested. Windows native cases must pass before release |

---

## 9. Tests

| Case | Done when | Tier |
| --- | --- | --- |
| A publisher merge to a disposable publisher is pinned in a disposable marketplace within about 2 minutes | 1 | Live GitHub, in the marketplace's CI |
| `tj pins move` with nothing changed opens nothing; with an open pin pull request, reuses it | 1 | Integration, fake GitHub |
| An idle `tj claude` reloads within 10 seconds of a move, and its next request lists the new skill | 1 | Native, `tmux` |
| A draft, an open dialog or a waiting permission prompt gets no typing; the draft is unchanged | 2 | Native, `tmux` |
| A mid-turn session reloads when its turn ends | 3 | Native, `tmux` |
| A changed always-on skill is in the next request of the session and of a subagent; earlier requests are byte-for-byte unchanged | 4 | Native, stand-in model |
| A resume keeps `system` as it started | 4 | Native, stand-in model |
| Two projects: each reloads only what it selects; an unchanged marketplace costs only 304s | 5 | Native; live GitHub for the 304s |
| A broken revision and a refused reload keep the old copy, record a report and show the update waiting | 6 | Native |
| After a runtime restart, or the network returns, the next move arrives once | 7 | Integration, fake `Feed` |
| `kill -9` of the relay leaves your terminal usable | 7 | Native, `tmux` |
| A session loads one copy of each selected plugin, the pinned one | 8 | Native |
| Codex: the relay switch keeps the draft and a prompt typed during it; hooks run after a pin changes them | 9 | Native, `tmux`, in core step 3 |

---

## 10. Running it

1. **You** run the real sign-in check in [PR #614](https://github.com/tjentic/tjentic/pull/614)'s description. If it fails, this design comes back to you.
2. **You** create the two GitHub Apps and install them on the marketplace. You store the dispatch App's key as a secret every publisher can read, and the pins App's key in the marketplace's `pins` environment.
3. **You** change the marketplace's ruleset: `review` bound to TJ's App, and Renovate's bypass removed.
4. An agent merges the marketplace's workflow and `.tjentic/config.toml`, then each publisher's caller workflow.
5. An agent ships `tj` with following, the relay and the gateway.

**Rollback:** disable the marketplace's `pins` workflow and turn Renovate back on; `tj claude --no-relay` runs Claude directly in your terminal, as today.

---

## 11. Delivery

| Step | Repository | Holds | Needs |
| --- | --- | --- | --- |
| A | tjentic | `tj pins move` and its cases | Nothing |
| B | marketplace | The `pins` workflow, `.tjentic/config.toml` | A released; your steps 2 and 3 |
| C | each publisher | The caller workflow | B |
| D | tjentic | Following, the relay, the gateway and their cases; D4, the principle and the vision rewritten | Your step 1 |
| E | tjentic | The Codex switch | Core step 3 |

A and D are separate pull requests: they change no file in common (A adds no crate), and A unfreezes the pins days before D can land.

---

## 12. Rust checklist

| Item | Answer |
| --- | --- |
| Crates | One package, `tj`, unchanged |
| Modules | New: `relay` (the pseudo-terminal, held keys), `relay::screen` (the input box from the screen model), `relay::leader` (Unix job control), `gateway` (forwarding and adding skills), `claude::record` (Claude's `sessions/<pid>.json`), `claude::reload` (the gate and its confirmation), `github::feed`, `marketplace::pins` and `cli::pins`. Changed: `ipc::wire`, `cli::runtime`, `claude`, `revisions` |
| Visibility | Everything `pub(crate)`; `cli` exposes only the `pins` and hidden `relay` subcommands |
| Wiring | `main` reads the clock and folders as today. `tj claude` builds the relay command; the runtime builds one `github::Feed` per followed marketplace |
| Names | `relay::Relay`, `relay::screen::Input`, `claude::record::Status`, `claude::reload::Gate`, `gateway::Gateway`, `domain::plugin::Move` |
| Values | `domain::plugin::Move`: a marketplace commit and the pins that changed since the last, built by `Move::between(old, new)`, which can't fail |
| Entities | `domain::standards::Applied`: a conversation's start text and each text added since, keyed by its `session::Handle`, rebuilt by `Applied::restore` |
| State | `claude::reload::State`: `Current`, `Waiting { commit }`, `Typed { at }`, `Failed { reason }`; transitions `moved`, `typed`, `confirmed` and `failed` return results |
| Behaviour | The gate is a method on `Gate`; the box test on `Input`; adding skills on `gateway::Request` |
| Events | None raised into a store; the runtime sends `Moved` over the socket |
| Ports | `domain::plugin::ports::Feed`, the external boundary GitHub, later a webhook relay. Claude's record and transcript are files read directly, tested with real files |
| Wire types | `ipc::wire` frames `Follow`, `Moved`, `Release`; the gateway reads a request as a map of `RawValue` and rewrites only `messages`; `claude::record::Wire` converts to `Status` |
| Storage | Diesel and SQLite. New table `applied_rules` in the development baseline; one transaction per write; restore through `Applied::restore` |
| Errors | `FeedError`, `MoveError` (pins), `RelayError`, `ReloadError`, `GatewayError`, each with only its outcomes; lower errors cross as a named variant with `#[source]` |
| Panics | None new |
| Dependencies | `portable-pty` 0.9 for both platforms' pseudo-terminals, which holds the `unsafe` so `tj` stays `forbid(unsafe_code)`; `vt100` 0.18 for the screen model; `hyper` 1 and `reqwest` for the gateway, `reqwest` as step 4a already plans. Compared in the research of 21 Dec 2026; crates.io figures to be rechecked at build |
| Tests | [§9](#9-tests); unit tests for the gate, `Input` and the request rewrite; the rest in `tests/it` |
| Toolchain | Unchanged; no `unsafe` in `tj` |

---

## 13. Open questions

- [ ] Your real sign-in check passes (owner: Tommy)
- [ ] The kitty run of the typed reload (owner: the builder of step D)
- [ ] Windows ConPTY behaviour (owner: the builder of step D)

Not verified: crates.io figures, Windows, the gateway against the real API, the publishing path end to end. Code read at `f495708c`, 22 Dec 2026.
