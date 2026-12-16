# Requirements: an item's work stays with the tab that owns it

| Fact | Value |
| --- | --- |
| Status | Proposed, 16 Dec 2026 |
| Level | Full, proposed ([blast radius](#6-blast-radius-and-level)) |
| Item | [#265](https://github.com/tjentic/tjentic/issues/265), with [#372](https://github.com/tjentic/tjentic/issues/372) |

### In 30 seconds

- A tab owns one item in its life. TJ refuses a call that moves the item away or takes on another tab's, and names the right route.
- A subagent does part of the tab's item and writes only in that item's worktree. Separate work gets a tab of its own, or, if you agree, a worker of the tab that coordinates its goal ([Q1](#7-open-questions)).
- A second machine sees who owns an item before it starts the same work.

---

## 1. The problem

| When | What happened |
| --- | --- |
| 2 Dec 2026 | The session that owned [#150](https://github.com/tjentic/tjentic/issues/150) handed its own work to a new tab and carried on with something else, so two tabs looked like its owner |
| 3 Dec 2026 | The session that owned #187 filed five items in 24 hours and handed off none of them ([#260](https://github.com/tjentic/tjentic/issues/260)) |
| 5 Dec 2026 | A session that owned another item fixed and pushed [#439](https://github.com/tjentic/tjentic/pull/439) itself, after offering to hand it over. The rule against that was loaded. |
| 5 Dec 2026 | #439's owner exited with blocking findings open. For two hours nothing noticed, and another session kept calling it owned. |

TJ refuses to hand off an item its session owns. Every other rule here is text an agent must remember. Nothing stops a tab or a subagent from working on another tab's item, and each machine's ownership record is invisible to the other.

**Who it's for:** the developer, who reviews and watches each piece of work in one place; agents, who get a refusal naming the right route; and repositories with no instruction files.

---

## 2. Goals

| # | Goal |
| --- | --- |
| G1 | **One item, one tab.** A tab's session owns at most one item in its life, and an item has at most one owner. New work after it closes goes to a new tab. |
| G2 | **Nothing moves it.** A full context is compacted in its tab, with the item and the standards still in front of the model. A closed tab's item continues when its session resumes. Only a person releases an item. |
| G3 | **Separate work is stopped at the call.** A wait, a merge, a commit or a push for another tab's item is refused, and the refusal names the handoff. |
| G4 | **Filing says which.** An item a tab files is its own or separate. `tj status` lists separate items nobody has taken. |
| G5 | **Confined subagents.** A subagent may read anywhere, writes only in its item's worktree and the folders its tools need, and creates no item, pull request, handoff or subagent. The developer's own approval settings still decide a write outside. |
| G6 | **Known owners.** TJ says whether an item's owner is running, and marks the item orphaned within minutes when its owner exits or stalls with an open pull request. |
| G7 | **Seen across machines.** Before a session starts an item, TJ finds an open pull request or pushed branch for it and offers to resume it. A session's claim shows on the tracker. |
| G8 | **Short messages.** A tab can send another a one-line message, such as that a pull request merged, which arrives at its next turn. |

---

## 3. Non-goals

- Deciding when to delegate ([#105](https://github.com/tjentic/tjentic/issues/105)).
- Judging whether work in the same worktree could have been separate: TJ can't see that, so it shows the item beside each subagent and handoff instead.
- Handing off before a context fills.

---

## 4. Constraints

- No hook or other workaround inside a client, and no rule text in any instruction file: TJ refuses, or the plan records the gap.
- TJ can confine a client only where the client offers it: subagents and Codex through TJ's drivers, and Claude's own screen once TJ draws it. Each rule holds from the step of the [core design](../core.md#6-build-order) that builds its driver.
- Agents share the developer's `gh` login, so TJ can't tell a person from an agent by the account.
- It works on Linux and Windows, in a repository that selects no plugin.

---

## 5. Done when

1. A handoff of an owned item is refused, from its session or a shell, and no command moves one.
2. After a compaction, the first request still names the tab's item and carries the standards.
3. A tab that owns one item is refused a wait, merge, commit or push for another tab's item or one it filed as separate, and the refusal names the handoff.
4. A tab whose item closed is refused a second one, and told to open a new tab.
5. A subagent's write to another worktree changes nothing unless the developer's approval settings allow it. Its commit and build in its own worktree work.
6. A subagent's attempt to create an item, pull request, handoff or subagent is refused, also inside a compound command.
7. The owner of an open pull request with a failing check exits: within minutes `tj status` shows the item as orphaned.
8. A session on a second machine that starts an item with an open draft is offered that draft's branch.
9. A one-line message reaches the other tab at its next turn, also after that tab was closed and resumed.

---

## 6. Blast radius and level

**Full.** It changes what an agent may write and merge (control), it changes the ownership record in every installation's store (shared data), and a claim on the tracker is visible to others.

**Links:** the vision's [principle](../../VISION.md#3-principles) on an item's tab, and the core design's [lanes and delegation](../core.md#35-lanes-and-delegation).

---

## 7. Open questions

- [ ] **Q1. May a tab that coordinates one goal run each part as a worker that owns its sub-item and its pull request?** (owner: Tommy) You asked for this in [#372](https://github.com/tjentic/tjentic/issues/372), and it changes G1 and G5. *Recommendation:* yes, for sub-items of the tab's own goal only, each worker in its own worktree. Everything else keeps a tab of its own.
- [ ] **Q2. How does a claim show on the tracker?** (owner: Tommy) *Recommendation:* a draft pull request opened with the first commit, since it needs no new convention and also holds the branch.
- [ ] **Q3. What happens to an orphaned item?** (owner: Tommy) *Recommendation:* TJ tells you and offers to resume its session. Starting another agent by itself waits for [#394](https://github.com/tjentic/tjentic/issues/394).

Sources: the linked issues and pull requests. The code was read on 16 Dec 2026.
