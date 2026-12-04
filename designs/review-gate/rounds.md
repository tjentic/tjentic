# Review rounds that settle: step 1

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Level | Full, as a sub-design of [the review gate design](design.md), which this extends |
| Requirements | [The review gate's requirements](requirements.md), accepted by Tommy on 4 Dec 2026. This page builds step 1 of their [steps](requirements.md#3-steps): requirements 2, 8, 10 and 11, and their part of 12 |
| Replaces | In [the review gate design](design.md): the boundary's line "Reviewing again only what changed since the last review", 2.4's "the next review at the new head confirms the fix", and decision 3's "a re-review always covers the whole pull request". In `docs/workflows/README.md`, "never only what changed since an earlier review". The build updates both |
| Items | [#308](https://github.com/tjentic/tjentic/issues/308), [#368](https://github.com/tjentic/tjentic/issues/368) |
| Scope | `tj-listener review` in `tj/`, on `main` while it is frozen for the Rust-only switch ([#330](https://github.com/tjentic/tjentic/issues/330)), which takes it by merge as it moves `tj/` to the root ([#349](https://github.com/tjentic/tjentic/issues/349)). No store schema change, no Python change |
| Code read | `main` at `7ca816c`, 4 Dec 2026 |

### In 30 seconds

- Each finished `tj review` comment ends with a hidden **record**: the round, the head and merge base it reviewed, the cap, and every tracked finding with its ID and standing. The next run reads the latest record that someone with write access posted. Nothing goes in TJ's store.
- Round 1 reviews the whole pull request, as today. A later round reviews **only the change since the last reviewed head**, worked out with `git merge-tree` so a merge of the base branch adds nothing, and must give a **verdict on every open finding**. A new finding outside the round's change counts only if it blocks.
- The status comes from the record: `failure` while any open finding blocks. Step 1 sets "blocks" by today's rule, `CRITICAL`, `HIGH` or exposing; the record stores only the answer, so step 2 changes who decides it, not the record.
- After three failing rounds, or a round that fixed none of the blockers it started with and raised new ones, the round **hands over**: its comment lists each open blocker with the reviewer's recommendation, and tick boxes. `tj review` runs no reviewer until someone ticks, and with ticks and no new commits it works the status out again without one.

---

## 1. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The record in each comment, reading the latest one back, the round's range, the verdicts, the cap, the handover and reading its tick boxes | Review skills chosen by file pattern, blocking decided by the skill, disputes and assist mode: steps 2 and 4, on the Rust-only branch | `gh`, as today, plus listing the pull request's comments and each author's permission |
| Pass 2's schema gaining verdicts and recommendations | `dev:review` and `personal:review`: step 3 | `git merge-tree`, in the review's own repository |
| `review-rounds` in `.tjentic/config.toml` at the base | `tj approve` with a desktop confirmation: step 6, its own design. TJ's GitHub App, whose check run buttons replace the tick boxes | |

---

## 2. The plan

```mermaid
sequenceDiagram
    participant T as tj review
    participant G as GitHub
    participant C as Client, headless
    T->>T: take the pull request's lock
    T->>G: read the pull request, as today
    T->>G: list its comments: the latest record and its ticks
    T->>T: next step: wait, again, recount or proceed
    alt wait or again
        T->>G: the status, linked to the record's comment
    else recount
        T->>G: comment with the new record, then the status
    else proceed
        T->>T: fetch base, head and the last reviewed head; the round's change
        opt the change is empty: carry
            T->>G: comment with the record at the new head, then the status
        end
        T->>G: status pending
        T->>C: pass 1 on the round's range
        T->>C: pass 2 with the open findings, a verdict on each
        T->>T: merge into the record; cap and handover
        T->>G: check no newer record; comment with the record, then the status
    end
```

### 2.1 The record

- **Where.** The last block of a comment `tj review` posts: `<!-- tj-review-record`, one line of JSON, `-->`, ending the body. It is on GitHub because the requirements need every machine to see it, and the store is rebuilt from one baseline in #349. In the JSON every `-` in a string is written as the escape `\u002d`, which JSON reads back the same, so nothing in it can end the HTML comment ([D-R7](#3-decisions)).
- **What.** `version` (1); the pull request's number; `round`; `head` and `merge_base`, the full IDs reviewed; `failing`, the failing rounds so far; `cap`; `extra`, rounds allowed past the cap; `handover`; and `tracked`, each with `id`, `file`, `line`, `label`, `summary` and `consequence` (each cut to 300 characters), `blocks`, `exposes`, `in_change` (whether the pull request's own change brought it), `standing`, the rounds it was raised and settled in, the item it was filed as, and its recommendation, an action and a reason cut to 300 characters. `label` is text TJ shows and never reads: in step 1 it is today's severity, kind and convention, such as `HIGH · standards · rust:domain-design`. The record holds no publisher's vocabulary, as requirement 4 asks ([D-R8](#3-decisions)).
- **IDs.** `R<round>-<n>`, numbered in the order pass 2 returned them. An ID never changes.
- **Only what counts.** A finding a later round shows but doesn't count, outside its change and not blocking, isn't in the record.
- **Which record counts.** TJ lists the pull request's issue comments, oldest first and every page. It keeps those whose author has write, maintain or admin permission, asked once for each author with `GET repos/O/R/collaborators/<login>/permission`; it reads no other comment's body. Of those, the latest by creation time, then comment ID, whose body ends with a record block. A record that doesn't parse, or names another pull request, is skipped, with a line in the terminal naming the comment, and the one before it counts. A record of an older version than TJ reads counts as none, so that pull request starts again at round 1, and the comment says so. A newer version refuses the run before `pending`: update `tj`. Someone without write access can't edit another's comment on GitHub, so the record and its boxes can only be changed by those it trusts ([D-R4](#3-decisions)).
- **Size.** The record and the decisions block are written first and never cut, measured after escaping; the comment's other text fits around them, within GitHub's 65,536 characters, as today. Past 48 KiB, settled findings leave the record, since only open ones decide anything later. When the open findings alone are past it, the round ends in `error`, saying the pull request has too many open findings to track and should be split.
- **Inert reviewer text.** Every piece of reviewer text the comment shows, pass 1's raw output included, has `tj-review-record` and `tj-review-decisions` respelled with a U+2010 hyphen, as filing respells its marker today. And only the body's final block is read as the record, and only the block immediately before it as the decisions, so text earlier in the body can't stand for either.

### 2.2 What a run does

A second run on the same pull request on this machine refuses while the first holds its lock, a file in TJ's state beside the filing lock, taken before the comments are read. From the latest record, the pull request's head and merge base, and the ticks in the record's comment:

| Record | Head | Run |
| --- | --- | --- |
| None | | **Round 1**, the whole pull request |
| Handed over, no tick | Any | **Wait**: `failure` on the head, `Waiting for a decision on the review`, linked to the handover. No reviewer |
| Ticked | The record's head | **Recount**: apply the ticks; post a comment with the new record, then its status. No reviewer |
| Any other | The record's head | **Again**: set the record's status again, linked to its comment, and print it. No reviewer ([D-R6](#3-decisions)) |
| Any other, or ticked | Another | **Proceed**: apply any ticks, fetch, and work out the round's change. When it is empty, as after only a merge of the base, **carry**: post a comment saying nothing but the base changed, with the record at the new head, then its status, and no reviewer. Otherwise a **round** |

- **Ticks and the handover.** Applying ticks clears `handover`, then sets it again when blockers are still open and `failing` is still at least the cap plus `extra`. A recount or carry that leaves `handover` set posts a fresh decisions block for the blockers still open, so there is always a box to tick: after waiving one of three blockers, or after a follow-up whose filing failed. A wait posts no comment.

- **An errored run posts no record.** Its comment says why it didn't finish, as today, and has no record or boxes, so the latest finished record still counts and the next run starts from it. A round that errors after a push therefore reviews, next time, everything since the last finished round.
- **Before posting,** a round lists the comments again. If a newer record has appeared since it read one, it posts nothing, sets that record's status again, linked to its comment, since this run's `pending` may have replaced it, and exits 2, saying another review finished first. Two machines can still race between that check and the post; the next run then counts the later record only.
- **Refusals.** A permission lookup that fails, a held lock and a record of a newer version refuse before `pending`, with exit 2.

### 2.3 The round's range

- Round 1's range is the merge base to the head, as today.
- A later round fetches the record's head, `P`, with the base and head. When `P` is an ancestor of the head, and the record's merge base is an ancestor of the current one, TJ runs `git merge-tree --write-tree P <merge base>`, which puts the previous head onto the current base. The round's change is the diff from that tree to the head: the author's own changes since the last round, without any merge of the base branch ([D-R2](#3-decisions)). The comment names it as "since `P`, on `<merge base>`", and `pending` and the status as `P..head`, short.
- **Attributes.** The round's diff, its changed paths, its hunks and `git merge-tree` read attributes from the merge base commit, never from the tree, so a `.gitattributes` the pull request adds can't hide its own later changes, as [2.1 of the design](design.md#21-the-range-and-the-checkout) holds for round 1.
- When `P` can't be fetched or isn't an ancestor, as after a rebase, when the record's merge base isn't an ancestor of the current one, as after a retarget, or when the merge conflicts, the round reviews the whole pull request, as requirement 2 says, still with the verdicts.
- The round's diff goes in `.git/tj-review.diff`, where both passes read the change, and the whole pull request's in `.git/tj-pull.diff`, for context. Binary files render for both. `unread` and the changed paths are the round's, so the reviewer must read the round's change in full and may read the rest. Pass 1's argument is the tree and the head.
- Every git command keeps today's isolation: no hooks, no file monitor, no user settings. Nothing is committed in the review's repository, which has no identity.

### 2.4 Pass 2 and the verdicts

- **The brief** adds the open findings, each with its ID, file, line, summary and consequence, and the settled ones by ID, file and summary, and says to give a verdict on each open one and not to raise a settled one again without naming it.
- **The schema** gains `verdicts`, an object whose properties are exactly the open IDs, each required, with `fixed` (boolean) and `evidence`, so the client itself refuses a missing or unknown ID. Each finding gains `reopens`, an ID or null, and `recommendation`: `action` (`fix`, `waive` or `follow-up`) and `reason`. TJ also checks the verdicts on parsing; output without one for each open ID is unreadable, and the round is `error` ([D-R3](#3-decisions)).
- **Merging the result:**
  - An open finding marked fixed becomes `fixed`, settled in this round.
  - A new finding that `reopens` a `fixed` one opens it again under its old ID. One that names any other ID, or none it knows, is a new finding.
  - A new finding in round 2 or later counts if it blocks. Otherwise: if the pull request's change didn't bring it, it is filed as today; if it falls outside the round's change, it is shown collapsed as "not raised: outside this round" and not tracked; otherwise it is tracked. "Outside the round's change" is by the new-side ranges of the round diff's hunks, three lines either side, read from the `@@` lines of `git diff -U0 -- <path>` for each path the existing `--numstat -z` lists, so only those lines are parsed; a finding with no line is outside when the round didn't change its file ([D-R5](#3-decisions)).

### 2.5 The status, the cap and the handover

- **Status.** `failure` while any `open` finding has `blocks`; `success` otherwise. A non-blocking open finding stays "fix in this PR", with a verdict each round.
- **Counting.** A round that ends in `failure` adds one to `failing`. A wait, recount or carry adds nothing.
- **Cap.** `review-rounds` in `.tjentic/config.toml` at the base, a whole number of at least 1, 3 when absent. The base governs, as for `review`, so a pull request can't raise its own cap. Older builds ignore the key.
- **Handover.** A failing round hands over when `failing` is at least the cap plus `extra`, or when it is round 2 or later, started with at least one open blocker, fixed none of them and raised a new blocker. Its comment lists each open blocker with its recommendation, then the decisions block, immediately before the record:

  ```markdown
  <!-- tj-review-decisions -->
  - [ ] Allow another round
  - [ ] Waive R1-3
  - [ ] Follow up R1-3 in an issue
  <!-- /tj-review-decisions -->
  ```

  A finding that exposes something gets no follow-up box, since it must never go into an issue. The status says `3 blocking findings after 3 rounds: waiting for a decision`.
- **Reading the ticks.** Only lines of exactly those shapes, inside that block, with an ID the record holds open, count. Waive makes the finding `waived`. Allow another round adds one to `extra`. Follow up files the finding as its own item through the item service: its description holds the finding's file, line, summary, consequence and the link to the comment that raised it, and its marker is made from the pull request, the finding's ID and the ID of the comment that raised it, so it is never merged into another item, even after IDs restart. Filing reads the tracker from the base's `.tjentic/tracker.toml`, which a recount reads with one fetch of the base. A filed finding becomes `filed`; a filing that fails leaves it open, and the comment says why. A box ticked once is applied once: the next record holds the result, and a later handover's comment has new boxes.

### 2.6 The comment

Today's comment, with these changes. The header names the round and the cap, and the round's range beside the whole pull request's. Each tracked finding shows its ID. **Earlier findings** lists each one checked, with its verdict and evidence. Findings not raised, outside the round, are collapsed. The handover adds its recommendations and boxes. The record ends it. A recount or carry posts a short comment of its own; a wait and an again post none.

---

## 3. Decisions

| # | Question | Chosen | Rejected because |
| --- | --- | --- | --- |
| D-R1 | Where the findings list lives | A hidden record ending each finished comment | TJ's store: the requirements want every machine to see it, and #349 rebuilds the store. A file in the repository: the pull request would carry its own review's state. Review threads: step 1 posts one comment |
| D-R2 | The change of a later round | The diff from `git merge-tree` of the last reviewed head onto the current base, to the head | `P..head`: a merge of the base puts the base's commits in the round. A commit of that tree with `git commit-tree`, for a commit range: the review's repository has an empty identity, which `commit-tree` refuses (Git 2.56.1), and the commit would be one no reader can find. A range-diff: it compares commits, not the change |
| D-R3 | A verdict missing for an open finding | The schema requires one per ID, and TJ refuses output without them: the round is `error` | Treating it as open: a reviewer that skips the list holds findings silently. As fixed: a blocker disappears unseen |
| D-R4 | Who may tick, and whose record counts | Those GitHub lets edit the comment: its author and anyone with write access. Records of anyone else aren't read | Checking each edit's author through GraphQL: GitHub already limits edits to them, and the developer's `gh` login, which agents also hold, passes either way, until `tj approve` and TJ's GitHub App |
| D-R5 | Which finding is outside the round | By file and line against the round diff's hunks, three lines either side | By file alone: one changed line would let every minor finding in a long file through. Asking the reviewer: requirement 12 makes it TJ's |
| D-R6 | A run at a head already reviewed, with no ticks | Set the recorded status again, run nothing | A fresh round: a rerun would be a new reviewer reading the same change, the treadmill this fixes |
| D-R7 | Keeping reviewer text out of the record's HTML comment | Escape every `-` in the JSON as `\u002d` | Base64: the record would be a third larger and unreadable on GitHub |
| D-R8 | What the record stores about a finding | `blocks`, `exposes`, `in_change` and an opaque `label` | Severity, kind, convention and scope: `dev:review`'s vocabulary, which requirement 4 takes out of TJ; step 2 would have to change the record |
| D-R9 | An errored run | Posts no record; the last finished one counts | Posting the earlier record again at the errored head: the next round would start past code never reviewed |

---

## 4. What could go wrong

| Risk | What is done about it |
| --- | --- |
| Someone with write access edits the record or ticks, or an agent with the developer's login | Accepted until `tj approve` and TJ's GitHub App, as for the status. An installed GitHub App with write access to issues can edit comments too, the same accepted risk |
| A pull request's text forges a record or a tick | Reviewer text has the markers respelled, and only the final blocks are read (2.1) |
| Someone posts a broken record | Only writers' comments are read; a broken one is skipped and the one before counts |
| Two runs race | One lock per pull request on a machine; a newer record found before posting ends the later run in `error` (2.2) |
| The reviewer gives a verdict without checking | The evidence is shown; a blocker marked fixed that isn't comes back as a finding in the round, which counts |
| A rebase or retarget loses the round's narrowing | The round reviews the whole pull request once; the verdicts still settle the old findings |
| A round errors, then the author pushes | No record was posted, so the next round covers everything since the last finished round (D-R9) |
| A false blocker can't be argued away | Step 1 has no disputes: it reaches the handover in at most two more failing rounds, where it is waived. Step 2 adds disputes |
| The record outgrows the comment | Settled findings leave it first; past that, `error`, saying to split the pull request |
| Step 2 changes the record | A new version: open pull requests start again at round 1, as an older record counts as none |

---

## 5. The tests

Unit tests beside the code, and integration tests in `tj/tests/it/review.rs`, whose fake `gh` gains comment listing with pages, permissions and edited bodies, and whose fake client a pass 2 answer per round.

| Acceptance case ([requirements](requirements.md#4-acceptance)) | Passes when | Tier |
| --- | --- | --- |
| A second round whose only change fixes the first round's findings reports each as fixed by ID, and raises nothing outside that change that doesn't block | Round 2's diff holds only the fix; the brief lists `R1-1` and `R1-2`; both are marked fixed; a `LOW` finding outside the round is shown as not raised and not tracked; the status is `success` | Integration |
| A blocking finding a later round doesn't report as fixed still blocks, and a round that gives no verdict on it doesn't finish | `fixed: false` keeps `failure`; a missing verdict ends in `error` with no record posted | Integration |
| A round after a rebase reviews the whole pull request and still gives a verdict on each earlier finding | With `P` not an ancestor, the diff is the merge base to the head, and the brief lists the open IDs | Integration |
| At the cap, or after a round that fixed nothing and raised new findings, `tj review` starts no round, and the comment holds each open finding with a recommendation | After three failing rounds, a push makes the next run wait with no pass; the third comment holds the recommendations and boxes. The same after round 2 fixes none of its blockers and adds a `HIGH`; and not after a round that started with none open | Integration |
| Ticking waive on every open finding, with no new commits, passes without a reviewer; allow another round starts one | The fake `gh` serves the ticked handover: the run posts a record with each `waived` and sets `success`, with no pass; with "Allow another round" and a push, a round runs | Integration |
| Partly waived, then pushed, the pull request can still be decided | Waive one of three blockers at the handover's head; the recount posts a fresh block for the other two; a push waits; ticking the rest and pushing again proceeds | Integration |
| A merge of the base branch alone isn't reviewed | A push that only merges `main` carries the record to the new head with no pass | Integration |
| A round that errors doesn't move the record | An `unread` path at round 2 posts no record; after a push, round 2 reviews since round 1's head | Integration |
| Nobody without write access plants a record or a tick | A newer record from a `read` author is never read; pass 1 output holding `<!-- tj-review-decisions -->` and `- [x] Waive R1-1` adds no tick | Integration |
| The record survives reviewer text | A finding whose summary holds `-->`, `--` and the marker words round-trips and leaves the comment's blocks intact | Unit |

Once built, run on a real pull request: two rounds, then a handover, ticked on GitHub.

---

## 6. Running it

It ships with the next `tj` release, with no setting to turn on and no migration: a pull request with no record starts at round 1. Rollback is a revert; the records then sit unread in old comments.

## 7. Delivery

| Step | Pull request | State |
| --- | --- | --- |
| Requirements and this design | [#374](https://github.com/tjentic/tjentic/pull/374) | Requirements accepted; design Proposed |
| Build step 1, with the review gate design and `docs/workflows/README.md` updated | #374, after this design is accepted | Not started |

---

## 8. Rust design checklist

The [Rust design checklist](https://github.com/tjentic/rust-standards/blob/2b8887b1dc029606cd8202e7a38ba68f13ca46e7/plugins/rust/skills/conventions/design-checklist/SKILL.md), for what this step changes; the rest is as [the review gate design](design.md#8-where-the-code-lives) answers it.

| Decision | Answer |
| --- | --- |
| Crates | The existing `tj-listener` package |
| Modules | `domain::review::record`: the record and its rules, pure code. `github::pull::record`: the record's wire JSON, its block, the decisions block, and listing the comments with their authors' permissions. `worktree::Detached::since` and `worktree::Hunks`: the round's change and its new-side line ranges, parsed from `git diff -U0`. `headless`: the verdicts and recommendations in its wire type and schema; `headless::claude::brief`: the tracked findings. `project::review`: `review-rounds`. `cli::review`: the lock, then the record, then the next step |
| Names | `Record` (one pull request's review state), `Tracked` (a finding the record follows: a `Finding` is one round's output, which the record turns into a `Tracked` with an ID), `FindingId`, `Standing` (`Open`, `Fixed`, `Waived`, `Filed`), `Verdict`, `Recommendation`, `Decisions`, `Next` (`Wait`, `Again`, `Recount`, `Proceed`), `Cap`, `Hunks` |
| Visibility | As the crate does: what `cli::review` uses is `pub`, the rest `pub(crate)` |
| Wiring | `cli::review` takes the lock and reads the record through `github::pull::Pull`, which implements `Forge::record`. `Record::next(head, ticks)` gives the `Next` step before any fetch: `Wait`, `Again` and `Recount` call `service::conclude`, which posts and sets the status with no checkout or pass (a recount fetches the base alone if it files a follow-up). `Proceed` builds the checkout, then `Detached::since` gives the round's change; an empty one calls `service::conclude` as a carry, any other `service::review` with the record |
| Values | `FindingId::parse(&str) -> Result<FindingId, FindingIdError>`, `R<round>-<n>` with both at least 1. `Cap::new(u32) -> Result<Cap, CapError>`, at least 1. `Hunks::covers(file, line) -> bool` |
| Entities and aggregates | `Record` is the aggregate root, its identity the pull request; each `Tracked` lives inside it and changes only through its methods. `Record::restore` builds one from the wire type and refuses broken invariants: unique IDs, a round of at least 1, `failing` at most the round, settled rounds no later than the round. Text in it is anyone-with-write-access's, so it is checked, never trusted |
| Events | None: the record is state carried from comment to comment, and nothing subscribes to it |
| State | `Standing`: `Open` moves to `Fixed`, `Waived` or `Filed`; `Fixed` back to `Open` only through `reopens`; `Waived` and `Filed` never move. The methods that move it return `TransitionError` for any other move |
| Behaviour | `Record::next`, `Record::merge` (a round's verdicts and findings), `Record::decide` (the ticks: the root applies `Decisions`), `Record::status`, `Record::hands_over`, `Hunks::covers` |
| Ports | `Forge` gains `record`, the latest record and its ticks, and `newer`, whether a newer record appeared. `Passes::judge` takes the tracked findings. `Backlog` gains `follow_up`, which files one `Tracked` with its comment's link and marker, beside `file`, which keeps taking a round's `Finding`s. No new port |
| Wire types | `github::pull::record` owns the record's JSON (`deny_unknown_fields`, every field required) and converts with `TryFrom` through `Record::restore`; `headless` owns the verdicts. No domain type derives serde |
| Storage | None. The per-pull-request lock is a file in TJ's state, as the filing lock is |
| Error enums | `FindingIdError`, `CapError`, `RecordError` (broken invariant), `TransitionError`, `RoundError` (Git couldn't work out the round's change). A newer record version, and a held lock, refuse before `pending` with exit 2; anything after it ends in `error` |
| Panics | None new |
| Crates compared | **The record:** `serde_json`, already a dependency. **The hunks:** `unidiff` 0.3 and `patch` 0.7 parse whole diffs, with their file headers and quoting, which TJ doesn't need: it asks Git for one path's `-U0` diff at a time and reads only `@@ -a,b +c,d @@` lines, so a line parser is chosen, as for the tick boxes |
| Tests | [Section 5](#5-the-tests) |
| Toolchain | Unchanged |

---

## 9. Open questions

None. Disputes, skills by file pattern and assist mode belong to steps 2 and 4 and their own designs.

## 10. Status and change log

Status: Proposed, 4 Dec 2026.

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed |

Not verified: that GitHub keeps a ticked box in the comment's body for the API, and lets only a comment's author and people with write access edit it; that `/code-review` takes a tree and a head; that a reviewer's verdicts hold over real rounds. Code read at `main` `7ca816c`, 4 Dec 2026. Verified with Git 2.56.1 on a scratch repository, 4 Dec 2026: after a pull request merged its base and then changed one line, the diff from `git merge-tree` of the previous head onto the merge base to the head held only that line, where `P..head` also held the base's change.
