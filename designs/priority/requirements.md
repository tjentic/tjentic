# Requirements: what comes first

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 19 Dec 2026 |
| Level | Full, confirmed by Tommy, 19 Dec 2026 ([blast radius](#6-blast-radius-and-level)) |
| Item | [#602](https://github.com/tjentic/tjentic/issues/602) |

### In 30 seconds

- Every item TJ creates has a priority and a blast radius: the parts it breaks or changes, and the parts it needs.
- TJ refuses to start work that needs a part an open higher-priority item says is broken, unless you allow that one case.

---

## 1. The problem

- TJ knows what is waiting, never what matters most. The tracker has no priority either.
- [#374](https://github.com/tjentic/tjentic/pull/374), which stops review rounds from never settling, was built on 4 Dec 2026 and stayed open until 19 Dec. [#332](https://github.com/tjentic/tjentic/pull/332) had taken 12 rounds and [#367](https://github.com/tjentic/tjentic/pull/367) 11.
- Sessions kept starting other work through the same gate, such as [#546](https://github.com/tjentic/tjentic/issues/546), which then took four rounds. No agent raised #374 until Tommy did.

**Who it's for:** the person deciding what gets done, and agents that start work.

---

## 2. Goals

1. **Stated at creation.** TJ creates no item without a priority and a blast radius.
2. **Broken comes first.** While an item says a part is broken, TJ refuses to start or take work that needs that part, naming the item and how to allow the one case. Other work starts as usual.
3. **No judgement to apply it.** Whether work waits follows only from what the items state.
4. **Every change needs the gate.** A repository says which parts all its work needs, such as review and CI.
5. **Only a person allows it.** An agent can't allow its own start. A person can change any item's priority or blast radius.
6. **Nobody has to ask.** A session starts knowing what is broken and what waits on it, and you can list it.

---

## 3. Non-goals

- Estimates or scheduling.
- TJ guessing priority or blast radius from code or measurements.
- How work is designed, which stays the selected standards' business.

---

## 4. Constraints

- TJ's code enforces it. No standard, skill or memory note has to be followed.
- Priority and blast radius live in the item's tracker, GitHub or Azure Boards, so every machine sees them.
- It works on Linux and Windows, in any repository that uses TJ.

---

## 5. Done when

1. Creating an item without a priority or a blast radius is refused, saying what is missing.
2. With an item open that breaks a part, starting or taking an item that needs that part is refused, naming the broken item.
3. An item that needs none of the broken parts starts as usual, and so does work on the broken item itself.
4. A person allows one refused start: it goes ahead, the next is refused again, and who allowed it is recorded. An agent's attempt to allow it is refused.
5. When the broken item is closed, or a person unmarks it, nothing is refused.
6. A new `tj claude` or `tj codex` session shows what is broken before its first prompt is sent.
7. In a repository whose settings name another, a broken part there stops work here that needs it.
8. When the tracker can't be reached, work starts and TJ says priority couldn't be checked.

---

## 6. Blast radius and level

**Full.** It changes what agents may start (control), in every repository that uses TJ (reach). Code and docs revert cleanly.

---

## 7. Open questions

- [x] **Does a broken part in one repository stop work in another?** *Decided by Tommy, 19 Dec 2026:* yes, for repositories whose settings name it.
- [x] **What happens when the tracker can't be reached?** *Decided by Tommy, 19 Dec 2026:* start and warn.
- [x] **Who names the parts?** *Decided by Tommy, 19 Dec 2026:* each repository lists its parts in its settings, and TJ refuses a part that isn't listed.

Sources: the linked issues and pull requests, read 19 Dec 2026. Decided by Tommy, 19 Dec 2026: TJ refuses unless a person says; agents mark while a person can overrule; items carry a priority and a blast radius, and work waits on what it needs. Related: [#542](https://github.com/tjentic/tjentic/issues/542).
