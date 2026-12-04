# Requirements: no pull request merges without a TJ review of its exact head

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 2 Dec 2026; requirement 4 changed by Tommy, 3 Dec 2026; requirement 2's procedure brought in line with his decision 1 of 2 Dec 2026. Requirements 1, 4, 8 and 9 and [review rounds](#3-review-rounds) Proposed, 4 Dec 2026 |
| Level | Full: it changes what every agent may merge in every tjentic repository |
| Item | [#187](https://github.com/tjentic/tjentic/issues/187), which these mirror; [#308](https://github.com/tjentic/tjentic/issues/308) and [#368](https://github.com/tjentic/tjentic/issues/368) for review rounds |
| Design | [The review gate design](design.md) |

### In 30 seconds

- Reviews were only an instruction. On 2 Dec 2026, [#184](https://github.com/tjentic/tjentic/pull/184) merged after its delegated review ran in the wrong worktree, and a regression got through. Tommy: "this can never happen again".
- `tj review <PR>` reviews the whole pull request at its exact head. It posts one comment and sets a `review` commit status on that head.
- Every tjentic repository's `main` ruleset requires that status. The only exemption is Renovate's pin-only pull requests.
- This is the interim gate until core step 3's "Reviewed before ready" moves it inside TJ ([#40](https://github.com/tjentic/tjentic/issues/40)).

---

## 1. Requirements

| # | Requirement |
| --- | --- |
| 1 | `tj review <PR>`'s first round on a pull request reviews the whole pull request: the diff from its merge base with the base branch to its current head. A later round reviews what requirement 8 says. Every round reviews in a fresh, detached checkout of that exact head, which it creates and removes itself, never in the caller's working folder, and can't see another checkout. |
| 2 | It runs the client's built-in reviewer, Claude Code's `code-review` or `codex review`, whichever the session uses, and that works with no standards selected. It then applies the conventions the repository selects, resolved at that head. The repository names the procedure the review follows in its `.tjentic/config.toml`, such as `review = "dev:review"`, and one for a documentation-only change, such as `review-documents = "documentation:review"`. With none named, TJ's built-in review is the fallback: the client's reviewer, then the conventions with TJ's own instructions. |
| 3 | It posts the findings on the pull request as one comment, naming the head commit and the range reviewed. |
| 4 | It sets a commit status with context `review` on that exact head: `failure` when a serious finding remains, one rated important, CRITICAL or HIGH or that could expose a secret, credential or private file, and `success` otherwise. A MEDIUM or LOW finding doesn't block. One within the pull request's own change is marked for the author to fix in that pull request. A serious finding still open from an earlier round blocks as if found again, unless Tommy waived it (requirement 9). One outside the change, which was there before and which the change doesn't worsen, is filed as an issue in the repository's tracker, one for each file and rule, and the comment names it. A new push leaves the new head with no `review` status. |
| 5 | Every tjentic repository's `main` ruleset requires `review`, so GitHub refuses a merge of an unreviewed head, whoever tries it. Renovate's pin-only pull requests are exempt, through a bypass for the Renovate app, so pins still move unattended. |
| 6 | The ruleset change lands only after `tj review` is released, so merging is never blocked with no way to pass. |
| 7 | Deterministic steps live in TJ's code: the checkout, the range, the convention resolution, the comment and the status, and the round count, the earlier findings and Tommy's decisions. The standards keep only judgment: how to review and how to rate. |
| 8 | A round after the first reviews the change since the last reviewed head, and may read whatever that change touches. It reports each serious finding still open from earlier rounds as fixed or still open. It raises a new finding outside that change only if the finding is serious, never a minor one. When the last reviewed head isn't in the pull request's history any more, after a rebase, it reviews the whole pull request again, and still reports each earlier finding. Its comment names the range it reviewed and the earlier findings it checked. |
| 9 | TJ caps the rounds that end with a serious finding for each pull request. The round that reaches the cap hands its open serious findings to Tommy, each with a recommendation and its reason: fix it and how, waive it and why that is safe, or merge and follow up in an issue. No further round starts for that pull request until Tommy decides. He decides by clicking on GitHub, with no typing: he can allow one more round, and waive any finding handed to him, so that it no longer blocks. A round after the cap that still ends with a serious finding hands over again. |

Requirement 2's conventions aren't yet resolved at the head: until [step 2h](../core.md#step-2h-http-on-tokio-the-marketplace-at-launch-and-plugin-revisions), they are those of the `tjentic` marketplace that a session in your clone loads ([D14](design.md#3-decisions)); the comment names a selected plugin of another marketplace as not reviewed against, and the [plan](../../plans/migration/PLAN.md) records that gap. Requirement 2's Codex case isn't met yet. Codex's read-only sandbox reads every file, so `tj review` refuses Codex until Codex can be confined; [the design's reviewer section](design.md#22-the-reviewer) records why.

---

## 2. Acceptance

| Case | Shown by |
| --- | --- |
| A review run from a different worktree still reviews the pull request's own files | [The design's tests](design.md#5-the-tests) |
| A push after a passing review blocks the merge until `tj review` passes again | The same |
| A repository selecting no standards gets a native review and a status | The same |
| A pull request in a repository selecting `dev` and `python` is checked against both | The same |
| A Renovate pin pull request merges without a review | The same, and [the rollout](design.md#6-running-it) |
| A MEDIUM finding in the change passes the status and is marked to fix in the pull request; a LOW finding outside it is filed as an issue the comment names | The same |
| A finding that could expose a credential fails the review, whatever its severity, and is never filed | The same |
| A second round on a pull request whose only change fixes the first round's findings reports each as fixed and raises nothing outside that change unless it is serious | The same |
| A later round's comment names the range it reviewed and the earlier findings it checked | The same |
| A serious finding a later round doesn't report as fixed still blocks | The same |
| A round after a rebase reviews the whole pull request and still reports each earlier finding | The same |
| Once a pull request reaches the cap, `tj review` starts no round for it, and Tommy has the open findings on GitHub, each with a recommendation | The same, and once on a real pull request |
| After Tommy allows one more round and waives a finding, one round starts, and the waived finding no longer blocks | The same |

Sources: #308 and #368, written by Tommy on 4 Dec 2026, for requirements 1, 4, 8 and 9 as changed that day; his choice the same day that he decides by ticking boxes on GitHub. Before that: [#187](https://github.com/tjentic/tjentic/issues/187), read 2 Dec 2026. Requirement 2's procedure named in `.tjentic/config.toml`: Tommy, 2 Dec 2026 ([the design's decision 1](design.md#9-decided-by-tommy)). Requirement 4's severity rule and filing: Tommy, 3 Dec 2026, relayed by the coordinator of #187.

---

## 3. Review rounds

Requirements 8 and 9 and the changes to 1 and 4 come from [#308](https://github.com/tjentic/tjentic/issues/308) and [#368](https://github.com/tjentic/tjentic/issues/368).

- **The problem.** A pull request's rounds don't settle, because each round reviews the whole pull request from scratch with a fresh reviewer, who reads different parts and finds new things. On 3 and 4 Dec 2026, [#266](https://github.com/tjentic/tjentic/pull/266), [#278](https://github.com/tjentic/tjentic/pull/278), [#279](https://github.com/tjentic/tjentic/pull/279), [#298](https://github.com/tjentic/tjentic/pull/298) and [#300](https://github.com/tjentic/tjentic/pull/300) found 3 to 7 new findings in each round, and nothing merged overnight. [#332](https://github.com/tjentic/tjentic/pull/332) had 12 rounds on 4 Dec 2026, with 10, 8, 6, 4, 7, 5, 4, 2, 5, 5, 2 and 2 serious findings: every one was real, and no round reached zero.
- **Who it's for.** The agents whose pull requests wait on `review`, and Tommy, who decides what a capped pull request does next.
- **Goals.** A pull request settles: a round that only fixes earlier findings passes. Rounds stop at a cap, and the open findings go to Tommy with a recommendation each, instead of to another round.
- **Non-goals.** Changing what a finding is or how severe it is, which `dev:review` owns. Review lanes by kind of change, which is Rust-only stage 9 ([#363](https://github.com/tjentic/tjentic/issues/363)). Stopping an agent that forges Tommy's decision with his `gh` login: like forging the status, that waits for TJ's GitHub App.
- **Constraints.** This is a fix to `main` while it is frozen for the Rust-only switch ([#330](https://github.com/tjentic/tjentic/issues/330)), approved by Tommy on 4 Dec 2026 because every stage pull request must pass `tj review`. So it stays contained, for the Rust-only branch to take by merge, and it changes no store schema, which [stage 1 (#349)](https://github.com/tjentic/tjentic/issues/349) rebuilds from one baseline.
- **Blast radius and level.** Full, as an amendment of this gate's pages: it changes what blocks a merge in every tjentic repository (B5), and the vision sets full as the floor for TJ's gates.
- **Open questions.** How many rounds the cap allows; three is proposed, the first and two more (Tommy).
