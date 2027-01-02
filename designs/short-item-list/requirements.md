# Requirements: the item list keeps itself short

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Full ([why](#6-blast-radius-and-level)) |
| Item | [#1078](https://github.com/tjentic/tjentic/issues/1078) |
| Design | [design.md](design.md) |
| Diagram | None here: the [design's](design.md#1-how-it-works) shows the parts and what moves between them |

### In 30 seconds

- A small review finding stops becoming an item of its own. It waits for the merge. If TJ would file it today and it is still open, it joins one list for its part of the code.
- TJ stops a repeat before it is filed, even when the words differ.
- TJ closes an item once it can prove that a merge finished it.

---

## 1. The problem

On 2 January 2027 this repository had 331 open items. They were all read and sorted by hand, for the second time since 25 December.

| How the list fills | Seen that day |
| --- | --- |
| `tj review` files each small finding as an item of its own | 107 open, from 54 pull requests |
| It files them before the merge, and nothing looks again when the same pull request then fixes them | 101 of the 103 timed were filed before the merge. At least 6 were fixed there and stayed open |
| The repeat check compares the words of titles, and skips what a review files | 11 repeats. #1068 shares almost no words with #542, which it overlaps |
| Work merges and its item stays open | 17 finished items, 3 of them closed by hand that day |

**Who it's for:** the person who reads the list to decide what comes next, and agents that pick work from it.

---

## 2. Goals

1. **One list for small findings.** The ones TJ files today, if still open after the merge, sit together by part of the code. One pull request can clear many.
2. **Nothing filed twice** without its filer saying how it differs.
3. **Finished work leaves the list by itself.** Nobody has to ask for a clean-up.

---

## 3. Non-goals

- What blocks a merge, which the [review gate](../review-gate/requirements.md) decides.
- Finding work nobody wants any more. That was 3 of the 331, and choosing it is the owner's. The [daily list](https://github.com/tjentic/tjentic/issues/1068) is the place to ask.
- Ranking work ([#602](https://github.com/tjentic/tjentic/issues/602)).
- The 107 findings already filed. Pull requests that fix them in batches clear those.

---

## 4. Constraints

- It works for Claude and Codex, in a terminal and in an app, on GitHub Issues and Azure Boards.
- Nothing here fails a review or holds back its result.
- A repository that turns nothing on keeps its items open, as today.

---

## 5. Done when

1. A small finding raised in round 1 and fixed in round 2 never becomes an item.
2. Two merged pull requests that leave five small findings in one part leave one open item, which holds each of the five once, also when two reviews run at the same time on one computer.
3. Filing #1068 again names #542 and files nothing. Saying how it differs files it.
4. Filing an item that closed in the last 14 days again names the closed one.
5. After a merge, an item whose every "done when" line TJ can prove on the default branch is closed, with a comment that names the pull request and the code for each line.
6. An item with a line that is unmet or unproven, or with no "done when", stays open with no comment.
7. A merge that was undone, or that went into another branch, closes nothing.
8. A pull request that fixes part of a list leaves the other findings on an open list.
9. With no model to be had, filing falls back to today's check, and nothing is closed.

---

## 6. Blast radius and level

**Full.** TJ would close items by itself, which changes what it may do (control), and `git revert` doesn't reopen one or take back a comment (reversibility). It is large: three new behaviours.

It replaces parts of two accepted designs, so accepting this page accepts that too:

| Accepted today | Here |
| --- | --- |
| TJ files a small finding at once: [re-reviews](../re-reviews/requirements.md#2-goals) goal 4, and the [review gate](../review-gate/requirements.md)'s requirement 4 | It files the same findings, after the merge |
| One item for each pull request, file and rule: the review gate's [D17 and D18](../review-gate/design.md#3-decisions) | One list for each part |
| A round gives a verdict on every open finding: re-reviews goal 2 | On every blocking one. A small one without a verdict stays open |

---

## 7. Open questions

None about what it does. The design asks [three about how](design.md#12-decisions).
