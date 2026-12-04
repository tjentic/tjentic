# Requirements: finished sessions close themselves, and `tj recover` reopens the rest

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026, for Tommy to accept with [#151](https://github.com/tjentic/tjentic/pull/151). These requirements were written after the design, from text it already holds, not before it. Tommy accepts them first, then the design, checked against them ([§11.1](design.md#111-awaiting-tommys-acceptance)). |
| Level | Full, proposed, by `design:levels`' blast-radius test. B1 no: removing a worktree deletes files and branches that `git revert` can't bring back. B2 yes: `tj finish`, `tj recover` and `tj status` are commands people and agents run. B3 yes: it migrates TJ's store, which installed builds read. B4 yes: it changes Azure Boards items' states without a person reviewing each one. B5 yes: it changes a harness's gates, who may finish a session and when `--abandon` is refused. The blast radius is every session TJ launches on the machine, every repository's worktrees and TJ's store. |
| Item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Design | [design.md](design.md), which holds the detail: the [problem](design.md#1-the-problem), [what could go wrong](design.md#5-what-could-go-wrong) and the [acceptance cases](cases.md) |

### In 30 seconds

- When a session's work is finished, TJ ends the session, removes its worktree and branch, and updates its tracker item: nobody by hand, and no agent asked.
- A closed tab and unfinished work are different things, and closing a tab never finishes work.
- `tj recover` reopens every unfinished session, `--open` those whose tabs were open, and `<session id>` one session, each in its recorded worktree.
- Nothing is removed that Git and GitHub don't prove finished, and any doubt keeps a worktree and says why.
- No client hooks, nothing asked of agents, and Rust only, after [#330](https://github.com/tjentic/tjentic/issues/330)'s switch.

---

## 1. Outcome

Nothing records whether a session's work is finished, nothing removes a worktree, and `tj recover` only lists conversations. TJ Agents tried asking agents and hooking clients, and failed in 20 ways, each now an [acceptance case](cases.md#1-tj-agents-failures-as-acceptance-cases).

Tommy asked, in the design's Outcome asked row and [his review](design.md#41-tommys-review-2-december-2026), his own words in quotation marks:

- **1 Dec 2026:** `tj recover` with no arguments reopens every unfinished agent session, each in its recorded worktree, in a tab of the existing terminal window. When an agent's work is finished, TJ ends that session, removes its worktree and branch, and updates the tracker item's status: nobody by hand, no agent asked.
- **2 Dec 2026:** "closed should be another thing to distinguish between active as closed tab and active session as in its not finished"; `tj recover --open` "recovers sessions that were OPEN"; "The only question is HOW it knows the session is done", as deterministically as possible.
- **4 Dec 2026:** `tj recover <session id>` reopens one session, `--search` searches, and the scope is the sessions under the current folder ([L13](design.md#4-decisions)).

---

## 2. Who it's for

- **Tommy**, who runs many agent sessions at once, reopens them after a reboot, and shouldn't clean up after them.
- **Agents working through TJ**, which shouldn't be asked to close themselves, find their own tab or remove their own worktree.

It serves the vision's [experience](../../VISION.md#2-the-experience), where you never find a conversation's folder yourself, and its [principles](../../VISION.md#3-principles): TJ controls the clients itself, a mistake TJ could prevent is TJ's gap, and deterministic work is TJ's code.

---

## 3. Goals

- Each session's tab records how it ended, and counts as closed by you only on positive evidence.
- Each session's work stays unfinished until a fact finishes it: merged, item closed, declared, abandoned, or, where no fact decides, judged.
- A finished session ends between turns.
- A worktree and its local branch are removed only on evidence Git and GitHub prove, never on which session finished: merged, unused, or recreated and unchanged. In the old sibling folders, only merged and recreated ones go.
- The tracker follows what a merged pull request declares: GitHub closes its own issues; an Azure Boards item moves to done only for `fix`, `fixes` or `fixed`, in any case, directly before `AB#<id>`, and only where the project allows it; any other finish leaves the item open, and TJ says so.
- `tj recover` reopens unfinished sessions, `--open` those whose tabs stopped while open, and `<session id>` one session, each in its recorded worktree, recreated if it has gone.

---

## 4. Non-goals

- Merging, deleting remote branches, or closing an item a merged pull request didn't declare.
- Removing worktrees outside `.worktrees/`, except merged and recreated ones in the old sibling folders.
- Tabs in tmux and Windows Terminal.
- A board or TUI of items and their sessions.

---

## 5. Constraints

- No client hooks, and nothing asked of agents.
- Never lose work: any doubt keeps a worktree and says why.
- Rust only, built after [#330](https://github.com/tjentic/tjentic/issues/330)'s switch.
- GitHub through your own `gh` login, never a bot identity.

---

## 6. Done when

Each part passes its [acceptance cases](cases.md):

- **2i:** tabs, work and outcomes are recorded; `tj finish` and `tj status` work.
- **2j:** worktrees go only on proven evidence, and a missing one is recreated.
- **2k:** the bulk forms reopen sessions in the current Kitty window, grouped by project, each reported only once confirmed; `<session id>` reopens one in the current terminal; `--list` and `--search` open nothing.
- **2l:** an Azure Boards item named by `fix`, `fixes` or `fixed`, in any case, directly before `AB#<id>` moves to done once, only where allowed.
- **3b:** a finished Codex session ends between turns, and agents get TJ's tools for worktrees, pull requests and finishing work.
- **3c:** a judged finish is recorded only where no fact decides, and never during a turn.

---

## 7. Open questions

The design's [open questions](design.md#8-open-questions) hold the recommendations.

- [ ] **Keeping session records across updates** (owner: Tommy, before 2i). Whether TJ's session and launch records are declared stable from #330's baseline, 2i included, so every part keeps them. Recommended.
- [ ] **`watch_pull_request` after 2i** (owner: Tommy, when step 3 rebuilds TJ's tools). Whether the tool stays.
- [ ] **tmux and Windows Terminal tabs** (owner: Tommy). When to support them.
- [ ] **Logout and shutdown** (owner: Tommy, before 2i's launch endings merge). Whether quitting Kitty, a logout or a shutdown would be recorded as a close.
- [ ] **Claude's screen and its turns** (owner: step 7's builder). Whether turn boundaries are reliable enough to end a Claude screen session.
