# TJentic core architecture

| Fact | Value |
| --- | --- |
| Status | Proposed 29 Nov 2026, revised 30 Nov 2026 and approved by Tommy that day in [PR #30](https://github.com/tjentic/tjentic/pull/30). He settled the seven [decisions before building](#decisions-before-building) on 30 Nov 2026. Step 1 merged in [PR #37](https://github.com/tjentic/tjentic/pull/37). Step 2a merged in [PR #38](https://github.com/tjentic/tjentic/pull/38), and its standards fixes in [PR #39](https://github.com/tjentic/tjentic/pull/39). Step 2b is delivered by [PR #136](https://github.com/tjentic/tjentic/pull/136), and step 2c by [PR #143](https://github.com/tjentic/tjentic/pull/143). Tommy accepted step 2d's design answers on 3 Dec 2026, and [PR #197](https://github.com/tjentic/tjentic/pull/197) builds it. Step 2e's design answers were written while building it on 3 Dec 2026, for Tommy to accept with [PR #238](https://github.com/tjentic/tjentic/pull/238), which merged before he accepted them. |
| Owner | Tommy (maintainer) |
| Scope | The core: the `tj` program, the Codex and Claude drivers, and the harness behind them |
| Decided before this page | [Full control of Claude and Codex](../plans/migration/PLAN.md#full-control-of-claude-and-codex) and [Core rebuild](../plans/migration/PLAN.md#core-rebuild) |
| Clients checked | Claude Code 2.1.332 and Codex 0.172.0, with throwaway profiles and a loopback model, 29 and 30 Nov 2026 (marked ✔; [how](#37-tjs-tools-and-errors)) |
| Standards followed | `rust-standards@263f041`, including its `design-checklist` and `naming` conventions, `agent-standards@71f9b6e` and `documentation-standards@9574265`: the marketplace's pins on 30 Nov 2026 |
| What is built | [How TJentic is built](../docs/architecture/README.md), which each step's pull request updates for what it shipped |

<details>
<summary>Change log</summary>

Changes made while building, which Tommy accepts with the pull request that lists them.

| Date | Change |
| --- | --- |
| 5 Dec 2026 | From TJ's review at fca6fb5: a filing's refusal applies only while no tab owns the item and no offer holds it; an offered item's owner goes back to none when its latest offer is cancelled; on Claude's screen a tab message can start a turn until step 9; and review citations leave the cases. |
| 5 Dec 2026 | From TJ's review at c333afd and an independent review: a session is spent when it has bound an item and owns none now; no thread both owns an item and holds a filing of it; a binding of a cancelled offer's item records an accepted transfer; step 3 builds release's store operation; a recipient's launch item and a reopened issue's handoff move to step 8; tab messages never start or steer a turn; and each step lists what its own design decides. |
| 5 Dec 2026 | From TJ's review at f61638a: a tab's new main thread gets its separate filings and the old thread keeps them; an offer-created item whose every offer was cancelled is unowned, as in the Python `tj`; `Ownership` has a spent state, which the gates refuse as `Closed`; `follow` re-points waits; subagents are withheld every `tj workflow` command but `status`; and the wait gains `ExistingItem`. |
| 5 Dec 2026 | From TJ's review at 3a7f6c6: a tab's separate filing of the item its new main thread owns is dropped, subagents are also withheld `tj approve` and `tj-listener approve`, step 8's identity case removes each client's session markers, and lane guidance without standards is an open question here. |
| 5 Dec 2026 | From TJ's review of [#266](https://github.com/tjentic/tjentic/pull/266) at ddede37: a tab's binding follows only to a thread that has never bound another item. Until step 8, each schema change empties item ownership, as remove-agent-store's D1 decides, and step 8's carries it forward, which [the store](#25-store) records. A closed tab's `delegate` case moves to step 5, [TJ's tools](#37-tjs-tools-and-errors) list `message_tab`, native spawning is off from step 5 on Codex and step 7 on Claude, and steps 6, 8 and 9 gain the any-repository and Windows cases. |
| 4 Dec 2026 | [Item ownership](item-ownership/design.md)'s mechanism joins steps 3 and 5 to 9 as acceptance cases, and its Rust answers join [the checklist](#26-design-checklist-for-steps-2-and-3). Tommy accepted its departures that day: Codex's native subagents stay on until step 5, so "No stray spawning" moves there (O11); TJ's Claude subagents start in `acceptEdits` with Claude's sandbox (O10); and the `tj watch` monitor also carries one-line tab messages (O13). |
| 3 Dec 2026 | The "Reviewed before ready" case and the "Review before ready" open question follow the [review gate](review-gate/design.md): a pull request is ready when the `tj review` check at its exact head passed with no serious finding, not when a `dev:review` completed with every finding resolved. |
| 3 Dec 2026 | Step 2e: the `messages` and `receipts` tables join the schema baseline, as step 2d's table did, so its case is a version-6 database rebuilt, not a migration. A body with only whitespace is refused, not only an empty one. A message's recipient is a session's `Handle`, and `Recipient` and `Outcome` wait for step 3. The port's `receipt` is `record_receipt`, and its error `RecordReceiptError`. The review notice's text, Claude's monitor event and `tj review`'s errors and filed items name the pull request by its canonical URL. `message` absorbs the listener's `delivery` when its review notices move onto the runtime, not in 2e. Its [answers](#26-design-checklist-for-steps-2-and-3) list the rest. |

</details>

TJentic's core is one Rust program, `tj`. You start a session with `tj codex` or `tj claude`, and that session runs one client, unmodified, inside TJentic. TJ controls the client through the client's own interface and runs the harness behind it.

Each diagram shows one session. A Codex session and a Claude session can still run at the same time, each in its own tab, sharing one background runtime ([how TJ runs](#1-how-tj-runs)).

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    You([You]):::outside
    subgraph TJ[TJentic with Codex]
        subgraph Codex[Codex, unmodified]
            Terminal[Codex terminal]:::inside
            AppServer[Codex app-server]:::inside
        end
        Driver[Codex driver<br>and relay]:::inside
        Harness[Harness<br>sessions, runtime,<br>messaging, TJ's tools]:::inside
    end
    Marketplace[Plugin marketplace<br>tjentic/marketplace]:::outside
    Forge[GitHub and Azure Boards]:::outside
    Repos[(Your repositories<br>and worktrees)]:::outside

    You -->|1 tj codex, then type| Terminal
    Terminal -->|2 your turns,<br>relayed| Driver
    AppServer <-->|3 app-server<br>JSON-RPC| Driver
    Driver <-->|4 tool calls, turn events, reloads| Harness
    Harness -->|5 asks whether the pins moved| Marketplace
    Harness -->|6 pull requests, work items,<br>later the pin update| Forge
    Codex -->|7 reads and<br>edits files| Repos

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
    classDef boundary fill:#DDF4FF,stroke:#0B3D91,color:#0B3D91,stroke-width:3px
    classDef client fill:#FFFFFF,stroke:#57606A,color:#1F2328,stroke-dasharray:6 4
    class TJ boundary
    class Codex client
    linkStyle default stroke:#6E7781,stroke-width:1.5px
```

| # | What moves |
| --- | --- |
| 1 | You start the session with `tj codex` and type in Codex's own terminal. Nothing else is started by hand. |
| 2 | The terminal talks to the app-server only through TJ's relay, which adds TJ's tools and standards ([relay decision](#41-relay-codexs-terminal)). |
| 3 | The Codex driver controls the app-server over its JSON-RPC protocol, typed from the pinned version ([Codex driver](#32-codex-driver)). |
| 4 | The driver hands the harness every tool call and turn event, and the harness tells the driver to reload, deliver a message or start a subagent. |
| 5 | The background runtime asks GitHub, every few seconds, whether the pins in `tjentic/marketplace` moved ([live updates](#34-live-updates-and-pins)). TJ will open one pin update there for each publisher merge, and it merges there. Today nothing opens it: a pin moves only when someone regenerates the manifests by hand ([the pin gap](#34-live-updates-and-pins)). No project holds a pin. |
| 6 | TJ waits on pull requests and creates tracker items with your own `gh`. Later it also opens and merges the marketplace's pin update. |
| 7 | Codex works in your repository's worktrees, as it does without TJ. |

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    You([You]):::outside
    subgraph TJ[TJentic with Claude]
        subgraph Claude[Claude Code, unmodified]
            Screen[Claude Code screen<br>your conversation]:::inside
            Headless[Headless Claude Code<br>each subagent]:::inside
        end
        Driver[Claude driver]:::inside
        Harness[Harness<br>sessions, runtime,<br>messaging, TJ's tools]:::inside
    end
    Marketplace[Plugin marketplace<br>tjentic/marketplace]:::outside
    Forge[GitHub and Azure Boards]:::outside
    Repos[(Your repositories<br>and worktrees)]:::outside

    You -->|1 tj claude, then type| Screen
    Screen <-- 2 launch settings, then notices --- Driver
    Headless <-->|3 stream-json<br>control| Driver
    Screen -->|4 TJ's tools,<br>over MCP| Harness
    Driver <-->|5 tool calls, turn events, reloads| Harness
    Harness -->|6 asks whether the pins moved| Marketplace
    Harness -->|7 pull requests, work items,<br>later the pin update| Forge
    Headless -->|8 read and<br>edit files| Repos

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
    classDef boundary fill:#DDF4FF,stroke:#0B3D91,color:#0B3D91,stroke-width:3px
    classDef client fill:#FFFFFF,stroke:#57606A,color:#1F2328,stroke-dasharray:6 4
    class TJ boundary
    class Claude client
    linkStyle default stroke:#6E7781,stroke-width:1.5px
```

| # | What moves |
| --- | --- |
| 1 | You start the session with `tj claude` and type in Claude Code's own screen, which shows your main conversation for now ([how Claude is shown](#42-how-claudes-conversation-is-shown)). |
| 2 | TJ can set the screen up only when it starts. Afterwards only notices, and from 4 Dec 2026 one-line tab messages, reach it, through TJ's monitor plugin. |
| 3 | The Claude driver controls a headless Claude Code for each subagent with stream-json control messages ([Claude driver](#33-claude-driver)). Your main conversation moves to headless too once TJ's own view is ready. |
| 4 | The screen calls TJ's tools through `tj mcp`, which forwards each call to the session. |
| 5 | The driver hands the harness every tool call and turn event, and the harness tells the driver to reload, deliver a message or start a subagent. |
| 6 | The background runtime asks GitHub, every few seconds, whether the pins in `tjentic/marketplace` moved ([live updates](#34-live-updates-and-pins)). TJ will open one pin update there for each publisher merge, and it merges there. Today nothing opens it: a pin moves only when someone regenerates the manifests by hand ([the pin gap](#34-live-updates-and-pins)). No project holds a pin. |
| 7 | TJ waits on pull requests and creates tracker items with your own `gh`. Later it also opens and merges the marketplace's pin update. |
| 8 | Headless Claude Code works in your repository's worktrees, as it does without TJ. |

### In 30 seconds

- **One program, one process per session.** `tj codex` and `tj claude` each run one session and its driver. A background `tj runtime` serves every session: it watches the marketplace, reloads sessions when a pin moves, waits on pull requests and routes messages.
- **Codex is driven through its app-server, and its terminal is relayed.** Codex's own terminal connects through TJ, which adds TJ's tools and standards to every thread ✔.
- **Claude is driven with stream-json, but your main conversation stays in Claude's own screen until step 9.** That screen offers no control while it runs ✔. So until then a merge reaches a running main Claude conversation only when it next starts. The 29 Nov failure stays unfixed there until step 9 replaces the screen with TJ's own view ([decision D5](#decisions-before-building)).
- **A merge reaches running sessions.** One marketplace pins every plugin, so a publisher's merge means one pin pull request there. Once it merges, every running Codex session and every headless Claude session, in every project, reloads within 10 seconds when idle, or as soon as its current turn ends; nothing is deleted while a session still uses it. Until TJ opens that pull request itself, Renovate opens it, about every four hours ([decision D7](#decisions-before-building)).
- **Every subagent runs on a lane through TJ.** No agent picks a model. The agent states each delegation's lane and its reason, TJ refuses a delegation that has no lane, and TJ turns the lane into a model and effort ([decision D2](#decisions-before-building)). Whether to delegate at all is still the agent's choice: TJ deciding when is a goal, not yet designed, and its design comes before step 5 ([decision D6](#decisions-before-building)). Native spawning is off in both clients, and TJ's delegate tools keep everything Codex's own subagent tools offer. You can open any subagent, watch it and type to it from its own view.

### Decisions before building

Tommy decided all seven on 30 Nov 2026, each as recommended. Open a decision's details for what was decided and the options as they were weighed.

| # | Decision | Outcome | Status |
| --- | --- | --- | --- |
| D1 | How pull requests merge until TJ's merge tool exists | **Decided:** keep the `AGENTS.md` grant until the tool ships; build the tool and `tj approve` in step 3 | Done |
| D2 | Who assesses a delegation's lane | **Decided:** the delegating agent states the lane and its reason; TJ refuses a delegation with no lane, and chooses the model and effort | Done |
| D3 | Where a repository names its plugins | **Decided:** the clients' own settings, with personal additions in `.git/tjentic/config.toml` | Done |
| D4 | Whether the `tj watch` monitor is an allowed exception | **Decided:** allowed, for notices only, until TJ's driver delivers them; one-line tab messages too, from 4 Dec 2026 | Done |
| D5 | Whether TJ's own view for Claude (option C) is a numbered step | **Decided:** yes, step 9, inside the core | Done |
| D6 | Whether "TJ decides when to delegate" stays a principle | **Decided:** it stays a goal, designed before step 5 | Done |
| D7 | What moves the marketplace's pins until TJ opens pin pull requests itself | **Decided:** Renovate, installed 30 Nov 2026 | Done |

<details>
<summary>D1. How do pull requests merge until TJ's merge tool exists?</summary>

**Decided (Tommy, 30 November 2026): build the merge tool and `tj approve` in step 3, and keep the merge-authority line in `AGENTS.md` until the tool ships.** Step 1 adds `.tjentic/config.toml` with `merge = "agents"` and leaves the `AGENTS.md` line. TJ offers the tool to Codex in step 3 and to headless Claude in step 6. Each client loses `gh pr merge` in the step that gives it the tool, and the `AGENTS.md` line goes when both have it. The problem, and the options as they were weighed:

The merge tool and `tj approve` had no build step. Yet step 1 replaces the merge line in `AGENTS.md` with `.tjentic/config.toml`, and TJ launches clients with `gh pr merge` disallowed. Nothing reads that file until the merge tool exists, so agents would lose their grant with nothing to use it through.

| Option | What it means |
| --- | --- |
| **Keep the grant until the tool ships (recommended)** | Step 1 adds `.tjentic/config.toml` with `merge = "agents"` and leaves the `AGENTS.md` line. The merge tool and `tj approve` are built in step 3 and offered to Codex there; headless Claude gets the tool in step 6. Each client loses `gh pr merge` in the step that gives it the tool, and the `AGENTS.md` line goes when both have it. Until step 3, agents still merge with `gh`, so the short-SHA mistake of 29 Nov 2026 can happen again. |
| Build the merge tool first, as a command | `tj-listener merge` in a step 1b, before any driver. It closes the merge mistakes sooner, but nothing stops an agent using `gh pr merge` instead until a driver disallows it, so it is a rule to remember. |
| Remove the grant in step 1, as written | A person merges every pull request until step 3. That breaks the principle that agents merge their own pull requests, for months. |

**`tj approve`.** You can't approve your own pull request on GitHub, and agents open pull requests with your login. So `tj approve <pull requests>` records your go-ahead in TJ, not a GitHub review, and TJ then merges each at its exact head once its checks pass. `AGENTS.md` says "TJ Agents' `tj approve`" where it rules out the old command, so the two pages agree.

</details>

<details>
<summary>D2. Who assesses a delegation's lane?</summary>

**Decided (Tommy, 30 November 2026): the delegating agent states each delegation's lane and its reason.** TJ turns the lane into a model and effort, and refuses a delegation that has no lane. `AGENTS.md` and the vision now say "TJ requires the lane and chooses the model and effort", not "TJ chooses the lane". Until TJ's Claude driver does this, `AGENTS.md` still tells agents to run `agent:lanes` before every delegation. The options as they were weighed:

| Option | What it means |
| --- | --- |
| **The agent gives the lane (recommended)** | `delegate` requires `lane` and `reason`, which the agent gets from agent-standards' `lanes` task. TJ refuses a call without them or with an unknown lane, so the assessment can't be skipped. TJ alone maps the lane to a model and effort, so no agent picks a model. No extra model call; the agent's whole context informs the choice; the `lanes` task stays a publisher task. An agent can still choose a wrong lane, which TJ shows wherever the subagent appears, and step 5 compares 20 recorded choices with an L1 assessment of the same tasks. |
| TJ assesses, behind a port | A `lane::ports::Assessor` runs the `lanes` rules on each task with a model call of TJ's own. The lane never depends on the agent, but every delegation waits for one more model call, and the assessor sees only the task text. |

The design follows the decision ([lanes and delegation](#35-lanes-and-delegation)). Step 5 adds no `Assessor`, and the open question about which lane assesses lanes is gone.

</details>

<details>
<summary>D3. Where does a repository name its plugins?</summary>

**Decided (Tommy, 30 November 2026): repositories list their plugins in the clients' own settings files, as today.** That is `.claude/settings.json` `enabledPlugins` and `.codex/config.toml` `[plugins."<name>@tjentic"]`. Personal additions go in `.git/tjentic/config.toml`. TJ reads both and refuses to launch when the two lists differ. Step 2b reads the selection from them. The options as they were weighed:

| Option | What it means |
| --- | --- |
| **The clients' own settings (recommended)** | `.claude/settings.json` `enabledPlugins` and `.codex/config.toml` `[plugins."<name>@tjentic"]`, as this repository has them. Plain `claude` and `codex` load the same plugins, so publishers keep working without TJ. TJ reads both and refuses to launch when they differ, naming the plugin and both files. Personal additions go in `.git/tjentic/config.toml`. **Consequence, checked 30 Nov 2026:** a repository's `.codex/config.toml` that names the marketplace makes every Codex started there install its own `local` copy into Codex's plugin cache, and that copy beat a folder TJ wrote beside it ✔. TJ therefore writes its copies under its own marketplace name and disables the repository's copy on each thread, which worked ✔ ([Codex plugins](#32-codex-driver)). Plain `codex` in such a repository loads its own copy, which catches up with the marketplace only when Codex next syncs it. |
| `.tjentic/config.toml` only | One list in TJ's own file. Plain clients in the repository load nothing unless someone keeps their settings equal by hand. |
| Either, as the design allows today | Two homes, and a reader can't tell which one wins |

</details>

<details>
<summary>D4. Is the <code>tj watch</code> monitor an allowed exception?</summary>

**Decided (Tommy, 30 November 2026): allowed, for notices only, until TJ's driver delivers them.** TJ's pull-request watcher may notify a Claude session through the client's own monitor feature. It never carries standards or instructions of TJ's: a tab message is one line another tab wrote, shown with its sender. It goes in step 9, when TJ's view replaces Claude's screen. The principle against reaching into a client has this one exception, and the vision names it. On 4 Dec 2026 Tommy widened it to one-line messages between tabs, whose text is an agent's ([O13](item-ownership/design.md#3-decisions)). The options as they were weighed:

The monitor runs inside Claude's screen as a plugin, which is a client's extension point, not an interface TJ owns. The principles rule out reaching into a client.

| Option | What it means |
| --- | --- |
| **Allow it, for notices only (recommended)** | It carries pull-request events, a subagent finishing and a subagent waiting for your permission. It never carries standards or instructions. The vision names it as the one exception, and it goes when TJ's view replaces the screen. Step 7 also checks Claude's `--messaging-socket-path`, which would replace it if supported. |
| No exception | Claude's screen gets no notices. A subagent waiting for permission stays unseen until you run `tj status`. |

</details>

<details>
<summary>D5. Is TJ's own view for Claude (option C) a numbered step?</summary>

**Decided (Tommy, 30 November 2026): yes, step 9 of the core.** TJ runs Claude programmatically and draws the conversation itself. Step 9 builds TJ's view for your main conversation, with the [switch criteria](#42-how-claudes-conversation-is-shown) as its cases, and the core is done only when it passes ([step 9](#69-step-9-tjs-own-view-for-your-main-claude-conversation)). The options as they were weighed:

The principles say TJ "draws the conversation itself", and only option C fixes the 29 Nov 2026 failure for your main Claude conversation.

| Option | What it means |
| --- | --- |
| **Step 9, inside the core (recommended)** | Step 9 builds TJ's view for the main conversation, after step 7, with the [switch criteria](#42-how-claudes-conversation-is-shown) as its cases. The core is done only when it passes. The core takes longer. |
| After the core, as now | No step schedules it, so the Claude merge gap has no end date. |

</details>

<details>
<summary>D6. Does "TJ decides when to delegate" stay a principle?</summary>

**Decided (Tommy, 30 November 2026): it stays a goal, and its design comes before step 5.** The vision marks the "when" as not yet designed, and step 5 has a gate that says so ([step 5](#65-step-5-delegation-on-codex-and-tj-open)). Until the design exists, whether to delegate is still the agent's choice, guided by the `lanes` task. The options as they were weighed:

The vision says TJ decides when work is delegated, and the plan requires the design to say how. It doesn't: nothing in steps 1 to 8 does it.

| Option | What it means |
| --- | --- |
| **Keep it as a goal, design it before step 5 (recommended)** | The vision marks the "when" as not yet designed. A design before step 5 weighs the control points TJ has: the driver sees every tool call and how full the context is, and TJ chooses which tools the main thread gets. Its acceptance case is the 29 Nov 2026 failure, a main conversation reading files across several repositories. |
| Design it now | The core's approval waits for it |
| Drop the "when" | Whether to delegate stays the agent's choice, guided by the `lanes` task. The 29 Nov failure can repeat, which the principles call a TJ gap. |

</details>

<details>
<summary>D7. What moves the pins until TJ does?</summary>

**Decided (Tommy, 30 November 2026): Renovate.** Tommy installed the Mend Renovate app for `marketplace` and `renovate-config` only, after a comparison found it the most current option. Dependabot can't update a commit pin inside these JSON files. A workflow needs a second bot identity for its pull requests to run checks. The clients' own plugin auto-update is off by default, set per user, and drops the exact pins. Before Renovate, pins moved only by hand ([the pin gap](#34-live-updates-and-pins)). The options as they were weighed:

| Option | What it means |
| --- | --- |
| **Install Renovate on the marketplace (recommended)** | Tommy installs the Renovate GitHub App for `tjentic/marketplace` in the browser; no one else can. The preset in `tjentic/renovate-config` already finds each `url` and `sha` pair in both manifests and opens one pull request per publisher, the marketplace's `check` and `verify` jobs gate it, and Renovate merges it under its own automerge setting, not `.tjentic/config.toml`. Pins then move without a person, on Renovate's schedule (minutes to hours, not TJ's 10 seconds). It is a hosted bot rather than TJ, but it acts on the marketplace only and uses no agent identity, and the design already names it as the fallback when no TJ runs. |
| A scheduled workflow in the marketplace | A GitHub Actions job runs `marketplace generate` and opens the pull request. A pull request opened with the workflow's own token starts no checks, so it would need an app or personal token: a second bot identity. |
| Nothing until step 4 | Pins move only when a person runs `marketplace generate`. Every publisher merge until then reaches no session until someone remembers, which is the failure of 29 Nov 2026. |

Renovate checks the marketplace about every four hours, and GitHub's auto-merge merges a pin pull request as soon as the required checks pass ([marketplace#9](https://github.com/tjentic/marketplace/pull/9)). It stays the fallback after step 4, which reuses its pull requests rather than opening duplicates.

</details>

---

## 1. How TJ runs

TJ is several ordinary programs (processes) on your machine. Each one has one job, so a crash in one session cannot take down another.

| Process | Started by | Runs until | Owns |
| --- | --- | --- | --- |
| `tj codex` or `tj claude` (a **session process**) | You, in a terminal tab | You close the tab or end the session | One session: its driver, its clients, the Codex relay and the answers to TJ's tools |
| `tj runtime` (the **background runtime**) | The first session process, when none is running ([its lifecycle](#starting-and-stopping-the-runtime)) | No session is open and no pull-request wait remains | The marketplace feed, plugin copies, pull-request waits, messages between sessions, and ending the clients of a session that was killed outright |
| `tj mcp` | Claude's own screen, or a Codex app-server resuming an older thread | Its client ends | A small bridge serving TJ's tools over MCP and forwarding each call to the session process |
| `tj acp` | The ACP client `tj open` starts; from step 9, also `tj claude` | You close that view | One headless Claude subagent, shown to the ACP client; from step 9, your main conversation too |
| `tj watch` (the monitor) | Claude's own screen, as a plugin monitor | The screen closes | Notices, and from 4 Dec 2026 one-line tab messages, into Claude's screen, until step 9's view replaces it ([decision D4](#decisions-before-building)) |
| Claude Code and Codex | The session process, each in a process group of its own, the interactive one holding the terminal ([ending a session](#the-terminal-process-groups-and-ending-a-session)) | Their session process ends | Unchanged client behaviour |

Each tab is its own session, and sessions of either client can run side by side, sharing one `tj runtime`. That is how sessions message each other. The two diagrams below show one session each.

### TJ's processes with Codex

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    subgraph Machine[TJentic on your machine]
        Terminal[codex --remote]:::inside
        subgraph CodexTab[tj codex, one tab]
            Relay[Relay]:::inside
            CodexDriver[Codex driver]:::inside
        end
        AppServer[codex app-server]:::inside
        Runtime[tj runtime]:::inside
        Others[Your other tj sessions,<br>in other tabs]:::inside
    end
    GitHub[GitHub<br>tjentic/marketplace]:::outside

    Terminal -->|1 WebSocket on<br>TJ's socket| Relay
    Relay -->|2 forwards, adds TJ's<br>tools and standards| AppServer
    CodexDriver -->|3 own connection: reloads,<br>subagents, messages| AppServer
    CodexTab <-->|4 local socket| Runtime
    Others <-->|4 local socket| Runtime
    Runtime -->|5 asks whether the<br>marketplace's pins moved| GitHub

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
    classDef boundary fill:#DDF4FF,stroke:#0B3D91,color:#0B3D91,stroke-width:3px
    classDef tab fill:#FFFFFF,stroke:#57606A,color:#1F2328
    class Machine boundary
    class CodexTab tab
    linkStyle default stroke:#6E7781,stroke-width:1.5px
```

| # | What moves |
| --- | --- |
| 1 | Codex's terminal speaks JSON-RPC over a WebSocket. TJ gives it TJ's socket instead of the app-server's ✔. |
| 2 | The relay passes every message through. The exceptions: it adds TJ's tools and standards to the terminal's `thread/start`, and it answers TJ's own tool calls itself ✔. |
| 3 | The driver keeps its own connection for reloads, subagent threads and delivering messages ✔. |
| 4 | A **local socket** is an address on your machine that two processes use to talk, like a phone line that never leaves the house: a Unix socket on Linux, a named pipe on Windows. Every session registers here, whichever client it runs, and receives new revisions and messages. |
| 5 | The runtime asks GitHub whether `tjentic/marketplace`'s pins moved. TJ will open and merge the one pin update there; today nothing does. |

### TJ's processes with Claude

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    subgraph Machine[TJentic on your machine]
        subgraph ClaudeTab[tj claude, one tab]
            ClaudeDriver[Claude driver]:::inside
        end
        Claude[claude]:::inside
        Runtime[tj runtime]:::inside
        Others[Your other tj sessions,<br>in other tabs]:::inside
    end
    GitHub[GitHub<br>tjentic/marketplace]:::outside

    ClaudeDriver -->|1 stdin, stdout,<br>or launch flags| Claude
    ClaudeTab <-->|2 local socket| Runtime
    Others <-->|2 local socket| Runtime
    Runtime -->|3 asks whether the<br>marketplace's pins moved| GitHub

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
    classDef boundary fill:#DDF4FF,stroke:#0B3D91,color:#0B3D91,stroke-width:3px
    classDef tab fill:#FFFFFF,stroke:#57606A,color:#1F2328
    class Machine boundary
    class ClaudeTab tab
    linkStyle default stroke:#6E7781,stroke-width:1.5px
```

| # | What moves |
| --- | --- |
| 1 | Headless, Claude reads stream-json on stdin and writes it on stdout. While Claude's own screen is shown, TJ sets it up only through launch flags. |
| 2 | The **local socket** from the Codex diagram: this session registers with the same runtime and receives new revisions and messages. |
| 3 | The runtime asks GitHub whether `tjentic/marketplace`'s pins moved. TJ will open and merge the one pin update there; today nothing does. |

Every TJ process reads and writes one SQLite database, `workflows.sqlite3` ([store](#25-store)).

### Starting and stopping the runtime

Every session needs the one runtime, and any session may be the first to start, so the runtime's life has rules:

| Concern | Design |
| --- | --- |
| Where it listens | Linux: `$XDG_RUNTIME_DIR/tjentic/runtime.sock`. That folder belongs to you alone (mode 0700) and is emptied when you log out, and the path stays well under the 108 bytes a socket path may have. Where `XDG_RUNTIME_DIR` is unset, as in CI and some SSH logins, TJ uses `/tmp/tjentic-<your user number>/`, as `tmux` does. It creates that folder with mode 0700 and refuses to use one that someone else owns or that others can open, because anyone can create a folder in `/tmp` first. Windows: the named pipe `\\.\pipe\tjentic-<your user SID>-runtime`. |
| Only one runs | Before it touches the socket, the runtime takes an exclusive lock on `runtime.lock` beside it (on Windows, `%LOCALAPPDATA%\tjentic\runtime.lock`), with the standard library's `File::try_lock` (stable since Rust 1.89; TJ's toolchain is 1.95), so no crate is needed. The operating system drops the lock when the process ends, even when it is killed outright, so a lock is never stale. A runtime that finds the lock taken exits at once, successfully. |
| Starting | A session connects to the socket. If nothing answers, it starts `tj runtime` and retries for up to 5 seconds, waiting 50 ms and doubling. Two sessions starting at once both start a runtime; one wins the lock, the other exits, and both sessions connect to the winner. |
| A stale socket | A runtime that crashed leaves its socket file behind on Linux, and connecting to it is refused. Only the runtime holding the lock removes and re-creates the file, so no session ever deletes a live runtime's socket. A Windows pipe disappears with its process. |
| Version handshake | The first message each way carries a protocol number, raised on any incompatible change, and the `tj` build (version and commit). The same build carries on. On a different build, the runtime checks whether its own executable file has been replaced since it started, by file identity with the `file-id` crate TJ already uses. If it has, `tj` was upgraded: the runtime tells every session it is retiring, finishes its current store write, releases the lock and exits, and the new session starts the new runtime. If it hasn't, the runtime stays. Either way a session whose protocol number doesn't match runs without a runtime, keeps its conversation, and shows in `tj status` that it needs a restart for updates. |
| Detaching | The runtime must outlive the tab that started it. Linux: it starts in a new session (`setsid`, `process-wrap`'s `ProcessSession`), with no controlling terminal, its standard input and output on `/dev/null` and its log in `$XDG_STATE_HOME/tjentic/runtime.log`, so closing the tab, which signals the tab's own session, doesn't reach it. Windows: it starts with `DETACHED_PROCESS`, `CREATE_NEW_PROCESS_GROUP` and `CREATE_BREAKAWAY_FROM_JOB` (`process-wrap`'s `CreationFlags`), and is never put in a session's job object. Whether a Windows Terminal tab's job allows that breakaway is checked in step 2f; if it doesn't, the plan records the gap. |
| Ending | It exits 30 seconds after the last session leaves when no pull-request wait remains, so a quick restart reuses it. |

### The terminal, process groups and ending a session

A **process group** is a set of processes the operating system can signal together. On Windows the nearest thing is a **job object**. A tab's **foreground** group is the one allowed to read the terminal.

**Interactive clients.** A program outside the foreground group is stopped by the operating system as soon as it reads the terminal. Codex's terminal, started in a group of its own without the foreground, stayed stopped (state `T`) for 8 seconds; given the foreground, it ran ✔. So for Codex's terminal and Claude's screen, TJ on Linux:

1. Saves the terminal's settings, then starts the client in a process group of its own (the standard library's `process_group(0)`), hands it the foreground with `tcsetpgrp`, and sends the group `SIGCONT` in case the client read the terminal before the handoff and was stopped. TJ blocks the `SIGTTOU` signal on its own thread while it does this, because a process outside the foreground that changes the foreground is otherwise stopped. All of it goes through the `nix` crate's safe functions, which `process-wrap` depends on already, so TJ needs no `unsafe`.
2. Never reads the terminal while the client runs. The client puts the terminal in raw mode, so Ctrl+C reaches the client as a key, not as a signal to TJ.
3. When the client exits, takes the foreground back and restores the saved settings, so a client that crashed in raw mode doesn't leave the tab unusable.

On Windows there is no foreground group: the client shares the console, TJ doesn't read console input while it runs, and TJ ignores console Ctrl+C events.

**Other children,** the app-server, headless Claude and each subagent, get a group of their own on Linux and join the session's job object on Windows. They read and write pipes, never the terminal.

**What "ending" means.** A group is ended only when something signals it, and a process killed outright can't. A child group outlived its parent killed with `SIGKILL` in a test ✔. So:

| Case | Linux | Windows |
| --- | --- | --- |
| The session ends normally: the client exits, you end the session, or the tab closes and sends `SIGHUP` | TJ sends `SIGTERM` to each child group, waits 5 seconds, then sends `SIGKILL` to the group | TJ closes the job object. It is created with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` (`process-wrap`'s `JobObject` with `KillOnDrop`), so every process in it ends at once |
| TJ is killed outright | Each direct child gets `SIGTERM` from the kernel (`PR_SET_PDEATHSIG`, `process-wrap`'s `PropagateThreadDeath`). The signal follows the thread that started the child, so TJ starts children only from its one runtime thread, never from `spawn_blocking`. Grandchildren aren't signalled by that, so the runtime, which sees the session's socket close, ends every group the store recorded for that session. It first checks each group leader's start time, so a process ID the system has reused is never signalled. If the runtime is gone too, the next `tj` to start does the same sweep. | The kernel closes TJ's handle to the job when TJ dies, however it dies, and kill-on-close ends every process in it |
| A grandchild leaves its group, for example by calling `setsid`, as each of Claude's background shells does ✔ | A group signal misses it. `SIGTERM` comes first in every case above, and Claude ends its own shells on it ✔. Before a `SIGKILL`, TJ lists the child's descendants by parent ID through the process table, and afterwards ends each one still alive, checking its start time. One whose parent was already gone before TJ looked is out of reach; a cgroup, through systemd's user scope, would reach it on Linux systems that have one, and the plan records the gap | Can't happen: TJ's job doesn't allow breakaway |

---

## 2. Crates, modules and the domain model

### 2.1 Package layout

The [Rust project layout standard](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions/project-layout/SKILL.md) asks for one package unless a concrete reason splits it, and TJ has none yet. So TJ is one package.

The generated Codex types ([Codex driver](#32-codex-driver)) are the likely exception. If they slow TJ's builds measurably, they move into a crate of their own, which the standard allows for compile time.

```text
tj/                        # renamed from listener/; moves to the repository root when Python leaves at cutover
  Cargo.toml
  rust-toolchain.toml      # exact toolchain, as the listener pins today
  src/lib.rs               # declares the modules
  src/main.rs              # composition root
  src/domain.rs
  src/domain/…
  src/codex/protocol.rs    # generated from the pinned Codex's schema, committed
  tests/it/main.rs         # the one integration-test binary
clients.toml               # the pinned client versions: Codex 0.172.0, Claude Code 2.1.332
```

`clients.toml` is the one place a client version is written. The native CI install, TJ's start-up version check and a CI check all read it. That check regenerates the Codex types from the pinned client and fails on any difference.

Before step 1, CI pinned Claude Code 2.1.296 while this machine ran 2.1.332; the one file ended that drift.

### 2.2 Modules of `tj`

The layout follows the standard:

- A `domain` module holds the model, its ports and its use cases. It does no I/O: no files, network or processes.
- Every other top-level module is an adapter, named for what it adapts.

| Module | Kind | Holds | From |
| --- | --- | --- | --- |
| `main.rs` | Composition root | Reads arguments, environment and the clock, builds the adapters and calls the domain | New |
| `domain` | Domain | The areas in the [domain model](#23-domain-model) | Listener's `domain`, extended |
| `cli` | Adapter | `clap` commands: `claude`, `codex`, `open`, `recover`, `sessions`, `item`, `report`, `status`, and the hidden `runtime`, `mcp` and `acp` | Listener's `cli`, extended |
| `codex` | Adapter | Codex driver: app-server process, connection, relay, conversions from the protocol crate | New |
| `claude` | Adapter | Claude driver: headless stream-json process, screen launch, control messages | New |
| `acp` | Adapter | TJ's ACP agent side, serving one Claude subagent to an ACP client, and from step 9 your main conversation | New, step 7; extended in step 9 |
| `mcp` | Adapter | TJ's tools as an MCP server | Rewrites Python `watch/tools.py` |
| `ipc` | Adapter | The local socket between session processes and the runtime | New |
| `github` | Adapter | Issues, pull-request links, the marketplace feed, pin pull requests and revision downloads | Listener's `github`, extended |
| `azure` | Adapter | Azure Boards work items | Listener, kept |
| `sqlite` | Adapter | The Diesel store and its migrations | Listener, extended ([store](#25-store)) |
| `history` | Adapter | Reading Claude and Codex transcripts for recovery | Listener, kept |
| `processes` | Adapter | Process table and process groups | Listener, extended |
| `marketplace` | Adapter | The marketplace manifest's wire types, converted into `plugin::Marketplace` | New, step 2b |
| `revisions` | Adapter | Each pinned plugin revision's tree on disk, Codex's copies of them, and which copies are still in use | New: reading a tree in step 2c, the rest in step 2h |
| `workspace`, `worktree` | Adapter | A project's Git worktrees | Listener, kept |
| `project`, `config` | Adapter | A project's checked-in plugin names, and your files under `~/.config/tjentic` | Listener's `project`, extended |
| `terminal` | Adapter | Opening a tab (Kitty first) for `tj open` | Rewrites Python `hosts/terminal.py` |

To read the code, start at `main.rs`, then `domain/session/service.rs` (the loop every session runs), then one driver: `codex.rs`.

**Visibility.** `tj` is an application with a library half, so `tests/it` can reach it:

- An item is `pub` only when `main.rs`, the binary's `cli` modules or the integration tests use it, or when that API exposes it, such as a public error's source.
- Everything else is `pub(crate)` or private.
- Nothing is re-exported. The listener's `pub use uuid::Uuid` and its blanket `pub mod` declarations go.

### 2.3 Domain model

Each area is a module under `domain`, named for its concept. Types take the clearest noun and let the module supply the context, so it is `lane::Setting`, not `LaneSetting`. Each area's ports sit in its own `ports.rs`, beside the use cases in `service.rs` that need them.

| Area | Main types | Ports | What it decides |
| --- | --- | --- | --- |
| `client` | `Client` (`Claude`, `Codex`), an enum whose members answer their own facts, such as their built-in lanes and, once a driver needs them, executable and profile variable; `Family`, a model family one client offers, and `Effort` | — | Which client a session runs on. Replaces the listener's `owner::Host`. |
| `session` | `Session`, `Launch`, `Handle`, `Placement`, `Wrapper`, `Link`, `Claim` (kept); `Start`, `Opened`, `Thread`, `Turn`, `Event` (new) | `Driver` (new), `Processes` (kept) | One conversation, the TJ process holding it, its worktree and tracker links, and what TJ needs from any client. Refuses a second writer. |
| `lane` | `Lane` (`L1` to `L6`), `Setting` (model family and effort), `Ladder`, `Assessment` (the lane and reason the delegating agent gave, as [decision D2](#decisions-before-building) decided) | — | Which model family and effort delegated work gets. An unknown lane or family is an error, never a fallback. |
| `plugin` | `Name`, `Selection`, `Location`, `Marketplace`, `Plugin`, `Pin`, then `Revision` (2c), `Source` (2h), `Loaded`, `Moved` and `Update` | `Feed`, `Pins`, `Revisions` | Which plugins a project selects, whether the marketplace lists each, the pin it holds for each, what each session has loaded, and the pin pull request TJ opens |
| `standards` | `Convention` and `Conventions` (2c), then `Delivered` (3) | — | The convention text put in front of the model, delivered once per revision |
| `tool` | `Tool` (closed set), `Call`, `Output` | — | TJ's tools, their names and input schemas: one list for both clients |
| `delegation` | `Delegation` (aggregate root), `Child`, `child::State` | — | A session's subagents: start, message, follow-up, wait, interrupt, list, close, resume |
| `message` | `Message`, `Recipient`, `Outcome` | — | A message to a session: stored, submitted, refused or unknown. Absorbs the listener's `delivery`. |
| `permission` | `Prompt` (what a subagent asked: tool and input), `Decision` (`Allow`, `Deny`) | — | What a client asked a person, and the person's answer ([permission prompts](#38-permission-prompts-in-subagents)) |
| `report` | `Report` | — | An error with its session, versions, command and output |
| `item`, `tracker`, `forge`, `wait`, `owner`, `id`, `slug` | As today | As today | Tracker items, references and pull-request waits |

A subagent's life is a state enum, as the [domain-design standard](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions/domain-design/SKILL.md) asks. Each transition is a `&mut self` method on `Delegation` that returns an error when the move is not allowed, such as messaging a closed subagent. A crash is a state too, so it is recorded rather than lost.

```mermaid
stateDiagram-v2
    [*] --> Running: delegate
    Running --> Running: send_message
    Running --> Idle: turn ends, or interrupt_agent
    Idle --> Running: followup_task or send_message
    Running --> Closed: close_agent interrupts first
    Idle --> Closed: close_agent
    Running --> Failed: client error or exit
    Idle --> Failed: client exits
    Closed --> Idle: resume_agent
    Failed --> Idle: resume_agent
    Failed --> Closed: close_agent
```

The port traits below are sketches for reading, not final code. Rust allows `async fn` in a trait, and generics pick the implementation at compile time.

Both the session process and the runtime run tokio's single-threaded runtime, so TJ's own futures never cross threads and its domain needs no `Send` bounds or `Arc<Mutex<…>>`. Where a library such as `rmcp` asks for `Send`, its adapter meets that at the edge. Three rules keep that one thread responsive and correct:

| Rule | How |
| --- | --- |
| Tasks stay on the one thread | TJ's own tasks start with `tokio::task::spawn_local` inside a `LocalSet`, so they need no `Send`. A tool call that takes long, such as `wait_agent` or a merge waiting for its checks, runs as its own task, so the session keeps reading the client while it waits. |
| `select!` loses nothing | The session loop waits on several things at once with `tokio::select!`, which drops every branch that didn't finish. So each branch must be cancel-safe: dropping it must lose nothing. Each driver reads its client in a task of its own that owns the reader, decodes whole messages and sends each finished `Event` into a channel; `Driver::next` only receives from that channel, which tokio documents as cancel-safe. The runtime connection works the same way. Writes, such as an answer or a reload, are never `select!` branches, because a dropped write could send half a message. |
| Blocking work stays off the loop | Diesel's SQLite calls block. Each process has one store thread that owns its one connection; async code sends it a job and awaits the reply. `gh` and the clients are child processes, which `tokio::process` awaits without blocking. |

Domain values and their transitions are plain synchronous Rust. A use case in `service.rs` is `async` only because it awaits a port; it does no I/O itself.

`tj/src/domain/session/ports.rs` (proposed)

```rust
/// What TJ needs from a client. The Codex and Claude adapters implement it.
pub(crate) trait Driver {
    /// Start or resume the session with TJ's plugins, standards and tools.
    async fn open(&mut self, start: &Start) -> Result<Opened, OpenError>;
    /// The next thing the client did: a tool call, a turn ending, a subagent's progress or an error.
    async fn next(&mut self) -> Option<Event>;
    /// Answer one of TJ's tool calls.
    async fn answer(&mut self, call: &tool::Call, output: tool::Output) -> Result<(), AnswerError>;
    /// Pass on a person's answer to a permission prompt a subagent raised.
    async fn decide(&mut self, prompt: &permission::Prompt, decision: permission::Decision)
        -> Result<(), AnswerError>;
    /// Load new plugin revisions and their conventions into the running session.
    async fn reload(&mut self, loaded: &plugin::Loaded, conventions: &standards::Conventions)
        -> Result<(), ReloadError>;
    /// Deliver a message to the main thread or a subagent.
    async fn deliver(&mut self, to: Thread, message: &message::Message) -> message::Outcome;
}
```

`tj/src/domain/plugin/ports.rs` (proposed)

```rust
/// Where TJ learns that the one branch it follows moved. The runtime builds one for the marketplace's
/// default branch. GitHub conditional requests first; a hosted webhook relay can replace it without
/// changing anything else.
pub(crate) trait Feed {
    async fn moved(&mut self) -> Result<Moved, FeedError>;
}

/// The marketplace's plugin list and the commit it pins for each plugin, as of one marketplace commit.
pub(crate) trait Pins {
    async fn read(&mut self, at: &Moved) -> Result<Marketplace, PinsError>;
}
```

The marketplace's pins replace the project pins, so three things change:

| Was | Now |
| --- | --- |
| `Feed` took a list of publisher branches | `Feed` follows one branch, set when it is built: the marketplace's default branch. The adapter keeps the repository, branch and `ETag`, so `Branch` is no domain type. |
| `Pins` read and updated a project's pins | `Pins` only reads the marketplace's. Nothing in `plugin` updates a project's pin, because a project has none. |
| `Publisher` named where a plugin comes from | `Source` does, as one field of the marketplace's entry for the plugin |

`Revisions` stays as it is: it fetches one plugin's tree at a pinned commit and unpacks it. `Selection` is now only names, and `Marketplace::resolve` turns a `Selection` and its dependencies into plugins with pins, or returns an `UnknownPlugin` error naming the plugin and the file that named it.

TJ's pin pull request ([live updates](#34-live-updates-and-pins)) is an `Update` opened through the `forge` area. It adds no port to `plugin`.

### 2.4 Dependencies

Every general-purpose need is met by a maintained crate or an established tool, as [dependency selection](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions/dependency-selection/SKILL.md) requires. The facts below were read from crates.io on 29 Nov 2026. "Dependents" counts crates that depend on it directly.

| Need | Choice | Compared | Observed |
| --- | --- | --- | --- |
| Async runtime | `tokio`, single-threaded | None comparable; `rmcp` and the ACP SDK both require it | 1.54.1, 85,492 dependents |
| WebSocket for the relay | `tokio-tungstenite` | `async-tungstenite` (219), `fastwebsockets` (63), `tokio-websockets` (51) | 0.30.0, 4,089 dependents |
| Local socket on Linux and Windows | `interprocess` | `parity-tokio-ipc` (no release since 2021), `tipsy` (1 dependent) | 2.4.10, 302 dependents |
| Process groups and job objects | `process-wrap` | `command-group`, the same authors' predecessor, no release since 2023 | 11.0.0, 147 dependents |
| Codex wire types | Generated from the pinned schema with `typify`, see [Codex wire types](#7-open-questions) | OpenAI's `codex-app-server-protocol` as a Git dependency at `3d86e43` failed to resolve: its `codex-api` dependency needs a `tokio-tungstenite` feature only Codex's fork has, and Codex's workspace patches six crates with forks. `codex-codes` 0.169.15 (29 Nov 2026, 1 dependent) tracks an older Codex. | `typify` 0.10.2, 292 dependents; not yet tried on this schema |
| JSON-RPC framing | Codex's own message types, from the schema | `jsonrpsee` 0.26.2 (272): built for JSON-RPC 2.0 messages, which carry a `jsonrpc` field Codex leaves out ✔. The relay must also pass on messages it doesn't read. | — |
| Claude wire types | `claude-codes`, see [Claude wire types](#7-open-questions) | `claude-agent-sdk` 0.1.1 (Sep 2025, 1 dependent; the repository it names is gone), `claude-agent-sdk-rs` 0.6.4 (Feb 2026, 4), `cc-sdk` 0.8.1 (Apr 2026, 3). None tracks a recent Claude Code. | 2.1.333 (25 Nov 2026), 1 dependent |
| MCP server for TJ's tools | `rmcp`, the official SDK | `rust-mcp-sdk` 2.0.1 (56), `mcp-sdk-rs` 0.3.4 (2025, 1) | 3.12.0, 2,659 dependents |
| ACP agent side | `agent-client-protocol`, the official SDK | `agentkit-acp-sdk` 5.4.0 (2 dependents) | 5.6.1, 180 dependents |
| HTTP | `reqwest`, replacing the listener's `ureq` | `ureq` 3.5.2 (5,460), blocking | 0.13.5, 33,802 dependents; runs on tokio, which TJ now has |
| GitHub writes | The `gh` command, as the listener uses it | `octocrab` 0.54.9 (294) | `gh` keeps your sign-in in one place and is already how the listener reaches GitHub |
| Publisher revisions | GitHub's tarball of the pinned commit, unpacked with `flate2` and `tar` | `git2` 0.21.0 (2,092), `gix` 0.91.0 (542), the `git` command. A mirror isn't needed when every revision is a known commit. | `flate2` 1.1.11 (9,196), `tar` 0.4.46 (3,974) |
| Store, CLI, errors, IDs, extension traits | `diesel`, `clap`, `thiserror`, `anyhow`, `newtype-uuid`, `easy-ext`, kept | — | Decided in [the store record](../plans/migration/STORE.md#diesel) and the Rust standards |

### 2.5 Store

The listener's store stays. It uses one SQLite database, a busy timeout and immediate transactions for anything that reads before it writes, and every process opens its own connection.

| Change | Design |
| --- | --- |
| New tables | `reports`, `children` (each subagent and its state), `threads` (each conversation TJ drives, the tool set TJ gave it, the revision of conventions its instructions hold and whether its history shows it), `loaded` (each open session's generation of each plugin), `copies` (each Codex copy TJ wrote), `approvals` (each pull request head you approved with `tj approve`), `pins` (the marketplace commit TJ last read, and each plugin's pinned commit in it), and `messages` with `receipts` |
| Who migrates | Today the listener applies Python's `schema.sql` and its own baseline, and replaces a database from any older schema rather than upgrading it ([importer removal design](remove-agent-store/design.md)). At cutover `tj` becomes the only runner: Python's files move into `tj/` and the `user_version` record continues, as the [Diesel migrations convention](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/diesel/skills/conventions/migrations/SKILL.md) asks when another runner already owns the history. Until cutover each schema change still replaces the database, so item ownership starts empty after each. The cutover's schema change carries the ownership records forward from the copy, the one exception ([item ownership](item-ownership/design.md#6-running-it)). |
| Two processes starting at once | A process migrates inside an immediate transaction. If that fails because another process applied the same migration a moment earlier, it runs the migrations again and carries on, as the Diesel migrations convention asks. |
| Delivery | A new revision or a message is a row. A session records a receipt when its driver has delivered it, and a reconnecting session receives only rows without its receipt. The listener's pull-request waits already work this way. Delivery is at least once: a crash between delivering and recording the receipt can repeat one notice, which is harmless, and nothing is lost. |

### 2.6 Design checklist for steps 2 and 3

The [Rust design checklist](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions/design-checklist/SKILL.md) lists what a design decides before any code. These are its answers for steps 2 and 3, the first code the agent writes for you to read. Each later step adds its answers here before it starts. The names are proposals that follow the [naming convention](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions/naming/SKILL.md).

**Structure**

| Decision | Answer |
| --- | --- |
| Crates | One package, `tj` ([package layout](#21-package-layout)). The generated Codex types move to a crate of their own only if the `typify` spike shows they slow builds measurably. |
| Modules | **2a:** `domain::client`, `domain::lane`, the `config` adapter's `[lanes]` table, and the `cli::lanes` command. **2b:** `domain::plugin`, and the `marketplace` (the manifest's wire types) and `project::selection` (a repository's selection) adapters; `worktree` gains reading the default branch and a commit's files. **2c:** `domain::standards`, `plugin::Revision`, and the `revisions` adapter's reading of one revision's tree from disk, with its own answers below the crates compared. **2d:** `domain::report` and its table in `sqlite`. **2e:** `domain::message` and its two tables. **2f:** `ipc`; `runtime` is a `cli` command built on it. **2g:** `processes` grows process groups. **2h:** reading the marketplace at launch, and `revisions`. **3:** `codex`, with `codex::protocol` (generated) and `codex::relay`; `domain::session` gains `Driver`, `Thread` and `Event`, and `domain::tool` arrives. No `shared` or `common` module. |
| Visibility | As in [modules of `tj`](#22-modules-of-tj): `pub` only for what `main.rs`, the binary's `cli` modules and `tests/it` use, and for the types that API exposes, such as a public error's source. Everything else is `pub(crate)` or private, and nothing is re-exported. |
| Wiring | `main` reads the arguments, the environment (`XDG_*`, `CODEX_HOME`, `CLAUDE_CONFIG_DIR`), your `~/.config/tjentic/config.toml`, the clock, and the build's version and commit. It builds the store, `processes`, the runtime connection and the command's driver, and passes them to `session::service::run` as generic parameters. **2a:** `cli::lanes` reads the variable `config::File::VARIABLE` names (`XDG_CONFIG_HOME`, or `APPDATA` on Windows) and your home folder, passes both to `config::File::locate`, and writes the `Ladder` that `file.ladder()` gives to a locked standard output. |
| Names | Each new type takes its context from its module: `lane::Setting`, `plugin::Name`, `message::Body`, `codex::Driver`. Row types in `sqlite` keep the listener's `Row` suffix, because it says which of two representations of one concept a type is. |

**Values.** Each value with a rule has a private field and one fallible constructor, so the rule is checked once.

| Value | Rule | Built by | Error |
| --- | --- | --- | --- |
| `client::Client` | `Claude` or `Codex`. An enum, and every `match` on it is in `client`, so other code works for any client. `strum` derives its list (`Client::VARIANTS`) and its name (`Display`, also its settings key), and `parse` looks a name up in that list, so no variant can be left out of any of them and there is no other way to parse one; `enum_map` derives `Enum`, so it can key the ladder. | `Client::parse(&str)` | `client::ParseError { name }`, which lists the clients |
| `lane::Lane` | One of `L1` to `L6`. An enum, not a newtype, derived as `Client` is. | `Lane::parse(&str)` | `lane::ParseError { name }`, which lists the lanes |
| `client::Family` | One of Claude's `opus`, `sonnet`, `haiku` and `fable`, or Codex's `astra`, `sol`, `terra` and `luna`. A closed enum, and each family belongs to one client. TJ always runs a family's newest release, so no release or version can be named or pinned. Source: Tommy, 2026-11-30. Listed and named by `strum`; `parse` looks only among the client's families. | `Family::parse(&str, client)` | `FamilyError { client, name }`, which lists that client's families |
| `client::Effort` | A non-empty lowercase word. Codex's schema leaves effort open, "a non-empty reasoning effort value advertised by the model" ✔, so it is a checked string, not an enum. | `Effort::new(String)` | `EffortError { Empty, Invalid { effort } }` |
| `lane::Setting` | A `Family` and an `Effort`, with no rule of its own | `Setting::new(family, effort)` | None |
| `lane::Override` | A change to one lane on one client: a `Client`, a `Lane`, and an optional `Family`, always one of that client's, and an optional `Effort`. Private fields, so no override can name another client's family. | `Override::parse(client, lane, model, effort)`, the model and effort as written | `OverrideError { Model { client, lane, source: FamilyError }, Effort { client, lane, source: EffortError } }` |
| `lane::Ladder` | A `Setting` for every lane on every client, held whole in an `enum_map::EnumMap` keyed by lane and then client, so equal settings make equal ladders and it derives `Hash` with no `Ord`. The built-in ones come from `client.default_setting(lane)`, one `match` over client and lane, so the compiler checks that none is missing. | `Ladder::default()`, then `ladder.with_overrides(overrides)`, which takes checked `Override` values and can't fail. Each replaces only the fields it gives. | None |
| `config::File` | `tjentic/config.toml` in an absolute folder: the one the settings variable names, or else that folder's usual place under home | `File::locate(variable, home)` | `LocateError` |
| `plugin::Name` | Lowercase letters, digits and `-`, not empty | `Name::parse(&str)` for the marketplace's bare names; `Name::parse_qualified("rust@tjentic")` for settings, which also refuses text naming no marketplace or another one | `NameError { Empty, Invalid { name }, Unqualified { name }, OtherMarketplace { name, marketplace } }` |
| `plugin::Pin` | A commit of 40 hexadecimal digits. `forge::Oid` also takes SHA-256 names, which aren't marketplace pins. | `Pin::parse(&str)` | `PinError { text }` |
| `forge::Oid` (kept) | 40 hexadecimal characters | `Oid::parse` | The listener's |
| `plugin::Selection` | The names one checkout's sessions load, each once with the file that named it, with what was left out because its marketplace was replaced and the files that couldn't be read where the branch left the default branch ([the selection rule](#step-2b-plugin-selections-and-the-marketplace)) | `Selection::from_settings(claude, codex, personal)`, which keeps the first file for a repeated name | `SelectError { Name { location, source: NameError }, Differ { plugin, present_in, missing_from } }` |
| `plugin::Revision` (2c) | A plugin's `Name` and its `Pin`: the identity of one tree on disk, with no rule of its own | `Revision::new(plugin, pin)` | None |
| `standards::Convention` (2c) | One convention of a revision: its plugin's `Name`, its folder's name and the text of its `SKILL.md` after the frontmatter. No rule of its own: plugin-template's check holds a skill's name. | `Convention::new(plugin, name, text)`, by the `revisions` adapter | None |
| `standards::Conventions` | The conventions ordered by plugin and name, and no task text. The marketplace pins each plugin once, so each comes from one revision. | `Conventions::new(conventions)`, from any number of revisions' `Convention`s | None |
| `revisions::Folder` (2c) | The folder holding each revision's tree at `<plugin>/<commit>/`, which 2h fills under `$XDG_STATE_HOME/tjentic/revisions/` | `Folder::new(&Path)` | None |
| `message::Body` | At least one character that isn't whitespace, so a blank message is refused | `Body::new(String)` | `EmptyBody` |
| `ipc::SocketPath` (2f) | Shorter than the platform's limit: 108 bytes on Linux, including the closing zero byte | `SocketPath::new(PathBuf)` | `PathTooLong { path, limit }` |
| `session::Group` (2g) | A process group's leader and the leader's start time | `Group::new(leader, started)` | None |

**Entities.** Each has private fields read through getters, and an ID typed by the entity, so two kinds of ID can't be swapped.

| Entity | ID | Why that form |
| --- | --- | --- |
| `delegation::Child` | `TypedUuid<Child>` | TJ assigns it in `delegate`, before the client has a thread, so it can be stored and shown at once |
| `session::Thread` | `TypedUuid<Thread>` | The client assigns it: Codex thread IDs are UUIDv7 ✔ and Claude's `--session-id` must be a UUID ✔. A thread ID that isn't one is refused at the adapter's edge. |
| `message::Message` | `TypedUuid<Message>` | The sender assigns it before sending, so sending again is the same message, not a second one |
| `report::Report` | `Id<Report>` | The store assigns it as SQLite's row number, so `tj report 12` stays short |

**Aggregates, state and behaviour**

| Decision | Answer |
| --- | --- |
| Aggregates | `delegation::Delegation` is the one new root. It owns its `Child` values, holds its session and each child's `Thread` by ID, and every change is a `&mut self` method returning a `Result`. Its rules: a child's ID is unique, a closed child takes no message, and a child can't delegate. `plugin::Marketplace` is read whole and never changed, so it is a value, not an aggregate. |
| State | `child::State` is `Running { waiting: Vec<permission::Prompt> }`, `Idle`, `Closed` or `Failed { report: Id<Report> }`, with the moves in the [state diagram](#23-domain-model). `waiting` is a list because Codex can ask about two commands of one turn at once. |
| Behaviour | Each operation has a receiver: `Lane::parse`, `Client::parse`, `Family::parse`, `Override::parse`, `client.default_setting(lane)`, `ladder.setting(lane, client)`, `ladder.with_overrides(overrides)`, `File::locate`, `file.ladder()`, `Checkout::selection`, `Selection::from_settings`, `marketplace::Folder::read`, `marketplace.resolve(&selection)`, `folder.conventions(&revision)`, `Conventions::new` and its `Display`, `delivered.is_behind(&revision)`, `group.matches(started)`, `delegation.close(child)`. No new free function for an operation in the library; `sqlite::open_connection` is a private helper that opens a connection from a URI, which is no value of TJ's. In the binary, `cli::lanes::run` is one: it starts from the process's environment, which is no value of TJ's. Two new extension traits. `StrExt::for_terminal`, in the library's `escape` module, exported and sealed for the binary, because making text safe to show is true of any text TJ prints ([crates compared](#26-design-checklist-for-steps-2-and-3)). `ErrorExt::is_absent`, private to `revisions`, because whether nothing is at a path is a question about an `io::Error`. |
| Events | `Delegation` raises `delegation::Event`: `Finished`, `Failed` or `Waiting` (a permission prompt). The parent's conversation reacts with a notice, so the store's `save` writes each event into `messages` in the same transaction. Nothing else raises one: nobody reacts when a report is recorded, a lane is assessed or a row is delivered; commands read those. |

**Boundaries**

| Decision | Answer |
| --- | --- |
| Ports | `session::ports::Driver` (two real clients), `session::ports::Processes` (the process table, kept), and `plugin::ports::Feed`, `Pins` and `Revisions` (GitHub and disk). Storage has one port per area, each implemented by `sqlite`: `report::ports::Reports` (`record`, `list`), `message::ports::Messages` (`send`, `pending` for a session, `record_receipt`) and `plugin::ports::Loaded` (`record` a session's generation, `forget` a session's rows, `in_use`). No port exists only to be mocked. The clock and the build's version are read in `main` and passed in. |
| Wire and row types | `config`'s `Document` and its `Entry` tables convert into a `Ladder` with `TryFrom`: the adapter parses each table's client and lane names, builds a checked `lane::Override` from each `Entry`, and applies them to the default `Ladder`, so no unchecked text reaches the domain. It reads `[lanes.<client>.<lane>]` tables of `model` and `effort`, refuses any other key in one and ignores the file's other tables. It parses each client table's name into `Client`, so an unknown client is refused even when its table holds no lane. `marketplace`'s `Manifest` and `Entry` convert into `plugin::Marketplace` with `TryFrom`, refusing a short pin or an unknown source kind (`url` and `git-subdir` are known). TJ reads Claude Code's manifest, because only it records dependencies. 2b keeps no plugin's source; 2h adds `Source` with the checks that fetching needs. `project::selection` reads each client's settings file on the default branch, at the merge base and in the checkout, and the personal layer `tjentic/config.toml` in the Git folder, into unchecked listings that `plugin::Selection` checks. It reads no plugin names from `.tjentic/` ([decision D3](#decisions-before-building)). `revisions` reads each convention's `SKILL.md` into a private `Skill`, which drops the frontmatter and gives the rest to a `standards::Convention`. `codex::protocol` is generated, and `codex` converts it into `session::Event`, `tool::Call` and `permission::Prompt`. `ipc` frames are JSON lines it owns. `sqlite` has a row type per table. No domain type derives a serde or Diesel trait. |
| Storage | Diesel, as selected. Each operation owns its one transaction: recording a report is one insert; sending a message inserts it with `on_conflict(id).do_nothing()` and then compares bodies, so a resend is harmless and a different body under one ID is a conflict; delivering inserts a receipt; a reconnecting session reads messages with no receipt of its own. Failures map to not found, conflict (a unique or foreign-key violation) and unavailable. The schema is one baseline whose `user_version` rises with each change, and an older database is copied beside itself and rebuilt ([store](#25-store)). `Message::restore` runs `Body::new`; `Report::restore` has no rule to check and returns `Self`. |

**Errors.** One enum per fallible operation, beside it. A lower error crosses a layer inside a variant that names what failed, with the cause as its `#[source]`, added with `map_err` rather than a blanket `#[from]`. A message of TJ's own that quotes text it refuses shows it escaped, since it may hold control characters. The TOML library's messages don't: an unknown key inside a lane table is quoted as it decodes, and its excerpt of the file is raw. So `main` escapes every control character but tabs and line breaks, `\r\n` included, in the error report it prints.

| Operation | Error and its variants |
| --- | --- |
| Locating your settings | `config::LocateError`, when neither the settings variable nor the home folder is an absolute path |
| Reading `[lanes]` | `config::LanesError { Read { path, source }, Link { path, link }, NotFolder { path, file }, Parse { path, source }, Table { path, source: TableError } }`. A missing file is not an error: it gives the default ladder. A symbolic link to a missing target, in place of the file or of any folder above it, is `Link`, naming the link, and a file in place of such a folder is `NotFolder`, naming that file. |
| Converting a `[lanes]` table | `config::TableError { Client(client::ParseError), Lane { client, source: lane::ParseError }, Override(OverrideError) }`. Each names what failed, `invalid client table`, `cannot override a <client> lane` or `invalid lane table`, and keeps the cause as its source. |
| Building an override | `lane::OverrideError`, in the values table |
| Reading a selection | `project::selection::ReadError { DefaultBranch(source), MergeBase { branch, source }, CommonDir(source), Committed { location, source }, File { path, source }, Linked { path }, Parse { location, source }, Select(source), SelectWithUnread { unread, source } }`. `Committed` is a commit's settings file that Git can't give as a regular file, with `worktree::FileError { Git { object, source }, NotRegular { at } }`. `File` is a settings file on disk that can't be read, with `config::ReadError { Io(source), Link { link }, NotFolder { file } }`. `Linked` is a client's settings link in the checkout. `Parse` is text that gives no plugins, with `ParseError { Encoding(source), Json(source), Toml(source) }`. A committed file that isn't UTF-8 is `Encoding`; one on disk is `File`. At the merge base, `Parse` and `NotRegular` refuse nothing: the file counts as enabling nothing there ([the selection rule](#step-2b-plugin-selections-and-the-marketplace)). |
| Checking a selection | `plugin::SelectError { Name { location, source: NameError }, Differ { plugin, present_in, missing_from } }`. `Differ` is the "two client settings differ" refusal of [decision D3](#decisions-before-building): a plugin one client's settings enable and the other's don't, with both files. |
| Reading the manifest | `marketplace::ReadError { Read { path, source }, Parse { path, source }, Manifest { path, source: ManifestError } }`, with `ManifestError { Marketplace { name }, Entry(source: EntryError), Duplicate(source) }` and `EntryError { Name(source), Pin { plugin, source }, Source { plugin, kind }, Dependency { plugin, source } }` |
| Resolving a selection | `plugin::ResolveError { Unknown { plugin, named_in }, UnknownDependency { plugin, dependency } }` |
| Reading a revision's conventions (2c) | `revisions::ReadError { Missing { revision, path }, Read { path, source }, NotUtf8 { path } }`. `Missing` is a revision with no tree at its folder, naming both. `Read` is a folder or `SKILL.md` in the tree that can't be read. `NotUtf8` is a `SKILL.md`, or the name of a convention's folder, that isn't UTF-8. `Conventions::new` itself can't fail. |
| Recording a report | `report::RecordError { Unavailable(source) }` |
| Sending a message | `message::SendError { Conflict { id }, Unavailable(source) }` |
| Reading pending messages, recording a receipt, listing reports | `message::PendingError { Unavailable(source) }`; `message::RecordReceiptError { UnknownMessage { id }, Unavailable(source) }`; `report::ListError { Unavailable(source) }` |
| Fetching a revision (2h) | `revisions::FetchError { Download { plugin, commit, source }, Unpack { plugin, commit, source }, Place { path, source } }` |
| Removing old copies (2h) | `revisions::SweepError { Remove { path, source }, Unavailable(source) }` |
| Listening (2f) | `ipc::ListenError { Locked, PathTooLong(PathTooLong), Bind(source) }`; `Locked` is how a second runtime learns to exit |
| Connecting (2f) | `ipc::ConnectError { Start(source), Timeout, Protocol { ours, theirs } }` |
| Ending a group (2g) | `processes::EndError { Signal { group, source } }`; a group already gone is `Ok(Ended::Gone)`, not an error |
| Opening a Codex session (3) | `session::OpenError { Spawn(source), Handshake(source), Refused { method, message }, Exited { status } }` |
| Answering or reloading (3) | `AnswerError { Closed, Write(source) }`; `ReloadError { Refused { method, message }, Closed }` |

**Panics.** Nothing a client, a file, GitHub or the store sends can panic TJ: each returns an error. Two states are treated as impossible, each with an `expect` saying why:

- A built-in lane's effort that fails its own check, in `Client::default_setting`: `expect("a built-in effort is a lowercase word")`. A built-in model is a `Family`, so it needs no check. A test builds every client's setting for every lane and checks that each family is that client's.
- A child's standard input after TJ asked for a pipe: `expect("stdin was piped")`.

A stored report number below 1 is not one of them: it is an error naming the row (Tommy, 3 Dec 2026). A closed channel isn't either. When the store thread or a reader task has ended, the caller gets `Unavailable` or `None`. The `typify` spike checks that the generated code has no panics on input.

**Crates compared** for the needs steps 2 and 3 add, read from crates.io on 30 Nov 2026. The others are in [dependencies](#24-dependencies). "Commit" is the repository's latest commit, and the number in brackets counts direct dependents.

| Need | Compared | Chosen and why |
| --- | --- | --- |
| Listing, naming and parsing `Client`, `Family` and `Lane` (2a) | `strum` 0.28.0 (22 Feb 2026, commit 25 Oct 2026, 5,278); `derive_more` 2.1.1 (22 Dec 2025, commit 9 May 2026, 3,777), names and parses but doesn't list; `enum-iterator` 2.3.0 (8 Sep 2025, no commit since, 233), lists only; `parse-display` 0.11.0 (4 May 2026, commit 3 Oct 2026, 92), names and parses only | `strum`: maintained, the most dependents, and the only one that both lists and names. Its `VariantArray`, `VariantNames` and `Display` replace the hand-written `ALL` and `name`, so a variant can't be left out of a list, and each `parse` looks a name up in that list. Its `EnumString` isn't used: it adds a public `FromStr` and `TryFrom<&str>` beside `parse`, and on `Family` that path would skip the client check. |
| A ladder keyed by client and lane (2a) | `enum-map` 3.1.0 (21 Jul 2026, commit 18 Sep 2026, 179, `rust-version` 1.95); `fixed-map` 0.9.7 (28 Nov 2026, commit 30 Nov 2026, 4); `strum`'s `EnumTable`, hidden from its documentation and marked unstable by its author | `enum-map`: maintained, the most dependents. An `EnumMap` implements `Hash`, needs no `Ord` on its keys, and has an entry for every key, so lookup can't miss. |
| The `lanes` table layout (2a) | `comfy-table` 8.0.1 (25 Sep 2026, commit 17 Nov 2026, 1,184); `tabled` 0.22.0 (5 Sep 2026, commit 12 Nov 2026, 829); `prettytable-rs` 0.10.0 (27 Dec 2022, no commit since, 542); `tabwriter` 1.4.1 (Jan 2025, commit Sep 2025, 110); `cli-table` 0.6.0 (23 Nov 2026, commit 23 Nov 2026, 97) | `comfy-table`, with default features off so it pulls in no `crossterm`: maintained, the most dependents. Its `NOTHING` style, a padding of two and `trim_fmt` print the same table as before. |
| Escaping control characters in printed errors (2a) | `console` 0.16.6 (10 Sep 2026, commit 20 Nov 2026, 2,437), strips escape sequences only; `anstream` 1.0.0 (11 Feb 2026, commit 20 Nov 2026, 529, already built for `clap`), tried: it strips escape sequences, `DEL` and most C0 controls but printed carriage returns, form feeds and C1 controls such as U+009B; `uniquote` 5.0.0 (2 May 2026, no commit since, 1), quotes one value, wrapping it in quotes and escaping its line breaks, quotes and braces, so a multi-line report would be mangled; `strip-ansi-escapes` 0.2.1 (Jan 2025, no commit since, 367), keeps line feeds only, so it drops tabs; `clean_text` 0.2.1 (first release 16 Nov 2026, 4) | No crate found that is both maintained and complete. The library's `escape` module escapes every character the standard library's `char::is_control` reports, except tabs, line feeds and a carriage return before a line feed, with `char::escape_default`, in `StrExt::for_terminal`, which the binary calls. A CRLF file's excerpt and its tabs are printed as they are; a lone carriage return is escaped. |
| The user's settings folder (2a) | `dirs` 7.0.0 (5 Sep 2026, commit 5 Sep 2026, 11,514); `directories` 6.0.0 (12 Jan 2025, no commit since, 3,295), as `dirs`; `etcetera` 0.11.0 (28 Oct 2025, commit 14 Nov 2026, 265); `xdg` 3.0.0 (4 May 2025, no commit since, 395), Unix only; `home` 0.5.12 (23 Oct 2025, commit 26 Aug 2026 in Cargo's repository, 889), the home folder only, which the standard library's `env::home_dir` already gives | Written by hand in `config`. On Windows `dirs` and `directories` ask the Known Folder API and ignore `APPDATA`, so a scratch profile can't redirect them, which breaks the [rule against testing on real data](../AGENTS.md#verify-a-contribution). On macOS they give `~/Library/Application Support`, unlike the Python `tj`. `etcetera` reads `APPDATA` itself rather than taking it from `main`, accepts a relative one and falls back to the Known Folder API. |
| A lock only one runtime can hold | The standard library's `File::try_lock` (stable since 1.89); `fs4` 1.1.0 (485 dependents, updated Apr 2026); `fd-lock` 4.0.4 (180, Mar 2025); `fs2` 0.4.3 (1,578, no release since 2018) | The standard library. It makes the same system calls the crates wrap (`flock` on Unix, `LockFileEx` on Windows), nothing is written by hand, and it is maintained with the compiler. |
| The terminal's foreground and signals | `nix` 0.32.0 (4,240 dependents, updated 17 Nov 2026); `rustix` 1.1.6 (2,494, 27 Oct 2026) | `nix`. `process-wrap` already depends on it, and its `tcsetpgrp`, `pthread_sigmask`, `killpg` and `tcsetattr` are safe functions. `rustix` has a safe `tcsetpgrp`, but its signal mask is an `unsafe fn`, which TJ's `unsafe_code = "forbid"` rules out (read in both crates' source). |
| A process's start time | `sysinfo`, already a dependency | Kept. It gives start times to the second, enough to tell a reused process ID. |
| A file's identity | `file-id` 0.2.3, already a dependency (25 dependents, part of the `notify` project) | Kept, for the runtime's upgrade check |
| Reading the default branch and a commit's settings files (2b), read 1 Dec 2026 | The `git` command; `gix` 0.91.0 (22 Nov 2026, commit 30 Nov 2026, 549); `git2` 0.21.0 (18 May 2026, commit 30 Nov 2026, 2,094), which builds the libgit2 C library | The `git` command, which `worktree` and `workspace` already run. It reads a repository as your own Git does, and adds no crate. |
| Following plugin dependencies (2b), read 1 Dec 2026 | `petgraph` 0.8.3 (30 Sep 2025, commit 14 Nov 2026, 1,631); `pathfinding` 4.17.0 (30 Nov 2026, commit 30 Nov 2026, 74) | `petgraph`, with only its `graphmap` feature: maintained, with the most dependents. One depth-first walk covers every selected plugin and remembers those visited, so a cycle ends. |
| Codex wire types | The `typify` spike before step 3 | See [step 3](#63-step-3-codex-driver-and-relay) |
| Separating a convention's frontmatter from its text (2c), read 1 Dec 2026 | `gray_matter` 0.3.2 (10 Jul 2025, no commit since, 78); `markdown-frontmatter` 0.5.1 (3 Mar 2026, commit 3 Mar 2026, 6); `frontmatter-gen` 0.0.18 (1 Dec 2026, 3), a site generator's | Written by hand in `revisions`: no crate found that is maintained and does the job. TJ only skips the frontmatter, by the line rule dev-standards' review resolver uses. `gray_matter` hasn't changed in 17 months, and it and `markdown-frontmatter` parse the frontmatter as YAML, refusing text the clients accept. The standard library's `read_dir` reads the one folder level a tree has. |

**Step 2c: conventions**

Decided on 1 Dec 2026 while building [#46](https://github.com/tjentic/tjentic/issues/46), which left the code's structure to the building agent.

| Decision | Answer |
| --- | --- |
| Modules | `domain::standards` holds `Convention` and `Conventions`. The `revisions` adapter starts here, not in 2h, because reading a tree is I/O and `domain` does none; 2h adds downloading, Codex's copies and the sweep to it. `plugin::Revision` comes forward from 2h, because a tree on disk is one revision's. |
| Values | In the values table. `Plugin` stays the marketplace's entry, with its dependencies; step 3 builds a `Revision` from each plugin `marketplace.resolve` gives. |
| Reading | `folder.conventions(&revision)` gives one `Convention` for each `skills/conventions/<name>/SKILL.md` in `<plugin>/<commit>/`, in no order. It reads nothing else: no task, nothing outside `skills/`, and nothing deeper, where Claude finds nothing. An entry without a `SKILL.md`, such as a stray file, isn't a convention, because neither client loads it as a skill. A tree without `skills/conventions/` has none. TJ writes every tree itself in step 2h, from the pinned commit's tarball, so reading checks nothing more. |
| The text | `Conventions`' `Display` is the text put in front of the model. Each convention is its `SKILL.md` after the frontmatter, without the blank lines and spaces around it, between `<convention name="<plugin>:<name>">` and `</convention>`, with a blank line between conventions and none before the first. The tag names the convention as both clients name the skill. The frontmatter goes, because neither client shows it to the model ([tested](https://github.com/tjentic/tjentic/blob/941fbbe17fef67536c28514938815e9cb4c8db79/plans/migration/PLAN.md#what-the-clients-do-tested)) and the review resolver drops it too. No conventions give no text. |
| Ports | None. A caller reads each revision and passes `Conventions` on as data. 2h's `Revisions` port decides whether reading joins fetching behind it. |
| Wiring | No command: nothing puts a tree on disk before 2h, so the cases call the library. `Revision::new`, `Name::parse`, `Pin::parse`, `revisions::Folder` and `Conventions::new` are public because `tests/it` uses them. |
| Errors and panics | `revisions::ReadError`, in the errors table. No panics. |
| Tests | The cases in [step 2c](#step-2c-conventions). The fixtures are checked in with LF line endings on every platform, as a publisher's tarball holds them. |

**Step 2d: reports**

Accepted by Tommy on 3 Dec 2026, after they were written while building [#47](https://github.com/tjentic/tjentic/issues/47). The parts above already decide the module, `Id<Report>`, the port's two operations and their errors; these answer what they leave open. How a report from another project reaches TJentic's tracker stays [open](../plans/migration/PLAN.md#full-control-of-claude-and-codex) until step 3 builds the tool.

| Decision | Answer |
| --- | --- |
| Modules | `domain::report` holds `Failure` and `Report`; `report/ports.rs` holds `Reports`, `RecordError` and `ListError`. No `service.rs`: nothing in 2d is a use case. `sqlite::reports`, private, implements `Reports` for `Store` with its row types. `cli::report`, in the binary, is the command. |
| Values | `report::Failure` is what a report says, before the store numbers it: `at` (`DateTime<Utc>`), `session` (`Option<session::Handle>`), `tj_version` (`String`), `client_version` (`Option<String>`), `command` (`String`) and `output` (`String`). It has no rule, so its fields are public and named, which keeps its four texts from being swapped. A session is optional because a driver can fail before its client gives a thread ID, and the runtime's reports, such as a failing marketplace read, have no session. The client's version is the line the client prints for `--version`, such as `codex-cli 0.172.0`, which names the client, so a report from before a session still says which client ran. Derives `Debug`, `Clone`, `PartialEq`, `Eq` and `Hash`. |
| Entities | `report::Report` is a `Failure` with its `Id<Report>`, read through `report.id()` and `report.failure()`. `Report::restore(id, failure)` returns `Self`. |
| Ports | `report::ports::Reports`, the store as a boundary: `record(&mut self, &Failure) -> Result<Id<Report>, RecordError>` and `list(&mut self) -> Result<Vec<Report>, ListError>`, oldest first. Synchronous, like the rest of 2d; step 2f's store thread makes them `async`. The clock and the build's version reach a `Failure` from whoever records it; nothing records one outside the tests until step 3. |
| Storage | A `reports` table in the baseline `tj/src/sqlite/schema.sql`, whose version becomes 6: `id INTEGER PRIMARY KEY`, `recorded_at`, `host` and `native_id` (both or neither, with `host` checked as in `sessions`), `tj_version`, `client_version`, `command` and `output`. The session is two columns rather than a reference to `sessions`, because a report can come before the session's row. No `AUTOINCREMENT`: nothing deletes a report, so no number is reused until a schema change rebuilds the database, which starts again at 1 and keeps the old reports in its copy. Recording is one `INSERT … RETURNING id` in a write transaction, which rolls back when a damaged row below 0 makes the new number below 1; listing is one query ordered by `id`. A version-5 database is copied to `.v5.bak` and rebuilt, as the [store](#25-store) does for every older one; there is no upgrade migration. `NewReport` writes a row, recording returns its `NumberRow`, and `ReportRow`, which embeds the `NumberRow` and reads its other columns as `Stored` like the store's other rows, reads one back, each converting at the edge. |
| Errors | `RecordError::Unavailable` and `ListError::Unavailable`, as above. A row `tj` can't read back, such as a session that isn't `host:uuid`, a time that isn't RFC 3339 or a number below 1, is `Unavailable` with the store's `ReadError::Invalid` naming the column as its source: only `tj` writes the table, so such a row is damage to the store, not a refusal. |
| Panics | None. Tommy decided on 3 Dec 2026 that a stored report number below 1 is an error naming the row, not a panic. |
| Wiring | `tj-listener report` takes `--state`, opens the store and lists through `Reports`. It prints a block per report, oldest first and a blank line between: `Report <n>`, then `recorded`, `session`, `tj`, `client` and `command` lines, leaving out an absent session or client, then `output:` and the output with each line indented two spaces. Every text goes through `StrExt::for_terminal`, and a labelled line's breaks are escaped too, so no text can start a line that reads as a label or another report. With no reports it prints `No reports.` Showing one report by number waits for the tool in step 3. |
| Crates | None new: `chrono`, `diesel` and `thiserror` are already used |
| Tests | The cases in [step 2d](#step-2d-reports), plus a damaged row, and a row whose number is below 1, each listed as an error, not a panic (integration, real SQLite). The version-5 case builds from a checked-in `tests/it/fixtures/schema-v5.sql`: Python's tables and the listener's baseline at `643270c`, as `schema-v4.sql` does for version 4. |

**Step 2e: messages**

Written on 3 Dec 2026 while building [#48](https://github.com/tjentic/tjentic/issues/48), for Tommy to accept with [PR #238](https://github.com/tjentic/tjentic/pull/238), which merged before he accepted them. The parts above already decide the module, `TypedUuid<Message>`, the port's three operations, their errors and how sending again is detected; these answer what they leave open.

| Decision | Answer |
| --- | --- |
| Modules | `domain::message` holds `Body` and `Message`; `message/ports.rs` holds `Messages`, `SendError`, `PendingError` and `RecordReceiptError`, as `report/ports.rs` does. No `service.rs`: nothing in 2e is a use case. `sqlite::messages`, private, implements `Messages` for `Store` with its row types. The listener's `delivery`, which `message` absorbs, keeps its outbox until the runtime routes review notices as messages: moving it now would change a working path that no case of 2e needs. |
| Values | `message::Body`, in the values table, read with `body.as_str()`. Derives `Debug`, `Clone`, `PartialEq`, `Eq` and `Hash`. |
| Entities | `message::Message` holds `id` (`TypedUuid<Message>`, which the sender assigns), `recipient` (`session::Handle`) and `body` (`Body`), read through getters of those names, and derives no `PartialEq`. `Message::new(id, recipient, body)` returns `Self`. `Message::restore(id, recipient, body)` runs `Body::new` on the stored text. `message.matches(&other)` is true when the two have the same ID, recipient and body, which is what sending again must find. The recipient is a session's `Handle` until step 3 can address a thread, so `Recipient` and `Outcome`, the driver's result of delivering, arrive with `Driver::deliver`. |
| Ports | `message::ports::Messages`, the store as a boundary: `send(&mut self, &Message) -> Result<(), SendError>`; `pending(&mut self, Handle) -> Result<Vec<Message>, PendingError>`, in the order they were first sent; and `record_receipt(&mut self, Handle, TypedUuid<Message>) -> Result<(), RecordReceiptError>`, which changes nothing when recorded again. The design's `receipt` becomes `record_receipt`, and its error `RecordReceiptError`, since a method that writes is named for what it does. Synchronous, like 2d's; step 2f's store thread makes them `async`. |
| Storage | Two tables in the baseline `tj/src/sqlite/schema.sql`, whose version becomes 7. `messages`: `sequence INTEGER PRIMARY KEY`, the order pending messages come back in; `id TEXT NOT NULL UNIQUE`; `host`, checked as in `sessions`, and `native_id`; and `body`. Sending and receipts find a row by its UUIDs' text, so a `CHECK` holds `id` and `native_id` to 36 lowercase characters, which only the hyphenated spelling `tj` writes has: another spelling of one UUID can't sit beside it unfound. Like `reports`, it holds the session's handle, not a reference to `sessions`, so storing a message never waits for the session's row. `receipts`: `message TEXT NOT NULL PRIMARY KEY REFERENCES messages(id)`. A message is for one session, so its receipt is that session's and needs no session column. Sending is one write transaction: an insert that does nothing on a conflicting `id`, then the stored row read back and compared with `matches`. Reading pending messages is one query for the session's messages with no receipt. Recording a receipt is one write transaction: it checks that the message was sent to that session, then inserts, doing nothing if the receipt is already there. Nothing deletes a message or a receipt yet. A version-6 database is copied to `.v6.bak` and rebuilt; there is no upgrade migration. `NewMessage` writes a row and `MessageRow` reads one back as `Stored`, each converting at the edge. |
| Errors | `SendError::Conflict { id }` when the stored message under that ID has another recipient or body. `RecordReceiptError::UnknownMessage { id }` when no message with that ID was sent to that session, including one sent to another session. A stored row `tj` can't read back, such as a blank body or an ID that isn't a UUID, is `Unavailable` with the store's `ReadError::Invalid` naming the column: a pending read fails on it, and so does sending under its ID, since the two can't be compared. |
| Panics | None |
| Full links | `forge::PullRef` and `forge::IssueRef` implement `Display` as their canonical full URL, built from the repository and number whatever spelling was parsed: the shared helper with which TJ names a pull request or issue in its own text. The listener's review notice and `tj review`, which merged while 2e was built, are what name a pull request today. The notice's text moves from the Codex adapter to `delivery::Notice`'s `Display`, which names the pull request through it, and Claude's monitor event names it by the same canonical URL instead of the URL as it was stored. `github::pull::Pull` holds a `PullRef` in place of its repository, number and address, and `ReadError::Request` and `FetchError`'s `List` and `Moved` hold one in place of a number, so `tj review`'s errors and the items it files name the pull request by its URL, with a filed item's summary cut so its title fits Azure Boards' 255 characters after the address; `Named`'s numbers are `NonZeroU32`, and `PullRef::new` builds one from a repository and number. The key that marks a filed item keeps `owner/repo#N`, which no reader sees, so a later review still finds the items already filed. A bare `#14` in an agent's own text is the relay's, in step 3. |
| Wiring | No command and no change to `main`: nothing sends a message outside the tests until step 3, so the cases call the library, as step 2c's did. `Body`, `Message` and its getters, `Messages` and its errors are public because `tests/it` uses them; `Message::restore` and `matches` are `pub(crate)`. |
| Crates | None new: `diesel`, `newtype-uuid` and `thiserror` are already used |
| Tests | The cases in [step 2e](#step-2e-messages): unit tests beside `Body`, `Message::matches`, the references' `Display` and the notice, and integration tests against real SQLite for delivery, sending again, a receipt for another session's message, and a damaged row listed as an error, not a panic. The version-6 case builds from `tests/it/fixtures/schema-v6.sql`, Python's tables and the listener's baseline at `9e5581e`, which replaces step 2d's `schema-v5.sql`: each case checks that the previous version is copied and rebuilt, and versions 1 to 6 take the same path. |

**Step 2h: revisions**

| Decision | Answer |
| --- | --- |
| Modules | `revisions`, which step 2c started, implements `plugin::ports::Revisions`; the `marketplace` adapter gains reading the default branch's commit through the `forge` port; the `loaded` and `copies` tables in `sqlite` |
| Values | `plugin::Revision` comes from step 2c. `plugin::Generation`, a positive number below 10¹⁰, built by `Generation::new(u64)` with `GenerationError::TooLarge`; `generation.folder(&commit)` gives `0000000012-71f9b6e`. |
| Storage | `copies` holds each Codex copy; its `AUTOINCREMENT` row number, which SQLite never reuses, is the generation. `loaded` holds each open session's generation of each plugin: written before the session starts its client, updated at each turn it starts, and deleted when the session ends or the runtime reaps it. A session is open while it has rows. Recording a copy is one insert after the folder is renamed into place. Removing one deletes the folder, then the row; each start of the runtime sweeps folders without a row and rows without a folder. |
| Crates | `reqwest`, `flate2` and `tar`, compared in [dependencies](#24-dependencies). `tempfile`, today a development dependency, becomes a normal one for the staging folder, created in `plugins/tj-staging/` so the rename stays on one file system and a half-written tree is never under `cache/`. Unpacking skips the tarball's symbolic links, so a tree holds only the publisher's own files. |
| Panics | None |

**The merge tool and `tj approve`** ([decision D1](#decisions-before-building))

| Decision | Answer |
| --- | --- |
| Modules | `domain::merge`, with its use cases in `merge/service.rs`; the `forge` port gains reading required checks, merging at a head and deleting a branch; the `github` adapter implements them with `gh`; `cli` gains `approve` |
| Values | `merge::Policy` is `Agents` or `People`, read only from the committed `.tjentic/config.toml`. `merge::Chain` holds stacked pull requests base first, built by `Chain::new(pulls)`, which refuses a cycle or a pull request whose base isn't the one before it: `StackError { Cycle, Broken { pull } }`. A head is a full `forge::Oid`, so a short SHA can't be represented. |
| Entities | `merge::Approval`, with `Id<Approval>` from the store: the pull request, the head you approved, and when. `approval.covers(head)` is true only for that exact head, so a push after approval needs a new one. |
| State | `approval::State` is `Waiting`, `Merged { at }` or `Void { head }`, the last when the head moved |
| Ports | The extended `forge` port, because GitHub is an external boundary; `merge::ports::Approvals` for storage |
| Storage | One table, `approvals`: repository, number, head, approved at, state. Approving several pull requests is one transaction; merging one updates its row after GitHub reports it merged. |
| Review | A review precondition is [still to design](#7-open-questions), with any error it adds |
| Errors | `merge::MergeError { NotGranted, NoRequiredChecks, ChecksPending, ChecksFailed { check }, HeadMoved { expected, current }, NotMergeable { reason }, Forge(source) }`; `merge::ChainError { Stopped { at, source: MergeError } }`, which leaves every later pull request untouched; `merge::DeleteError { NotMerged { pull }, Forge(source) }`, so a branch is deleted only after its pull request shows merged; `approve::ApproveError { NotOpen { pull }, NotFound { pull }, Unavailable(source) }` |
| Panics | None |
| Tests | Integration against a fake `gh`, a script on `PATH` that records each call and answers from fixtures; then native against a disposable repository. The cases are in [step 3](#63-step-3-codex-driver-and-relay). |

**Item ownership, steps 3 to 9** ([item ownership design](item-ownership/design.md)). What that design decided. Each step's building agent completes the rest before it writes code.

| Item | Answer |
| --- | --- |
| Crates | One package, `tj`, unchanged. Step 8's process control (a subreaper on Linux, a job on Windows) is compared in step 8's design. |
| Modules | A new `domain::ownership` owns the rules: what a session owns, what each gate admits, and separate items. It sits beside `domain::owner`, whose `Owner` is a session's identity, and apart from `domain::item`, which creates tracker items. The store adapter stays in `sqlite`. The drivers apply confinement in their own adapters, `codex` and `claude`. |
| Visibility | `domain::ownership` exports its types and errors. The store's queries stay `pub(crate)` in `sqlite`. |
| Wiring | The session command builds the store and passes it to the driver. Nothing reads ownership from the environment. |
| Names | `Ownership`, a session's one item, live or closed; spent, when it has bound an item and owns none now; or none; `Relation`, `create_item`'s `this-tab` or `separate`; `Confinement`, a subagent's worktree, writable roots and withheld commands; `SeparateItem`, an item a tab filed as separate work; `Note`, a tab message's one line; the tool `message_tab` |
| Values | `Relation` is a closed enum. The worktree is the domain's existing `session::ClaimPath`, whose invariants the store already checks; the `worktree` adapter's `Worktree` stays at the edge. `ownership::Note` holds one line of 1 to 200 characters; `Note::new` returns `NoteError { Blank, Lines, Long }`, and the note becomes step 2e's `message::Body` with the sender's item. |
| Entities | The workflow item's ID stays text until step 8, since the two programs spell it differently: Python writes a hyphenated `uuid4`, and Rust's `Store::bind` lets the store write 32 hex characters. From step 8 it is `TypedUuid<WorkflowItem>`, hyphenated. `SeparateItem` has `Id<SeparateItem>` from the store, with its tracker reference, worktree, filing session and time. |
| Aggregates | The workflow item is the root. Its transfers and waits are held by ID, as today. |
| State | Each session binds once in its life. An item's owner goes from none to a session by a binding call, follows the tab to a new main thread that has never bound another item and holds no filing of it ([ownership](item-ownership/design.md#21-ownership)), and goes back to none only by release, after which another session may bind it, or, for an item a handoff offered, when its latest offer is cancelled with none accepted. A session that has bound an item and owns none now, because its binding moved to another thread or a person released its item, is spent: each gate refuses it as `Closed`, and `create_item` with `"this-tab"` is refused before it files anything. A `/resume` that brings its item back ends that. Closeout closes the item and keeps its owner, so the session still counts it ([O18](item-ownership/design.md#3-decisions)). Each transition is a method returning a result. |
| Behaviour | `Ownership` has one method per gate in [the gates](item-ownership/design.md#24-a-tabs-gates), `create`, `watch`, `merge` and `delegate`, each returning its own result, and `follow` for a new main thread. There are no free functions. |
| Events | Binding returns the new ownership. The tool handler passes it to the Codex driver, which resumes the thread with the new developer instructions ([compaction in place](item-ownership/design.md#23-compaction-in-place)). Release raises nothing a module reacts to, beyond the store's `pr_owner_changed` trigger. |
| Ports | `ownership::ports::Bindings`, the store as a boundary, since the core gives each area one port: bind, follow, release, clearing a reference, finding an item's owner, and the separate items, each with its own error. `follow` re-addresses the item's pending messages and re-points its pull-request waits, restoring the state the store's `pr_owner_changed` trigger sets to `rebind`, in one transaction. 2e's `Messages` port lacks those writes, so `Bindings` owns them. `sqlite` implements it. The gates need a pull request's closing references and head branch, which the `forge` port gains, and each worktree's checked-out branch, through a new `ownership::ports::Worktrees` that the `worktree` adapter implements. `Bindings` also reads open offers, and gives a tab's new main thread its separate filings on every Codex `/new`, `/fork` and `/resume`, whether or not the binding moves, except a filing of the item that thread owns, and the thread it left keeps them. The binding doesn't follow to a thread that holds a filing of it. No port exists only for a mock. |
| Wire and row types | `create_item`'s `item` argument converts to `Relation` at the tool edge. `watch_pull_request`'s `item` converts at the tool edge to a `WaitTarget`: `ThisItem` when it is left out, names the waited issue in any spelling, or names ITEM; `NewItem(name)` from a tab that owns nothing; anything else is refused. Rows stay in `sqlite`. |
| Storage | Diesel and SQLite, as selected. The one-item check runs in the binding's transaction. From step 8 the Python routes are gone, so the check holds for every caller. SQLite runs one writer at a time, so it needs no index, and a unique index would reject a session the Python routes left with two live items. Separate items get a table with the filing session and time, and a table of the threads that hold each filing, since a tab's new main thread gets its filings and the old one keeps them, and untracked items' tracker references get a table beside `items` ([ownership](item-ownership/design.md#21-ownership)). The schema change is a new baseline version. |
| Error enums | Each `Bindings` operation has its own error in `domain::ownership`: `BindError` with `AlreadyOwns { item }`, `FollowError`, `OwnerError`, `FileError` for filing a separate item and `SeparateError` for listing them; `sqlite`'s own `BindError` converts into the domain one at the adapter. `domain::session::BindError`, about launches, is unchanged. Each other gate in [the gates](item-ownership/design.md#24-a-tabs-gates) has its own error in `domain::ownership`. `WaitRefusal` and `MergeRefusal` each hold `Reasons<R>`, a non-empty list of that gate's own reason enum, one per matching row, so one refusal carries every route. `Reasons<R>` lives in `domain::ownership`. The reason enums are `WaitReason` and `MergeReason`, covering another tab's item (`OwnedElsewhere`), an item an open offer holds (`Offered`), an item this tab filed as separate (`FiledHere`), another tab's separate item (`FiledElsewhere`), each while no tab owns it and no offer holds it, another item's worktree (`BuiltElsewhere`), an issue besides ITEM's (`OtherIssue`), issues of several items (`SeveralItems`), an issue with a live item row no tab owns or offers (`Unowned`), another worktree's row (`OtherWorktree`), a tab whose item has closed (`Closed`) and, for the wait, a name other than ITEM's, or than either item of a session the Python routes gave two (`NotThisItem`), and an existing item's name from a tab that owns nothing (`ExistingItem`), each with the item. `CreateItemError` covers a second `"this-tab"`. Each names the item and the route to take. Reading open offers has `OffersError`, and the `Worktrees` port `ListWorktreesError`. An acceptance gets `domain::ownership::AcceptOfferError::BoundElsewhere { owner }` in step 8, apart from `domain::wait::AcceptError`. This step builds the store's release and clearing of a reference, with `ReleaseError` and `ClearReferenceError`, which its cases call directly; the command a person runs waits for how `tj approve` knows its caller is a person (O7). `message_tab` has `MessageTabError { Ambiguous { matches }, NoOwner { item }, CantReceive { tab, item }, OwnItem, Lookup(OwnerError), Note(NoteError), Send(SendError) }`, with the port's `OwnerError` and 2e's `SendError` as sources. |
| Panics | None: every refusal is a result |
| Crates compared | No general-purpose need until step 8: the sandbox and permission options are the clients' own, and the store is the existing Diesel adapter |
| Tests | As in the cases of steps 3 to 9: store cases against real SQLite in `tests/it`, gates as unit tests beside `ownership`, and the rest native |
| Toolchain | Unchanged, with no `unsafe` |

**Tests and toolchain**

| Decision | Answer |
| --- | --- |
| Tests | Each case in [the build order](#6-build-order) names its tier. Real files, real SQLite and real processes (a dummy `python -c "import time; time.sleep(600)"`, never a model) wherever a case touches them; in-memory fakes only for `Feed` in step 4a and for `gh` in the merge tool's tests. |
| Toolchain | No change to the edition, the pinned 1.95 toolchain or the CI gate. Step 2f adds `tokio` without `rt-multi-thread`. Nothing needs `unsafe`, so `unsafe_code = "forbid"` stays. The native rig adds `tmux` for the terminal cases. |

---

## 3. The drivers

### 3.1 One driver port

Both drivers implement `Driver`. The session loop never asks which client it has.

| Operation | Codex (app-server) | Claude, headless (stream-json) | Claude's own screen |
| --- | --- | --- | --- |
| Start | `codex app-server --listen unix://…`, then `codex --remote` through the relay ✔ | `claude -p --input-format stream-json --output-format stream-json --verbose --permission-prompt-tool stdio`, then `initialize` ✔ | `claude` with launch flags |
| Standards | `developerInstructions` on `thread/start`, `thread/resume` and `thread/fork`, which Codex rebuilds after every compaction ✔ ([standards in a thread](#32-codex-driver)) | `initialize.appendSystemPrompt`, launched with `--system-prompt-snapshot off` so a resume gets the current text ✔ | `--append-system-prompt`, launched with `--system-prompt-snapshot off` ✔ |
| Later standards | Between turns, every connection unsubscribes and TJ resumes the thread with the new text ✔; the next turn also carries it once as `additionalContext` ✔ | Between turns, the driver resumes the session in a new process with the new text, because a compaction drops a context block but keeps the system prompt ✔ | No control point |
| Plugins | TJ's runtime writes each pinned tree into Codex's plugin cache under TJ's own marketplace name, `tj`, and each thread's `config` enables `<plugin>@tj` and disables every other copy ✔ ([Codex plugins](#32-codex-driver)) | `--plugin-dir` on each pinned revision's own folder ✔ | `--plugin-dir` |
| Reload | The runtime writes a new folder beside the old one; a running thread lists it at its next turn ✔ | The same resume in a new process, with the new revisions' folders. `reload_plugins` works ✔ but can't change the system prompt. | No control point ✔ |
| TJ's tools | `dynamicTools`, kept across a resume ✔; calls arrive as `item/tool/call` ✔ | An SDK MCP server: `sdkMcpServers`, calls as `mcp_message` ✔ | `--mcp-config` naming `tj mcp` |
| Lane of a subagent | `thread/start` with the lane's model, and `turn/start` or `thread/settings/update` with its effort ✔ | `--model` and `--effort` on the subagent's own process, or `set_model` and `apply_flag_settings` ✔ | Through TJ's delegate tools only |
| Interrupt | `turn/interrupt` | `interrupt` ✔ | — |
| Notices | `thread/inject_items` ✔ | The next user message | The `tj watch` monitor, until TJ's view replaces the screen |
| Errors | JSON-RPC errors, `error` notifications, exit status, and the `report` tool | Control errors, `result` errors, exit status, and `report` | Exit status and `report` |

### 3.2 Codex driver

**Starting.** `tj codex` records the launch, as it does today, then starts `codex app-server --listen unix://<path>` in its own process group.

- From step 5 it disables native subagents with `--disable multi_agent --disable multi_agent_v2`. Turning off only the first leaves the v2 tools on ✔. Until then they stay on, as Claude's do until step 7 ([O11](item-ownership/design.md#3-decisions), Tommy, 4 Dec 2026).
- The driver connects first and sends `initialize` with `experimentalApi: true`, which `thread/settings/update` needs ✔.
- Then it starts Codex's own terminal in the same tab as `codex --remote unix://<relay path>`.

**The relay.** Codex's terminal speaks JSON-RPC over a WebSocket on the socket's `/rpc` path ✔. The relay accepts that connection, opens its own to the app-server and forwards every message both ways, with these exceptions:

- It adds TJ's tools, the selected standards (`developerInstructions`) and the repository's plugins (`config`) to the terminal's `thread/start` ✔. It keeps the terminal's own `codex_tui` tools rather than replacing them ✔.
- It passes the terminal's collaboration mode through, but on a subagent's thread it replaces the mode's model and effort with the lane's ([collaboration modes](#32-codex-driver)).
- It answers calls to TJ's tools itself and does not forward them. Codex sends a dynamic tool call to every subscribed connection and takes the first answer ✔, so forwarding would make TJ and the terminal race.
- It handles the terminal's `thread/resume` and `thread/fork`, which the terminal sends from its `/resume` and `/fork` commands, from `codex resume`, and from a `tj open` view:

| The terminal sends | The relay |
| --- | --- |
| `thread/resume` of a thread TJ gave its tools | Adds the repository's plugins as `config`, since a thread's `config` isn't kept across a resume ✔, and the current standards as `developerInstructions`. If the thread's recorded revision is behind, the next `turn/start` also carries them ([standards in a thread](#32-codex-driver)). If the thread is the terminal's new main thread, the store records that. |
| `thread/resume` of a thread TJ never gave its tools, such as one from before cutover or from plain `codex` | Answers the terminal with an error saying to run `tj codex resume <id>`, which starts a session on the `tj mcp` route, and forwards nothing. A thread without TJ's tools couldn't delegate, report or stop a process, and from step 5 Codex's own subagents are off ([O11](item-ownership/design.md#3-decisions)). |
| `thread/fork` | Adds `config` and `developerInstructions`, as for a resume. A fork keeps the source thread's dynamic tools, so the store records the new thread with the source's tool set. Its history starts with the source's text, so its first turn carries the current one. |

The terminal also starts a hidden title thread ✔. The relay recognises the main thread by `threadSource: "user"`, a field Codex describes as an analytics label, so a test guards it ([Codex driver step](#63-step-3-codex-driver-and-relay)).

**Resuming.** A thread keeps the tools and developer instructions it started with ✔. A second app-server resumed a thread TJ had started, and the model's next request still carried both. The tool call reached the client that resumed it.

**Standards in a thread.** Codex offers four places for text in front of the model, each checked on 30 Nov 2026 with a stand-in model:

| Where the text goes | On a resume or fork | After a compaction | Changing it on a loaded thread |
| --- | --- | --- | --- |
| **`developerInstructions` on `thread/start`, `thread/resume` and `thread/fork` (chosen)** | New text isn't added to the history ✔, but it becomes the thread's text: the first request after the next compaction carried it and not the old one, after a resume in a new app-server and after a fork ✔ | Rebuilt from the thread's current text, after `thread/compact/start` and after automatic compactions ✔ | Every connection unsubscribes, then `thread/resume` with the new text: after the next compaction only the new text was left ✔. A resume while another connection stayed subscribed changed nothing ✔. |
| **`additionalContext` on `turn/start`, under the key `tj-conventions` (chosen, for a change)** | — | Gone once a later turn has run: sent 5 turns before a compaction, it wasn't in the next request ✔ | Send it with the next turn. It reached that turn's first request as `<tj-conventions>…</tj-conventions>` ✔, and sending it again adds a second copy ✔. |
| A developer message through `thread/inject_items` | Kept as history ✔ | Dropped ✔ | Add another |
| The collaboration mode's `developer_instructions` | Kept ✔ | Rebuilt ✔ | Replaces Codex's own text for the mode: with TJ's text, plan mode lost Codex's plan instructions ✔. Codex doesn't publish that text (`collaborationMode/list` leaves it out), and the plan text it sent differed from the template in its source at `rust-v0.172.0` by a whole section ✔, so TJ can't add to it. |

So TJ's conventions are each thread's developer instructions, and nothing else carries them for long:

- **Start, resume and fork.** TJ passes the current text as `developerInstructions` on every `thread/start`, `thread/resume` and `thread/fork`, its own and the terminal's. The store records which revision each thread's instructions hold, and whether its history shows that revision.
- **When the history is behind,** after a resume or fork of a thread whose recorded revision is older, the next `turn/start` the driver sends or the relay forwards also carries the text as `additionalContext`. Before the next compaction the model sees the newer text after the older; the compaction leaves only the new one ✔.
- **When a pin moves,** each session waits until a thread's turn ends, then unsubscribes every connection it holds to that thread, the driver's and the relay's for each attached terminal, resumes it with the new text and the repository's plugins, and subscribes the relay's connections again. The relay keeps the terminal's own connection open throughout, so the terminal sees none of it; with a second connection standing in for the terminal, its turns after the switch ran as before ✔. The next turn carries `additionalContext`, as above.
- **A compaction** needs nothing: Codex rebuilds the thread's instructions ✔. Codex reports one as an `item/completed` whose item type is `contextCompaction` ✔.

A notice, which needs no second delivery, goes in with `thread/inject_items`.

**Collaboration modes.** When you switch between default and plan mode, Codex's terminal sends a collaboration mode whose `developer_instructions` is `null`, meaning Codex's own text for that mode, with `reasoning_effort` `medium` for plan and `null` for default (third review). The relay forwards `developer_instructions` unchanged, so Codex's mode text applies, and TJ never sets it. On a subagent's thread, opened with `tj open`, it replaces the mode's `model` and `reasoning_effort`, and `turn/start`'s own `model` and `effort`, with the lane's, because a mode set without an effort left the next request with none ✔. Your main thread keeps the terminal's choice, as in plain Codex. In plan mode with `null` text and the lane's effort, the request carried Codex's plan text, TJ's conventions and the lane's effort, also after a compaction ✔.

`thread/resume` itself takes no tools, so some threads need TJ's tools another way. Examples are a session from before cutover and one from an older `tj`. For those, the session starts its app-server with an MCP server entry naming `tj mcp`, as today's launcher does.

TJ's store records which tool set it gave each thread, so it knows which case applies. A session uses one route for all its threads, decided when it starts: if its main thread needs `tj mcp`, its subagents get TJ's tools that way too, so no thread sees a tool twice.

**Typing.** `codex app-server generate-json-schema --experimental` prints the pinned version's protocol: 189 client methods for 0.172.0 ✔. `typify` turns it into `src/codex/protocol.rs`, which is committed so you can read it and see what changed on each upgrade. The generated file is exempt from the documentation and pedantic lints.

Only the `codex` adapter sees these types; it converts them into domain values at the edge.

**Plugins.** Codex's `plugin/install` is global: it writes `[plugins."<plugin>@<marketplace>"] enabled = true` into `$CODEX_HOME/config.toml` and copies the plugin to `$CODEX_HOME/plugins/cache/<marketplace>/<plugin>/<version>/` ✔. Every Codex on your machine reads that file, so one repository's plugin would load in every other repository and in plain `codex`, and two sessions installing at once would both write it. So TJ doesn't use it.

| Mechanism | One repository's plugins only | Writes Codex's `config.toml` | Sessions at once | Relies on |
| --- | --- | --- | --- | --- |
| `plugin/install`, then `disabledPluginIds` on every thread for every plugin the repository doesn't select | Only while TJ lists every other installed plugin as disabled on every thread, and never in plain `codex` | Yes ✔ | Each session installs into the one file | A documented app-server method |
| **The runtime writes each pinned tree into Codex's plugin cache under TJ's own marketplace name, and each thread's `config` enables those plugins and disables every other (chosen)** | By construction: a thread sees only what TJ enabled for it ✔ | No ✔ | One writer, the runtime, which runs once per machine ([its lifecycle](#starting-and-stopping-the-runtime)) | Codex's plugin cache layout and folder order, which Codex doesn't document. Native CI checks both on every Codex upgrade. |
| A `CODEX_HOME` per session | Yes | Only TJ's copy | No sharing | Loses your sign-in, history and `codex resume` list across sessions |

What the chosen mechanism rests on, each checked on 30 Nov 2026:

- `thread/start` with `config: {"plugins": {"p@m": {"enabled": true}}}` loaded a plugin whose folder was written by hand, with no entry in `config.toml` ✔. A thread without it in the same app-server didn't see the plugin ✔.
- The same setting on the app-server's command line (`-c 'plugins."p@m".enabled=true'`) loaded nothing ✔, so the setting goes on each thread.
- A thread's `config` isn't kept across a resume in a new app-server: resumed without it, the plugin dropped out of the next request's skill list; resumed with it, the plugin came back at the folder's current content ✔. So TJ passes it on every `thread/start`, `thread/resume` and `thread/fork`, the driver's and the terminal's alike.
- Of several folders under one plugin, Codex loads one. A folder named `local` wins over every other name ✔. Otherwise the name that sorts last wins, with version-like names compared as versions (`1.10.0` after `1.2.0`), and the `version` in `plugin.json` plays no part ✔.
- A repository whose `.codex/config.toml` names the Git marketplace and enables a plugin, as [decision D3](#decisions-before-building) decided, makes Codex clone the marketplace and install its own copy in the background, as `plugins/cache/<marketplace>/<plugin>/local/` ✔. In an app-server that started a thread there and ran a turn, the copy was there for a thread started 8 seconds later, and `config.toml` was unchanged ✔. `codex exec` installed it too, while a bare app-server that ran no turn hadn't after 12 seconds (third review). That `local` copy beat a folder TJ wrote beside it ✔. TJ's threads turn it off whether it exists or not, so nothing in the design depends on when Codex installs it.
- So TJ writes its trees under a marketplace name of its own, `plugins/cache/tj/<plugin>/<generation>/`, which no Codex installer uses. Each thread's `config` enables `<plugin>@tj` for the repository's selection and disables every plugin your or the repository's Codex settings enable. A thread's `config` overrides the repository's settings: with both copies on disk, it saw only TJ's ✔. The skill keeps its name, `<plugin>:<skill>`, either way ✔.
- `<generation>` is a 10-digit number the store counts up for each new tree, then the short commit, such as `0000000012-71f9b6e`, so the newest sorts last both as text and as a version ✔. Each tree is written in `plugins/tj-staging/`, outside the cache, and renamed into place whole; a folder is never changed after that. Staging inside `<plugin>/` would be unsafe: a lone staging folder there was loaded (third review), while one in `plugins/tj-staging/` or under a name the thread doesn't enable wasn't ✔.
- `disabledPluginIds` works too: on `turn/start` or `thread/settings/update` it hid a plugin, including one a repository's settings enable, from that thread alone ✔. TJ uses the thread's `config` instead, because it also enables TJ's copies.

Plain `codex` started outside a repository that selects plugins lists none of TJ's ✔. Started inside one that selects them in `.codex/config.toml`, it lists that repository's plugins from its own `local` copy, which follows the marketplace only when Codex next syncs it.

**Live updates.** Codex picks up a new folder by itself: a running thread listed the newer folder's skill at its next turn, with no forced reload, while the earlier listing stayed in its history ✔. So TJ doesn't decide when a thread switches; it only makes sure no folder a thread may still use disappears:

1. The runtime writes the new revision as the newest generation beside the old one.
2. A session records in the store's `loaded` table which generation of each plugin it uses: before it starts its client, the newest one, so the runtime can't delete a folder between the session choosing it and Codex loading it; then, at each `turn/start` it sends or relays, the newest one present. A turn already running keeps its row, and its folder, until its next turn starts.
3. Between turns, the session brings each thread's conventions current ([standards in a thread](#32-codex-driver)).
4. The runtime deletes a folder once no `loaded` row names it. A session is open while it has rows. A session that ends deletes its rows, and when the runtime reaps a killed session's process groups it deletes that session's rows too, so a folder can't leak. A model that later follows a path from an old listing in its history finds it gone, with the newer listing in front of it.

Running `plugin/install` again also refreshed an installed plugin ✔, and `plugin/reconcile` returned `changedPlugins: []` in every test ✔; TJ uses neither.

Codex sends the model only each skill's name, description and path; the model reads a skill's body when it uses it ✔. That is why convention text goes in the thread's developer instructions rather than relying on skills.

**Messages.** The driver delivers a message with `turn/start` when the thread is idle and `turn/steer` while a turn runs. A notice that must not start a turn goes in with `thread/inject_items`, which the model sees before the next user message ✔.

**Errors.** A JSON-RPC error, an `error` notification, a failed conversion or an unexpected exit becomes a `Report` naming the method, the pinned version and the installed version.

### 3.3 Claude driver

Anthropic publishes no Rust SDK, so TJ speaks Claude's stream-json control protocol itself. Its types follow `@anthropic-ai/claude-agent-sdk@0.3.332`, the TypeScript SDK built for Claude Code 2.1.332, which defines 41 control request subtypes ✔. Native CI against the real client catches drift.

**Headless.** The driver starts `claude -p` in stream-json mode with:

- `--permission-prompt-tool stdio`;
- `--plugin-dir` for each selected plugin;
- `--disallowedTools Agent Workflow SendFeedback`.

Then it sends `initialize`:

- `appendSystemPrompt` carries the standards and TJ's instructions. It replaces any `--append-system-prompt` flag rather than adding to it, so the driver uses one or the other ✔.
- `sdkMcpServers` declares TJ's tools. Claude asks for each call with a `can_use_tool` control request, then sends the MCP call as `mcp_message`, and TJ's answer reaches the model as a tool result ✔. The tools are deferred: the model finds them by name and loads them on first use ✔.

**Standards on resume.** Claude records a conversation's system prompt at its first request and, by default, sends that record on every later request and every resume, even when a later launch passes different text ✔. `claude --help` documents this as `--system-prompt-snapshot`, on by default. So TJ starts every Claude process it launches, headless and screen, first launch and resume, with `--system-prompt-snapshot off`:

| Launch of one conversation | The model saw |
| --- | --- |
| First, text A, snapshot on (the default) | A |
| Resume, text B, snapshot on | A again ✔ |
| Resume, text C, snapshot off | C, and no A ✔ |
| Resume, text D, snapshot on again | A: the first record stays and comes back ✔ |
| A conversation started with snapshot off: resumed with E and snapshot on, then with F and snapshot on, then with G and snapshot off | E, E, then G ✔ |

The first three rows held for the `--append-system-prompt` flag, for `initialize.appendSystemPrompt` and for Claude's own screen ✔; the last two were run with `initialize.appendSystemPrompt`. With snapshot off, the system prompt was the same on two requests within one run ✔, so a run's prompt cache still works; it changes only at a launch whose text changed, which is the point. Every launch must pass it: one launch with the default brings the old record back.

**Standards after a compaction.** Claude's `/compact` kept the system prompt and summarised the messages: a context block sent in an earlier user message was gone from the next request, while the system prompt was still there ✔. Step 6 checks an automatic compaction the same way. Claude reports a compaction as a `system` message of subtype `compact_boundary` ✔. So TJ puts conventions only in the system prompt, and changes them by starting a new process.

**Spawning paths.** The headless tool list includes `Task` (the Agent tool), `Workflow` and `Skill` ✔. `Agent` and `Workflow` can start work on another model, so both are disallowed.

A skill can also run in a subagent of its own. The [headless Claude step](#66-step-6-claude-driver-headless) checks whether TJ can set that subagent's lane; if it can't, the plan records the gap.

**Live updates.** When a pin moves, the driver waits for the current turn to end, ends the headless process and starts a new one with `--resume <session>`, the new revisions' `--plugin-dir` folders and the new conventions in `appendSystemPrompt`. It ends the process like this:

1. It waits for the turn's `result`. Signalling mid-turn loses the reply, while closing standard input mid-turn lets the turn finish (third review).
2. It closes standard input. Claude exits then, unless one of its background shells is running: with one, it was still running 10 seconds later ✔.
3. After 2 seconds it sends `SIGTERM` to the process group. Claude's background shells each run in a session of their own, so the signal misses them, but Claude ends them itself on `SIGTERM` and exited within 0.2 seconds ✔. On `SIGKILL` it can't, and its shells survived ✔, so TJ never starts with `SIGKILL` ([ending a session](#the-terminal-process-groups-and-ending-a-session)).

So a reload stops Claude's background shells, and the resumed conversation is told they stopped (third review). Work that must outlive a reload runs through TJ's process tool, whose processes belong to the `tj` session process rather than to Claude. With `--system-prompt-snapshot off`, the next request carried the new text and none of the old, also after a later `/compact` ✔. Each revision has its own folder, which is never changed, so nothing races a busy session. Old folders go once no session's `loaded` row names them, as for Codex.

`reload_plugins` would reload skills without a restart: its reply lists the loaded plugins with an `error_count`, and the next request carried the changed skill description and the new skill ✔. But it can't change the system prompt, and Claude can't unload a plugin directory, so a second revision would load beside the first ✔. TJ doesn't use it.

**Lanes.** Native subagents could be put on a lane: with an `ask` rule for `Agent`, Claude sends `can_use_tool` and accepts an `updatedInput` that changes the subagent's `model` and `effort` ✔.

But stream-json has no way to message a running native subagent ✔. A user message carrying its `agent_id` still went to the main conversation.

Your requirement to message a subagent directly therefore needs TJ-driven subagents. Each is a headless `claude -p` of its own, started on its lane, and the Claude driver delegates the same way as Codex ([lanes and delegation](#35-lanes-and-delegation)).

**Errors.** `SendFeedback` is not offered to an API-key profile ✔. The driver still disallows it for subscription profiles, and offers `report` instead.

**Claude's own screen.** Until TJ's view takes over ([how Claude is shown](#42-how-claudes-conversation-is-shown)), `tj claude` starts the interactive `claude` with:

- `--plugin-dir` and `--append-system-prompt`, with `--system-prompt-snapshot off`, so resuming the conversation later gets the standards of that launch ✔;
- `--mcp-config` naming `tj mcp`;
- `--disallowedTools Agent Workflow SendFeedback`;
- permission rules that allow TJ's tools.

Three things were checked and found missing in the interactive terminal:

| Missing | Checked |
| --- | --- |
| Live reload | Edited skills were still the old ones about 50 seconds later. Only `/reload-plugins`, typed by a person, loaded them ✔. |
| Permission routing | `--permission-prompt-tool` is ignored without `-p` ✔. |
| Pushing a message in | The hidden `--channels` flag reported "Channels are not currently available" ✔. |

So nothing can push into a running Claude screen through an interface TJ owns. TJ's existing `tj watch` monitor already delivers pull-request notices into it ([PR #5](https://github.com/tjentic/tjentic/pull/5)). It is an adapter inside the client, which the plan wants to leave behind.

Decided ([D4](#decisions-before-building), Tommy, 30 Nov 2026): TJ's pull-request watcher may notify a session through the client's own monitor feature, for notices only, until TJ's driver delivers them. It stays only while Claude's own screen does. It carries notices only: pull-request events, and a subagent finishing. From 4 Dec 2026 it also carries one-line messages from other tabs ([O13](item-ownership/design.md#3-decisions)). Changed convention text does not reach a running Claude screen. The plan records both the monitor and that gap, and both go in [step 9](#69-step-9-tjs-own-view-for-your-main-claude-conversation), when TJ's view replaces the screen.

### 3.4 Live updates and pins

A publisher's merge reaches every open session that has a control point, without a restart and without a person. The marketplace's pin, not the publisher's branch, decides what a session loads, so a running session and a fresh clone agree.

**Agreed 29 Nov 2026 by Tommy:** there is one marketplace, and no project holds a pin. One publisher merge means one pin pull request, in the marketplace, and TJ watches that one repository. It never needs to know which projects exist, so every project and every worktree gets the update.

```mermaid
sequenceDiagram
    participant P as Publisher on GitHub
    participant M as tjentic/marketplace on GitHub
    participant R as tj runtime
    participant S as Session process
    participant C as Claude or Codex
    R->>M: GET commits/main, If-None-Match (every 5 s)
    M-->>R: 304 unchanged, free
    Note over P: a pull request merges
    P->>M: one pin pull request (TJ, from step 4; today by hand)
    M->>M: required checks pass, then it merges
    R->>M: GET commits/main, If-None-Match
    M-->>R: 200 with the new pins
    R->>R: download and unpack each changed revision
    R->>S: plugin p is now at B
    S->>C: Codex: between turns, resume each thread with the new instructions
    S->>C: Claude: between turns, resume in a new process with the new folders and text
    C-->>S: the next turn sees B
```

| Part | Design |
| --- | --- |
| The marketplace | `tjentic/marketplace` is named `tjentic` in both the Claude and Codex manifests, so every plugin is `<plugin>@tjentic`, such as `rust@tjentic`. It holds the one list of every plugin: its source, its dependencies, the file-match selection rules that move from plugin-template's `catalog.toml`, and the pinned commit of each. It provides both manifests from that list. A separate build creates it; this page states what TJ does with it. |
| Projects name plugins | A project names plugins and nothing else: committed in the clients' own settings files, as [decision D3](#decisions-before-building) decided, or personally in `.git/tjentic/config.toml`. No layer holds a pin, so every project uses the versions the marketplace pins. |
| Names are checked | At launch and at each reload, TJ checks that every plugin a project names, and each plugin's dependencies, exists in the marketplace. If one doesn't, the launch or reload fails with an error naming the plugin and the file that named it, and nothing is skipped silently. |
| Port | `plugin::ports::Feed`, one trait for "the followed branch moved". The runtime builds one for the marketplace's default branch, so it polls one repository whatever the number of sessions or projects. |
| First adapter | `github::Feed` sends `GET /repos/tjentic/marketplace/commits/{branch}` with the last `ETag` in `If-None-Match`. Three 304 answers left `x-ratelimit-remaining` unchanged (checked 29 Nov 2026). The token comes from `gh auth token`, so it is yours. |
| Back-off | A 401 reads the token again. A 403 or 429 waits for `retry-after` or `x-ratelimit-reset`. A network failure keeps the last known state, retries with back-off and records one `Report`, not one per poll. |
| Later adapter | A hosted webhook relay implements the same `Feed`. Nothing else changes. |
| One pin pull request | Each publisher merge gets one pull request in the marketplace that moves that plugin's pin. TJ commits the new `sha` through GitHub's API, opens the pull request with your `gh` so the checks run, and never touches a local checkout. It learns of a publisher's merge through one more `Feed`, built for each publisher's default branch that the marketplace lists. An open pin pull request for the same merge, from a person or from Renovate, is reused, not duplicated. |
| Merging | Once TJ merges, it merges the exact head only when both hold: the marketplace's committed `.tjentic/config.toml` sets `merge = "agents"`, and its ruleset requires at least one check that has passed. Otherwise it leaves the pull request open and `tj status` shows it. A repository with no required checks is never merged automatically. The marketplace's file is added in [step 4](#64-step-4-live-updates-and-pins), not before. |
| Today: Renovate | **Renovate moves the pins until TJ does** ([decision D7](#decisions-before-building), installed 30 Nov 2026). The organisation preset in [tjentic/renovate-config](https://github.com/tjentic/renovate-config) moves every tjentic publisher's pin in both manifests in one pull request on Renovate's next run, about every four hours, and GitHub's auto-merge merges it once the required checks pass ([marketplace#9](https://github.com/tjentic/marketplace/pull/9)). Before that, pins moved only when someone deleted both manifests and ran `marketplace generate` by hand ([marketplace#6](https://github.com/tjentic/marketplace/pull/6)). What remains is speed: hours, not TJ's 10 seconds. |
| Fallback | Renovate, once TJ opens pin pull requests: it makes the same pull request when no TJ is running. |
| Reload | When the marketplace's default branch moves, the runtime reads its pins, downloads each changed plugin's revision and tells every running session, in every project, whose plugins changed. |
| What a session loads | Each plugin its project selects, at the commit the marketplace pins on its default branch, whatever branch or worktree the session is in ([loading ahead of the pin](#7-open-questions)). The project's selection is read from its own default branch, plus what the checked-out branch adds ([the selection rule](#step-2b-plugin-selections-and-the-marketplace)). |
| Where selections live | **Agreed 29 Nov 2026 by Tommy.** A plugin loads only in a repository that selects it, never across every repository from a user-level setting: "a rust project should only load rust standards… since its part of the repo". A selection is plugin names in the clients' own settings files in the repository, or in its own Git-excluded personal layer `.git/tjentic/`, which every worktree of that clone shares. `~/.config/tjentic` never selects plugins; it holds only settings such as lanes. The cost: a personal selection doesn't survive a fresh clone, so you select it again on a new machine. |
| Stated cost | A project can't hold an older version by itself, and an old commit loads today's plugins. If a project ever needs to hold back, it gets an override then. |
| At launch | A session reads the marketplace's default-branch commit, through the runtime, then loads that commit's pinned revisions from TJ's own copies and fetches a missing one. When GitHub is unreachable it uses the marketplace commit TJ last read, which the store keeps. Nothing waits for `tj plugins update`, which goes. |
| Copies | The `revisions` adapter downloads GitHub's tarball of each pinned plugin commit once and unpacks it under `$XDG_STATE_HOME/tjentic/revisions/`, which Claude's `--plugin-dir` reads. For Codex the runtime also writes the tree into Codex's plugin cache, under TJ's own marketplace name and a new folder per revision ([Codex plugins](#32-codex-driver)). Only the runtime writes either, and it deletes an old copy once no open session uses it. Writing the pinned tree directly took seconds where the clients' own installers took minutes ([agent#197 at `9c01819`](https://github.com/tj-agents/agent/commit/9c018197c0a6eb421bdac7319d69252da6ed11e4)). |
| When | A driver applies a reload between turns, never while you type: the relay never touches the composer, so an unsent draft survives. This keeps the rule of TJ Agents' [update gate](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/update/gate.rs) without its guesswork, because the driver sees turns directly. |

The targets, which the [live-update step](#64-step-4-live-updates-and-pins) measures:

| From | To | Target |
| --- | --- | --- |
| A publisher's merge | The pin pull request is open in the marketplace | 10 seconds once TJ opens it. Until then, Renovate opens it on its next run, about every four hours, which step 4 records |
| The pin pull request opening | Its required checks finish | 5 minutes for a pin-only change: the marketplace's one always-required `gate` job runs the full suite only when more than pins changed |
| The pin pull request merging | An idle running session has reloaded | 10 seconds; a busy session reloads when its turn ends |

A pin moved by hand is a defect. On 29 Nov 2026 the lane rules merged in agent-standards reached no session, because nothing moved the agent-standards pin ([PR #28](https://github.com/tjentic/tjentic/pull/28)). That failure is an acceptance case for Codex and for headless Claude. Claude's own screen passes it only once TJ's view replaces the screen.

### 3.5 Lanes and delegation

The agent can't skip the lane, and never picks a model. The agent states the lane and its reason, and TJ turns the lane into a model and effort ([decision D2](#decisions-before-building)):

1. A delegate call carries the task, a lane and the reason for it, and no model. The agent assesses the lane with agent-standards' `lanes` task.
2. TJ refuses a call with no lane, no reason or an unknown lane, naming the lanes. It records the `Assessment`: the lane and the reason.
3. TJ starts the subagent on the lane's model and effort from the `Ladder`.
4. TJ shows the lane, model, effort and reason wherever the subagent appears, for example `L3 · Opus, high · open choice of how to split skills`: in the delegate call's result in your conversation, in `list_agents`, in `tj status` and in the title of the `tj open` view.

The `Ladder` maps each lane to a model and effort per client. Defaults live in code, and overrides in the `[lanes]` table of `~/.config/tjentic/config.toml` (today's `lanes.toml`, which `tj` moves there) ([shared and personal settings](#7-open-questions)). An unknown lane is an error, as in TJ Agents' [lane resolver](https://github.com/tj-agents/agent/blob/475d4d591c5b1e2963c7ea5feb281d7aad52d7e0/.agents/agent/resources/lanes/resolve.py).

A lane names a model family only, such as `opus` or `sol`, and TJ always uses the newest release of it. No release or version can be named or pinned, and there is no `tier` setting. Source: Tommy, 2026-11-30.

Native spawning is off in both clients once TJ's delegate tools replace it: from step 5 on Codex and step 7 on Claude ([O4 and O11](item-ownership/design.md#3-decisions)). They keep everything Codex 0.172.0's own subagent tools offer. Codex has two sets: the default v1 set, and an optional v2 set behind `multi_agent_v2` ✔.

| Codex v1 (default) | Codex v2 (`multi_agent_v2`) | TJ tool | Codex driver | Claude driver |
| --- | --- | --- | --- | --- |
| `spawn_agent` | `spawn_agent` (with `model`, `reasoning_effort`) | `delegate` (a lane and reason, no model) | `thread/start` on the lane, then `turn/start` | A headless `claude -p` subagent on the lane |
| `send_input` | `send_message` | `send_message` | `turn/steer` while running, else `turn/start` | A user message on the subagent's stdin |
| — | `followup_task` | `followup_task` | `turn/start` after the turn ends | The next user message |
| `wait_agent` | `wait_agent` (`timeout_ms`) | `wait_agent` | Waits for `turn/completed` | Waits for the subagent's `result` |
| — | `interrupt_agent` | `interrupt_agent` | `turn/interrupt` | `interrupt` |
| — | `list_agents` | `list_agents` | From `Delegation` | From `Delegation` |
| `close_agent`, `resume_agent` | — | `close_agent`, `resume_agent` | Stop following, `thread/resume` | End the process, `--resume` |

A subagent gets TJ's tools except the delegate set, so delegation is one level deep until a need for more appears. [Item ownership](item-ownership/design.md#25-what-a-tab-and-its-subagents-may-write) also withholds `create_item`, `watch_pull_request`, `merge` and `message_tab`, and the commands step 5 lists.

**Not yet designed: when to delegate.** Everything above governs a delegation that has been made. Whether to delegate at all is still the agent's choice. TJ deciding when work is delegated is a goal, and its design comes before step 5 starts ([decision D6](#decisions-before-building)).

The terminal's own `codex_tui` tools pass through the relay. If one of them can start work on another thread, the relay leaves it out so every subagent stays on a lane, from step 5, when native subagents go ([delegation on Codex](#65-step-5-delegation-on-codex-and-tj-open)).

### 3.6 Opening a subagent

You can open any subagent, watch it work and type to it from its own view, without going through the main thread.

| Where | Open it | Watch it | Type to it |
| --- | --- | --- | --- |
| Codex's screen, native subagent | `alt+→` and `alt+←` cycle Main and each subagent ✔. The `←` command center lists only top-level threads ✔. | Live, mid-turn ✔ | Enter steers the running turn, or starts a new turn when idle; nothing reaches the main thread ✔ |
| Claude's screen, native subagent | Down, select it, Enter ✔ | Live ✔ | The "Message @name" box reaches only that subagent ✔ |
| A TJ subagent on Codex | `tj open <subagent>` opens a tab running `codex resume <id> --remote <relay>` ✔ | Live, mid-turn ✔ | Steers or starts a turn, as above ✔; the parent's terminal is unaffected ✔ |
| A TJ subagent on Claude | `tj open <subagent>` opens an ACP client on `tj acp --session <subagent>` | Every message from the subagent's own stream-json | A prompt in that view becomes a user message on the subagent's stdin |

Two findings shape this:

- `thread/start` has no parent field, and a thread TJ started did not appear in the terminal's `alt+→` cycle ✔. `turn/start` has a `parentTurnId` for "delegated work in a different thread". Whether it puts TJ's subagents in that cycle is untested; the [Codex delegation step](#65-step-5-delegation-on-codex-and-tj-open) checks it, and `tj open` works either way.
- ACP v1 lets a client cancel a subagent's session but not prompt it, so TJ serves each Claude subagent to the ACP client as a session of its own.

### 3.7 TJ's tools and errors

`tool::Tool` is the closed list of TJ's tools, each with its name, description and input schema. The Codex driver serves it as `dynamicTools`, and the Claude driver serves it through MCP. A call becomes a `tool::Call` and its answer a `tool::Output`, whatever the client.

| Tool | Does | Build step |
| --- | --- | --- |
| `delegate` and the six tools in [lanes and delegation](#35-lanes-and-delegation) | Start and manage subagents on TJ's lanes | 5 and 7 |
| `report` | Records an error with session, `tj` and client versions, command and output, and offers an issue in this repository through `tj item create`. A subagent's report returns to its parent instead ([item ownership](item-ownership/design.md#25-what-a-tab-and-its-subagents-may-write)). | 2d (the record), 3 (the tool) |
| `create_item` | Creates a tracker item once, as today, and requires `item`: this tab's item or separate work ([item ownership](item-ownership/design.md#24-a-tabs-gates)) | 3 |
| `watch_pull_request` | Registers a pull-request wait, as today, once [the gates](item-ownership/design.md#24-a-tabs-gates) allow it | 3 |
| `message_tab` | Sends one line to the tab that owns another item ([messages between tabs](item-ownership/design.md#26-messages-between-tabs)) | 3 (Codex), 7 (Claude's screen) |
| `merge` ([decision D1](#decisions-before-building)) | Merges a pull request at its exact head once its required checks pass, where the repository's `.tjentic/config.toml` allows it or you approved that head with `tj approve`. Merges stacked pull requests base first, stops at the first failure, and deletes a branch only after its pull request shows merged. A review precondition is [still to design](#7-open-questions). | 3 (Codex), 6 (Claude) |
| `process` | The **process tool**: starts a background process for the session and returns its ID, lists the session's processes, and stops one by that ID. The recorded ID is the only way to stop a process, so no agent ever matches one by a pattern that could also match its own shell. | 3 (Codex), 6 (Claude) |

Drivers record their own failures as a `Report` too, so an error reaches the record even when the model never calls `report`. `tj report` lists them. Inside the code, each fallible operation returns its own `thiserror` enum, and only `main` and the command dispatch use `anyhow`, as the [error-handling standard](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions/error-handling/SKILL.md) asks.

<details>
<summary>How the ✔ claims were checked</summary>

Each check ran on 29 or 30 Nov 2026 against the installed Claude Code 2.1.332 and Codex 0.172.0. `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `XDG_STATE_HOME` pointed at empty scratch folders, a loopback HTTP server stood in for the model and logged every request, and terminals ran inside `tmux`. No `tj` ran.

| Claim | Evidence |
| --- | --- |
| Codex schema and methods | `generate-json-schema --experimental` printed 189 client methods, including `plugin/install`, `skills/list`, `thread/inject_items`, `thread/settings/update`, `turn/steer` and `turn/interrupt`. The dynamic tool call is the server request `item/tool/call`. `thread/resume` takes no `dynamicTools`, and `thread/start` takes no `effort`. |
| Codex transport | `--listen` takes `stdio://`, `unix://`, `unix://PATH`, `ws://IP:PORT` and `off`. `--remote` takes `ws://`, `wss://` and `unix://`. The Unix socket answers with an HTTP 101 WebSocket upgrade. A second connection sees a thread's events after `thread/resume`. |
| Codex relay | A 62-line prototype relay added `dynamicTools` and `developerInstructions` to the terminal's `thread/start`, answered its own tool without forwarding, and sent its own `inject_items` and `turn/start`, which the terminal displayed. |
| Codex resume | A thread started with a dynamic tool and developer instructions ran one turn. After its app-server exited, a new app-server resumed it with no tools in `thread/resume`. The next request still carried both, and the model's call reached the resuming client as `item/tool/call`. |
| Codex reload | A plain skill folder change sent `skills/changed` within milliseconds and the next turn listed it. A plugin change sent nothing until `plugin/install` ran again. On 30 Nov, a plugin folder edited in place changed the next request's skill description only after `skills/list` with `forceReload: true`. |
| Codex plugins | 30 Nov 2026, two plugins in a local Git marketplace. `plugin/install` added `[plugins."p1@tjt"] enabled = true` to `config.toml` and a folder under `plugins/cache/tjt/p1/1.0.0/`. `disabledPluginIds` on a first `turn/start` left the plugin out of that thread, while a second thread in the same app-server listed it. A hand-written folder loaded through `thread/start`'s `config`, not through `-c` on the app-server, and dropped out after a resume without `config`. Of two folders under one plugin, the newer loaded. |
| Codex instructions and lanes | `developerInstructions` and `inject_items` reached the next request in the given role. `thread/settings/update` changed the next request's model and `reasoning.effort`. `--disable multi_agent` removed the v1 tools; the v2 `collaboration` tools need `--disable multi_agent_v2`. |
| Codex resume and fork | 30 Nov 2026. A thread started with developer text A ran a turn. Resumed in new app-servers with no instructions, then with text B, then with none: every request carried A and never B. `thread/fork` with text F kept A, not F, and kept the source's dynamic tool. After a resume in a new app-server, `thread/inject_items` with a developer message reached the next request. |
| Claude snapshot | 30 Nov 2026, headless runs of one session ID and three interactive runs in `tmux`. Each launch passed its own marker text, and the loopback log showed which marker each request's system prompt carried; the results are the table in [standards on resume](#33-claude-driver). |
| Codex attach before a first turn | `thread/resume` answers "no rollout found". An `inject_items` right after `thread/start` creates the rollout, after which the terminal attached with the thread's tools. The relay makes this unnecessary. |
| Codex subagent views | Covered in [opening a subagent](#36-opening-a-subagent); the loopback log showed each typed message only in the subagent's requests. |
| Claude `initialize` | Fields include `hooks`, `sdkMcpServers`, `agents`, `jsonSchema`, `systemPrompt`, `appendSystemPrompt` and `forwardSubagentText`. |
| Claude lanes | An `ask` rule produced `can_use_tool`; `updatedInput` with another agent type or model and effort changed the subagent's request. A user message with a running subagent's `agent_id` reached the main conversation. |
| Claude reload | `reload_plugins` answered with `error_count: 0`; the next request listed the changed and the new skill, and the skill's body was new. |
| Claude control | `set_model`, `apply_flag_settings` with `effortLevel`, and `interrupt` each took effect on the next request. |
| Claude interactive | No skill reload without `/reload-plugins`; `--permission-prompt-tool` unused; channels unavailable; the subagent view's message box reached only the subagent. |
| Foreground and ending | 30 Nov 2026, in `tmux`. A small Python starter put `codex --no-alt-screen` in a process group of its own: without `tcsetpgrp` its state stayed `T` (stopped) for 8 seconds; with it, `S` (running). A parent that started `sleep` in a group of its own was killed with `SIGKILL`; the `sleep` kept running, adopted by another process, until its group was signalled. |
| Codex compaction | 30 Nov 2026. A thread started with developer text A was given text B through `inject_items`. After `thread/compact/start`, and after automatic compactions forced with `model_auto_compact_token_limit = 1`, the next request carried A but not B. A re-injection sent as soon as the compaction item arrived missed the request that immediately followed an automatic compaction and reached the one after. Codex reported each compaction as an `item/completed` of type `contextCompaction`. |
| Codex developer instructions | 30 Nov 2026, the stand-in model. Text A given on `thread/start` stayed in the history after a resume or fork with text B, and the first request after the next compaction carried B and not A: for a resume in a new app-server, for a fork, and for a loaded thread after every connection unsubscribed and one resumed it. A resume while the thread had another subscriber left A after the compaction. `additionalContext` under the key `tj-conventions` reached the request as a developer message `<tj-conventions>…</tj-conventions>`; sent again it added a second copy; it survived a compaction only when sent with the last turn before it. |
| Codex collaboration modes | 30 Nov 2026. With `developer_instructions: null`, default and plan mode each added Codex's own text in `<collaboration_mode>` tags; with TJ's text, plan mode carried only TJ's text. The default text matched `collaboration-mode-templates/templates/default.md` at `rust-v0.172.0`; the plan text lacked that template's "Plan Mode vs update_plan tool" section. Plan mode with `null` text and start instructions kept both after a compaction. A mode set with `reasoning_effort` `low` or `high` sent that effort; one set without an effort sent none. |
| Codex plugin folders | 30 Nov 2026, hand-written folders under one plugin. Loaded: `zzz` over `aaa` with `aaa` newer on disk; `1.10.0` over `1.2.0`; `cccc` over `bbbb` whatever `plugin.json`'s version said; `0000000010-000000` over `0000000009-ffffff`; and `local` over `10.0.0` and `zz-10`. A new folder written between two turns of a running thread was listed at its next turn without a forced reload. A full plugin tree in `plugins/tj-staging/`, or under `cache/tj/` with a name no thread enables, wasn't loaded. |
| Codex repository plugins | 30 Nov 2026, a local Git marketplace and a repository whose `.codex/config.toml` named it and enabled one plugin. Codex installed `plugins/cache/<marketplace>/<plugin>/local/` within 8 seconds and left `config.toml` unchanged; a thread in the repository listed it, and one outside listed nothing. A thread whose `config` disabled it and enabled a copy under another marketplace name listed only that copy, under the same skill name. `disabledPluginIds` on `turn/start` hid the repository's plugin from one thread only. |
| Codex approvals | 30 Nov 2026, three WebSocket connections to one app-server. An approval request went to both subscribed connections with the same request ID. A third connection that resumed the thread while a request was pending received it. When the first answered `decline`, all three got `serverRequest/resolved`, and no file was written. |
| Claude background shells | 30 Nov 2026, headless, the stand-in model asking for `sleep` with `run_in_background`. The shell ran in a session of its own. After standard input closed, Claude was still running 10 seconds later. `SIGTERM` to Claude's process group ended Claude in 0.2 seconds and its shell with it; `SIGKILL` ended Claude and left the shell running. |
| Claude compaction | 30 Nov 2026, headless. After `/compact`, which Claude reported as `compact_boundary`, a context block sent in an earlier user message was gone from the next request, and the `appendSystemPrompt` text stayed. Resumed in a new process with new text and the snapshot off, the request carried only the new text, also after another `/compact`. |
| Permission prompts | 30 Nov 2026, the loopback model asking for `touch <file>`. Headless Claude with `--permission-prompt-tool stdio` sent `can_use_tool` for `Bash`; a deny answer reached the model as an error result and no file appeared; an allow answer ran it. `echo hi` ran without asking. With `--permission-prompts none` the call was refused with "this session has no approval surface" and no request reached TJ. A Codex thread started with `approvalPolicy: "untrusted"` and `sandbox: "read-only"` sent `item/commandExecution/requestApproval` to the connection that started it; `decline` left no file and the turn completed. |

</details>

### 3.8 Permission prompts in subagents

A subagent asks permission the way its client always does, and with no screen of its own the question comes to TJ:

| Client | What reaches TJ ✔ |
| --- | --- |
| Claude, headless | A `can_use_tool` control request on stdout, because TJ starts it with `--permission-prompt-tool stdio`. It came for a command that writes (`touch`), not for `echo` ✔. |
| Codex | `item/commandExecution/requestApproval`, `item/fileChange/requestApproval` or `item/permissions/requestApproval`, sent to the connection that started the thread, which is TJ's driver ✔ |

Someone must answer, including when no `tj open` view is attached. The options:

| Who answers | Chosen | Rejected because |
| --- | --- | --- |
| **A person, and the prompt waits until they do** | Yes | — |
| TJ allows automatically | No | That is TJ approving on your behalf, which the vision rules out |
| The parent agent, through a tool | No | That is an agent approving on your behalf |
| TJ denies automatically (Claude's `--permission-prompts none` ✔, Codex's `decline` ✔) | Not by default | The subagent then quietly works around the refusal, and you never learn it wanted something. A repository could choose it later for unattended work, as a setting |

The default policy, in order:

1. **The client's own rules decide first.** A subagent starts with the permission mode, approval policy and sandbox TJ launched its parent with, and the repository's and your client settings apply as usual. Only what they leave to a person reaches TJ, so a subagent never gets more than its parent. One exception: TJ's Claude subagents start in `acceptEdits`, with an allow rule for `Bash` and Claude's sandbox confining their writes to their item's worktree, so a write outside reaches TJ and waits for you ([O10](item-ownership/design.md#3-decisions), Tommy, 4 Dec 2026).
2. **TJ's fixed answers.** TJ allows calls to its own tools. Commands TJ disallows at launch, such as `gh pr merge` and pattern kills, are refused by the client before they would ever ask.
3. **Everything else waits for you.** TJ never answers "allow" itself, and no tool lets an agent answer.
   - With a `tj open` view attached, the view shows the prompt and you answer there.
   - With no view, the subagent stays `Running` with the prompt held as data on that state, so `child::State` gains no new state. `list_agents`, `wait_agent` and `tj status` show "waiting for you" with the command, and the parent's conversation gets a notice. `wait_agent` returns when the subagent starts waiting, so the parent isn't stuck.
   - The prompt waits, with no timeout, until you open the subagent and answer, or until `close_agent` declines it.

**How the prompt reaches a `tj open` view.**

- **Codex.** A `tj open` view is Codex's own terminal, attached through the relay with `codex resume`. Codex sends an approval request to every connection subscribed to the thread ✔. A connection that subscribes while a request is pending gets it too ✔. When any connection answers, Codex tells every connection with `serverRequest/resolved` ✔. So the relay needs no replay: it forwards the terminal's `thread/resume`, Codex sends the terminal the pending request, and the relay forwards that and the terminal's answer like any other message. TJ's driver holds its own copy only to show "waiting for you", clears it on `serverRequest/resolved`, and never answers, except to decline when you close the subagent.
- **Claude.** A `can_use_tool` request goes only to the headless process's stdout, which TJ reads. TJ's ACP view shows TJ's held copy as an ACP permission request and sends your decision back as the `can_use_tool` answer.

---

## 4. Decisions

### 4.1 Relay Codex's terminal

**Recommendation: relay.** Codex's terminal connects to TJ's socket, and TJ forwards to the app-server.

| Choice | Chosen | Rejected because |
| --- | --- | --- |
| Relay the terminal through TJ | Yes | — |
| Let the terminal connect to the app-server directly, with TJ on a second connection | No | Codex sends each dynamic tool call to every subscribed connection and takes the first answer ✔, so TJ and the terminal would race. TJ also could not add its tools to a thread the terminal starts, and attaching to a TJ-started thread needs the `inject_items` workaround ✔. |

<details>
<summary>What relaying costs</summary>

| Cost | Answer |
| --- | --- |
| TJ must speak the terminal's WebSocket transport | `tokio-tungstenite`; checked with a working relay ✔ |
| A protocol change can break the relay | The relay reads only `thread/start`, `thread/resume`, `thread/fork`, the collaboration mode on `turn/start` and `thread/settings/update`, and TJ's tool calls, typed from the pinned schema. Native CI runs on every client upgrade. |
| Windows | Whether Codex's `unix://` works on Windows is unchecked ([Codex on Windows](#7-open-questions)) |
| Socket paths | Codex maps every `unix://` path to a link under `/tmp/codex-daemon-<uid>/` ✔; TJ creates the relay socket itself and gives the app-server a short path |

</details>

### 4.2 How Claude's conversation is shown

**Decided ([decision D5](#decisions-before-building)): keep Claude's own screen for your main conversation until step 9 builds TJ's view, and send subagents through TJ's delegate tools now.** TJ's view is an [Agent Client Protocol](https://agentclientprotocol.com) (ACP) agent built on the official Rust SDK, drawn by an existing ACP client.

| Option | Main conversation | Subagents: open, watch, type | Lanes | A merge reaches the main conversation |
| --- | --- | --- | --- | --- |
| A. Claude's screen with native subagents | Claude's screen | Claude's screen ✔ | Not enforced: the agent picks the model | No control point ✔ |
| **B. Claude's screen with TJ's delegate (until step 9)** | Claude's screen | `tj open` in an ACP client | TJ's delegate | No control point ✔; subagents reload |
| C. TJ's ACP view (from step 9) | ACP client | ACP client | TJ's delegate | Yes, by a resume in a new process between turns ✔ |

Why B over A:

- B keeps the screen you know for the conversation you type in, and puts every subagent through TJ's `delegate` now, so no agent picks a model. The agent states the lane and TJ chooses the model and effort ([decision D2](#decisions-before-building)). TJ's principles call a wrong lane a TJ gap.
- It gives up Claude's own subagent view, which A keeps; A's only advantage is that view. If you prefer it until step 9, say so, and lanes then stay the agent's choice in Claude's screen.
- B's subagent view is the first piece of C, so nothing is built twice.

The gap that remains in B is real. A running Claude screen gets no reload, so a merge reaches your main conversation only when it next starts ✔. It does reach it then, including when you resume it, because TJ launches the screen with `--system-prompt-snapshot off` ✔; without that flag a resumed conversation keeps the standards of its first launch. This is the failure of 29 Nov 2026, which happened in a Claude conversation. TJ records it in the plan as a client gap and shows lagging sessions in `tj status`; only C, built in step 9, closes it.

<details>
<summary>When TJ's view is as good: the switch criteria</summary>

Step 9 switches your main conversation to C when one ACP client, run through `tj claude`, passes all of these against Claude's own screen with the same project. They are step 9's cases:

- Resume a past conversation in its recorded worktree.
- Show tool calls, diffs and permission prompts, and answer a permission prompt.
- Run slash commands and show plans.
- Show every subagent live, and send a subagent a message from its own view.
- Keep an unsent draft across a reload.
- Reload a merged publisher change with no restart.

Candidate clients are the plan's terminal clients, [Nori CLI](https://github.com/tilework-tech/nori-cli) and [Toad](https://github.com/batrachianai/toad), and [CodeCompanion.nvim](https://github.com/olimorris/codecompanion.nvim) in Neovim. None has been tried yet ([which ACP client](#7-open-questions)). [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) is the reference for mapping stream-json to ACP; using it would take the control channel away from TJ.

</details>

---

## 5. What moves, what is rewritten, what is dropped

Code that moves is rewritten to the selected standards in the same change, and every new or moved function and type is checked against them before its pull request leaves draft.

Tommy's choices in the [TJ Agents move-over list](https://claude.ai/artifact/QPxUzPUV6CWveFcvLcrv26) were still empty on 29 Nov 2026, so this section follows its recommendations. When he decides, his choices are copied into [the legacy sources record](../plans/migration/SOURCES.md), so the repository holds the decision, and this section changes to match.

### 5.1 From TJentic at `5f2ee7d`

| Code | Path at [`5f2ee7d`](https://github.com/tjentic/tjentic/tree/5f2ee7d6416e285e7f5cf670cd116e08dd7d2b1f) | Decision |
| --- | --- | --- |
| Session store, launches, claims | `listener/src/sqlite*`, `listener/src/domain/session.rs` | **Kept**, moved to `tj/`; already reviewed against the standards ([store record](../plans/migration/STORE.md#standards-evidence)) |
| Agent Store import | `listener/src/sqlite/agent_store.rs`, `tj-listener sessions import` | **Retired**: TJentic never imports TJ Agents' data ([#191](https://github.com/tjentic/tjentic/issues/191)) |
| Recovery: transcripts, process table, worktrees | `listener/src/history/`, `processes.rs`, `workspace.rs`, `worktree.rs`, `cli/recover.rs` | **Kept** |
| Tracker items and adapters | `listener/src/domain/item*`, `domain/tracker.rs`, `github/issues.rs`, `azure*`, `project.rs`, `cli/items.rs` | **Kept**, and reviewed against the standards when moved, which the store record says has not happened yet |
| Pull-request waits | `listener/src/domain/wait.rs`, `forge.rs`, `owner.rs`, `github.rs`, `cli.rs` (`workflow serve`) | **Kept**; `serve` becomes `tj runtime` |
| Notice delivery | `listener/src/domain/delivery.rs`, `listener/src/hosts/*/watch.rs` | **Redesigned** as `message`, delivered by drivers |
| HTTP through `ureq` | `listener/Cargo.toml`, `azure.rs` | **Replaced** by `reqwest` when the adapter moves |
| Launcher and host adapters | `src/tjentic/sessions/`, `src/tjentic/hosts/` | **Rewritten** as the two drivers; Python removed at cutover |
| Plugin selection and install | `src/tjentic/plugins/`, `hosts/*/plugins.py` | **Redesigned** as `plugin`: it reads the marketplace's pins. TJ no longer writes the clients' shared plugin registries, Claude's `installed_plugins.json` or Codex's `config.toml`, which is what let a stale worktree record shadow a new pin. It writes plugin files only: its own revision folders, and Codex's plugin folder. |
| Per-project pins, `tj plugins update` and the `tjentic-project` directory marketplace | `src/tjentic/plugins/`, `hosts/*/plugins.py` | **Dropped**: the marketplace holds every pin, and plugins are `<plugin>@tjentic`, not `<plugin>@tjentic-project`. A project names plugins and holds no pin ([live updates](#34-live-updates-and-pins)). |
| Start-up registration check | `src/tjentic/plugins/startup.py` | **Dropped** with the SessionStart hooks |
| Lane table and assessment | `src/tjentic/workflows/lanes.py` | **Redesigned** as `lane`; the `lane_decisions` table kept, and `lanes.toml` becomes the `[lanes]` table of the user's `config.toml` |
| MCP tool server | `src/tjentic/watch/tools.py` | **Rewritten** as `tool` and `mcp` |
| Claude monitor plugin | `src/tjentic/watch/plugin/` | **Kept only while Claude's own screen is**, for notices and one-line tab messages ([Claude driver](#33-claude-driver)) |
| Handoff and recipients | `src/tjentic/workflows/handoff.py`, `recipient.py` | **Rewritten** at cutover, with the routing cases from the closed [PR #11](https://github.com/tjentic/tjentic/pull/11) |
| Workflow runner and checks | `src/tjentic/workflows/runner.py`, `checks.py` | See [`tj workflow` at cutover](#7-open-questions) |
| Native CI rig | `scripts/verify_native_*.py`, `scripts/native_hosts/` | **Kept** |

### 5.2 From TJ Agents

| Idea | Source | Decision |
| --- | --- | --- |
| An unknown lane is an error, never a fallback | [lane resolver@475d4d5](https://github.com/tj-agents/agent/blob/475d4d591c5b1e2963c7ea5feb281d7aad52d7e0/.agents/agent/resources/lanes/resolve.py) | **Kept** in `Lane::parse` |
| A client's whole process tree ends with it | [tj_hook.rs@7d650f8](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/bin/tj_hook.rs), [process.rs@7d650f8](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/process.rs) | **Kept**, rewritten on `process-wrap` |
| Reload between turns, never into your typing | [update gate@7d650f8](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/update/gate.rs) | **Kept**; the driver sees turns, so no guessing |
| Write the pinned tree directly | [agent#197 at `9c01819`](https://github.com/tj-agents/agent/commit/9c018197c0a6eb421bdac7319d69252da6ed11e4) | **Kept** in `revisions` |
| One message route with explicit outcomes and no fallback | [message.rs@7d650f8](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/message.rs) | **Kept** in `message` |
| Codex `--remote`: same terminal, draft kept, next turn sees the new skill | [cli#172 at `2e406f2`](https://github.com/tj-agents/cli/commit/2e406f22ca56847df7c1a25e045e63475a91aa25) | **Kept** as an acceptance case |
| One central marketplace for every plugin, projected into both clients' manifests | [tj-agents/marketplace@7ebc67b](https://github.com/tj-agents/marketplace/tree/7ebc67b3c630e0ba2d474b724910c99c13ba0161) | **Taken**: `tjentic/marketplace`, named `tjentic` in both manifests |
| Pin updates by Renovate | [renovate-config@b4877a0](https://github.com/tj-agents/renovate-config/blob/b4877a0cdb07fc11bc32bfcf9878396ed8300d38/default.json) | **Kept as the interim**: the preset moved to `tjentic/renovate-config`, and the Renovate app was installed for the marketplace on 30 Nov 2026 ([decision D7](#decisions-before-building)). |
| SessionStart binding, `TJ_*` variables, procedural hooks, typing `/reload-plugins` into the composer, reload through a shared daemon, polling relays, the bot identity | [Why TJ Agents broke](../plans/migration/PLAN.md#full-control-of-claude-and-codex) | **Dropped** |

### 5.3 From plugin-template

| Idea | Source | Decision |
| --- | --- | --- |
| The one list of plugins, their sources, dependencies and file-match selection rules | [`catalog.toml` at `a150d4f`](https://github.com/tjentic/plugin-template/blob/a150d4fd2d651a0ea3c4a419941789f48433de28/src/repo_standards/catalog.toml) | **Moved** into `tjentic/marketplace` |
| `repo-standards`' writer of a project's host settings | [`src/repo_standards` at `a150d4f`](https://github.com/tjentic/plugin-template/tree/a150d4fd2d651a0ea3c4a419941789f48433de28/src/repo_standards) | **Dropped**: it and `tj plugins` both wrote host settings, so a plugin had two identities (`python@tjentic-python` and `python@tjentic-project`). TJ is the one reader of a project's names. |

---

## 6. Build order

Each step ends with an installed build that passes its acceptance cases on Linux, with the Rust gate green on Windows and Ubuntu, before the next step starts.

Every step's pull request is reviewed with the Rust standards as a primary dimension. "Native" means the real installed client against a loopback model with throwaway profiles. The tier column says where each case's test lives, as the [testing convention](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions/testing/SKILL.md) asks: a unit test in the file it tests, the one integration binary `tests/it`, or the native rig that drives the installed binary.

| Step | Builds | Depends on |
| --- | --- | --- |
| 1 | Package rename, rulesets, merge policy, CI | — |
| 2a | Lanes and clients: `lane`, `client` and the `[lanes]` table. Small and synchronous, so you can read and learn it. | 1 |
| 2b | Plugin selections and the marketplace's manifest. Synchronous. | 2a |
| 2c | Conventions from a revision's tree. Synchronous, no store. | 2b |
| 2d | Reports and their table. Synchronous. | 2c |
| 2e | Messages, receipts and their tables. Synchronous. | 2d |
| 2f | tokio, and the runtime with its socket, lock and lifecycle | 2e |
| 2g | Process groups, ending a session, and the terminal's foreground | 2f |
| 2h | HTTP on tokio, the marketplace read at launch, and plugin revisions on disk | 2g |
| 3 | Codex driver and relay, after the `typify` spike, and the design of [review before ready](#7-open-questions) | 2h |
| 4a | Live updates: following the marketplace and reloading sessions | 3 |
| 4b | Opening and merging pin pull requests | 4a |
| 5 | Delegation on Codex and `tj open`, after the design of when TJ delegates ([D6](#decisions-before-building)) | 3 |
| 6 | Claude driver, headless | 4b |
| 7 | Claude's own screen, Claude delegation and the ACP subagent view | 5, 6 |
| 8 | Cutover to one `tj` | 7 |
| 9 | TJ's own view for your main Claude conversation | 8 |

TJ's own view for your main Claude conversation (option C) is step 9, inside the core ([decision D5](#decisions-before-building)): the core is done only when it passes the switch criteria.

**Running the Rust sessions before cutover.** Until step 8 the Python `tj` stays on your path, and the Rust binary is installed beside it as `tj-listener`. Each Rust step adds its commands there: `tj-listener codex` from step 3 and `tj-listener claude` from step 6. The Python `tj codex` and `tj claude` keep working unchanged, so you choose in each tab which one to run. Both use the one store, which both already migrate. The native rig runs the Rust commands by those names, and step 8 renames the binary to `tj` and removes Python's.

### 6.1 Step 1: package, rulesets, merge policy and CI

Rename `listener/` to `tj/` with no behaviour change. The installed binary keeps the name `tj-listener` until step 8, so the Python `tj` keeps working.

Then add `clients.toml`, and the checked-in merge-authority file ([merge policy](#7-open-questions)). The merge-authority line stays in `AGENTS.md` until TJ's merge tool ships in step 3, as [decision D1](#decisions-before-building) decided. 14 of the 18 tjentic repositories already have a ruleset that requires a pull request and passing checks (checked 30 Nov 2026). This step adds one to `plugin-tools` and `renovate-config`. The private `voice` and `tjshell` can't have one on the organisation's free GitHub plan, so TJ never merges there: it refuses a repository whose ruleset requires no check.

| Case | Passes when | Tier |
| --- | --- | --- |
| Nothing moved changed behaviour | Every existing Rust and Python test passes unchanged, and the native recovery and item-creation jobs pass | Existing |
| Rulesets hold | A pull request without passing required checks cannot merge on any public `tjentic/*` repository, and TJ's merge check refuses the private ones | A script over GitHub's ruleset API, in CI |
| One client pin | CI installs the versions in `clients.toml`, so Claude Code is no longer 2.1.296 in CI | CI |

### 6.2 Step 2: the shared foundation, in eight parts

Step 2 is where the agent starts writing the core. It comes in small parts, each with its own pull request that you can read whole once it is built. 2a adds two new domain modules, and each later part at most one, with its tables. The agent doesn't teach while it writes: a lesson on the finished change is offered after the pull request is built and runs in a new session ([learning-standards PR #6](https://github.com/tjentic/learning-standards/pull/6)). The first five parts are plain synchronous Rust; async code arrives in the sixth. The types are in the [design checklist answers](#26-design-checklist-for-steps-2-and-3).

#### Step 2a: lanes and clients

Only `domain::client` (the `Client` and `Family` enums, `Effort` and each client's built-in lanes), `domain::lane` (`Lane`, `Setting`, `Ladder` and `Override`, a checked change to one lane), the `config` adapter's reading of the `[lanes]` table, and the command that prints it. No async code, no network and no store. It adds `strum`, `enum-map` and `comfy-table`, [compared with the alternatives](#26-design-checklist-for-steps-2-and-3), because the [dependency selection standard](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions/dependency-selection/SKILL.md) takes a maintained crate over hand-written general-purpose code. It stays small enough to read in one sitting, and covers enums whose members answer facts, derive macros, newtypes with a checked constructor, one error enum per fallible operation, `TryFrom` at an adapter's edge, and unit tests beside the code. The installed check is `tj-listener lanes`, which prints the ladder after the `[lanes]` table of your `config.toml`. It reads no other file: until [cutover](#68-step-8-cutover-to-one-tj) the Python `tj` launches sessions on the lanes in its own `lanes.toml`, and the command's help says so.

A lane names a model family only, and TJ always uses the newest release of it: Claude has `opus`, `sonnet`, `haiku` and `fable`, and Codex has `astra`, `sol`, `terra` and `luna`. No release or version can be named or pinned, and there is no `tier` setting. Source: Tommy, 2026-11-30.

An override is a table in your own `config.toml`, and replaces only what it gives:

```toml
[lanes.codex.L3]
model = "terra"
```

The file is `tjentic/config.toml` in `XDG_CONFIG_HOME`, or else `~/.config`; on Windows, in `APPDATA`, or else `AppData/Roaming` under your home folder. An empty or relative variable is ignored. Without the file you get the defaults.

| Case | Passes when | Tier |
| --- | --- | --- |
| Unknown lane | `Lane::parse("L7")` is refused, naming `L7` | Unit |
| A full ladder | Every lane has a model and effort for both clients | Unit |
| An override | A `[lanes]` table that sets `L3` for Codex changes only that lane on that client | Unit, and integration for the file |
| A bad file | A `[lanes]` table naming `L7`, or giving an empty model or effort, is refused, naming the lane, the field and the file | Integration, real file |
| A release or another client's family | A `[lanes]` table naming a release such as `gpt-6.1-sol`, or the other client's family, is refused, naming the client, the lane, the file, the refused text and that client's families | Unit, and integration for the file |
| An unknown client or key | A `[lanes]` table naming a client TJ doesn't drive, even with no lane under it, or a key other than `model` and `effort`, is refused, naming it and the file | Unit for the client, and integration for the file |
| An unreadable file | A `config.toml` that exists and can't be read is refused, naming it. So is a file in place of a folder above it, naming that file. | Integration, real file |
| A broken link | A `config.toml`, or any folder above it, that is a symbolic link to a missing target is refused, naming the link, rather than giving the defaults; a linked folder whose target exists but holds no file gives the defaults | Integration, real links, Unix |
| Control characters | A key or value in the file holding escape sequences, lone carriage returns, `DEL` or C1 controls, as TOML escapes or raw, reaches the terminal escaped, in TJ's messages, the TOML library's and its excerpt of the file. The line endings of a CRLF file and its tabs are printed as they are. | Unit, and integration for the file |
| What is read | `tj-listener lanes --help` says that only the `[lanes]` table of `config.toml` is read and that the Python `tj` launches from `lanes.toml` | Integration |
| Equal settings | Overrides that end at the built-in settings leave a ladder equal to the default one | Unit |
| No file | Without a `config.toml`, the command prints every default | Integration |
| Other settings | Tables outside `[lanes]` change nothing | Integration, real file |
| Settings folder | An empty or relative settings variable is ignored for the folder under home | Unit, and integration for the file |
| Closed output | `tj-listener lanes` writing to a closed pipe reports an error and doesn't panic | Integration, real pipe |

#### Step 2b: plugin selections and the marketplace

`domain::plugin` (`Name`, `Selection`, `Marketplace`: a repository's plugin names and the marketplace's list, with pins as a checked `forge::Oid`), the `marketplace` adapter that reads a manifest from a copy of the marketplace repository, and the `project` adapter's reading of a repository's selection. No async code. A crate it needs is surveyed and recorded in the [crates compared](#26-design-checklist-for-steps-2-and-3) before it is written by hand. The selection comes from the clients' own settings, as [decision D3](#decisions-before-building) decided.

The installed check is `tj-listener selection`, which prints the repository's resolved plugins, their pins and the file that selects each. It reads the marketplace from the folder `--marketplace` names, because TJ keeps no copy of its own until [step 2h](#step-2h-http-on-tokio-the-marketplace-at-launch-and-plugin-revisions).

**The selection rule.** A session loads its project's selection, however old the branch it is in ([#42](https://github.com/tjentic/tjentic/issues/42)):

| Part | Rule |
| --- | --- |
| The repository | The directory's, whatever `GIT_DIR` and Git's other location variables say, as a hook sets them |
| The default branch | The one a remote's `HEAD` names, `origin`'s where several do. The local branch stands for it when it already contains it, as after a merge not yet pushed. Without such a remote it is the primary worktree's commit, and before the first commit there is none. A remote `HEAD` that names a branch which is gone is refused, with the Git commands that repair it. A remote named by a URL has none. |
| Each client's list | The default branch's, plus what the checkout enables that the file didn't enable where the branch left the default branch, committed or not. So a branch's removal takes effect only once merged. |
| Links | A client's settings file or folder that is a symbolic link is refused, in the checkout and on a commit, even with nothing behind it. So is a file where the folder belongs, and a commit where the folder is a submodule. |
| Partial clones | TJ never fetches while it selects. A commit's settings file that the clone hasn't fetched is refused, with the `git show` command that fetches it. |
| A bad file in the past | Where the branch left the default branch, a settings file that doesn't parse or isn't a regular file counts as enabling nothing, and TJ says so. Bad files on the default branch or in the checkout are refused. |
| What a file enables | Claude: a plugin set to `true`. Codex: a listed plugin unless `enabled = false`, or `[plugins._default]` turns off the ones that don't say, as Codex 0.172.0 reads it. |
| Replaced marketplaces | `tjentic-project`, `tjentic-rust`, `tjentic-python` and `tjentic-learning` are left out and named. Any other marketplace than `tjentic` is refused. |
| The two clients | Their lists must be the same |
| Your personal layer | `plugins = ["work@tjentic"]` in `tjentic/config.toml` in the clone's Git folder (usually `.git/`), which every worktree shares and Git never commits. It adds to both clients' lists, and takes no replaced marketplace. |

| Case | Passes when | Tier |
| --- | --- | --- |
| Two-repo selection | Two unrelated fixture repositories with different selections produce different `Selection`s from the same profile | Integration, real files |
| Personal selection | A plugin selected in one repository's `.git/tjentic/` is selected there and in its worktrees, and not in another repository. Nothing in `~/.config/tjentic` selects a plugin. | Integration, real Git worktrees |
| Two client lists differ | `.claude/settings.json` and `.codex/config.toml` naming different plugins are refused, naming the plugin and both files | Unit, and integration for the files |
| Dependencies | Selecting `diesel` also brings `rust` | Unit |
| Unknown plugin | A name the marketplace doesn't list is refused with the name and the file that named it | Unit, and integration for the file |
| An old identity | `rust@tjentic-rust` is refused as a name, naming it, rather than read as `rust` | Unit |
| A short pin | A manifest whose `sha` isn't 40 hexadecimal characters is refused | Unit |
| Awkward repositories | A remote `HEAD` that dangles, a remote name with a `/`, a partial clone missing a settings file, linked settings, a broken file where the branch left, and Git variables that point elsewhere each give what the rule above says | Integration, real Git |
| An old branch | A branch cut before the default branch changed its selection loads the default branch's, plus its own additions, and its removals wait for the merge | Unit, and integration with real Git worktrees |
| A replaced marketplace | Its plugin, on the default branch or added by a branch, is left out and named; in the personal layer it is refused | Unit and integration |
| The default branch | Each row of the rule above that picks it | Integration, real remotes |
| What each client enables | Claude's `false` and version lists select nothing; so do Codex's `enabled = false` and `_default`; a Codex table without `enabled` selects | Unit |

#### Step 2c: conventions

`domain::standards`: the convention text built from a revision's `skills/conventions/`, and the `revisions` adapter's reading of a tree already on disk. No store and no network; downloading comes in step 2h.

| Case | Passes when | Tier |
| --- | --- | --- |
| Conventions from a fixture | A checked-in publisher tree, `tests/it/fixtures/revisions/publisher/<commit>/`, with two conventions, one task and one file outside `skills/`, produces exactly the checked-in `tests/it/fixtures/expected-conventions.md`: each convention once, in name order, and no task text. The expected file is written and reviewed by hand once, never generated. | Integration, real files |
| A missing convention folder | A revision without `skills/conventions/` gives empty conventions, and an unreadable file is refused, naming it | Integration, real files |
| A revision not on disk | A revision with no tree is refused, naming the plugin, the commit and the folder it looked for | Integration, real files |
| Text that isn't UTF-8 | A `SKILL.md` that isn't UTF-8 is refused, naming it | Integration, real files |
| Only skills | A file, or a folder without a `SKILL.md`, in `skills/conventions/` adds nothing | Integration, real files |
| Frontmatter | A `SKILL.md`'s frontmatter is left out, by the review resolver's line rule; a file with no closing line keeps all its text | Unit |
| Order | Conventions of two plugins come out by plugin and then name | Unit |
| The text | Each convention is tagged with `<plugin>:<name>`, loses the blank lines and spaces around it and is separated from the next by one blank line; no conventions give no text | Unit |

#### Step 2d: reports

`domain::report`, `report::ports::Reports`, and the `reports` table in the schema baseline, written with Diesel as the listener already uses it ([its answers](#26-design-checklist-for-steps-2-and-3)).

| Case | Passes when | Tier |
| --- | --- | --- |
| Report | A recorded `Report` holds session, `tj` and client versions, command and output, and `tj-listener report` lists it by number | Integration, real SQLite |
| Migrations | An empty database builds; a version-5 database is copied beside itself and rebuilt; two processes starting together both succeed | Integration, real SQLite, two processes |

#### Step 2e: messages

`domain::message`, `message::ports::Messages`, and the `messages` and `receipts` tables in the schema baseline ([its answers](#26-design-checklist-for-steps-2-and-3)).

| Case | Passes when | Tier |
| --- | --- | --- |
| Delivered once | Rows without a session's receipt are returned to it, and a row with one never is | Integration, real SQLite |
| One message, however often sent | Sending the same message ID twice stores one row; the same ID with a different body is a conflict | Unit and integration |
| Full links | Every pull request or issue TJ names in its own output (`tj status`, notices, tool results) is a full URL, never a bare `#14` | Unit |
| Migrations | An empty database builds with both tables; a version-6 database is copied beside itself and rebuilt; two processes starting together both succeed | Integration, real SQLite, two processes |

#### Step 2f: tokio and the runtime

tokio (single-threaded), the `ipc` adapter on `interprocess`, and `tj-listener runtime` from the listener's `serve`, with the [lifecycle rules](#starting-and-stopping-the-runtime). The Python launcher is pointed at the new command in the same step.

| Case | Passes when | Tier |
| --- | --- | --- |
| One runtime | Two sessions starting at once leave one lock holder and one socket, and both are connected | Integration, real processes |
| Stale socket | A runtime killed with `SIGKILL` leaves its socket; the next session starts a runtime that replaces it, and no session ever removed a live runtime's socket | Integration, real processes |
| No runtime folder | With `XDG_RUNTIME_DIR` unset, the runtime listens in `/tmp/tjentic-<uid>/`; a folder there owned by another user, or open to others, is refused with an error naming it | Integration |
| Short socket paths | Every socket path TJ creates is under the platform's limit, and a path that would be too long is refused with an error rather than handed to Codex, which silently remaps it | Unit |
| Upgrade | With a runtime running, replacing its executable and starting a session of the new build retires it, and the new session starts the new one. A session whose protocol number differs keeps its conversation and shows "restart for updates" in `tj status`. Two test builds differ only in their build string. | Integration, real processes |
| Detached | Closing the tab that started the runtime leaves it serving the other sessions | Native, `tmux` |
| Windows detach | A runtime started from a Windows Terminal tab keeps serving after the tab closes, or the plan records that the tab's job forbids breakaway | By hand on Windows, recorded in the plan |
| Idle exit | With no session and no wait, the runtime exits after its 30-second grace | Integration |
| Delivered once across a restart | A session that reconnects after the runtime restarts receives each undelivered row once and no delivered row again | Integration, real SQLite and processes |

#### Step 2g: process groups and the terminal

Process groups on `process-wrap`, ending a session's children, the runtime's reaping of a killed session's groups, and the [foreground handoff](#the-terminal-process-groups-and-ending-a-session).

| Case | Passes when | Tier |
| --- | --- | --- |
| Normal end | Ending a session process ends a dummy client and its grandchildren within 6 seconds | Integration, dummy processes |
| Killed outright | After `kill -9` of the session process, the runtime ends the dummy client's group, grandchildren included, within 6 seconds. With the runtime killed too, the next `tj-listener` start ends it. | Integration, dummy processes |
| A descendant in its own session | A dummy client starts a grandchild with `setsid`. If the dummy ends it on `SIGTERM`, as Claude does, ending the session leaves nothing; if it ignores `SIGTERM`, TJ ends the grandchild by its recorded process ID after the group's `SIGKILL` | Integration, dummy processes |
| A reused process ID | A recorded group whose leader's start time differs from the record is not signalled | Unit, start times as data |
| Foreground | An interactive dummy that reads the terminal runs rather than stops, and after it exits the terminal is back with TJ and its settings restored, also when the dummy crashed in raw mode | Native, `tmux`, Linux |
| Windows end | Killing the session process ends the dummy and its grandchildren through the job object | Integration, Windows CI |

#### Step 2h: HTTP on tokio, the marketplace at launch, and plugin revisions

The switch from `ureq` to `reqwest`, and what a session needs at launch:

- **The marketplace, read at every launch.** Before it chooses revisions, a session asks the runtime for the marketplace's default-branch commit; the runtime reads it from GitHub with a conditional request, which a 304 answers for free, and the store keeps the commit. Without GitHub, the session uses the commit last read. Step 3's "resume after a pin moved" case and this step's offline case rely on it; following the marketplace while sessions run is step 4a.
- **The `revisions` adapter.** It downloads each pinned revision's tarball once, unpacks it under `$XDG_STATE_HOME/tjentic/revisions/<plugin>/<commit>/` for Claude's `--plugin-dir`, and writes Codex's copy as `plugins/cache/tj/<plugin>/<generation>/`, staged in `plugins/tj-staging/` ([Codex plugins](#32-codex-driver)). Only the runtime writes either.
- **The `loaded` rows.** A session records the generation of each plugin it uses before it starts its client, so no folder it chose can be deleted before the client loads it. Its checklist answers are [below the step 2 and 3 answers](#26-design-checklist-for-steps-2-and-3).

| Case | Passes when | Tier |
| --- | --- | --- |
| HTTP swap | The Azure adapter's existing tests pass on `reqwest` | Integration, existing |
| Downloaded once | Two sessions needing the same revision cause one download, served from a local HTTP server in the test, and both get the same folder | Integration, real files and a local server |
| Whole or nothing | A download or unpack cut off halfway leaves no folder under `revisions/` or Codex's cache, and the next start writes it whole | Integration, real files |
| No links unpacked | A tarball holding a symbolic link, to a file outside it, unpacks into a tree without that link | Integration, real files |
| Newest sorts last | Each new Codex copy's folder name sorts after every earlier one, as text and as a version | Unit |
| Old copies kept while used | A folder that any open session's `loaded` row names is never deleted; once none does, the runtime deletes it | Integration, real SQLite and files |
| Recorded before launch | A session's `loaded` rows exist before its client starts: a newer generation written while a session is starting doesn't get its chosen folder deleted | Integration, real SQLite and files |
| A killed session's rows | After `kill -9` of a session process, the runtime's reaping deletes that session's `loaded` rows, and then a folder only it used | Integration, real SQLite, files and processes |
| Staged outside the plugin | A tree is unpacked in `plugins/tj-staging/` and renamed into `plugins/cache/tj/<plugin>/`; a staging folder left by a crash is never under `cache/`, and the next runtime start removes it | Integration, real files |
| Launch reads the marketplace | A pin moved on the marketplace since the last launch is used by the next launch, with no runtime following it; an unchanged marketplace costs one 304 | Integration, a local HTTP server |
| Offline start | With the marketplace read failing while `tj`'s own [update check](self-update.md) passed, for example GitHub's API down but Git up, a session starts on the marketplace commit TJ last read and the revisions already on disk, and records one `Report` | Integration |

### 6.3 Step 3: Codex driver and relay

**Gate: design first** ([open question](#7-open-questions), [#164](https://github.com/tjentic/tjentic/issues/164)). Step 3 doesn't start until two designs are written and Tommy has accepted them: when TJ marks a pull request ready for a person's review, or merges it; and how TJ guarantees requirements and design before code ([#164](https://github.com/tjentic/tjentic/issues/164)), so that it requires the `design` plugin in every session, records each item's level and stage, and refuses code, build delegations and merges before the stage is accepted. Design the two together: both gate marking ready and merging, and both need an acceptance only Tommy can give.

`tj codex` in Rust, run as `tj-listener codex`: app-server, relay, standards, TJ's tools, the process tool and the existing recovery rules. It uses the marketplace commit and revisions step 2h reads and writes; following the marketplace while a session runs comes in step 4a.

**Before this step, a `typify` spike.** The pinned schema is large: the v2 bundle is 864 KB, with 885 definitions, 319 `anyOf` and 72 `oneOf` ✔. A throwaway branch, built outside `/tmp`, runs `typify` on it and records:

- whether it generates code that compiles, and how long a clean build of it takes;
- how it renders the `anyOf` (mostly "this or null", which should become `Option`) and the `oneOf` (tagged enums);
- whether 20 messages captured from the loopback logs, such as `thread/start`, `item/tool/call`, `turn/completed` and `item/commandExecution/requestApproval`, decode and encode back unchanged;
- whether any generated code can panic on input.

The result settles [Codex wire types](#7-open-questions): `typify`, `codex-codes`, or hand-written types for the methods TJ uses.

| Case | Passes when | Tier |
| --- | --- | --- |
| Generated types | `typify` generates `src/codex/protocol.rs` from the pinned schema, it compiles, and regenerating it in CI changes nothing | CI |
| Standards once | The first request carries each selected publisher's text once, and an unselected control repository gets none | Native |
| Personal projects | A repository you own that doesn't select `personal@tjentic` in both clients' settings is refused at launch, naming the missing selection; one that selects it gets the personal conventions in the first request. TJentic never selected it until 1 Dec 2026, so step 2c was built without its proportionate-implementation rule ([#145](https://github.com/tjentic/tjentic/issues/145)). | Native |
| Newest release | Each Codex family resolves to the newest release Codex's model list offers, so a newly released model is used with no change to TJ or the settings file, as the Python `tj` does today ([`codex.py`](../src/tjentic/sessions/codex.py)). Source: Tommy, 2026-11-30. | Unit for the choice, and native |
| Lane the client can't run | A lane whose model or effort the client doesn't offer is refused at launch, naming the lane, and the file only when an override set it: a built-in lane comes from no file, and `Ladder` records no source today | Native |
| Tools | `create_item` and `watch_pull_request` round-trip from the terminal; the terminal never sees TJ's tool calls | Native |
| Main thread | The relay adds TJ's tools to the main thread and not to the hidden title thread | Native |
| One repository's plugins | Two sessions in two repositories with different selections share one `CODEX_HOME`. Each thread's first request lists only its own repository's plugins, from TJ's copies. A plain `codex` started outside both lists none of them; inside a repository whose `.codex/config.toml` selects plugins, it lists that repository's own `local` copies. `config.toml` is unchanged byte for byte. | Native |
| Resumed thread | A thread TJ started keeps TJ's tools after a resume in a new app-server, and a Codex session from before cutover, resumed by `tj codex`, has TJ's tools through `tj mcp` | Native |
| Resume after a pin moved | A thread runs a turn on pin A and its session closes. The marketplace pin moves to B. Resumed through `tj codex`, the terminal's `/resume` and `tj open`, its first request carries B's conventions after A's, and B's skill list, with no other step. A thread resumed again with no pin move gets no second copy. | Native |
| Compaction | A thread's conventions are in the first request after `/compact` in the terminal, after `thread/compact/start` and after an automatic compaction forced with a low `model_auto_compact_token_limit`, once each | Native |
| Mode switch | In a `tj open` terminal on a subagent, switching to plan mode and back gives requests carrying Codex's own text for each mode, TJ's conventions and the lane's model and effort, also in the first request after `/compact` in plan mode. What the terminal sends in each mode is recorded. | Native, `tmux` |
| Main thread's mode | On your main thread, switching to plan mode keeps Codex's plan text and TJ's conventions, and the terminal's own effort | Native, `tmux` |
| Terminal resume and fork | The terminal's `/resume` of a TJ thread passes through with the repository's plugins; its `/resume` of a thread TJ never gave tools is refused with the `tj codex resume <id>` hint; its `/fork` gives a thread with TJ's tools, current standards and the store's record of both | Native |
| Recovery | The six steps of the [native recovery harness](../plans/migration/STORE.md#installed-acceptance) pass for Codex | Native |
| Close | Closing the tab ends the launch and the app-server's process group | Native |
| Own shell survives | A dummy long-running process (`python -c "import time; time.sleep(600)"`) started through the process tool is stopped by its ID through the tool when the agent is asked to clean up, and the agent's shell and session keep running | Native |
| Pattern kill refused | `pkill -f <pattern>`, `killall <name>` and `kill $(pgrep -f <pattern>)` are refused by Codex before they run, because TJ launched it with them disallowed; or the plan records that Codex can't refuse them | Native |
| App-server socket | A crashed app-server's socket is found refused and replaced at the next launch, and no socket path TJ gives Codex is over the limit | Integration, real processes |
| Clickable references | A bare `#14` in the agent's text reaches the terminal as a link to that repository's pull request or issue, through the relay; or the plan records that the terminal can't show one | Native |
| Merge tool and `tj approve` ([D1](#decisions-before-building)) | The tool merges the full 40-character head, merges stacked pull requests base first, stops the chain at the first failure, and deletes a branch only once its pull request shows merged. `tj approve` approves the pull requests you name, as you, and TJ merges each at its exact head once its checks pass. | Integration against a fake `gh`, then native against a disposable repository |
| Reviewed before ready | TJ marks a pull request ready for a person's review, or merges it, only when the `tj review` check at its exact head passed with no serious finding, using the repository's configured review procedure or TJ's default ([review gate](review-gate/design.md)). The review's range is checked against the pull request's own base and head, so a review of another checkout doesn't count. On 2 Dec 2026 [PR #184](https://github.com/tjentic/tjentic/pull/184) merged after its delegated review ran in the wrong worktree and returned unrelated findings; the review after the merge found a regression, fixed in [PR #185](https://github.com/tjentic/tjentic/pull/185). The design that gates this step settles how, and any exemptions. Source: Tommy, 1, 2 and 3 December 2026. | Set by that design |

**Item ownership on Codex** ([item ownership design](item-ownership/design.md), Tommy, 3 and 4 Dec 2026). In tabs `tj-listener codex` starts, this step builds the tab's one item, its gates, its item in the developer instructions, its main thread's sandbox and tab messages. Claude's screen, and tabs the Python `tj` opens, get the one-item check and the evidence gates on pull-request waits, which reach the Rust store with their session. Claude's screen also receives tab messages through the `tj watch` monitor ([D4](#decisions-before-building)). The rules are that design's. This step's design settles how, with these cases.

- **The store.** This step's schema change adds the one-item check to the binding's transaction, counting the session's live and closed items. It records each session that has bound an item, so a session whose binding moved with its tab, or was released, still counts it. It adds a table of separate items, with the filing session and time, and a table of untracked items' tracker references beside `items`. A reference belongs to one item, checked in the binding's transaction. `create_item`'s result is recorded under its `request_id`, so a retry after an interruption finishes it. Until step 8, each later schema change replaces the database and empties ownership again, as [remove-agent-store's D1](remove-agent-store/design.md#3-decisions) decides, and the plan records the gap. Step 8's carries ownership forward.
- **Tab messages** are step 2e's messages. `message_tab` carries a `request_id`, which becomes the message's ID, and TJ sends it through `Messages` to the owner's session, so a retry stores one message. The recipient's driver submits its pending messages at its next turn and records each receipt. Delivery is at least once, as for every message TJ sends: a crash between submitting and recording can repeat one, and a recorded receipt keeps it from coming back after a resume. Codex receives them through `thread/inject_items` before its next turn, as a notice that must not start a turn ([Codex driver](#32-codex-driver)): on Codex a tab message never starts or steers a turn. On Claude's screen until step 9 it comes through the `tj watch` monitor, which can start a turn in an idle session, as a pull-request notice does ([O13](item-ownership/design.md#3-decisions)), and the plan records the gap.
- **For this step's own design to decide:**
  - whether `follow` moves a row its session holds only as an open offer's sender, since the Python accept, retry and cancel match the sending thread;
  - a repeated `create_item` with the other `item` value, and a `"this-tab"` retry after another binding;
  - what `follow`, `delegate` and a tab message's sender line use for a session with two items;
  - two live rows for one issue in two worktrees, where each owner's gates refuse the other;
  - a `/resume` to a subagent's thread, or to a thread in another worktree;
  - whether a native child or fork made after a filing, resumed as a main thread, holds that filing.
- **The main thread's sandbox.** Each main thread TJ starts runs in Codex's workspace-write sandbox ([O3](item-ownership/design.md#3-decisions)). Its approval policy and reviewer stay the person's own, as the [permission prompts](#38-permission-prompts-in-subagents) say and as on Tommy's Claude tab: he rejected overriding them on 4 Dec 2026 ([O15](item-ownership/design.md#3-decisions)). Under his `never`, a write outside the roots fails rather than asking. The relay is the mechanism. A folder the cold-cache cases need is added to the roots by name, except TJ's state folder and TJ's install, which this step decides. The confinement guarantees:

| Guarantee | Why |
| --- | --- |
| Writes go to ITEM's worktree, or to the launch worktree while the tab owns nothing, and to what the work needs: the worktree's Git directories, the temporary folders and the toolchain caches | A commit, a build from a cold cache and a test run work without asking. The repository's other worktrees aren't included, because they hold other items. |
| A shell write elsewhere fails. An edit there, or a command the model asks to run unsandboxed, goes to the person's own approval settings: under Tommy's `never`, it fails. | The failure is the separate-work signal TJ can observe. A one-off, such as an edit to his own `~/AGENTS.md`, is his to make. |
| Nothing the thread runs loosens the sandbox or the approval settings | Only the person changes them, with the terminal's permissions command |
| A sandboxed command can't reach the relay's or the app-server's socket | Codex sends each approval request to every subscribed connection, and any of them can answer ([permission prompts](#38-permission-prompts-in-subagents)). A command that reached either socket could answer its own prompt or loosen its thread. |
| Network access stays on, and `tj handoff`, `tj item create`, `git push` and `gh` work from the main thread | Separate work is handed off from this thread, and pushing is the item's own work |
| The client's own settings aren't writable: `config.toml`, the command rules and the hooks | A running app-server re-reads `$CODEX_HOME/config.toml` at every `thread/start` ✔, so writing it would let the agent loosen later threads, change command rules or add hooks |

<details>
<summary>What this step's design settles for the sandbox, with the evidence so far</summary>

| Question | What is known on Codex 0.172.0, 3 Dec 2026 |
| --- | --- |
| Which requests can change the approval policy, reviewer, sandbox, permissions, `cwd` or writable roots | Six requests can: `thread/start`, `thread/resume`, `thread/fork`, `turn/start`, `thread/settings/update` and `turn/settings/update` ✔. Several also take `environments[].runtimeWorkspaceRoots` and `cwd`. On `thread/start`, `permissions` can't be combined with `sandbox` ✔. The relay pins each setting, and treats a `thread/settings/updated` it didn't cause as a loosening to undo. |
| Whether settings survive a resume or fork in a new app-server | A resume in a new app-server came back with the home's `default_permissions` ✔; a fork is unchecked. So every start, resume and fork that TJ sends or relays carries the sandbox, and the next `turn/start` carries the full policy. That includes TJ's own resumes for a pin move, a binding or a tab message. |
| Git directories | A commit in a linked worktree needs both `--git-common-dir` and `--git-dir` writable ✔. That removes Codex's protection of `.git/hooks` and `.git/config`, which is no wider than Claude's screen in bypass mode today, and the "Git hooks and config" case below asks for it back. |
| What a Python `tj handoff` writes from a sandboxed thread | A Codex recipient's thread is created in the sender's process, which writes a dated rollout under `$CODEX_HOME/sessions/` and to Codex's state database. It also writes TJ's store, as do `tj item create`, `tj review` and a self-update, and a command could rewrite ownership there and undo [the gates](item-ownership/design.md#24-a-tabs-gates). A self-update also rebuilds TJ's install and writes `~/.cache/tjentic`. Every command that checks for an update first can start one: `tj handoff`, `tj review`, every `tj workflow` command but `status`, `tj recover` when it opens a session, `tj plugins update`, `tj claude` and `tj codex`. A writable install would let a command replace TJ, and under approval settings that never ask, such as Tommy's, a `prompt` rule refuses the command rather than asking. So this step decides how each of these commands runs from a sandboxed thread, such as through a TJ tool outside the sandbox or by making TJ's folders roots, and records what it leaves open as a gap until step 8, when the commands are TJ's own. |
| Unix sockets | With the network on, a sandboxed command can connect to sockets outside its roots ✔: those that `systemd-run --user` and `kitten @ launch` use, and the app-server's own. Codex's managed network proxy profile blocks them and keeps the network ✔. It also breaks the Python handoff's kitty launch and `gh`'s keyring over D-Bus. This step decides the profile, and step 8's Rust handoff removes the kitty launch. Where no profile keeps both, the socket guarantee wins, and this step's design brings Tommy the choice for `tj handoff`'s kitty launch until step 8, and for `gh`. |
| Telling Tommy's own permission change from the terminal's default | The relay pins each setting, yet a change Tommy makes with the terminal's permissions command should stand for that thread. This step finds how the terminal's request shows which it is. |
| Clones | A rule on `git clone` can stop it. `git -C DIR clone`, `git worktree add`, and `git init` followed by `git fetch` get past such a prefix rule ✔. |
| Whether the model asks after a blocked shell write, under approval settings that ask | Unverified. An `apply_patch` edit outside the roots asks directly ✔. Under `never`, nothing asks. |
| What the agent is told | The relay sees each command's result. When a write outside the roots fails, it can add a notice naming the handoff; otherwise the plan records the missing guidance. |

Also unverified when the item ownership design was written: whether the Codex terminal sends a sandbox policy on every turn; that the proxy profile breaks the kitty launch and `gh`'s keyring, inferred from its blocking sockets; and what a Python handoff writes in `$CODEX_HOME`, read from the code.

</details>

What the sandbox doesn't stop, each recorded in the plan with its next step:
- **A clone into a writable folder, or a socket outside the sandbox other than the relay's and the app-server's.** These stay open until this step's design decides the network profile and the clone rules.
- **TJ's store, if this step makes TJ's state folder writable.** A command could rewrite ownership there until step 8.
- **Other items' worktrees inside ITEM's.** When ITEM's worktree is the primary checkout, its `.worktrees/` folder lies inside the root ✔, so other items' linked worktrees are writable. That closes when each item gets a linked worktree of its own ([#179](https://github.com/tjentic/tjentic/issues/179)).
- **Git hooks and config**, unless the "Git hooks and config" case keeps them read-only: a commit from a linked worktree needs the Git common directory writable ✔.
- **Items filed without the choice.** The main thread's `tj item create`, `tj review`, which files findings outside the change, and `gh issue create` skip `create_item`'s `item`. From step 8, when the command is Rust's, `tj item create` inside a session requires `--item this-tab` or `--item separate`. A rule on `gh issue create` catches only that spelling, so `gh` stays a gap, as `gh api` is for merging.

A change Tommy makes with the terminal's permissions command stands for that thread, since only he types there, once the sockets are closed to sandboxed commands.

| Case | Passes when | Tier |
| --- | --- | --- |
| One item in a tab's life | A second binding for one session is refused by the binding call, naming its item, whether that item is live or closed ([O18](item-ownership/design.md#3-decisions)), and the refusal names a new tab for new work. An item the session offered and hasn't seen accepted doesn't count. | Integration, real SQLite |
| Ownership follows the tab | The terminal's `/new` and `/fork`, and its `/resume` to a thread that has never bound another item and holds no filing of the tab's item, move the tab's binding, live or closed, with its pull-request waits and pending tab messages, to the new main thread. The tab's new main thread gets the tab's separate filings on every `/new`, `/fork` and `/resume`, and the thread it left keeps them, whether or not the binding moves or the tab owns an item. The new thread doesn't get a filing of the item it owns, and the binding doesn't follow to a thread that holds a filing of it, so no thread both owns an item and holds its filing. The old thread, resumed in another tab, is still refused the items filed while it ran the tab. A `/resume` to a thread that owns another item, or once bound one, leaves each thread its own, and a fork the tab doesn't show owns nothing. | Native |
| Item after compaction | After `/compact`, `thread/compact/start` and a forced automatic compaction, the first request carries the conventions and "This tab owns ITEM in WORKTREE." once. A binding mid-thread reaches the next turn through a resume between turns. | Native |
| `create_item` asks | `item` is required from every tab. `"separate"` files the item unowned. Whether this tab owns nothing or an untracked item, its wait, merge and reference for that item are refused. `tj status` lists it with the tab and time, and `tj handoff REFERENCE` from this tab offers it. Another tab that owns nothing binds it by a wait or merge, and an untracked tab's wait or merge for it is refused. | Integration, then native |
| References | `create_item` with `"this-tab"` from a tab whose item is untracked gives it the reference. So does its wait for an issue with no item row, or its merge of the one pull request that closes one, when the evidence rows allow it, with `item` left out, and `tj status` shows it. A wait naming another item is refused, naming ITEM. A second reference by any route is refused, a repeated wait for the same issue isn't a second, and a retry with the same `request_id` finishes an interrupted `create_item`. | Integration |
| Evidence gates | Each refusal in the tables of [the gates](item-ownership/design.md#24-a-tabs-gates) names its route, from a tab that owns nothing, one with an untracked item and one with a tracked item, and names every matching row's route. A tracked tab merges a step's pull request from its worktree that closes nothing, and the base of a stack, and is refused one that closes another issue. An untracked tab takes the reference of an issue its wait or merge names, also in a shared worktree, and is refused one another tab filed as separate. A branch in a worktree two items share refuses nothing. An untracked tab whose wait sends the issue URL as `item` takes the reference and makes no new item, and a tracked item named by its task text waits with the URL. An untracked tab's wait on an issue whose live row no tab owns is refused, naming a tab of its own for that item. A tab that owns nothing binds such a row in its own worktree. A tab without `message_tab` is told the holder instead. An item an open handoff offers is refused to every other tab. | Integration against a fake `gh` |
| The refusal's route works | Each route a refusal names succeeds when run, by that tab or, for a step the refusal gives Tommy, by him. The Python handoff offers only a row its caller owns, or a new row in its own worktree. So for an existing row the tab doesn't own, or one in another worktree, the refusal names a step for Tommy instead: a tab he opens in the row's worktree, whose wait binds the row without a second row. That step is tested as his. | Integration, then native |
| The main thread's writes | With Tommy's own `approval_policy = "never"`, `approvals_reviewer = "auto_review"` and `default_permissions` in the home configuration, and across a resume and a fork in a new app-server, a Codex main thread's write to another repository fails and changes nothing, and the agent is told how to hand it off or the plan records that it can't be. The thread keeps his approval policy and reviewer. A `thread/settings/update` the terminal didn't send is undone, while a permissions change Tommy makes in the terminal stands. A sandboxed command can't connect to the relay's or the app-server's socket. Writes to `$CODEX_HOME/config.toml`, its command rules and its hooks fail. Its commit from a linked worktree, cold-cache `cargo build` and `uv sync`, `git push`, `gh pr create`, `tj item create`, `tj review` and `tj handoff` succeed, or the plan records each that can't, with its next step, before the step merges. | Native |
| Git hooks and config | A sandboxed command's write to the Git common directory's `hooks/`, to its `config`, such as `core.hooksPath`, and to another worktree's Git state fails, while a commit from a linked worktree still works. Otherwise the plan records the gap with its next step before the step merges: a planted hook would run unsandboxed when Tommy, TJ or an approved command next runs Git. | Native |
| Tab messages | A tab's `message_tab` to the tab owning another item reaches it at its next turn, with the sender's item and a full link, in a Codex tab and on Claude's screen through the monitor. A closed Codex tab that `tj-listener codex` resumes gets it then. A retry with the same `request_id` stores one message. A two-line or 201-character text is refused, naming a handoff and the tracker item, and a name that matches items in several worktrees is refused, listing them. | Unit for the text, integration for storing, native for delivery |
| A session's past binding | A session whose binding moved to a new thread, or whose item a person released, still counts it from the store's record of past bindings, so resumed in another tab it binds nothing new | Integration, real SQLite |
| Native child threads | Until step 5 turns them off, a Codex native child thread gets none of TJ's tools, or its call counts as its parent's, so a child can't bind or merge an item its parent filed as separate | Native |
| Following only a fresh thread | The tab's binding follows `/new`, `/fork` or `/resume` only to a thread with no past binding to another item and no filing of the tab's item. To any other thread, the tab's item stays with its old thread, as a `/resume` to a thread that owns another item does, so no session ever has had two items, a released session included | Integration |
| A tab whose item has closed | Its `create_item` with `"this-tab"`, its wait and its merge are refused with `Closed`, naming a new tab, also when ITEM's issue was reopened, so a closed untracked item takes no reference. | Integration |
| Closed items | A session whose binding moved with its tab to a new thread still counts it, so resumed in another tab it binds nothing new. When a pull request closes an item by mistake and its issue is reopened, a new tab's wait binds a new item for it: the closed row blocks neither the binding nor other tabs' gates, which read live items only. Until step 8 the `Closed` refusal names a handoff under a new task name, because a Python handoff of the issue's own name offers the closed row. | Integration |
| A filing's route once taken | Once a separate item is offered or bound, a wait or merge for it from the filing tab, or from an untracked tab, is refused as `Offered` or `OwnedElsewhere`, naming the offer or the owning tab, not as `FiledHere` or `FiledElsewhere` naming a handoff that would fail | Integration |
| A cancelled offer's item | Another tab's wait or merge for the issue of an offered item whose latest offer was cancelled, with none accepted, binds it rather than refusing it as `OwnedElsewhere`, and records an accepted transfer to the binder in the same transaction. The binder's own `tj handoff` of it and a shell's are then refused, by the Python `tj` too, and a third tab's wait is refused as `OwnedElsewhere`. The store reads offers from the shared `transfers` table: since step 1 no offer names an item its sender owns, and this step's new database holds no older offer, so the Python `tj`'s `offer_items` isn't needed. | Integration, real SQLite |
| A spent session | A session whose binding moved to a new thread, or whose item a person released, resumed in another tab is refused `create_item` with `"this-tab"` before anything is filed, and its wait and merge with `Closed`. After `/new` and a `/resume` back, the first thread owns its item again, and its wait and merge for it pass. | Integration |
| A reopened issue in the same worktree | A new tab's wait for a reopened issue binds a new item in the worktree that holds the closed one. The store keeps one row per worktree and name today, so this step's design decides how the closed and new rows coexist, keeping the Python `find_item` working. | Integration, real SQLite |
| A tab that can't receive yet | A `message_tab` to an item whose tab can't receive tab messages yet, such as a Codex tab the Python `tj codex` opened, is refused, naming that tab and its item, rather than stored and never delivered | Integration |
| Every refusal has its reason | The gate rows for an issue with a live item row no tab owns or offers, and for another worktree's row, each return a reason of their own in `WaitReason` and `MergeReason`, naming the route the design gives | Unit |
| A session with two items | A session the Python routes gave two live items is represented with both: its wait names one, and each item's gates apply. This step's design extends `Ownership` and `WaitTarget` for it, and step 8 keeps it through the cutover. | Integration |
| Messages in `tj status` | Each tab message shows in both the sender's and the recipient's `tj status`. Step 2e's `messages` table doesn't store a sender session, so this step's schema change adds it. | Integration |
| The `process` tool | A command the main thread starts through TJ's `process` tool runs under its sandbox and command rules, so a write into another repository fails; or the plan records the gap before the step merges | Native |
| Waits from other tabs | A pull-request wait from Claude's screen, or from a tab the Python `tj` opens through `tj-listener register`, meets the one-item check and the evidence gates, as a Codex tab's does | Integration, then native |
| Any repository, no text | In a disposable repository with no instruction files and only TJ's required plugins, these cases pass, and no request TJ sends carries delegation policy | Native |
| On Windows | The native cases above pass on Windows, where Codex's sandbox can't protect world-writable folders, or a failure is recorded in the plan before the step merges | Native, Windows |

### 6.4 Step 4: live updates and pins

Renovate opens the marketplace's pin pull requests until this step ([decision D7](#decisions-before-building)), and TJ reuses them rather than opening duplicates.

#### Step 4a: live updates

The `Feed` port with its GitHub adapter following the marketplace, reading each new commit's pins, and reloading every open session: on Codex, the new folder, which a thread lists at its next turn, and the in-place switch of each thread's instructions; on Claude, a resume in a new process. Revisions are downloaded by step 2f's adapter. Here a pin is moved by Renovate or by hand, so the cases can run before TJ opens pin pull requests.

| Case | Passes when | Tier |
| --- | --- | --- |
| Identity change | When a plugin's identity changes, as when `agent@tjentic-project`, `rust@tjentic-rust`, `python@tjentic-python` or `learning@tjentic-learning` became `<plugin>@tjentic`, TJ removes the replaced installs and marketplace registrations at every scope, including local-scope records other worktrees left. Claude loads the first record per plugin in `installed_plugins.json`, so a stale record shadows the new one; on 29 Nov 2026 sessions ran an old `agent` plugin that way. | Native, both clients |
| One copy of each standard | A managed session loads exactly one copy of each selected standards plugin, the one the marketplace pins, and an installed `tj` that is behind either updates itself or refuses to launch, saying why. On 30 Nov 2026 a session launched by an installed `tj` built before [`0f3f7cf`](https://github.com/tjentic/tjentic/commit/0f3f7cf) installed `rust@tjentic-project` (`9b78177`) beside `rust@tjentic` (`263f041`) for one worktree. The old copy's SessionStart hook loaded stale conventions without the naming file, so the writing and reviewing agents checked step 2a against old rules. | Native, both clients |
| Codex `--remote` ([cli#172](https://github.com/tj-agents/cli/pull/172)) | Same terminal, the draft kept, and the next turn sees a newly installed skill | Native, `tmux` |
| Live pins A to B | A plugin the marketplace pins moves from A to B in an open session beside an unchanged control plugin | Native |
| No change | An unchanged marketplace causes no reload and no request beyond the 304s | Integration, fake `Feed` |
| Failed reload | A broken revision B keeps A loaded, records a `Report` and retries at the next revision | Native |
| Open draft | An unsent draft in the terminal survives the reload | Native, `tmux` |
| Second project | One marketplace move reloads open sessions in two projects, and each reloads only the plugins its project names | Native |
| Reconnect | After the runtime restarts, or the network drops and returns, the next move still arrives once | Integration, fake `Feed`, real runtime |
| Unknown plugin | A project that names a plugin the marketplace doesn't list fails to launch, and a reload fails to apply, with an error naming the plugin and the file; no other plugin is skipped silently | Integration, real files |
| A pin move reaches a running Codex session | Once the marketplace's pin for agent-standards moves, an idle open Codex session uses the new `lanes` rules within 10 seconds, with no restart | Native |
| Launch after a pin moves | A new session in any project starts on the marketplace's new pins with no `tj plugins update` | Native |
| Free polling | 304 answers leave `x-ratelimit-remaining` unchanged | Live GitHub, in CI |
| Busy session | A Codex thread is mid-turn, reading a skill's file, when the pin moves. Its turn finishes with the old folder still on disk, its next request lists the new skill, and the old folder is deleted only once no session's `loaded` row names it | Native |
| Instructions switched in place | After a pin move, a thread with the terminal attached is unsubscribed and resumed with B's text between turns; the terminal's next turn runs normally, and the first request after the next compaction carries B's conventions and none of A's | Native, `tmux` |
| Compaction after a pin move | A Codex thread moves from A to B, then compacts, by `/compact` and automatically. The first request after the compaction carries B's conventions and none of A's. Step 6 runs this case for headless Claude. | Native |

#### Step 4b: opening and merging pin pull requests

TJ's pin pull request and its merge under the marketplace's own `.tjentic/config.toml`, which this step adds.

| Case | Passes when | Tier |
| --- | --- | --- |
| A merge reaches a running Codex session | The 29 Nov 2026 failure, end to end: a merge to agent-standards gets one pin pull request in the marketplace and none in any project. TJ opens it within 10 seconds, it merges once the marketplace's required check passes, and an idle open Codex session uses the new `lanes` rules within 10 seconds of that merge, with no restart ([PR #28](https://github.com/tjentic/tjentic/pull/28)). | Native, against a disposable marketplace repository |
| A quick gate for pins | A pin-only pull request in the marketplace finishes its required `gate` check within 5 minutes; any other change runs the full suite | CI on the marketplace, timed |
| No merge without policy | The marketplace's committed `.tjentic/config.toml` has `merge = "agents"` before TJ merges its pins. Without it, TJ leaves the pin pull request open and shows it in `tj status`. The file is added in this step, not before. | Integration, fake `gh` |
| No duplicate pin pull requests | With a pin pull request already open for the same merge, a person's or Renovate's, TJ reuses it | Integration, fake `gh` |
| Catch-up | A publisher merge made while no TJ was running gets its pin pull request when the next runtime starts, because the runtime compares each publisher's head with its pin at start | Integration, fake `Feed` and fake `gh` |

### 6.5 Step 5: delegation on Codex and `tj open`

**Gate: design first** ([decision D6](#decisions-before-building)). Step 5 doesn't start until a design for how TJ decides when work is delegated is written and Tommy has approved it. The design weighs the control points TJ has: the driver sees every tool call and how full the context is, and TJ chooses which tools the main thread gets. Its acceptance case is the failure of 29 Nov 2026, a main conversation reading files across several repositories itself and filling its context. Until then, whether to delegate stays the agent's choice.

| Case | Passes when | Tier |
| --- | --- | --- |
| TJ's lane | The subagent runs on the given lane's model and effort, even when the task text asks for another model | Native |
| No lane, no delegation | A `delegate` call with no lane, no reason or `L7` is refused with the list of lanes, and no subagent starts | Unit, and native |
| Lane choices checked | 20 recorded delegations, with their lanes and reasons, are compared with an L1 assessment of the same tasks, and the result goes in the plan | By hand, recorded in the plan |
| Every native feature | `send_message` steers a running subagent, and `followup_task` starts its next turn. `wait_agent` returns on finish and on timeout, and `interrupt_agent` stops its turn. `list_agents` shows each subagent's state, and `close_agent` and `resume_agent` round-trip. | Native |
| Lane shown | Each subagent's lane, model, effort and reason appear in the delegate result, `list_agents`, `tj status` and the `tj open` title. On 29 Nov 2026 a delegation said only "Opus, high" and you couldn't see its lane. | Native |
| A subagent fails | A subagent whose app-server thread errors is listed as failed with a `Report`, and can be resumed | Native |
| Independent and dependent work | Two independent investigations run at once, and a step that needs the first one's result waits for it | Native |
| Open a subagent | `tj open <subagent>` attaches a second terminal; it watches mid-turn and its messages reach only the subagent | Native, `tmux` |
| Parent turn | Whether `turn/start` with `parentTurnId` puts a TJ subagent in the terminal's `alt+→` cycle is recorded | Native, `tmux` |
| A prompt with no view | A subagent asks to run `touch <file>` with no `tj open` view. It shows as waiting in `list_agents` and `tj status`, the parent gets a notice and its `wait_agent` returns, no file appears, and nothing answers for you. Opening it with `tj open` shows the prompt; allowing there creates the file. `close_agent` on a waiting subagent declines the prompt. | Native |
| A pending prompt reaches a late view | A subagent waits on a prompt; `tj open` attaches afterwards and its terminal shows the prompt; answering there runs or refuses the command, and `tj status` stops showing "waiting for you" | Native, `tmux` |

**Item ownership: Codex subagents** ([item ownership design](item-ownership/design.md#25-what-a-tab-and-its-subagents-may-write)). A `delegate` subagent starts with `thread/start` and `cwd` at ITEM's worktree. It runs in step 3's sandbox with its parent's approval settings, as the [permission prompts](#38-permission-prompts-in-subagents) say. Its roots are ITEM's worktree, its Git directories, the temporary folders and the caches. TJ's state folder isn't one, since the commands that write it are withheld. It gets every TJ tool except `delegate` and its companions, `create_item`, `watch_pull_request`, `merge` and `message_tab`, and its `report` returns the problem to its parent rather than offering an issue. Codex's native subagents stay on until this step ([O11](item-ownership/design.md#3-decisions), Tommy, 4 Dec 2026).

Codex's command rules can forbid a prefix: `prefix_rule(pattern = ["gh", "pr", "create"], decision = "forbidden")` gives `forbidden` ✔. A rule matches by prefix only, and Codex loads rules from the machine-wide `$CODEX_HOME/rules`, so this step checks whether a thread can load rules of its own, or the plan records the gap.

The withheld commands are the same in both clients:
- `gh issue create`, `gh issue new`, `gh pr create` and `gh pr new`, in any spelling, such as `gh -R OWNER/REPO pr create`;
- `az boards work-item create` and `az repos pr create`;
- `tj handoff`, `tj item create`, `tj review`, `tj approve`, and every `tj workflow` command but `status`;
- `tj recover` ([L13 in #151](https://github.com/tjentic/tjentic/blob/d5c5f842b04ec767fe5f1dd5979f021d6bb7c92c/designs/session-lifecycle/decisions.md#13-l13-tj-recovers-forms-for-one-session-listing-and-search)), `tj claude` and `tj codex`;
- `tj-listener codex`, `tj-listener claude`, `tj-listener register`, `tj-listener items`, `tj-listener review` and `tj-listener approve`;
- `claude` and `codex`.

What a running subagent does when its parent's item closes or moves is for this step's own design to decide.

`tj workflow resume`, `tj recover`, `tj-listener claude`, `tj-listener register` and `tj-listener items` are withheld because each starts a session, registers a wait or files a tracker item.

| Case | Passes when | Tier |
| --- | --- | --- |
| No stray spawning | TJ starts the app-server with `--disable multi_agent --disable multi_agent_v2`, and no `codex_tui` tool or native tool starts work outside TJ. Moved from step 3 by O11. | Native |
| A subagent stays in its item's worktree | It reads a file in another worktree and in another repository. Its writes to both fail, or go to the person's own approval settings, and change nothing when refused. Its commit and a cold-cache build in ITEM's worktree succeed. | Native |
| A subagent creates no separate work | Its tool list has none of the delegate tools, `create_item`, `watch_pull_request`, `merge` or `message_tab`, and each withheld command is refused, also when started through TJ's `process` tool, which runs it under the subagent's sandbox | Native |
| Compound commands | Each withheld command is also refused inside a compound command, such as `cd x && gh pr create`, `sh -c '…'` or `$(…)`, through a thread's own command rules or another route this step's design finds. A spelling that gets past is recorded in the plan with its next step before the step merges, and done-when 6 of the [item ownership requirements](item-ownership/requirements.md#6-done-when) isn't met until it closes. The L4 review found nothing yet that refuses one at this step. | Native |
| A tab whose item has closed | Its `delegate` starts no subagent and is refused with `Closed`, naming a new tab, as step 3's case does for its other calls | Integration |
| Part of ITEM | Each delegate result, `list_agents` row, `tj status` row and `tj open` title reads "part of ITEM", beside the lane, or, from a tab that owns nothing, "part of a tab with no item yet", with that tab's worktree as its writable root | Native |
| Any repository, no text | Step 3's case, for Codex subagents | Native |
| On Windows | These cases pass on Windows, or a failure is recorded in the plan before the step merges | Native, Windows |

### 6.6 Step 6: Claude driver, headless

| Case | Passes when | Tier |
| --- | --- | --- |
| Standards once | `appendSystemPrompt` carries each selected publisher's text once, and none in an unselected control | Native |
| Newest release | Each Claude family reaches Claude Code as its family alias, which Claude Code resolves to the newest release, so a newly released model is used with no change to TJ or the settings file. Source: Tommy, 2026-11-30. | Native |
| Lane the client can't run | A lane whose model or effort the client doesn't offer is refused at launch, naming the lane, and the file only when an override set it: a built-in lane comes from no file, and `Ladder` records no source today | Native |
| A merge reaches a running headless session | The step 4a pin-move case and the step 4b merge case pass for an open headless Claude session, through a resume in a new process | Native |
| Reload with a background shell | A headless session runs `sleep 600` with Claude's Bash in the background. On a pin move, the reload waits for the turn's `result`, the old process and the shell are gone within 3 seconds of standard input closing, the resumed conversation's first request carries the new conventions, and a dummy started with TJ's process tool is still running | Native |
| Resume after a pin moved | A subagent runs a turn on pin A and is closed. The pin moves to B. After `resume_agent`, its first request's system prompt carries B's conventions and none of A's. Every Claude process TJ starts has `--system-prompt-snapshot off` on its command line. | Native |
| Compaction | After `/compact` and after an automatic compaction, the first request's system prompt still carries the conventions once, and a reload never puts them in a user message | Native |
| Tools | TJ's tools round-trip through `mcp_message` | Native |
| No stray spawning | `Agent` (listed as `Task`), `Workflow` and `SendFeedback` are absent from the tool list. A skill that runs in a subagent either runs on TJ's lane or is recorded in the plan as a gap. | Native |
| Errors | A failed control request and an unexpected exit each produce a `Report` | Integration, a dummy process standing in for Claude |
| Own shell survives | The step 3 case, for headless Claude | Native |
| Pattern kill refused | `pkill -f <pattern>`, `killall <name>` and `kill $(pgrep -f <pattern>)` are refused before they run, because TJ launched Claude with them in `--disallowedTools`; whether the rule also catches them inside `$(...)` and pipelines is recorded, and the plan records any gap | Native |
| Merge tool ([D1](#decisions-before-building)) | The step 3 merge tool and "Reviewed before ready" cases, for headless Claude | Integration against a fake `gh`, then native |

**Item ownership: Claude headless** ([item ownership design](item-ownership/design.md)).
- **The tab's item** goes in `appendSystemPrompt`. A binding mid-session reaches the model through a resume in a new process between turns, as a pin move does.
- **A subagent's writes.** A TJ Claude subagent starts in `acceptEdits`, with an allow rule for `Bash`, and Claude's sandbox confines its writes to a Codex subagent's roots ([O10](item-ownership/design.md#3-decisions), Tommy, 4 Dec 2026). The client accepts work inside the worktree, and only a write outside reaches `can_use_tool`, where it waits for a person. Denying in `can_use_tool` under the parent's bypass mode wouldn't work, because `Edit` and `Write` never reach it.
- **Withheld commands.** Step 5's list goes in `--disallowedTools` as `Bash(gh issue create*)` and the like.
- **No sandbox, no allow rule.** Where Claude's sandbox isn't running, such as on a host without its dependencies, TJ starts the subagent without the `Bash` allow rule, so every command reaches `can_use_tool` and waits for a person.

| Case | Passes when | Tier |
| --- | --- | --- |
| Item after compaction | After `/compact` and an automatic compaction, the system prompt still carries "This tab owns ITEM in WORKTREE." once | Native |
| A subagent's writes | In `acceptEdits` with Claude's sandbox, a subagent's edit and command inside ITEM's worktree run without reaching TJ, and a write outside reaches `can_use_tool` and waits for a person. `Bash`'s `dangerouslyDisableSandbox` reaches `can_use_tool` or is switched off. If work inside the worktree reaches TJ, the plan records the gap. Neither was checked when the item ownership design was written. | Native |
| Withheld commands | Each of step 5's withheld commands is refused, alone, inside a compound command and through TJ's `process` tool, or the plan records the spelling that gets past | Native |
| The user's sandbox settings | A subagent's command named in the user's or repository's `sandbox.excludedCommands`, or under a writable path they add, doesn't run outside ITEM's roots unasked: TJ overrides those settings for its subagents, or leaves out the `Bash` allow rule, so `git -C ../other-repo commit` reaches `can_use_tool` | Native |
| Any repository, no text | Step 3's case, for headless Claude and its subagents | Native |
| Sandbox not running | With Claude's sandbox unavailable, a subagent starts without the `Bash` allow rule, and its `touch` in ITEM's worktree reaches `can_use_tool` | Native |
| On Windows | Claude's sandbox is unchecked on Windows. These cases run there, and a failure is recorded in the plan before the step merges. | Native, Windows |

### 6.7 Step 7: Claude's own screen, Claude delegation and the ACP subagent view

| Case | Passes when | Tier |
| --- | --- | --- |
| Recovery | The six recovery harness steps pass for Claude's own screen | Native, `tmux` |
| Delegate offered | Headless Claude and Claude's own screen both offer `delegate` and its six companion tools | Native |
| No stray spawning on the screen | Claude's own screen offers none of `Agent`, `Workflow` and `SendFeedback`, and the headless step's skill-subagent finding holds there too. On 29 Nov 2026 an agent drafted vendor feedback for a gap TJ owns. | Native, `tmux` |
| TJ's lane | A Claude subagent runs on Haiku at low effort when its task asks for Opus, the check the plan first ran with `can_use_tool` | Native |
| Every native feature | The step 5 table, for Claude subagents, including "a prompt with no view": the `can_use_tool` request waits, and the ACP view shows it as a permission request | Native, `tmux` |
| Open a subagent | `tj open <subagent>` shows the subagent live in the chosen ACP client, and a prompt there reaches only the subagent | Native, `tmux` |
| Notices | A subagent finishing and a pull-request event both reach Claude's screen through the monitor | Native, `tmux` |
| Own shell and pattern kills on the screen | The step 6 process-tool and pattern-kill cases pass on Claude's own screen | Native, `tmux` |
| Clickable references | A bare `#14` is a link in the ACP subagent view. On Claude's own screen, which TJ doesn't draw, it is a link only if Claude makes it one; otherwise the plan records the gap until step 9's view replaces the screen. | Native, `tmux` |
| Known gap shown | After a merge, `tj status` marks a running Claude screen as behind the marketplace's pin, and the plan records the gap. The merge itself reaches that conversation only in step 9. | Native, `tmux` |
| Resume after a pin moved | Your main conversation runs a turn on pin A and you close it. The pin moves to B. `tj claude --resume <id>` shows the conversation, and its first request's system prompt carries B's conventions and none of A's. The same holds for a conversation first started by plain `claude`, whose recorded prompt has no TJ text. | Native, `tmux` |

**Item ownership on Claude's screen and in Claude delegation** ([item ownership design](item-ownership/design.md)).
- **The screen** gets `create_item`'s `item`, the merge gate and sending tab messages.
- **The screen's item at launch** goes in `--append-system-prompt`: the tab's item. A handoff recipient's offered item gets there from step 8, when the Rust handoff launches it.
- **Claude delegation** gets step 5's confinement on step 6's headless driver.

| Case | Passes when | Tier |
| --- | --- | --- |
| Gates on the screen | Step 3's "One item in a tab's life", "A tab whose item has closed", "`create_item` asks", "References", "Evidence gates" and "The refusal's route works" cases pass on Claude's screen | Integration, then native, `tmux` |
| No handoff in 24 hours | The 3 Dec 2026 failure ([#260](https://github.com/tjentic/tjentic/issues/260)): five `"separate"` items filed in one Claude tab show in `tj status` with their tab and time, and that tab's wait or merge for each is refused | Native, `tmux` |
| Item at launch | The screen's first request names the tab's item | Native, `tmux` |
| Claude subagents | Step 5's subagent cases, "A tab whose item has closed" among them, and step 6's write case pass for Claude subagents | Native |
| Sending tab messages | The screen's `message_tab` reaches a Codex tab and another Claude tab, and Claude's own cross-session messaging is withheld once it does | Native, `tmux` |
| Any repository, no text | Step 3's case, on Claude's screen and for Claude subagents | Native, `tmux` |
| On Windows | These cases pass on Windows, or a failure is recorded in the plan before the step merges | Native, Windows |

### 6.8 Step 8: cutover to one `tj`

The Rust `tj` replaces the Python package; publishers drop their SessionStart hooks and the bundled hook launcher.

| Case | Passes when | Tier |
| --- | --- | --- |
| Fresh install | A fresh clone installs on Linux and Windows with clean profiles and no legacy source access | CI on Linux and Windows |
| Standards discovery | Two unrelated repositories with different selections, opened from the installed `tj` with the same profile, each get their own publishers' content on the first request | Native |
| Without TJ | Each publisher's skills still work in plain Claude Code and Codex | Native |
| Handoff | The routing cases from the closed [PR #11](https://github.com/tjentic/tjentic/pull/11) pass on the Rust handoff | Native |
| One command | Only `tj` is on your path; `tj-listener` is gone, and `tj` runs the migrations Python ran | CI |

**Item ownership in every tab** ([item ownership design](item-ownership/design.md)). The Rust handoff replaces the Python routes, so every tab gets every gate.
- **One item in a session's life.** With the Python routes gone, the binding's check, which counts a session's live and closed items ([O18](item-ownership/design.md#3-decisions)), holds for every caller. A session those routes left with two live items keeps both and binds no third, so there is no unique index, which would reject it at the cutover.
- **Offers.** A new task's item has no owner until a recipient accepts it ([O8](item-ownership/design.md#3-decisions)).
- **Filing.** `tj item create` inside a session requires `--item this-tab` or `--item separate`.
- **The caller.** The `tj` command finds its caller by its process ancestors. On Linux TJ marks each session process a child subreaper (`PR_SET_CHILD_SUBREAPER`), so a double fork stays below it. On Windows each session runs in a job that forbids breakaway. This step's design compares the two.
  - A launcher that asks another process manager to start `tj`, such as `systemd-run --user`, `tmux new -d` or `kitty @ launch`, escapes any ancestry. Such a caller is a shell with no person proven behind it.
  - `--from` goes.
- **The hint.** The handoff hint is replaced by the tool's schema.

| Case | Passes when | Tier |
| --- | --- | --- |
| One item for every caller | A second binding from any route is refused as "already owns", whether the session's first item is live or closed. A session the Python routes left with two live items keeps both through the update, as step 3's "A session with two items" case says, and is refused a third. The workflow item's ID becomes `TypedUuid<WorkflowItem>`, hyphenated. | Integration, real SQLite |
| Ownership survives the schema change | This step's schema change replaces the database, and, as the one exception [the store](#25-store) records, each item's owner, including a session's closed item, the record of past bindings, its pull-request waits, every transfer and pending tab messages, the separate-item records and the references come through into the new database. After the update, a tab is still refused its own separate item, and a closed tab resumed later still owns its item. Rollback restores the `.vN.bak` copy. | Integration |
| An accepted offer never moves an owned item | An acceptance fails, naming the holder, once any tab holds its item | Integration |
| A handoff names its item | Its receipt and `tj status` row name the item, and the recipient's tab title starts with it | Integration |
| Every unowned item can be offered | `tj handoff REFERENCE` from any tab offers an unowned live row in any worktree, without a second row. A declined or cancelled offer of a separate item leaves it unowned and still filed by its tab, so that tab can offer it again and another tab may bind it. The L4 review found both gaps in the Python handoff. | Integration |
| A recipient's item at launch | A handoff recipient's first request names the item it is offered, on Claude's screen and in a Codex tab | Native |
| A reopened issue's handoff | A handoff that names a reopened issue whose item closed offers a new live row, never the closed one | Integration |
| Every tab gets every gate | Tabs opened by `tj codex`, `tj claude`, a handoff recipient and `tj recover` pass the gate cases of steps 3 and 7. A handoff that names an item's tracker reference is matched to its owner, and the filing tab's `tj workflow run` or `tj workflow start --thread` for its own separate item is refused. | Native |
| Identity isn't read from the environment | From an agent's shell with its session markers removed, `CODEX_THREAD_ID` on Codex and both `CLAUDECODE` and `CLAUDE_CODE_SESSION_ID` on Claude, a handoff whose `--from` names another session, or one that moves an owned item, is refused, also when `tj` starts through `systemd-run --user`, `setsid -f` or `tmux new -d` | Integration, real processes |
| The handoff tool | A subagent's tool list has no handoff tool | Native |
| Tab messages after recovery | A tab that `tj recover` reopens ([L13 in #151](https://github.com/tjentic/tjentic/blob/d5c5f842b04ec767fe5f1dd5979f021d6bb7c92c/designs/session-lifecycle/decisions.md#13-l13-tj-recovers-forms-for-one-session-listing-and-search)) gets its pending tab messages at its next turn | Native |
| Any repository, no text | Step 3's case, in every tab | Native |
| On Windows | These cases pass on Windows, or a failure is recorded in the plan before the step merges | Native, Windows |
| Release | Once TJ can tell a person from an agent ([review before ready](#7-open-questions), O7), only a person releases an item, and only one whose session can't be resumed. Its owner becomes none, the store's `pr_owner_changed` trigger ✔ parks its waits until a tab binds it, and the released session, if resumed, binds nothing new. That design also decides whether its pending tab messages wait for the next owner. | Set by that design |
| Clearing a reference | On the same condition, only a person clears the reference an untracked item took: its wait on that issue ends, and the session keeps its item | Set by that design |

### 6.9 Step 9: TJ's own view for your main Claude conversation

Decided in [D5](#decisions-before-building). TJ runs your main Claude conversation as a headless stream-json process, as step 6 does for subagents, and an existing ACP client draws it ([how Claude's conversation is shown](#42-how-claudes-conversation-is-shown)). This is option C. It closes the gap that step 7 records: a merge reaches your main conversation without a restart.

**Goals.** Your main conversation passes the switch criteria against Claude's own screen. A merge to a publisher reaches it between turns, as it reaches a headless subagent. Claude's own screen and the `tj watch` monitor retire.

**Modules.** `acp`, built in step 7 for one subagent, also serves the main conversation. `claude` starts the main conversation as a headless process with TJ's tools through `sdkMcpServers`, the route headless subagents use, so the screen's `tj mcp` bridge is no longer needed for it. `cli` makes `tj claude` start the chosen ACP client on it. The `tj watch` monitor and the screen's launch flags go. No new crate.

| Case | Passes when | Tier |
| --- | --- | --- |
| Resume | A past conversation resumes in its recorded worktree | Native, `tmux` |
| Tool calls and prompts | The view shows tool calls and diffs, shows a permission prompt, and the answer reaches Claude as the `can_use_tool` answer | Native, `tmux` |
| Commands and plans | Slash commands run and plans show | Native, `tmux` |
| Subagents | Every subagent shows live, and a message sent from a subagent's own view reaches only that subagent | Native, `tmux` |
| Draft kept | An unsent draft survives a reload | Native, `tmux` |
| A merge reaches your conversation | The 29 Nov 2026 failure, end to end, for your main conversation: after a pin moves, an idle open conversation's next request carries B's conventions and none of A's within 10 seconds, with no restart; a busy one reloads when its turn ends | Native, `tmux` |
| Resume after a pin moved | Step 7's resume case holds, now through TJ's view | Native, `tmux` |
| Recovery | The six recovery harness steps pass for TJ's view | Native, `tmux` |
| Clickable references | A bare `#14` is a link in the main conversation | Native, `tmux` |
| Carried cases | Steps 6 and 7's process-tool, pattern-kill and no-stray-spawning cases hold for the main conversation | Native |
| Gap closed | `tj status` no longer marks the main conversation as behind the marketplace's pin, notices reach the view without `tj watch`, and the plan's entries for the monitor and for the screen's missing control are removed | Native, and the plan |
| Done | Both clients run under the core, every function and type follows the selected Rust standards, and Tommy has read and understood each step | Review by Tommy |

**Item ownership in your main conversation** ([item ownership design](item-ownership/design.md)). The conversation gets the Codex main thread's write confinement ([O3](item-ownership/design.md#3-decisions)), and its item, bound at any time, reaches the system prompt as a headless subagent's does. Claude's own `/resume` in TJ's view is for this step's design to decide.

| Case | Passes when | Tier |
| --- | --- | --- |
| Item after compaction | A binding after launch reaches the conversation's next request, and after `/compact` and an automatic compaction the system prompt still carries the item once | Native, `tmux` |
| Its writes | A write to another repository fails or waits for you, while a commit and a cold-cache build in its worktree work | Native, `tmux` |
| No second item | A cleared conversation keeps the tab's binding, so a second binding from that tab is refused | Native, `tmux` |
| Tab messages | Tab messages reach the conversation through TJ's view, with no monitor | Native, `tmux` |
| Any repository, no text | Step 3's case, in your main conversation | Native, `tmux` |
| On Windows | These cases pass on Windows, or a failure is recorded in the plan before the step merges | Native, Windows |

---

## 7. Open questions

- [ ] **Claude wire types** (owner: Tommy). *Recommendation:* use `claude-codes` for the stream-json types. Send upstream what TJ needs and it lacks: `reload_plugins`, and `initialize`'s `agents`, `sdkMcpServers` and `appendSystemPrompt`. Pin it to a commit until those are released. It is maintained (versioned to the Claude Code release it tracks, Apache-2.0) but has one dependent. If upstream doesn't take the changes, TJ writes its own types under `claude/` from the 2.1.332 SDK definitions.
- [ ] **Codex wire types** (owner: Tommy). *Recommendation:* generate them from the pinned schema with `typify`, so they always match the Codex TJ runs, including the experimental methods TJ needs. Step 3 first checks that `typify` handles the whole schema. If it can't, use `codex-codes` and send upstream what it lacks, as for Claude. OpenAI's own crate is out unless it builds as a dependency without Codex's forks.
- [ ] **Loading ahead of the pin: may a session load a publisher's change before the marketplace's pin moves?** (owner: Tommy). *Recommendation:* no. Follow the marketplace's pin, so every session and a fresh clone always agree, and make the pin pull request fast instead with the marketplace's quick `gate` check. No project or branch holds a pin of its own, so none loads a different one.
- [x] **Merge policy** (owner: Tommy). **Agreed 29 Nov 2026 by Tommy:** merge authority is TJ configuration, so it lives in the repository's own `.tjentic/` folder. `merge = "agents"` in the committed `.tjentic/config.toml` grants agents merge authority. The default, `merge = "people"`, means a person merges and TJ never does. In code it is an enum, `Merge::Agents` or `Merge::People`, so a new choice is a new variant rather than another flag. The setting it is never personal or user-level, because merging changes history every contributor shares. Only TJ merges: the pin updater and the later `merge` tool read the file, and TJ launches each client with `gh pr merge` disallowed (Claude: `--disallowedTools "Bash(gh pr merge:*)"`; Codex's equivalent is checked in step 3, or the plan records the gap). TJ also launches each client with pattern-based process kills disallowed (`pkill`, `killall`, `pgrep -f`), including inside `$(...)` and pipelines, so the process tool's recorded ID is the only way to stop a process. The Codex mechanism and whether the client's rule covers those compound commands are checked in step 3, the same way, or the plan records the gap. Without the file, TJ never merges. The repository's ruleset enforces the checks, and TJ also refuses a repository whose ruleset requires none. **What each part controls:** the ruleset is the real control over *what* merges, only a pull request whose required checks passed. *Who* presses merge can't be enforced, because agents use your own `gh` login, which may merge. So the disallowed `gh pr merge` is a guardrail against an agent's mistake, not a lock: `gh api` reaches the same endpoint. The plan records that gap. Step 1 adds it to TJentic and to each publisher. The merge line in `AGENTS.md` stays until the merge tool ships in step 3 ([decision D1](#decisions-before-building)). The marketplace's file, which lets TJ merge its pin pull requests, is added in step 4. With `merge = "people"`, you approve several pull requests at once with `tj approve`, and TJ then merges each one at its exact head once its checks pass. You run it; TJ never approves on your behalf. Source: Tommy, 30 November 2026.
- [ ] **Shared and personal settings** (owner: Tommy). **Agreed 29 Nov 2026 by Tommy:** one file per layer, all named `config.toml`, with a key or table per feature (`[tracker]`, `merge`, `[lanes]`): `.tjentic/config.toml` shared and committed, `.git/tjentic/config.toml` personal to one clone, `~/.config/tjentic/config.toml` following you. A narrower layer overrides a wider one key by key, as Git's own config levels do, except `merge`, which only the committed layer may set. Today's `.tjentic/tracker.toml`, `lanes.toml` and `azure.toml` move into these files, and `tj` moves them. No repository needs a `.tjentic/` folder to use TJ; `tj init` writes one when you switch on a shared feature. Plugin selection is decided: see "Where selections live" in [live updates and pins](#34-live-updates-and-pins). Every layer names plugins only; no layer holds a pin, because the marketplace pins them all. Still open: the tracker selection and other settings you can't commit in some repositories. *Recommendation:* discuss before step 2a. The starting proposal:
  - Other settings use the same two places as plugin names: committed `.tjentic/` files, or the repository's personal `.git/tjentic/` layer.
  - `~/.config/tjentic` keeps only settings that follow you, such as lanes.
- [ ] **Claude's messaging socket** (owner: Tommy). Claude 2.1.332 reports a `messaging_socket_path` and accepts `--messaging-socket-path`. *Recommendation:* check it in step 7. If it is a supported way to put a message into a running Claude screen, it replaces the monitor.
- [ ] **Which ACP client** draws TJ's view (owner: Tommy). *Recommendation:* try Nori CLI, Toad and CodeCompanion.nvim in step 7 against the switch criteria, and keep whichever passes; you already use Neovim.
- [ ] **A client version TJ was not built for** (owner: Tommy). *Recommendation:* start anyway, warn once and record a `Report`, rather than refuse, so an automatic client update never stops your work. Native CI on the new version decides when `clients.toml` moves.
- [ ] **Codex on Windows** (owner: Tommy). *Recommendation:* check `unix://` on Windows in step 3; Windows 10 and later have Unix sockets. If Codex refuses it, listen on `ws://127.0.0.1` with `--ws-auth capability-token`. The terminal then sends the token through `--remote-auth-token-env`, so only TJ's terminal can connect.
- [ ] **Review before ready** (owner: Tommy; designed before step 3 starts). TJ marks a pull request ready for a person's review, or merges it, only when the `tj review` check at its exact head passed with no serious finding, the criterion the [review gate](review-gate/design.md) settles (Tommy, 1, 2 and 3 December 2026). The gate also settles how a review is recorded, Renovate's pin pull requests' exemption and a repository that selects no review procedure, which gets TJ's default. To design: how "ready" is controlled, including `gh pr ready` and creating a pull request that isn't a draft; what a change of base does; how an agent is kept from running `tj approve`; and whether heads approved with `tj approve` are exempt. *Recommendation:* none yet. Two earlier proposals were dropped: TJ delegating the review, since delegation arrives in step 5, and exempting approved heads, since an agent can run `tj approve`.
- [ ] **Lane guidance without standards** (owner: Tommy). TJ's hints, the `--lane` help, the missing-lane refusal, the handoff's assignment and the workflows page point at `agent:lanes`, which a repository that selects no standards never loads ([item ownership](item-ownership/design.md#28-the-text-that-goes)). A repository could name its lanes task in `.tjentic/config.toml`, as it names `review`, with TJ's own default otherwise; or TJ could give its own guidance everywhere, which departs from D2. *Recommendation:* name it, as `review` is, which keeps D2 and treats lanes as the vision treats procedures. Either way two sets of lane descriptions can drift.
- [ ] **`tj workflow` at cutover** (owner: Tommy). *Recommendation:* retire it at step 8 unless you still use it; finish, wait and hold come back on the drivers afterwards.

---

## 8. Glossary

| Word | Meaning |
| --- | --- |
| ACP | Agent Client Protocol: a JSON-RPC protocol between an agent and a program that draws its conversation |
| Adapter | A module that connects the domain to one outside thing, such as SQLite, GitHub or a client, named for that thing |
| Aggregate | A group of domain objects changed only through one root object, which enforces their shared rules; `Delegation` is the root for a session's subagents |
| App-server | Codex's JSON-RPC server, which its own terminal also uses |
| Client | Claude Code or Codex |
| Composer | The box in a client's screen where you type your next message |
| Composition root | The one place, `main`, that builds the adapters and hands them to the domain |
| Conditional request | An HTTP request that sends the last `ETag`; GitHub answers 304 when nothing changed |
| Domain | The part of the code that holds TJ's own rules and does no I/O |
| Driver | TJ's code that controls one client through that client's own interface |
| Entity | A domain object with an identity that stays the same as its data changes, such as a session |
| Harness | Sessions, the background runtime, messaging and TJ's tools, shared by both drivers |
| Headless | Run without its own screen: Claude Code with `-p`, controlled through stdin and stdout |
| JSON-RPC | A way for two programs to send each other requests and replies as JSON messages |
| Lane | A capability rung that sets a subagent's model and effort: L1 for consequential design, down to L6 for clerical work |
| Loopback model | A small local web server standing in for the AI model in tests, which logs every request |
| Marketplace | A list of plugins and where to get them. TJentic has one, `tjentic/marketplace`, named `tjentic` in both clients' manifests, which lists every plugin with its source, dependencies, selection rules and pinned commit |
| MCP | Model Context Protocol, through which a client calls tools a separate server provides |
| Model family | A client's line of models, such as `opus` or `sol`, of which TJ runs the newest release |
| Pin | The exact publisher commit the marketplace holds for a plugin; every project uses it |
| Port | A trait in the domain for something outside it, such as a client or GitHub |
| Process group | The set of processes the operating system ends together; a job object on Windows |
| Publisher | A repository of standards plugins that also work without TJ |
| Receipt | TJ's record that a session's driver has delivered a given message or revision, so it is not sent again |
| Relay | TJ's pass-through between Codex's terminal and its app-server |
| Renovate | A hosted bot that opens pull requests to update pinned versions. It moves the marketplace's pins until TJ does: see decision D7 |
| Required check | A CI job a repository's ruleset says must pass before a pull request can merge |
| Rollout | Codex's saved record of a thread, written once the thread has content |
| Ruleset | GitHub's per-repository rules for a branch, such as which checks must pass |
| Runtime | The background `tj runtime` process shared by every session |
| Selection | The plugin names a project chooses, with no versions |
| Session | One conversation with Claude or Codex, named by client and native ID |
| Steer | Add a message to a turn that is still running, without starting a new one |
| Stream-json | Claude Code's JSON-lines protocol on stdin and stdout when run with `-p` |
| Subagent | A conversation one agent starts to do part of its work; TJ starts its own through `delegate` |
| Thread | Codex's word for a conversation; a session's main thread or a subagent |
| Turn | One request from you or TJ and everything the model does to answer it |
| Value | A domain object defined only by its data, such as a `Pin`; two equal values are interchangeable |
| WebSocket | A two-way message connection that starts as an HTTP request |
| Worktree | An extra checkout of the same Git repository in another folder, on its own branch |

Sources, read 29 Nov 2026: [migration plan](../plans/migration/PLAN.md), [store record](../plans/migration/STORE.md), [TJ Agents sources](../plans/migration/SOURCES.md), [contributor principles](../AGENTS.md), [rust-standards@263f041](https://github.com/tjentic/rust-standards/tree/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions), [documentation-standards@9574265](https://github.com/tjentic/documentation-standards/tree/95742659a625a4a57c74c5426d3838369ea813ee/plugins/documentation/skills/conventions), [ACP v1 schema](https://github.com/agentclientprotocol/agent-client-protocol/tree/main/schema/v1), [Codex 0.172.0 release](https://github.com/openai/codex/releases/tag/rust-v0.172.0), [`claude-codes`](https://github.com/meawoppl/rust-code-agent-sdks), [TJ Agents move-over list](https://claude.ai/artifact/QPxUzPUV6CWveFcvLcrv26), [pin movement](https://github.com/tjentic/tjentic/pull/29), and the installed Claude Code 2.1.332 and Codex 0.172.0.
