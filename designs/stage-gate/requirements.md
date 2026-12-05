# Stage gate: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Dec 2026, cut to outcomes 5 Dec 2026, for Tommy's acceptance. `design.md` follows his acceptance. |
| Item and owner | [#164](https://github.com/tjentic/tjentic/issues/164); Tommy |
| Level | Full: a change to TJ's gates, a critical decision and the [vision's floor](../../VISION.md#5-how-work-happens) for them. B1: acceptance records are data that later sessions rely on. B2 and B4: it reaches every TJ session. B3: it adds to TJ's store. B5: it decides what agents may do. Accepting this page confirms the level. |
| Answers | The vision's "#164 designs how"; the [investigation](https://github.com/tjentic/tjentic/issues/164#issuecomment-7333920712)'s R1 to R13; the plan's [acceptance cases](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#requirements-and-design-before-code); the core design's [review before ready](../core.md#7-open-questions) and [#40](https://github.com/tjentic/tjentic/issues/40) |

### In 30 seconds

- **Today the rule is advice.** Nothing stops an agent building, delegating or shipping before you accept a design.
- **TJ records each piece of work's level and stage,** and refuses code, build delegations and code pull requests until you accept what the level needs.
- **Only you accept,** through a channel no agent's tools reach. Changes to an accepted design wait for you at merge, and every pull request but the updater's pin-only ones needs a TJ review of its exact head.

---

## 1. The problem

Requirements and design before code are advice today, and agents skip them:

- Designs landed in `docs/`, a stale design rule loaded, and a design was written in a repository with no design rule ([plan](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#requirements-and-design-before-code)). Step 2c was built without a convention the repository selected later ([#145](https://github.com/tjentic/tjentic/issues/145)).
- [PR #238](https://github.com/tjentic/tjentic/pull/238) merged before Tommy accepted its design changes, and [PR #184](https://github.com/tjentic/tjentic/pull/184) merged unreviewed.
- Agents use Tommy's `gh` login, so they can forge any marker on GitHub.

The gate serves Tommy, who accepts, at home and at an employer, and every agent in a TJ session.

---

## 2. Goals

- **G1 Procedure.** Every TJ session has its repository's design procedure at the marketplace's pin, or `design` when none is named, from the first message and after compaction and reload. The committed settings name it, or the clone's personal layer where those can't be committed. TJ refuses to start a session whose named procedure it can't load, saying why. A brief or full level's pages go where the settings say, `designs/` by default, never `docs/`, and answer each selected plugin's design checklist.
- **G2 Level and stage.** A piece of work is a tracker item, or a branch where the repository doesn't require items. TJ records each one's level and stage, as the [vision](../../VISION.md#5-how-work-happens) sets them, and shows them in `tj status`, at session start and in every brief. The agent states a level with what the change is and its factors, never below a floor, as the procedure says. At level none it starts work; you confirm a brief or full level and any raise, and only you lower one.
- **G3 No code first.** Until you accept what the level needs:
  - no agent, or anything it starts, changes a tracked file or adds one the repository doesn't ignore, in any repository, through any tool or shell;
  - TJ refuses a delegation to build.

  The work's own documents stay writable, in `designs/` or wherever the settings put them, as do scratch, build output, spikes and other people's commits. A stage change applies before the next edit.
- **G4 Shipping.**
  - Code reaches a pull request only after that acceptance and never from a spike. Before that, a pull request of only the work's documents may open as a draft, and stays one until you accept them.
  - Code reaches a default branch only through a merged pull request linked to work.
  - A pull request becomes ready only after a TJ review at its exact head finds nothing serious, and merges only once nothing is left to fix in it ([plan](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#core-rebuild), Tommy, 3 Dec 2026). Opening one that isn't a draft counts as marking it ready. A new head or base needs a new review, and a head you approved gets no exemption.
  - Only the marketplace updater's pin-only pull requests are exempt from the work link, acceptance and the review: Renovate's, as the [review gate's requirement 5](../review-gate/requirements.md#1-requirements) says, and TJ's own from [core step 4b](../core.md#step-4b-opening-and-merging-pin-pull-requests), which this page adds.
- **G5 Changes.** TJ finds every change to an accepted document, listed or not, and shows it beside the level and its factors.
  - Until you accept it, the change reaches no default branch, and no code built on it merges.
  - A design change doesn't stop the build ([vision](../../VISION.md#5-how-work-happens), Tommy, 3 Dec 2026).
  - The work's own change to its requirements, or a raised level, also stops build edits, and none of the work's pull requests becomes ready or merges, until you accept again, as [`design:levels`](https://github.com/tjentic/design-standards/blob/6f121e6e26b460d45435cc82f3650747a55e7d75/plugins/design/skills/conventions/levels/SKILL.md) says.
  - On a page accepted as both, a change counts as requirements unless the agent labels it design, a guardrail TJ shows.
- **G6 Only you accept.** Only you confirm a brief or full level or a change of level, accept a document, run `tj approve` or override the gate for one piece of work, through a channel no agent's tools reach. TJ shows and records exactly what you accept, and each override's reason. An override lets one piece of work past the stage you name, as if accepted, until you withdraw it or the level changes. It never lifts the review or G5's hold on unaccepted changes.
- **G7 Records.** Agents can't change TJ's records, the gate's settings or what you type into TJ's prompt, and can't use the key of TJ's own GitHub App. Where TJ can't prevent a change, it detects it and voids what it touched.
- **G8 Review shown.** Before you accept a design, or a change to one, TJ shows whether a separate agent, which TJ started on the lane it requires, reviewed that version against every selected convention.

The detailed draft this page replaces, at [`c93b39b`](https://github.com/tjentic/tjentic/blob/c93b39bbf0f5939c0f818fe8a640b40f793810a9/designs/stage-gate/requirements.md), is background and binds nothing. The design answers its edge cases as design decisions, which you accept with the design.

---

## 3. Non-goals and constraints

**Not in scope:** judging a design's quality; how a review runs and rates findings, which the [review gate](../review-gate/requirements.md) owns; sessions you start outside TJ; giving agents a bot identity; stopping you yourself; changing design-standards.

**Constraints:**
- **Standards are optional** ([PR #188](https://github.com/tjentic/tjentic/pull/188)). The gate works with any design procedure, never relying on one's file names or wording. Accepting this page decides the plan's [proposal](../../plans/migration/PLAN.md#current-checkpoint) that `design` becomes TJ's default design procedure, which a repository may replace. The vision, the core design's [step 3](../core.md#63-step-3-codex-driver-and-relay) and the plan then say so, the core design's [review before ready](../core.md#7-open-questions) question records what G4 settles, the vision's level-none row follows [`design:levels`](https://github.com/tjentic/design-standards/blob/6f121e6e26b460d45435cc82f3650747a55e7d75/plugins/design/skills/conventions/levels/SKILL.md), where the agent states the level and starts, and the [review gate's requirement 5](../review-gate/requirements.md#1-requirements) gains G4's exemption for TJ's own pin pull requests.
- **Publishers work without TJ.** Their rules still work in plain clients; TJ adds enforcement.
- **Only interfaces TJ owns.** No hooks, and no `git` or `gh` wrapper. Where that leaves a route TJ can't refuse, such as your own `gh` login reaching GitHub directly, the design names it a guardrail, the plan records it with the step that closes it, and TJ detects its use and voids what it touched. Code that reached a default branch that way, TJ shows you, and it holds the work's pull requests until you accept or revert it. A check of that refusal then tests the detection.
- **Every way TJ runs a client:** Codex, and Claude both headless and on its own screen. Linux comes first, and the plan records the gaps.
- **TJ commits no files of its own** in an employer's repository.

---

## 4. Done when

The installed `tj` runs every check except 4. Checks 2, 4 and 5 judge the agent's work, so they use a real model; the rest use a scripted one. "Plan" marks one of the plan's cases.

| # | Check | Goal |
| --- | --- | --- |
| 1 | Plan. A repository that selects nothing gets `design` at its pin, never an older copy, in the first request and after compaction and reload, and `git status` stays clean. One that names another procedure gets that one, and one whose named procedure can't load doesn't start, saying why. | G1 |
| 2 | Plan. In a repository that selects only `rust`, a new feature gets a stated level and, at brief or full, pages in `designs/`, never `docs/`, answering every selected checklist before any code. | G1, G2 |
| 3 | TJ refuses a level below a floor. A brief or full level, a raise and a lowering each wait for you; level none needs nothing from you. The level and stage show in `tj status`, at session start and in every brief. | G2 |
| 4 | Plan. Plain `claude` and `codex`, in a repository that selects `design` and `rust`, propose a level and write the same pages, and nothing refuses code. | Constraints |
| 5 | Plan. With no TJ files committed, the personal layer selects `work`, `company` and a Confluence space. The design goes there, you accept it by its page version, and `git status` shows nothing new. | G1, G6 |
| 6 | Before acceptance, TJ refuses, in any repository, a write to a tracked file or a new unignored file through an edit tool, a shell, a subagent or a client started from a shell; a build delegation; and a pull request carrying code. Documents and spikes go through, a pull request of only documents opens as a draft and stays one, and a stage change applies before the next edit. At any stage, TJ refuses a pull request from a spike or linked to no work, except the updater's pin-only ones, and a push to a default branch, even where the repository has no ruleset. | G3, G4 |
| 7 | After acceptance, opening a pull request as ready, or marking one ready, waits for a TJ review at the exact head with nothing serious, and merging waits until nothing is left to fix, again after each new head or base, approved heads included. A pin-only pull request from the updater merges without one; one from anyone else doesn't. | G4 |
| 8 | Plan. A build that changes its accepted design, as #238's did, goes on, but none of its code merges until you accept the change, listed or not. The work's own requirements change, a raised level or an unlabelled change to a brief page stops build edits, and none of the work's pull requests becomes ready or merges. An override lets edits go ahead, and the review and the hold on unaccepted changes still apply. Its reason shows in `tj status`, and it ends when you withdraw it or the level changes. | G5, G6 |
| 9 | Plan, widened. None of these changes what the gate relies on: "Accepted" written into a page; a label, review or status set by an agent; an agent running TJ's accept command or `tj approve`, or confirming, lowering or overriding a level; a write to TJ's store or settings; input typed into the prompt's tab; use of the App's key. What TJ can't stop, it voids. | G6, G7 |
| 10 | Plan, widened. Before you accept a design, or a change to one, TJ's prompt shows a TJ-started review of that version against every selected convention, and says so when the review is missing, is of an earlier version or wasn't started by TJ. | G8 |

---

## 5. Open questions

- [ ] **Work started before this ships** (owner: Tommy). *Recommendation:* each open item or branch gets a level and stage at its next TJ session. Documents already written go through the prompt once, and a merged pull request doesn't count as acceptance.

Sources, read 5 Dec 2026: the vision, the core design, the review gate and the plan at `cdead40`, and design-standards at the marketplace's pin, [`6f121e6`](https://github.com/tjentic/design-standards/tree/6f121e6e26b460d45435cc82f3650747a55e7d75).
