# Requirements: an item's work stays with the tab that owns it

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026 |
| Level | Full, proposed ([blast radius](#6-blast-radius-and-level)) |
| Item | [#265](https://github.com/tjentic/tjentic/issues/265), with [#372](https://github.com/tjentic/tjentic/issues/372) |
| Serves | The vision's [principle](../../VISION.md#3-principles) that a tab owns one item and its work stays there, enforced by refusal |

### In 30 seconds

- An **item** is one piece of tracked work, such as a GitHub issue. Its **owner** is the one tab, a session, doing it.
- Today TJ only refuses to hand off an item by its exact name. These requirements make every other way of taking another tab's work fail too.
- TJ also knows when an owner has gone, and a second machine sees who owns an item before starting it again.

---

## 1. How an item's owner changes

```mermaid
stateDiagram-v2
    [*] --> NoOwner: item filed as separate work
    NoOwner --> Owned: a tab starts it, or accepts its handoff
    Owned --> Orphaned: the owner exits or stalls with an open pull request
    Orphaned --> Owned: its session is resumed
    Owned --> NoOwner: a person releases it
    Owned --> [*]: its pull request merges
```

No arrow leads from one owner straight to another: an owned item never moves to a new tab.

---

## 2. The problem

| When | What happened |
| --- | --- |
| 2 Dec 2026 | The session that owned [#150](https://github.com/tjentic/tjentic/issues/150) handed its own work to a new tab and went on with something else, so two tabs looked like its owner |
| 3 Dec 2026 | The session that owned #187 filed five items in a day and handed none of them off ([#260](https://github.com/tjentic/tjentic/issues/260)) |
| 5 Dec 2026 | A session that owned another item pushed fixes to [#439](https://github.com/tjentic/tjentic/pull/439) itself, after offering to hand it over, with the rule against it loaded |
| 5 Dec 2026 | #439's owner exited with blocking findings open. Nothing noticed for two hours, and another session kept calling it owned. |

What holds today: `tj handoff` refuses to move an item its session owns, but matches only the item's exact name in the same worktree. Nothing else stops a tab, or a subagent, from working on another tab's item. Each machine's record of owners is invisible to the other.

**Who it's for:** you, who review and watch each piece of work in one place; agents, who get a refusal naming the right route; and any repository that uses TJ.

---

## 3. Goals

| # | Goal |
| --- | --- |
| G1 | **One item, one tab.** A tab owns at most one item in its life, and an item has at most one owner. Work after it closes goes to a new tab. |
| G2 | **Nothing moves it.** A full context is compacted in its tab, still carrying the item and the standards. A closed tab's item continues when its session resumes. Only a person releases an item. |
| G3 | **Another tab's work is refused at the call.** A wait, merge, commit or push for another tab's item is refused, and the refusal names `tj handoff`. |
| G4 | **Filing says which.** An item a tab files is its own or separate. TJ lists separate items nobody has taken. |
| G5 | **Confined subagents.** A subagent reads anywhere, writes only in its item's worktree and the folders its tools need, and creates no item, pull request, handoff or subagent. Your own approval settings still decide a write outside. |
| G6 | **Known owners.** TJ says whether an item's owner is running, and marks the item orphaned within minutes when the owner exits or stalls with an open pull request. |
| G7 | **Seen across machines.** Before a session starts an item, TJ finds an open pull request or pushed branch for it and offers to resume it. A session's claim shows on the tracker. |

---

## 4. Non-goals and constraints

**Non-goals**

- Deciding when to delegate ([#105](https://github.com/tjentic/tjentic/issues/105)).
- Judging whether work in the same worktree could have been separate. TJ can't see that, so it shows the item beside each subagent and handoff instead.
- Messages between tabs, which the core design's [messages step](../core.md#step-2e-messages) owns, and which work comes first, which the [priority requirements](../priority/requirements.md) own.

**Constraints**

- No hook or workaround inside a client, and no rule text in any instruction file: TJ refuses, or the plan records the gap.
- TJ confines a client only where the client lets it. Each rule holds from the [core design's build step](../core.md#6-build-order) that builds that client's driver.
- Agents share your `gh` login, so TJ can't tell you from an agent by the account.
- It works on Linux and Windows, in a repository that selects no plugin.

---

## 5. Done when

1. A handoff of an owned item is refused however it is named, by name, `#N` or URL, from its session or a shell.
2. After a compaction, the next request still names the tab's item and carries the standards.
3. A tab is refused a wait, merge, commit or push for another tab's item, or one it filed as separate, and the refusal names `tj handoff`.
4. A tab whose item closed is refused a second one and told to open a new tab.
5. A subagent's write to another worktree changes nothing unless your approval settings allow it. Its commit and build in its own worktree work.
6. A subagent's attempt to create an item, pull request, handoff or subagent is refused, also inside a compound shell command.
7. The owner of an open pull request with a failing check exits: within minutes TJ shows the item as orphaned.
8. A session on a second machine that starts an item with an open draft pull request is offered that draft's branch.

---

## 6. Blast radius and level

**Full.** It changes what an agent may write and merge (control). It changes the owner record in every installation's store (shared data). A claim on the tracker is visible to other people.

---

## 7. Open questions

- [ ] **Q1. May a tab that coordinates one goal run each part as a worker that owns its sub-item and pull request?** (owner: Tommy) You asked for this in [#372](https://github.com/tjentic/tjentic/issues/372); it changes G1 and G5. *Recommendation:* yes, for sub-items of the tab's own goal only, each worker in its own worktree. Other work keeps a tab of its own.
- [ ] **Q2. How does a claim show on the tracker?** (owner: Tommy) *Recommendation:* a draft pull request opened with the first commit. It needs no new convention and also holds the branch.
- [ ] **Q3. What happens to an orphaned item?** (owner: Tommy) *Recommendation:* TJ tells you and offers to resume its session. Starting another agent on its own waits for [#394](https://github.com/tjentic/tjentic/issues/394).

Sources: the linked issues and pull requests, and `tj handoff` on `main` at `68a6d2f`, read 23 Dec 2026.
