# Requirements: TJ passes a pin-only pull request's review by code

| Fact | Value |
| --- | --- |
| Status | Proposed 4 Dec 2026 |
| Level | Full, proposed in [section 7](#7-blast-radius-and-proposed-level) |
| Item | [#376](https://github.com/tjentic/tjentic/issues/376) |
| Design | Written once these requirements are accepted |

### In 30 seconds

- A pull request that only moves tjentic pins waits for Renovate's next run, because only a model `tj review` posts `review`, and Renovate merges only through its ruleset bypass.
- TJ checks such a pull request by code, with no model, and posts a passing `review` itself. GitHub then merges it once CI passes.
- Any other change gets the normal `tj review`.
- Renovate's bypass leaves every ruleset.

---

## 1. The problem

- Every tjentic repository's `main` ruleset requires the `review` status, and only a model `tj review` posts it. A pull request that only moves pins needs no model.
- Renovate's pin pull requests merge through a ruleset bypass, and only on a later Renovate run after CI passes. Each new pin rebases the pull request and restarts CI before that run comes.
- [marketplace#25](https://github.com/tjentic/marketplace/pull/25) opened at 01:02 on 4 Dec 2026, was rebased 6 times that day and merged at 23:05, only after a manual retry.
- The bypass is for the Renovate app, not for a diff. It lets every Renovate pull request skip the review; only the Renovate preset keeps automerge to the pin group.

---

## 2. Who it's for

- Tommy, whose sessions get a publisher's merge only once its pin merges.
- Every tjentic repository whose Renovate pin group moves pins, not only the marketplace.
- TJ's own pin pull requests, once TJ opens them ([#55](https://github.com/tjentic/tjentic/issues/55)).

---

## 3. Goals

1. TJ decides by code, with no model, whether a pull request only moves tjentic pins.
2. A pin move replaces one commit of a tjentic repository with another commit of the same repository, wherever Renovate's pin group moves one: a plugin's pin in both marketplace manifests, and a tjentic action, reusable workflow or tool ref in a workflow or action. The design lists each exact form.
3. Each new commit is on its repository's default branch and descends from the commit it replaces.
4. For a pin-only head, TJ posts a passing `review` that says it was checked by code with no model and lists the moved pins. A pin that breaks goal 3 gets a failing `review` that names it.
5. A pull request with any other change gets the normal `tj review`.
6. A pin-only pull request merges once its required checks pass, with no session open, no command run and no wait for Renovate's next run.
7. No ruleset has a bypass actor.

---

## 4. Non-goals

- Reviewing what changed in a publisher between its two pins.
- Renovate's other pull requests, which [#277](https://github.com/tjentic/tjentic/issues/277) reviews.
- Pins of actions outside tjentic, such as GitHub's own.
- Who may post the `review` status, which TJ's GitHub App settles ([#192](https://github.com/tjentic/tjentic/issues/192)).
- TJ opening pin pull requests itself ([#55](https://github.com/tjentic/tjentic/issues/55)).

---

## 5. Constraints

- Nothing in the pull request can change the verdict: what counts as a pin, and the code that checks it, come from outside the pull request.
- The bypass leaves a repository's ruleset only once that repository's pin pull requests get their status.
- It ships in the Rust `tj`, with the [Rust-only switch's review lanes](../rust-only/design.md#29-review-lanes).
- It works on Linux and Windows.

---

## 6. Done when

1. marketplace#25's diff, both manifests and both workflow files, gets a passing `review` from TJ, with no model run.
2. The same diff with one more changed line anywhere gets the normal `tj review`.
3. A pin to a commit that isn't on its repository's default branch, such as a fork's commit, or one older than the commit it replaces, gets a failing `review` that names it.
4. A pull request in another tjentic repository that only moves a workflow ref passes the same way.
5. A pull request that also changes a workflow, the Renovate preset or TJ's settings can't make the check pass it.
6. Each new head of a rebased pin pull request gets its own status, with nobody acting.
7. While TJ runs with no session open, a Renovate pin pull request merges within 10 minutes of its last required CI check passing, before Renovate's next run.
8. No public tjentic ruleset has a bypass actor, and "Rulesets hold" fails on one. It checks that `review` ran on the latest merged pull request, as it does for every other required check.

---

## 7. Blast radius and proposed level

**Full**, from `design:levels`' factors and this repository's floor:
- **B5 Control:** it changes what passes the review gate and takes the bypass out of every ruleset. The [vision](../../VISION.md#5-how-work-happens) puts a change to TJ's gates at least full.
- **B4 Reach:** a passing status merges a pin with no person looking, and a marketplace pin reaches every session.
- **B2 Dependents:** every ruleset, the Renovate preset and the "Rulesets hold" check.
- **B1 Reversibility:** `git revert` doesn't undo a ruleset change.

---

## 8. Links

- Item: [#376](https://github.com/tjentic/tjentic/issues/376). Evidence: [marketplace#25](https://github.com/tjentic/marketplace/pull/25).
- Replaces the review gate's [rulesets and Renovate](../review-gate/design.md#26-the-rulesets-and-renovate) and its decision D8.
- Fits the Rust-only design's [review lanes](../rust-only/design.md#29-review-lanes), built in stage 9 ([#363](https://github.com/tjentic/tjentic/issues/363)).
- The plan's [core rebuild](../../plans/migration/PLAN.md#core-rebuild): one publisher merge means one pin pull request, and decision D7.
- The vision's [principles](../../VISION.md#3-principles): nothing is kept current by hand, and deterministic work is TJ's code.

---

## 9. Open questions

- [ ] Must a pin pull request pass while TJ runs on no machine? (owner: Tommy) *Recommendation:* no. TJ checks it when it next runs, which is when a session could load the pin.
- [ ] Does the author matter? (owner: Tommy) *Recommendation:* no. The diff decides, so a pin pull request TJ opens passes the same way as Renovate's.
