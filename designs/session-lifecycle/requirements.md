# Requirements: finished sessions close themselves, and `tj recover` reopens the rest

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026, for Tommy to accept with [#151](https://github.com/tjentic/tjentic/pull/151). These requirements were written after the design, from text it already holds, not before it. Tommy accepts them first, then the design, checked against them ([§11.1](design.md#111-awaiting-tommys-acceptance)). |
| Level | Full, proposed, by `design:levels`' blast-radius test. B1 no: removing a worktree deletes files and branches that `git revert` can't bring back. B2 yes: `tj finish`, `tj recover` and `tj status` are commands people and agents run. B3 yes: it migrates TJ's store, which installed builds read. B4 yes: it changes Azure Boards items' states without a person reviewing each one. B5 yes: it changes a harness's gates, who may finish a session and when `--abandon` is refused. The blast radius is every session TJ launches on the machine, every repository's worktrees and TJ's store. |
| Item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Design | [design.md](design.md), which holds the detail: [where each problem is fixed](design.md#1-what-it-fixes), [what could go wrong](design.md#5-what-could-go-wrong) and the [acceptance cases](cases.md) |

### In 30 seconds

- When a session's work is finished, TJ ends the session, removes its worktree and branch, and updates its tracker item, with nobody doing it by hand and no agent asked.
- Closing a tab never finishes work, and `tj recover` reopens what is unfinished, each session in its recorded worktree.
- Nothing is removed without proof from Git and GitHub; any doubt keeps a worktree and says why.

---

## 1. Outcome

Tommy asked, on [#150](https://github.com/tjentic/tjentic/issues/150) and in [his review](design.md#41-tommys-review-2-december-2026):

- **1 Dec 2026:** `tj recover` reopens every unfinished session, each in its recorded worktree, in a tab of the existing terminal window; when an agent's work is finished, TJ ends the session, removes its worktree and branch, and updates the tracker item: nobody by hand, no agent asked.
- **2 Dec 2026:** a closed tab and unfinished work are different things; `tj recover --open` reopens the sessions that were open; TJ knows the work is done as deterministically as possible.
- **4 Dec 2026:** `tj recover <session id>` reopens one session, `--search` searches, and the scope is the sessions under the current folder, so a run from `~` covers every project.

The problem:

- Nothing records whether a session's work is finished, so a merged session still shows in `tj recover` ([PR #143](https://github.com/tjentic/tjentic/pull/143)).
- A closed tab, a shutdown and a crash look the same ([`lease.py`](https://github.com/tjentic/tjentic/blob/f2d5d67/src/tjentic/sessions/lease.py)).
- Nothing removes a worktree: about 40 on 1 Dec 2026, of which 14 were merged and idle, and removed by hand.
- `tj recover` only lists conversations, and refuses one whose folder is gone ([`docs/sessions`](../../docs/sessions/README.md#find-a-past-conversation)).
- Asking agents and hooking clients failed in TJ Agents 20 ways ([cases](cases.md#1-tj-agents-failures-as-acceptance-cases)), and forced removal loses work ([other tools](design.md#11-what-other-tools-do)).

---

## 2. Who it's for

- **Tommy**, who runs many sessions at once, reopens them after a reboot, and shouldn't clean up after them ([experience](../../VISION.md#2-the-experience)).
- **Agents working through TJ**, which shouldn't be asked to close themselves, find their tab or remove their worktree.

---

## 3. Goals

- Finished work is found from facts TJ reads, never on the working agent's word alone; a confined judge with no tools may decide when no fact does ([L14](design.md#4-decisions)). A finished session ends without anyone by hand.
- Cleanup removes only what Git and GitHub prove finished; which session finished changes only the timing.
- The tracker follows what a merged pull request declares; any other finish leaves the item open, and TJ says so.

---

## 4. Non-goals and constraints

- No merging, no deleting remote branches, and no closing an item a merged pull request didn't declare.
- No removal outside `.worktrees/`, except merged and recreated worktrees in the old sibling folders.
- No client hooks, nothing asked of agents, no bot identity; Rust only, after [#330](https://github.com/tjentic/tjentic/issues/330)'s switch.

---

## 5. Done when

Each line is checked by at least one [acceptance case](cases.md), which names it.

- **D1:** each launch records how its tab ended, and only positive evidence records a tab as closed by you.
- **D2:** a session's work stays unfinished until it merges, its item closes, or it is declared, abandoned or, from 3c, judged, and `tj status` shows each session's work and why.
- **D3:** `tj finish` declares, abandons or releases a hold only after its checks, and otherwise refuses, naming the reason.
- **D4:** a worktree and its branch go only on merged, unused or recreated evidence that passes every gate, with refs saved; anything in doubt is kept, with its reason.
- **D5:** a missing worktree is recreated from its removal journal, and its session reopens there.
- **D6:** `tj recover` reopens unfinished sessions, `--open` those open when they stopped and `<session id>` one, each in its recorded worktree and reported once confirmed; `--list` and `--search` open nothing.
- **D7:** an Azure Boards item a merged pull request names moves once, only where the project allows it.
- **D8:** a finished Codex session ends between turns, after a minute of quiet and never while its tab is in front of you, and agents get TJ's tools for worktrees, pull requests and finishing.
- **D9:** a judged finish is recorded only where no fact decides, from a fresh look and never during a turn.

---

## 6. Open questions

Each is in the design's [open questions](design.md#8-open-questions), with its recommendation.

- [ ] **The session tables' stability** (owner: Tommy, before 2i's store change): whether they are declared stable, so no part resets them.
- [ ] **tmux and Windows Terminal tabs** (owner: Tommy): when to support them.
- [ ] **Logout and shutdown** (owner: Tommy, before 2i's launch endings merge): whether quitting Kitty, a logout or a shutdown would be recorded as a close.
- [ ] **Claude's turn boundaries** (owner: step 7's builder): whether they are reliable enough to end a Claude screen session.
