# Requirements: a pull request's review rounds settle

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 19 Dec 2026, with the [open questions](#7-open-questions) decided as recommended; that shipped in [#374](https://github.com/tjentic/tjentic/pull/374). Earned rounds ([goal 3](#2-goals), [done when 4 and 7](#5-done-when)) were accepted by Tommy and built in [#666](https://github.com/tjentic/tjentic/pull/666), 24 Dec 2026. The reread on a more capable lane ([goal 1](#2-goals)) was proposed by an agent and accepted by Tommy, 31 Dec 2026 |
| Level | Full, confirmed by Tommy on 19 Dec 2026 ([blast radius](#6-blast-radius-and-level)) |
| Items | [#308](https://github.com/tjentic/tjentic/issues/308), the cap and handover, [#368](https://github.com/tjentic/tjentic/issues/368), reviewing only what changed, and [#663](https://github.com/tjentic/tjentic/issues/663), no click where there is nothing to decide, and [#982](https://github.com/tjentic/tjentic/issues/982), a reread on a more capable lane |
| Design | [design.md](design.md) |

### In 30 seconds

- The first `tj review` reads the whole pull request. Each later one reads only what its author changed since, and says whether each earlier finding is fixed.
- After three failing rounds TJ wants the fixes first: it reviews only a push that changes the file of every open blocking finding, or one it can't compare with the last review, such as a rebase or an amended commit, and needs no click for it.
- After six it stops and hands you the open findings, each with a recommendation. You tick a box to waive one, file it or allow another round.

---

## 1. The problem

- Each round reviews the whole pull request with a fresh reviewer, who reads different parts and finds new things, so rounds don't settle.
- [#332](https://github.com/tjentic/tjentic/pull/332) took 12 rounds and [#367](https://github.com/tjentic/tjentic/pull/367) took 11, about 8.5 of the 10 hours that work took on 4 and 5 Dec 2026.
- A round that can't pass has no way out but a `gh api` command the developer types by hand.
- A stop at three rounds asks a person too early. By 24 Dec 2026 TJ had stopped 22 times, on 11 pull requests. "Allow another round" was ticked on 16, and the other six still waited, five of them after a push that changed every file their findings are in, as on [agent#75](https://github.com/tommystandards/agent/pull/75).

**Who it's for:** agents whose pull requests wait on the `review` status, and the person who decides when a review doesn't settle.

---

## 2. Goals

1. **Only the change.** A later round reads what the author changed since the last reviewed commit. After a rebase, a retarget or a conflicted merge of the base it reads the whole pull request again. So it does with nothing new pushed, on a more capable lane than the change was reviewed on ([#982](https://github.com/tjentic/tjentic/issues/982)).
2. **Findings are kept.** Each has an ID and stays open until it is fixed, waived or filed. Every round gives a verdict, with evidence, on each open one.
3. **Rounds stop, and a person is asked only to decide.** After three failing rounds, or one that fixed nothing and raised something new, TJ reviews only a push that changes the file of every open blocking finding, or one it can't compare with the last review, such as a rebase or an amended commit, with no click. After six failing rounds it runs no reviewer until a person decides. TJ's code tells the cases apart, never the agent.
4. **The decision is a click.** On a failing comment, someone with write access ticks to waive a finding or file it, and once TJ holds rounds back, to allow another. A small finding the reviewer recommends filing needs no click: TJ files it (Tommy, 24 Dec 2026). With nothing new pushed, the next run passes without a reviewer.
5. **Every machine sees it.** The findings are kept with the pull request on GitHub.

---

## 3. Non-goals

- What blocks: the [review gate](../review-gate/design.md#3-decisions) decides that (D16).
- Review skills that decide what blocks, the author disputing a finding, and reviewing someone else's pull request without posting as you. [#308](https://github.com/tjentic/tjentic/issues/308) holds them.
- Accepting a pull request with `tj approve` ([#192](https://github.com/tjentic/tjentic/issues/192)).

---

## 4. Constraints

- The steps are TJ's code; only finding, judging and recommending are the reviewer's.
- A finding that could expose a secret is never filed, because a tracker may be public.
- It works on Linux and Windows, with no change to TJ's store. A pull request under review keeps working when a machine runs an older `tj`.

---

## 5. Done when

1. A second round whose only change fixes the first round's findings marks each fixed by ID and passes.
2. A blocker a round doesn't report as fixed still blocks, and a round with no verdict on it doesn't finish.
3. After a rebase the round reads the whole pull request and still gives a verdict on each open finding.
4. After six failing rounds `tj review` runs no reviewer, whatever is pushed, and the comment holds each open finding with a recommendation.
5. Ticking "waive" on every open finding makes the next run pass with no reviewer. Ticking "allow another round" starts exactly one.
6. A tick or a record from someone without write access, or written into the pull request's text, changes nothing. Only a small finding is settled without a tick, by a verdict or the reviewer's recommendation to file it; a blocking one never is by a recommendation.
7. After the third failing round, or one without progress, a push that changes the file of every open blocking finding is reviewed with no tick, and so is one TJ can't compare with the last review, such as a rebase or an amended commit, whatever it changes. Any other push isn't, and TJ names the findings it leaves. The comment says whether TJ waits for fixes or for a person.

---

## 6. Blast radius and level

**Full.** It changes the gate every agent's merge waits on (control) and who can clear it, in every repository that requires `review` (reach). Code and docs revert cleanly.

---

## 7. Open questions

- [x] **Should the cap also count rounds that pass with small findings open?** (owner: Tommy) *Decided by Tommy on 19 Dec 2026:* no, the cap counts only failing rounds. *Earlier recommendation:* the same: a passing pull request can merge.
- [x] **Should a rebase read only what changed?** (owner: Tommy) *Decided by Tommy on 19 Dec 2026:* not yet: after a rebase the round reads the whole pull request. *Earlier recommendation:* the same: the whole pull request is slower and never misses anything.

Sources: the linked issues and pull requests, read 12 Dec 2026, and the review records on GitHub, read 24 Dec 2026.
