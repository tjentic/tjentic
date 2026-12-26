# Requirements: an item's work stays with the session that owns it

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026 |
| Level | Full, proposed ([blast radius](#6-blast-radius-and-level)) |
| Item | [#265](https://github.com/tjentic/tjentic/issues/265), with [#372](https://github.com/tjentic/tjentic/issues/372) |
| Serves | The vision's [principle](../../VISION.md#3-principles) that a tab owns one item and its work stays there, enforced by refusal |

### In 30 seconds

- An **item** is one piece of tracked work, such as a GitHub issue. Its **owner** is one session, a conversation with Claude or Codex, shown in a tab.
- Today TJ refuses only two moves, and only in the item's own worktree. These requirements make every other way of doing another session's work fail, with a refusal that names the route that works.
- TJ also knows when an owner has gone, a person can release its item, and a second machine sees the owner before starting the same work.

---

## 1. How an item's owner changes

```mermaid
stateDiagram-v2
    [*] --> NoOwner: filed as separate work
    [*] --> Owned: filed by a session as its own
    NoOwner --> Owned: a session takes it
    Owned --> Orphaned: the owner stops, and no wait can finish the item alone
    Orphaned --> Owned: the owner's session is resumed
    Owned --> NoOwner: a person releases it
    Orphaned --> NoOwner: a person releases it
    Owned --> [*]: closed, as when its pull request merges
    Orphaned --> [*]: closed, as when its pull request merges
```

No arrow leads from one owner straight to another: an owned item never moves to a new session.

**Taking an item.** TJ can't see work typed into a session, as the [priority requirements](../priority/requirements.md#7-open-questions) decided. So a session takes an item at the first act TJ sees: accepting its handoff, filing it as its own, or its first push or pull-request wait on the item's branch.

**A session with no item** works freely on branches no item holds, such as a typo fix in a repository with no tracked items. What links a branch to an item is [Q5](#7-open-questions).

**An item's worktree** is in the repository its work belongs to, so a handoff for another repository's item opens its tab there.

**The owner and its tab.** `tj recover` reopens the owner's session in a new tab, and it keeps its item. A new conversation started inside a tab, such as Codex's `/new` or a fork, is a different session and owns nothing.

---

## 2. The problem

| When | What happened |
| --- | --- |
| 2 Dec 2026 | The session that owned [#150](https://github.com/tjentic/tjentic/issues/150) handed its own work to a new tab and went on with something else, so two tabs looked like its owner |
| 3 Dec 2026 | The session that owned #187 filed five items in a day and handed none of them off ([#260](https://github.com/tjentic/tjentic/issues/260)) |
| 1, 4 and 5 Dec 2026 | Handoffs for standards issues opened in tjentic worktrees, so their sessions worked in a repository whose plugins they hadn't loaded ([incident G6](../../plans/migration/INCIDENTS.md)) |
| 5 Dec 2026 | A session that owned another item pushed fixes to [#439](https://github.com/tjentic/tjentic/pull/439) itself, after offering to hand it over, with the rule against it loaded |
| 5 Dec 2026 | #439's owner exited with blocking findings open. Nothing noticed for two hours, and another session kept calling it owned. |

**What holds today.** In the item's own worktree, `tj handoff` refuses to move an item a session owns when it is named exactly. `watch_pull_request` refuses a wait on another session's item, from a subagent, fork or `/new` thread too. Nothing else stops a session or a subagent from doing another session's work, and each machine's record of owners is invisible to the other.

**Who it's for:** you, who review and watch each piece of work in one place; agents, who get a refusal naming the route that works; and any repository that uses TJ.

---

## 3. Goals

| # | Goal |
| --- | --- |
| G1 | **One item per session.** A session owns at most one item in its life, and an item has at most one owner. Work after it closes goes to a new session. |
| G2 | **Nothing moves it.** A full context is compacted in its session, still carrying the item and the standards. Only a person releases an item, and an agent's attempt is refused. |
| G3 | **Other work is refused at the call.** A wait, merge, commit or push on another item's branch, or outside the session's item worktree, is refused. |
| G4 | **Each refusal names the route.** For an item another session owns: its owner and where it runs, and `tj recover` only when that session is closed on this machine. For work nobody owns: `tj handoff`. |
| G5 | **Filing says which.** A session that owns no item may file one as its own. Everything it files after that is separate work, which TJ lists until another session takes it. |
| G6 | **Confined subagents.** A subagent reads anywhere and writes only in its session's item worktree and the folders its tools need. It opens no pull request, handoff or subagent. Items it files are its session's separate work. Your own approval settings still decide a write outside. |
| G7 | **Known owners.** TJ shows whether an item's owner is running. Within 5 minutes of the owner stopping, TJ marks the item orphaned and tells you, unless a registered pull-request wait can still finish it alone, as when checks pass and the merge is allowed. |
| G8 | **Seen across machines.** A session's claim shows on the tracker. Before a session takes an item, TJ looks for one. While the item has an owner, running or orphaned, TJ refuses and names it; once a person releases it, TJ offers its branch to resume. |

What an agent sees, today's refusal from `tj handoff`, which G4 extends to every call:

```text
session 3f2a… owns #150, so its work stays in that session's tab: TJ never moves an item to another tab. Resume that session with tj recover 3f2a…
```

---

## 4. Non-goals and constraints

**Non-goals**

- Deciding when to delegate ([#105](https://github.com/tjentic/tjentic/issues/105)).
- Judging whether work in the same worktree could have been separate. TJ can't see that, so it shows the item beside each subagent and handoff instead.
- Messages between tabs, which the core design's [messages step](../core.md#step-2e-messages) owns, and which work comes first, which the [priority requirements](../priority/requirements.md) own.

**Constraints**

- No hook or workaround inside a client, no wrapper around `git` or `gh`, which the vision forbids, and no rule text in any instruction file. TJ refuses through the clients' own controls, or the plan records the gap.
- TJ confines a client only where the client lets it. Each rule holds from the [core design's build step](../core.md#6-build-order) that builds that client's driver.
- Agents share your `gh` login, so TJ can't tell you from an agent by the account ([Q4](#7-open-questions)).
- It works on Linux and Windows, in a repository that selects no plugin.

---

## 5. Done when

1. A handoff of an owned item is refused however it is named, by name, `#N` or URL, in any worktree, from its session or a shell.
2. After a compaction, the next request still names the session's item and carries the standards.
3. A session is refused a wait, merge, commit or push on another item's branch, on one it filed as separate, and outside its item's worktree. The refusal names the owner and where it runs, or `tj handoff`.
4. A handoff for a standards issue sent from a tjentic worktree opens its tab in the standards repository, and its commits there work.
5. A session whose item closed is refused a second one and told to open a new tab.
6. A session that owns #187 files a follow-up: it is listed as separate work, and the session's push to the follow-up's branch is refused.
7. A fresh session in a repository with no tracked items commits and pushes a fix on its own branch, unrefused.
8. A subagent's write to another worktree changes nothing unless your approval settings allow it. Its commit and build in its own worktree work, and so does an item it files.
9. A subagent's attempt to open a pull request, handoff or subagent is refused, also inside a compound shell command.
10. The owner of an open pull request exits: within 5 minutes TJ shows the item as orphaned. An owner that registered its wait and closed its tab, with checks passing and the merge allowed, isn't.
11. A person releases an orphaned item and another session takes it. The same release from inside an agent's session is refused.
12. On a second machine, a session taking an item owned on the first is refused, naming that owner, whether it runs or is orphaned. Once a person releases it, the session is offered its branch.

---

## 6. Blast radius and level

**Full.** It changes what an agent may write and merge (control). It changes the owner record in every installation's store (shared data). A claim on the tracker is visible to other people.

---

## 7. Open questions

- [ ] **Q1. May a session that coordinates one goal run each part as a worker that owns its sub-item and pull request?** (owner: Tommy) You asked for this in [#372](https://github.com/tjentic/tjentic/issues/372); it changes G1 and G6. *Recommendation:* yes, for sub-items of the session's own goal only, each worker in its own worktree. Other work keeps a session of its own.
- [ ] **Q2. How does a claim show on the tracker, and how does it show its owner is still running?** (owner: Tommy) *Recommendation:* a draft pull request opened with the first commit, which needs no new convention and holds the branch, with TJ's status on it refreshed while the owner runs.
- [ ] **Q3. What does TJ do with an orphaned item?** (owner: Tommy) *Recommendation:* it tells you and offers to resume the owner's session, or to release the item. An owner that runs but sits idle isn't orphaned; TJ shows how long it has been idle instead. Starting another agent on its own waits for [#394](https://github.com/tjentic/tjentic/issues/394).
- [ ] **Q4. Is refusing a release from inside an agent's session enough for "only a person releases"?** (owner: Tommy) *Recommendation:* yes, as you decided for the priority requirements' allowed start: it stops mistakes, not forgery, until TJ's own view or its GitHub App gives a channel an agent's shell can't reach.
- [ ] **Q5. What links a branch to an item?** (owner: Tommy) *Recommendation:* the pull request's closing link, or before one exists, the item's number in the branch name, as `fix/265-...`. A branch with neither belongs to no item.

Sources: the linked issues and pull requests, the [plan](../../plans/migration/PLAN.md), and `tj handoff` and `watch_pull_request` on `main` at `68a6d2f`, read 23 Dec 2026.
