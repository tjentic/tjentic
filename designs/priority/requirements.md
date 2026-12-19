# Requirements: what comes first

| Fact | Value |
| --- | --- |
| Status | Draft |
| Level | Full, proposed ([blast radius](#6-blast-radius-and-level)) |
| Item | [#602](https://github.com/tjentic/tjentic/issues/602) |

### In 30 seconds

- A fault in something every change passes through, such as the review gate, CI or TJ itself, is marked top priority by whoever finds it.
- While one is open, TJ starts no other work unless you allow that one case.

---

## 1. The problem

- TJ knows what is waiting, never what matters most. The tracker has no priority either.
- [#374](https://github.com/tjentic/tjentic/pull/374), which stops review rounds from never settling, was built on 4 Dec 2026 and stayed open until 19 Dec. [#332](https://github.com/tjentic/tjentic/pull/332) had taken 12 rounds and [#367](https://github.com/tjentic/tjentic/pull/367) 11.
- Sessions kept starting other work through the same gate, such as [#546](https://github.com/tjentic/tjentic/issues/546), which then took four rounds. No agent raised #374 until Tommy did.

**Who it's for:** the person deciding what gets done, and agents that start work.

---

## 2. Goals

1. **Marked where it's found.** An agent that finds a fault in something every change passes through marks its item top priority, with a reason. A person can mark or unmark any item.
2. **It comes first.** While a top item is open, TJ refuses to start or take other work, naming the top item and how to allow the one case.
3. **Only a person allows it.** An agent can't allow its own start.
4. **Nobody has to ask.** A session starts knowing what is top priority, and you can list it.

---

## 3. Non-goals

- Ranks below top, estimates or scheduling.
- TJ deciding on its own, from measurements, what is top priority.
- How work is designed, which stays the selected standards' business.

---

## 4. Constraints

- TJ's code enforces it. No standard, skill or memory note has to be followed.
- The mark lives in the item's tracker, GitHub or Azure Boards, so every machine sees it.
- It works on Linux and Windows, in any repository that uses TJ.

---

## 5. Done when

1. With a top item open, handing off or taking another item is refused, naming the top item and how to allow it.
2. A person allows it once: that start goes ahead, the next is refused again, and who allowed it is recorded.
3. An agent's attempt to allow it is refused.
4. Work on the top item itself starts without question.
5. A new `tj claude` or `tj codex` session shows the top items before its first prompt is sent.
6. An agent marks an item top with a reason and a person unmarks it. After that, nothing is refused.
7. With no top item, nothing behaves differently.

---

## 6. Blast radius and level

**Full.** It changes what agents may start (control), in every repository that uses TJ (reach). Code and docs revert cleanly.

---

## 7. Open questions

- [ ] **Does a top item in one repository stop work in another?** (owner: Tommy) A fault in TJ or a shared check affects every repository. *Recommendation:* yes, but only for repositories whose settings name that repository.
- [ ] **What happens when the tracker can't be reached?** (owner: Tommy) *Recommendation:* start, and say that priority couldn't be checked.

Sources: the linked issues and pull requests, read 19 Dec 2026. Decided by Tommy, 19 Dec 2026: TJ refuses unless a person says, and agents mark while a person can overrule. Related: [#542](https://github.com/tjentic/tjentic/issues/542).
