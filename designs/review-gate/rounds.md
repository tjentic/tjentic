# Review rounds that settle: step 1

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Level | Full, as a sub-design of [the review gate design](design.md), which this extends and doesn't repeat |
| Requirements | [The review gate's requirements](requirements.md), accepted by Tommy on 4 Dec 2026. This page builds step 1 of their [steps](requirements.md#3-steps): requirements 2, 8, 10 and 11, and their part of 12 |
| Items | [#308](https://github.com/tjentic/tjentic/issues/308), [#368](https://github.com/tjentic/tjentic/issues/368) |
| Scope | `tj-listener review` in `tj/`, on `main` while it is frozen for the Rust-only switch ([#330](https://github.com/tjentic/tjentic/issues/330)), which takes it by merge as it moves `tj/` to the root ([#349](https://github.com/tjentic/tjentic/issues/349)). No store schema change, no Python change |
| Code read | `main` at `7ca816c`, 4 Dec 2026 |

### In 30 seconds

- Every `tj review` comment ends with a hidden **record**: the round, the head it reviewed, the cap and every finding with its ID and status. The next run reads the latest record the developer's account or a writer posted, and carries it forward. Nothing goes in TJ's store.
- Round 1 reviews the whole pull request, as today. A later round reviews **only the change since the last reviewed head**, worked out with `git merge-tree` so a merge of the base branch adds nothing, and must give a **verdict on every open finding**. A new finding outside the round's change that doesn't block is dropped.
- The status comes from the record: `failure` while any open finding blocks, by today's rule (`CRITICAL`, `HIGH` or exposing). Step 2 hands that rule to the review skill.
- After three failing rounds, or a round that fixed nothing and raised new blocking findings, the round **hands over**: its comment lists each open blocking finding with the reviewer's recommendation and tick boxes. `tj review` runs no reviewer until someone ticks, and with ticks and no new commits it works the status out again without one.

---

## 1. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The record in each comment, reading the latest one back, the round's range, the verdicts, the cap, the handover and reading its tick boxes | Review skills chosen by file pattern, blocking decided by the skill, disputes, assist mode: steps 2 and 4, on the Rust-only branch | `gh`, as today, plus reading the pull request's comments and each author's permission |
| Pass 2's schema gaining verdicts and recommendations | `dev:review` and `personal:review`: step 3 | `git merge-tree` and `git commit-tree` in the review's own repository |
| `review-rounds` in `.tjentic/config.toml` at the base | TJ's GitHub App, whose check run buttons replace the tick boxes later. The accept command with a desktop confirmation, step 6, after [#333](https://github.com/tjentic/tjentic/issues/333): the tick boxes stay, and that command adds a way an agent can't forge | |

---

## 2. The plan

```mermaid
sequenceDiagram
    participant T as tj review
    participant G as GitHub
    participant C as Client, headless
    T->>G: read the pull request, as today
    T->>G: read its comments: the latest record, and its tick boxes
    T->>T: apply the ticks; decide: round, recount or wait
    alt waiting for a decision
        T->>G: status failure, linked to the handover
    else recount: ticks and no new commits
        T->>G: comment with the new record, then the status
    else round
        T->>T: fetch base, head and the last reviewed head; the round's range
        T->>G: status pending
        T->>C: pass 1 on the round's range
        T->>C: pass 2 with the open findings, verdict on each
        T->>T: merge into the record; cap and handover
        T->>G: comment with the record, then the status
    end
```

### 2.1 The record

- **Where.** At the end of each comment `tj review` posts, inside `<!-- tj-review-record` and `-->`, as one line of JSON. It is on GitHub because the requirements need every machine to see it and the store is rebuilt from one baseline in [#349](https://github.com/tjentic/tjentic/issues/349). Every `--` in the JSON is written `--`, which JSON reads back the same and which can't end the HTML comment.
- **What.** `version` (1), the pull request's number, the round, the reviewed head and the round's base (both full IDs), `failing` (the failing rounds so far), `cap`, `extra` (rounds allowed past the cap), `handover` (whether this round handed over), and each finding: `id`, `file`, `line`, `severity`, `kind`, `convention`, `summary` cut to 300 characters, `exposes`, `scope`, `status` (`open`, `fixed`, `waived`, `filed` or `dropped`), the round it was raised and settled in, the item it was filed as, and the recommendation.
- **IDs.** `R<round>-<n>`, numbered in the order pass 2 returned them. An ID never changes, so a reader and the next round can name it.
- **Which record counts.** The latest by creation time among the pull request's issue comments whose body has the marker, whose record names this pull request, and whose author has write access, asked once for each author with `GET repos/O/R/collaborators/<login>/permission`. Someone without write access, such as the pull request's author, can't plant one: GitHub lets only the comment's author and people with write access edit a comment ([D-R4](#3-decisions)). A record TJ can't read, or of another version, ends the run in `error` before `pending`, naming the comment.
- **Size.** The record comes before the comment's other text in its 65,536-character budget and is never cut. Past 32 KiB, settled findings lose their summary; past that, the round ends in `error`, saying to split the pull request.

### 2.2 What a run does

From the latest record, the head GitHub reports and the ticks:

| Record | Head | Ticks since | Run |
| --- | --- | --- | --- |
| None | | | Round 1, the whole pull request |
| Any | Not the record's head | Handover with no tick | **Wait**: `failure` on the new head, `Waiting for a decision on the review`, linked to the handover. No reviewer |
| Any | Not the record's head | Otherwise | A **round**, after applying the ticks |
| Finished | The record's head | Some | **Recount**: apply the ticks, post a comment with the new record, then its status. No reviewer |
| Finished | The record's head | None | Set the record's status again, linked to its comment, and print it. No reviewer |
| Ended in `error` | The record's head | | The same round again |

A run that ends in `error` still posts its record with the earlier findings unchanged, so the next run finds them.

### 2.3 The round's range

- Round 1's range is the merge base to the head, as today.
- A later round fetches the record's head, `P`, with the base and head. When `P` is an ancestor of the head, TJ runs `git merge-tree --write-tree P <merge base>`, which brings the previous head onto the current base, and `git commit-tree` makes a commit `R` of that tree with parent `P`, which no ref holds. The round's range is `R..head`: the author's own changes since the last round, without a merge of the base branch ([D-R2](#3-decisions)).
- When `P` can't be fetched, isn't an ancestor of the head, as after a rebase, or the merge conflicts, the round reviews the whole pull request, as requirement 2 says, still with the verdicts.
- The diff of the round's range goes in `.git/tj-review.diff`, where pass 1 and pass 2 read the change, and the whole pull request's diff in `.git/tj-pull.diff`, for context. Binary files render for both. `unread` and the changed paths are the round's, so the reviewer must read the round's change in full and may read the rest.
- Every git command keeps today's isolation: no hooks, no file monitor, no user settings.

### 2.4 Pass 2 and the verdicts

- Pass 2's brief adds the open findings, each with its ID, file, line and summary, and the settled ones, by ID, file and summary, and says to give a verdict on each open finding and not to raise a settled one again without naming it.
- The schema gains `verdicts[]`, each `id`, `fixed` (boolean) and `evidence`, and each finding gains `reopens` (an ID or null) and `recommendation`: `action` (`fix`, `waive` or `follow-up`) and `reason`. The schema lists exactly the open IDs, as it lists the conventions today. TJ refuses output that misses an open ID or names one twice, as it refuses a missing field: the round is `error` ([D-R3](#3-decisions)).
- **Merging the result.** An open finding marked fixed becomes `fixed`, settled in this round. A new finding that `reopens` a fixed one opens it again under its old ID; one that reopens a waived one is shown and changes nothing, because a waiver is a person's decision. A new finding in round 2 or later whose file and line fall outside the round's change, by the new-side ranges of the round diff's hunks with three lines either side, or whose file the round didn't change, counts only if it blocks; otherwise it is `dropped`, shown collapsed. Findings outside the pull request's change are filed as today.

### 2.5 The status, the cap and the handover

- **Status.** `failure` while any `open` finding blocks, by today's rule; `success` otherwise. A non-blocking open finding stays "fix in this PR", with a verdict each round.
- **Counting.** A round that ends in `failure` adds one to `failing`. A recount and a wait add nothing.
- **Cap.** `review-rounds` in `.tjentic/config.toml` at the base, a whole number of at least 1, 3 when absent. The base governs, as for `review`, so a pull request can't raise its own cap.
- **Handover.** A failing round hands over when `failing` reaches the cap plus `extra`, or when it is round 2 or later, fixed no blocking finding and raised a new one. Its comment lists each open blocking finding with its recommendation and reason, then the tick boxes, between `<!-- tj-review-decisions -->` and `<!-- /tj-review-decisions -->`:

  ```markdown
  - [ ] Allow another round
  - [ ] Waive R1-3
  - [ ] Follow up R1-3 in an issue
  ```

  A finding that exposes something gets no follow-up box, since it must never go into an issue. The status says `3 blocking findings after 3 rounds: waiting for a decision`.
- **Reading the ticks.** TJ reads the boxes of the handover comment the record came from, only between those markers, and only lines of exactly that shape with an ID the record holds open; anything else is ignored. Reviewer text is shown in one-line code spans and never starts a line, so it can't add a box. Waive makes the finding `waived`. Follow up files it through the item service, as a finding outside the change is filed today, and makes it `filed`; a filing that fails leaves it open and the comment says why. Allow another round adds one to `extra`. A box ticked once is applied once: the next record holds the result, and its own comment has new boxes.

### 2.6 The comment

Today's comment, with these changes: the header names the round and the cap, the round's range and, for a later round, the whole pull request's range beside it; each finding shows its ID; a section **Earlier findings** lists each one checked with its verdict and evidence; dropped findings are collapsed; the handover adds its recommendations and boxes; the record ends it.

---

## 3. Decisions

| # | Question | Chosen | Rejected because |
| --- | --- | --- | --- |
| D-R1 | Where the findings list lives | A hidden record in each comment | TJ's store: the requirements want every machine to see it, and #349 rebuilds the store. A file in the repository: the pull request would carry its own review's state. Comment threads: step 1 posts one comment, and a thread can't hold a status |
| D-R2 | The range of a later round | `git merge-tree` of the last reviewed head onto the current base, then the diff to the head | `P..head`: a merge of the base branch puts the base's commits in the round. A range-diff of the two patch series: it reads commits, not the change, and isn't a diff the reviewer can read |
| D-R3 | A verdict missing for an open finding | The round is `error` | Treating it as still open: a reviewer that skips the list would hold findings open silently; one that drops it would lose the check. Treating it as fixed: a blocker could disappear unseen |
| D-R4 | Who may tick | Whoever GitHub lets edit the comment: its author and anyone with write access to the repository | Checking each editor through GraphQL's edit history: GitHub already allows only them, and the developer's `gh` login, which agents also hold, would pass either way. That limit stays until TJ's GitHub App |
| D-R5 | Which finding is "outside the round" | By file and line against the round diff's hunks, three lines either side | By file alone: one line changed in a long file would let every minor finding in it through. Asking the reviewer: requirement 12 makes it TJ's |
| D-R6 | A run at a head already reviewed, with no ticks | Set the recorded status again, run nothing | A fresh round: a rerun would be a new reviewer reading the same change, the treadmill this fixes |

---

## 4. What could go wrong

| Risk | What is done about it |
| --- | --- |
| Someone with write access edits the record, or an agent with the developer's login | Accepted until TJ's GitHub App, as for the status. Someone without write access can't edit it, and a record from someone without write access is ignored |
| Two runs on one pull request on one machine post two records for one round | A lock per pull request in TJ's state, beside today's filing lock, held for the whole run. Two machines can still: the latest record wins, and the next round's verdicts cover both |
| The reviewer gives a verdict without checking | The evidence is shown; a blocker marked fixed that isn't comes back as a new finding in the change, which counts since it is in the round |
| A rebase loses the round's narrowing | The round reviews the whole pull request, once; the verdicts still settle the old findings, and minor new ones outside the next round's change are dropped again |
| Records written before this change | There are none; a pull request reviewed before it has no record, and its next run is round 1 |
| The record outgrows the comment | Settled summaries go first; past that the round is `error`, saying to split the pull request |
| A tick that names a finding no longer open | Ignored, as is any line outside the decisions markers |

---

## 5. The tests

Unit tests beside the code, integration tests in `tj/tests/it/review.rs` with the fake `gh` and client, which gain comment listing, comment permissions and a pass 2 answer per round.

| Acceptance case ([requirements](requirements.md#4-acceptance)) | Passes when | Tier |
| --- | --- | --- |
| A second round whose only change fixes the first round's findings reports each as fixed by ID, and raises nothing outside that change that doesn't block | Round 2's range is `R..head`; pass 2's brief lists `R1-1` and `R1-2`; the verdicts mark both fixed; a `LOW` finding outside the round is `dropped`; the status is `success` | Integration |
| A blocking finding a later round doesn't report as fixed still blocks, and a round that gives no verdict on it doesn't finish | A verdict `fixed: false` keeps `failure`; a missing verdict ends in `error` with the record unchanged | Integration |
| A round after a rebase reviews the whole pull request and still gives a verdict on each earlier finding | With `P` not an ancestor, the range is the merge base to the head, and the brief still lists the open IDs | Integration |
| At the cap, or after a round that fixed nothing and raised new findings, `tj review` starts no round, and the comment holds each open finding with a recommendation | After three failing rounds, a push makes the next run set `failure` waiting for a decision, with no pass run; the third comment holds the recommendations and boxes. The same after round 2 fixes nothing and adds a `HIGH` | Integration |
| Ticking waive on every open finding, with no new commits, passes without a reviewer; ticking allow another round starts one | The fake `gh` serves the handover with ticked boxes: the run posts a new record with `waived` and sets `success`, with no pass; with "Allow another round" and a push, a round runs | Integration |
| A merge of the base branch isn't reviewed again | A round after `git merge main` into the head reviews only the author's own change | Integration |
| Nobody without write access can plant a record | A newer record from an author with `read` permission is ignored | Integration |
| The record survives reviewer text | A finding whose summary holds `-->`, `--` and `- [x] Waive R1-1` round-trips, adds no box and doesn't end the comment | Unit |

Once built, run on a real pull request: two rounds, then a handover, ticked on GitHub.

---

## 6. Running it

It ships with the next `tj` release, with no setting to turn on and no migration: a pull request with no record starts at round 1. Rollback is a revert; the records then sit unread in old comments.

## 7. Delivery

| Step | Pull request | State |
| --- | --- | --- |
| Requirements and this design | [#374](https://github.com/tjentic/tjentic/pull/374) | Requirements accepted; design Proposed |
| Build step 1 | #374, after this design is accepted | Not started |

---

## 8. Rust design checklist

The [Rust design checklist](https://github.com/tjentic/rust-standards/blob/2b8887b1dc029606cd8202e7a38ba68f13ca46e7/plugins/rust/skills/conventions/design-checklist/SKILL.md), for what this step changes; the rest is as [the review gate design](design.md#8-where-the-code-lives) answers it.

| Decision | Answer |
| --- | --- |
| Crates | The existing `tj-listener` package |
| Modules | `domain::review::record` holds the record: `Record`, `Entry`, `FindingId`, `Settled`, `Verdict`, `Recommendation`, `Decisions` and the round logic, `Record::next`, as pure code. `github::pull::record` writes and reads its hidden block and the tick boxes, and lists the comments. `worktree::Detached` gains `round`, the range since a reviewed head. `headless` gains the verdicts in its wire type and schema, and `headless::claude::brief` the earlier findings. `project::review` reads `review-rounds`. `domain::review::service::review` takes the record and returns the next |
| Visibility | As the crate does: what `cli::review` uses is `pub`, the rest `pub(crate)` |
| Wiring | `cli::review` reads the record through `github::pull::Pull`, takes the per-pull-request lock, and passes the record to `service::review`, which decides wait, recount or round |
| Values | `FindingId` (`R<round>-<n>`, parsed, refusing anything else), `Cap` (at least 1) |
| Entities | `Record`: one pull request's review state, its identity the pull request, carried from comment to comment |
| State | `Settled`: `Open`, `Fixed`, `Waived`, `Filed`, `Dropped`. `Open` moves to any other; `Fixed` back to `Open` only by `reopens`; `Waived` and `Filed` never move |
| Behaviour | `Record::next` (round, wait or recount), `Record::merge` (verdicts and new findings), `Record::status`, `Record::hands_over`, `Decisions::apply`, `Hunks::covers` |
| Ports | `Forge` gains `record`, reading the latest record and its ticks. `Passes::judge` takes the open and settled entries. No new port |
| Wire types | `github::pull::record` owns the record's JSON (`deny_unknown_fields`, every field required) and converts with `TryFrom`; `headless` owns the verdicts. No domain type derives serde |
| Storage | None. The per-pull-request lock is a file in TJ's state, as the filing lock is |
| Error enums | `RecordError` (unreadable, other version, other pull request), `headless::Returned`'s refusal of a missing or repeated verdict, `RoundError` (Git couldn't work out the range). Each before `pending` refuses with exit 2; after it, `error` |
| Panics | None new |
| Crates compared | None: the record's JSON uses `serde_json`, already a dependency, and the tick boxes are parsed line by line |
| Tests | [Section 5](#5-the-tests) |
| Toolchain | Unchanged |

---

## 9. Open questions

None. Undecided parts of the system belong to steps 2 to 5 and their own designs.

## 10. Status and change log

Status: Proposed, 4 Dec 2026.

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed |

Not verified: that GitHub lets only a comment's author and people with write access edit it, and keeps a task list's tick in the comment's body; that a reviewer's verdicts hold over real rounds. Code read at `main` `7ca816c`, 4 Dec 2026. Verified with Git 2.56.1 on a scratch repository, 4 Dec 2026: after a pull request merged its base and then changed one line, `R..head` held only that line, where `P..head` also held the base's change.
