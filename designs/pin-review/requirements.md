# Requirements: TJ passes a pin-only pull request's review by code

| Fact | Value |
| --- | --- |
| Status | Proposed 5 Dec 2026 |
| Level | Full, as the [blast radius](#6-blast-radius-and-proposed-level) shows |
| Item | [#376](https://github.com/tjentic/tjentic/issues/376) |
| Design | Written once these requirements are accepted |

### In 30 seconds

- In any repository using TJ's review gate, a pull request that only moves pins waits hours to merge, because only a model review can pass the required `review` check.
- TJ checks such a pull request with code, no model, and passes it. It merges as soon as CI passes.
- Anything else gets the normal review, and Renovate loses its exemption from `review`.

---

## 1. The problem

- A repository using TJ's review gate requires the `review` check to merge, and only a model `tj review` passes it. Every public tjentic repository does. Checking a pin move needs no model.
- Renovate is exempt from that check, but it merges only on its next run after CI passes, and each new pin restarts CI first. [marketplace#25](https://github.com/tjentic/marketplace/pull/25) opened at 01:02 on 4 Dec 2026, was rebuilt 6 times and merged at 23:05, after a manual retry.
- The exemption covers every Renovate pull request, not just pin moves.

It is for every repository that uses TJ's review gate and pins publishers, and for its developers, whose sessions get a publisher's change only once its pin merges. tjentic's own repositories are the first.

---

## 2. Goals

1. TJ decides by code, with no model, whether a pull request only moves pins forward, and passes or fails it as the table below says. Each commit it adds must only move pins; a merge from the base branch counts as no change.
2. A pin is a commit of a publisher the repository's `.tjentic/` settings name, named in a plugin marketplace manifest, or in a workflow or action that uses that publisher's action, workflow or tool. The design lists each exact form. A repository with no publishers named gets no pin pass.
3. Every other pull request gets the normal `tj review`.
4. Renovate's automerge merges a pin pull request as soon as CI and `review` pass, with no session open and no wait for Renovate's next run. TJ merges nothing.
5. No repository exempts any account from `review`.

The first row that matches decides:

| The pull request | Result |
| --- | --- |
| Targets a branch other than the default | Normal review |
| Changes anything besides moving pins | Normal review |
| Moves a pin backwards, such as a revert | Normal review |
| Moves a pin to a commit that isn't on the publisher's main branch, such as a fork's | Fails, naming the pin |
| Moves a plugin in one marketplace manifest only, or to different commits in the two | Fails, naming the plugin |
| Only moves pins forward | Passes, no model; lists the pins |

---

## 3. Non-goals

- Reviewing what changed in a publisher between two pins.
- Renovate's other pull requests ([#277](https://github.com/tjentic/tjentic/issues/277)), TJ opening pin pull requests itself ([#55](https://github.com/tjentic/tjentic/issues/55)), and who may post `review` ([#192](https://github.com/tjentic/tjentic/issues/192)).
- Pins to publishers the repository's settings don't name.

---

## 4. Constraints

- Nothing in the pull request can change the result: what counts as a pin, and the code that checks it, come from outside it.
- A repository loses Renovate's exemption only once its pin pull requests get their check.
- It ships in the Rust `tj`, on Linux and Windows.

---

## 5. Done when

1. Each row of the table holds, with marketplace#25's diff as the passing case.
2. A branch that adds a file and removes it again, then moves a pin, gets the normal review.
3. Each new version of a rebuilt pin pull request gets its own check, with nobody acting.
4. With TJ running and no session open, a pin pull request merges within 10 minutes of CI passing.
5. No repository using TJ's review gate needs to exempt an account from `review`; no public tjentic repository does, and an administrator's run of the "Rulesets hold" check fails on one that does. CI's token can't read exemptions.

---

## 6. Blast radius and proposed level

**Full**:
- **B5 Control:** it changes what passes the review gate, and the [vision](../../VISION.md#5-how-work-happens) puts a gate change at least full.
- **B4 Reach:** a marketplace pin reaches every session with no person looking.
- **B2 Dependents:** every repository's ruleset, the scripts that write and check them, and the Renovate preset.
- **B1 Reversibility:** `git revert` doesn't undo a ruleset change.

---

## 7. Links

- Replaces the review gate's Renovate exemption: [requirement 5](../review-gate/requirements.md#1-requirements), its [acceptance case](../review-gate/requirements.md#2-acceptance), the design's [rulesets and Renovate](../review-gate/design.md#26-the-rulesets-and-renovate), [decision D8](../review-gate/design.md#3-decisions) and [Tommy's decision 4](../review-gate/design.md#9-decided-by-tommy). For a pin-only pull request, it also changes [requirement 2](../review-gate/requirements.md#1-requirements) and the design's [two passes](../review-gate/design.md#23-selection-conventions-and-the-procedure): neither the built-in review nor the conventions pass runs.
- Serves the [vision](../../VISION.md)'s "nothing is kept current by hand" and "deterministic work is TJ's code". Changes its line that the marketplace is "one repository for TJ to watch", the same line in the plan's [core rebuild](../../plans/migration/PLAN.md#core-rebuild), and the core design's [live updates and pins](../core.md#34-live-updates-and-pins): TJ also watches each repository with a pin pull request.
- Changes the core design's [runtime](../core.md#starting-and-stopping-the-runtime), which today exits after the last session, if the first open question is answered yes.
- Fits the Rust-only [review lanes](../rust-only/design.md#29-review-lanes) ([#363](https://github.com/tjentic/tjentic/issues/363)).

---

## 8. Open questions

- [ ] Must TJ keep running with no session open? (owner: Tommy) *Recommendation:* yes: while the machine is on, TJ watches for pin pull requests with no session open. With TJ on no machine, a pin pull request waits until TJ starts.
- [ ] Does the author matter? (owner: Tommy) *Recommendation:* yes: only Renovate and accounts with write access pass by code.
- [ ] When does it ship? (owner: Tommy) *Recommendation:* after the Rust-only switch, so it isn't built twice.

Sources: [#376](https://github.com/tjentic/tjentic/issues/376), [marketplace#25](https://github.com/tjentic/marketplace/pull/25) with its diff and timeline, and the Renovate preset, read 4 Dec 2026.
