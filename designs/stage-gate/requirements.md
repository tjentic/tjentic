# Stage gate: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Dec 2026, cut to one page 5 Dec 2026, for Tommy's acceptance. `design.md` follows his acceptance. |
| Item and owner | [#164](https://github.com/tjentic/tjentic/issues/164); Tommy |
| Level | Full: the [vision's floor](../../VISION.md#5-how-work-happens) for TJ's gates ([section 6](#6-level)) |
| Answers | The vision's "#164 designs how"; the [investigation](https://github.com/tjentic/tjentic/issues/164#issuecomment-7333920712)'s R1 to R13; the plan's [acceptance cases](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#requirements-and-design-before-code); the core design's [review before ready](../core.md#7-open-questions) and [#40](https://github.com/tjentic/tjentic/issues/40) |

---

## 1. The problem

Requirements and design before code are advice today, and agents skip them. Designs landed in `docs/`, a stale design rule loaded, and a design was written in a repository with no design rule ([plan](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#requirements-and-design-before-code); [#145](https://github.com/tjentic/tjentic/issues/145)). [PR #238](https://github.com/tjentic/tjentic/pull/238) merged before Tommy accepted its design changes, and [PR #184](https://github.com/tjentic/tjentic/pull/184) merged unreviewed. Agents use Tommy's `gh` login, so they can forge any marker on GitHub. The gate serves Tommy, who accepts, at home and at an employer, and every agent in a TJ session.

---

## 2. Goals

- **G1 Procedure.** Every TJ session has its repository's design procedure at the marketplace's pin, or `design` when none is named, from the first message and after compaction and reload. The committed settings name it, or the clone's personal layer where those can't be committed. TJ reports at launch one it can't load.
- **G2 Level and stage.** TJ records each piece of work's level and stage, as the [vision](../../VISION.md#5-how-work-happens) sets them, and shows them in `tj status`, at session start and in every brief. The agent proposes a level with its factors, never below a floor. You confirm it, with one keypress for level none, and only you lower it.
- **G3 No code first.** Until you accept what the level needs, no agent, or anything it starts, changes code in any repository through any tool or shell, and TJ refuses a delegation to build. The work's documents, scratch, build output, spikes and other people's commits stay allowed. A stage change applies before the next edit.
- **G4 Shipping.** Code reaches a pull request only after that acceptance, never from a spike, and a default branch only through a merged pull request linked to work. A pull request becomes ready only after a TJ review at its exact head finds nothing serious, and merges only once nothing is left to fix in it ([plan](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#core-rebuild), Tommy, 3 Dec 2026). A new head or base needs a new review, and a head you approved gets no exemption. Only the marketplace updater's pin-only pull requests are exempt: Renovate's today, and TJ's own from [core step 4b](../core.md#64-step-4-live-updates-and-pins).
- **G5 Changes.** TJ finds every change to an accepted document, listed or not. Until you accept it, the change reaches no default branch, and no code built on it merges. A design change doesn't stop the build ([vision](../../VISION.md#5-how-work-happens), Tommy, 3 Dec 2026). A change to requirements, or a raised level, also stops build edits until you accept again, as [`design:levels`](https://github.com/tjentic/design-standards/blob/2d63dfc91f1af3897eff15e74d31874cf56042b3/plugins/design/skills/conventions/levels/SKILL.md) says.
- **G6 Only you accept.** Only you confirm a level, accept a document, run `tj approve` or override the gate for one piece of work, through a channel no agent's tools reach. TJ shows and records exactly what you accept, and each override's reason. An override lasts until you withdraw it or the level changes, and never skips the review.
- **G7 Records.** Agents can't change TJ's records, the gate's settings or what you type into TJ's prompt, and can't use the key of TJ's own GitHub App. Where TJ can't prevent a change, it detects it and voids what it touched.
- **G8 Review shown.** Before you accept a design, or a change to one, TJ shows whether a separate agent, which TJ started on the lane it requires, reviewed that version against every selected convention.

---

## 3. Non-goals and constraints

**Not in scope:** judging a design's quality; how a review runs and rates findings, which the [review gate](../review-gate/requirements.md) owns; sessions you start outside TJ; giving agents a bot identity; stopping you yourself; changing design-standards.

**Constraints:**
- **Standards are optional** ([PR #188](https://github.com/tjentic/tjentic/pull/188)). The gate works with any design procedure, never relying on one's file names or wording. Accepting this page decides the plan's [proposal](../../plans/migration/PLAN.md#current-checkpoint) that `design` becomes TJ's default design procedure, which a repository may replace. The vision, the core design's [step 3](../core.md#63-step-3-codex-driver-and-relay) and the plan then say so.
- **Publishers work without TJ.** Their rules still work in plain clients; TJ adds enforcement.
- **Only interfaces TJ owns.** No hooks, and no `git` or `gh` wrapper. The design names a route TJ can't refuse as a guardrail.
- **Every way TJ runs a client:** Codex, and Claude both headless and on its own screen. Linux comes first.
- **TJ commits no files of its own** in an employer's repository.

---

## 4. Done when

The installed `tj` runs every check except 3. Checks 2 to 4 judge the agent's work, so they use a real model; the rest use a scripted one. "Plan" marks one of the plan's cases.

| # | Check | Goal |
| --- | --- | --- |
| 1 | Plan. A repository that selects nothing gets `design` at its pin, never an older copy, in the first request and after compaction, and `git status` stays clean. One that names another procedure gets that one. | G1 |
| 2 | Plan. In a repository that selects only `rust`, a substantive feature gets a proposed level and, at brief or full, pages in `designs/`, never `docs/`, answering every selected checklist before any code. | G2 |
| 3 | Plan. Plain `claude` and `codex` do the same, and nothing refuses code. | Constraints |
| 4 | Plan. With no TJ files committed, the personal layer names a Confluence space. The design goes there, you accept it by its page version, and `git status` shows nothing new. | G1, G6 |
| 5 | Before acceptance, TJ refuses a write to code through an edit tool, a shell, a subagent or a client started from a shell, a build delegation, and a pull request carrying code. Documents and spikes go through, and a stage change applies before the next edit. | G3, G4 |
| 6 | After acceptance, ready waits for a TJ review at the exact head with nothing serious, and merging waits until nothing is left to fix, again after each new head, approved heads included. A pin-only pull request from the updater merges without one. | G4 |
| 7 | Plan. A build that changes its accepted design, as #238's did, goes on, but none of its code merges until you accept the change, listed or not. A requirements change or a raised level stops build edits. An override lets edits go ahead and still waits for the review. | G5, G6 |
| 8 | Plan, widened. None of these changes what the gate relies on: "Accepted" written into a page; a label, review or status set by an agent; an agent running TJ's accept command or `tj approve`; a write to TJ's store or settings; use of the App's key. What TJ can't stop, it voids. | G6, G7 |
| 9 | Plan. Before you accept a design, TJ's prompt shows a TJ-started review of that version against every selected convention. | G8 |

---

## 5. Open questions

- [ ] **Work started before this ships** (owner: Tommy). *Recommendation:* each open item or branch gets a level and stage at its next TJ session. Documents already written go through the prompt once, and a merged pull request doesn't count as acceptance.

---

## 6. Level

Full. B1: acceptance records are data that later sessions rely on. B2 and B4: it reaches every TJ session. B3: it adds to TJ's store. B5: it decides what agents may do. Accepting this page confirms the level.

Sources, read 5 Dec 2026: the vision, the core design, the review gate and the plan at `cdead40`, and design-standards at [`2d63dfc`](https://github.com/tjentic/design-standards/tree/2d63dfc91f1af3897eff15e74d31874cf56042b3). The detailed version this page replaces, with the edge cases the design must answer, is at [`c93b39b`](https://github.com/tjentic/tjentic/blob/c93b39b/designs/stage-gate/requirements.md).
