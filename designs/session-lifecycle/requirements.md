# Requirements: finished sessions close themselves, and `tj recover` reopens the rest

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026, for Tommy to accept with [#151](https://github.com/tjentic/tjentic/pull/151). These requirements were written after the design, from text it already holds, not before it. Tommy accepts them first, then the design, checked against them ([§11.1](design.md#111-awaiting-tommys-acceptance)). |
| Level | Full, proposed, by `design:levels`' blast-radius test. B1 no: removing a worktree deletes files and branches that `git revert` can't bring back. B2 yes: `tj finish`, `tj recover` and `tj status` are commands people and agents run. B3 yes: it migrates TJ's store, which installed builds read. B4 yes: it changes Azure Boards items' states without a person reviewing each one. B5 yes: it changes a harness's gates, who may finish a session and when `--abandon` is refused. The blast radius is every session TJ launches on the machine, every repository's worktrees and TJ's store. |
| Item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Design | [design.md](design.md), which holds the detail: [where each problem is fixed](design.md#1-the-problem), [what could go wrong](design.md#5-what-could-go-wrong) and the [acceptance cases](cases.md) |

### In 30 seconds

- When a session's work is finished, TJ ends the session, removes its worktree and branch, and updates its tracker item, with nobody doing it by hand and no agent asked.
- Closing a tab never finishes work, and `tj recover` reopens what is unfinished, each session in its recorded worktree.
- Nothing is removed without proof from Git and GitHub; any doubt keeps a worktree and says why.

---

## 1. Outcome

Tommy asked, in [his review](design.md#41-tommys-review-2-december-2026) and the design's Outcome asked row:

- **1 Dec 2026:** `tj recover` reopens every unfinished session in its recorded worktree; when an agent's work is finished, TJ ends the session, removes its worktree and branch, and updates the tracker item: nobody by hand, no agent asked.
- **2 Dec 2026:** a closed tab and unfinished work are different things; `tj recover --open` reopens the sessions that were open; TJ knows the work is done as deterministically as possible.
- **4 Dec 2026:** `tj recover <session id>` reopens one session, `--search` searches, and the scope is the sessions under the current folder.

The problem, with its [evidence in the design](design.md#1-the-problem):

- Nothing records whether a session's work is finished, so a merged session still shows in `tj recover` ([PR #143](https://github.com/tjentic/tjentic/pull/143)).
- A closed tab, a shutdown and a crash look the same ([`lease.py`](https://github.com/tjentic/tjentic/blob/f2d5d67/src/tjentic/sessions/lease.py)).
- Nothing removes a worktree: about 40 on 1 Dec 2026, 14 of them removed by hand.
- `tj recover` only lists conversations, and refuses one whose folder is gone ([`docs/sessions`](../../docs/sessions/README.md#find-a-past-conversation)).
- Asking agents and hooking clients failed in TJ Agents 20 ways ([cases](cases.md#1-tj-agents-failures-as-acceptance-cases)), and forced removal loses work.

---

## 2. Who it's for

- **Tommy**, who runs many sessions at once, reopens them after a reboot, and shouldn't clean up after them ([experience](../../VISION.md#2-the-experience)).
- **Agents working through TJ**, which shouldn't be asked to close themselves, find their tab or remove their worktree.

---

## 3. Goals

- A tab counts as closed by you only on positive evidence.
- Work stays unfinished until a fact finishes it: merged, item closed, declared, abandoned, or, where no fact decides, judged.
- A finished session ends between turns.
- A worktree and its branch go only on evidence Git and GitHub prove: merged, unused, or recreated and unchanged. Which session finished can change only the timing.
- The tracker follows what a merged pull request declares; any other finish leaves the item open, and TJ says so.
- `tj recover` reopens unfinished sessions, `--open` those whose tabs stopped while open, and `<session id>` one, recreating a worktree that has gone.

---

## 4. Non-goals and constraints

- No merging, no deleting remote branches, and no closing an item a merged pull request didn't declare.
- No removal outside `.worktrees/`, except merged and recreated worktrees in the old sibling folders.
- No client hooks, nothing asked of agents, no bot identity; Rust only, after [#330](https://github.com/tjentic/tjentic/issues/330)'s switch.

---

## 5. Done when

Each part passes its [acceptance cases](cases.md): 2i records tabs, work and outcomes; 2j removes worktrees only on proven evidence and recreates a missing one; 2k reopens sessions; 2l moves an Azure Boards item a merged pull request names; 3b ends a finished Codex session between turns; 3c judges only where no fact decides.

---

## 6. Open questions

Each is in the design's [open questions](design.md#8-open-questions), with its recommendation: keeping the session tables across updates, tmux and Windows Terminal tabs, what logout and shutdown record, and whether Claude's turn boundaries can end a Claude screen session.
