# The item list keeps itself short

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Brief: three new behaviours, with real choices left. `git revert` undoes the code, and a closed item can be reopened |
| Work item | [#1078](https://github.com/tjentic/tjentic/issues/1078) |
| Changes | What happens to a small finding, in [re-reviews](re-reviews/requirements.md#2-goals) goal 4 and the [review gate](review-gate/design.md#3-decisions) D17 and D18. What blocks a merge stays the same |
| Code read | `main` at `3f483e87`, 2 Jan 2027 |

### In 30 seconds

- A small review finding no longer becomes an item at once. It waits with its pull request, and each review round checks it again.
- After the merge, those still open go on one list for their part of the code, so one pull request can clear many.
- Before TJ files any item, a cheap model reads the titles of all open ones. A repeat isn't filed until its filer says how it differs.
- After each merge, TJ closes the items it can prove are finished. Nobody has to ask for a clean-up.

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    agent(["An agent"]):::outside
    subgraph boundary["TJ"]
        repeats["Repeat check"]:::inside
        after["Check after a merge"]:::inside
    end
    items[("The item list")]:::outside
    pull[("The pull request's<br>review comment")]:::outside

    agent -->|"1 asks to<br>file an item"| repeats
    repeats -->|"2 files the item<br>if it repeats none"| items
    pull -->|"3 gives the<br>small findings<br>nobody fixed"| after
    after -->|"4 adds them to one<br>list, and closes<br>finished items"| items

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | An agent asks TJ to file an item |
| 2 | A cheap model reads every open title. TJ files the item, or names up to three items it repeats and files nothing until the agent says how it differs |
| 3 | Small findings wait in the pull request's own review comment, and each review round checks them again. After the merge, TJ takes those still open |
| 4 | TJ adds the findings to the one list for their part of the code, and closes each item it can prove the merge finished |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "TJ"
inside.repeats = { name = "Repeat check" }
inside.after = { name = "Check after a merge" }
outside.agent = { name = "An agent", kind = "person" }
outside.pull = { name = "The pull request's review comment", kind = "store" }
outside.items = { name = "The item list", kind = "store" }
moves = [
    { source = "agent", target = "repeats", what = "asks to file an item", detail = "An agent asks TJ to file an item" },
    { source = "repeats", target = "items", what = "files the item if it repeats none", detail = "A cheap model reads every open title. TJ files the item, or names up to three items it repeats and files nothing until the agent says how it differs" },
    { source = "pull", target = "after", what = "gives the small findings nobody fixed", detail = "Small findings wait in the pull request's own review comment, and each review round checks them again. After the merge, TJ takes those still open" },
    { source = "after", target = "items", what = "adds them to one list, and closes finished items", detail = "TJ adds the findings to the one list for their part of the code, and closes each item it can prove the merge finished" },
]
```

</details>

## Requirements

**Problem.** On 2 January 2027 this repository had 331 open items.

| How the list fills | Seen that day |
| --- | --- |
| `tj review` files each small finding as an item of its own | 107 open, from 54 pull requests |
| It files them before the merge, and nothing looks again when the same pull request then fixes them | 101 of the 103 timed were filed before the merge. At least 6 were fixed there and stayed open |
| The repeat check compares the words of titles, and skips what a review files | 11 repeats. #1068 shares almost no words with #542, which it overlaps |
| Work merges and its item stays open | 17 finished items, 3 of them closed by hand that day |

- **Who it's for.** The person who reads the list to decide what comes next, and agents that pick work from it.
- **Goals.** The list holds only work somebody still has to do, each once. Nobody has to ask for a clean-up.
- **Non-goals.** Deciding that wanted work is no longer wanted: that stays the owner's. Ranking work ([#602](https://github.com/tjentic/tjentic/issues/602)). Clearing the 107 findings already filed: pull requests that fix them in batches do that.
- **Constraints.** It works for Claude and Codex, in a terminal and in an app, on GitHub Issues and Azure Boards. Nothing here fails or delays a review.

**Done when**

1. A small finding raised in round 1 and fixed in round 2 never becomes an item.
2. Two merged pull requests that leave five small findings in one part leave one open item, which holds all five.
3. Filing #1068 again names #542 and files nothing. Saying how it differs files it.
4. After a merge that meets every line of an item's "done when", the item is closed, with a comment that names the pull request and the code for each line.
5. An item with one line unmet, or unproven, stays open and gets no comment.
6. An item whose subject the merge deleted stays open and is named to the owner, once.
7. With no model to be had, filing falls back to today's check, and nothing is closed.

## Design

What an agent sees when it files a repeat:

```text
tj: nothing was filed: this looks like work the tracker already has:
  #542 An open PR no session owns stalls silently (open)
  The same work: add what is new to #542.
  Other work: file it again with --differs '#542=how it differs'.
```

What a list and a closing comment look like, with made-up numbers:

```text
Small review findings: sessions                                     #2101
  From #2095: src/session/startup.rs:88  A launch that fails twice ...
  From #2098: src/sqlite/sessions.rs:310  A record with no folder ...

Finished by #2099.
  "An archived thread reads closed outside T3 Code": src/app/t3code/presence.rs:43
```

```toml
# .tjentic/config.toml
[items]
# What TJ does with an item a merge finished: "close", "report", or "off", the default.
finished = "close"
```

```text
src/domain/item/upkeep.rs       # new: what a merge leaves and finishes, and the proof a close needs
src/domain/item/ports.rs        # changed: Tracker comments on and closes an item; Reader, the cheap model
src/upkeep.rs                   # new: the check after a merge
src/upkeep/reader.rs            # new: Reader, through the client that runs the review or files the item
src/gates/items/duplicates.rs   # changed: asks Reader, then today's word check when it can't
src/github/pull/filing.rs       # changed: adds leftovers to a part's list; files one only when ticked
src/domain/review/record.rs     # changed: an open small finding waits for the merge, wherever it lies
src/cli/review.rs               # changed: runs the check beside the review
src/{github/issues,azure}.rs    # changed: comment and close
docs/{items,workflows}/README.md, designs/re-reviews/, designs/review-gate/   # changed: the new path
tests/it/{items,review,upkeep}.rs                                             # the cases below
```

```rust
/// A cheap model that reads items and never writes.
pub trait Reader {
    /// The open items `new` repeats, closest first, three at most.
    fn repeats(&self, new: &Item, open: &[Listed]) -> Result<Vec<Reference>, AskError>;
    /// What `merge` did to each of `items`, read in a checkout of the merge commit.
    fn settled(&self, merge: &Merge, items: &[Saved]) -> Result<Vec<Claim>, AskError>;
}

/// An item every line of whose "done when" has code that meets it.
pub struct Finished { item: Reference, proof: Vec<Proof> }

impl Finished {
    /// Refuses a claim that leaves a line out, or names a file or line the merge commit lacks.
    pub fn prove(claim: Claim, item: &Saved, merged: &impl Tree) -> Result<Self, Unproven>;
}
```

- **When it runs.** Each `tj review` looks at pull requests that ended since the last look, while its own reviewer works. So it needs no clock, no person and no watcher, and adds no wait. TJ's merge step will call it too, once there is one.
- **Once for each pull request.** TJ marks the pull request's own review comment when it is done, so a second computer finds nothing left to do.
- **A pull request closed without merging** leaves only the findings that were there before it.
- **Which list.** The open one for that part, unless a session owns it, an open pull request names it or it holds 15 findings. Then TJ starts a new one. It has the priority of its worst finding.
- **How findings are added.** As one comment for each pull request, so two computers can't overwrite each other.
- **Which items are rechecked.** Those the pull request names, and those that name a file it changed. One that an open session owns is left to that session.
- **A subject that is gone.** TJ comments once on the item, and the [daily list](https://github.com/tjentic/tjentic/issues/1068) shows it to the owner once that exists.
- **Lanes.** L6 looks for repeats and L5 for finished items, so no agent picks a model.

### Measured on today's list, 2 Jan 2027

| Test | Result |
| --- | --- |
| 13 items known to repeat an earlier one, L6 reading all titles | Named the earlier item for all 13 |
| 13 items with no known repeat, the same way | Named nothing for all 13 |
| The 14 known pairs by shared words in title and problem | 12 in the closest five, but #542 came 30th for #1068 |
| The 47 items [#790](https://github.com/tjentic/tjentic/pull/790) names or whose files it changed, L5 reading the code | Found 3 of the 5 finished ones, and called none finished wrongly |
| 17 finished or dropped items whose pull request is known | The pull request names 13 of them or changed a file they name |

### Decisions

All open, with what I recommend.

| # | Decision | Recommended | Instead, and why not |
| --- | --- | --- | --- |
| 1 | Where do small findings go? | One list for each part, after the merge. Today's 107 would be about 12 | One item for each pull request: still 54. Only in the pull request: nobody fixes them, against the decision of 24 Dec 2026 to file them |
| 2 | May TJ close an item by itself? | Yes, with proof for every line, and anyone can reopen it | Report it to an agent or to you: somebody has to act, which is what fails today |
| 3 | Who looks for repeats? | A cheap model, about 10,000 tokens for each item filed | The five closest by words, shown to the filer: free, but misses the case that started this |

### Risks

- **TJ closes an item that isn't finished.** Each line needs code that exists in the merge, and the comment shows it. In the test it made no such mistake, but that was one pull request.
- **It misses finished items.** It found 3 of 5, and never looks at an item no merge touches. Those stay open, as today.
- **It costs usage.** About 80 merges and 70 filed items a week here. At a limit TJ skips the recheck, and the next review does it.
- **An agent files with `gh`.** TJ doesn't see it. Of the 142 items filed since 26 December and still open, one was.
- **A list hides a finding that matters.** Only `MEDIUM` and `LOW` ones go there. Anything worse blocks the merge, as now.

### Tests

- Cases 1 to 7 through the built `tj`, against the GitHub and Azure stand-ins, with a stand-in model that answers as recorded.
- The 26 items above are kept as a case run by hand against the real model, since its answers vary.

### Rust checklist

- **Modules, types, ports:** as shown. `Merge`, `Claim` and `Proof` hold plain values. `Tree` says whether a file has a line.
- **Errors:** `AskError` and `Unproven` are new, one for each operation. Neither reaches the review's result.
- **Wire types:** the model's answer is decoded in `upkeep/reader.rs`, and unknown fields are refused.
- **Unchanged:** one crate, TJ's store, dependencies and toolchain.

Not verified: the time one repeat check takes, and the recheck on any pull request but #790.
