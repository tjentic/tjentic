# Requirements: finished sessions close themselves, and `tj recover` reopens the rest

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026, for Tommy to accept with [#151](https://github.com/tjentic/tjentic/pull/151), before the design ([§11.1](design.md#111-awaiting-tommys-acceptance)) |
| Level | Full: removal deletes what `git revert` can't restore, and it changes commands, TJ's store, Azure items and a harness's gates |
| Item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Design | [design.md](design.md), with the [acceptance cases](cases.md) |

### In 30 seconds

- When a session's work is finished, TJ ends the session, removes its worktree and branch, and updates its tracker item, with nobody doing it by hand and no agent asked.
- Closing a tab never finishes work, and `tj recover` reopens what is unfinished, each session in its recorded worktree.
- Nothing is removed without proof from Git and GitHub; any doubt keeps a worktree and says why.

---

## 1. Outcome and problem

Tommy asked, on [#150](https://github.com/tjentic/tjentic/issues/150) and in [his review](design.md#41-tommys-review-2-december-2026):

- **1 Dec 2026:** `tj recover` reopens every unfinished session in its recorded worktree.
- **2 Dec:** a closed tab and unfinished work are different things, and `--open` reopens the sessions that were open.
- **4 Dec:** `tj recover <session id>` reopens one from any folder, and the other forms cover the sessions under the current folder.

Today nothing records whether work is finished ([PR #143](https://github.com/tjentic/tjentic/pull/143)), a closed tab, a shutdown and a crash look the same, about 40 worktrees had piled up by 1 Dec, and TJ Agents' hooks and requests to agents failed in [20 ways](cases.md#1-tj-agents-failures-as-acceptance-cases).

---

## 2. Who it's for

- **Tommy**, who runs many sessions at once, reopens them after a reboot, and shouldn't clean up after them ([experience](../../VISION.md#2-the-experience)).
- **Agents working through TJ**, which shouldn't be asked to close themselves, find their tab or remove their worktree.

---

## 3. Goals, non-goals and constraints

- Finished work is found from facts TJ reads, never on the working agent's word alone; a confined judge may decide when no fact does ([L14](design.md#4-decisions)).
- Cleanup removes only what Git and GitHub prove finished, and only under `.worktrees/`, or merged and recreated worktrees in the old sibling folders.
- The tracker follows what a merged pull request declares. The session lifecycle itself never merges, deletes remote branches or closes an item no merge declared; TJ's merge tool is step 3's.
- No client hooks, nothing asked of agents, no bot identity; Rust only, after [#330](https://github.com/tjentic/tjentic/issues/330)'s switch.

---

## 4. Done when

Each line is checked by at least one [acceptance case](cases.md), which names it.

- **D1:** each launch records how its tab ended; only positive evidence makes a tab closed by you.
- **D2:** work stays unfinished until it merges, its items close, or it is declared, abandoned or, from 3c, judged; `tj status` shows why.
- **D3:** `tj finish` acts only after its checks, and otherwise refuses with the reason.
- **D4:** a worktree and its branch go only on evidence that passes every gate, with refs saved; doubt keeps it.
- **D5:** a missing worktree is recreated from its removal journal, and its session reopens there.
- **D6:** `tj recover`, `--open` and `<session id>` reopen in recorded worktrees; `--list` and `--search` open nothing.
- **D7:** an Azure Boards item a merged pull request names moves once, only where the project allows it.
- **D8:** a finished Codex session ends between turns, never while its tab is in front of you where TJ can tell (Kitty, tmux), and where it can't, only when the tab closes or you run `tj finish`; agents get TJ's worktree, pull request and finish tools.
- **D9:** a judged finish is recorded only where no fact decides, never during a turn.

---

## 5. Open questions

Each is in the design's [open questions](design.md#8-open-questions), with its recommendation.

- [ ] **A forward-only store from 2i** (Tommy, before 2i's store change): no baseline reset again. 2j removes nothing until yes.
- [ ] **tmux and Windows Terminal tabs** (Tommy): when to support them.
- [ ] **Logout and shutdown** (Tommy, before 2i's launch endings merge): whether they would be recorded as a close.
- [ ] **Claude's turn boundaries** (step 7's builder): reliable enough to end a Claude screen session?
