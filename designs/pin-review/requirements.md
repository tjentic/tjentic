# Requirements: TJ passes a pin-only pull request's review by code

| Fact | Value |
| --- | --- |
| Status | Proposed 4 Dec 2026 |
| Level | Full, proposed in [section 6](#6-blast-radius-and-proposed-level) |
| Item | [#376](https://github.com/tjentic/tjentic/issues/376) |
| Design | Written once these requirements are accepted |

### In 30 seconds

- A pull request that only moves tjentic pins waits for Renovate's next run, because only a model `tj review` posts `review`, and Renovate merges only through its ruleset bypass.
- TJ checks such a pull request by code, with no model, and posts a passing `review` itself. Renovate's automerge then merges it once CI passes.
- Any other change gets the normal `tj review`, and Renovate's bypass leaves every ruleset.

---

## 1. The problem

- Every public tjentic repository's `main` ruleset requires `review`, and only a model `tj review` posts it. A pull request that only moves pins needs no model.
- Renovate's pin pull requests merge through a ruleset bypass, and only on a later Renovate run after CI passes. Each new pin rebases the pull request and restarts CI first.
- [marketplace#25](https://github.com/tjentic/marketplace/pull/25) opened at 01:02 on 4 Dec 2026, was rebased 6 times and merged at 23:05, only after a manual retry.
- The bypass is for the Renovate app, not a diff: every Renovate pull request may skip the review.

It is for Tommy, whose sessions get a publisher's merge only once its pin merges, in every public tjentic repository with Renovate's pin group, and for TJ's own pin pull requests once TJ opens them ([#55](https://github.com/tjentic/tjentic/issues/55)).

---

## 2. Goals

1. TJ decides by code, with no model, whether a pull request into its repository's default branch only moves tjentic pins. It judges the whole diff from the merge base with that branch, so a head it passes holds only that branch's commits and pin moves, whatever base it later has.
2. A pin move replaces one commit of a tjentic repository with another of the same repository, wherever Renovate's pin group moves one: a plugin's pin in both marketplace manifests, and a tjentic action, reusable workflow or tool ref in a workflow or action. The design lists each exact form.
3. A pin-only head passes when each new commit is on the first-parent line of its repository's default branch and descends from the commit it replaces. Its `review` says it was checked by code with no model, and lists the moved pins.
4. A pin-only head with a pin to a commit off that line gets a failing `review` that names it.
5. Every other pull request gets the normal `tj review`: one with any other change, one into another branch, and a pin moved back, such as a revert.
6. While TJ runs, a Renovate pin pull request merges through Renovate's automerge once its required checks pass, with no session open, no command run and no wait for Renovate's next run.
7. No ruleset has a bypass actor.

---

## 3. Non-goals

- Reviewing what changed in a publisher between its two pins, or checking pins in a pull request that changes anything else.
- Renovate's other pull requests ([#277](https://github.com/tjentic/tjentic/issues/277)), and TJ opening or merging pin pull requests ([#55](https://github.com/tjentic/tjentic/issues/55)).
- Who may post `review`, which TJ's GitHub App settles ([#192](https://github.com/tjentic/tjentic/issues/192)).
- Private repositories, which have no ruleset, and pins of actions outside tjentic.
- Letting CI's run of "Rulesets hold" read bypass actors.

---

## 4. Constraints

- Nothing in the pull request can change the verdict: what counts as a pin, and the code that checks it, come from outside it.
- The bypass leaves a repository's ruleset only once its pin pull requests get their status.
- It ships in the Rust `tj`, on Linux and Windows.

---

## 5. Done when

1. marketplace#25's diff, both manifests and both workflow files, gets a passing `review` from TJ, with no model run.
2. The same diff with one more changed line anywhere gets the normal `tj review`.
3. A pin to a fork's commit, or to a commit only on a merged branch's side of the default branch, gets a failing `review` that names it.
4. A revert of a pin pull request gets the normal `tj review`, and merges once it passes.
5. A pull request in another tjentic repository that only moves a workflow ref passes the same way.
6. A pull request that changes anything besides a pin move, in a workflow, the Renovate preset or TJ's settings, can't make the check pass it.
7. Each new head of a rebased pin pull request gets its own status, with nobody acting.
8. While TJ runs with no session open, a Renovate pin pull request merges within 10 minutes of its last required CI check passing.
9. No public tjentic ruleset has a bypass actor, and an administrator's run of "Rulesets hold" fails on one. It checks that `review` ran on the latest merged pull request, as for every other required check.

---

## 6. Blast radius and proposed level

**Full**, from `design:levels`' factors and this repository's floor:
- **B5 Control:** it changes what passes the review gate and removes the bypass. The [vision](../../VISION.md#5-how-work-happens) puts a change to TJ's gates at least full.
- **B4 Reach:** a pin merges with no person looking, and a marketplace pin reaches every session.
- **B2 Dependents:** every ruleset, the scripts that write and check them, and the Renovate preset.
- **B1 Reversibility:** `git revert` doesn't undo a ruleset change.

---

## 7. Links

- Replaces, in the review gate: [requirement 5](../review-gate/requirements.md#1-requirements)'s bypass and the [acceptance case](../review-gate/requirements.md#2-acceptance) that a pin pull request merges without a review; the design's [rulesets and Renovate](../review-gate/design.md#26-the-rulesets-and-renovate), [decision D8](../review-gate/design.md#3-decisions) and [Tommy's decision 4](../review-gate/design.md#9-decided-by-tommy). Adds to [requirement 2](../review-gate/requirements.md#1-requirements): a pin-only pull request is checked by code.
- Changes, for pin pull requests, the core design's [live updates and pins](../core.md#34-live-updates-and-pins): TJ watches more than the marketplace, and Renovate's fallback needs TJ running.
- Fits the Rust-only design's [review lanes](../rust-only/design.md#29-review-lanes), stage 9 ([#363](https://github.com/tjentic/tjentic/issues/363)), whose requirements make new features a [non-goal](../rust-only/requirements.md#4-non-goals).
- The plan's [core rebuild](../../plans/migration/PLAN.md#core-rebuild) and its decision D7; the vision's [principles](../../VISION.md#3-principles).

---

## 8. Open questions

- [ ] Must TJ keep running with no session open? (owner: Tommy) The [runtime](../core.md#starting-and-stopping-the-runtime) exits after the last session unless a pull-request wait remains. *Recommendation:* an open pin pull request counts as a wait; with TJ on no machine, it waits until TJ starts.
- [ ] Does the author matter? (owner: Tommy) *Recommendation:* yes. Only Renovate's pull requests and those of an account with write access pass by code; any other gets the normal review.
- [ ] When does it ship? (owner: Tommy) *Recommendation:* after the Rust-only switch, so its accepted requirements stay as they are.

Sources: [#376](https://github.com/tjentic/tjentic/issues/376), [marketplace#25](https://github.com/tjentic/marketplace/pull/25) with its diff and timeline, and the Renovate preset, read 4 Dec 2026.
