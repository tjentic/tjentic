# Requirements: what comes first

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 19 Dec 2026, with his additions of 19 and 20 Dec 2026: one shape for every item ([goal 7](#2-goals)), the names "affects" and "needs", priorities P1 to P3, and an item's design ([goal 8](#2-goals); [open questions](#7-open-questions)) |
| Level | Full, confirmed by Tommy, 19 Dec 2026 ([blast radius](#6-blast-radius-and-level)) |
| Item | [#602](https://github.com/tjentic/tjentic/issues/602) |
| Design | [How it works](design.md) |

### In 30 seconds

- Every item TJ creates has one shape: what kind it is, its priority (P1, P2 or P3), the parts it **affects** (breaks or changes: its blast radius), the parts it **needs** (depends on), the problem and when it is done.
- TJ refuses to start work that needs a part an open higher-priority item says is broken, unless you allow that one case.
- An item records its accepted design. Whoever picks the item up gets that design from TJ, and `tj review` checks the code against it.

---

## 1. The problem

- TJ knows what is waiting, never what matters most. The tracker has no priority either.
- [#374](https://github.com/tjentic/tjentic/pull/374), which stops review rounds from never settling, was built on 4 Dec 2026 and stayed open until 19 Dec. [#332](https://github.com/tjentic/tjentic/pull/332) had taken 12 rounds and [#367](https://github.com/tjentic/tjentic/pull/367) 11.
- Sessions kept starting other work through the same gate, such as [#546](https://github.com/tjentic/tjentic/issues/546), which then took four rounds. No agent raised #374 until Tommy did.

**Who it's for:** the person deciding what gets done, and agents that start work.

---

## 2. Goals

1. **Stated at creation.** TJ creates no item without a priority, the parts it affects and the parts it needs.
2. **Broken comes first.** While an item says a part is broken, TJ refuses to start or take work that needs that part, naming the item and how to allow the one case. Other work starts as usual.
3. **No judgement to apply it.** Whether work waits follows only from what the items state.
4. **Every change needs the gate.** A repository says which parts all its work needs, such as review and CI.
5. **Only a person allows it.** An agent can't allow its own start. A person can change any item's priority, or the parts it affects or needs.
6. **Nobody has to ask.** A session starts knowing what is broken and what waits on it, and you can list it.
7. **One shape.** Every item TJ creates has the same fixed shape, checked at creation, and agents can search by each part of it.
8. **The design comes with the item.** An item records its accepted design. TJ puts that design in front of whoever picks the item up, by handoff or delegation, and `tj review` checks the code against it, so none of this depends on an agent choosing to look.

---

## 3. Non-goals

- Estimates or scheduling.
- TJ guessing an item's priority, or the parts it affects or needs, from code or measurements.
- How work is designed, which stays the selected standards' business. TJ carries the design an item records, but not how it is written or accepted.

---

## 4. Constraints

- TJ's code enforces it. No standard, skill or memory note has to be followed.
- An item's priority, and the parts it affects and needs, live in its tracker, GitHub or Azure Boards, so every machine sees them.
- It works on Linux and Windows, in any repository that uses TJ.

---

## 5. Done when

1. Creating an item without a priority, the parts it affects or the parts it needs is refused, saying what is missing. A priority other than P1, P2 or P3 is refused.
2. With an item open that breaks a part, starting or taking an item that needs that part is refused, naming the broken item.
3. An item that needs none of the broken parts starts as usual, and so does work on the broken item itself.
4. A person allows one refused start: it goes ahead, the next is refused again, and who allowed it is recorded. An agent's attempt to allow it is refused.
5. When the broken item is closed, or a person unmarks it, nothing is refused.
6. A new `tj claude` or `tj codex` session shows what is broken before its first prompt is sent.
7. In a repository whose settings name another, a broken part there stops work here that needs it.
8. When the tracker can't be reached, work starts and TJ says priority couldn't be checked.
9. An item TJ creates has the same shape in GitHub and in Azure Boards, an item missing any part of it is refused, and an agent finds items by each part with the tracker's own search.
10. Work picked up on an item that records a design starts with that design in front of the agent before its first prompt, and `tj review` of a pull request for that item reports code that departs from it.

---

## 6. Blast radius and level

**Full.** It changes what agents may start (control), in every repository that uses TJ (reach). Code and docs revert cleanly.

---

## 7. Open questions

- [x] **Does a broken part in one repository stop work in another?** *Decided by Tommy, 19 Dec 2026:* yes, for repositories whose settings name it.
- [x] **What happens when the tracker can't be reached?** *Decided by Tommy, 19 Dec 2026:* start and warn.
- [x] **Who names the parts?** *Decided by Tommy, 19 Dec 2026:* each repository lists its parts in its settings, and TJ refuses a part that isn't listed.
- [x] **Does every item have one shape agents can search?** *Decided by Tommy, 19 Dec 2026* ("every tj item needs to have a clean specification, is this some sort of category we can add that agents can easily search for?"): yes, one fixed shape, checked at creation, searchable ([goal 7](#2-goals)).
- [x] **What are an item's two lists of parts called?** *Decided by Tommy, 19 Dec 2026:* **affects**, the parts an item breaks or changes, which is its blast radius, and **needs**, the parts it depends on. "Blast radius" means only what a change affects.
- [x] **What are the priorities called?** *Decided by Tommy, 20 Dec 2026:* the standard names P1, P2 and P3, never words.
  - **P1:** do it now: it stops other work or harms its users, and comes before everything else.
  - **P2:** do it next: it matters, but nothing is stopped while it waits.
  - **P3:** do it when nothing above it is waiting.
- [x] **Does an item carry its design?** *Decided by Tommy, 20 Dec 2026:* yes. An item records its accepted design, TJ puts it in front of whoever picks the item up, and `tj review` checks the code against it ([goal 8](#2-goals)).

Sources: the linked issues and pull requests, read 19 Dec 2026. Decided by Tommy, 19 Dec 2026: TJ refuses unless a person says; agents mark while a person can overrule; items carry a priority and the parts they affect and need, and work waits on what it needs. Decided by Tommy, 20 Dec 2026: priorities P1 to P3, and an item's design. Related: [#542](https://github.com/tjentic/tjentic/issues/542).
