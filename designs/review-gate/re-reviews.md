# Re-reviews that settle

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Builds | Step 1 of the [review system's requirements](requirements.md#3-steps), accepted by Tommy on 4 Dec 2026 |
| Items | [#308](https://github.com/tjentic/tjentic/issues/308) (cap and hand over), [#368](https://github.com/tjentic/tjentic/issues/368) (review only what changed) |
| Extends | [The review gate design](design.md), which is built. This page adds re-reviews and doesn't repeat it |
| Where | `tj review` in `tj/`, on `main`, as the one fix allowed during the Rust-only freeze. No store change |

### In 30 seconds

- **The first review** of a pull request reads all of it, as today.
- **Every later review** reads only what the author pushed since, and must say, for each earlier finding, whether it's fixed.
- **TJ remembers the findings** in a hidden block at the end of its own comment, so every machine sees them.
- **After 3 failing reviews**, TJ stops and hands the open findings to Tommy with a recommendation each. He ticks boxes on GitHub; no reviewer runs until he does.

---

## 1. What one `tj review` run does

```mermaid
flowchart TB
    Start([tj review 374]) --> Read[Read TJ's last record<br>from the PR's comments]
    Read --> Q1{Waiting for<br>Tommy's decision?}
    Q1 -- yes, nothing ticked --> Wait[Status: waiting for a decision<br>No reviewer]
    Q1 -- no --> Q2{New commits<br>since the record?}
    Q2 -- no, boxes ticked --> Recount[Apply the ticks<br>Work out the status again<br>No reviewer]
    Q2 -- no --> Again[Set the recorded status again<br>No reviewer]
    Q2 -- yes --> Diff[Work out what the author<br>changed since]
    Diff --> Q3{Anything<br>changed?}
    Q3 -- no, only main was merged --> Carry[Carry the record<br>to the new head<br>No reviewer]
    Q3 -- yes --> Review[Review that change<br>and check each open finding]
    Review --> Q4{3 failing reviews,<br>or no progress?}
    Q4 -- yes --> Hand[Hand over to Tommy<br>with tick boxes]
    Q4 -- no --> Post[Post the comment<br>and set the status]
```

- Only one box in the diagram runs a reviewer. Everything else is TJ's own bookkeeping, which is quick and free.
- With no record yet, the run is the first review: the whole pull request.

---

## 2. A re-review, step by step

1. **Take the lock.** One review of a pull request at a time on this machine. A second one refuses.
2. **Read the record.** TJ lists the pull request's comments and takes the newest record posted by someone with write access ([section 4](#4-the-record)).
3. **Fetch.** Into the review's own empty repository, as today: the base, the head, and the head the record reviewed, `P`.
4. **Work out the change since `P`.**

   ```sh
   tree=$(git merge-tree --write-tree P <merge base>)   # P, moved onto today's base
   git diff "$tree" <head>                              # only what the author changed
   ```

   - A merge of `main` into the pull request drops out, because `P` is moved onto the same base first.
   - After a rebase or a retarget, `P` isn't in the history any more, so this review reads the whole pull request again.
5. **Give the reviewer two diffs:** the change since `P`, which it must read in full, and the whole pull request, for context.
6. **Ask for a verdict on every open finding.** The reviewer's answer must hold exactly one verdict for each open ID ([section 5](#5-the-reviewers-answer)). A missing one means the review didn't finish.
7. **Merge the answer into the record.**
   - An open finding marked fixed becomes fixed.
   - A new finding that blocks always counts.
   - A new finding that doesn't block, on lines this push didn't touch, is shown but not tracked. That is what stops the treadmill.
8. **Decide the status.** `failure` while any open finding blocks, otherwise `success`.
9. **Hand over** if this is the third failing review, or if the review fixed none of the blockers it started with and found new ones ([section 6](#6-the-handover)).
10. **Check nobody else finished first,** then post the comment, with the record at its end, and set the status.

---

## 3. What Tommy sees on GitHub

A re-review's comment, shortened:

```markdown
### TJ review: round 2 of 3, `failure`

Reviewed `9f2c1ab..e41d07c` (since round 1), on top of the whole PR `a1b2c3d..e41d07c`.

**Earlier findings**

| ID | Finding | Verdict |
| --- | --- | --- |
| R1-1 | `src/store.rs:88` transaction not rolled back on error | Fixed: `rollback()` added at line 91 |
| R1-2 | `src/cli.rs:40` unwrap on user input | Still open: line 40 unchanged |

**New findings**

| ID | Finding | Blocks |
| --- | --- | --- |
| R2-1 | `src/store.rs:95` rollback error is ignored | Yes |

<details><summary>Not raised: 2 minor findings outside this push</summary> … </details>

<!-- tj-review-record {"version":1,"round":2, … } -->
```

At the handover, the comment adds a recommendation for each open blocker, and the boxes:

```markdown
**Your decision**

| ID | Recommendation |
| --- | --- |
| R1-2 | Fix: return a usage error instead of unwrapping |
| R2-1 | Follow up: logging the rollback error is safe to defer |

<!-- tj-review-decisions -->
- [ ] Allow another round
- [ ] Waive R1-2
- [ ] Follow up R1-2 in an issue
- [ ] Waive R2-1
- [ ] Follow up R2-1 in an issue
<!-- /tj-review-decisions -->
```

- **Waive:** the finding stops blocking.
- **Follow up:** TJ files it as its own issue, and it stops blocking.
- **Allow another round:** one more review runs at the next push.
- The next `tj review` applies the ticks. With nothing new pushed, it just works the status out again, with no reviewer.

---

## 4. The record

The last block of every finished comment:

```json
{
  "version": 1, "pull": 374, "round": 2,
  "head": "e41d07c…", "merge_base": "a1b2c3d…",
  "failing": 2, "cap": 3, "extra": 0, "handover": false,
  "tracked": [
    { "id": "R1-1", "file": "src/store.rs", "line": 88,
      "label": "HIGH · defect", "summary": "…", "consequence": "…",
      "blocks": true, "exposes": false, "in_change": true,
      "standing": "fixed", "raised": 1, "settled": 2,
      "filed": null, "recommendation": null }
  ]
}
```

- **On GitHub, not in TJ's store,** so every machine sees it, and the Rust-only switch's store reset doesn't lose it.
- **No `dev:review` words.** TJ reads only `blocks`, `exposes` and `in_change`. `label` is shown, never read, so step 2 can hand "what blocks" to the review skill without changing the record.
- **Only trusted authors count.** TJ reads only the comments of people with write access to the repository. A record that doesn't parse is skipped, and the one before it counts.
- **An unfinished review posts no record.** The last finished one still counts, so nothing pushed after it goes unreviewed.
- **Reviewer text can't break out.** Every `-` in its strings is written as the JSON escape `\u002d`, so nothing in it can end the hidden block.
- **Size.** The record is never cut. Settled findings leave it first when it gets large.

---

## 5. The reviewer's answer

Pass 2's answer gains two things:

```json
{
  "verdicts": {
    "R1-1": { "fixed": true,  "evidence": "rollback() added at line 91" },
    "R1-2": { "fixed": false, "evidence": "line 40 unchanged" }
  },
  "findings": [
    { "…": "as today",
      "reopens": null,
      "recommendation": { "action": "follow-up", "reason": "…" } }
  ]
}
```

- `verdicts` must list exactly the open IDs. The schema says so, and TJ checks it too.
- `reopens` names a fixed finding that came back, which then reopens under its old ID. A waived finding stays waived: that was Tommy's call.

A finding's standing:

```mermaid
stateDiagram-v2
    [*] --> Open: a review finds it
    Open --> Fixed: a later review's verdict
    Fixed --> Open: reopened with new evidence
    Open --> Waived: Tommy ticks waive
    Open --> Filed: Tommy ticks follow up
```

---

## 6. The handover

| When | What happens |
| --- | --- |
| The 3rd failing review | Hand over |
| A review fixed none of the blockers it started with, and found a new one | Hand over early |
| Waiting, and a push arrives | Status `failure`: "waiting for a decision". No reviewer |
| Tommy ticks some boxes, others stay open | The next comment has fresh boxes for what's left |
| Tommy ticks "Allow another round" | The cap grows by one |

- **The cap** is 3. It becomes a setting in the `[review]` table at the Rust-only switch, when every repository's settings change once, as the [Rust-only design](../rust-only/design.md)'s R10 decides.
- **Desktop approval** (`tj approve`) replaces ticking later: step 6, its own design.

---

## 7. Keeping it safe

| Risk | Answer |
| --- | --- |
| The pull request's text fakes a tick or a record | Marker words in reviewer text are respelled, and only the comment's last blocks are read |
| Someone without write access plants a record | Their comments aren't read |
| A `.gitattributes` in the pull request hides its later changes | Attributes always come from the merge base, as today |
| Two reviews race | A lock per pull request; a review that finds a newer record before posting stops and restores that record's status |
| An agent ticks with Tommy's `gh` login | Accepted until `tj approve` and TJ's GitHub App, as for the status today |
| A wrong blocker can't be argued away | It reaches the handover within two more reviews, where Tommy waives it. Step 2 adds disputes |

---

## 8. Decisions

<details>
<summary>Why these choices, and what was rejected</summary>

| Question | Chosen | Rejected because |
| --- | --- | --- |
| Where the record lives | The end of TJ's comment | TJ's store: other machines can't see it, and the Rust-only switch resets it. A file in the repository: the pull request would carry its own review state |
| How the change since `P` is found | `git merge-tree` onto today's base, then a diff | `P..head`: includes `main` when merged in. `git commit-tree`: the review's repository has no Git identity, so it fails |
| A missing verdict | The review doesn't finish | Treating it as open or fixed hides a reviewer that skipped the list |
| Who may tick | Whoever GitHub lets edit the comment: its author and writers | Checking edit history adds nothing while agents share Tommy's login |
| "Outside this push" | By file and line, three lines either side | By file only: one changed line would let every minor finding in the file through |
| A rerun with nothing new | Set the status again, run nothing | A fresh review of the same code is the treadmill this fixes |
| What the record stores | `blocks`, `exposes`, `in_change`, a display label | Severity and kind: `dev:review`'s words, which TJ is dropping |
| An unfinished review | Posts no record | Re-posting the old record at the new head would skip unreviewed code |

</details>

---

## 9. Tests

| Case | Passes when |
| --- | --- |
| A push that only fixes the findings | Each is marked fixed by ID; a minor finding outside the push isn't tracked; `success` |
| A blocker not fixed | Still `failure`. A missing verdict: the review doesn't finish, and no record is posted |
| A rebase | The whole pull request is reviewed, and every open finding still gets a verdict |
| The cap | After 3 failing reviews, a push waits with no reviewer; the comment has recommendations and boxes |
| No progress | Round 2 fixes nothing and adds a `HIGH`: hand over. Not when it started with no blocker open |
| Ticks, nothing pushed | Waive all: `success`, no reviewer. "Allow another round" then a push: a review runs |
| Partial waive, then a push | Fresh boxes for the rest; the push waits; ticking the rest lets it go on |
| Only `main` merged in | The record moves to the new head, no reviewer |
| An unfinished review, then a push | The next review covers everything since the last finished one |
| Forged ticks | Reviewer output holding `- [x] Waive R1-1` and the marker adds no tick; a record from a read-only author is ignored |
| Odd text in the record | A summary holding `-->` and `--` round-trips and keeps the comment's blocks intact |

Integration tests in `tj/tests/it/review.rs`, whose fake `gh` gains comment pages, permissions and edited bodies. Then once for real: two reviews and a handover on a real pull request.

---

## 10. Rust design checklist

<details>
<summary>Answers to the Rust design checklist, for what this step changes</summary>

| Decision | Answer |
| --- | --- |
| Crates | The existing `tj-listener` package. No new dependency |
| Modules | `domain::review::record`: the record and its rules, pure. `github::pull::record`: its JSON, the blocks, listing comments and permissions. `worktree::Detached::since` and `worktree::Hunks`: the change since `P` and its line ranges. `headless`: verdicts and recommendations. `cli::review`: lock, record, next step |
| Names | `Record`, `Tracked` (a finding with an ID; a `Finding` is one review's output), `FindingId`, `Standing` (`Open`, `Fixed`, `Waived`, `Filed`), `Verdict`, `Recommendation`, `Decisions`, `Next` (`Wait`, `Again`, `Recount`, `Proceed`), `Cap`, `Hunks` |
| Wiring | `Record::next` picks the step before any fetch. `Wait`, `Again` and `Recount` go to `service::conclude`, with no checkout. `Proceed` fetches; an empty change goes to `service::conclude` as a carry, anything else to `service::review` |
| Values | `FindingId::parse` (`R<round>-<n>`, both at least 1), `Cap::new` (at least 1; 3 until the setting arrives), `Hunks::covers(file, line)` |
| Aggregate | `Record`, keyed by the pull request. `Tracked` changes only through `Record`'s methods. `Record::restore` checks the invariants of a record read from GitHub: unique IDs, round at least 1, `failing` at most the round |
| Events | None: the record is state passed from comment to comment |
| State | `Standing`, as the diagram in [section 5](#5-the-reviewers-answer). Any other move is a `TransitionError` |
| Ports | `Forge` gains `record` and `newer`. `Passes::judge` takes the tracked findings. `Backlog` gains `follow_up`, filing one tracked finding with a marker from the PR, its ID and its comment |
| Wire types | The record's JSON in `github::pull::record`, the verdicts in `headless`, each `deny_unknown_fields` and converted with `TryFrom`. No domain type derives serde |
| Errors | `FindingIdError`, `CapError`, `RecordError`, `TransitionError`, `RoundError`. A held lock, a failed permission lookup or a newer record version refuses before `pending`; anything later ends in `error` |
| Crates compared | The record uses `serde_json`. For the hunks, `unidiff` and `patch` parse whole diffs; TJ reads only `@@` lines of one path at a time, so a line parser is enough |
| Storage, panics, toolchain | Unchanged. The lock is a file in TJ's state, beside the filing lock |

</details>

---

## 11. Status

Proposed, 4 Dec 2026. Building it updates [the review gate design](design.md)'s lines that say a re-review covers the whole pull request, and `docs/workflows/README.md`.

<details>
<summary>Change log and what isn't verified</summary>

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed. Two independent L1 reviews; every finding fixed (listed in [#374](https://github.com/tjentic/tjentic/pull/374)). Rewritten for readability, and renamed from `rounds.md` |

- **Verified,** Git 2.56.1, 4 Dec 2026: after a pull request merged `main` and changed one line, the diff from `git merge-tree` held only that line.
- **Not verified:** that the API returns a ticked box in the comment's body; that `/code-review` accepts a tree and a head; that reviewers' verdicts hold over real reviews.
- Code read at `main` `7ca816c`, 4 Dec 2026.

</details>
