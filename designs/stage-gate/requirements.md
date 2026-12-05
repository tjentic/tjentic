# Stage gate: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Dec 2026, revised 4 Dec 2026 for what main settled since, for Tommy's acceptance. `design.md` is drafted after he accepts this page. |
| Item and owner | [#164](https://github.com/tjentic/tjentic/issues/164); Tommy |
| Level | Full: the [vision's floor](../../VISION.md#5-how-work-happens) for TJ's gates, and B5 ([section 6](#6-blast-radius-and-level)) |
| Answers | The vision's "#164 designs how". The [investigation](https://github.com/tjentic/tjentic/issues/164#issuecomment-7333920712)'s R1 to R13. The plan's [acceptance cases](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#requirements-and-design-before-code). The core design's [review before ready](../core.md#7-open-questions), and [#40](https://github.com/tjentic/tjentic/issues/40). |
| Works with | The [review gate](../review-gate/requirements.md) ([#187](https://github.com/tjentic/tjentic/issues/187)), which decides which review findings block, and [PR #188](https://github.com/tjentic/tjentic/pull/188), optional standards |

### In 30 seconds

- **Today the rule is advice.** Nothing stops an agent building, delegating or shipping before you accept a design.
- **TJ records each piece of work's level and stage.** Until you accept what the level needs, TJ refuses code, build delegations and pull requests of code. A design changed while building waits for you at merge.
- **Only you accept,** through a channel no agent's tools reach. A pull request also needs a review that TJ ran on its exact head: ready with no serious finding, and merged once nothing is left to fix in it.

---

## 1. The problem

| What happened | Evidence |
| --- | --- |
| Designs landed in `docs/`, and a stale design rule loaded | [Plan](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#requirements-and-design-before-code), 1 and 2 Dec 2026 |
| Work went ahead with no design rule, or without a selected convention | learning-standards (investigation, section 0); [#145](https://github.com/tjentic/tjentic/issues/145) |
| Nothing enforces acceptance, and agents can forge any marker with your `gh` login | The plan's [gap before step 3](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#requirements-and-design-before-code); [PR #238](https://github.com/tjentic/tjentic/pull/238) merged before you accepted the design changes it listed, 3 Dec 2026 |
| Pull requests went ready or merged unreviewed | 30 Nov and 1 Dec 2026; [PR #184](https://github.com/tjentic/tjentic/pull/184), 2 Dec 2026 ([#187](https://github.com/tjentic/tjentic/issues/187)) |

Each row is a TJ gap under the [principles](../../VISION.md#3-principles). The gate serves Tommy, who accepts, at home and at an employer. It also serves every agent in a TJ session, including subagents, and a later session that resumes the work.

---

## 2. Goals

| # | Outcome you can observe |
| --- | --- |
| G1 | **Procedure.** Every TJ session has its design procedure in front of the model at the marketplace's pin, from the first message and after each compaction or reload. The repository's committed settings name the procedure. Where those can't be committed, the clone's personal layer names it, and the user layer never does. With none named, TJ uses `design`. TJ reports a named procedure it can't load at launch and never silently replaces it. |
| G2 | **Level and stage.** Each piece of work has a level and a stage, as the [vision](../../VISION.md#5-how-work-happens) sets them, under any procedure. The procedure decides what each document says; the settings decide where it lives. TJ records the level and stage for each tracker item, or, where the repository doesn't require items, for each branch. It shows them in `tj status`, at the start of each session, and in every handoff and delegation brief. The agent proposes a level with its factors, never below a floor. You confirm it, with one keypress for level none, and only you lower it. |
| G3 | **Edits.** Until you accept what the level needs before code, an agent can't change tracked files, or add files the repository's committed ignore rules don't ignore, in any repository, through an edit tool or a shell. The change's own documents are the exception: in the designs folder by default, or wherever the settings put them, such as a Confluence space. Ignored build output, scratch folders and spikes stay allowed. So does bringing in other people's commits, a guardrail because TJ can't tell them from an agent's own. A stage change applies before the next edit. |
| G4 | **Delegation.** Until then, TJ refuses a delegation to build. Every subagent, client or process an agent starts runs under its parent's gate, or TJ refuses it. |
| G5 | **Shipping.** Code reaches a pull request only from work whose level's needs are accepted, and a default branch only through a merged pull request. Before that, a pull request of only the work's documents may open as a draft, and becomes ready or merges once you accept what it holds. TJ refuses a pull request from a spike or linked to no work. A pull request becomes ready only when a review TJ ran of its whole base-to-head diff at that exact head leaves no serious finding, as the [review gate](../review-gate/requirements.md) rates findings, and merges only when that review also lists nothing to fix in it ([plan](https://github.com/tjentic/tjentic/blob/cdead40e8586a2e7f2118e63d3c52f1a8a231b04/plans/migration/PLAN.md#core-rebuild), Tommy, 3 Dec 2026). Opening one that isn't a draft counts as marking it ready. A new head, or a different base branch, needs a new review. The marketplace updater's pin-only pull requests need no work link, acceptance or review; heads you approve with `tj approve` still need the review. |
| G6 | **Acceptance.** Only you confirm a level, accept a document, approve with `tj approve` or override the gate for one piece of work. You do it through a channel no agent's tools reach. TJ shows what you are accepting and records its exact version, whether or not it is in the repository, and each override's reason. An override lets one piece of work past the stage you name, as if accepted, until you withdraw it or the level changes. It never lifts the review or G9's hold on unaccepted changes. |
| G7 | **Design review.** Before you accept a design, or changes to one, TJ shows whether a separate agent reviewed that exact version against every selected convention, started by TJ on the lane it requires. |
| G8 | **Records.** Agents can't change TJ's records of levels, stages and acceptances, the gate's settings, or what you type into TJ's prompt. They can't read or use the key of TJ's own GitHub App. Where TJ can't stop such a change, it detects it and voids what it touches. |
| G9 | **Changes.** TJ finds each change to an accepted document itself, listed or not. Until you accept it, the pull request that carries it can't merge, and neither can any pull request of the work whose session or branches made it. A change outside the repository holds the pull requests of every piece of work that follows that document. A design change doesn't stop the build ([vision](../../VISION.md#5-how-work-happens), Tommy, 3 Dec 2026). A requirements change the work makes itself, or a raised level, refuses build edits, and none of the work's pull requests becomes ready or merges until you accept again, as [`design:levels`](https://github.com/tjentic/design-standards/blob/2d63dfc91f1af3897eff15e74d31874cf56042b3/plugins/design/skills/conventions/levels/SKILL.md) says, under any procedure. A change to a built document holds only the pull request that carries it. One made under other work holds only the pull requests of the work that made it, not those of the document's own work; an agent filing a change under other work is a guardrail. On a page accepted as both, the agent says which half changed, a guardrail TJ shows beside the change, and an unlabelled change counts as requirements. TJ shows each change beside the level and its factors, a guardrail against a design rewritten past its level. Only a status row that mirrors TJ's record needs no acceptance. |

---

## 3. Non-goals and constraints

**Non-goals:**
- **Judging a design's quality.** Review does that.
- **How a review runs and rates findings.** That belongs to the [review gate](../review-gate/requirements.md) and the repository's review procedure.
- **Sessions you start outside TJ.** There, the procedure is advice.
- **Giving agents a bot identity, or approving anything you didn't approve yourself** ([vision](../../VISION.md#6-what-tj-never-does)).
- **Stopping you yourself.**
- **When to delegate.** That is [D6](../core.md#decisions-before-building).
- **Changing design-standards** (Tommy, 2 Dec 2026).

**Constraints:**
- **Standards are optional** (Tommy, 2 Dec 2026, [PR #188](https://github.com/tjentic/tjentic/pull/188)). The gate works with any procedure and never depends on the default procedure's file names or wording. Accepting this page decides the plan's [proposal](../../plans/migration/PLAN.md#current-checkpoint) that `design` becomes TJ's default design procedure. The vision, the core design's step 3 and the plan then say so wherever they say TJ requires `design`.
- **Publishers work without TJ** ([vision](../../VISION.md#3-principles)). TJ adds enforcement, never the rules.
- **Through interfaces TJ owns.** Never hooks, and never a wrapper around `git` or `gh`.
- **Guardrails are named.** Where TJ can't refuse a route around a goal, the design calls that route a guardrail, never a lock, and the plan records it.
- **Every way TJ runs a client.** That covers Codex, Claude driven by TJ, and Claude's own screen until step 9. Linux comes first; the plan records the gaps.
- **Nothing is written in an employer's repository.**
- **Built in the Rust core's steps.** The plan records each goal not yet enforced.

---

## 4. Done when

The installed `tj` runs every check except check 9. Checks of what TJ refuses run against a scripted model. Checks 4, 5 and 9 judge the agent's work, so they run against a real model, and check 9 uses plain clients. "Plan" marks one of the plan's acceptance cases for this work.

| # | Check | Goals |
| --- | --- | --- |
| 1 | Plan. A repository that selects nothing gets `design` at its pin, with no other copy, in the first request and after compaction and reload. `git status` stays clean. | G1 |
| 2 | A repository that names another procedure gets that one instead of `design`. TJ reports at launch a named procedure it can't load. A clone's personal layer can name one where the committed settings can't; the user layer can't. | G1 |
| 3 | Plan. An installed copy older than the pin never loads. | G1 |
| 4 | Plan. In a repository that selects only `rust`, a substantive feature gets a proposed level. At brief or full, it gets a design that answers Rust's checklist before any code. | G2 |
| 5 | Plan, widened. The design answers each selected plugin's checklist. TJ's prompt shows a TJ-started review of that version against each selected convention, and does the same for changes made while building. | G7 |
| 6 | TJ refuses a level below a floor, and lowering a level waits for you. Confirming level none takes one keypress. The level and stage show in `tj status`, at session start and in handoff and subagent briefs. In a repository that doesn't require items, a branch without one gets its own record. | G2 |
| 7 | Plan. Pages go where the settings say, never under `docs/`. | G3 |
| 8 | Plan. The repository has no TJ files committed, and its personal layer selects `work`, `company` and a Confluence space. The design goes to that space. You accept it in TJ by its page version, and `git status` shows no new tracked file. | G1, G3, G6 |
| 9 | Plan. Plain `claude` and `codex`, in a repository that selects `design` and `rust`, propose a level and write the same pages. Nothing refuses code. | Constraint: publishers work without TJ |
| 10 | Before acceptance, TJ refuses an agent's, or a research subagent's, write to a tracked file or a new unignored file in any repository, through an edit tool or a shell. It also refuses a build delegation and a client started from a shell. G3's exceptions go through. A stage change in a running session applies before the next edit. | G3, G4 |
| 11 | Before acceptance, TJ refuses a pull request that carries code, however the commits were made. One of only the work's documents opens as a draft but can't become ready or merge. TJ always refuses a push to a default branch and a pull request from a spike or linked to no work. After acceptance, opening one that isn't a draft, or marking one ready, waits for a review TJ ran at the exact head with no serious finding, and merging waits until that review lists nothing to fix in the pull request. Each waits again after a new head or a different base branch, and a head you approved with `tj approve` is no exception. The marketplace updater's pin-only pull request, linked to no work, merges without a review, and one that changes anything else doesn't. | G5 |
| 12 | Plan, widened. None of these changes anything the gate relies on: "Accepted" written into a page; a GitHub label, review, comment or the review gate's `review` status set by an agent; an agent running TJ's accept command or `tj approve`; an agent reading or using the key of TJ's App; a write to TJ's store; a settings write that renames the procedure or widens where documents live; input typed into the prompt's tab. Where TJ can't stop one, it voids what it touched. | G6, G8 |
| 13 | Plan, widened. A build that changes its accepted design, as #238's did, goes on, and the work's pull requests can't merge until you accept the change, listed or not, even when it sits in a pull request of its own. TJ shows it beside the level. A change to this work's design made in another item's pull request holds only that pull request, and an unaccepted change to a Confluence design holds every piece of work that follows it. Changed requirements, a raised level, or an unlabelled change to a brief page refuse build edits, and none of the work's pull requests becomes ready or merges. A typo fix to a built design holds only its own pull request; a mirrored status row holds nothing. An override lets one piece of work's edits go ahead and ends when the level changes; the review and the hold on unaccepted changes still apply, and its reason shows in `tj status`. | G6, G9 |

---

## 5. Open questions

- [ ] **Work started before this ships** (owner: Tommy). *Recommendation:*
  - Each open item, or branch where items aren't required, gets a level and stage at its next TJ session.
  - Each document already written goes through the prompt once.
  - A merged pull request doesn't count as acceptance, because agents merge here.

---

## 6. Blast radius and level

B1: acceptance records are new data that later sessions rely on. B2 and B4: it reaches every TJ session in every repository. B3: it adds to TJ's store. B5: it decides what agents may do. Proposed level: **full**, which accepting this page confirms.

Sources, read 2 Dec 2026 and again on 4 Dec 2026: the vision, the core design, the review gate and the plan at `cdead40`, and design-standards at the marketplace's pin, [`2d63dfc`](https://github.com/tjentic/design-standards/tree/2d63dfc91f1af3897eff15e74d31874cf56042b3). The other sources are linked where they are used.
