# Stage gate: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Dec 2026, cut to outcomes 5 Dec 2026, for Tommy's acceptance. `design.md` follows his acceptance. |
| Item and owner | [#164](https://github.com/tjentic/tjentic/issues/164); Tommy |
| Level | Full: it changes TJ's gates, the [vision's floor](../../VISION.md#5-how-work-happens) for them. B1: acceptance records are data later sessions rely on. B2 and B4: it reaches every TJ session. B3: it adds to TJ's store. B5: it decides what agents may do. Accepting this page confirms the level. |
| Answers | The vision's "#164 designs how"; the [investigation](https://github.com/tjentic/tjentic/issues/164#issuecomment-7333920712)'s R1 to R13; the plan's [acceptance cases](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#requirements-and-design-before-code); the core design's [review before ready](../core.md#7-open-questions) and [#40](https://github.com/tjentic/tjentic/issues/40) |

### In 30 seconds

- **Today the rule is advice.** Nothing stops an agent building, delegating or shipping before you accept a design.
- **TJ records each piece of work's level and stage,** and refuses code, build delegations and code pull requests until the work has a level and you accept what it needs.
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

- **G1 Procedure.** Every TJ session has its repository's design procedure at the marketplace's pin, `design` unless the settings, committed or personal, name another, from the first message and after compaction and reload. A session whose procedure can't load doesn't start, and says why. Pages go where the settings say, `designs/` by default, never `docs/`, and answer each selected design checklist.
- **G2 Level and stage.** A piece of work is a tracker item, or a branch where the repository doesn't require items. TJ records its level and stage, as the [vision](../../VISION.md#5-how-work-happens) sets them, and shows them in `tj status`, at session start, in every brief, in each pull request and to TJ's review. The agent states the level as the procedure says: at none it starts work, you confirm a brief or full level and any raise, and only you lower one. TJ refuses a level below a floor it reads from the settings or a selected plugin, and gives TJ's review the floors with the level. This repository's floors, prose in the vision today, move to settings TJ reads, and the vision then points to them; a floor TJ can't match to a change stays a guardrail the review checks. Work whose whole approach an accepted design already decides meets its floor at none, as `design:levels` says. The agent names that design; TJ refuses one it has no record of you accepting, or that is built or withdrawn, and gives it to the review with the level. The review judges that it decides the whole approach, a guardrail.
- **G3 No code first.** Until the work has a level, and until you accept what that level needs:
  - no agent, or anything it starts, changes a tracked file or adds one the repository doesn't ignore, in any repository, through any tool or shell;
  - TJ refuses a delegation to build.

  The work's own documents stay writable, in `designs/` or wherever the settings put them, as do scratch, build output, spikes and other people's commits. A stage change applies before the next edit.
- **G4 Shipping.**
  - Code reaches a pull request only after that acceptance, never from a spike. Before it, a pull request of only the work's documents stays a draft.
  - Code reaches a default branch only through a merged pull request linked to work.
  - A pull request is marked or opened ready, or merges, only when a TJ review of its exact head finds nothing serious and nothing to fix, as the core design's [reviewed before ready](../core.md#63-step-3-codex-driver-and-relay) case says (Tommy, 3 Dec 2026). A new head or a retarget needs a new review, for heads you approved too.
  - Only the marketplace updater's pin-only pull requests are exempt from the work link, acceptance and review: Renovate's, under the [review gate's requirement 5](../review-gate/requirements.md#1-requirements), and TJ's own from [core step 4b](../core.md#step-4b-opening-and-merging-pin-pull-requests), which this page adds.
- **G5 Changes.** TJ finds every change to an accepted document, listed or not, and shows it beside the level.
  - Until you accept it, the change reaches no default branch, and no code built on it merges. A design change doesn't stop the build ([vision](../../VISION.md#5-how-work-happens), Tommy, 3 Dec 2026).
  - A change to the work's own requirements, or a raised level, also stops build edits, ready and merge for the work until you accept again, as [`design:levels`](https://github.com/tjentic/design-standards/blob/6f121e6e26b460d45435cc82f3650747a55e7d75/plugins/design/skills/conventions/levels/SKILL.md) says. On a brief's page, a change counts as requirements unless the agent labels it design, a guardrail TJ shows.
- **G6 Only you accept.** Only you confirm a brief or full level or a change of level, accept a document, run `tj approve` or override the gate, through a channel no agent's tools reach. TJ shows and records exactly what you accept and why you override. An override passes one piece of work past a stage you name until you withdraw it or the level changes, and never lifts the review or G5's hold on unaccepted changes.
- **G7 Records.** Agents can't change TJ's records, the gate's settings or what you type into TJ's prompt, and can't use the key of TJ's own GitHub App. Where TJ can't prevent a change, it detects it and voids what it touched.
- **G8 Review shown.** Before you accept a design, or a change to one, TJ shows whether a separate agent, which TJ started on the lane it requires, reviewed that version against every selected convention.

The longer draft at [`c93b39b`](https://github.com/tjentic/tjentic/blob/c93b39bbf0f5939c0f818fe8a640b40f793810a9/designs/stage-gate/requirements.md) binds nothing; the design settles its edge cases, for you to accept with it.

---

## 3. Non-goals and constraints

**Not in scope:** judging a design's quality; how a review runs and rates findings, which the [review gate](../review-gate/requirements.md) owns; sessions you start outside TJ; giving agents a bot identity; stopping you yourself; changing design-standards.

**Constraints:**
- **Standards are optional** ([PR #188](https://github.com/tjentic/tjentic/pull/188)). The gate works with any design procedure, never relying on one's file names or wording.
- **Publishers work without TJ.** Their rules still work in plain clients; TJ adds enforcement.
- **Only interfaces TJ owns.** No hooks, and no `git` or `gh` wrapper. Where that leaves a route TJ can't refuse, such as your own `gh` login reaching GitHub directly, the design names it a guardrail, the plan records it with the step that closes it, and TJ detects its use and voids what it touched. Code that reached a default branch that way, TJ shows you, and it holds the work's pull requests until you accept or revert it. A check of that refusal then tests the detection.
- **Every way TJ runs a client:** Codex, and Claude both headless and on its own screen. Linux comes first, and the plan records the gaps.
- **TJ commits no files of its own** in an employer's repository.

**Accepting this page decides** the plan's [proposal](../../plans/migration/PLAN.md#current-checkpoint) that `design` becomes TJ's default design procedure, which the committed or personal settings may replace, and changes these accepted pages with your date:

| Page | Change |
| --- | --- |
| The vision | `design` is TJ's default design procedure, wherever it says TJ requires it. §5's level table and stage 1 follow [`design:levels`](https://github.com/tjentic/design-standards/blob/6f121e6e26b460d45435cc82f3650747a55e7d75/plugins/design/skills/conventions/levels/SKILL.md): at none the agent states the level and starts. |
| The core design | [Step 3](../core.md#63-step-3-codex-driver-and-relay)'s gate says the same, and [review before ready](../core.md#7-open-questions) records what G4 settles |
| The [Rust-only design](../rust-only/design.md) | `design` is selected only when neither the committed nor the personal settings name another procedure, and its Design review subject covers pages wherever the settings put them |
| The [review gate](../review-gate/requirements.md#1-requirements) | Requirement 5's exemption covers TJ's own pin pull requests |
| The plan | The checkpoint's proposal is decided, and its [requirements and design before code](../../plans/migration/PLAN.md#requirements-and-design-before-code) section says the same |

---

## 4. Done when

The installed `tj` runs every check except 4. Checks 2, 4 and 5 judge the agent's work, so they use a real model; the rest use a scripted one. "Plan" marks one of the plan's cases.

| # | Check | Goal |
| --- | --- | --- |
| 1 | Plan. A repository that selects nothing gets `design` at its pin, never an older copy, in the first request and after compaction and reload, with `git status` clean. One that names another procedure gets it; one whose procedure can't load doesn't start. | G1 |
| 2 | Plan. In a repository that selects only `rust`, a new feature gets a stated level and, at brief or full, pages in `designs/`, never `docs/`, answering every selected checklist before any code. | G1, G2 |
| 3 | A level below a floor in the settings or a selected plugin is refused: where changes to TJ's gate are floored at full, level none for one, unless it names a design TJ recorded you accepting that decides its whole approach, as a core step does. Naming an unaccepted, built or withdrawn design is refused, and one that doesn't cover the change is a review finding. A brief or full level, a raise and a lowering wait for you; none doesn't. The level and stage show in `tj status`, at session start, in briefs, in the pull request and to its review. | G2 |
| 4 | Plan. Plain `claude` and `codex`, in a repository that selects `design` and `rust`, propose a level and write the same pages, and nothing refuses code. | Constraints |
| 5 | Plan. With no TJ files committed, the personal layer selects `work`, `company` and a Confluence space. The design goes there, you accept it by its page version, and `git status` shows nothing new. | G1, G6 |
| 6 | In any repository, before the work has a level and before acceptance: a write through an edit tool, a shell, a subagent or a client started from a shell, a build delegation and a code pull request are refused; documents and spikes go through, and a documents pull request stays a draft. A stage change applies before the next edit. At any stage, a pull request from a spike or linked to no work, other than the updater's pin-only ones, and a push to a default branch, even with no ruleset, are refused. | G3, G4 |
| 7 | After acceptance, opening as ready, marking ready and merging each wait for a TJ review of the exact head with nothing serious or to fix, again after a new head or retarget, approved heads included. The updater's pin-only pull request merges without one; the same change from anyone else doesn't. | G4 |
| 8 | Plan. A build that changes its accepted design, as #238's did, goes on, but none of its code merges until you accept the change, listed or not. A requirements change, a raised level or an unlabelled change to a brief stops build edits, ready and merge. An override lifts that stop, not the review or the hold, shows its reason in `tj status` and ends when withdrawn or the level changes. | G5, G6 |
| 9 | Plan, widened. None of these changes what the gate relies on: "Accepted" written into a page; a label, review or status set by an agent; an agent running TJ's accept command or `tj approve`, or confirming, lowering or overriding a level; a write to TJ's store or settings; input typed into the prompt's tab; use of the App's key. What TJ can't stop, it voids. | G6, G7 |
| 10 | Plan, widened. Before you accept a design, or a change to one, TJ's prompt shows a TJ-started review of that version against every selected convention, and says so when the review is missing, is of an earlier version or wasn't started by TJ. | G8 |

---

## 5. Open questions

- [ ] **Work started before this ships** (owner: Tommy). *Recommendation:* each open item or branch gets a level and stage at its next TJ session. Documents already written go through the prompt once, and a merged pull request doesn't count as acceptance.

Sources, read 5 Dec 2026: the vision, the core design, the review gate and the plan at `cdead40`, and design-standards at the marketplace's pin, [`6f121e6`](https://github.com/tjentic/design-standards/tree/6f121e6e26b460d45435cc82f3650747a55e7d75).
