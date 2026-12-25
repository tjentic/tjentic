# Requirements: what comes first

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 19 Dec 2026, with his additions of 19 and 20 Dec 2026: the same fields on every work item ([goal 7](#2-goals)), the names "affects" and "needs", priorities P1 to P3, a work item's design ([goal 8](#2-goals); [open questions](#7-open-questions)), and, on 20 Dec, every value typed and each work-item system an adapter behind one interface ([constraints](#4-constraints)) |
| Level | Full, confirmed by Tommy, 19 Dec 2026 ([blast radius](#6-blast-radius-and-level)) |
| Work item | [#602](https://github.com/tjentic/tjentic/issues/602) |
| Design | None. Tommy accepted the design with its [decisions](https://github.com/tjentic/tjentic/blob/870764a6/designs/priority/design.md#5-decisions), D1 to D16, on 20 Dec 2026, and the same day dropped the page but kept the decisions: its reviews kept raising detail that building settles, so only these requirements merge. Step 1, the fields, is built in [#611](https://github.com/tjentic/tjentic/pull/611), whose changes to [`docs/items`](../../docs/items/README.md) describe it. Each later step is designed when it is built, against these requirements, and its design restates each of those decisions it builds on for Tommy's acceptance, so they reach `main` with the code they decide. |
| Serves | [Vision §5, how work happens](https://github.com/tjentic/tjentic/blob/33a7f20e5dc1b5f57b895342a7333a26d16b955d/VISION.md#5-how-work-happens), and [§6, what TJ never does](https://github.com/tjentic/tjentic/blob/33a7f20e5dc1b5f57b895342a7333a26d16b955d/VISION.md#6-what-tj-never-does) |

### In 30 seconds

- A work item is a GitHub issue or an Azure Boards work item. Every one TJ creates has the same fields: its type, its priority (P1, P2 or P3), the parts of the system it **affects** (breaks or changes: its blast radius), the parts it **needs** (depends on), the problem and when it is done.
- TJ refuses to start work that needs a part which a more important open work item says is broken, unless a person allows that one start.
- A work item records its accepted design. Whoever picks the work item up gets that design from TJ, and `tj review` checks the code against it.

---

## 1. The problem

- TJ knows what work is waiting, never what matters most. The work items had no priority either.
- [#374](https://github.com/tjentic/tjentic/pull/374), which stops review rounds from never settling, was built on 4 Dec 2026 and stayed open until 19 Dec. [#332](https://github.com/tjentic/tjentic/pull/332) had taken 12 rounds and [#367](https://github.com/tjentic/tjentic/pull/367) 11.
- Sessions kept starting other work that went through the same review, such as [#546](https://github.com/tjentic/tjentic/issues/546), which then took four rounds. No agent raised #374 until Tommy did.

**Who it's for:** the person deciding what gets done, and agents that start work.

---

## 2. Goals

1. **Stated at creation.** TJ creates no work item without a priority, the parts it affects and the parts it needs.
2. **Broken comes first.** While a work item says a part is broken, TJ refuses to start or take over work that needs that part, naming the work item and how to allow the one start. Other work starts as usual.
3. **No judgement to apply it.** Whether work waits follows only from what the work items say.
4. **Parts every change needs.** A repository says which parts all its work needs, such as its review and its CI.
5. **Only a person allows it.** An agent can't allow its own start. A person can change any work item's priority, or the parts it affects or needs.
6. **Nobody has to ask.** A session starts knowing what is broken and what waits on it, and you can list it.
7. **The same fields everywhere.** Every work item TJ creates has the same fields, checked when it is created, and agents can search by each of them.
8. **The design comes with the work item.** A work item records its accepted design. TJ puts that design in front of whoever picks the work item up, by handoff or delegation, and `tj review` checks the code against it, so none of this depends on an agent choosing to look.

---

## 3. Non-goals

- Estimates or scheduling.
- TJ guessing a work item's priority, or the parts it affects or needs, from code or measurements.
- How work is designed, which stays the selected standards' business. TJ carries the design a work item records, but not how it is written or accepted.

---

## 4. Constraints

- TJ's code enforces it. No standard, skill or memory note has to be followed.
- A work item's priority, and the parts it affects and needs, live with the work item in GitHub Issues or Azure Boards, so every machine sees them.
- It works on Linux and Windows, in any repository that uses TJ.
- Every value is typed, and GitHub Issues and Azure Boards are each an adapter behind one interface, so another work-item system can be added without changing the rest. Tommy's condition, 20 Dec 2026.

---

## 5. Done when

1. Creating a work item without a priority, the parts it affects or the parts it needs is refused, saying what is missing. A priority other than P1, P2 or P3 is refused.
2. With a work item open that breaks a part, starting or taking over a work item that needs that part is refused, naming the broken work item.
3. A work item that needs none of the broken parts starts as usual, and so does work on the broken work item itself or on a direct sub-issue of it.
4. A person allows one refused start: it goes ahead, the next is refused again, and who allowed it is recorded. An agent's attempt to allow it is refused.
5. When the broken work item is closed, or a person removes its broken mark, nothing is refused.
6. A new `tj claude` or `tj codex` session shows what is broken before its first prompt is sent.
7. In a repository whose settings name another repository, a broken part there stops work here that needs it.
8. When GitHub or Azure Boards can't be reached, work starts and TJ says it couldn't check priorities.
9. A work item TJ creates has the same fields in GitHub Issues and in Azure Boards, one missing any of them is refused, and an agent finds work items by each field with GitHub's or Azure Boards' own search.
10. Work picked up on a work item that records a design starts with that design in front of the agent before its first prompt, and `tj review` of a pull request for that work item reports code that departs from it.

---

## 6. Blast radius and level

**Full.** It changes what agents may start (control), in every repository that uses TJ (reach). Code and docs revert, but step 1 starts TJ's database again and adds tracker settings earlier builds refuse, so going back follows the [dropped design's order](https://github.com/tjentic/tjentic/blob/870764a6/designs/priority/design.md#8-rolling-it-out): revert `.tjentic/tracker.toml`'s `priority` and `types` first, then install the earlier build and restore the database copy.

---

## 7. Open questions

- [x] **Does a broken part in one repository stop work in another?** *Decided by Tommy, 19 Dec 2026:* yes, for repositories whose settings name it.
- [x] **What happens when GitHub or Azure Boards can't be reached?** *Decided by Tommy, 19 Dec 2026:* start and warn.
- [x] **Who names the parts?** *Decided by Tommy, 19 Dec 2026:* each repository lists its parts in its settings, and TJ refuses a part that isn't listed.
- [x] **Does every work item have the same fields, which agents can search?** *Decided by Tommy, 19 Dec 2026* ("every tj item needs to have a clean specification, is this some sort of category we can add that agents can easily search for?"): yes, the same fields, checked at creation and searchable ([goal 7](#2-goals)).
- [x] **What are a work item's two lists of parts called?** *Decided by Tommy, 19 Dec 2026:* **affects**, the parts a work item breaks or changes, which is its blast radius, and **needs**, the parts it depends on. "Blast radius" means only what a change affects.
- [x] **What are the priorities called?** *Decided by Tommy, 20 Dec 2026:* the standard names P1, P2 and P3, never words.
  - **P1:** do it now: it stops other work or harms its users, and comes before everything else.
  - **P2:** do it next: it matters, but nothing is stopped while it waits.
  - **P3:** do it when nothing above it is waiting.
- [x] **Does a work item carry its design?** *Decided by Tommy, 20 Dec 2026:* yes. A work item records its accepted design, TJ puts it in front of whoever picks the work item up, and `tj review` checks the code against it ([goal 8](#2-goals)).
- [x] **Is a session that names no work refused while a part every change needs is broken?** *Decided by Tommy, 20 Dec 2026:* no. TJ can't see work typed into a session, so it shows what is broken instead (done when 6), and this is revisited when TJ's own view sees the first prompt. The [plan](../../plans/migration/PLAN.md) records the gap.
- [x] **Does a sub-issue of the broken work item count as work on it?** *Decided by Tommy, 20 Dec 2026:* yes, direct sub-issues only, so a fix split into sub-issues isn't stopped by its own parent (done when 3).
- [x] **Is "stops mistakes, not forgery" enough for "only a person allows"?** *Decided by Tommy, 20 Dec 2026:* yes, until TJ's own view or its GitHub App gives a channel an agent's shell can't reach; the [plan](../../plans/migration/PLAN.md) records the gap beside the review status's (goal 5, done when 4).
- [x] **May only a person record a work item's design?** *Decided by Tommy, 20 Dec 2026:* no. Anyone records it through TJ, and only a file on the main branch can be recorded (goal 8).
- [x] **Plain words.** *Decided by Tommy, 20 Dec 2026:* these pages say "work items" (GitHub Issues or Azure Boards), "other repositories", and other words a reader understands without a glossary.

---

## 8. Rolling out step 1

Installed `tj` follows `main`, so these come before [#611](https://github.com/tjentic/tjentic/pull/611) merges unless an item says otherwise.

- [x] **tjentic's organisation Priority field has the options `P1`, `P2` and `P3`.** Tommy, done 20 Dec 2026.
- [ ] **Each machine finishes its unfinished item requests**, since step 1 starts TJ's database again. `sqlite3 -readonly store.sqlite3 "SELECT r.id, r.provider, r.scope, r.destination, r.attempted_at, r.title, r.state, r.url, i.scope || '#' || i.native_id AS item, p.scope || '#' || p.native_id AS parent FROM item_requests r LEFT JOIN tracker_references i ON i.id = r.reference LEFT JOIN tracker_references p ON p.id = r.parent WHERE r.state IN ('attempted', 'created')"` lists the ones that matter, with the tracker each was sent to, the item it made and its parent. An `attempted` one may or may not have made an item: check that tracker around the time it was attempted, run `tj item resolve` with `--created` or `--absent`, and list them again, since one resolved with a parent becomes `created`. A `created` one made its item but not its parent link: link the item under that parent in the tracker. A `requested` one created nothing and can be left. The reset keeps the old store as a `.bak` copy. Owner: whoever uses TJ on the machine; on Tommy's, the agent that merges #611, which also keeps a copy of the store.
- [ ] **Each repository lists its parts** in `.tjentic/config.toml` before it creates work items or wants review findings filed. A repository that lists none, or has no `.tjentic/` folder, still gets `tj review`: it files nothing outside the change and its comment marks those findings not filed, saying why. Owner: each repository's maintainer; #611 adds tjentic's.
- [ ] **Other repositories add the tracker keys step 1 brings**, `priority` and `types`, and an Azure Boards tracker moves from `work_item_type` to `types`, only once every machine that uses the repository runs step 1, since earlier builds refuse keys they don't know and step 1 refuses `work_item_type`. Owner: each repository's maintainer.
- [ ] **Every other GitHub organisation that TJ creates issues in** renames its Priority field's options to `P1`, `P2` and `P3`, or its repositories set `priority = "labels"`. An Azure Boards project needs nothing for priorities, whose 1 to 3 are P1 to P3. Owner: that organisation's admin, or the repository's maintainer for the labels.

Sources: the linked issues and pull requests, read 19 Dec 2026. Decided by Tommy, 19 Dec 2026: TJ refuses unless a person says; agents mark while a person can overrule; work items carry a priority and the parts they affect and need, and work waits on what it needs. Decided by Tommy, 20 Dec 2026: priorities P1 to P3, a work item's design, and plain words. Related: [#542](https://github.com/tjentic/tjentic/issues/542).
