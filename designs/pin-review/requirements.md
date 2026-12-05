# Requirements: TJ passes a pin-only pull request's review by code

| Fact | Value |
| --- | --- |
| Status | Proposed 4 Dec 2026 |
| Level | Full, as the [blast radius](#6-blast-radius-and-proposed-level) shows |
| Item | [#376](https://github.com/tjentic/tjentic/issues/376) |
| Design | Written once these requirements are accepted |

### In 30 seconds

- A pull request that only moves tjentic pins waits for Renovate's next run, because only a model `tj review` posts `review`, and Renovate merges only through its ruleset bypass.
- TJ checks such a pull request by code, with no model, and posts a passing `review` itself. Renovate's automerge then merges it once CI passes.
- Any other change gets the normal `tj review`, and Renovate's bypass leaves every ruleset.

---

## 1. The problem

- Every public tjentic repository's `main` ruleset requires `review`, and only a model `tj review` posts it. A pin move needs no model.
- Renovate merges its pin pull requests through a ruleset bypass, only on a later run after CI passes. Each new pin rebases the pull request and restarts CI first. [marketplace#25](https://github.com/tjentic/marketplace/pull/25) opened at 01:02 on 4 Dec 2026, was rebased 6 times and merged at 23:05, only after a manual retry.
- The bypass is for the Renovate app, not a diff: every Renovate pull request may skip the review.

How marketplace#25 waited, in order:

```mermaid
sequenceDiagram
    participant Pub as A publisher
    participant Ren as Renovate
    participant PR as Pin pull request
    participant CI as CI
    Pub->>Ren: 1 merges a change
    Ren->>PR: 2 moves the pin
    PR->>CI: 3 starts the checks
    Pub->>Ren: 4 merges another change
    Ren->>PR: 5 moves the pin again
    PR->>CI: 6 restarts the checks
    Note over Ren,CI: 4 to 6 repeated 6 times on 4 Dec 2026
    CI-->>PR: 7 checks pass
    Ren->>PR: 8 merges on its next run, through the bypass
```

| # | What happens |
| --- | --- |
| 1, 4 | A publisher such as dev-standards merges to `main` |
| 2, 5 | Renovate rebases the pin pull request onto the new commit |
| 3, 6 | The new head starts CI again; `review` never gets a status |
| 7 | CI passes on the latest head |
| 8 | Renovate merges only on a run after 7, skipping `review` through its bypass; on 4 Dec that run came only after a manual retry |

It is for Tommy, whose sessions get a publisher's merge only once its pin merges; every public tjentic repository with Renovate's pin group; and TJ's own pin pull requests, once TJ opens them ([#55](https://github.com/tjentic/tjentic/issues/55)).

---

## 2. Goals

1. TJ decides by code, with no model, whether a pull request into its repository's default branch only moves tjentic pins: each commit it adds to that branch moves pins and nothing else.
2. A pin move replaces one commit of a tjentic repository with another of the same repository, wherever Renovate's pin group moves one: a plugin's pin in either marketplace manifest, and a tjentic action, reusable workflow or tool ref in a workflow or action. The design lists each exact form.
3. A pin-only head passes when each new commit is on the first-parent line of its repository's default branch and descends from the commit it replaces. Its `review` says it was checked by code with no model, and lists the moved pins.
4. A pin-only head fails, naming the pin, when a new commit is off that line or a plugin's two manifests disagree, even when the pin moves back.
5. Every other pull request gets the normal `tj review`: one with any other change, one into another branch, and one moving a pin back to a commit on that line, such as a revert.
6. While TJ runs, a Renovate pin pull request merges through Renovate's automerge once its required checks pass, with no session open and no wait for Renovate's next run.
7. No ruleset has a bypass actor.

---

## 3. Non-goals

- Reviewing what changed in a publisher between its two pins, or checking pins in a pull request that changes anything else.
- Renovate's other pull requests ([#277](https://github.com/tjentic/tjentic/issues/277)); TJ opening or merging pin pull requests ([#55](https://github.com/tjentic/tjentic/issues/55)); who may post `review` ([#192](https://github.com/tjentic/tjentic/issues/192)).
- Private repositories, which have no ruleset; pins outside tjentic; CI's run of "Rulesets hold" reading bypass actors.

---

## 4. Constraints

- Nothing in the pull request can change the verdict: what counts as a pin, and the code that checks it, come from outside it.
- The bypass leaves a repository's ruleset only once its pin pull requests get their status.
- It ships in the Rust `tj`, on Linux and Windows.

---

## 5. Done when

1. marketplace#25's diff gets a passing `review` from TJ with no model run, and the same diff with one more changed line gets the normal `tj review`.
2. A pin to a fork's commit or to a merged branch's side commit, or a plugin moved in one manifest only, fails, naming it.
3. A branch that adds a file in one commit and removes it in the next, then moves a pin, gets the normal `tj review`.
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
- Serves the vision's [principles](../../VISION.md) that nothing is kept current by hand and that deterministic work is TJ's code. Changes the vision's line that the marketplace is "one repository for TJ to watch": TJ also watches each repository with a pin pull request.
- Changes the core design's [live updates and pins](../core.md#34-live-updates-and-pins): TJ watches more than the marketplace, and Renovate's fallback needs TJ running.
- Fits the Rust-only [review lanes](../rust-only/design.md#29-review-lanes) ([#363](https://github.com/tjentic/tjentic/issues/363)), whose requirements make new features a [non-goal](../rust-only/requirements.md#4-non-goals). Leaves the plan's [core rebuild](../../plans/migration/PLAN.md#core-rebuild) and its decision D7 unchanged: Renovate still moves the pins until TJ does.

---

## 8. Open questions

- [ ] Must TJ keep running with no session open? (owner: Tommy) The [runtime](../core.md#starting-and-stopping-the-runtime) exits after the last session unless a pull-request wait remains. *Recommendation:* an open pin pull request counts as a wait; with TJ on no machine, it waits until TJ starts.
- [ ] Does the author matter? (owner: Tommy) *Recommendation:* yes. Only Renovate's pull requests and those of an account with write access pass by code.
- [ ] When does it ship? (owner: Tommy) *Recommendation:* after the Rust-only switch, so its accepted requirements stay as they are.

Sources: [#376](https://github.com/tjentic/tjentic/issues/376), [marketplace#25](https://github.com/tjentic/marketplace/pull/25) with its diff and timeline, and the Renovate preset, read 4 Dec 2026.
