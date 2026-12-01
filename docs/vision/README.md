# TJentic vision

| Fact | Value |
| --- | --- |
| Status | Proposed 30 Nov 2026, for Tommy's approval together with the [core design](../architecture/README.md) in [PR #30](https://github.com/tjentic/tjentic/pull/30) |
| Owner | Tommy (maintainer). Every decision on this page is his; the page only writes them down in one place. |
| Read it | First, before any work in this repository, and before the core design or the plan |
| Decisions from | Tommy, 29 Nov 2026: the [contributor principles](../../AGENTS.md#principles), [PR #30](https://github.com/tjentic/tjentic/pull/30) and the [migration plan](../../plans/migration/PLAN.md). Tommy, 30 Nov 2026: the core design's [decisions before building](../architecture/README.md#decisions-before-building), D1 to D7. |
| Not on this page | How TJ is built: the [core design](../architecture/README.md). What happens next: the [plan](../../plans/migration/PLAN.md#current-checkpoint). |

### In 30 seconds

- **TJentic is the one program you start to work with coding agents.** You run `tj claude` or `tj codex`. TJ runs Claude Code or Codex, unmodified, and controls it through the client's own interface.
- **Everything else is automatic.** The repository's plugins load, a publisher's merge reaches running sessions, TJ requires a lane for each delegation and chooses its model and effort, and green pull requests merge where the repository allows it. TJ deciding when to delegate is a goal, not yet designed.
- **A mistake TJ could prevent is a TJ gap.** TJ fixes it in its own code. Never with a note, an agent memory entry or a report to the client's vendor.
- **Only a repository chooses its plugins and settings.** Nothing is selected globally: a Rust project loads only Rust standards.
- **Publishers own their rules and work without TJ.** TJ owns sessions, lanes, delegation, merging, pins and reloads.

---

## 1. What TJentic is and who it's for

TJentic is a wrapper around Claude Code and Codex that controls both clients itself, so agents follow each repository's chosen standards without anyone having to remember them. It can grow into a full terminal and harness.

| Who | What TJ gives them |
| --- | --- |
| Tommy, first | One way to work on his personal projects with either client, while he learns Rust, which the core is written in |
| Tommy's employer work | The same `tj` in an employer repository. Where he can't commit TJ's files, his choices go in the clone's personal layer, and a person merges unless the repository grants agents merge authority. |
| Anyone else | Not decided yet; see [open questions](#8-open-questions) |

TJentic replaces TJ Agents. It keeps TJ Agents' research, incidents, tests and working code, but not its design. TJ Agents reached into the clients through hooks and environment variables, and that is what made it fail ([why TJ Agents broke](../../plans/migration/PLAN.md#full-control-of-claude-and-codex)).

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
| Set up a bot account or token for agents | Uses your own `gh` sign-in. Agents never approve a pull request on your behalf. |
| Find which folder a conversation was in | Resumes a past conversation in its recorded worktree ([recover a session](../sessions/README.md#find-a-past-conversation)) |

You can still look inside. Open any subagent with `tj open`, watch it work and type to it directly, without going through the main conversation. `tj status` shows what is waiting or behind.

Not all of this works yet. The core rebuild builds it in the core design's [build order](../architecture/README.md#6-build-order).

One known gap: Claude's own screen accepts no outside control. Until step 9 of the core builds TJ's own view, a merge reaches your main Claude conversation only when it next starts ([how Claude's conversation is shown](../architecture/README.md#42-how-claudes-conversation-is-shown)).

---

## 3. Principles

These govern every change. Where TJ doesn't meet one yet, the gap and its next step go in the [plan](../../plans/migration/PLAN.md).

| Principle | Why | Source |
| --- | --- | --- |
| TJ controls the clients itself, through interfaces it owns, never through hooks or other workarounds | TJ Agents' hooks and inherited variables broke on cache cleanup, a client upgrade, hook trust and a removed hook | Tommy, 29 Nov 2026 |
| Full control over both clients: sessions start with `tj claude` and `tj codex` | Claude's interactive terminal accepts no outside control, so TJ drives Claude programmatically and draws the conversation itself | Tommy, 29 Nov 2026 |
| A mistake TJ could prevent is a TJ gap. The fix is TJ preventing it, recorded as an acceptance case in the plan. | A note or memory entry only asks an agent to behave, and the next agent doesn't. The client's vendor can't fix TJ's gap. | Tommy, 29 Nov 2026 |
| Nothing is kept current by hand | Lane rules merged in agent-standards reached no session, because nobody moved the pin | Tommy, 29 Nov 2026 |
| TJ requires the agent's lane and reason for each delegation, chooses the model and effort and shows the lane. Deciding when to delegate is a goal, not yet designed, and its design comes before the Codex delegation step. | A lane must never depend on an agent remembering a rule. A main conversation read files across several repositories itself and filled its context. | Tommy, 29 Nov 2026; settled 30 Nov 2026 ([D2](../architecture/README.md#decisions-before-building), [D6](../architecture/README.md#decisions-before-building)) |
| Only a repository selects its plugins, never a user-level setting | "a rust project should only load rust standards… since its part of the repo" | Tommy, 29 Nov 2026 |
| One marketplace, `tjentic/marketplace`, pins every plugin; projects name plugins only | One pin pull request per publisher merge, one repository for TJ to watch, and every session and fresh clone agree | Tommy, 29 Nov 2026 |
| Agents merge their own pull requests once the required checks pass, where the repository grants it | The grant belongs to the repository, because merging changes history every contributor shares | Tommy, 29 Nov 2026 |
| Publishers work without TJ | Their rules stay usable in plain Claude Code and Codex. TJ adds loading and refresh, not the rules. | [Core rebuild](../../plans/migration/PLAN.md#core-rebuild), 29 Nov 2026 |
| A lasting rule never lives in agent memory | Memory stays on one machine and one client, unreviewed. Another contributor, or a fresh clone, never sees it. | [Core rebuild](../../plans/migration/PLAN.md#core-rebuild), 29 Nov 2026 |
| Legacy code is a reference, not a template | Copying TJ Agents' code unchanged carries over the design TJentic exists to replace | Tommy, 29 Nov 2026 |
| Standards hold conventions and tasks; TJentic holds the harness. Anything that changes or enhances how the agent runs is part of TJentic: you get it by using TJ, and without TJ you don't. Examples: stopping processes, reloading plugins, choosing lanes, merging, moving pins. A standards plugin holds conventions, the rules work follows, and tasks, procedures such as review or design. | Deterministic work is TJentic's code, not a skill: a rule asking agents to do a deterministic step correctly is a TJentic gap. A skill only asks an agent to behave, and an agent that forgets it repeats the mistake; a tool behaves the same every time. | Tommy, 30 Nov 2026 |

---

## 4. Who owns what

| Owner | Owns | Why |
| --- | --- | --- |
| TJ (`tj`) | Sessions, a driver per client, the harness (background runtime, messages, TJ's tools), lanes, delegation, merging, reading pins and reloading | Only something outside the client can control it reliably across client updates |
| Claude Code and Codex | Your conversation, with your own account. They run unmodified. | TJ drives them through their own interfaces, so nothing inside them breaks on an upgrade |
| Publishers, such as `rust-standards` | Their rules, skills and checkers, which work in plain clients | Each rule has one owner. TJ never edits a publisher's content. |
| `tjentic/marketplace` | The list of every plugin: its source, dependencies, selection rules and pin | It is the one place a pin is written |
| Each repository | Which plugins load, its tracker and its merge authority, in its own files | Its choices travel with it and apply to every contributor |
| You | Personal choices for one clone, and settings that follow you, such as lanes | Some choices aren't shared, and some repositories won't take TJ's files |

The core design draws these boundaries: [one diagram per client](../architecture/README.md), and [how TJ runs](../architecture/README.md#1-how-tj-runs) on your machine.

### 4.1 Settings

Each layer has one `config.toml`. A narrower layer overrides a wider one key by key, as Git's own config levels do.

| Layer | File | Committed | Holds |
| --- | --- | --- | --- |
| The repository | `.tjentic/config.toml` | Yes | Shared settings, and merge authority: `merge = "agents"` or `"people"`, set only here; and whether each pull request must link an issue: `items = "required"` or `"optional"`, the default |
| Your clone | `.git/tjentic/config.toml` | No; every worktree of the clone shares it | Personal plugin names and other personal settings |
| You | `~/.config/tjentic/config.toml` | No | Settings that follow you, such as lanes. Never plugins. |

No repository needs a `.tjentic/` folder to use TJ. Without one, a person merges. The details and the parts still open are in the core design's [open questions](../architecture/README.md#7-open-questions).

---

## 5. How work happens

Tommy works design first: the approach is written down and agreed before any code.

| Step | What happens | Who |
| --- | --- | --- |
| 1. Vision | This page says what TJ is and what it is for | Tommy decides |
| 2. Design | A written design page, in plain English, before any code | An agent writes it |
| 3. Review | An independent reviewer checks it, with the selected standards as a primary dimension | A separate agent, on a lane TJ requires and turns into a model and effort |
| 4. Approval | Tommy reads it and approves it. No code is written before that. | Tommy |
| 5. Build | One step at a time, each with acceptance cases, ending in an installed build that passes them | Agents |
| 6. Merge | An agent merges its own green pull request where the repository grants it; otherwise a person does | The agent, through TJ |

When the approach changes, including through review, the design changes first and goes back to Tommy.

Two rules hold at every step:

- Before a pull request leaves draft, every new or moved function and type is checked against the selected standards.
- When an agent gets something wrong that TJ could have prevented, the failure becomes an acceptance case in the plan step that gives TJ the control.

---

## 6. What TJ never does

| TJ never | Why |
| --- | --- |
| Hooks into a client, injects `TJ_*` variables or types into a client's composer | That is how TJ Agents worked, and it broke whenever a client changed |
| Selects a plugin from a user-level or global setting | A repository chooses its plugins, so a Rust project loads only Rust standards |
| Holds a pin in a project, or lets anyone move a pin by hand | One marketplace pins every plugin; a pin moved by hand is a defect |
| Uses a bot identity, or a `gh` or `git` wrapper | Agents use your own `gh`. Approving stays yours: `tj approve` approves the pull requests you name, and TJ never approves on your behalf |
| Reads or proposes TJ Agents' configuration, such as `.agents/repository.json` | TJ's settings live in `.tjentic/`. A stale note made an agent propose the old file on 29 Nov 2026. |
| Launches a client with its vendor feedback tool, or reports a TJ gap to a vendor | A gap TJ could close is TJ's to fix. TJ's own `report` tool records the error and offers an issue in this repository. |
| Keeps a lasting rule in agent memory | A rule lives in its one owning document, or in TJ's code when TJ can enforce it |
| Merges without a committed grant and a passed required check | Merging changes history every contributor shares |
| Lets an agent pick a subagent's model | A lane must not depend on an agent remembering the rule |

One temporary exception: notices reach Claude's own screen through TJ's `tj watch` monitor, which runs inside the client. It goes in step 9 of the core, when TJ's own view replaces that screen ([Claude driver](../architecture/README.md#33-claude-driver)). Tommy allowed it, for notices only, on 30 Nov 2026 ([decision D4](../architecture/README.md#decisions-before-building)).

---

## 7. Where things are decided

| Document | Decides |
| --- | --- |
| This vision | What TJ is, who it's for, its principles, who owns what and what TJ never does |
| [Contributor instructions](../../AGENTS.md) | How to work in this repository today |
| [Core design](../architecture/README.md) | How the core is built: processes, drivers, modules and build order |
| [Migration plan](../../plans/migration/PLAN.md) | Decisions in progress, evidence, acceptance cases and the next action |
| Each publisher | Its own rules, such as Rust conventions, documentation layout or lanes |
| Each repository's `.tjentic/` | That repository's shared settings |

**When they disagree (proposed, waiting for Tommy):** Tommy's latest dated decision wins. Otherwise this vision wins over the core design, and the core design over the plan. Fix the losing document in the same change.

A publisher's rule wins on its own subject in every repository that selects it.

---

## 8. Open questions

- [ ] **Is TJ for other people too?** (owner: Tommy) TJ Agents' [product vision](https://github.com/tj-agents/.github/blob/main/VISION.md) aimed at a product anyone can install. TJentic's sources say Tommy first. *Recommendation:* keep it a later goal. Nothing may depend on Tommy's machine, accounts or plugins, as the plan already requires.
- [ ] **Which document wins** when the vision, the core design and the plan disagree? (owner: Tommy) *Recommendation:* the order proposed in [where things are decided](#7-where-things-are-decided).
- [ ] **One home for the principles.** (owner: Tommy) They are now in both `AGENTS.md` and this page. *Recommendation:* this page owns them, and `AGENTS.md` keeps only its link once TJ puts this page in front of every session.
- [ ] **How TJ puts this page in front of every session.** (owner: Tommy) The sources cover publishers' standards, not a repository's own pages. *Recommendation:* a generic setting in `.tjentic/config.toml` that names pages TJ delivers with the standards, not a rule written for this repository alone.
- [x] **Where a repository names its plugins.** (owner: Tommy) **Decided 30 Nov 2026 by Tommy ([decision D3](../architecture/README.md#decisions-before-building)):** the clients' own settings, `.claude/settings.json` and `.codex/config.toml`, so plain clients load the same plugins. TJ fails clearly when the two lists differ.
- [ ] **Plugins you enabled in a client yourself.** (owner: Tommy) The sources don't say whether a TJ session still loads them. *Recommendation:* no. A TJ session loads only the repository's selection.
- [ ] **How TJ decides when to delegate.** (owner: Tommy) The plan requires it; the core design doesn't yet say how. **Decided 30 Nov 2026 by Tommy ([decision D6](../architecture/README.md#decisions-before-building)):** it stays a goal, and its design comes before the [Codex delegation step](../architecture/README.md#65-step-5-delegation-on-codex-and-tj-open), with the 29 Nov 2026 failure as its acceptance case. Who assesses the lane is settled: the agent states it ([D2](../architecture/README.md#decisions-before-building)).
- [ ] **Codex's feedback command.** (owner: Tommy) The core design removes only Claude's `SendFeedback`. *Recommendation:* remove Codex's equivalent too, or record the gap.
- [ ] **The clients' own memory features.** (owner: Tommy) *Recommendation:* TJ launches each client with its memory switched off where the client offers a switch, and the plan records a gap where it doesn't.
- [ ] **Plain `claude` and `codex`.** (owner: Tommy) TJ Agents kept them as native entry points. *Recommendation:* they keep working, unmanaged, with none of TJ's guarantees.
- [ ] **Linking the plan from this page.** (owner: Tommy) The guidance convention says a durable page never cites a plan. *Recommendation:* allow it, because the plan is TJentic's tracked decision record, not a spent working note.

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
| Marketplace | The list of plugins and where to get them. TJentic's is `tjentic/marketplace`, and every plugin is `<plugin>@tjentic`. |
| Pin | The exact publisher commit the marketplace holds for a plugin. Every project uses it. |
| Plugin | A package of skills a client loads, published by a publisher |
| Publisher | A repository of standards plugins, such as `rust-standards`, that also works without TJ |
| Reload | Loading a moved pin into a running session, between turns |
| Required check | A CI job the repository's ruleset says must pass before a merge |
| Session | One conversation with Claude or Codex |
| Standards | A publisher's rules, put in front of the model from the first message |
| Subagent | A conversation one agent starts to do part of its work |
| TJ gap | An agent mistake TJ could prevent but doesn't yet |
| Vendor feedback tool | A client's built-in way to report to its maker, such as Claude's `SendFeedback` |
| Worktree | An extra checkout of the same Git repository in another folder, on its own branch |

The [core design's glossary](../architecture/README.md#8-glossary) has the technical terms.

Sources, read 30 Nov 2026: [contributor instructions](../../AGENTS.md), [core design](../architecture/README.md) and [migration plan](../../plans/migration/PLAN.md) on `docs/core-design` at `21c3589`, [PR #30](https://github.com/tjentic/tjentic/pull/30), [tj-agents/docs](https://github.com/tj-agents/docs), [TJ Agents' product vision](https://github.com/tj-agents/.github/blob/main/VISION.md), and the `design-first` skill in [tj-agents/company](https://github.com/tj-agents/company).
