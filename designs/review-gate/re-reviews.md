# Re-reviews that settle

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026; revised 5, 10, 11 and 12 Dec 2026 |
| Level | Full: it changes the gate every agent's merge waits on (B5), and the vision sets full as the floor for TJ's gates |
| Builds | Step 1 of the [review system's requirements](requirements.md#3-steps): requirements 2, 8, 10 and 11, and their part of 12 |
| Items | [#308](https://github.com/tjentic/tjentic/issues/308) (cap and hand over), [#368](https://github.com/tjentic/tjentic/issues/368) (review only what changed) |
| Extends | [The review gate design](design.md), which is built. This page adds re-reviews and doesn't repeat it |
| Departs from | Some rules of that design, listed in [departures from the built gate](#12-departures-from-the-built-gate) |
| Where | `tj review`, on `main`, as the one fix allowed during the Rust-only freeze. No change to TJ's store |

### In 30 seconds

- **The first review** of a pull request reads all of it, as today.
- **Every later review** reads only what the author changed since, and says for each earlier finding whether it's fixed.
- **TJ remembers the findings** in a hidden block at the end of its own comment, so every machine sees them.
- **Each failing comment has tick boxes** to waive a finding or file it as a tracker item.
- **After 3 failing reviews**, TJ stops and hands the open findings to the maintainer with a recommendation each. No reviewer runs until they tick a box.

### Words used here

These come first, not last, so each is defined before it's used.

- **Round:** one review that ran a reviewer. Round 1 reads the whole pull request; later rounds are re-reviews.
- **Finding:** one problem a reviewer reports. A **tracked** finding gets an ID and is kept across rounds: `R2-1` is the first of round 2.
- **Blocker:** a finding that keeps the `review` status at `failure`. Step 1 keeps today's rule: one the built-in reviewer rates important, or one that could expose a secret.
- **Small finding:** one that doesn't block.
- **Open:** not yet fixed, waived or filed.
- **Waive:** the maintainer says a finding doesn't need fixing. It stops counting.
- **File:** TJ turns the finding into an item in the repository's tracker. It stops counting here and is fixed there.
- **Verdict:** a reviewer's answer, for one open finding, of whether it's fixed, with its evidence.
- **Record:** TJ's list of tracked findings and their standing, hidden at the end of its comment.
- **The last reviewed commit:** the newest commit whose own changes a round has read.
- **Carry:** moving the record to a new commit when the author only merged the base branch in. No reviewer runs.
- **Failing round:** a round that ends with a blocker open.
- **Cap:** how many failing rounds run before TJ stops. It's 3.
- **Handover:** that stop. The comment recommends what to do with each open finding and offers the boxes.

---

## 1. What one `tj review` run does

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["tj review runs, and<br>applies any ticked boxes"])
    waiting{"Waiting for your decision?"}
    stop("Stop. No reviewer runs")
    new{"Anything new pushed?"}
    again("Set the status<br>again. No reviewer")
    carry("Move the record<br>forward. No reviewer")
    review["The reviewer reads only the<br>new changes, and checks<br>each earlier finding"]
    cap{"3rd failing round,<br>or no progress?"}
    hand("Hand over to you,<br>with tick boxes")
    post("Post the comment<br>and set the status")

    start --> waiting
    waiting -->|"yes"| stop
    waiting -->|"no"| new
    new -->|"no"| again
    new -->|"only main merged in"| carry
    new -->|"yes"| review
    review --> cap
    cap -->|"yes"| hand
    cap -->|"no"| post
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "tj review runs, and applies any ticked boxes", then = "waiting" }

[questions.waiting]
text = "Waiting for your decision?"
answers = { yes = "stop", no = "new" }

[questions.new]
text = "Anything new pushed?"
answers = { no = "again", "only main merged in" = "carry", yes = "review" }

[steps.review]
text = "The reviewer reads only the new changes, and checks each earlier finding"
then = "cap"

[questions.cap]
text = "3rd failing round, or no progress?"
answers = { yes = "hand", no = "post" }

[outcomes.stop]
text = "Stop. No reviewer runs"

[outcomes.again]
text = "Set the status again. No reviewer"

[outcomes.carry]
text = "Move the record forward. No reviewer"

[outcomes.hand]
text = "Hand over to you, with tick boxes"

[outcomes.post]
text = "Post the comment and set the status"
```

</details>

- **Only one box runs a reviewer.** Everything else is TJ's own bookkeeping, which is quick and free.
- **Ticks come first:** waived and filed findings stop counting before the questions.
- **The first review** of a pull request has no record yet, so it goes straight to the reviewer and reads the whole pull request.

---

## 2. A worked example

One pull request, from its first review to the maintainer's decision.

1. **Round 1 reads the whole pull request.**
   - It finds `R1-1`, a missing rollback (blocks), `R1-2`, an `unwrap` on user input (blocks), and `R1-3`, a vague variable name (small).
   - Status `failure`. Failing rounds: 1 of 3. All three are tracked and open, each with its tick boxes.
2. **The author fixes `R1-1` and `R1-3`, and merges `main` in.**
3. **Round 2 reads only the author's fixes.**
   - `main`'s changes drop out of what it reads.
   - Verdicts: `R1-1` fixed, `R1-2` still open, `R1-3` fixed.
   - New: `R2-1`, the rollback's own error is ignored (blocks).
   - A small wording problem on a line the author didn't touch is shown, folded away, and not tracked. Old text can't keep producing findings.
   - Status `failure`. Failing rounds: 2 of 3. It fixed `R1-1`, so it made progress and there's no early handover.
4. **The author merges `main` again and changes nothing else.**
   - TJ carries the record to the new commit. No reviewer runs, and no round is counted.
5. **The author fixes `R2-1`. `R1-2` is still there.**
6. **Round 3:** `R2-1` fixed, `R1-2` still open. Failing rounds: 3 of 3, so TJ hands over.
   - The comment recommends fixing `R1-2`, with how, and offers three boxes: allow another round, waive `R1-2`, or file it.
7. **The maintainer ticks "File `R1-2`"** and runs `tj review` again, or asks the agent to.
   - TJ files the item, marks `R1-2` filed and sets `success`. No reviewer runs.

---

## 3. What you see on GitHub

Round 2's comment from the example, shortened:

> **TJ review of `e41d07c`**
>
> Round 2, failing 2 of 3. `failure`.
>
> Reviewed what changed since round 1, `9f2c1ab..e41d07c`, with the whole pull request `a1b2c3d..e41d07c` for context.
>
> **Earlier findings**
>
> | ID | Finding | Verdict |
> | --- | --- | --- |
> | R1-1 | `src/store.rs:88` transaction not rolled back on error | Fixed: `rollback()` added at line 91 |
> | R1-2 | `src/cli.rs:40` `unwrap` on user input | Still open: line 40 unchanged. Recommend: fix, return a usage error |
> | R1-3 | `src/store.rs:12` vague name `tmp` | Fixed: renamed `pending` |
>
> **New findings**
>
> | ID | Finding | Blocks |
> | --- | --- | --- |
> | R2-1 | `src/store.rs:95` the rollback's error is ignored | Yes |
>
> ▸ Not tracked: 1 small finding on lines this round didn't change
>
> **Decide now, or let the author fix them**
>
> - [ ] Waive R1-2
> - [ ] File R1-2
> - [ ] Waive R2-1
> - [ ] File R2-1

At the handover, round 3's comment says why it stopped, gives each open finding a recommendation, and adds one box:

> **TJ review of `5c0ffee`**
>
> Round 3, failing 3 of 3: waiting for your decision.
>
> | ID | Recommendation |
> | --- | --- |
> | R1-2 | Fix: return a usage error instead of unwrapping. Three rounds haven't fixed it, so say how, or file it |
>
> - [ ] Allow another round
> - [ ] Waive R1-2
> - [ ] File R1-2

What each state looks like, and what you do:

| State | Merge box | Comment | What you do |
| --- | --- | --- | --- |
| A round failed, under the cap | `review` failing: open blockers | Findings, verdicts and boxes | Let the agent fix them, or tick |
| A round passed | `review` passing | Findings, verdicts, and boxes for any small finding still open | Merge, once the small findings are dealt with |
| Handed over | `review` failing: waiting for a decision | Recommendations and boxes, with "Allow another round" | Tick, then run `tj review` again |
| A push while waiting | `review` failing: waiting for a decision | No new comment | Tick on the handover comment |
| Only `main` merged in | The status from before, carried | A short note that the record moved | Nothing |
| The review didn't finish | `review` error, with the reason | The reason; no record | Run `tj review` again |

- **Ticking doesn't run anything by itself.** TJ doesn't watch the comment yet, so after ticking, run `tj review` or ask the agent to.
- **Only the newest TJ comment's boxes count.** A tick on an older one is ignored.
- **Both boxes ticked for one finding:** it's filed. Filing keeps the work, so it's the safer choice.
- **A finding that could expose a secret** has no "File" box and is never recommended for filing: a tracker item may be public.

---

## 4. The rules

### 4.1 What a round reads

| Situation | What the reviewer reads |
| --- | --- |
| No record yet | The whole pull request, as today |
| New commits after the last reviewed commit | Only what the author changed since, with the whole pull request for context |
| The author merged the base branch in | The same: the base branch's changes drop out |
| A rebase, or any push that leaves the last reviewed commit out of the head's history | The whole pull request again |
| A retarget to another base branch, even with nothing pushed | The whole pull request again |
| A merge of the base that needed conflicts resolved | The whole pull request again |
| Nothing new | Nothing: no reviewer runs |

- Both the built-in review and the review skill read the same range.
- Every round takes its lane and each subject's procedure from the whole pull request's paths, as the built gate gives them, not from the range it reads. A later round that reads only a fix to a document still runs on the lane the pull request's critical code needs, because its verdicts judge findings from the whole pull request.
- Until step 3 trims `dev:review`, TJ's brief tells the reviewer, in a re-review, to read only that range, overriding its rule to review the whole change again.

### 4.2 What's tracked

| Finding | Tracked | Blocks |
| --- | --- | --- |
| A blocker anywhere in the pull request | Yes | Yes |
| A small finding on lines this round read | Yes | No |
| A small finding elsewhere in the pull request | No: shown, folded away | No |
| A small finding about code the pull request didn't change | No: filed as today, one item for each file and rule. If filing fails, it's tracked with a File box, and filed when someone ticks it | No |

- **Lines this round read** means the changed lines and three either side. A finding with no line counts if its file changed.
- **An earlier finding that comes back,** after being fixed, reopens under its old ID, with new evidence. A waived or filed one stays as it is: that was the maintainer's call, so the brief tells the reviewer not to report it again while its code is unchanged, even when a rebase makes a round read it again. Only one a later change made worse is reported, naming its ID, and it's tracked as a new finding.

### 4.3 Verdicts

- Every round after the first gives exactly one verdict for each open tracked finding: fixed or not, with its evidence.
- A verdict that says not fixed carries a recommendation: fix, and how; waive, and why that's safe; or file. One that recommends nothing keeps the finding's earlier recommendation, so the round still finishes.
- A missing verdict means the review didn't finish: status `error`, and no record is posted. The last finished record still counts, so nothing pushed after it goes unreviewed.

### 4.4 The status

- `failure` while a blocker is open, otherwise `success`.
- A small finding still open doesn't fail the status in step 1, so an agent can merge with one. Step 3's `personal:review` makes small convention breaches block in Tommy's repositories; until then they're on the comment with their boxes.

### 4.5 The cap and the handover

| When | What happens |
| --- | --- |
| The 3rd failing round | Hand over |
| A round fixed none of the blockers it started with, and found a new one | Hand over early |
| Waiting, and a push arrives | Status `failure`, waiting for a decision. No reviewer |
| Waiting, a push or a retarget arrives, and boxes ticked during that run clear the last blocker | Status `failure`, since no reviewer read what changed. The next run reviews it |
| Some boxes ticked, others not | The next comment has fresh boxes for what's left |
| "Allow another round" ticked | Exactly one more failing round runs, whether the handover came at the cap or early |
| A round after the cap that still fails | Hand over again |

- **The cap** is 3. It was to become a setting in the `[review]` table at the Rust-only switch, as the [Rust-only design's settings rule (R10)](../rust-only/design.md) decides. The switch shipped that table without it, so the cap stays 3 until a `cap` key is added to it ([#491](https://github.com/tjentic/tjentic/issues/491)). An optional key with a default of 3 changes no repository's settings. *Awaiting Tommy.*
- **Desktop approval,** `tj approve`, replaces ticking later: step 6, with its own design.

---

## 5. Keeping it safe

| Risk | Answer |
| --- | --- |
| The pull request's text fakes a tick or a record | Marker words in reviewer text are respelled, and only the comment's last blocks are read |
| Someone without write access plants a record | Their comments aren't read |
| A `.gitattributes` in the pull request hides its later changes | Attributes always come from the base, as today |
| Two reviews race | One review per pull request at a time on a machine. Before posting, TJ checks for a newer record, and if one appeared it stops and keeps it |
| A newer record doesn't parse | TJ uses the one before it, and the next comment says one was skipped |
| A retarget hides another branch's unreviewed changes | A retarget always reads the whole pull request |
| A finding that exposes a secret is filed in a public tracker | It has no "File" box and is never recommended for filing |
| An agent ticks with the maintainer's `gh` login | Accepted until `tj approve` and TJ's GitHub App, as for the status today |
| A wrong blocker can't be argued away | The maintainer can waive it on any failing comment. Step 2 adds disputes |
| An older `tj` on another machine | It ignores the record and reviews the whole pull request, as today: slower, never wrong |

---

## 6. Decisions

<details>
<summary>Why these choices, and what was given up</summary>

| Question | Chosen | Rejected, and why | Given up |
| --- | --- | --- | --- |
| Where the record lives | The end of TJ's comment | TJ's store: other machines can't see it, and the Rust-only switch resets it. A file in the repository: the pull request would carry its own review state | Listing comments on each run |
| How what changed is found | The last reviewed commit, moved onto today's base, diffed with the head | A plain diff from that commit: includes `main` when merged in | A rebase reads the whole pull request again ([open questions](#11-open-questions)) |
| A missing verdict | The review doesn't finish | Treating it as open or fixed hides a reviewer that skipped the list | A rerun when the reviewer slips |
| When boxes appear | On every failing comment | Only at the handover: a blocker the author can't fix, such as one in code a later stage owns, would need two more pushes to reach a decision | A longer comment |
| Small findings in the change | Tracked, with verdicts and boxes | Untracked: small things get merged around, which the maintainer rejected | Nothing in step 1's status: they still don't block ([the status](#44-the-status)) |
| "Outside this round" | By file and line, three lines either side | By file only: one changed line would let every small finding in the file through | Some findings near the change are tracked |
| A rerun with nothing new | Set the status again, run nothing | A fresh review of the same code is the treadmill this fixes | – |
| What the record stores | `blocks`, `exposes`, `in_change` and a label to show | Severity and kind: one publisher's words, which TJ is dropping | – |
| An unfinished review | Posts no record | Re-posting the old record at the new head would skip unreviewed code | – |
| A conflicted merge of the base | Read the whole pull request | Reviewing the conflict-marker tree: the reviewer would see markers the author never wrote | One full round |

</details>

---

## 7. Tests

| Case | Passes when | Requirements row |
| --- | --- | --- |
| A push that only fixes the findings | Each is marked fixed by ID; a small finding outside the change isn't tracked; `success` | A second round whose only change fixes… |
| A blocker not fixed | Still `failure`. A missing verdict: the review doesn't finish, and no record is posted | A blocking finding a later round doesn't report as fixed… |
| A rebase | The whole pull request is read, and every open finding still gets a verdict | A round after a rebase… |
| A retarget | The whole pull request is read, though the last reviewed commit is still an ancestor | A round after a rebase… |
| A conflicted merge of `main` | The whole pull request is read; no error | A round after a rebase… |
| The cap | After 3 failing rounds, a push waits with no reviewer; the comment has recommendations and boxes | At the cap… |
| No progress | Round 2 fixes nothing and adds a blocker: hand over. Not when it started with no blocker open | At the cap… |
| Ticks, nothing pushed | Waive all: `success`, no reviewer. "Allow another round" then a push: a review runs | Ticking "waive" on every open finding… |
| Ticks before the cap | Waiving round 1's only blocker, with nothing pushed: `success`, no reviewer | Ticking "waive"… |
| Partial waive, then a push | Fresh boxes for the rest; the push waits; ticking the rest lets it go on | Ticking "waive"… |
| An exposing finding | No "File" box, and a "File" tick forged for it is ignored | A finding that could expose a credential… |
| Filing fails | The finding stays open, the comment says why, and nothing else changes | Ticking "waive"… |
| Only `main` merged in | The record moves to the new commit, no reviewer, no round counted | A second round… |
| An unfinished review, then a push | The next review covers everything since the last finished one | A blocking finding a later round doesn't report… |
| Forged ticks | Reviewer output holding a ticked box and the markers adds no tick; a record from a read-only author is ignored; a tick on an older comment is ignored | Ticking "waive"… |
| Odd text in the record | A summary holding `-->` and `--` round-trips and keeps the comment's blocks intact | – |

- **Unit tests** for the record's rules: transitions, verdict merging, the cap, the next step.
- **Integration tests** in `tests/it/review.rs`, whose fake `gh` gains comment pages, permissions and edited bodies, with real Git for the ranges.
- **Once for real:** two rounds and a handover on a real pull request, before this is called done.

---

## 8. Running it

- **Prerequisites:** none new. The record needs no setting and no store change.
- **Rollout:** the next release of `tj` reviews this way. A pull request already in progress has no record, so its next round is treated as round 1 and reads the whole pull request.
- **Rollback:** revert the pull request. An older `tj` ignores the record, which is only a hidden block in a comment, and reviews the whole pull request as today.

---

## 9. Delivery

| Step | What | State |
| --- | --- | --- |
| 1 | This page, built in [#374](https://github.com/tjentic/tjentic/pull/374) on `main` | Proposed |
| 2–6 | As [the requirements' steps](requirements.md#3-steps) say | Not started |

Building it updates `docs/workflows/README.md` to describe re-reviews. [The review gate design](design.md) is built, so it isn't edited: this page names it as the design it extends.

---

## 10. For the builder

<details>
<summary>10.1 The range, in Git</summary>

```sh
tree=$(git merge-tree --write-tree P <merge base>)   # P, the last reviewed commit, moved onto today's base
git diff "$tree" <head>                              # only what the author changed
```

- Read only the range when `P` is an ancestor of the head **and** the recorded merge base is an ancestor of, or equal to, today's. Otherwise read the whole pull request.
- `merge-tree` exiting 1, for conflicts: read the whole pull request.
- `P` comes with the head's history. When the review's repository lacks it, it isn't an ancestor of the head, so read the whole pull request without fetching it.
- Don't use `git commit-tree`: the review's repository has no Git identity, so it fails.

</details>

<details>
<summary>10.2 The record</summary>

The last block of every finished comment, as `<!-- tj-review-record {…} -->`:

```json
{
  "version": 1, "pull": 374, "round": 2,
  "head": "e41d07c…", "base": "main", "merge_base": "a1b2c3d…",
  "origin": 7437832643,
  "failing": 2, "cap": 3, "limit": 3, "handover": false,
  "skipped": 0,
  "tracked": [
    { "id": "R1-1", "file": "src/store.rs", "line": 88,
      "label": "HIGH · defect", "summary": "…", "consequence": "…",
      "blocks": true, "exposes": false, "in_change": true,
      "standing": "fixed", "raised": 1, "settled": 2,
      "filed": null, "recommendation": null }
  ]
}
```

- `head` is `P`. After a carry it's the new commit, whose own changes were all reviewed.
- `origin` is the ID of the comment holding this chain's first record, so a ticked finding's item marker is unique to this record. The marker also holds the finding's place and summary, so an ID that a round reuses for another finding, after TJ falls back to an earlier record of the chain, never links the first finding's item.
- `base` is the base branch's name. A different one at the next run means a retarget, so the whole pull request is read.
- `failing` counts failing rounds and never resets. `limit` starts at `cap`. "Allow another round" sets it to the failing count at the tick plus one, so exactly one more failing round runs.
- `in_change` says the finding is about code the pull request changed. Only those are tracked.
- `label` is shown, never read, so step 2 can hand "what blocks" to the review skill without changing the record.
- Every `-` in its strings is written as the JSON escape `\u002d`, so nothing in it can end the hidden block.
- The record is never cut. Settled findings leave it first when it gets large. If the open ones alone pass GitHub's limit, the review ends in `error` and posts nothing. *Waived on 11 Dec 2026, from `tj review`'s second round on #374:* it takes about 40 or more open findings of ordinary length. The cap of 3 failing rounds makes that rare, the findings still reach the terminal, and cutting what the record stores would lose the wording that the handover's recommendations and a filed item quote. Cutting each stored string, as the table cells are cut, is the fix if it happens in practice.
- Only comments by users with write access are read. A record that doesn't parse is skipped, `skipped` counts it, and the one before counts.

The boxes sit between `<!-- tj-review-decisions -->` and `<!-- /tj-review-decisions -->`, and only the newest comment's final block is read.

</details>

<details>
<summary>10.3 The reviewer's answer</summary>

Pass 2's answer gains `verdicts`, and a recommendation on each finding:

```json
{
  "verdicts": {
    "R1-1": { "fixed": true,  "evidence": "rollback() added at line 91" },
    "R1-2": { "fixed": false, "evidence": "line 40 unchanged",
              "recommendation": { "action": "fix", "reason": "…" } }
  },
  "findings": [
    { "…": "as today",
      "reopens": null,
      "recommendation": { "action": "file", "reason": "…" } }
  ]
}
```

- `verdicts` must list exactly the open IDs. The schema says so, and TJ checks it too.
- `action` is `fix`, `waive` or `file`. `file` on an exposing finding becomes `fix`, rather than ending the round in `error`.

A tracked finding's standing:

```mermaid
stateDiagram-v2
    [*] --> Open: a round finds it
    Open --> Fixed: a later round's verdict
    Fixed --> Open: reopened with new evidence
    Open --> Waived: the maintainer ticks waive
    Open --> Filed: the maintainer ticks file, and filing succeeds
```

</details>

<details>
<summary>10.4 Rust design checklist</summary>

| Decision | Answer |
| --- | --- |
| Crates | The existing `tj` package at the repository root. No new dependency |
| Modules | `domain::review::record`: the record and its rules, pure. `github::pull::record`: the record's JSON and the comment's blocks. Listing comments and permissions joins the existing `Forge` adapter. `worktree::Detached::since`: the range. `Hunks`, the range's line spans, lives in `domain::review::record`, since the domain reads it and may not name an adapter. `headless`: verdicts and recommendations. `cli::review`: lock, record, next step |
| Visibility | Domain types `pub` within the crate's domain; wire types private to their adapter module |
| Names | `Record`: the domain's word for what TJ remembers between rounds, as requirement 11 uses it. `Tracked`: a finding with an ID, where `Finding` stays one round's output. `FindingId`: the ID a finding gets once tracked. `Standing` (`Open`, `Fixed`, `Waived`, `Filed`), `Verdict`, `Recommendation`, `Decisions`, `Next` (`Wait`, `Again`, `Recount`, `Proceed`), `Cap`, `Hunks` |
| Wiring | Every run fetches first, which is cheap, then ticks are applied and `Record::next` picks the step from the head, the base branch and the merge base. `Wait` and `Again` go to `service::restate`: no reviewer, and no comment. `Proceed` with an empty range goes to `service::conclude` as a carry, anything else to `service::review`. Just before posting, the read comment's boxes are read again, and ticks made during the review are applied |
| Values | `FindingId::parse` (`R<round>-<n>`, both at least 1), `Cap::new` (at least 1; 3 until the setting arrives), `Hunks::covers(file, line)` |
| Entities and aggregate | `Record`, keyed by the pull request, is the aggregate. `Tracked` is its entity and changes only through `Record`'s methods. `Record::restore` checks a record read from GitHub: the same pull request, unique IDs, round at least 1, `failing` at most the round |
| Behaviour | `Record::apply` (ticks), `Record::next`, `Record::merge` (a round's answer), `Record::carry`, `Record::handover` |
| Events | None: the record is state passed from comment to comment |
| State | `Standing`, as the diagram in [the reviewer's answer](#10-for-the-builder). Any other move is a `TransitionError` |
| Ports | `Forge` gains `record`, read again just before posting to catch a newer record or late ticks, and `draft`, which renders a comment for the terminal when it can't be posted. `Passes::judge` and `Passes::native` take the range and the tracked findings. `Backlog` gains `follow_up`, filing one ticked finding as its own item, with a marker from the pull request, the record's `origin` and the finding's ID |
| Wire types | The record's JSON in `github::pull::record`, the verdicts in `headless`, each `deny_unknown_fields` and converted with `TryFrom`. No domain type derives serde |
| Errors | `FindingIdError` and `CapError`: invalid values, refused on parse. `RestoreError`: a record that fails `restore`, so it's skipped. `TransitionError`: a move the state diagram forbids, ending the round in `error`. `RoundError`: a verdict missing or extra, ending the round in `error` with no record. A held lock, a failed permission lookup or a newer record version refuses before `pending`; anything later ends in `error`. A failed filing leaves the finding open and is reported, not an error |
| Crates compared | The record uses `serde_json`, already a dependency. For the hunks: `unidiff` 0.4.1 (released 18 Jul 2026, 11 dependents) and `patch` 0.7.0 (last released 28 Dec 2022, 18 dependents) each parse whole diffs, read on crates.io 5 Dec 2026. TJ reads only the `@@` headers of one path at a time, so a line parser of about 30 lines is enough, and `patch` is unmaintained |
| Tests | Unit tests beside the record's module; integration tests in `tests/it/review.rs`, as [the tests](#7-tests) say |
| Storage, panics, toolchain | Unchanged. The lock is a file in TJ's state, beside the filing lock |

</details>

---

## 11. Open questions

- [ ] Should a rebase read only what changed, using the recorded merge base: `git merge-tree --write-tree --merge-base=<recorded> P <new merge base>`? It needs requirement 2 changed. (owner: Tommy)
- [ ] Should the cap count every round that ends with any tracked finding open, small ones included, so a loop of fixing small findings also stops? It needs requirement 10 changed. (owner: Tommy)
- [ ] Does GitHub's API return a ticked box in the comment's body? Checked in the first real run. (owner: the builder)
- [ ] Does `/code-review` read a range given as a tree and a head? Checked in the first real run. (owner: the builder)
- [ ] Do reviewers' verdicts hold over real reviews? Checked over the first week's pull requests. (owner: the builder)

---

## 12. Departures from the built gate

| [The review gate design](design.md) says | This page says |
| --- | --- |
| Reviewing only what changed is ruled out (its boundary) | Later rounds read only what changed, as the accepted requirement 2 now says |
| The author fixes every non-blocking finding in the change, and a fresh reviewer confirms it (its rules on the rest) | Small findings in the change are tracked, and a verdict confirms each fix |
| A blocking finding is never filed | Still true for an exposing finding. Any other can be filed, by the maintainer's tick |
| One comment per run (its comment section) | Still one per run that does something; a run that only waits posts none |
| Entities: none | The record |

---

## 13. Status

Proposed, 4 Dec 2026; revised 5, 10, 11 and 12 Dec 2026.

<details>
<summary>Change log and what isn't verified</summary>

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed. Errored runs post no record, ticks can't be forged, an empty round carries, the range avoids `commit-tree`, follow-ups file their own item, a lock and a newer-record check, writers only, no publisher's words in the record. Rewritten for readability, and renamed from `rounds.md` |
| 5 Dec 2026 | The run's flowchart redrawn as a decision flow with `draw-diagram`, its spec beside it. Easier to read: words defined first, a worked example, what you see on GitHub rendered, the rules in plain tables, and the Git and Rust detail last |
| 5 Dec 2026 | From the build and its review: the record keeps the base branch's name, to catch a retarget with nothing pushed, and `limit` in place of `extra`; a repeated finding is tracked again rather than merged, so it can only block more; a second reopening of one ID is tracked as new; a finding outside the change that TJ couldn't file is tracked with a File box and filed on a tick; a ticked finding always gets its own item, marked by the pull request, the record's `origin` and the finding ID, so a tick on a newer comment finds it and an ID restarted after a lost record never matches an old item; a new finding naming a waived or filed ID is tracked as new; every run fetches, so a base branch moved back is caught; ticks made during a review are applied before posting; a reopened finding takes the new one's effect and wording; `Hunks` lives in the domain; a "file" recommendation on an exposing finding becomes "fix"; any tick fetches the base; the comment's heading kept as today |
| 5 Dec 2026 | Boxes on every failing comment; small findings in the change tracked with verdicts; retargets and conflicted merges read the whole pull request; no "File" for an exposing finding; ticks applied first; a recommendation on every not-fixed verdict; both passes read the same range; filing on a recount; level, departures, running it, delivery and open questions added |
| 10 Dec 2026 | Brought up to date with `main` after the Rust-only switch: every round takes its lane and procedures from the whole pull request's subjects, and the cap stays 3 until the `[review]` table gains a `cap` key ([#491](https://github.com/tjentic/tjentic/issues/491)), since the switch shipped the table without one. From the review of the merge: a run that waited never passes a pushed head, even when late ticks clear the last blocker; the brief tells the reviewer not to report a waived or filed finding again while its code is unchanged; and a last reviewed commit missing from the review's repository reads the whole pull request without a fetch, since the head's history would hold it |
| 11 Dec 2026 | From the second review of the merge: a not-fixed verdict that recommends nothing keeps the earlier recommendation instead of ending the round in `error`; a run that waited never passes a retarget or a moved merge base either, as well as a pushed head; the record-size limit is waived, with its reason in 10.2; Windows' command-line limit on the verdict schema is filed as [#493](https://github.com/tjentic/tjentic/issues/493) |
| 12 Dec 2026 | From the third review of the merge: a ticked finding's item marker holds its place and summary too, so a reused ID never links another finding's item ([#496](https://github.com/tjentic/tjentic/issues/496)) |

- **Verified,** Git 2.56.1, 4 Dec 2026: after a pull request merged `main` and changed one line, the diff from `git merge-tree` held only that line. Retarget and conflicted-merge cases reproduced 5 Dec 2026.
- **Not verified:** the open questions above.
- Code read at `main` `7ca816c`, 4 Dec 2026.

</details>
