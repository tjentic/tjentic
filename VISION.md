# TJentic vision

| Fact | Value |
| --- | --- |
| Owner | Tommy (maintainer). Every decision on this page is his; the page only writes them down in one place. |
| Read it | First, before any work in this repository, and before the core design or the plan |
| Decided | Tommy, 29 Nov 2026: the [contributor principles](AGENTS.md#principles), who owns what and what TJ never does. Tommy, 30 Nov 2026: this page, merged with the [core design](designs/core.md) in [PR #30](https://github.com/tjentic/tjentic/pull/30), and the core design's [decisions before building](designs/core.md#decisions-before-building), D1 to D7. Tommy, 2 Dec 2026: the vision lives here as `VISION.md`, TJ requires the `design` plugin in every session, and work goes by levels and stages ([#169](https://github.com/tjentic/tjentic/issues/169)). |
| Not on this page | How TJ works today: the [architecture](docs/architecture/README.md). How the core is being built: the [core design](designs/core.md). What happens next: the [plan](plans/migration/PLAN.md#current-checkpoint). |

### In 30 seconds

- **TJentic is the one program you start to work with coding agents.** You run `tj claude` or `tj codex`. TJ runs Claude Code or Codex, unmodified, and controls it through the client's own interface.
- **Everything else is automatic.** The repository's plugins load, a publisher's merge reaches running sessions, TJ requires a lane for each delegation and chooses its model and effort, and green pull requests merge where the repository allows it. TJ deciding when to delegate is a goal, not yet designed.
- **A mistake TJ could prevent is a TJ gap.** TJ fixes it in its own code. Never with a note, an agent memory entry or a report to the client's vendor.
- **Only a repository chooses its plugins and settings.** Nothing is selected globally: a Rust project loads only Rust standards. The one exception is TJ's own: it requires the `design` plugin in every session.
- **Publishers own their rules and work without TJ.** TJ owns sessions, lanes, delegation, merging, pins and reloads.

---

## 1. What TJentic is and who it's for

TJentic is a wrapper around Claude Code and Codex that controls both clients itself, so agents follow each repository's chosen standards without anyone having to remember them. It can grow into a full terminal and harness.

| Who | What TJ gives them |
| --- | --- |
| Tommy, first | One way to work on his personal projects with either client, while he learns Rust, which the core is written in |
| Tommy's employer work | The same `tj` in an employer repository. Where he can't commit TJ's files, his choices go in the clone's personal layer, and a person merges unless the repository grants agents merge authority. |
| Anyone else | Not decided yet; see [open questions](#8-open-questions) |

TJentic replaces TJ Agents. It keeps TJ Agents' research, incidents, tests and working code, but not its design. TJ Agents reached into the clients through hooks and environment variables, and that is what made it fail ([why TJ Agents broke](plans/migration/PLAN.md#full-control-of-claude-and-codex)).

---

## 2. The experience

You open a terminal in a repository and run `tj claude` or `tj codex`. That is the only thing you start by hand.

| You never have to | Because TJ |
| --- | --- |
| Pick, install or update a repository's plugins | Loads the plugins the repository names, at the marketplace's pins, and fetches any it lacks |
| Edit a pin or run an update command | Watches the marketplace and installs a moved pin itself |
| Restart a session after a publisher merges | Reloads every running session between turns, keeping your unsent draft |
| Tell an agent to delegate, or which model a subagent uses | Requires the agent's lane and reason, chooses the model and effort, and shows the lane wherever the subagent appears. Deciding when to delegate is a goal, not yet designed. |
| Remind an agent of a rule | Puts the selected standards in front of the model from the first message |
| Merge your agents' green pull requests | Merges where the repository grants it, once the required checks pass |
| Set up a bot account or token for agents | Agents use your own `gh` sign-in and never approve a pull request on your behalf. TJ's own GitHub App, which only TJ's code uses, posts the checks TJ has verified and the approvals you give. |
| Find which folder a conversation was in | Resumes a past conversation in its recorded worktree ([recover a session](docs/sessions/README.md#find-a-past-conversation)) |

You can still look inside. Open any subagent with `tj open`, watch it work and type to it directly, without going through the main conversation. `tj status` shows what is waiting or behind.

Not all of this works yet. The core rebuild builds it in the core design's [build order](designs/core.md#6-build-order).

One known gap: Claude's own screen accepts no outside control. Until step 9 of the core builds TJ's own view, a merge reaches your main Claude conversation only when it next starts ([how Claude's conversation is shown](designs/core.md#42-how-claudes-conversation-is-shown)).

---

## 3. Principles

These govern every change. Where TJ doesn't meet one yet, the gap and its next step go in the [plan](plans/migration/PLAN.md).

| Principle | Why | Source |
| --- | --- | --- |
| TJ controls the clients itself, through interfaces it owns, never through hooks or other workarounds | TJ Agents' hooks and inherited variables broke on cache cleanup, a client upgrade, hook trust and a removed hook | Tommy, 29 Nov 2026 |
| Full control over both clients: sessions start with `tj claude` and `tj codex` | Claude's interactive terminal accepts no outside control, so TJ drives Claude programmatically and draws the conversation itself | Tommy, 29 Nov 2026 |
| A mistake TJ could prevent is a TJ gap. The fix is TJ preventing it, recorded as an acceptance case in the plan. | A note or memory entry only asks an agent to behave, and the next agent doesn't. The client's vendor can't fix TJ's gap. | Tommy, 29 Nov 2026 |
| Nothing is kept current by hand | Lane rules merged in agent-standards reached no session, because nobody moved the pin | Tommy, 29 Nov 2026 |
| TJ requires the agent's lane and reason for each delegation, chooses the model and effort and shows the lane. Deciding when to delegate is a goal, not yet designed, and its design comes before the Codex delegation step. | A lane must never depend on an agent remembering a rule. A main conversation read files across several repositories itself and filled its context. | Tommy, 29 Nov 2026; settled 30 Nov 2026 ([D2](designs/core.md#decisions-before-building), [D6](designs/core.md#decisions-before-building)) |
| A tab owns one item, and the item's work stays in that tab. A subagent does only part of it, such as investigation the tab directly needs. Separate work goes to a tab of its own: work Tommy reviews, approves and watches being built, work the item can merge without, work with its own tracker item, or work in another repository. A full context is compacted in its tab and never moves to a new one. TJ enforces this by refusing the move, not with instructions. | On 2 Dec 2026 a session handed its own item to a new tab and carried on with unrelated work, so two tabs looked like its owner ([#150](https://github.com/tjentic/tjentic/issues/150)). On 3 Dec 2026 the session that owned #187 filed five items in 24 hours and handed none of them off ([#260](https://github.com/tjentic/tjentic/issues/260)). An instruction only asks an agent to behave; a refusal holds every time. | Tommy, 2 Dec 2026, one owning session; 3 Dec 2026, the rest ([#265](https://github.com/tjentic/tjentic/issues/265)) |
| Only a repository selects its plugins, never a user-level setting. TJ itself requires one plugin, `design`, in every session, and no setting adds or removes it. | "a rust project should only load rust standards… since its part of the repo". `design` isn't a user's choice: it is part of TJ, the same in every session, so the rules for requirements and design before code hold wherever TJ runs. | Tommy, 29 Nov 2026; the `design` exception, Tommy, 2 Dec 2026 ([#169](https://github.com/tjentic/tjentic/issues/169)) |
| One public marketplace, `tjentic/marketplace`, pins every public plugin, and a user's private plugins are pinned in a private marketplace under the user's own account, `<login>/marketplace`; projects name plugins only | One pin pull request per publisher merge, one public repository for TJ to watch, and every session and fresh clone agree. A marketplace has one audience, since everyone who adds it sees every entry, so a private plugin listed in the public one would make its name and repository public. | Tommy, 29 Nov 2026; private marketplaces per user, 6 Dec 2026 |
| TJ works in any repository that uses it. No feature is specific to tjentic's own repositories: each takes its settings from the layers in [settings](#41-settings), and the marketplace waits on its open question. Pages that still assume otherwise are listed in [#393](https://github.com/tjentic/tjentic/issues/393). | A feature written for tjentic's repositories alone fails everywhere else, and agents read an example as the scope. | Tommy, 5 Dec 2026 |
| Agents merge their own pull requests once the required checks pass, where the repository grants it | The grant belongs to the repository, because merging changes history every contributor shares | Tommy, 29 Nov 2026 |
| Publishers work without TJ | Their rules stay usable in plain Claude Code and Codex. TJ adds loading and refresh, not the rules. | Tommy, 29 Nov 2026, in the [core rebuild](https://github.com/tjentic/tjentic/blob/941fbbe17fef67536c28514938815e9cb4c8db79/plans/migration/PLAN.md#core-rebuild) |
| A lasting rule never lives in agent memory | Memory stays on one machine and one client, unreviewed. Another contributor, or a fresh clone, never sees it. | Tommy, 29 Nov 2026, in the [core rebuild](https://github.com/tjentic/tjentic/blob/941fbbe17fef67536c28514938815e9cb4c8db79/plans/migration/PLAN.md#core-rebuild) |
| Legacy code is a reference, not a template | Copying TJ Agents' code unchanged carries over the design TJentic exists to replace | Tommy, 29 Nov 2026 |
| Standards hold conventions and tasks; TJentic holds the harness. Anything that changes or enhances how the agent runs is part of TJentic: you get it by using TJ, and without TJ you don't. Examples: stopping processes, reloading plugins, choosing lanes, merging, moving pins. A standards plugin holds conventions, the rules work follows, and tasks, procedures such as review or design. Standards are optional: every TJ feature works in a repository that selects none, and a selected standard only adds its conventions and tasks. Where TJ applies a procedure, such as review, a repository names the one it wants in `.tjentic/config.toml`, for example `review = "dev:review"`, and with none named TJ uses its own default. TJ itself still loads its `design` plugin in every session. | Deterministic work is TJentic's code, not a skill: a rule asking agents to do a deterministic step correctly is a TJentic gap. A skill only asks an agent to behave, and an agent that forgets it repeats the mistake; a tool behaves the same every time. | Tommy, 30 Nov 2026; optional standards and named procedures, 2 Dec 2026 |

---

## 4. Who owns what

| Owner | Owns | Why |
| --- | --- | --- |
| TJ (`tj`) | Sessions, a driver per client, the harness (background runtime, messages, TJ's tools), lanes, delegation, merging, reading pins and reloading | Only something outside the client can control it reliably across client updates |
| Claude Code and Codex | Your conversation, with your own account. They run unmodified. | TJ drives them through their own interfaces, so nothing inside them breaks on an upgrade |
| Publishers, such as `rust-standards` | Their rules, skills and checkers, which work in plain clients | Each rule has one owner. TJ never edits a publisher's content. |
| `tjentic/marketplace` | The list of every public plugin: its source, dependencies, selection rules and pin | It is the one place a public plugin's pin is written |
| A user's `<login>/marketplace`, private | The list of that user's private plugins and their pins, named `<login>` in both clients' manifests so each is `<plugin>@<login>` | Private plugins stay out of the public marketplace, and each user's names never collide (Tommy, 6 Dec 2026) |
| Each repository | Which plugins load, its tracker and its merge authority, in its own files | Its choices travel with it and apply to every contributor |
| You | Personal choices for one clone, and settings that follow you, such as lanes | Some choices aren't shared, and some repositories won't take TJ's files |

The core design draws these boundaries: [one diagram per client](designs/core.md), and [how TJ runs](designs/core.md#1-how-tj-runs) on your machine.

### 4.1 Settings

Each layer has one `config.toml`. A narrower layer overrides a wider one key by key, as Git's own config levels do.

| Layer | File | Committed | Holds |
| --- | --- | --- | --- |
| The repository | `.tjentic/config.toml` | Yes | Shared settings, and merge authority: `merge = "agents"` or `"people"`, set only here; whether each pull request must link an issue: `items = "required"` or `"optional"`, the default; and the procedures `tj review` follows: `review` and `review-documents`, which a `[review]` table replaces after the [Rust-only switch](designs/rust-only/design.md) (Tommy, 4 Dec 2026) |
| Your clone | `.git/tjentic/config.toml` | No; every worktree of the clone shares it | Personal plugin names and other personal settings |
| You | `~/.config/tjentic/config.toml` | No | Settings that follow you, such as lanes. Never plugins. |

No repository needs a `.tjentic/` folder to use TJ. Without one, a person merges. The details and the parts still open are in the core design's [open questions](designs/core.md#7-open-questions).

---

## 5. How work happens

Tommy works design first: before any code, a change has the requirements and design its level calls for, and Tommy has accepted them. The `design` plugin owns the rules: [`design:levels`](https://github.com/tjentic/design-standards/blob/main/plugins/design/skills/conventions/levels/SKILL.md) for the level, its documents and their acceptance, [`design:requirements`](https://github.com/tjentic/design-standards/blob/main/plugins/design/skills/conventions/requirements/SKILL.md) for the what and why, [`design:approach`](https://github.com/tjentic/design-standards/blob/main/plugins/design/skills/conventions/approach/SKILL.md) for the how, and [`design:write`](https://github.com/tjentic/design-standards/blob/main/plugins/design/skills/tasks/write/SKILL.md) for the procedure. Source: Tommy, 2 Dec 2026 ([#169](https://github.com/tjentic/tjentic/issues/169)).

`design:levels` decides each change's level: none, brief or full. Source: Tommy, 5 Dec 2026.

In this repository, a change to TJ's gates, merge tool or lanes, to the structure of the Rust core under `tj/`, or to a store schema that installed builds depend on is at least full. Source: Tommy, 2 Dec 2026.

The work then goes through its stages:

| Stage | What happens | Who |
| --- | --- | --- |
| 1. Level | The agent chooses the level as `design:levels` says, naming the factors that decide it | The agent; `design:levels` says who confirms it |
| 2. Requirements | What and why, naming no module, type or file. Skipped at level none. | An agent writes them; Tommy accepts them |
| 3. Design | How, answering each selected stack's design checklist. An independent reviewer checks it, with the selected standards as a primary dimension. Skipped at level none. | An agent writes it; a separate agent reviews it, on a lane TJ requires; Tommy accepts it |
| 4. Build | One step at a time, each with acceptance cases, each pull request updating `docs/` for what it shipped, ending in an installed build that passes them. The last step marks the design Built, where there is one. | Agents |
| 5. Merge | An agent merges its own green pull request where the repository grants it; otherwise a person does | The agent, through TJ |

Only Tommy accepts. When review or building changes an accepted design, the agent changes the design first, records the change in its change log and keeps going. The pull request lists those changes. Tommy accepts at the end, with the pull request, and agents don't stop work to ask him decision questions mid-build. Source: Tommy, 3 Dec 2026. TJ guarantees this order rather than leaving it to agents to remember: it records each item's level, stage and acceptances, and refuses code, build delegations and merges before each stage its level needs is accepted. [#164](https://github.com/tjentic/tjentic/issues/164) designs how.

Two rules hold at every stage:

- Before a pull request leaves draft, every new or moved function and type is checked against the selected standards.
- When an agent gets something wrong that TJ could have prevented, the failure becomes an acceptance case in the plan step that gives TJ the control.

---

## 6. What TJ never does

| TJ never | Why |
| --- | --- |
| Hooks into a client, injects `TJ_*` variables or types into a client's composer | That is how TJ Agents worked, and it broke whenever a client changed |
| Selects a plugin from a user-level or global setting | A repository chooses its plugins, so a Rust project loads only Rust standards. The one exception is TJ's own `design` plugin, which TJ requires in every session and no setting adds or removes (Tommy, 2 Dec 2026). |
| Holds a pin in a project, or lets anyone move a pin by hand | A marketplace pins every plugin: `tjentic/marketplace` the public ones, and a user's own private marketplace that user's private ones. A pin moved by hand is a defect. |
| Gives agents a bot identity, or wraps `gh` or `git` | Agents use your own `gh` and never hold the key of TJ's own GitHub App. Only TJ's code uses that App, to post checks TJ has verified, such as a finished review, and the approvals you give with `tj approve`. Approving stays yours: TJ never approves on your behalf (Tommy, 2 Dec 2026) |
| Reads or proposes TJ Agents' configuration, such as `.agents/repository.json` | TJ's settings live in `.tjentic/`. A stale note made an agent propose the old file on 29 Nov 2026. |
| Launches a client with its vendor feedback tool, or reports a TJ gap to a vendor | A gap TJ could close is TJ's to fix. TJ's own `report` tool records the error and offers an issue in this repository. |
| Keeps a lasting rule in agent memory | A rule lives in its one owning document, or in TJ's code when TJ can enforce it |
| Merges without a committed grant and a passed required check | Merging changes history every contributor shares |
| Lets an agent pick a subagent's model | A lane must not depend on an agent remembering the rule |

One temporary exception: notices reach Claude's own screen through TJ's `tj watch` monitor, which runs inside the client. It goes in step 9 of the core, when TJ's own view replaces that screen ([Claude driver](designs/core.md#33-claude-driver)). Tommy allowed it, for notices only, on 30 Nov 2026 ([decision D4](designs/core.md#decisions-before-building)).

---

## 7. Where things are decided

| Document | Decides |
| --- | --- |
| This vision | What TJ is, who it's for, its principles, who owns what and what TJ never does. It is the one living requirements page. |
| [Contributor instructions](AGENTS.md) | How to work in this repository today |
| A change's requirements, in `designs/` | What one change must do and why, accepted by Tommy before its design where `design:levels` gives it its own page |
| A change's design, in `designs/`, such as the [core design](designs/core.md) | How that change is built, accepted by Tommy before code, and frozen once built |
| Docs under `docs/`, such as the [architecture](docs/architecture/README.md) | What is true now: how TJ works on the default branch, updated by each pull request that changes it. They decide nothing. |
| [Migration plan](plans/migration/PLAN.md) | Nothing: it holds the checkpoint, the evidence, the acceptance cases waiting for their step and the next action |
| Each publisher | Its own rules, such as Rust conventions, documentation layout or lanes |
| Each repository's `.tjentic/` | That repository's shared settings |

**When they disagree (proposed, waiting for Tommy):** Tommy's latest dated decision wins. Otherwise this vision wins over a design, and a design over the plan. Fix the losing document in the same change.

A publisher's rule wins on its own subject in every repository that selects it.

---

## 8. Open questions

- [ ] **Is TJ for other people too?** (owner: Tommy) TJ Agents' [product vision](https://github.com/tj-agents/.github/blob/main/VISION.md) aimed at a product anyone can install. TJentic's sources say Tommy first. *Recommendation:* keep it a later goal. Nothing may depend on Tommy's machine, accounts or plugins, as the plan already requires.
- [ ] **Can a repository name its own marketplace?** (owner: Tommy) TJ works in any repository, but one marketplace, `tjentic/marketplace`, pins every public plugin. *Recommendation:* yes. A repository with no setting uses `tjentic/marketplace`, and TJ watches and reloads every named marketplace's pins the same way.
- [ ] **Which document wins** when the vision, the core design and the plan disagree? (owner: Tommy) *Recommendation:* the order proposed in [where things are decided](#7-where-things-are-decided).
- [ ] **One home for the principles.** (owner: Tommy) They are now in both `AGENTS.md` and this page. *Recommendation:* this page owns them, and `AGENTS.md` keeps only its link once TJ puts this page in front of every session.
- [ ] **How TJ puts this page in front of every session.** (owner: Tommy) The sources cover publishers' standards, not a repository's own pages. *Recommendation:* a generic setting in `.tjentic/config.toml` that names pages TJ delivers with the standards, not a rule written for this repository alone.
- [x] **Where a repository names its plugins.** (owner: Tommy) **Decided 30 Nov 2026 by Tommy ([decision D3](designs/core.md#decisions-before-building)):** the clients' own settings, `.claude/settings.json` and `.codex/config.toml`, so plain clients load the same plugins. TJ fails clearly when the two lists differ.
- [ ] **Employer plugins per clone or per organisation.** (owner: Tommy) Selecting `work@tjentic` and an employer's private plugin in the personal layer of every employer clone is repetitive. A user-level setting limited to one organisation's repositories would do it once, but it bends the rule that only a repository selects its plugins. *Recommendation:* allow it, limited to one organisation. Whether a user's own private plugins load there is the next question.
- [ ] **A user's private plugins in an employer's clone.** (owner: Tommy) Nothing stops a clone's personal layer naming a plugin from the user's private marketplace, `<login>/marketplace`, in an employer repository. *Recommendation:* only by a selection in that clone's personal layer, never by a user-level rule, so an employer repository never gets them by default. The organisation-limited setting above carries `work@tjentic` and the employer's plugins, not these. [#463](https://github.com/tjentic/tjentic/issues/463).
- [ ] **Where an employer's private plugins come from.** (owner: Tommy) From the employer's own marketplace or from the user's. *Recommendation:* the employer's own, so the employer controls what its repositories load and a user's private marketplace never holds an employer's code.
- [ ] **Plugins you enabled in a client yourself.** (owner: Tommy) The sources don't say whether a TJ session still loads them. *Recommendation:* no. A TJ session loads only the repository's selection.
- [ ] **How TJ decides when to delegate.** (owner: Tommy) The plan requires it; the core design doesn't yet say how. **Decided 30 Nov 2026 by Tommy ([decision D6](designs/core.md#decisions-before-building)):** it stays a goal, and its design comes before the [Codex delegation step](designs/core.md#65-step-5-delegation-on-codex-and-tj-open), with the 29 Nov 2026 failure as its acceptance case. Who assesses the lane is settled: the agent states it ([D2](designs/core.md#decisions-before-building)).
- [ ] **Codex's feedback command.** (owner: Tommy) The core design removes only Claude's `SendFeedback`. *Recommendation:* remove Codex's equivalent too, or record the gap.
- [ ] **The clients' own memory features.** (owner: Tommy) *Recommendation:* TJ launches each client with its memory switched off where the client offers a switch, and the plan records a gap where it doesn't.
- [ ] **Plain `claude` and `codex`.** (owner: Tommy) TJ Agents kept them as native entry points. *Recommendation:* they keep working, unmanaged, with none of TJ's guarantees.
- [x] **Linking the plan from this page.** (owner: Tommy) **Decided 2 Dec 2026 by Tommy ([#169](https://github.com/tjentic/tjentic/issues/169)):** a "Source:" link to the plan is allowed as provenance when it is pinned to a commit, and no rule here depends on the plan for its content, as the [guidance convention](https://github.com/tjentic/documentation-standards/blob/main/plugins/documentation/skills/conventions/guidance/SKILL.md) now says. The plan holds no decisions.

---

## 9. Glossary

| Word | Meaning |
| --- | --- |
| Acceptance case | A check a build step must pass, often a real failure that must not happen again |
| Client | Claude Code or Codex |
| Delegate | Hand part of the work to a subagent. The agent states the lane, and TJ sets the model and effort. TJ deciding when to delegate is a goal, not yet designed. |
| Driver | TJ's code that controls one client through that client's own interface |
| Harness | What both drivers share: sessions, the background runtime, messages and TJ's tools |
| Hook | Code a client runs at fixed moments, such as session start. TJ uses none. |
| Lane | A capability rung that sets a subagent's model and effort, from L1 for consequential design to L6 for clerical work |
| Layer | One of the three `config.toml` files: repository, clone or you |
| Level | How much requirements and design a change needs before code: none, brief or full, decided by `design:levels` |
| Marketplace | The list of plugins and where to get them. TJentic's is `tjentic/marketplace`, and every public plugin is `<plugin>@tjentic`. A user's private plugins are in a private one, `<login>/marketplace`, as `<plugin>@<login>`. |
| Pin | The exact publisher commit a marketplace holds for a plugin. Every project that selects the plugin from that marketplace uses it. |
| Plugin | A package of skills a client loads, published by a publisher |
| Publisher | A repository of standards plugins, such as `rust-standards`, that also works without TJ |
| Reload | Loading a moved pin into a running session, between turns |
| Required check | A CI job the repository's ruleset says must pass before a merge |
| Requirements | The what and why of a change; the design is the how |
| Session | One conversation with Claude or Codex |
| Stage | Where a change stands: level, requirements, design, build or merge |
| Standards | A publisher's rules, put in front of the model from the first message |
| Subagent | A conversation one agent starts to do part of its work |
| TJ gap | An agent mistake TJ could prevent but doesn't yet |
| Vendor feedback tool | A client's built-in way to report to its maker, such as Claude's `SendFeedback` |
| Worktree | An extra checkout of the same Git repository in another folder, on its own branch |

The [core design's glossary](designs/core.md#8-glossary) has the technical terms.

Sources, read 30 Nov 2026: [contributor instructions](AGENTS.md), [core design](designs/core.md) and [migration plan](plans/migration/PLAN.md) on `docs/core-design` at `21c3589`, [PR #30](https://github.com/tjentic/tjentic/pull/30), [tj-agents/docs](https://github.com/tj-agents/docs), [TJ Agents' product vision](https://github.com/tj-agents/.github/blob/main/VISION.md), and the `design-first` skill in [tj-agents/company](https://github.com/tj-agents/company).
