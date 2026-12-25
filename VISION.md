# TJentic vision

| Fact | Value |
| --- | --- |
| Owner | Tommy (maintainer). Every decision on this page is his; the page only writes them down in one place. |
| Read it | First, before any work in this repository, and before the core design or the plan |
| Decided | Tommy, 29 Nov 2026: the [contributor principles](AGENTS.md#principles), who owns what and what TJ never does. Tommy, 30 Nov 2026: this page, merged with the [core design](designs/core.md) in [PR #30](https://github.com/tjentic/tjentic/pull/30), and the core design's [decisions before building](designs/core.md#decisions-before-building), D1 to D7. Tommy, 2 Dec 2026: the vision lives here as `VISION.md` ([#169](https://github.com/tjentic/tjentic/issues/169)). Tommy, 26 Nov, 5 Dec and 12 Dec 2026: TJ and the standards are separate, TJ requires no plugin and names none, and TJ holds no design level or floor ([how work happens](#5-how-work-happens)). |
| Not on this page | How TJ works today: the [architecture](docs/architecture/README.md). How the core is being built: the [core design](designs/core.md). What happens next: the [plan](plans/migration/PLAN.md#current-checkpoint). |

### In 30 seconds

- **TJentic is the one program you start to work with coding agents.** You run `tj claude` or `tj codex` in a terminal, or an app starts TJ's program in the agent's place. TJ runs Claude Code, Codex or another agent, unmodified, and controls it through the agent's own interface.
- **Everything else is automatic.** The repository's plugins load, a publisher's merge reaches running sessions, TJ requires a lane for each delegation and chooses its model and effort, and green pull requests merge where the repository allows it. TJ's code deciding when work is judged is [designed](designs/lanes/design.md), not yet built.
- **A mistake TJ could prevent is a TJ gap.** TJ fixes it in its own code. Never with a note, an agent memory entry or a report to the client's vendor.
- **Only a repository chooses its plugins and settings.** Nothing is selected globally, and TJ adds no standards plugin of its own: a Rust project loads only Rust standards, and a repository that selects none loads none.
- **TJ and the standards are separate.** Publishers own their rules, which work without TJ. TJ owns sessions, lanes, delegation, merging, pins and reloads, works without any standards, and loads whichever a repository selects.

---

## 1. What TJentic is and who it's for

TJentic is a wrapper around coding agents, Claude Code and Codex first, that controls each one itself, so agents follow each repository's chosen standards without anyone having to remember them. It can grow into a full terminal and harness.

| Who | What TJ gives them |
| --- | --- |
| Tommy, first | One way to work on his personal projects with either client, while he learns Rust, which the core is written in |
| Tommy's employer work | The same `tj` in an employer repository. Where he can't commit TJ's files, his choices go in the clone's personal layer, and a person merges unless the repository grants agents merge authority. |
| Anyone else | Not decided yet; see [open questions](#8-open-questions) |

TJentic replaces TJ Agents. It keeps TJ Agents' research, incidents, tests and working code, but not its design. TJ Agents reached into the clients through hooks and environment variables, and that is what made it fail ([why TJ Agents broke](plans/migration/PLAN.md#full-control-of-claude-and-codex)).

---

## 2. The experience

You start an agent in a repository, wherever you like to work: with `tj claude` or `tj codex` in a terminal, or from an app or editor that starts TJ's program in place of the client's. That is the only thing you start by hand.

| You never have to | Because TJ |
| --- | --- |
| Pick, install or update a repository's plugins | Loads the plugins the repository names, at the marketplace's pins, and fetches any it lacks |
| Edit a pin or run an update command | Watches the marketplace and installs a moved pin itself |
| Restart a session after a publisher merges | Reloads every running session between turns, keeping your unsent draft |
| Tell an agent to delegate, or which model a subagent uses | Requires the agent's lane and reason, chooses the model and effort, and shows the lane wherever the subagent appears. TJ's code asking for that at fixed moments is [designed](designs/lanes/design.md), not yet built. |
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
| Full control over every client: a session starts with `tj claude` or `tj codex`, or with TJ's program when an app starts the agent | Claude's interactive terminal accepts no outside control, so TJ drives Claude programmatically and draws the conversation itself | Tommy, 29 Nov 2026; apps and other agents, 24 Dec 2026 |
| TJ works anywhere an agent can be started: any terminal, app or editor. It behaves the same in each through one shared path, and what differs between agents or apps sits in a part for each. | TJ wraps and extends agents; it isn't a terminal tool. Behaviour tied to one terminal or agent is lost everywhere else, as handoffs are outside Kitty ([#505](https://github.com/tjentic/tjentic/issues/505)). | Tommy, 24 Dec 2026 |
| A mistake TJ could prevent is a TJ gap. The fix is TJ preventing it, recorded as an acceptance case in the plan. | A note or memory entry only asks an agent to behave, and the next agent doesn't. The client's vendor can't fix TJ's gap. | Tommy, 29 Nov 2026 |
| Nothing is kept current by hand | Lane rules merged in a standards publisher reached no session, because nobody moved the pin | Tommy, 29 Nov 2026 |
| TJ requires the agent's lane and reason for each delegation, chooses the model and effort and shows the lane. TJ's code decides when work is judged: when a session takes an item, at an item's next stage, at a subagent and at a new tab. The agent judges where the work runs and its lane, from the skill the repository names, and TJ acts on the answer. | A lane must never depend on an agent remembering a rule. A main conversation read files across several repositories itself and filled its context. | Tommy, 29 Nov 2026; settled 30 Nov 2026 ([D2](designs/core.md#decisions-before-building), [D6](designs/core.md#decisions-before-building)); when work is judged, 25 Dec 2026 ([lanes](designs/lanes/requirements.md)) |
| A tab owns one item, and the item's work stays in that tab. A subagent does only part of it, such as investigation the tab directly needs. Separate work goes to a tab of its own: work Tommy reviews, approves and watches being built, work the item can merge without, work with its own tracker item, or work in another repository. A full context is compacted in its tab and never moves to a new one. TJ enforces this by refusing the move, not with instructions. | On 2 Dec 2026 a session handed its own item to a new tab and carried on with unrelated work, so two tabs looked like its owner ([#150](https://github.com/tjentic/tjentic/issues/150)). On 3 Dec 2026 the session that owned #187 filed five items in 24 hours and handed none of them off ([#260](https://github.com/tjentic/tjentic/issues/260)). An instruction only asks an agent to behave; a refusal holds every time. | Tommy, 2 Dec 2026, one owning session; 3 Dec 2026, the rest ([#265](https://github.com/tjentic/tjentic/issues/265)) |
| Only a repository selects its plugins, never a user-level setting, and TJ adds no standards plugin of its own | "a rust project should only load rust standards… since its part of the repo". Until 12 Dec 2026 TJ also required two plugins in every session: one for design from 2 Dec ([#169](https://github.com/tjentic/tjentic/issues/169)), and your personal one from 4 Dec ([#355](https://github.com/tjentic/tjentic/issues/355)). Both exceptions are withdrawn, because TJ relies on no standard. | Tommy, 29 Nov 2026; no standards plugin of TJ's own, Tommy, 12 Dec 2026 |
| One marketplace holds every pin a repository uses: the one it declares, from any owner. Projects name plugins only. A plugin from anywhere else loads unpinned, as the client's own settings say | One pin pull request per publisher merge, one repository for TJ to watch per project, and every session and fresh clone agree. TJ names no marketplace or organisation of its own | Tommy, 29 Nov 2026; any owner's marketplace, 12 and 13 Dec 2026 |
| TJ works in any repository that uses it. No feature is specific to tjentic's own repositories: each takes its settings from the layers in [settings](#41-settings), and the marketplace is the one the repository declares. Pages that still assume otherwise are listed in [#393](https://github.com/tjentic/tjentic/issues/393). | A feature written for tjentic's repositories alone fails everywhere else, and agents read an example as the scope. | Tommy, 5 Dec 2026; the declared marketplace, 12 and 13 Dec 2026 |
| Agents merge their own pull requests once the required checks pass, where the repository grants it | The grant belongs to the repository, because merging changes history every contributor shares | Tommy, 29 Nov 2026 |
| Publishers work without TJ | Their rules stay usable in plain Claude Code and Codex. TJ adds loading and refresh, not the rules. | Tommy, 29 Nov 2026, in the [core rebuild](https://github.com/tjentic/tjentic/blob/941fbbe17fef67536c28514938815e9cb4c8db79/plans/migration/PLAN.md#core-rebuild) |
| A lasting rule never lives in agent memory | Memory stays on one machine and one client, unreviewed. Another contributor, or a fresh clone, never sees it. | Tommy, 29 Nov 2026, in the [core rebuild](https://github.com/tjentic/tjentic/blob/941fbbe17fef67536c28514938815e9cb4c8db79/plans/migration/PLAN.md#core-rebuild) |
| Legacy code is a reference, not a template | Copying TJ Agents' code unchanged carries over the design TJentic exists to replace | Tommy, 29 Nov 2026 |
| Standards hold skills, for judgement and exploration; TJentic holds everything deterministic. Anything that changes or enhances how the agent runs is part of TJentic: you get it by using TJ, and without TJ you don't. Examples: stopping processes, reloading plugins, choosing lanes, merging, moving pins. TJ and the standards are separate, and neither relies on the other: every TJ feature works in a repository that selects none, TJ's code and docs name no particular standard, and TJ loads whichever plugins a repository selects, generically, so anyone can load their own. Where TJ applies a procedure, such as review, a repository names a skill of a plugin it selects in `.tjentic/config.toml`, and with none named TJ uses its own default. | Deterministic work is TJentic's code, not a skill: a rule asking agents to do a deterministic step correctly is a TJentic gap. A skill only asks an agent to behave, and an agent that forgets it repeats the mistake; a tool behaves the same every time. A TJ that relied on one publisher's standards would fail for everyone who loads their own. | Tommy, 30 Nov 2026; optional standards and named procedures, 2 Dec 2026; separate, 26 Nov and 5 Dec 2026; skills for judgement and exploration, TJ for the deterministic, 12 Dec 2026 |

---

## 4. Who owns what

| Owner | Owns | Why |
| --- | --- | --- |
| TJ (`tj`) | Sessions, a driver per client, the harness (background runtime, messages, TJ's tools), lanes, delegation, merging, reading pins and reloading | Only something outside the client can control it reliably across client updates |
| Claude Code and Codex | Your conversation, with your own account. They run unmodified. | TJ drives them through their own interfaces, so nothing inside them breaks on an upgrade |
| Publishers of standards | Their rules, skills and checkers, which work in plain clients | Each rule has one owner. TJ never edits a publisher's content, and relies on none. |
| The marketplace a repository declares | The list of every plugin: its source, dependencies, selection rules and pin | It is the one place a pin is written |
| Each repository | Which plugins load, its tracker and its merge authority, in its own files | Its choices travel with it and apply to every contributor |
| You | Personal choices for one clone, and settings that follow you, such as lanes | Some choices aren't shared, and some repositories won't take TJ's files |

The core design draws these boundaries: [one diagram per client](designs/core.md), and [how TJ runs](designs/core.md#1-how-tj-runs) on your machine.

### 4.1 Settings

Each layer has one `config.toml`. A narrower layer overrides a wider one key by key, as Git's own config levels do.

| Layer | File | Committed | Holds |
| --- | --- | --- | --- |
| The repository | `.tjentic/config.toml` | Yes | Shared settings, and merge authority: `merge = "agents"` or `"people"`, set only here; whether each pull request must link an issue: `items = "required"` or `"optional"`, the default; and the `[review]` table: the procedure `tj review` follows for each kind of change, and which paths are designs and which are critical code (Tommy, 4 Dec 2026, and 12 Dec 2026 for naming design paths at all) |
| Your clone | `.git/tjentic/config.toml` | No; every worktree of the clone shares it | Personal plugin names, a marketplace for this clone's sessions ([how it counts](#8-open-questions)), and other personal settings |
| You | `~/.config/tjentic/config.toml` | No | Settings that follow you, such as lanes. Never plugins. |

No repository needs a `.tjentic/` folder to use TJ. Without one, a person merges. The details and the parts still open are in the core design's [open questions](designs/core.md#7-open-questions).

---

## 5. How work happens

How work is designed is the selected standards' business: TJ holds no design level, floor or stage. Source: Tommy, 12 Dec 2026.

From 2 to 12 Dec 2026 this section set a design floor: each change had a level, none, brief or full, and went through stages before code, and TJ required a plugin for design in every session. Designs accepted then link here for it. It no longer applies; the [section as it stood](https://github.com/tjentic/tjentic/blob/698068759e8bcb0f416bb33c06f7c225e59ab359/VISION.md#5-how-work-happens) is kept in history.

---

## 6. What TJ never does

| TJ never | Why |
| --- | --- |
| Hooks into a client, injects `TJ_*` variables or types into a client's composer | That is how TJ Agents worked, and it broke whenever a client changed |
| Selects a plugin from a user-level or global setting, or adds a standards plugin of its own | A repository chooses its plugins, so a Rust project loads only Rust standards, and a repository that selects none loads none (Tommy, 12 Dec 2026) |
| Names or relies on a particular standards plugin or skill, in its code, messages or docs | TJ and the standards are separate: TJ loads standards generically, and other people load their own (Tommy, 26 Nov, 5 Dec and 12 Dec 2026). |
| Holds a pin in a project, or lets anyone move a pin by hand | The marketplace a repository declares holds the pin of every plugin it lists; a pin moved by hand is a defect |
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
| A change's requirements, in `designs/` | What one change must do and why, where the change has a page of its own |
| A change's design, in `designs/`, such as the [core design](designs/core.md) | How that change is built, frozen once built |
| Docs under `docs/`, such as the [architecture](docs/architecture/README.md) | What is true now: how TJ works on the default branch, updated by each pull request that changes it. They decide nothing. |
| [Migration plan](plans/migration/PLAN.md) | Nothing: it holds the checkpoint, the evidence, the acceptance cases waiting for their step and the next action |
| Each publisher | Its own rules, such as Rust conventions or documentation layout |
| Each repository's `.tjentic/` | That repository's shared settings |

**When they disagree (proposed, waiting for Tommy):** Tommy's latest dated decision wins. Otherwise this vision wins over a design, and a design over the plan. Fix the losing document in the same change.

A publisher's rule wins on its own subject in every repository that selects it.

---

## 8. Open questions

- [ ] **Is TJ for other people too?** (owner: Tommy) TJ Agents' [product vision](https://github.com/tj-agents/.github/blob/main/VISION.md) aimed at a product anyone can install. TJentic's sources say Tommy first. *Recommendation:* keep it a later goal. Nothing may depend on Tommy's machine, accounts or plugins, as the plan already requires.
- [x] **Can a repository name its own marketplace?** (owner: Tommy) **Decided 12 and 13 Dec 2026 by Tommy:** yes, any owner's, and TJ names none of its own. The [plan](plans/migration/PLAN.md#full-control-of-claude-and-codex) says how far it is built. The rule:
  - **The repository declares it,** in its committed `.claude/settings.json`, and TJ pins that marketplace's plugins in both clients. One declared only in Codex's `.codex/config.toml` counts for plain Codex, not for TJ. A session reads the declaration as it reads the plugins: the default branch's, with what its own branch changed.
  - **A clone can declare one too,** in its own `config.toml`, for that clone's sessions only. It replaces the repository's declaration of the same name, wherever it points.
  - **A review takes its marketplace from the base branch,** never from the pull request or the clone. Both can still add plugins of that marketplace to what the change is reviewed against, and neither can drop one.
  - **TJ pins one marketplace per session.** Where a session would need two pinned, TJ refuses it and names both, rather than choose one. [Project standards](docs/project-standards/README.md#project-selection) gets the exact cases with the code that builds them. A plugin of a marketplace nobody declared loads unpinned, as the client's own settings say.
  - **There is no default.** Where nothing declares a marketplace, TJ pins no plugin.
  - **Naming a marketplace doesn't make it trusted.** None of its plugins, their rules and hooks alike, reaches a session before you trust the repository. A plugin a pull request adds to its own review only adds rules: those the base branch selects still apply.
- [ ] **Which document wins** when the vision, the core design and the plan disagree? (owner: Tommy) *Recommendation:* the order proposed in [where things are decided](#7-where-things-are-decided).
- [ ] **One home for the principles.** (owner: Tommy) They are now in both `AGENTS.md` and this page. *Recommendation:* this page owns them, and `AGENTS.md` keeps only its link once TJ puts this page in front of every session.
- [ ] **How TJ puts this page in front of every session.** (owner: Tommy) The sources cover publishers' standards, not a repository's own pages. *Recommendation:* a generic setting in `.tjentic/config.toml` that names pages TJ delivers with the standards, not a rule written for this repository alone.
- [x] **Where a repository names its plugins.** (owner: Tommy) **Decided 30 Nov 2026 by Tommy ([decision D3](designs/core.md#decisions-before-building)):** the clients' own settings, `.claude/settings.json` and `.codex/config.toml`, so plain clients load the same plugins. TJ fails clearly when the two lists differ.
- [ ] **Employer plugins per clone or per organisation.** (owner: Tommy) Selecting an employer's plugins in the personal layer of every employer clone is repetitive. A user-level setting limited to one organisation's repositories would do it once, but it bends the rule that only a repository selects its plugins. *Recommendation:* allow it, limited to one organisation.
- [ ] **Plugins you enabled in a client yourself.** (owner: Tommy) The sources don't say whether a TJ session still loads them. *Recommendation:* no. A TJ session loads only the repository's selection.
- [x] **How TJ decides when to delegate.** (owner: Tommy) **Decided 25 Dec 2026 by Tommy ([#703](https://github.com/tjentic/tjentic/issues/703)):** TJ's code decides when work is judged: when a session takes an item, at an item's next stage, at a subagent and at a new tab. The agent judges where the work runs and its lane, from the skill the repository names, and TJ acts on the answer. The [lanes design](designs/lanes/design.md) says how. The agent still states the lane ([D2](designs/core.md#decisions-before-building)). Work an agent does itself, as on 29 Nov 2026, is counted and shown, not stopped.
- [ ] **Codex's feedback command.** (owner: Tommy) The core design removes only Claude's `SendFeedback`. *Recommendation:* remove Codex's equivalent too, or record the gap.
- [x] **The clients' own memory features.** (owner: Tommy) **Decided 24 Dec 2026 by Tommy ([#645](https://github.com/tjentic/tjentic/issues/645)):** memory stays on, only as a stopgap. Each note names the skill change or work item that replaces it and goes once that ships, so no session relies on a note for good. [Memory notes](designs/memory-notes.md) says how TJ makes sure of it.
- [ ] **Plain `claude` and `codex`.** (owner: Tommy) TJ Agents kept them as native entry points. *Recommendation:* they keep working, unmanaged, with none of TJ's guarantees.
- [x] **Linking the plan from this page.** (owner: Tommy) **Decided 2 Dec 2026 by Tommy ([#169](https://github.com/tjentic/tjentic/issues/169)):** a "Source:" link to the plan is allowed as provenance when it is pinned to a commit, and no rule here depends on the plan for its content. The plan holds no decisions.

---

## 9. Glossary

| Word | Meaning |
| --- | --- |
| Acceptance case | A check a build step must pass, often a real failure that must not happen again |
| Client | The agent program TJ runs: Claude Code, Codex, or one that speaks the Agent Client Protocol |
| Delegate | Hand part of the work to a subagent. The agent states the lane, and TJ sets the model and effort. |
| Driver | TJ's code that controls one client, or every client of one protocol, through that client's own interface |
| Harness | What every driver shares: sessions, the background runtime, messages and TJ's tools |
| Hook | Code a client runs at fixed moments, such as session start. TJ uses none. |
| Lane | A capability rung that sets a subagent's model and effort, from L1 for consequential design to L6 for clerical work |
| Layer | One of the three `config.toml` files: repository, clone or you |
| Marketplace | The list of plugins and where to get them. A repository declares the one it uses, and names each plugin `<plugin>@<marketplace>`. TJentic's own repositories use the one named `tommystandards`. |
| Pin | The exact publisher commit the marketplace holds for a plugin. Every project that declares that marketplace uses it. |
| Plugin | A package of skills a client loads, published by a publisher |
| Publisher | A repository of standards plugins, which also works without TJ |
| Reload | Loading a moved pin into a running session, between turns |
| Required check | A CI job the repository's ruleset says must pass before a merge |
| Requirements | The what and why of a change; the design is the how |
| Session | One conversation with an agent, in a terminal or an app |
| Standards | A publisher's rules, put in front of the model from the first message |
| Subagent | A conversation one agent starts to do part of its work |
| TJ gap | An agent mistake TJ could prevent but doesn't yet |
| Vendor feedback tool | A client's built-in way to report to its maker, such as Claude's `SendFeedback` |
| Worktree | An extra checkout of the same Git repository in another folder, on its own branch |

The [core design's glossary](designs/core.md#8-glossary) has the technical terms.

Sources, read 30 Nov 2026: [contributor instructions](AGENTS.md), [core design](designs/core.md) and [migration plan](plans/migration/PLAN.md) on `docs/core-design` at `21c3589`, [PR #30](https://github.com/tjentic/tjentic/pull/30), [tj-agents/docs](https://github.com/tj-agents/docs), [TJ Agents' product vision](https://github.com/tj-agents/.github/blob/main/VISION.md), and the `design-first` skill in [tj-agents/company](https://github.com/tj-agents/company).
