# Requirements: no pull request merges without a TJ review of its exact head

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 2 Dec 2026; requirement 4 changed by Tommy, 3 Dec 2026; requirement 3 changed by Tommy, 23 Dec 2026, to continue a comment too long for GitHub in more comments ([#620](https://github.com/tjentic/tjentic/issues/620)); requirement 2's procedure brought in line with his decision 1 of 2 Dec 2026; requirement 2 changed on 4 Dec 2026 by the [Rust-only design](../rust-only/design.md), which Tommy accepted |
| Level | Full: it changes what every agent may merge in every tjentic repository |
| Item | [#187](https://github.com/tjentic/tjentic/issues/187), which these mirror |
| Design | [The review gate design](design.md) |

### In 30 seconds

- Reviews were only an instruction. On 2 Dec 2026, [#184](https://github.com/tjentic/tjentic/pull/184) merged after its delegated review ran in the wrong worktree, and a regression got through. Tommy asked that this never happen again.
- `tj review <PR>` reviews the whole pull request at its exact head. It posts one comment, continued in more when its findings don't fit in one, and sets a `review` commit status on that head.
- Every tjentic repository's `main` ruleset requires that status. The only exemption is Renovate's pin-only pull requests.
- This is the interim gate until core step 3's "Reviewed before ready" moves it inside TJ ([#40](https://github.com/tjentic/tjentic/issues/40)).

---

## 1. Requirements

| # | Requirement |
| --- | --- |
| 1 | `tj review <PR>` reviews the whole pull request: the diff from its merge base with the base branch to its current head. It reviews in a fresh, detached checkout of that exact head, which it creates and removes itself, never in the caller's working folder. A review can't be incremental and can't see another checkout. |
| 2 | *After the switch the [Rust-only design](../rust-only/design.md) builds, decided on 4 Dec 2026, Claude reviews from a Codex session too, until Codex can be confined, and that design replaces the `review` and `review-documents` keys with a `[review]` table.* It runs the client's built-in reviewer, Claude Code's `code-review` or `codex review`, whichever the session uses, and that works with no standards selected. It then applies the conventions the repository selects, resolved at that head. The repository names the procedure the review follows in its `.tjentic/config.toml`, such as `review = "dev:review"`, and one for a documentation-only change, such as `review-documents = "documentation:review"`. With none named, TJ's built-in review is the fallback: the client's reviewer, then the conventions with TJ's own instructions. |
| 3 | It posts the findings on the pull request as one comment, naming the head commit and the range reviewed. When the findings don't fit in one GitHub comment, it continues them in as many more as they need, so every finding can be read. |
| 4 | It sets a commit status with context `review` on that exact head: `failure` when a serious finding remains, one rated CRITICAL or HIGH, by its likelihood and real impact, or that could expose a secret, credential or private file, and `success` otherwise. A MEDIUM or LOW finding doesn't block. One within the pull request's own change is marked for the author to fix in that pull request, and the next review at the new head confirms the fix, or is filed as an issue when the reviewer recommends that. One outside the change, which was there before and which the change doesn't worsen, is filed as an issue in the repository's tracker, one for each file and rule, and the comment names it. A new push leaves the new head with no `review` status. |
| 5 | Every tjentic repository's `main` ruleset requires `review`, so GitHub refuses a merge of an unreviewed head, whoever tries it. Renovate's pin-only pull requests are exempt, through a bypass for the Renovate app, so pins still move unattended. |
| 6 | The ruleset change lands only after `tj review` is released, so merging is never blocked with no way to pass. |
| 7 | Deterministic steps live in TJ's code: the checkout, the range, the convention resolution, the comment and the status. The standards keep only judgment: how to review. TJ says what each severity means, since severity decides what blocks (Tommy, 24 Dec 2026). |

Requirement 2's conventions aren't yet resolved at the head: until [step 2h](../core.md#step-2h-http-on-tokio-the-marketplace-at-launch-and-plugin-revisions), they are those of the `tommystandards` marketplace that a session in your clone loads ([D14](design.md#3-decisions)); the comment names a selected plugin of another marketplace as not reviewed against, and the [plan](../../plans/migration/PLAN.md) records that gap. Requirement 2's Codex case isn't met yet. Codex's read-only sandbox reads every file, so `tj review` refuses Codex until Codex can be confined; [the design's reviewer section](design.md#22-the-reviewer) records why.

---

### Proposed amendment to requirement 2

**For decision, 27 December 2026 ([#870](https://github.com/tjentic/tjentic/issues/870)).** The accepted requirement above still applies. Tommy asked for any capable agent and model, using an explicit model when provided and otherwise the one in use in T3 Code or the terminal. Every adapter must keep the same isolation, two passes, standards and evidence. TJ chooses the lane and alone validates and publishes the result for the reviewed head. Retrying publication preserves the original agent, model, lane, effort and evidence. The [proposal in section 2.2](design.md#reviewing-with-another-agent) covers agents without a built-in review command and how to proceed when the active model is unavailable.

## 2. Acceptance

| Case | Shown by |
| --- | --- |
| A review run from a different worktree still reviews the pull request's own files | [The design's tests](design.md#5-the-tests) |
| A push after a passing review blocks the merge until `tj review` passes again | The same |
| A repository selecting no standards gets a native review and a status | The same |
| A pull request in a repository selecting `dev` and `python` is checked against both | The same |
| A Renovate pin pull request merges without a review | The same, and [the rollout](design.md#6-running-it) |
| A MEDIUM finding in the change passes the status and is marked to fix in the pull request, or is filed when the reviewer recommends that; a LOW finding outside it is filed as an issue the comment names | The same |
| A finding that could expose a credential fails the review, whatever its severity, and is never filed | The same |

Sources: [#187](https://github.com/tjentic/tjentic/issues/187), read 2 Dec 2026. Requirement 2's procedure named in `.tjentic/config.toml`: Tommy, 2 Dec 2026 ([the design's decision 1](design.md#9-decided-by-tommy)). Requirement 4's severity rule and filing: Tommy, 3 Dec 2026, relayed by the coordinator of #187; rating by likelihood and impact, and filing what the reviewer recommends filing: Tommy, 24 Dec 2026 ([#627](https://github.com/tjentic/tjentic/issues/627)).
