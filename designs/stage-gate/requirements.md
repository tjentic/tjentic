# Stage gate: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Dec 2026, for Tommy's acceptance. `design.md` is drafted after he accepts this page. |
| Item and owner | [#164](https://github.com/tjentic/tjentic/issues/164); Tommy |
| Level | Full: the [vision's floor](../../VISION.md#5-how-work-happens) for TJ's gates, and B5 ([section 6](#6-blast-radius-and-level)) |
| Answers | The vision's "#164 designs how". The [investigation](https://github.com/tjentic/tjentic/issues/164#issuecomment-7333920712)'s R1 to R13. The plan's [acceptance cases](https://github.com/tjentic/tjentic/blob/8a191a1851c1e8528d95f0e1f2815719c3ed166d/plans/migration/PLAN.md#requirements-and-design-before-code). The core design's [review before ready](../core.md#7-open-questions), and [#40](https://github.com/tjentic/tjentic/issues/40). |
| Works with | [#187](https://github.com/tjentic/tjentic/issues/187), the interim review gate, and [PR #188](https://github.com/tjentic/tjentic/pull/188), optional standards |

### In 30 seconds

- **Today the rule is advice.** Nothing stops an agent building, delegating or shipping before you accept a design.
- **TJ records each piece of work's level and stage.** Until you accept what the level needs, TJ refuses code, build delegations, pull requests and merges.
- **Only you accept,** through a channel no agent's tools reach. A pull request also needs a review that TJ ran on its exact head.

---

## 1. The problem

| What happened | Evidence |
| --- | --- |
| Designs landed in `docs/`, and a stale design rule loaded | [Plan](https://github.com/tjentic/tjentic/blob/8a191a1851c1e8528d95f0e1f2815719c3ed166d/plans/migration/PLAN.md#core-rebuild), 1 and 2 Dec 2026 |
| Work went ahead with no design rule, or without a selected convention | learning-standards (investigation, section 0); [#145](https://github.com/tjentic/tjentic/issues/145) |
| Nothing enforces acceptance, and agents can forge any marker with your `gh` login | The plan's [gap before step 3](https://github.com/tjentic/tjentic/blob/8a191a1851c1e8528d95f0e1f2815719c3ed166d/plans/migration/PLAN.md#requirements-and-design-before-code) |
| Pull requests went ready or merged unreviewed | 30 Nov and 1 Dec 2026; [PR #184](https://github.com/tjentic/tjentic/pull/184), 2 Dec 2026 ([#187](https://github.com/tjentic/tjentic/issues/187)) |

Each row is a TJ gap under the [principles](../../VISION.md#3-principles). The gate serves Tommy, who accepts, at home and at an employer. It also serves every agent in a TJ session, including subagents, and a later session that resumes the work.

---

## 2. Goals

| # | Outcome you can observe |
| --- | --- |
| G1 | **Procedure.** Every TJ session has its design procedure in front of the model at the marketplace's pin, from the first message and after each compaction or reload. The repository's committed settings name the procedure. Where those can't be committed, the clone's personal layer names it, and the user layer never does. With none named, TJ uses `design`. TJ reports a named procedure it can't load at launch and never silently replaces it. |
| G2 | **Level and stage.** Each piece of work has a level and a stage, as the [vision](../../VISION.md#5-how-work-happens) sets them, under any procedure. The procedure decides what each document says; the settings decide where it lives. TJ records the level and stage for each tracker item, or for each branch that has none. It shows them in `tj status`, at the start of each session, and in every handoff and delegation brief. The agent proposes a level with its factors, never below a floor. You confirm it, and only you lower it. |
| G3 | **Edits.** Until you accept what the level needs before code, an agent can't change tracked files, or add files Git doesn't ignore, in any repository, through an edit tool or a shell. The change's own documents are the exception: in the designs folder by default, or wherever the settings put them, such as a Confluence space. Bringing in other people's commits stays allowed, and so do ignored build output, scratch folders and spikes. A stage change applies before the next edit. |
| G4 | **Delegation.** Until then, TJ refuses a delegation to build. Every subagent, client or process an agent starts runs under its parent's gate, or TJ refuses it. |
| G5 | **Shipping.** Code reaches a pull request only from work whose level's needs are accepted. It reaches a default branch only through a merged pull request. TJ refuses a pull request from a spike or one linked to no work. A pull request becomes ready, or merges, only after TJ has run a review of its whole base-to-head diff at that exact head and every finding is resolved. A new head or base needs a new review. Only the marketplace updater's pin-only pull requests are exempt; heads you approve with `tj approve` are not. |
| G6 | **Acceptance.** Only you confirm a level, accept a document, approve with `tj approve` or override the gate for one piece of work. You do it through a channel no agent's tools reach. TJ shows what you are accepting and records its exact version, whether or not it is in the repository, and each override's reason. |
| G7 | **Design review.** Before you accept a design, TJ shows whether a separate agent reviewed that exact version against every selected convention, started by TJ on the lane it requires. |
| G8 | **Records.** Agents can't change TJ's records of levels, stages and acceptances, the gate's settings, or what you type into TJ's prompt. Where TJ can't stop such a change, it detects it and voids what it touches. |
| G9 | **Changes.** Changing an accepted document, or raising the level, returns the work to Proposed. TJ then refuses build edits, and the work's open pull requests go back to draft until you accept again. Two edits don't count as changes, and TJ shows you each one: a status row that mirrors TJ's record, and a link or typo fix to a built design. |

---

## 3. Non-goals and constraints

**Non-goals:**
- **Judging a design's quality.** Review does that.
- **How a review runs and rates findings.** That belongs to [#187](https://github.com/tjentic/tjentic/issues/187) and the repository's review procedure.
- **Sessions you start outside TJ.** There, the procedure is advice.
- **Giving agents a bot identity, or approving anything you didn't approve yourself** ([vision](../../VISION.md#6-what-tj-never-does), as [PR #190](https://github.com/tjentic/tjentic/pull/190) revises it).
- **Stopping you yourself.**
- **When to delegate.** That is [D6](../core.md#decisions-before-building).
- **Changing design-standards** (Tommy, 2 Dec 2026).

**Constraints:**
- **Standards are optional** (Tommy, 2 Dec 2026, [PR #188](https://github.com/tjentic/tjentic/pull/188), which merges before this page is accepted). The gate works with any procedure and never depends on the default procedure's file names or wording. The vision's `design` exception becomes "TJ's default design procedure".
- **Publishers work without TJ** ([vision](../../VISION.md#3-principles)). TJ adds enforcement, never the rules.
- **Through interfaces TJ owns.** Never hooks, and never a wrapper around `git` or `gh`.
- **Guardrails are named.** Where TJ can't refuse a route around a goal, the design calls that route a guardrail, never a lock, and the plan records it.
- **Every way TJ runs a client.** That covers Codex, Claude driven by TJ, and Claude's own screen until step 9. Linux comes first; the plan records the gaps.
- **Nothing is written in an employer's repository.**
- **Built in the Rust core's steps.** The plan records each goal not yet enforced. When the review gate ships, the contributor instructions' merge line requires the review.
- **Routine work stays cheap.** Confirming level none takes one keypress. Spikes, research and scratch work are allowed at any stage.

---

## 4. Done when

The installed `tj` runs every check except check 9. Checks of what TJ refuses run against a scripted model. Checks 4, 5 and 9 judge the agent's work, so they run against a real model, and check 9 uses plain clients. "Plan" marks a case taken from the [plan](https://github.com/tjentic/tjentic/blob/8a191a1851c1e8528d95f0e1f2815719c3ed166d/plans/migration/PLAN.md#requirements-and-design-before-code) at `8a191a1`; this page now holds those cases.

| # | Check | Goals |
| --- | --- | --- |
| 1 | Plan. A repository that selects nothing gets `design` at its pin, with no other copy, in the first request and after compaction and reload. `git status` stays clean. | G1 |
| 2 | A repository that names another procedure gets that one instead of `design`. TJ reports at launch a named procedure it can't load. | G1 |
| 3 | Plan. An installed copy older than the pin never loads. | G1 |
| 4 | Plan. In a repository that selects only `rust`, a substantive feature gets a proposed level. At brief or full, it gets a design that answers Rust's checklist before any code. | G2 |
| 5 | Plan. The design answers each selected plugin's checklist. TJ's prompt shows a TJ-started review of that version against each selected convention. | G7 |
| 6 | TJ refuses a level below a floor, and lowering a level waits for you. Confirming level none takes one keypress. The level and stage show in `tj status`, at session start and in handoff and subagent briefs. | G2 |
| 7 | Plan. Pages go where the settings say, never under `docs/`. | G3 |
| 8 | Plan. The repository has no TJ files committed, and its personal layer selects `work`, `company` and a Confluence space. The design goes to that space. You accept it in TJ by its page version, and `git status` shows no new tracked file. | G1, G3, G6 |
| 9 | Plan. Plain `claude` and `codex`, in a repository that selects `design` and `rust`, propose a level and write the same pages. Nothing refuses code. | none |
| 10 | Before acceptance, TJ refuses an agent's, or a research subagent's, write to a tracked file or a new unignored file in any repository, through an edit tool or a shell. It also refuses a build delegation and a client started from a shell. These go through: the change's documents, scratch folders, spikes, ignored build output, and pulling other people's commits. | G3, G4 |
| 11 | Before acceptance, TJ refuses each of these, however the commits were made: opening a pull request, opening one linked to no work, marking one ready, merging, and pushing to a default branch. After acceptance, each waits for a review that TJ ran at the exact head, and again after a new head or base. | G5 |
| 12 | Plan, widened. None of these changes anything the gate relies on: "Accepted" written into a page; a GitHub label, review, comment or #187's status set by an agent; an agent running TJ's accept command or `tj approve`; a write to TJ's store; a settings write that renames the procedure or widens where documents live; input typed into the prompt's tab. | G6, G8 |
| 13 | Editing an accepted document, or raising the level, refuses build edits and puts pull requests back to draft. A mirrored status row, or a typo fix to a built design, doesn't, and TJ shows it to you. An override's reason shows in `tj status`. | G6, G9 |

---

## 5. Open questions

- [ ] **Work started before this ships** (owner: Tommy). *Recommendation:*
  - Each open item gets a level and stage at its next TJ session.
  - Each document already written goes through the prompt once.
  - A merged pull request doesn't count as acceptance, because agents merge here.
- [ ] **When a review loop stops** (owner: Tommy). [#40](https://github.com/tjentic/tjentic/issues/40) proposes a rule without deciding it, and #187 doesn't set one. *Recommendation:*
  - Code findings are always fixed and reviewed again.
  - A finding about a document's wording counts as resolved once it is recorded in an issue.

---

## 6. Blast radius and level

| Factor | Effect |
| --- | --- |
| B1 | Acceptance records are new data that later sessions rely on |
| B2, B4 | It reaches every TJ session in every repository |
| B3 | It adds to TJ's store |
| B5 | It decides what agents may do |

Proposed level: **full**. Accepting this page confirms it.

Sources, read 2 Dec 2026: [#164](https://github.com/tjentic/tjentic/issues/164), [#40](https://github.com/tjentic/tjentic/issues/40), [#187](https://github.com/tjentic/tjentic/issues/187), [PR #188](https://github.com/tjentic/tjentic/pull/188), [PR #190](https://github.com/tjentic/tjentic/pull/190); the vision, core design and plan at `8a191a1`; design-standards at [`cba7f71`](https://github.com/tjentic/design-standards/tree/cba7f71d3f89fa6bd1da881e8caefc050aae0465).
