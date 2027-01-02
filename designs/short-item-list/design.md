# The item list keeps itself short

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Full, as the [requirements](requirements.md#6-blast-radius-and-level) say |
| Requirements | [requirements.md](requirements.md) |
| Item | [#1078](https://github.com/tjentic/tjentic/issues/1078) |
| Code read | `main` at `3f483e87`, 2 Jan 2027 |

### In 30 seconds

- A small finding waits in its pull request's review comment, and each round checks it again.
- After the merge, TJ adds those it would file today, if still open, to one list for their part of the code.
- Before TJ files an item, a cheap model reads the titles of the others. TJ names a repeat and files nothing until the filer says how it differs.
- After each merge, a model looks for items the merge finished. TJ checks its proof against the code, then closes them. A repository turns this on.

---

## 1. How it works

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
| 2 | A cheap model reads the titles. TJ files the item, or names up to three items it repeats and files nothing until the agent says how it differs |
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
    { source = "repeats", target = "items", what = "files the item if it repeats none", detail = "A cheap model reads the titles. TJ files the item, or names up to three items it repeats and files nothing until the agent says how it differs" },
    { source = "pull", target = "after", what = "gives the small findings nobody fixed", detail = "Small findings wait in the pull request's own review comment, and each review round checks them again. After the merge, TJ takes those still open" },
    { source = "after", target = "items", what = "adds them to one list, and closes finished items", detail = "TJ adds the findings to the one list for their part of the code, and closes each item it can prove the merge finished" },
]
```

</details>

### 1.1 Key code

```toml
# .tjentic/config.toml
[upkeep]
# Whether TJ closes an item a merge finished: "close", or "off", the default. Read from `main`.
finished = "close"
```

```text
src/domain/item/upkeep.rs       # new: a part's list, and the proof a close needs
src/domain/item/ports.rs        # changed: Tracker closes an item, and reads and adds its comments; Reader, the cheap model
src/upkeep.rs                   # new: the check after a merge
src/upkeep/reader.rs            # new: Reader, run with a review pass's confinement
src/gates/items/duplicates.rs   # changed: asks Reader, then today's word check when it can't
src/github/pull/filing.rs       # changed: adds leftovers to a part's list; files an item only for a ticked box
src/domain/review/record.rs     # changed: a finding to file waits for the merge, wherever it lies
src/cli/review.rs               # changed: runs the check beside the reviewer
src/{github/issues,azure}.rs    # changed: comments and close
```

```rust
/// A cheap model that reads and never writes.
pub trait Reader {
    /// Which of `others` the `new` item or finding repeats, closest first, three at most.
    fn repeats(&self, new: &Work, others: &[Listed]) -> Result<Vec<Reference>, AskError>;
    /// Which of `items` are finished since `merge`, read in a checkout of the default branch.
    fn finished(&self, merge: &Merge, items: &[Saved]) -> Result<Vec<Claim>, AskError>;
}

/// Code that meets one line of an item's "done when", or fixes one finding of a list.
pub struct Proof { line: String, place: Location, code: String }

/// An item every line of whose "done when" is proved.
pub struct Finished { item: Reference, proof: Vec<Proof> }

impl Finished {
    /// Refuses an item with no lines, a claim that leaves one out, and code that isn't at its
    /// place in `main`.
    pub fn prove(claim: Claim, item: &Saved, main: &impl Tree) -> Result<Self, Unproven>;
}
```

### 1.2 Decisions

All open, with what I recommend.

| # | Decision | Recommended | Instead, and why not | What it affects |
| --- | --- | --- | --- | --- |
| 1 | Where do small findings go? | One list for each part, after the merge. Today's 107 would be about 12 | One item for each pull request: still 54. Only in the pull request: nobody fixes them, against the decision of 24 Dec 2026 to file them | What you see in the list |
| 2 | May TJ close an item by itself? | Yes, where a repository turns it on, with proof for every line. This one turns it on. It also closes an item that a session still works on. It reads up to 50 items for each merge, about 25,000 tokens and the code it opens | Tell an agent or you: somebody has to act, which is what fails today | What TJ may do, and usage. A revert doesn't reopen items |
| 3 | Who looks for repeats? | A cheap model, about 10,000 tokens for each item filed | The five closest by words, shown to the filer: free, but misses the case that started this | Usage |

---

## 2. Worked example

The numbers from #2095 on are made up.

1. **A review of #2095 finds two small faults in `sessions`** and recommends filing both.
   - Its comment says "goes on the sessions list after the merge" beside each. No item is filed.
2. **The author fixes one.** The next round marks it fixed, and #2095 merges.
3. **Somebody runs `tj review` on #2098.** While its reviewer works, TJ sees that #2095 merged. It adds one comment to the list:

   ```text
   Small review findings: sessions                                   #2101
     From #2095: src/session/startup.rs:88  A launch that fails twice ...
   ```

4. **TJ then asks which items are finished,** of those #2095 names and those that name a file it changed. It closes one:

   ```text
   Finished by #2095.
     "An archived thread reads closed outside T3 Code"
       src/app/t3code/presence.rs:43  <the code on that line>
   ```

5. **An agent asks to file what #542 already covers:**

   ```text
   tj: nothing was filed: this looks like work the tracker already has:
     #542 An open PR no session owns stalls silently (open)
     The same work: add what is new to #542.
     Other work: file it again with --differs '#542=how it differs'.
   ```

---

## 3. The boundary

| Inside | Outside |
| --- | --- |
| When a finding is filed and where, the repeat check, closing finished items | What blocks a merge, how a reviewer rates and recommends, who owns an item |

---

## 4. Small findings

- **Which.** The ones TJ files today: each outside the change, and each in it that the reviewer recommends filing. The rest stay in the pull request.
- **Waiting.** They stay open in the record. A round that gives no verdict on one leaves it open and still finishes. A blocking finding still needs its verdict.
- **A full record.** When open findings would outgrow the comment, TJ puts the oldest small ones on their list at once, so the review never fails for it.
- **Which list.** The oldest open one that holds TJ's marker for that part, unless a session owns it, an open pull request names it or it holds 15 findings. Then TJ starts a new one. A list's priority rises with its worst finding.
- **Adding.** One comment for each pull request, so computers can't overwrite each other. Each finding has its own marker, from the pull request and the finding's ID. TJ first looks for it on that part's open lists and those closed in the last 14 days, under the lock that filing takes today.
- **Markers.** Only those written by somebody with write access count, as for a tick, so a stranger can't hide a finding.
- **Seen before.** The repeat check compares each finding with those on the part's lists. A repeat is noted beside the first one, not added again.
- **Clearing.** After a merge that names a list, TJ checks each finding on it as it checks a "done when" line. It closes the list when all are proved. If the pull request closed the list, TJ moves the unproved ones to a new one.
- **Which pull requests.** Those that ended in the last 90 days, whatever branch they went into. This step needs no model but the repeat check.
- **A pull request closed without merging** leaves only the findings outside its change.
- **A ticked box** still files that finding as an item of its own, at once.

---

## 5. Repeats

- The model gets the new item's title and problem, and the title of each item that is open or closed in the last 14 days.
- The `[gates.items.duplicates]` setting decides what a repeat does, as today.
- It runs on lane L6. When it has no answer in 60 seconds, or no model is to be had, TJ compares words as it does now.

**Measured on 2 Jan 2027:**

| Test | Result |
| --- | --- |
| 13 items known to repeat an earlier one, L6 reading all titles | Named the earlier item for all 13 |
| 13 items with no known repeat, the same way | Named nothing for all 13 |
| The 14 known pairs by shared words in title and problem | 12 in the closest five, but #542 came 30th for #1068 |

---

## 6. Finished items

- **When.** `tj review` runs the check beside its reviewer. It needs no clock, person or watcher. When the reviewer ends, the check stops, so nobody waits for it. A run without a reviewer starts no check.
- **Which pull requests.** Those merged in the last 14 days and not yet checked, oldest first. This includes those without a TJ review, such as Renovate's.
- **How it remembers.** It reads 10 items at a time. After each ten, a `tj/after-merge` status on the merge commit says how far it got, so any computer goes on from there. One that failed goes to the back.
- **Which items.** Those the pull request names, then those that name a file it changed, 50 at most. Only items opened by somebody with write access are read, so a stranger's text can't steer the model.
- **The proof.** The model quotes the code for each line of "done when". TJ checks that the code is at that place on the default branch as it is now, so work that was undone, or went into another branch, proves nothing. One line without proof, or no lines at all, and TJ does nothing.
- **An item a session owns** is closed the same way. TJ tells the session if it is on this computer.
- **Lane.** L5, in a read-only checkout.

**Measured on 2 Jan 2027:**

| Test | Result |
| --- | --- |
| The 47 items [#790](https://github.com/tjentic/tjentic/pull/790) names or whose files it changed, L5 reading the code | Found 3 of the 5 finished ones, and called none finished wrongly |
| 17 finished or dropped items whose pull request is known | The pull request names 13 of them or changed a file they name |

---

## 7. What could go wrong

| Risk | What is done |
| --- | --- |
| TJ closes an item that isn't finished | Every line needs code that TJ finds on the default branch, and the comment shows it. TJ can't judge whether that code meets the line: the model does. Anyone can reopen the item, and TJ never closes it again |
| Two computers check at once | Markers keep a finding from being added twice, and closing twice changes nothing. In the seconds before a marker shows, both can add one comment or start a list. Later findings go to the oldest list |
| The check stops halfway | The next run goes on from the last ten items |
| It misses finished items | It found 3 of 5, and never looks at an item no merge touches. Those stay open, as today |
| The owner's session is on another computer | TJ can't tell it. It sees the comment when it next reads the item |
| It costs usage | About 80 merges and 70 filed items a week here. At a limit TJ skips the check, and a later review does it |
| Text in an item or pull request steers the model | It can only read, its answer is a fixed shape, and only people with write access wrote what it reads. The worst case is a wrong close of the ten items it reads together |
| An agent files with `gh` | TJ doesn't see it. Of the 142 items filed since 26 December and still open, one was |
| A list hides a finding that matters | Only `MEDIUM` and `LOW` ones go there. Anything worse blocks the merge, as now |

---

## 8. Tests

Through the built `tj`, against the GitHub and Azure stand-ins, with a stand-in model that answers as recorded.

| Done when | Case |
| --- | --- |
| 1 | Two rounds, the second fixes the finding: no create request is sent |
| 2 | Two merged pull requests, then two reviews at once: one list, five findings. A third that reports one of them again adds none |
| 3, 4 | The model names an open and a closed item: refused, then filed with `--differs` |
| 5, 6 | A claim with proof for each line closes. One with a line missing, with code that isn't there, or for an item with no "done when", sends nothing |
| 7 | A merge that was reverted, and one into a feature branch, send no close |
| 8 | A pull request fixes two of three findings and closes the list: the third is on a new one |
| 9 | No model: the word check answers, and no close request is sent |
| Constraint | A review with 60 small findings finishes. One whose check hangs ends when its reviewer does |

Two cases are run by hand against the real models, since their answers vary: the 26 items of section 5, and #790 with its 47 items.

---

## 9. Running it

- **Turn on:** the same pull request sets `finished = "close"` here. Other repositories set it when they want it.
- **First days:** it starts with merges of the last 14 days, oldest first.
- **Go back:** set `off`, or revert. Each close has TJ's marker in its comment, so a search finds them all to reopen.

---

## 10. Delivery

One pull request, built in this order, once both pages are accepted:

1. Lists for small findings.
2. The repeat check.
3. Closing finished items, with the setting.

It also updates `docs/items/`, `docs/workflows/` and the two designs the [requirements](requirements.md#6-blast-radius-and-level) name.

---

<details>
<summary>Rust checklist</summary>

- **Crates, toolchain, dependencies, storage:** unchanged. TJ's store isn't touched.
- **Modules:** `domain::item::upkeep` owns what a list is and what proves an item finished. `upkeep` runs the check. `upkeep::reader` runs the model.
- **Visibility and wiring:** all `pub(crate)`. `cli::review` builds the tracker, the reader and the clock's time, and passes them in.
- **Values:** `Finished` has private fields and one constructor, `prove`. `Claim`, `Proof` and `Merge` are plain.
- **Entities, aggregates, state, events:** none new. A list is an ordinary item with a marker.
- **Ports:** `Reader` stands for Claude and Codex. `Tree` stands for a checkout: whether a file holds this code at this line.
- **Wire types:** `upkeep/reader.rs` owns the model's answer and refuses unknown fields. No domain type derives serde.
- **Errors:** `AskError` for the model, `Unproven` for a claim, and one each for a comment and a close. All end in a line on the terminal, never in the review's result.
- **Panics:** none.

</details>

## 11. Open questions

- [ ] The three [decisions](#12-decisions) (owner: Tommy)

Not verified: how long either model call takes, the check on any pull request but #790, and that Codex gives the same answers as Claude, which ran every test here.
