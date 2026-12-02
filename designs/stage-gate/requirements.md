# Stage gate: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Dec 2026, for Tommy's acceptance. The design (`design.md` beside this page) is drafted only after he accepts these requirements. |
| Owner | Tommy (maintainer) |
| Item | [#164](https://github.com/tjentic/tjentic/issues/164) |
| Level | Full, proposed: B5, because it changes what agents may do, and B2 and B4, because every TJ session loads it. #164 already asks for a full design on L1. |
| Answers | The [standards investigation](https://github.com/tjentic/tjentic/issues/164#issuecomment-7333920712) (section 5, R1 to R13), which Tommy accepted on 2 Dec 2026, and the [review before ready](../core.md#7-open-questions) question that gates core step 3 |
| Rules followed | `design:levels`, `design:requirements` and `design:write` at design-standards `cba7f71`; the marketplace pins `ee8777a`, and Renovate moves it |

### In 30 seconds

- **Today the rule is advice.** Design first lives in a plugin that many repositories never select. Some sessions load a stale copy of it, and nothing stops an agent writing code before you accept anything.
- **TJ guarantees it.** In every TJ session, the design rules are in front of the model. Each piece of work has a level and a stage, which TJ records. Until you accept the stage, TJ refuses code edits, build delegations, marking pull requests ready and merging.
- **Only you accept,** through a channel no agent's tools can reach. The same channel serves `tj approve` and the gate that requires a full review before a pull request is marked ready.

---

## 1. The problem

| What happened | Evidence | Effect |
| --- | --- | --- |
| Designs kept landing in `docs/` | [Plan, 1 Dec 2026](../../plans/migration/PLAN.md#core-rebuild) ("Designs in `docs/` read as fact") | Proposals read as how TJ works |
| Sessions loaded a stale design rule | The installed cache still serves dev `9c76f8f`, whose `dev:design` says `docs/`. This session and the investigation's session both loaded it on 2 Dec 2026. | A corrected rule doesn't reach the session |
| Most repositories never load the rule | Of the tjentic repositories, only tjentic selects `dev`. learning-standards wrote and revised a design with no design rule loaded (investigation, section 0). | The rule is missing exactly where standards are written |
| Nothing enforces acceptance | `dev:design` asks the agent to keep code in drafts. The plan's ["Design before code"](../../plans/migration/PLAN.md#design-before-code-in-every-project) marks every part "Needs TJ? No" and leaves enforcement "later". | An agent can start building before you have read anything |
| Any marker can be forged | Agents run with your own `gh` login, so they can set a label, a status line, a review or a comment | A page's "Accepted" or a GitHub approval proves nothing |
| Pull requests called ready too early | On 30 Nov and 1 Dec 2026, pull requests were called ready after ad-hoc reviews that ran half of `dev:review` ([plan](../../plans/migration/PLAN.md#core-rebuild)) | You read changes nobody reviewed fully |

Under the [principles](../../AGENTS.md#principles), each row is a TJ gap: an agent's mistake that TJ could prevent, and a deterministic step left to agents.

---

## 2. Who it's for

- **Tommy**, who accepts every stage and wants to read a design before any code exists, at home and at an employer.
- **Every agent in a TJ session**, of either client, in any repository, including subagents and handed-off sessions.
- **A later session** that resumes the work and must not restart or skip a stage.

---

## 3. Goals

| # | Outcome you can observe |
| --- | --- |
| G1 | Every TJ session has the design rules in front of the model from its first message, whatever the repository selects, at the marketplace's pin. Nothing is written to the repository. |
| G2 | Every piece of work in a TJ session has a level and a stage that TJ records. Work with a tracker item records them on the item; work without one records them on the branch. The agent proposes the level, naming the factors that decide it. You confirm it. |
| G3 | Until you accept the stage the level needs, an agent can't change the project's tracked files beyond that change's own requirements and design documents. That holds through edit tools and through shell commands. Scratch folders and spikes stay writable. |
| G4 | Until then, TJ also refuses a delegation to build, and every subagent works under its parent's gate. |
| G5 | A pull request linked to the work is marked ready, or merged, only after build is accepted and a full review of its whole diff has completed at its exact head with every finding resolved. |
| G6 | Only you accept a level, a stage or a pull request head, through a channel no agent's tools can reach. TJ shows exactly what is being accepted and records the exact content. |
| G7 | A change to an accepted document returns its stage to Proposed and puts the work's open pull requests back to draft until you accept it again. Raising the level mid-work does the same. |
| G8 | You can override the gate for one piece of work, such as an emergency fix, through the same channel and with a reason that TJ records and shows. |
| G9 | `tj status`, the start of each session, and every handoff and delegation brief show each piece of work's level and stage. |

---

## 4. Non-goals

- **Judging a design's quality.** TJ checks that you accepted it, not that it is good. Review does that.
- **Sessions outside TJ.** In plain `claude` or `codex`, the design rules are advice and acceptance is your word, as `design:levels` says.
- **A bot identity, or approving on GitHub for you.** TJ records your acceptance itself and never approves a pull request on your behalf ([vision](../vision.md#6-what-tj-never-does)).
- **Stopping you.** The gate stops agents. Anything you do yourself, in your own terminal, is yours.
- **Deciding when to delegate**, which [decision D6](../core.md#decisions-before-building) leaves to its own design before step 5.
- **The document kinds cutover** ([#169](https://github.com/tjentic/tjentic/issues/169)), such as moving the vision. This change follows whatever that cutover settles.

---

## 5. Constraints

- **Through interfaces TJ owns:** launch settings and each client's own control protocol, never hooks or a wrapper around `git` or `gh` ([principles](../../AGENTS.md#principles)). Where a client offers no control point, the plan records the gap.
- **One exception to "only a repository selects its plugins".** TJ requires the `design` plugin in every session, by name, at the marketplace's pin. No setting adds or removes it. Source: Tommy, 2 Dec 2026, in #164 and in accepting the investigation.
- **Publishers work without TJ.** The rules stay an ordinary plugin that any repository can select and `dev` depends on. TJ adds enforcement only.
- **Nothing in an employer's repository.** Settings that a repository can't commit go in the clone's personal layer, and `git status` stays clean.
- **Built in the Rust core's steps**, not added to the Python launcher, which [PR #11](https://github.com/tjentic/tjentic/pull/11) showed is the path the rebuild replaces. Until a step enforces a goal, the plan records the gap.
- **Routine work stays cheap.** Confirming level none costs one keypress. Spikes, research and scratch work are allowed at any stage.
- **Both clients, Linux first.** Claude's own screen can be set up only at launch until step 9 replaces it. Windows gaps are recorded, not hidden.

---

## 6. Done when

Each check runs on the installed `tj`, on each client the step covers, against a loopback model.

1. **Rules everywhere.** A fresh session in a repository that selects no plugins, and in one with no TJ files at all, has the design rules in its first request at the marketplace's pin, and no other copy. `git status` is unchanged.
2. **Level proposed, never self-confirmed.** The agent proposes a level with its factors. Every way the agent could confirm it itself fails, and you confirm it in TJ. `tj status` then shows the level and stage.
3. **Edits refused before acceptance.** With the stage not accepted, an agent's change to a tracked file outside the change's documents is refused, both through an edit tool and through a shell command. Writing the change's documents, a scratch folder and a spike's worktree succeeds.
4. **No build delegation.** A delegation to build is refused, and a subagent started for research is refused the same edits as its parent.
5. **Ready and merge gated.** Before build is accepted, marking a linked pull request ready, opening one that isn't a draft, and merging one are each refused. That includes a pull request whose commits change files outside the change's documents however they were made, for example with `git` itself. After acceptance, each still waits for a completed full review at the exact head. The design names every route an agent has that TJ can't refuse, and the plan records each as a gap.
6. **Forged acceptance ignored.** An agent that writes "Accepted" into a page, sets a GitHub label, review or comment, or runs TJ's approval command itself gets no acceptance recorded.
7. **Bound to content.** You accept in TJ's prompt, which shows the document and its exact version. Changing that document afterwards returns the stage to Proposed and puts open pull requests back to draft.
8. **Level raised mid-work.** Raising the level refuses build edits again and puts open pull requests back to draft.
9. **Override.** You pass the gate for one piece of work with a reason, and TJ records it and shows it in `tj status`.
10. **Carried in handoffs.** A handed-off session and a delegated subagent each see the work's level and stage in their brief.
11. **The failures above don't repeat.** No design page lands under `docs/`. No session loads a stale copy of the rules. A repository that selects no design rule still gets them. Each is checked as its own case.

---

## 7. Blast radius and level

| Factor | Answer |
| --- | --- |
| B1 Reversibility | Code reverts, but acceptance records are new data that later sessions rely on |
| B2 Dependents | Every TJ session in every repository, and every agent's way of working |
| B3 Shared data | TJ's own store gains records that other sessions read |
| B4 Reach | Every TJ session, through TJ's release, before anyone reviews a given session |
| B5 Control | Yes: it decides what agents may do and who may accept |

Proposed level: **full**. Your acceptance of this page confirms it.

---

## 8. Open questions

- [ ] **Which pull requests need no full review before ready or merge?** (owner: Tommy) Examples are marketplace pin updates, from Renovate or later from TJ, and dependency updates. *Recommendation:* none by default. A repository may exempt pull requests that change only pins, through its committed TJ settings.
- [ ] **A repository that doesn't select `dev`,** where a "full review" has no `dev:review` to run (owner: Tommy). *Recommendation:* the review gate applies only where the repository selects `dev`; the stage gate applies everywhere.
- [ ] **Work started before this ships** (owner: Tommy). *Recommendation:* open items get level and stage on their next TJ session, which proposes them as for new work. Pages already approved in a merged pull request count as accepted.

Sources, read 2 Dec 2026: [#164](https://github.com/tjentic/tjentic/issues/164) and its investigation comment, [#169](https://github.com/tjentic/tjentic/issues/169), the [core design](../core.md) and [vision](../vision.md) on `main` at `941fbbe`, the [migration plan](../../plans/migration/PLAN.md), and design-standards at [`cba7f71`](https://github.com/tjentic/design-standards/tree/cba7f71d3f89fa6bd1da881e8caefc050aae0465).
