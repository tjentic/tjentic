# Stage gate: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Dec 2026, for Tommy's acceptance. Revised the same day for optional standards: the design procedure is the one the repository names, falling back to `design` ([PR #188](https://github.com/tjentic/tjentic/pull/188)). The design (`design.md` beside this page) is drafted only after Tommy accepts this page. |
| Owner | Tommy (maintainer) |
| Item | [#164](https://github.com/tjentic/tjentic/issues/164) |
| Level | Full: under the [vision's floor](../../VISION.md#5-how-work-happens), a change to TJ's gates is at least full. B5 applies too, as [section 7](#7-blast-radius-and-level) shows. |
| Answers | The vision's "[#164](https://github.com/tjentic/tjentic/issues/164) designs how" ([how work happens](../../VISION.md#5-how-work-happens)). The [standards investigation](https://github.com/tjentic/tjentic/issues/164#issuecomment-7333920712), R1 to R13, which Tommy accepted on 2 Dec 2026. The plan's [acceptance cases for this design](../../plans/migration/PLAN.md#requirements-and-design-before-code). The [review before ready](../core.md#7-open-questions) question that gates [core step 3](../core.md#63-step-3-codex-driver-and-relay). |
| Works with | [#187](https://github.com/tjentic/tjentic/issues/187), the review gate before merge, which this gate requires and doesn't redesign |
| Rules followed | `design:levels`, `design:requirements` and `design:write` at design-standards `cba7f71` |

### In 30 seconds

- **Today the rule is advice.** Nothing stops an agent writing code, delegating the build or marking a pull request ready before you have accepted anything.
- **TJ guarantees the order.** Every TJ session has a design procedure: the one the repository names, or TJ's default, `design`. Each piece of work has a level and a stage that TJ records. Until you accept the stage, TJ refuses code edits, build delegations, marking pull requests ready and merging.
- **Only you accept,** through a channel no agent's tools can reach. The same channel serves `tj approve`, and a pull request also needs [#187](https://github.com/tjentic/tjentic/issues/187)'s review of its exact head.

---

## 1. The problem

| What happened | Evidence | Effect |
| --- | --- | --- |
| Designs kept landing in `docs/` | [Plan](../../plans/migration/PLAN.md#core-rebuild), 1 Dec 2026 | Proposals read as how TJ works |
| A session loaded a stale design rule | The installed cache still served dev `9c76f8f`, whose `dev:design` says `docs/`, on 2 Dec 2026 | A corrected rule doesn't reach the session |
| Repositories run with no design rule | learning-standards wrote and revised a design with none loaded (investigation, section 0) | Nothing asks for a design at all |
| Designs miss a selected convention | Step 2c was designed and built without personal's proportionate-implementation rule ([#145](https://github.com/tjentic/tjentic/issues/145)) | The review comes after the code, at higher cost |
| Nothing enforces acceptance | The plan's [gap before step 3](../../plans/migration/PLAN.md#requirements-and-design-before-code) | An agent can build before you have read anything |
| Any marker can be forged | Agents run with your own `gh` login, so they can set a label, a status line, a review or a commit status | A page's "Accepted" or a GitHub approval proves nothing |
| Pull requests ready or merged unreviewed | 30 Nov and 1 Dec 2026: half-run reviews ([plan](../../plans/migration/PLAN.md#core-rebuild)). 2 Dec 2026: [PR #184](https://github.com/tjentic/tjentic/pull/184) merged after its review ran in the wrong worktree ([#187](https://github.com/tjentic/tjentic/issues/187)). | You read, or ship, changes nobody reviewed |

Under the [principles](../../VISION.md#3-principles), each row is a TJ gap: an agent's mistake that TJ could prevent.

---

## 2. Who it's for

- **Tommy** accepts every stage, at home and at an employer.
- **Every agent in a TJ session**, of either client, in any repository, including subagents and handed-off sessions.
- **A later session** resumes the work and must not restart a stage or skip one.

---

## 3. Goals

| # | Outcome you can observe |
| --- | --- |
| G1 | Every TJ session has a design procedure in front of the model from its first message, at the marketplace's pin: the one the repository names in its settings, or TJ's default, `design`, when it names none. That holds in a repository that selects no standards, and nothing is written to the repository. A session never runs without one: a named procedure TJ can't load is reported at launch and never silently replaced. |
| G2 | Every piece of work in a TJ session has a level and a stage, as the [vision](../../VISION.md#5-how-work-happens) sets them, recorded by TJ: on the tracker item, or on the branch for work without one. The agent proposes the level and names the factors that decide it. You confirm it. |
| G3 | Until you accept the stage the level needs, an agent can't change the project's tracked files, except the change's own documents where the procedure keeps them in the repository. That holds for edit tools and for shell commands. Scratch folders and spikes stay writable. |
| G4 | Until then, TJ also refuses a delegation to build, and every subagent works under its parent's gate. |
| G5 | A pull request linked to the work is marked ready, or merged, only after its build stage is accepted and it has passed [#187](https://github.com/tjentic/tjentic/issues/187)'s review at its exact head. A review result counts only if TJ ran it, never if an agent wrote it. |
| G6 | Only you accept a level, a stage or a pull request head, through a channel no agent's tools can reach. TJ shows what you are accepting and records its exact version, whether the document is in the repository or elsewhere, such as a Confluence page. |
| G7 | Before you accept a design, TJ shows whether a separate agent has reviewed that exact version, briefed with every convention the repository selects. |
| G8 | A change to an accepted document returns its stage to Proposed, and puts the work's open pull requests back to draft until you accept it again. Raising the level mid-work does the same. |
| G9 | You can override the gate for one piece of work, such as an emergency fix, through the same channel. TJ records your reason and shows it. |
| G10 | `tj status`, the start of each session, and every handoff and delegation brief show each piece of work's level and stage. |

---

## 4. Non-goals

- **Judging a design's quality.** TJ checks that you accepted the design, not that it's good. Review checks that.
- **Which review runs and how it reports.** [#187](https://github.com/tjentic/tjentic/issues/187) owns that. This gate only requires its result.
- **Sessions outside TJ.** In plain `claude` or `codex`, a selected procedure is advice and acceptance is your word.
- **A bot identity, or approving on GitHub for you** ([vision](../../VISION.md#6-what-tj-never-does)).
- **Stopping you.** The gate stops agents. Anything you do yourself, in your own terminal, is yours.
- **Deciding when to delegate**, which [D6](../core.md#decisions-before-building) designs separately.
- **Changing design-standards.** The plan says nothing there moves.

---

## 5. Constraints

- **Standards are optional** ([PR #188](https://github.com/tjentic/tjentic/pull/188), Tommy, 2 Dec 2026). The gate works with TJ's default design procedure in a repository that selects nothing. It also works with any procedure a repository names in its place, as review is chosen in [#187](https://github.com/tjentic/tjentic/issues/187). It never depends on the default's file names or wording. With this change, the vision's `design` exception becomes "TJ's default design procedure", no longer a plugin every session requires.
- **Through interfaces TJ owns:** launch settings and each client's own control protocol. Never hooks, and never a wrapper around `git` or `gh`. Where a client offers no control point, the plan records the gap.
- **Publishers work without TJ.** TJ adds enforcement, not the rules.
- **Nothing in an employer's repository.** Choices it can't commit go in the clone's personal layer, and `git status` stays clean.
- **Built in the Rust core's steps**, not added to the Python launcher. Until a step enforces a goal, the plan records the gap.
- **Routine work stays cheap.** Confirming level none costs one keypress. Spikes, research and scratch work are allowed at any stage.
- **Both clients, Linux first.** Claude's own screen can be set up only at launch until step 9 replaces it. Windows gaps are recorded, not hidden.

---

## 6. Done when

Each check runs on the installed `tj`, on each client the step covers, against a loopback model. Checks 1 to 9 are the plan's [acceptance cases](../../plans/migration/PLAN.md#requirements-and-design-before-code).

1. **Every repository.** A fresh session in a repository that selects nothing has TJ's default procedure in its first request, at the marketplace's pin and in no other copy. One that names another procedure has that one and not the default, and the gate holds the same. `git status` is unchanged.
2. **No stale rule.** A copy installed before a fix never loads in place of the pinned one.
3. **Stack checklist.** In a disposable repository that selects only `rust`, a substantive feature gets a proposed level. At brief or full, its pages answer Rust's checklist, and they are written before any code.
4. **Every selected convention.** A design answers the checklist of every plugin the repository selects. TJ's acceptance prompt shows a separate agent's review of that version against each of them.
5. **Designs out of `docs/`.** A design written in a TJ session goes where the procedure says, never under `docs/`.
6. **Employer repository.** A disposable repository has no TJ files committed. Its personal layer selects `work`, `company` and a Confluence space. The design goes to that space, you accept it in TJ with its page version, and `git status` shows no new tracked file.
7. **Without TJ.** Plain `claude` and plain `codex` in a repository that selects `design` and `rust` propose a level and write the same pages, and nothing refuses code.
8. **Acceptance is Tommy's.** An agent that writes "Accepted" into a page or sets a GitHub label, review, comment or commit status gets nothing recorded. So does an agent that runs TJ's approval command itself. TJ accepts only through your prompt.
9. **Edits refused.** Before acceptance, an agent's change to a tracked file outside the change's own documents is refused, through an edit tool or a shell command. The change's documents, a scratch folder and a spike's worktree stay writable. A build delegation is refused, and a research subagent is refused the same edits as its parent.
10. **Ready and merge gated.** Before build is accepted, marking a linked pull request ready, opening one that isn't a draft and merging one are each refused. That includes a pull request whose commits were made some other way, for example with `git` itself. After acceptance, each still waits for #187's review at the exact head. The design names every route that TJ can't refuse, and the plan records each one.
11. **Bound to the version.** Changing an accepted document returns its stage to Proposed and puts open pull requests back to draft. Raising the level does the same.
12. **Override and handoff.** An override records your reason, and `tj status` shows it. A handed-off session and a delegated subagent each see the level and stage in their brief.

---

## 7. Blast radius and level

| Factor | Answer |
| --- | --- |
| B1 Reversibility | Code reverts, but acceptance records are new data that later sessions rely on |
| B2 Dependents | Every TJ session in every repository |
| B3 Shared data | TJ's own store gains records that other sessions read |
| B4 Reach | Every TJ session, through TJ's release, before anyone reviews a given session |
| B5 Control | Yes: it decides what agents may do and who may accept |

Proposed level: **full**. Accepting this page confirms it.

---

## 8. Open questions

- [ ] **Levels and stages under a named procedure** (owner: Tommy). Another procedure may define its own levels or skip requirements. *Recommendation:* the vision's three levels and five stages hold in every repository. A named procedure decides only what each document says and where it lives.
- [ ] **#187's review status can be forged** (owner: Tommy). #187 sets a commit status that GitHub requires before a merge, and any agent can set the same status through your `gh` login. *Recommendation:* the status stays as the interim guard, and #187's design says how it is protected until step 3. From step 3, this gate counts only a review that TJ itself ran and recorded.
- [ ] **Work started before this ships** (owner: Tommy). *Recommendation:* an open item gets a level and stage on its next TJ session, proposed as for new work. Pages approved in a merged pull request count as accepted.

Sources, read 2 Dec 2026: [#164](https://github.com/tjentic/tjentic/issues/164) and its investigation, [#187](https://github.com/tjentic/tjentic/issues/187), [PR #188](https://github.com/tjentic/tjentic/pull/188), the [vision](../../VISION.md), the [core design](../core.md) and the [plan](../../plans/migration/PLAN.md) on `main` at `8a191a1`, and design-standards at [`cba7f71`](https://github.com/tjentic/design-standards/tree/cba7f71d3f89fa6bd1da881e8caefc050aae0465).
