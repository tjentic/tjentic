# Re-reviews that settle

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 19 Dec 2026, with the [requirements](requirements.md) and their [open questions](requirements.md#7-open-questions) decided as recommended; that shipped in [#374](https://github.com/tjentic/tjentic/pull/374). [Earned rounds](#45-the-cap-and-the-handover) were accepted by Tommy and built in [#666](https://github.com/tjentic/tjentic/pull/666), 24 Dec 2026. The reread on a [more capable lane](#41-what-a-round-reads) was proposed by an agent and accepted by Tommy, 31 Dec 2026 |
| Level | Full, as the [requirements](requirements.md#6-blast-radius-and-level) say, confirmed by Tommy on 19 Dec 2026 |
| Requirements | [requirements.md](requirements.md) |
| Items | [#308](https://github.com/tjentic/tjentic/issues/308), [#368](https://github.com/tjentic/tjentic/issues/368), [#663](https://github.com/tjentic/tjentic/issues/663) and [#982](https://github.com/tjentic/tjentic/issues/982) |

### In 30 seconds

- **The first review** of a pull request reads all of it, as today.
- **Every later review** reads only what the author changed since, and says for each earlier finding whether it's fixed.
- **TJ remembers the findings** in a hidden block at the end of its own comment, so every machine sees them.
- **Each failing comment has tick boxes** to waive a finding or file it as a tracker item.
- **After 3 failing reviews**, TJ reviews only a push that changes the file of every finding still blocking, or one it can't compare with the last review, such as a rebase or an amended commit. Nobody clicks for it.
- **After 6**, TJ stops and hands the open findings to the maintainer with a recommendation each. No reviewer runs until they tick a box.

### Words used here

These come first, not last, so each is defined before it's used.

- **Round:** one review that ran a reviewer. Round 1 reads the whole pull request; later rounds are re-reviews.
- **Finding:** one problem a reviewer reports. A **tracked** finding gets an ID and is kept across rounds: `R2-1` is the first of round 2.
- **Blocker:** a finding that keeps the `review` status at `failure`. One rated `CRITICAL` or `HIGH`, or one that could expose a secret, as the [review gate](../review-gate/design.md#3-decisions) decides (D16).
- **Small finding:** one that doesn't block.
- **Open:** not yet fixed, waived or filed.
- **Waive:** the maintainer says a finding doesn't need fixing. It stops counting.
- **File:** TJ turns the finding into an item in the repository's tracker. It stops counting here and is fixed there. TJ files a small finding the reviewer recommends filing without asking; the maintainer ticks to file any other.
- **Verdict:** a reviewer's answer, for one open finding, of whether it's fixed, with its evidence.
- **Record:** TJ's list of tracked findings and their standing, hidden at the end of its comment.
- **The last reviewed commit:** the newest commit whose own changes a round has read.
- **Carry:** moving the record to a new commit when the author only merged the base branch in. No reviewer runs.
- **Failing round:** a round that ends with a blocker open.
- **Cap:** how many failing rounds run whatever is pushed. It's 3.
- **Earned round:** a round after the cap that TJ allows by itself, because the push changes the file of every open blocker, or can't be compared with the last review.
- **Handover:** the stop after 3 more failing rounds, 6 in all. No reviewer runs until the maintainer ticks a box.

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
    failed{"Is a blocker still open<br>after 3 failing rounds?"}
    new{"Anything new pushed, or a<br>more capable lane stated?"}
    fixes{"Does the push change every<br>open blocker's file, or<br>can TJ not compare it?"}
    stop("Handed over to you. No<br>reviewer until you tick a box")
    again("Set the status<br>again. No reviewer")
    carry("Move the record<br>forward. No reviewer")
    review["The reviewer reads the new<br>changes, or everything on a<br>more capable lane, and checks<br>each earlier finding"]
    wait("Wait for the fixes, naming the<br>blockers left. No reviewer")
    post("Post the comment, saying what<br>comes next, and set the status")

    start --> failed
    failed -->|"no"| new
    failed -->|"yes"| fixes
    failed -->|"yes, after 6"| stop
    new -->|"no"| again
    new -->|"only main merged in"| carry
    new -->|"yes"| review
    fixes -->|"yes"| review
    fixes -->|"no"| wait
    review --> post
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "tj review runs, and applies any ticked boxes", then = "failed" }

[questions.failed]
text = "Is a blocker still open after 3 failing rounds?"
answers = { no = "new", yes = "fixes", "yes, after 6" = "stop" }

[questions.fixes]
text = "Does the push change every open blocker's file, or can TJ not compare it?"
answers = { yes = "review", no = "wait" }

[questions.new]
text = "Anything new pushed, or a more capable lane stated?"
answers = { no = "again", "only main merged in" = "carry", yes = "review" }

[steps.review]
text = "The reviewer reads the new changes, or everything on a more capable lane, and checks each earlier finding"
then = "post"

[outcomes.stop]
text = "Handed over to you. No reviewer until you tick a box"

[outcomes.wait]
text = "Wait for the fixes, naming the blockers left. No reviewer"

[outcomes.again]
text = "Set the status again. No reviewer"

[outcomes.carry]
text = "Move the record forward. No reviewer"

[outcomes.post]
text = "Post the comment, saying what comes next, and set the status"
```

</details>

- **Only one box runs a reviewer.** Everything else is TJ's own bookkeeping, which is quick and free.
- **TJ's code answers every question** from Git and its own record. The agent's word counts for nothing, and only the reviewer's verdict closes a blocker.
- **Ticks come first:** waived and filed findings stop counting before the questions.
- **A round without progress,** which fixed no blocker and found a new one, takes the "yes" answer before the third failing round.
- **A more capable lane** counts when nothing new was pushed, or only the base branch merged in, and this run applied no ticked boxes.
- **The first review** of a pull request has no record yet, so it goes straight to the reviewer and reads the whole pull request.

---

## 2. A worked example

One pull request, from its first review to its pass.

1. **Round 1 reads the whole pull request.**
   - It finds `R1-1`, a missing rollback (blocks), `R1-2`, an `unwrap` on user input (blocks), and `R1-3`, a vague variable name (small).
   - Status `failure`. Failing rounds: 1 of 3. All three are tracked and open, each with its tick boxes.
2. **The author fixes `R1-1` and `R1-3`, and merges `main` in.**
3. **Round 2 reads only the author's fixes.**
   - `main`'s changes drop out of what it reads.
   - Verdicts: `R1-1` fixed, `R1-2` still open, `R1-3` fixed.
   - New: `R2-1`, the rollback's own error is ignored (blocks).
   - A small wording problem on a line the author didn't touch is shown, folded away, and not tracked. Old text can't keep producing findings.
   - Status `failure`. Failing rounds: 2 of 3. It fixed `R1-1`, so it made progress, and any push gets the next round.
4. **The author merges `main` again and changes nothing else.**
   - TJ carries the record to the new commit. No reviewer runs, and no round is counted.
5. **The author fixes `R2-1`. `R1-2` is still there.**
6. **Round 3:** `R2-1` fixed, `R1-2` still open. Failing rounds: 3 of 3, so from now on a round has to be earned.
   - The comment says the next push must change `src/cli.rs`, the file `R1-2` is in, and recommends how to fix it.
   - It offers three boxes: allow another round, waive `R1-2`, or file it.
7. **The author pushes a change to `README.md` alone.**
   - No reviewer runs. The status and the terminal name `R1-2` and `src/cli.rs`.
8. **The author fixes `R1-2` in `src/cli.rs`.** TJ runs round 4 with no click: `R1-2` fixed, so `success`.
   - Had rounds 4, 5 and 6 failed too, TJ would hand over, and only a tick would start another.
   - The maintainer could also have ticked "File `R1-2`" after any round. TJ then files the item, marks `R1-2` filed and sets `success`, with no reviewer.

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

From the third failing round, the comment says what TJ waits for, gives each open finding a recommendation, and adds one box:

> **TJ review of `5c0ffee`**
>
> Round 3, failing 3 of 3. **Waiting for fixes, not for you.** TJ reviews the next push that changes `src/cli.rs` (R1-2). After 3 more failing rounds it needs your decision.
>
> | ID | Recommendation |
> | --- | --- |
> | R1-2 | Fix: return a usage error instead of unwrapping |
>
> - [ ] Allow another round
> - [ ] Waive R1-2
> - [ ] File R1-2

An earned round's comment opens with why it ran, and the sixth failing round's with why TJ stopped:

> Round 4, failing 4. TJ allowed this round itself: the push changed the file of every open blocker.

> Round 6, failing 6. **Handed over: waiting for your decision.** The 3 rounds TJ allowed itself failed too.

What each state looks like, and what you do:

| State | Merge box | Comment | What you do |
| --- | --- | --- | --- |
| A round failed, under the cap | `review` failing: open blockers | Findings, verdicts and boxes | Let the agent fix them, or tick |
| A round passed | `review` passing | Findings, verdicts, and boxes for any small finding still open | Merge, once the small findings are dealt with |
| 3rd failing round, or one without progress | `review` failing: waiting for fixes | Which files the next push must change, recommendations and boxes, with "Allow another round" | Nothing, unless you want to waive or file one |
| A push TJ can compare that leaves a blocker's file alone | `review` failing: names that blocker | No new comment | Nothing: the agent pushes the fix |
| Handed over, whatever is pushed | `review` failing: waiting for a decision | Recommendations and the same boxes | Tick, then run `tj review` again |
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
| Nothing new, on the same lane or a less capable one | Nothing: no reviewer runs, and TJ says it repeats the earlier result |
| Nothing new, or only the base branch merged in, on a more capable lane than any part of the change was reviewed on | The whole pull request again, as the next round |

- Both the built-in review and the review skill read the same range.
- Every round takes each subject's procedure from the whole pull request's paths, not from the range it reads. Its caller states its lane, as for the first round, rated for the whole pull request, because its verdicts judge findings from all of it.
- A more capable lane doesn't lift the [cap](#45-the-cap-and-the-handover), and a run that applies ticked boxes still runs no reviewer. TJ says the lane wasn't used.
- In a re-review TJ's brief tells the reviewer to read only that range, whatever the procedure it follows says.

### 4.2 What's tracked

| Finding | Tracked | Blocks |
| --- | --- | --- |
| A blocker anywhere in the pull request | Yes | Yes |
| A small finding on lines this round read | Yes. One the reviewer recommends filing is filed as if its box were ticked, right after the round's comment is posted, which TJ then updates to name the item, and so is an earlier one once a verdict recommends it (Tommy, 24 Dec 2026, [#627](https://github.com/tjentic/tjentic/issues/627)) | No |
| A small finding elsewhere in the pull request | No: shown, folded away. One the reviewer recommends filing, naming the part it affects, is tracked and filed where TJ can file, so it isn't lost | No |
| A small finding about code the pull request didn't change | No: filed as today, one item for each file and rule. If filing fails, it's tracked with a File box, and filed when someone ticks it | No |

- **Lines this round read** means the changed lines and three either side. A finding with no line counts if its file changed.
- **An earlier finding that comes back,** after being fixed, reopens under its old ID, with new evidence. A waived or filed one stays as it is: that is settled, by the maintainer or by TJ filing it, so the brief tells the reviewer not to report it again while its code is unchanged, even when a rebase makes a round read it again. Only one a later change made worse is reported, naming its ID, and it's tracked as a new finding. When that one is small and recommended for filing, TJ doesn't file it that round: it stays open for the maintainer, and is filed only if a later verdict recommends filing it again.

### 4.3 Verdicts

- Every round after the first gives exactly one verdict for each open tracked finding: fixed or not, with its evidence.
- A verdict that says not fixed carries a recommendation: fix, and how; waive, and why that's safe; or file. One that recommends nothing keeps the finding's earlier recommendation, so the round still finishes.
- A missing verdict means the review didn't finish: status `error`, and no record is posted. The last finished record still counts, so nothing pushed after it goes unreviewed.

### 4.4 The status

- `failure` while a blocker is open, otherwise `success`.
- A small finding still open doesn't fail the status, so an agent can merge with one. It stays on the comment with its boxes, unless TJ filed it.
- After a failing round, `tj review` tells the author to check the fixes alone before the next round, since most of #611's later blockers were in code added to fix the round before. Each kind of file gets the review skill the `[review]` table names for it, so a fix that breaks one of the repository's rules shows too, and the client's built-in review where the skill doesn't run it or none is named ([#743](https://github.com/tjentic/tjentic/issues/743)). TJ can't tell whether the author did ([#627](https://github.com/tjentic/tjentic/issues/627)).

### 4.5 The cap and the handover

| When | What happens |
| --- | --- |
| The 3rd failing round | From now on a round has to be earned |
| A round fixed none of the blockers it started with, and found a new one | The same, before the 3rd. The 6th failing round still hands over |
| Then a push changes the file of every open blocker | An earned round runs, with no tick |
| Then a push TJ can't compare: after a rebase, or a merge of the base with conflicts | The same: the reviewer reads the whole pull request |
| Then any other push: one that leaves a blocker's file alone, an empty commit, or only the base branch merged in | No reviewer. Status `failure`, naming the blockers it leaves |
| The 6th failing round | Hand over. Whatever is pushed, no reviewer |
| "Allow another round" ticked, before or at a handover | One round runs, whatever was pushed. If it fails, up to 3 more can be earned before the next handover |
| Ticks waive or file every open blocker after the cap | The review goes on, and the count of 3 more starts again |
| Some boxes ticked, others not | The next comment has fresh boxes for what's left, and a push is held against what's left |
| Waiting, a push or a retarget arrives, and boxes ticked during that run clear the last blocker | Status `failure`, since no reviewer read what changed. The next run reviews it |

- **Changing a file** means the author added, edited, renamed or deleted it since the last reviewed commit, found as [a round's range](#41-what-a-round-reads) is.
- **An earned round is an ordinary one.** It gives a verdict on every open finding, may raise new ones, and counts when it fails. One that ends in `error` doesn't count, as before the cap.
- **The cap** is 3, and so is the number of failing rounds after it. A repository can't set its own yet ([#491](https://github.com/tjentic/tjentic/issues/491)).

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
| An agent pushes empty commits, tiny edits or unrelated changes to get more rounds | Only a push that changes every open blocker's file, or one TJ can't compare with the last review, earns one, and only 3 can fail before a person decides. An empty amend with a force push can't be compared, so it earns one of those 3 rounds though it fixes nothing |
| An agent edits the right file and fixes nothing | It costs one of those 3 rounds. The reviewer's verdict keeps the blocker open |
| The right fix is in another file than the finding | TJ waits and names the finding, and the maintainer can allow the round. 3 of 219 fixed blockers were like this ([decisions](#6-decisions)) |
| An agent ticks, or edits TJ's record, with the maintainer's `gh` login | Accepted until `tj approve` and TJ's GitHub App, as for the status today ([#612](https://github.com/tjentic/tjentic/issues/612)). Earned rounds leave it less reason to |
| A wrong blocker can't be argued away | The maintainer can waive it on any failing comment |
| An older `tj` on another machine | It stops before the review when the record is in a later version than it reads, and asks to be updated. TJ updates itself before a review |

---

## 6. Decisions

Earned rounds answer Tommy's request of 24 Dec 2026 ([#663](https://github.com/tjentic/tjentic/issues/663)) that nobody be asked where there is only one sensible answer.

<details>
<summary>Why these choices, and what was given up</summary>

| Question | Chosen | Rejected, and why | Given up |
| --- | --- | --- | --- |
| Where the record lives | The end of TJ's comment | TJ's store: other machines can't see it, and a new baseline resets it. A file in the repository: the pull request would carry its own review state | Listing comments on each run |
| How what changed is found | The last reviewed commit, moved onto today's base, diffed with the head | A plain diff from that commit: includes `main` when merged in | A rebase reads the whole pull request again, as Tommy decided on 19 Dec 2026 ([requirements](requirements.md#7-open-questions)) |
| A missing verdict | The review doesn't finish | Treating it as open or fixed hides a reviewer that skipped the list | A rerun when the reviewer slips |
| When boxes appear | On every failing comment | Only at the handover: a blocker the author can't fix, such as one in code a later stage owns, would need two more pushes to reach a decision | A longer comment |
| Small findings in the change | Tracked, with verdicts and boxes, unless the reviewer recommends filing one: then TJ files it | Untracked: small things get merged around, which the maintainer rejected | Nothing: they still don't block ([the status](#44-the-status)) |
| "Outside this round" | By file and line, three lines either side | By file only: one changed line would let every small finding in the file through | Some findings near the change are tracked |
| A rerun with nothing new | Set the status again, run nothing | A fresh review of the same code is the treadmill this fixes | – |
| A rerun with nothing new on a more capable lane | Read the whole pull request once on that lane ([#982](https://github.com/tjentic/tjentic/issues/982)) | Repeating the earlier result: the lane stated would be dropped, and only a rebase would get the change read on it. A flag of its own: the lane already says it | One round for each more capable lane, at most five, within the cap. One that finds a new blocker isn't a round without progress, since nothing was pushed |
| What the record stores | `blocks`, `exposes`, `in_change` and a label to show | Severity and kind: one publisher's words, which TJ is dropping | – |
| An unfinished review | Posts no record | Re-posting the old record at the new head would skip unreviewed code | – |
| A conflicted merge of the base | Read the whole pull request | Reviewing the conflict-marker tree: the reviewer would see markers the author never wrote | One full round |
| A push after the cap | A change to every open blocker's file earns a round, up to 3 failing ones | Compared below | A trivial edit to the right file earns a round too, within the 3 |
| What counts as changing what a finding is about | Its file | The lines within three of it: 139 of the 219 fixed blockers, so 80 real fixes would wait for a click. Any one blocker's file: a round that must fail, as the blockers left alone stay open | Where every finding is in one file, any edit to it counts |
| A push after the cap that TJ can't compare, such as a rebase or a merge with conflicts | Earns a round | Waiting for a tick: [#630](https://github.com/tjentic/tjentic/pull/630) had its fix in such a merge | An empty rebase earns one too, within the 3 |

</details>

<details>
<summary>Which push earns a round after the cap: the options compared</summary>

TJ had stopped at the cap 22 times, on 11 pull requests, by 24 Dec 2026. Each option is replayed on those stops.

| Option | How an agent could get free rounds | Failing rounds before a person | A person is asked | Result |
| --- | --- | --- | --- | --- |
| Leave it: every stop waits for a tick | None, short of ticking the box itself ([#612](https://github.com/tjentic/tjentic/issues/612)) | 3 | 22 times. "Allow another round" was ticked on 16, and 6 still waited | Rejected: it asks where nothing is to decide |
| Raise the cap to 6, for any push | An empty commit or an unrelated change, up to 6 | 6 | 7 times | Rejected: it runs a reviewer on a push that fixes nothing, and after 6 asks before every round |
| Go on while there are fewer open blockers than ever | None for long, as the count has to fall | No fixed number | 19 times. [agent#75](https://github.com/tommystandards/agent/pull/75) went 3, 1, 2, so it would still wait | Rejected: a fix's own new finding looks like no progress |
| Go on while each round fixes something | Fix one finding a round and add another | No limit: [#611](https://github.com/tjentic/tjentic/pull/611) fixed some in each of rounds 4 to 11 | Not once in those rounds | Rejected: nothing stops a review that doesn't converge |
| After the cap, only check the open findings and look for no new ones | None that matter | 3, then a short run for each push | Rarely | Rejected: it merges fixes nobody reviewed. Rounds 4 to 10 of #611 found 32 new blockers |
| **A push that changes every open blocker's file, up to 3 more failing rounds** | An edit to each right file, or an empty amend with a force push, at most 3 times | 6 | 4 times: twice on #611, once on [#603](https://github.com/tjentic/tjentic/pull/603), and on [renovate-config#47](https://github.com/tjentic/renovate-config/pull/47), where two findings were waived | Chosen |

- **The file test matched what happened.** 21 of the 22 stops had a later push, and 19 of those changed every open blocker's file. The other two left alone a finding that then stayed open (#611, `R7-1`) and the two that were waived.
- **Over 70 pushes between rounds,** 216 of the 219 blockers a later round found fixed were in a file the push changed. So were 28 of the 32 that stayed open: the test shows only that a fix was tried, and the verdict and the limit do the rest.
- **What 3 more rounds cost:** a round took a median of 10 minutes, and 56 at most, over 36 rounds on seven of those pull requests.

</details>

---

## 7. Tests

| Case | Passes when | Done when |
| --- | --- | --- |
| A push that only fixes the findings | Each is marked fixed by ID; a small finding outside the change isn't tracked; `success` | 1 |
| A blocker not fixed | Still `failure`. A missing verdict: the review doesn't finish, and no record is posted | 2 |
| A rebase | The whole pull request is read, and every open finding still gets a verdict | 3 |
| A retarget | The whole pull request is read, though the last reviewed commit is still an ancestor | 3 |
| A conflicted merge of `main` | The whole pull request is read; no error | 3 |
| Fixed after the cap | After 3 failing rounds, a push that changes every open blocker's file is reviewed with no tick, and the comment says TJ allowed it. So is a rebase | 7 |
| Not fixed after the cap | An empty commit, a merge of `main` and a push that leaves one blocker's file alone each wait with no reviewer; the status names that blocker, and the comment says TJ waits for fixes | 7 |
| Never settles | Every round fixes its blockers and finds another: rounds 4 to 6 run with no tick, then a push that changes every file waits, and the comment asks for a decision with recommendations and boxes | 4 |
| After a decision | At the handover, "Allow another round" runs one, and 3 more can then be earned. Waiving every blocker starts the count again | 4, 5 |
| No progress | Round 2 fixes nothing and adds a blocker: the next round has to be earned. Not when it started with no blocker open | 7 |
| Ticks, nothing pushed | Waive all: `success`, no reviewer. "Allow another round" then a push that leaves a blocker's file alone: a review runs | 5 |
| Ticks before the cap | Waiving round 1's only blocker, with nothing pushed: `success`, no reviewer | 5 |
| Partial waive, then a push | Fresh boxes for the rest; a push that changes the files of the rest is reviewed, any other waits | 5, 7 |
| An exposing finding | No "File" box, and a "File" tick forged for it is ignored | Constraint |
| Filing fails | The finding stays open, the comment says why, and nothing else changes | 5 |
| A more capable lane, nothing pushed | The whole pull request is read once on it, as the next round. The same lane again, or a less capable one, runs no reviewer and says so | – |
| Only `main` merged in | The record moves to the new commit, no reviewer, no round counted | 1 |
| An unfinished review, then a push | The next review covers everything since the last finished one | 2 |
| Forged ticks | Reviewer output holding a ticked box and the markers adds no tick; a record from a read-only author is ignored; a tick on an older comment is ignored | 6 |
| Odd text in the record | A summary holding `-->` and `--` round-trips and keeps the comment's blocks intact | – |

- **Unit tests** for the record's rules: transitions, verdict merging, the cap, the next step.
- **Integration tests** in `tests/it/review.rs`, whose fake `gh` gains comment pages, permissions and edited bodies, with real Git for the ranges.
- **Once for real:** two rounds and a handover on a real pull request, before this is called done.

---

## 8. Running it

- **Prerequisites:** none new. The record needs no setting and no store change.
- **Rollout:** the next release of `tj` reviews this way. A pull request already in progress has no record, so its next round is treated as round 1 and reads the whole pull request.
- **Earned rounds** need no new field in the record. A `tj` from before them waits for a tick after the 3rd failing round, as today.
- **Rollback:** revert the pull request. A `tj` from before the lane was recorded stops on a version 3 record, so keep reading version 3, or delete TJ's comments that hold one, which starts those pull requests again at round 1.

---

## 9. Delivery

One pull request from `main`, [#374](https://github.com/tjentic/tjentic/pull/374), holds this page, the code, its tests and `docs/workflows/README.md`. Earned rounds are one more, which adds their code, tests and docs to this change of the page ([#663](https://github.com/tjentic/tjentic/issues/663)).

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
  "version": 3, "pull": 374, "round": 2,
  "head": "e41d07c…", "base": "main", "merge_base": "a1b2c3d…", "lane": "L4",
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
- `lane` is the least capable lane any part of the change was reviewed on: a round that reads the whole pull request sets it, and one that reads only what changed can only lower it. A review by a stand-in for the lane's own model counts as one lane lower, so stating the lane again runs its own model. A record from before version 3 has none, and any lane counts as more capable.
- `origin` is the ID of the comment holding this chain's first record, so a ticked finding's item marker is unique to this record. The marker also holds the finding's place and summary, so an ID that a round reuses for another finding, after TJ falls back to an earlier record of the chain, never links the first finding's item.
- `base` is the base branch's name. A different one at the next run means a retarget, so the whole pull request is read.
- `failing` counts failing rounds and never resets. `limit` starts at `cap`. "Allow another round" sets it to the failing count at the tick plus one, and ticks that clear the last blocker while `handover` is set raise it to the failing count.
- `handover` says the pull request waits after a round. It waits for fixes while `failing` is under `limit` plus `cap`, and for a person from there on. So TJ reads which it is from the record, and needs no field for it.
- `in_change` says the finding is about code the pull request changed. Only those are tracked.
- `label` is shown, never read, so the record holds no publisher's words.
- Every `-` in its strings is written as the JSON escape `\u002d`, so nothing in it can end the hidden block.
- The record is never cut. Settled findings leave it first when it gets large. If the open ones alone pass GitHub's limit, the review ends in `error` and posts nothing. That takes about 40 or more open findings of ordinary length. Stopping after 6 failing rounds makes that rare, the findings still reach the terminal, and cutting what the record stores would lose the wording that the handover's recommendations and a filed item quote. Cutting each stored string, as the table cells are cut, is the fix if it happens in practice.
- Only comments by users with write access are read. A record that doesn't parse is skipped, `skipped` counts it, and the one before counts.

The boxes sit between `<!-- tj-review-decisions -->` and `<!-- /tj-review-decisions -->`, and only the newest comment's final block is read. A comment continued in more puts the record and its boxes in its last part, the newest, so the parts before it hold neither.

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
    Open --> Filed: the maintainer ticks file, or it is small and the reviewer recommends filing, and filing succeeds
```

</details>

<details>
<summary>10.4 Rust design checklist</summary>

| Decision | Answer |
| --- | --- |
| Crates | The existing `tj` package at the repository root. No new dependency |
| Modules | `domain::review::record`: the record and its rules, pure. `github::pull::record`: the record's JSON and the comment's blocks. Listing comments and permissions joins the existing `Forge` adapter. `worktree::Detached::since`: the range. `Hunks`, the range's line spans, lives in `domain::review::record`, since the domain reads it and may not name an adapter. `headless`: verdicts and recommendations. `cli::review`: lock, record, next step |
| Visibility | Domain types `pub` within the crate's domain; wire types private to their adapter module |
| Names | `Record`: the domain's word for what TJ remembers between rounds. `Tracked`: a finding with an ID, where `Finding` stays one round's output. `FindingId`: the ID a finding gets once tracked. `Standing` (`Open`, `Fixed`, `Waived`, `Filed`), `Verdict`, `Recommendation`, `Decisions`, `Next` (`Wait`, `Again`, `Reread`, `Recount`, `Proceed`), `Awaited` (`Fixes`, `Decision`: what a pull request that waits is waiting for), `Cap`, `Hunks` |
| Wiring | Every run fetches first, which is cheap, then ticks are applied. When the head moved, `worktree::Detached::since` finds what changed before `Record::next` picks the step from that, the head, the base branch and the merge base. `Wait` and `Again` go to `service::restate`: no reviewer, and no comment. `Reread` drops the range and goes to `service::review`. `Proceed` with an empty range goes to `service::conclude` as a carry, anything else to `service::review`. Just before posting, the read comment's boxes are read again, and ticks made during the review are applied |
| Values | `FindingId::parse` (`R<round>-<n>`, both at least 1), `Cap::new` (at least 1; 3 until the setting arrives), `Hunks::covers(file, line)` |
| Entities and aggregate | `Record`, keyed by the pull request, is the aggregate. `Tracked` is its entity and changes only through `Record`'s methods. `Record::restore` checks a record read from GitHub: the same pull request, unique IDs, round at least 1, `failing` at most the round |
| Behaviour | `Record::apply` (ticks), `Record::next`, `Record::merge` (a round's answer), `Record::carry`, `Record::handover`. For earned rounds: `Record::next` takes the `Since`, if TJ could find one; `Record::awaited` says which wait it is; `Record::untouched` lists the open blockers whose file a `Since` leaves alone, through `Hunks::touches`; `Progress` keeps whether the round was earned, which `Record::merge` reads from `handover`; `Record::apply` raises `limit` |
| Events | None: the record is state passed from comment to comment |
| State | `Standing`, as the diagram in [the reviewer's answer](#10-for-the-builder). Any other move is a `TransitionError` |
| Ports | `Forge` gains `record`, read again just before posting to catch a newer record or late ticks, and `draft`, which renders a comment for the terminal when it can't be posted. `Passes::judge` and `Passes::native` take the range and the tracked findings. `Backlog` gains `follow_up`, filing one ticked finding as its own item, with a marker from the pull request, the record's `origin` and the finding's ID, place and summary. A small finding filed without a tick goes the same way, through `Ledger::file_waiting`, once `Forge::finish` has posted the comment that holds it; `Forge::amend` then updates that comment. The status stays as set, saying how many are to file, since another review may have set the head's since |
| Wire types | The record's JSON in `github::pull::record`, the verdicts in `headless`, each `deny_unknown_fields` and converted with `TryFrom`. No domain type derives serde |
| Errors | `FindingIdError` and `CapError`: invalid values, refused on parse. `RestoreError`: a record that fails `restore`, so it's skipped. `TransitionError`: a move the state diagram forbids, ending the round in `error`. `RoundError`: a verdict missing or extra, ending the round in `error` with no record. A held lock, a failed permission lookup or a newer record version refuses before `pending`; anything later ends in `error`. A failed filing leaves the finding open and is reported, not an error |
| Crates compared | The record uses `serde_json`, already a dependency. For the hunks: `unidiff` 0.4.1 (released 18 Jul 2026, 11 dependents) and `patch` 0.7.0 (last released 28 Dec 2022, 18 dependents) each parse whole diffs, read on crates.io 5 Dec 2026. TJ reads only the `@@` headers of one path at a time, so a line parser of about 30 lines is enough, and `patch` is unmaintained |
| Tests | Unit tests beside the record's module; integration tests in `tests/it/review.rs`, as [the tests](#7-tests) say |
| Storage, panics, toolchain | Unchanged. The lock is a file in TJ's state, beside the filing lock |

</details>

---

## 11. Open questions

- [ ] Does GitHub's API return a ticked box in the comment's body? (owner: the builder, in the first real run)
- [ ] Does `/code-review` read a range given as a tree and a head? (owner: the builder, in the first real run)
- [ ] Do reviewers' verdicts hold over real reviews? (owner: the builder, over the first week's pull requests)

The [requirements](requirements.md#7-open-questions) hold Tommy's two, which he decided on 19 Dec 2026 as they recommend: the cap counts only failing rounds, and after a rebase the round reads the whole pull request.

---

## 12. Status

Proposed 16 Dec 2026; the status at the top says where each part stands. The numbers for earned rounds come from the records in TJ's comments on the 70 pull requests it had reviewed that were updated from 19 to 24 Dec 2026, replayed with Git. Not verified: that later reviews behave like those, and the questions above. Verified with Git 2.56.1: after a pull request merged `main` and changed one line, the diff from `git merge-tree` held only that line. The code was read on 16 Dec 2026, and what earned rounds change on 24 Dec 2026.
