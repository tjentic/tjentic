# Requirements: finished sessions close themselves, and `tj recover` reopens the rest

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026, for Tommy to accept with [#151](https://github.com/tjentic/tjentic/pull/151). Written after the design, from text it already holds. |
| Level | Full, proposed: see [blast radius](#8-blast-radius-and-proposed-level) |
| Item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Design | [design.md](design.md) |

### In 30 seconds

- Nothing records whether a session's work is finished, nothing removes a worktree, and `tj recover` only lists conversations.
- Tommy asked for TJ to end finished sessions and remove their worktrees and branches, with nobody doing it by hand, and for `tj recover` to reopen the rest.
- This page states that outcome, who it is for, its goals and limits, what shows it is done, and what is still open.

---

## 1. The problem

The [design's problem table](design.md#1-the-problem) gives the evidence. In short:

- A merged session still showed in `tj recover` like unfinished work.
- A tab you closed, a shutdown and a crash looked the same.
- About 40 worktrees had built up by 1 Dec 2026, and 14 were removed by hand.
- After a reboot, each session was found and resumed by hand, one at a time.
- A handoff on 1 Dec 2026 opened its recipient in another session's worktree.

**TJ Agents' incidents.** TJ Agents tried closing sessions by asking agents, by client hooks and by cleanup scripts, and each failed. Its 20 failures are acceptance cases in [TJ Agents' failures](cases.md#1-tj-agents-failures-as-acceptance-cases), with sources pinned in the design's [sources](design.md#sources).

The plans and skills those failures come from include [verified-self-close](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/verified-self-close/GOAL.md), [merge-worktree-cleanup](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/merge-worktree-cleanup/MERGE_WORKTREE_CLEANUP_PLAN.md), [concurrent-session-close](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/concurrent-session-close/GOAL.md), [prune-worktrees](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/.agents/engineering/utility/prune-worktrees/SKILL.md) and [recover-agents](https://github.com/tj-agents/core/blob/1851c00c0e31a45a3784b7adf4aa4d5f92a03723/.agents/machine/utility/recover-agents/SKILL.md).

---

## 2. Outcome asked

As the design's Outcome asked row and [Tommy's review](design.md#41-tommys-review-2-december-2026) record them, his own words in quotation marks:

- **Tommy, 1 Dec 2026:** `tj recover` with no arguments, at a repository's root, reopens every unfinished agent session, each in its recorded worktree, each in a tab of the existing terminal window. When an agent's work is finished, TJ ends that session, removes its worktree and branch, and updates the tracker item's status: nobody by hand, no agent asked.
- **Tommy, 2 Dec 2026:** a tab's state and a session's work are two recorded facts: "closed should be another thing to distinguish between active as closed tab and active session as in its not finished". `tj recover --open` "recovers sessions that were OPEN".
- **Tommy, 2 Dec 2026:** "The only question is HOW it knows the session is done." As deterministic as possible, and where it can't be, from several things that happened, not one signal.
- **Tommy, 4 Dec 2026:** `tj recover <session id>` reopens one session and `--search` searches. The scope is the sessions under the current folder, with each covered repository's worktrees wherever they are, so a run from `~` covers every project ([L13](design.md#4-decisions)).

---

## 3. Who it's for

- **Tommy**, who runs many agent sessions at once, reopens them after a reboot, and shouldn't clean up after them.
- **Agents working through TJ**, which shouldn't be asked to close themselves, find their own tab or remove their own worktree.

**Vision lines it serves:**

- [The experience](../../VISION.md#2-the-experience): "Find which folder a conversation was in" is something you never have to do, because TJ resumes a past conversation in its recorded worktree.
- [Principles](../../VISION.md#3-principles): TJ controls the clients itself, never through hooks; a mistake TJ could prevent is a TJ gap; deterministic work is TJentic's code, not a skill.
- [What TJ never does](../../VISION.md#6-what-tj-never-does): hook into a client, or give agents a bot identity.

---

## 4. Goals

- Each launch records how its tab ended, and a tab counts as closed by you only on positive evidence.
- Each session's work is recorded as unfinished until a fact says it is finished: merged, item closed, declared, abandoned, or, where no fact decides, judged.
- A finished session ends between turns.
- A worktree and its local branch are removed only on evidence Git and GitHub prove, never on which session finished: merged, everything in it in a merged pull request; unused, its `HEAD` in the default branch with no changes; or recreated, brought back by `tj recover` and unchanged since. Under `.worktrees/` any of these applies; in the old sibling folders, merged and recreated ones only.
- The tracker follows what a merged pull request declares, as the platforms do ([L8](design.md#4-decisions)):
  - a GitHub issue closes by GitHub's own closing keyword, and TJ only reads its state;
  - an Azure Boards item moves to done only for `Fixes AB#<id>`, and only under `complete = "allow"`;
  - a declared, judged or `Refs` finish leaves the item open, and `tj status` says so once every session on it has finished.
- `tj recover` reopens unfinished sessions, `--open` the sessions whose tabs stopped while open, and `<session id>` one session, each in its recorded worktree, recreated if it has gone.

---

## 5. Non-goals

The design's [boundary](design.md#2-the-boundary) lists them. The main ones:

- Merging, which step 3's merge tool does.
- Deleting remote branches ([L7](design.md#4-decisions)).
- Closing a tracker item that a merged pull request didn't declare.
- Removing worktrees outside `.worktrees/`, except merged and recreated ones in the old sibling folders.
- Tabs in tmux and Windows Terminal, a recorded gap.
- A board or TUI of items and their sessions, which the [plan](../../plans/migration/PLAN.md#the-developers-workflow) records as later work.

---

## 6. Constraints

- **No hooks and no asking agents.** TJ controls the clients through interfaces it owns, as the [principles](../../AGENTS.md#principles) require.
- **Never lose work.** Any doubt keeps a worktree and says why, and commits found only in Git's history are saved first.
- **Rust only.** Each part is built on the Rust-only `tj` after [#330](https://github.com/tjentic/tjentic/issues/330)'s switch ([delivery](design.md#9-delivery)).
- **Your own `gh` login.** GitHub is read and changed through the developer's own `gh`, never a bot identity.

---

## 7. Done when

Each part passes its table of [acceptance cases](cases.md), which include one for each of TJ Agents' failures:

- **2i:** each launch's ending and each session's tab and work are recorded; `tj finish` and `tj status` work; finished work is found from facts, a closed GitHub issue among them, and an item left open after its sessions finished is shown.
- **2j:** a worktree and its branch are removed only through every gate, on merged, unused or recreated evidence, and a missing worktree is recreated for `tj recover`.
- **2k:** every form of `tj recover` reopens the right sessions in the current Kitty window, grouped by project, and reports each only once confirmed.
- **2l:** an Azure Boards item named by `Fixes AB#<id>` moves to done once, only under `complete = "allow"`, and a `Refs` leaves it open.
- **3b:** a finished Codex session ends between turns, and TJ's `worktree`, `pull_request` and `finish` tools work.
- **3c:** a judged finish records Judged only for an unfinished session with no pull request, no item and nothing left, and never during a turn.

---

## 8. Blast radius and proposed level

**Full**, proposed for Tommy to confirm:

- **One-way door:** removing a worktree deletes files and branches, which `git revert` can't bring back. The design's saved refs and journal bound that, but the removal itself is irreversible.
- **Vision floor:** it changes the structure of the Rust core, with two new domain modules, and adds to a store schema that installed builds depend on.
- **Writes shared data:** it writes to Azure Boards items others read.

---

## 9. Open questions

The design's [open questions](design.md#8-open-questions) hold the detail and the recommendations.

- [ ] **Declaring the session tables stable** (owner: Tommy, before 2i's store change). Whether `sessions` and `launches` are declared stable from #330's baseline, 2i included, so 2i and every later part migrate forward, keeping the rows #330's launcher has written since the switch and the records 2j decides from. Recommended.
- [ ] **`watch_pull_request` after step 2i** (owner: Tommy, decided when step 3 rebuilds TJ's tools). Whether the tool stays, and its closeout receipt retires.
- [ ] **tmux and Windows Terminal tabs** (owner: Tommy). When to add them to the `terminal` adapter.
- [ ] **What a launcher sees at logout and shutdown** (owner: Tommy, before 2i's launch endings merge). Whether quitting Kitty, a KDE logout or a shutdown would be recorded as a close.
- [ ] **Claude's screen and its turns** (owner: step 7's builder). Whether the transcript shows turn boundaries reliably enough to end a Claude screen session.
