# Requirements: no pull request merges without a TJ review of its exact head

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 4 Dec 2026 ("sound. im happy with this then"). Requirements 5 and 6 unchanged since their acceptance on 2 Dec 2026; the rest rewritten as a review system that holds no publisher's vocabulary and settles in rounds ([#308](https://github.com/tjentic/tjentic/issues/308), [#368](https://github.com/tjentic/tjentic/issues/368)). Accepted before: 2 Dec 2026, with requirement 4 changed by Tommy on 3 Dec 2026 |
| Level | Full: it changes what every agent may merge in every tjentic repository (B5), and the vision sets full as the floor for TJ's gates |
| Item | [#187](https://github.com/tjentic/tjentic/issues/187) for the gate; [#308](https://github.com/tjentic/tjentic/issues/308) and [#368](https://github.com/tjentic/tjentic/issues/368) for rounds |
| Design | [The review gate design](design.md) |

### In 30 seconds

- `tj review <PR>` reviews a pull request at its exact head, posts one comment and sets a `review` commit status, which every tjentic repository's `main` ruleset requires.
- TJ is the review **engine**: the checkout, the rounds, the findings list, the cap, the handover, the comment and the status. It works the same in every repository and holds no publisher's words for kinds, severities or rules.
- **Review skills** are the customisation: what to check, how to rate, and which findings block. A repository picks them; any publisher's skill works. In Tommy's, `dev:review` is the shared review, how to find and rate, and `personal:review` builds on it for his own repositories: a convention breach blocks whatever its severity, and how findings read in TJ's comment. Someone else's skills can say otherwise.
- Two modes. **Gate**, in a repository that turns it on: TJ posts its own comment and sets the status, as tjentic's repositories do. **Assist**, reviewing anyone else's pull request: TJ posts nothing as you and sets no status, and puts the review skill's comments, in that skill's words, into a pending review on GitHub for you to edit and submit.
- A review skill can build on another: `personal:review` and `work:review` both follow `dev:review`, one for Tommy's gated repositories and one for his work, where it writes each finding as a comment in his work style.
- Rounds settle: the first reviews the whole pull request, each later one only what changed since, and every finding is tracked by ID until it is fixed, waived or dropped. After a capped number of failing rounds, TJ hands the open findings to the person who decides, with a recommendation each.

---

## 1. Requirements

| # | Requirement |
| --- | --- |
| 0 | **Two modes.** In **gate** mode, which a repository turns on in its TJentic settings, TJ records the review on the pull request and sets its `review` status, as requirements 7, 10 and 11 say. In **assist** mode, for any other pull request, TJ posts nothing under the developer's name, sets no status and files no issue: it puts each finding, worded by the review skill, into a pending review on the pull request, which only the developer sees until they edit and submit it. |
| 1 | **The checkout.** Every round reviews in a fresh, detached checkout of the pull request's exact head, which TJ creates and removes itself, never in the caller's working folder, and which can't see another checkout. |
| 2 | **What a round reviews.** The first round reviews the whole pull request: the diff from its merge base with the base branch to its head. A later round reviews the change since the last reviewed head, and may read the rest of the pull request for context. When the last reviewed head isn't in the pull request's history any more, after a rebase, the round reviews the whole pull request again. A run at a head already reviewed is not a new round. |
| 3 | **Who reviews.** A round runs the client's built-in reviewer, then each review skill the repository selects for the changed files. The repository maps file patterns to review skills, each with the lane it runs on, in its TJentic settings read at the base branch's head, so a pull request can't loosen its own review. In assist mode the developer's own TJentic settings choose the review skill, since another repository's settings don't speak for them. A review skill can build on another, as `personal:review` and `work:review` build on `dev:review`. Each skill can use every plugin the repository selects, wherever that plugin keeps its skills. With no review skill, the built-in reviewer alone reviews. |
| 4 | **No publisher's vocabulary in TJ.** TJ fixes no kinds, severities, rule names or plugin folder layout. A review skill from any publisher works if it returns, for each finding, where it is, what is wrong, why it matters and whether it blocks; it may add a label of its own, which TJ shows and never reads, and the words TJ shows: the finding's text in gate mode's record, or the comment in assist mode. With no review skill, the record shows the built-in reviewer's words. |
| 5 | Every tjentic repository's `main` ruleset requires `review`, so GitHub refuses a merge of an unreviewed head, whoever tries it. Renovate's pin-only pull requests are exempt, through a bypass for the Renovate app, so pins still move unattended. |
| 6 | The ruleset change lands only after `tj review` is released, so merging is never blocked with no way to pass. |
| 7 | **What blocks**, in gate mode. The review skill decides whether each finding blocks, by its own rules. TJ adds one rule of its own: a finding that could expose a secret, credential or private file always blocks and is never published in an issue. With no review skill, the built-in reviewer's important findings block. The `review` status is `failure` while any blocking finding is open, and `success` otherwise. A finding that doesn't block and is about code the pull request didn't change is filed as an issue, one for each file and rule. A new push leaves the new head with no `review` status. |
| 8 | **The findings list.** Each finding gets an ID that stays with it across rounds, and stays open until it is fixed, waived or dropped. A later round gives a verdict on every open finding, fixed or still open, with its evidence; a round that misses one doesn't finish. A finding already settled is raised again only with new evidence, naming its ID. A new finding outside the round's change counts only if it blocks. The list is kept with the pull request on GitHub, so every machine sees it: in gate mode in TJ's record, and in assist mode as the developer's own review threads, so a later review shows what changed since theirs and which of their comments were addressed. |
| 9 | **Disputes.** The author can answer a finding with why it isn't a problem. The next round accepts the answer, and the finding is dropped with the reason shown, or keeps it open. A finding still disputed at the handover goes to the person who decides. |
| 10 | **The cap and the handover**, in gate mode. The repository sets how many failing rounds a pull request gets, three unless it says otherwise. TJ hands over at the cap, or earlier when a round fixed none of the open blocking findings and raised new ones. The handover gives each open blocking finding a recommendation and its reason: fix it and how, waive it and why that is safe, or merge and follow it up in an issue. No round starts until someone with write access to the repository decides, by clicking on GitHub with no typing: waive a finding, follow it up in an issue, which files it and stops it blocking, or allow another round. With decisions made and no new commits, TJ works the status out again without a reviewer. A round after the cap that still fails hands over again. The developer can also accept a handed-over pull request without typing anything and without GitHub: the agent runs TJ's accept command, TJ shows a desktop confirmation only the developer can answer, as `pkexec`'s polkit dialog does, and on their yes waives the open findings, records that they passed it, and sets `review` itself. Agents still can't set `review`. |
| 11 | **The record**, in gate mode. Each round posts one comment naming the head, the range reviewed, the round and the cap, each review skill with its plugin's pinned commit, every finding with its ID and status, and the verdict on each earlier finding. |
| 12 | **Deterministic steps live in TJ's code**: the checkout, the range, the rounds, choosing the skills, the findings list and its verdicts, the status, the cap, the handover, reading the decisions, the record, the pending review and the filing. The review skills keep the judgment and the words: what to check, how to rate, what blocks, what to recommend and, in assist mode, how each comment reads. |

Requirement 3's Codex case isn't met yet: Codex's read-only sandbox reads every file, so `tj review` refuses Codex until Codex can be confined; [the design's reviewer section](design.md#22-the-reviewer) records why.

---

## 2. Why, and for whom

- **The problem.** Rounds don't settle, because each reviews the whole pull request from scratch with a fresh reviewer, who reads different parts and finds new things. On 3 and 4 Dec 2026, [#266](https://github.com/tjentic/tjentic/pull/266), [#278](https://github.com/tjentic/tjentic/pull/278), [#279](https://github.com/tjentic/tjentic/pull/279), [#298](https://github.com/tjentic/tjentic/pull/298) and [#300](https://github.com/tjentic/tjentic/pull/300) found 3 to 7 new findings in each round, and nothing merged overnight. [#332](https://github.com/tjentic/tjentic/pull/332) had 12 rounds, with 10, 8, 6, 4, 7, 5, 4, 2, 5, 5, 2 and 2 serious findings, every one real. Blocking only serious findings, the fix of 3 Dec 2026, didn't settle them either, and let small convention breaches merge. TJ also holds `dev:review`'s kinds and severities and reads rules only from its publisher's folder layout, so a repository with other skills gets a review that doesn't fit them, against the principle that standards are optional and any publisher's work.
- **What others found.** Reviewing only the change since the last round is the default in [CodeRabbit](https://docs.coderabbit.ai/reference/review-commands) and [Qodo](https://docs.qodo.ai/code-review/persistent-review-comments); a write-up of Anthropic's internal practice [reports](https://www.realaization.com/blog/four-rules-that-make-an-ai-review-loop-converge) mean rounds to pass falling from 2.08 to 1.32 with it. Copilot re-reviewing the whole pull request on each push drew the same [10, 6, 4, 2, 2 pattern](https://github.com/orgs/community/discussions/189767), and it now [resolves its own fixed findings](https://github.blog/changelog/2026-09-11-auto-resolution-and-analysis-updates-in-copilot-code-review). Review loops cap at three to five rounds and hand to a person, and a loop whose blocking findings don't fall [shouldn't run on](https://www.contrastsecurity.com/security-influencers/when-ai-reviewers-cannot-agree).
- **Not every review is a gate.** Reviewing a colleague's pull request at work, a comment posted in TJ's format under the developer's name is wrong: they want comments in their own voice, which they post themselves. Today Tommy does that with `work:draft-comment`, separately from `dev:review`, though he only ever uses the two together.
- **Who it's for.** The agents whose pull requests wait on `review`; the person who decides a capped pull request, Tommy in tjentic's repositories; and anyone using TJentic with their own review skills.
- **Goals.** A pull request whose last push only fixes its findings passes. Small findings the review skill says block get fixed before merge. Rounds stop at a cap, and the decision goes to a person with a recommendation for each finding. A new kind of check is a new skill, never a change to TJ.
- **Non-goals.** A score out of 100 as the gate: a model's overall quality score [varies most](https://arxiv.org/pdf/2511.07017) of its review outputs, and its threshold means nothing across repositories. Findings from other reviewers, such as Copilot, in the list. Reviewing with Codex before it can be confined. Stopping an agent that forges a decision or the status with the developer's `gh` login, which waits for TJ's GitHub App, whose check run buttons then replace the boxes.
- **Constraints.** Built in steps around the Rust-only switch ([#330](https://github.com/tjentic/tjentic/issues/330)), with `main` frozen for it except for this fix, approved by Tommy on 4 Dec 2026 because every stage pull request must pass `tj review`. The list survives the store's rebuild from one baseline ([#349](https://github.com/tjentic/tjentic/issues/349)), so it isn't kept in TJ's store.

---

## 3. Steps

| Step | Builds | Where |
| --- | --- | --- |
| 1 | Requirements 2, 8, 10 and 11 and the matching parts of 12, with today's reviewer output and blocking rule | `main`, the approved fix: it stops rounds blocking the stage pull requests now |
| 2 | Requirements 3, 4, 7 and 9: review skills by file pattern with a lane each, plugins loaded as a session loads them, and blocking decided by the skill | The Rust-only branch, since it changes the reviewer's output |
| 3 | `dev:review` keeps the shared judgment: how to find, trace and rate a finding, name the bug class and every instance of it, a verdict with evidence for each earlier finding, and a recommendation at the handover. It gives up running the reviewers and resolving conventions, which TJ does, and its rule to review the whole change again. `personal:review` builds on it for Tommy's repositories: a convention breach blocks whatever its severity, and how findings read in TJ's record | dev-standards and personal-standards, after step 2 |
| 4 | Requirement 0's assist mode: the review skill from the developer's settings, its comments into a pending review, and the developer's review threads as the findings list | The Rust-only branch, after step 2 |
| 5 | `work:review`: follows `dev:review`, then writes each finding as a comment in Tommy's work style, and replaces `work:draft-comment` | work-standards, with step 4 |
| 6 | Requirement 10's accept command, as `tj approve`: the developer's batch approval of pull requests, on the desktop confirmation that [#333](https://github.com/tjentic/tjentic/issues/333) asks for, which TJ doesn't have yet on any platform. Until it ships, step 1's tick boxes mean nobody pastes a status command | Its own design, after the Rust-only switch and TJ's command module system, since it is a new command and its confirmation is shared with `tj finish --abandon` (Tommy, 4 Dec 2026) |
| Later | The same review on a branch before its pull request exists, setting no status; the decision as TJ's GitHub App's check run buttons | Designed when taken up |

---

## 4. Acceptance

| Case | Step |
| --- | --- |
| A review run from a different worktree still reviews the pull request's own files | Built |
| A push after a passing review blocks the merge until `tj review` passes again | Built |
| A Renovate pin pull request merges without a review | Built |
| A second round whose only change fixes the first round's findings reports each as fixed by ID and raises nothing outside that change that doesn't block | 1 |
| A blocking finding a later round doesn't report as fixed still blocks, and a round that gives no verdict on it doesn't finish | 1 |
| A round after a rebase reviews the whole pull request and still gives a verdict on each earlier finding | 1 |
| At the cap, or after a round that fixed nothing and raised new findings, `tj review` starts no round, and the comment holds each open finding with a recommendation | 1 |
| Ticking "waive" on every open finding, with no new commits, makes the next `tj review` pass without running a reviewer; ticking "allow another round" starts one | 1 |
| A repository with no review skill gets the built-in review, and its important findings block | 2 |
| A review skill from a publisher that keeps its skills in another layout, with its own labels, reviews a pull request and decides what blocks | 2 |
| A pull request changing Rust and Markdown files runs both mapped skills, each on its lane | 2 |
| In tjentic, with `personal:review` selected, a LOW convention breach in the change blocks until fixed or waived, and the record shows findings in its words | 3 |
| A finding that could expose a credential blocks whatever the skill says, and is never filed | 2 |
| At the cap, the agent runs TJ's accept command; the developer's yes in the desktop confirmation passes the pull request with `review` set by TJ and the acceptance recorded, and an agent that answers nothing gets no pass | 6 |
| Reviewing a pull request in a repository without gate mode, with `work:review` in the developer's settings, leaves a pending review of comments in that style, and posts, submits and sets nothing | 4 and 5 |

Sources: Tommy, 4 Dec 2026, in the session for #308 and #368: small findings still addressed, TJ a configurable review engine holding no publisher's vocabulary, customisation in the review skills, the built-in reviewer wrapped with the skills, the cap, the handover by clicking, who decides, disputes, the steps and their order, the two modes, `personal:review` and `work:review` built on `dev:review`, the latter in place of `work:draft-comment`, and what blocks moved out of `dev:review` into `personal:review`. Requirement 10's accept command: Tommy, [#308](https://github.com/tjentic/tjentic/issues/308), 4 Dec 2026, because today he pastes a `gh api …/statuses` command to pass a capped pull request, as on #332. Requirements 5 and 6: [#187](https://github.com/tjentic/tjentic/issues/187), accepted 2 Dec 2026.
