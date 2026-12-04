# Finished sessions close themselves, and `tj recover` reopens the rest

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026, for Tommy to accept with [#151](https://github.com/tjentic/tjentic/pull/151): what awaits his acceptance is in [one list](#111-awaiting-tommys-acceptance), and how the design got here is in the [change log](#11-status-and-change-log). |
| Item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Requirements | [requirements.md](requirements.md): the problem and the outcome Tommy asked for, proposed for his acceptance with this design |
| Level | Full, proposed. A one-way door: removing a worktree deletes files and branches, which `git revert` can't bring back, bounded by saved refs and the journal. It changes the structure of the Rust core, with two new domain modules, and adds to a store schema installed builds depend on. It writes to Azure Boards items others read. |
| Scope | What TJ records about a session's tab and its work, how TJ learns the work is finished, ending a finished session, removing worktrees and branches, completing tracker items, and `tj recover` |
| Build | New parts [2i](../core.md#step-2i-finished-work), [2j](../core.md#step-2j-worktree-removal), [2k](../core.md#step-2k-tj-recover-reopens-sessions-by-work-tab-or-id) and [2l](../core.md#step-2l-azure-boards-items) of the core design's step 2, and [3b](../core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool) and [3c](../core.md#step-3c-a-judged-finish-when-no-fact-decides) after step 3, with cases carried into steps 5, 7 and 9. TJ is Rust only from [#330](https://github.com/tjentic/tjentic/issues/330), so each part is Rust, built after #330's switch ([delivery](#9-delivery)). |
| Supersedes | The `tj recover --resume` row of the [self-update design's commands that check first](../self-update.md#21-commands-that-check-first): every form of `tj recover` that reopens a session checks first, and `--list` and `--search` don't ([`tj recover`](recovery.md#1-tj-recover)). It isn't edited. Its D5, D8 and D11 are superseded separately, by #330's design, whose ["Departs from" row](../rust-only/design.md) marks them. |
| Sub-designs | [A session's tab and its work](tabs-and-work.md), [removing a worktree](removal.md), [`tj recover`](recovery.md), [acceptance cases](cases.md), [design checklists](checklists.md) and [the options behind each decision](decisions.md) |
| Code read | `main` at [`28d519a`](https://github.com/tjentic/tjentic/commit/28d519a), 1 Dec 2026, and again at [`f2d5d67`](https://github.com/tjentic/tjentic/commit/f2d5d67), 2 Dec 2026, for the launcher's ending and the session store. The Python launcher it read is deleted by #330's switch, so its links are pinned to that commit. |
| Standards followed | The marketplace's pins on 2 Dec 2026: `dev-standards@08fd926`, `rust-standards@7671982` (Rust and Diesel), `documentation-standards@9be7801`, `agent-standards@42d7fba`, `personal-standards@886131b`, `github-standards@a29436f` |

### In 30 seconds

- **TJ records two facts about every session: its tab and its work.**
  - Each launch records how its tab ended: you closed it, TJ ended it, or it stopped while open, as at a shutdown, a crash or a killed process.
  - A closed tab is recorded only when the session process saw you quit with its terminal still up, or saw that one tab hang up while the terminal ran on and nothing was logging out or shutting down. Everything else counts as stopped while open, so a mistake brings a tab back rather than losing one.
  - A session's work is unfinished until an outcome holds, whatever happens to its tab.
- **TJ learns that work is finished from facts, never from one signal.**
  - **Declared:** by `tj finish`, which in a session's own tab needs no ID, or by TJ's `finish` tool. Both refuse while anything blocking is left. Only `tj finish <session id> --abandon`, run outside every TJ session, gives work up, recorded as Abandoned ([L15](#4-decisions)).
  - **Merged or item closed:** a pull request that is the session's merges, or its item closes, and nothing of its work is left anywhere else.
  - **Which pull requests:** those the session records through TJ's own tools as it opens them. Where no tool recorded one, TJ links it only when four independent sources agree: TJ's launch records, the worktree's Git `HEAD` log, the commit itself and GitHub.
  - **Judged:** where no fact can decide, for an unfinished session with no pull request, no item and nothing left, a short confined review TJ runs judges whether the work is done, from step 3c. It never overrides a fact, a Codex session is judged only if you opt in, and `tj recover <session id>` undoes a wrong call ([L14](#4-decisions)).
- **A finished session ends between turns, then its worktree goes.**
  - TJ waits for the turn to end and a minute of quiet, and never ends a session whose tab is in front of you. It ends the client and exits, and the terminal closes the tab.
  - Only then does the background runtime remove the worktree and its local branch: one under `.worktrees/`, or a merged or recreated one in an old sibling folder. It checks eleven gates, and checks them again just before it removes anything.
  - Commits found only in Git's history are saved first, and any doubt keeps the worktree and says why. It never touches the primary checkout, any other worktree outside those folders, a locked one, or one that holds another repository.
  - A removal always rests on [evidence](removal.md#2-evidence-that-permits-removal) Git and GitHub prove, that the worktree is merged, unused or recreated and unchanged. Which session finished can change only the timing: unused evidence skips the day's wait, and the quiet hour is waived for a session finished by that merge.
- **`tj recover` reopens every unfinished session, and `tj recover --open` every session whose tab stopped while open, untracked ones included, except work already finished.**
  - Each covers the sessions under the current folder, and each covered repository's worktrees wherever they are: from a project's folder that project, from `~` every project.
  - Each first asks GitHub, a repository at a time, what finished while TJ wasn't running, then reopens the sessions at once, grouped by project, each in its recorded worktree, in new tabs of the current Kitty window. A worktree that has gone is recreated.
  - It reports a session reopened only once its client has run a few seconds.
  - `tj recover <session id>` reopens one session, finished or not, `--list` lists the unfinished work and `--search` searches, opening nothing ([L13](#4-decisions)).
- **Six parts build it:** 2i, a session's tab and work; 2j, worktree removal; 2k, `tj recover` reopening; 2l, Azure Boards items; 3b, ending finished sessions with the Codex driver, and TJ's `worktree`, `pull_request` and `finish` tools; 3c, the judged finish. Each has acceptance cases, including one for each of TJ Agents' failures.

---

## 1. What it fixes

The problem and the outcome Tommy asked for are in the [requirements](requirements.md#1-outcome). Where this design fixes each problem:

| Problem | Fixed by |
| --- | --- |
| Nothing records whether a session's work is finished | [How TJ learns the work is finished](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) |
| Every launch ends `closed`, and one killed outright records nothing | [A session's tab](tabs-and-work.md#1-a-sessions-tab-and-its-work) |
| A merge changes nothing about the session or its worktree | [Watching for it](tabs-and-work.md#3-watching-for-it) |
| Nothing removes a worktree | [Removing a worktree](removal.md) |
| Nothing ties a pull request to one session's work | [Which pull requests are the session's](tabs-and-work.md#21-which-pull-requests-are-the-sessions) |
| `tj recover` only lists conversations | [`tj recover`](recovery.md#1-tj-recover) |
| No launch records its tab | TJ never needs to: [ending a finished session](tabs-and-work.md#4-ending-a-finished-session) |

### 1.1 What other tools do

| Tool | What TJ takes from it | What TJ avoids |
| --- | --- | --- |
| [T3 Code](https://github.com/pingdotgg/t3code/blob/891bf1afa356ce994e3d81f6cb05a7979c72ac38/apps/server/src/storageCleanup.ts#L298-L318) | Merged only at a known head; checking everything again under a lease; overriding `showUntrackedFiles` ([`worktreeRemoval.ts`](https://github.com/pingdotgg/t3code/blob/891bf1afa356ce994e3d81f6cb05a7979c72ac38/apps/server/src/vcs/worktreeRemoval.ts#L50-L230)); rebuilding a missing worktree from its branch | Manual thread delete discarding changes ([#37769](https://github.com/pingdotgg/t3code/issues/37769)) |
| [Klaus](https://github.com/patflynn/klaus/blob/388535b350d65bf208ff3ef3db407b55fb40caef/internal/integration/git_checker.go#L30-L57) | Unknown is never gone; a reason printed for each decision | `worktree remove --force` and `branch -D` with no checks |
| Claude Code ([docs](https://code.claude.com/docs/en/worktrees.md)) | Locking a worktree while a session uses it | Reporting "removed" with the folder still there ([#69802](https://github.com/anthropics/claude-code/issues/69802)) |
| [vibe-kanban](https://github.com/BloopAI/vibe-kanban/blob/85f224ca8c2b5789f9f0c3a0e0478407a143dad7/crates/worktree-manager/src/worktree_manager.rs#L511-L519) | Sweeping only a folder the tool owns | Removing by age |
| [worktrunk](https://github.com/max-sixty/worktrunk/blob/00913fa6c4f5d61cd2ce577929489514c6728f6b/docs/src/content/docs/remove.md#L53-L111) | Separate refusals for changes and for unmerged commits; saving before destroying | |
| [claude-squad](https://github.com/smtg-ai/claude-squad/blob/070eb9387cda2be2e64aa1a32ee81be160c457a1/session/git/worktree_ops.go#L205-L220), [ccmanager](https://github.com/kbwo/ccmanager/blob/b0948dd25b41511d67c2b0db386082d21a9fdfbd/src/services/worktreeService.ts#L1316-L1405), [Crystal](https://github.com/stravu/crystal/blob/1e18e0bc981225f75b5226f82a300fa741970c6f/main/src/services/worktreeManager.ts#L178-L209) | | Matching a branch by substring; forced removal |

---

## 2. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| How each launch's tab ended, and so each session's tab | Merging, which [step 3](../core.md#63-step-3-codex-driver-and-relay)'s merge tool does | GitHub, through your `gh`: pull requests by branch, issue state, rulesets |
| Each session's work, which pull requests are its own, and how it finished | Deleting remote branches ([L7](#4-decisions)) | Azure Boards: work item state and the states of its type |
| Watching pull requests and items | Moving an item to In Review when its pull request opens, which [`dev:work-items`](#sources) asks of agents today: deterministic, so TJ's to take over, recorded in the [plan](../../plans/migration/PLAN.md#tracker-item-creation) | Git |
| Ending a finished session between turns | Ending a subagent, which `close_agent` does in [step 5](../core.md#65-step-5-delegation-on-codex-and-tj-open) | The process table, and logind on Linux |
| Removing worktrees and local branches | Worktrees outside `.worktrees/`, which are reported and never removed, except, in the old `<checkout>.worktrees/` sibling folders, merged ones timed by [the evidence](removal.md#2-evidence-that-permits-removal) and ones `tj recover` recreated there | Kitty's remote control |
| Completing Azure Boards items ([L8](#4-decisions)) | Tabs in tmux and Windows Terminal, a recorded gap | The store, and each session process over the runtime's socket |
| Every form of `tj recover`, `tj finish`, and the records [#318](https://github.com/tjentic/tjentic/issues/318)'s `tj status` shows | Sessions recorded before step 2i, which `tj recover --search` finds and only `tj recover <session id>` reopens ([L10](#4-decisions)) | Git's `HEAD` log of each worktree under `.worktrees/` |
| TJ's `worktree`, `pull_request` and `finish` tools | Processes that escape with `setsid`, the cgroup gap the [core design](../core.md#the-terminal-process-groups-and-ending-a-session) already records | |
| | `tj status` itself, its command and output, which [#318](https://github.com/tjentic/tjentic/issues/318) builds ([#328's design](https://github.com/tjentic/tjentic/blob/e8a96f05c6e819f98944119394d12b9f0e2f88ec/designs/tj-status/design.md)) | |
| | A board or TUI of items and their sessions, which the [plan](../../plans/migration/PLAN.md#the-developers-workflow) records as later work | |

This page uses the commands of the one Rust `tj` that [#330](https://github.com/tjentic/tjentic/issues/330) makes. There is no `tj-listener` and no Python launcher in what it describes.

---

## 3. The plan

The plan is split into sub-designs, each owning one part of the mechanism. This section says what each holds.

| Sub-design | What it owns | Built in |
| --- | --- | --- |
| [A session's tab and its work](tabs-and-work.md) | How each launch's tab ended, a session's work, how TJ learns it is finished, watching GitHub, ending a finished session, completing the tracker item | 2i, 2l, 3b |
| [Removing a worktree](removal.md) | The evidence and eleven gates that permit a removal, the journal, saved refs and kept worktrees | 2j |
| [`tj recover`, and where worktrees come from](recovery.md) | Every form of `tj recover`, restoring and recreating missing worktrees, TJ's `worktree` and `pull_request` tools, and what you see | 2k, 3b |
| [Acceptance cases](cases.md) | Every case, in the earliest part that can pass it, and TJ Agents' failures | Each part |
| [Design checklists](checklists.md) | The Rust and Diesel checklist answers | Each part |
| [The options behind each decision](decisions.md) | The options considered for L1 to L15, which was chosen and what was given up | — |

### 3.1 A session's tab and its work

TJ records how each launch's tab ended, apart from whether the session's work is finished.

- A tab counts as closed by you only on positive evidence, and closing a tab never finishes work.
- A new Codex launch binds its thread while Codex runs, which narrows, but doesn't close, the window in which a hangup or a killed launcher leaves a session that had a turn unbound.

Detail: [a session's tab and its work](tabs-and-work.md#1-a-sessions-tab-and-its-work).

### 3.2 How TJ learns the work is finished

Work finishes by a declaration, the merge of the session's own pull requests, or the close of its item.

- **What is left:** blocking items, such as an open pull request or unmerged commits in a worktree under `.worktrees/`, refuse a declaration; what is left in a checkout outside `.worktrees/` is listed. Automatic outcomes wait on both.
- **Whose pull requests:** a pull request is the session's when TJ's tools recorded it, or when four independent sources agree.
- **`tj finish`** in a session's tab finishes that session, with the same checks as the `finish` tool ([L15](#4-decisions)).
- **Judged:** from step 3c, an unfinished session no fact can finish is judged by a short confined review TJ runs, after the facts and the agent's `finish` tool ([L14](#4-decisions)).

Detail: [how TJ learns the work is finished](tabs-and-work.md#2-how-tj-learns-the-work-is-finished).

### 3.3 Watching for it

The background runtime asks GitHub once per repository at each look, and stays running while any removal waits, including one waiting out its quiet hour or quiet day, and while a tracker transition is pending. Detail: [watching for it](tabs-and-work.md#3-watching-for-it).

### 3.4 Ending a finished session

The session process ends a finished session between turns, after a minute of quiet, never while its tab is in front, and the terminal closes the tab. Detail: [ending a finished session](tabs-and-work.md#4-ending-a-finished-session).

### 3.5 Removing a worktree

The runtime removes a worktree only when Git and GitHub prove everything in it is merged or in the default branch, through eleven gates checked twice, saving history-only commits first. Detail: [removing a worktree](removal.md).

### 3.6 Completing the tracker item

GitHub closes its own issues; on Azure Boards TJ applies the Azure Boards app's default rule under `complete = "allow"`. Detail: [completing the tracker item](tabs-and-work.md#5-completing-the-tracker-item).

### 3.7 `tj recover`

`tj recover` reopens the unfinished work under the current folder, `tj recover --open` the tabs there that stopped while open, and `tj recover <session id>` one session; `--list` and `--search` open nothing ([L13](#4-decisions)). Each covered repository's worktrees count wherever they are, and each repository keeps its own lock and forge look. Detail: [`tj recover`](recovery.md#1-tj-recover).

### 3.8 Where a session's worktree and pull requests come from

From step 3b, TJ's `worktree` and `pull_request` tools record where a session works and which pull requests it opened. Detail: [where they come from](recovery.md#2-where-a-sessions-worktree-and-pull-requests-come-from).

### 3.9 What you see

Examples of what `tj recover` and its other forms print are in [what you see](recovery.md#3-what-you-see). `tj status` is [#318](https://github.com/tjentic/tjentic/issues/318)'s: it owns the command and its output, in [#328's design](https://github.com/tjentic/tjentic/blob/e8a96f05c6e819f98944119394d12b9f0e2f88ec/designs/tj-status/design.md), and 2i and 2j give it the lifecycle's records.


---

## 4. Decisions

Each decision's options, and why one was chosen, are in [the options behind each decision](decisions.md).

| # | Decision | Outcome | Status |
| --- | --- | --- | --- |
| [L1](decisions.md#1-l1-how-does-tj-learn-a-sessions-work-is-finished) | How TJ learns a session's work is finished | **Recommended:** outcomes from TJ's commands, GitHub and the tracker. A pull request is the session's when TJ's tools recorded it, or when four independent sources agree. Nothing may be left for an automatic outcome, and nothing blocking for a declaration, whoever declares ([L15](#4-decisions)). | Decided by Tommy, 3 Dec 2026; changed on 4 Dec 2026 by L15, so a declaration is checked whoever makes it, pending his acceptance |
| [L2](decisions.md#2-l2-what-does-a-tab-record-and-what-does-tj-recover-reopen) | What a tab records, and what `tj recover` reopens | **Recommended:** the tab recorded apart from the work, closed only on positive evidence; `tj recover` reopens unfinished work, and `tj recover --open` tabs that stopped while open. The other forms of `tj recover` are [L13](#4-decisions)'s. | Decided by Tommy, 3 Dec 2026 |
| [L3](decisions.md#3-l3-which-worktrees-does-tj-remove-and-how) | Which worktrees TJ removes, and how | Under `.worktrees/`, and merged or recreated ones in the old sibling folders, through eleven gates, saving history-only commits first, never with `--force` except to finish its own journalled removal | Decided by this design |
| [L4](decisions.md#4-l4-a-session-that-never-opens-a-pull-request) | A session that never opens a pull request | **Recommended:** TJ's `finish` tool, with checks: anything blocking refuses it, and what is left outside `.worktrees/` is listed. `tj finish` makes the same checks ([L15](#4-decisions)). | Decided by Tommy, 2 Dec 2026; its changed checks on 3 Dec 2026; changed on 4 Dec 2026 by L15, which splits what is left into blocking and listed parts and applies the checks to `tj finish`, pending his acceptance |
| [L5](decisions.md#5-l5-how-does-a-finished-session-end) | How a finished session ends | **Recommended:** between turns, after a minute of quiet, never while its tab is in front, and a turn you type holds it until you close the tab or run `tj finish` | Decided by Tommy, 2 Dec 2026; `tj finish` releasing the hold, and still waiting for a safe point, added on 4 Dec 2026 by L15, pending his acceptance |
| [L6](decisions.md#6-l6-a-missing-worktree-at-tj-recover) | A missing worktree at `tj recover` | **Recommended:** recreate it and say so | Decided by Tommy, 2 Dec 2026 |
| [L7](decisions.md#7-l7-remote-branches) | Remote branches | **Recommended:** turn on GitHub's "Automatically delete head branches" on the tjentic repositories; TJ deletes only local branches | Decided by Tommy, 2 Dec 2026 |
| [L8](decisions.md#8-l8-tracker-items) | Tracker items | **Recommended:** GitHub's own closing; on Azure Boards the app's default rule, with `complete = "allow"` | Decided by Tommy, 2 Dec 2026 |
| [L9](decisions.md#9-l9-where-it-goes-in-the-build-order) | Where it goes in the build order | **Recommended:** 2i, 2j, 2k and 2l in step 2, and 3b after step 3 | Decided by Tommy, 2 Dec 2026; what 2i and 3b build follows L2 and L12. Changed on 4 Dec 2026, for Tommy to accept: 2k's first pull requests merge before 2j, restoring in place and recreating nothing, and 2j then adds recreation; every part is built after #330's switch |
| [L10](decisions.md#10-l10-sessions-recorded-before-step-2i) | Sessions recorded before step 2i | Unknown: found by `tj recover --search`, reopened only by ID, never by themselves, tracked once resumed | Decided by this design |
| [L11](decisions.md#11-l11-ignored-files-in-a-worktree) | Ignored files in a worktree | **Recommended:** caches and the project's `disposable` patterns go; anything else ignored keeps the worktree | Decided by Tommy, 2 Dec 2026 |
| [L12](decisions.md#12-l12-recording-a-sessions-pull-requests) | Recording a session's pull requests | **Recommended:** TJ's `pull_request` tool, from step 3b for Codex and step 7 for Claude, records each pull request for its session, and `gh pr create` is disallowed once it exists | Decided by Tommy, 3 Dec 2026 |
| [L13](decisions.md#13-l13-tj-recovers-forms-for-one-session-listing-and-search) | `tj recover`'s forms for one session, listing and search | `tj recover <session id>` reopens one session by ID, and by tab name once [#310](https://github.com/tjentic/tjentic/issues/310) names tabs; `--list` lists unfinished work; `--search TEXT` searches; `--resume` is gone, at #330's switch, which also builds the ID and `--search` forms. The bulk forms, `--list` and `--search` cover the sessions under the current folder, with each covered repository's worktrees wherever they are, grouped by project; there is no `--project` or `--all` | Decided by Tommy, 4 Dec 2026 |
| [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) | A judged finish when no fact decides | For an Unfinished session, never an Untracked or Unknown one, with no pull request, no item and nothing left, a short confined review TJ runs at idle, with no tools and its inputs read-only, against a selected plugin's "finished" convention or TJ's default, answers `done`, `not_done` or `unclear`; on `done`, unless a newer look changed the session's work, the session's turn count, `turn_seq`, has changed since the review's inputs were taken, or a turn is in progress, TJ records Judged and ends the session as for any outcome; anything else keeps it open; facts, then the agent's `finish` tool, then the judgement, then you; `tj recover <session id>` undoes it, and it isn't judged again until a turn you type ends. Built in step 3c. | Decided by Tommy, 4 Dec 2026; confinement, eligibility, the check as it records, the withdrawal marker and judging Codex only on opt-in added for him to accept |
| [L15](decisions.md#15-l15-tj-finish-with-no-argument) | `tj finish` with no argument | Finishes the session it runs in, found as the nearest running launch's launcher among its parent processes, by process ID and start time; refuses outside a TJ session; an ID still finishes another. Every `tj finish` that records a declaration or ends a session makes L4's checks, whoever runs it. On a finished session still running, held by a typed turn or resumed to read, it takes a fresh look, makes the checks and releases the hold, and the session ends at L5's safe point, so `! tj finish` in the tab in front ends it once you move away. Every `tj finish` that records or releases ends the session at L5's safe point, never sooner. Only `tj finish <session id> --abandon`, refused under any running TJ launcher, finishes with blocking work left; an agent may finish only its own session, and where the ancestry can't be read every form refuses | Decided by Tommy, 4 Dec 2026; the checks and `--abandon` added for him to accept |

### 4.1 Tommy's review, 2 December 2026

Tommy read the decisions on 2 Dec 2026.

**Accepted:**
- L4, L5, L7, L8, L9 and L11, as recommended: "yeah that all seems good".
- L6, as recommended: "if you can recover then do that". A worktree's commits live on its branch, not in the folder, so recreating the folder from the branch gets them back. Only uncommitted changes go with the folder, and TJ says so.
- The old sibling folder, as recommended: "were getting rid of the old .worktree". Worktrees always go under `<repository>/.worktrees/`, as `dev:branching` already requires.

**Reopened, for the next revision:**
- **L2. A tab's state and a session's work are two facts.** Record both: whether the session's tab is open or was closed, and whether its work is finished. Closing a tab by hand is recorded, not guessed: "closed should be another thing to distinguish between active as closed tab and active session as in its not finished". Add `tj recover --open`, which "recovers sessions that were OPEN" when they stopped, such as at a shutdown or a crash. The revision settles what `tj recover` without `--open` reopens. The session store needs a migration for the new states.
- **How TJ learns a session is finished.** "The only question is HOW it knows the session is done."
  - Make that determination as deterministic as possible.
  - Where a fact can't be deterministic, use the best evidence available by looking at several things that happened, not one signal.
  - TJ Agents' research may give ideas, but don't rely on it.
  - A session that never opened a pull request but whose agent knows the work is done is covered by L4's `finish` tool.

**Answered in this revision, 2 Dec 2026:**

- The tab and the work, in [a session's tab and its work](tabs-and-work.md#1-a-sessions-tab-and-its-work).
- The two forms of `tj recover`, in [`tj recover`](recovery.md#1-tj-recover), and their choices in L2.
- How TJ learns that work is finished, in [how TJ learns the work is finished](tabs-and-work.md#2-how-tj-learns-the-work-is-finished), with L1 and the new L12.
- The store's tables, in the [Rust checklist](checklists.md#1-rust)'s storage list.

**Accepted, 3 Dec 2026:** L1, L2, L12 and L4's changed checks, as recommended ("just get on with all of this", [recorded on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7389813370)). Earlier that day he asked for "at least tj recover that loads up all unfinished work and tj recover --open opening all previously opened stuff".

**Later, outside this design:** a TUI that lists work items, their status, and the agents and sessions on each. Selecting an item lists its agents, and a session can be closed from the TUI or by a command. The [plan](../../plans/migration/PLAN.md) records it.

---

## 5. What could go wrong

| Risk | What is done about it |
| --- | --- |
| Removal destroys work | The eleven gates, checked again just before Git runs; Git's own check after TJ's; untracked files counted whatever the repository's configuration says; hidden index flags, nested repositories and uncached ignored files refused; commits only history reaches saved as refs; `--force` only for a removal that can hold nothing new. Each has a case. |
| A session finishes by someone else's merge | A merge finishes only a session whose pull request it is: recorded by TJ's tools, or carrying a commit the session made while it was alone in its worktree, from that worktree's branch. A wrong finish only ends a session early, and `tj recover <session id>` brings it back. |
| An agent finishes another session | An agent's `tj finish` may name only the session whose launcher it is under; any other, finished or not, is refused with `NotOwnSession`. From your own terminal you may name any session; from a session's tab between turns, only that session ([L15](decisions.md#15-l15-tj-finish-with-no-argument)) |
| TJ ends the wrong session or process | It ends only process groups it started, by the launch's record and start time ([step 2g](../core.md#step-2g-process-groups-and-the-terminal)), never by a pattern and never a tab it didn't open |
| A session ends while you use it | Between turns only, after a minute of quiet, never while its tab is in front on Kitty, and a turn you type holds it until you close the tab or run `tj finish`, which releases the hold and still waits for those. Left: a draft in a background tab, or any tab outside Kitty. The conversation is never lost, and resumes with `tj recover <session id>`, in a recreated worktree if TJ removed it. |
| A merge is misread | The pull request's head compared, not ancestry of `main`; forks filtered by GitHub's repository ID; any fact not read means keep |
| Two sessions in one worktree | Each is finished by its own commits and recorded pull requests. Commits made while both were in it are shared commits: they link no pull request, and each session that was there is unfinished until they are merged. |
| A closed tab misread | A tab counts as closed only on a quit with the terminal still up, or a hangup with four facts agreeing; anything else counts as stopped while open, so the worst case is a tab `--open` reopens that you close again |
| Load on GitHub and Azure | One request per repository and per tracker on each look, on the existing backoff; no request per session |
| Rate limit or `gh` signed out | Nothing finishes and nothing is removed. `tj status` says when TJ last looked and why it couldn't. |
| Alerting | Kept worktrees show their reason in `tj status`. An unexpected Git or forge error becomes a `Report` ([step 2d](../core.md#step-2d-reports)) once, not on every look. |
| Unknown subscribers | Closing a GitHub issue is GitHub's own notification. An Azure transition notifies the item's followers as the Azure Boards app would. Nothing subscribes to a local branch. Someone's terminal open in a worktree is gate 6. |
| Readiness of what depends on it | `tj recover` relies on 2i's work. Restoring registered worktrees in place, and reporting the rest, doesn't need 2j; recreating from 2j's journal comes with 2j. Ending sessions relies on the drivers' turn events, so each client gets it with its driver. Claude's screen has no turn events of its own until step 7 reads its transcript, so Claude sessions are ended for you only from then. |
| Re-runs and partial failure | Watching is idempotent. A removal resumes from its journal and records nothing as removed until it is. One Git refuses for any reason but a process TJ can name is kept as stuck and reported once, so it neither loops nor keeps the runtime running. A tracker write reads the state first. Deleting a branch already gone is done. |
| Two runtimes | One runtime per state folder ([step 2f](../core.md#starting-and-stopping-the-runtime)), and only the runtime removes. A sweep holds `<git-common-dir>/tjentic-removal.lock`, so two runtimes with different state folders never remove in one repository at once, and a runtime removes only worktrees its own store recorded, so a scratch-state runtime keeps a real repository's worktrees ([removal](removal.md#1-when)) |
| Windows | A folder some process holds can't be deleted. If TJ can name the process, the removal waits for it; otherwise it is kept as stuck. Nothing records it as removed. Long paths and links inside are cases. |
| You remove a worktree yourself meanwhile | The folder is gone and Git forgets it, so TJ records it gone. Links already found stay recorded, and an unfinished session that was in it is reopened in a recreated worktree ([L6](#4-decisions)), which starts a new `HEAD` log. |
| An agent tidies up after its merge, as `dev:pull-requests` says | Moving back to the default branch counts as holding nothing; deleting the branch or the worktree leaves TJ less to do. The clause is proposed for removal once 2j ships ([delivery](#9-delivery)). |
| A judged finish ends unfinished work, or the transcript steers the review | Only Unfinished sessions with no pull request, no item and nothing left are judged, and Judged isn't recorded if a newer look changed the session's work, or if the session's turn count, `turn_seq`, has changed since the review's inputs were taken, or a turn is in progress. The review is confined more tightly than the [review gate](../review-gate/design.md#22-the-reviewer)'s passes, which keep Read, Grep and Glob: no tools at all, inputs on standard input, no settings, hooks, MCP servers or tokens, the transcript treated as untrusted; any answer but `done` keeps the session. Codex isn't used until it can be confined. A wrong call is undone with `tj recover <session id>`, and the gates still guard the worktree. |
| A Codex session's turns reach a second vendor | Judging a Codex session sends its last turns to Claude. TJ does it only when you opt in with `[judge] codex = "claude"` in TJ's user config; otherwise Codex sessions aren't judged until Codex can be confined ([L14](#4-decisions)). |
| An agent finishes itself with `tj finish` | Every `tj finish` makes the `finish` tool's checks. `--abandon` needs a session ID and is refused whenever any running TJ launcher is among its parent processes, as it is for every command an agent runs, whenever a `codex app-server` process is among them, which covers the daemon's wake turns, and whenever a parent that exists can't be read. This stops a mistake, not a deliberate escape, such as a process outside the launcher's tree run through `systemd-run`; `setsid` alone changes a process's session, not its parent, so under the launcher's subreaper it stays a descendant ([L15](#4-decisions)). The guard covers only sessions TJ launched: an agent in a plain `claude` or `codex` session has no TJ launcher among its parent processes, so nothing refuses its `--abandon`. TJ governs the sessions it launches, and this is a known gap. |
| `tj recover` opens many tabs | It opens the sessions under the folder you run it in: one project's from that project's folder, every project's from `~` |

---

## 6. The tests

The acceptance cases are in [their own page](cases.md): [TJ Agents' failures as acceptance cases](cases.md#1-tj-agents-failures-as-acceptance-cases), then the [cases by part](cases.md#2-cases-by-part). Each case sits in the earliest part that can pass it, so each part can pass its table before the next starts, as the [core design's build order](../core.md#6-build-order) requires.

---

## 7. Running it

**Prerequisites.** `gh` signed in. Kitty with `allow_remote_control` and `listen_on`, both set here. An Azure Boards tracker that TJ should complete needs `complete = "allow"`. A project whose ignored build output carries no `CACHEDIR.TAG` lists it under `[worktrees] disposable`.

**This machine today.** The 29 worktrees of this clone on 1 Dec 2026:

| Where | How many | What step 2j does |
| --- | --- | --- |
| `.worktrees/` inside `~/projects/tjentic/tjentic` | 3, each with an open pull request or this design | Keeps them until their pull requests merge |
| The old sibling folder `~/projects/tjentic/tjentic.worktrees/` | 17 | Removes those merged, timed by [the evidence](removal.md#2-evidence-that-permits-removal), and reports the rest ([open question](#8-open-questions), accepted) |
| The old sibling folder `~/projects/tjdevkit/tjterm.worktrees/` | 4 | The same |
| Claude Code's `.claude/worktrees/` | 3, two locked by a running Claude | Reports them; Claude Code cleans its own |
| `~/projects/tjentic/tjentic` | 1, a linked worktree whose pull request merged | Keeps it: outside `.worktrees/`, and holding worktrees |
| The primary checkout `~/projects/tjdevkit/tjterm` | 1, on `local/installed-preview` with 4 changed files | Never |

**Order, for each part,** once [#330](https://github.com/tjentic/tjentic/issues/330)'s switch has made TJ Rust only:

1. Before 2j installs, turn on GitHub's "Automatically delete head branches" on each tjentic repository ([L7](#4-decisions)). It was off on every one of them on 4 Dec 2026, and changing it is a repository setting that needs Tommy's approval.
2. Build and verify against scratch folders only, as `AGENTS.md` requires: `XDG_STATE_HOME`, `LOCALAPPDATA`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME` pointed at empty folders. The tests use disposable repositories and never a real worktree.

**Rolling back a part that changes the store.** Just before a part's migration runs, TJ copies the database with `VACUUM INTO` to a file beside it. Rolling back, in order:

1. Close the session tabs and stop the runtime.
2. Install the previous build pinned to its commit, so self-update doesn't move it forward ([self-update's rollback](../self-update.md#8-running-it)).
3. Delete the SQLite journal files beside the database (`store.sqlite3-wal`, `store.sqlite3-shm` and `store.sqlite3-journal`).
4. Copy the backup into place.

Every row recorded since the copy is lost, except the removal journal:

| Part | Roll back by | Lost, besides other rows recorded since |
| --- | --- | --- |
| 2i | Reinstalling the build before 2i, and restoring the copy taken before 2i's migration | Launch endings, work, outcomes, pull-request links and `finish_items` recorded since |
| 2k | Reinstalling the build before 2k, and restoring the copy taken before 2k's migration | Launch confirmations recorded since |
| 2l | Reinstalling the build before 2l, and restoring the copy taken before 2l's migration | Azure Boards transitions recorded since; one already applied stays applied in Azure Boards |
| 3b | Reinstalling the build before 3b, and restoring the copy taken before 3b's migration | Turn facts recorded since |
| 3c | Reinstalling the build before 3c, and restoring the copy taken before 3c's migration | Judgements and their withdrawals recorded since |
| 2j | The two guarantees below | No worktree; the rest is designed with 2j's own build |

**No rollback of any part loses the removal journal.** Once 2j has removed anything, rolling back any part, 2i, 2k, 2l, 3b or 3c, whether installed before 2j or after it, keeps every `removals` and `removal_entries` row, so no worktree's saved refs and heads are lost. This is a guarantee owned by 2j's build, which designs how every rollback keeps them.

**Installing 2j** gives two guarantees:

1. Nothing is removed until Tommy has seen what will be.
2. A bad build can be rolled back without losing a worktree.

How 2j meets them, its preview, any hold after installing and its rollback steps, is designed and reviewed with 2j's own build when it is built, after the switch ([§6 of #330's design](../rust-only/design.md#6-delivery)).

---

## 8. Open questions

- [ ] **Declaring the session tables stable** (owner: Tommy, before 2i's store change). `personal:migrations` allows forward migrations only once a schema is declared stable, and #330's development rule rewrites its baseline and resets an older database until then; tables you declare stable, "as #151 proposes for the session tables", migrate forward instead ([§2.8 of #330's design](../rust-only/design.md#28-the-store)). Unless they are declared stable, 2i's own change resets the rows #330's launcher has written since the switch, and each later part's resets the records 2j decides from, or a removal journal. *Recommendation:* declare stable the session group of [#330's §2.8](../rust-only/design.md#28-the-store) as its baseline creates it, `sessions`, `launches`, `session_links` and `session_resumes`, with `tracker_references`, which `launches` and `session_links` reference, and every table a session lifecycle part adds, from the part that adds it: 2i's `finish_items`, `repositories`, `runtime`, `worktrees`, `session_commits`, `session_branches`, `merged_commits`, `checkout_changes`, `session_pulls` and `work_events`; 2j's `removals`, `removal_entries`, `recreations` and `branch_facts`; 2l's `item_transitions`; and 3c's `looks` ([storage, by part](checklists.md#1-rust)). The list includes every table a listed table references by a foreign key, so no stable table points at one that a reset could empty; `worktree_claims`, which 2i retires, is the one exception. Then 2i and every later part, 2j, 2k, 2l, 3b and 3c, add a forward migration in place that keeps every row. 2i retires `worktree_claims`, since its binding replaces claims, by its forward migration if the tables are declared stable, otherwise by its baseline rewrite. Until you answer, the pages that describe the parts' migrations depend on it.
- [x] **The old sibling folder** (owner: Tommy; accepted as recommended, 2 Dec 2026). 17 worktrees here sit in `tjentic.worktrees/`, beside the clone, where `dev:branching` now forbids them. *Recommendation:* let step 2j treat `<checkout>.worktrees/` as TJ's for merged removal only, timed by [the evidence](removal.md#2-evidence-that-permits-removal), so they go without anyone, and never create one there.
- [ ] **tmux and Windows Terminal tabs** (owner: Tommy). *Recommendation:* add them to the `terminal` adapter when you use either. Until then only the bulk forms, the bare `tj recover` and `--open`, refuse outside Kitty; `tj recover <session id>` reopens in the current terminal, and `--list` and `--search` open nothing. The plan records the gap.
- [ ] **What a launcher sees at logout and shutdown** (owner: Tommy, before 2i's launch endings merge, after #330's switch). These by-hand checks apply to the Rust launcher's endings; the [plan](../../plans/migration/PLAN.md#current-checkpoint) records the next action.
  - **Checked** by hand on 4 Dec 2026 against Kitty 0.51.1, with the Python launcher of open draft [#278](https://github.com/tjentic/tjentic/pull/278), now a reference implementation: closing one tab recorded `tab-closed`, and a clean quit of the client recorded `quit` ([evidence](https://github.com/tjentic/tjentic/pull/278#issuecomment-7400064179)).
  - **Not yet checked:** quitting Kitty, a KDE logout and a shutdown, which end the session they run in. Whether KDE's logout quits Kitty before systemd sends `SIGTERM`, whether it closes Kitty's windows while Kitty runs on for 3 seconds, which logind doesn't show, and what logind and `systemctl` report meanwhile.
  - **Then:** if any of them would be recorded as a close, the rule changes before 2i merges. Each is checked again against the Rust launcher.
- [x] **Where #328's `tj status` and this design disagreed** (owner: [#318](https://github.com/tjentic/tjentic/issues/318); settled on 4 Dec 2026 in [#328's design at e8a96f0](https://github.com/tjentic/tjentic/blob/e8a96f05c6e819f98944119394d12b9f0e2f88ec/designs/tj-status/design.md#21-states), [#318's answer](https://github.com/tjentic/tjentic/pull/328#issuecomment-7425555942)):
  1. **Finished comes from this design's facts.** A Codex session this design records as finished shows Finished, with its activity "unknown" beside it. With no recorded finish it stays Unknown.
  2. **`lost` is carried.** The status model's ending field carries this design's derived `lost`. "Stopped" is only a display state, grouping `lost` with the stopped-while-open endings.
- [ ] **Claude's screen and its turns** (owner: step 7's builder). Whether the transcript shows turn boundaries reliably enough to end a Claude screen session; if not, step 9 closes the gap.

---

## 9. Delivery

Tommy made TJ Rust only on 4 Dec 2026 ([#330](https://github.com/tjentic/tjentic/issues/330), with [#330's requirements](../rust-only/requirements.md)).

- `main` is frozen until the switch. The switch replaces the Python launcher, deletes it in one change, and starts Rust on a fresh `store.sqlite3` of its own, never opening, moving or changing Python's database ([R13](../rust-only/design.md#3-decisions)).
- #330's design, accepted on 4 Dec 2026, builds the switch in stages on a `rust-only` branch, merged into `main` once ([§6 of #330's design](../rust-only/design.md#6-delivery)).
- The session lifecycle isn't among those stages. Each part below is Rust, built on the Rust-only `tj` after the switch.
- Whether the parts that change the schema, 2i, 2j, 2k, 2l, 3b and 3c, migrate forward and keep every row is an [open question](#8-open-questions) for Tommy. The recommendation is to declare the session tables, which the question lists, stable, so no part resets the rows written before it.

The pull requests opened for these parts before the switch are reference implementations, not merged work. Their Rust parts come back as Rust-only work, as [#330's requirements](../rust-only/requirements.md) decide.

- Open draft [#278](https://github.com/tjentic/tjentic/pull/278): 2i's launch endings.
- Open draft [#326](https://github.com/tjentic/tjentic/pull/326): 2k's `tj recover` by ID, unfinished work, list and search.
- Closed [#279](https://github.com/tjentic/tjentic/pull/279): 2i's Codex binding while Codex runs.
- Closed [#285](https://github.com/tjentic/tjentic/pull/285): 2i's work, `tj status` and `tj finish`.
- Closed [#287](https://github.com/tjentic/tjentic/pull/287): 2k's `tj recover --open`.

This table keeps each part's scope and the order between them.

| Part | What it builds | State |
| --- | --- | --- |
| This design | This page, the [core design](../core.md#6-build-order)'s parts 2i to 2l and steps 3b and 3c, and the [plan](../../plans/migration/PLAN.md) | Proposed, 4 Dec 2026: Tommy accepted it on 3 Dec 2026 in [PR #151](https://github.com/tjentic/tjentic/pull/151), and the changes since are in [one list](#111-awaiting-tommys-acceptance), for him to accept with it. #151 continues as a design. |
| [2i](../core.md#step-2i-finished-work) | Each launch's ending, recorded by #330's launcher, and each session's tab, work and outcomes, starters and own commits, linked pull requests, watching GitHub, `tj finish`, the records [#318](https://github.com/tjentic/tjentic/issues/318)'s `tj status` shows, and their tables | After #330's switch; #318's `tj status` before the cases that observe it; references #278, #279 and #285 |
| [2j](../core.md#step-2j-worktree-removal) | Removal, saved refs, the `disposable` setting with this repository's own patterns in its `.tjentic/config.toml`, the verdicts #318's `tj status` shows, the two install guarantees of [running it](#7-running-it), and recreating a missing worktree for `tj recover`, with [#307](https://github.com/tjentic/tjentic/issues/307) for worktrees Git has forgotten | After #330's switch; after 2i and 2k's restoring in place; #318's `tj status` before the cases that observe it |
| [2k](../core.md#step-2k-tj-recover-reopens-sessions-by-work-tab-or-id) | Every form of `tj recover` ([L13](#4-decisions)), restoring registered worktrees in place and the Kitty adapter; names come with [#310](https://github.com/tjentic/tjentic/issues/310) and recreation with 2j; [`docs/sessions`](../../docs/sessions/README.md) describes tabs, work, finishing, removal and recovery as they then work, and each part before it updates `docs/` for what it shipped | After #330's switch; references #287 and #326. Its first pull requests, restoring in place, merge before 2j, which depends on them, because they recreate nothing ([L9](#4-decisions), changed for Tommy to accept). |
| [2l](../core.md#step-2l-azure-boards-items) | Azure Boards state and completion | After #330's switch; after 2i |
| [3b](../core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool) | Ending finished Codex sessions, the `worktree`, `pull_request` and `finish` tools, `gh pr create` disallowed, handoff tabs without `--hold` and in a worktree of their own, pausing on error instead; the turn columns `turn_seq`, `turn_in_progress`, `turn_typed`, `last_typed_turn_seq` and `look_turn_seq`, which its driver and looks write; `docs/sessions` updated for them | After #330's switch; after 3 and 2k |
| [3c](../core.md#step-3c-a-judged-finish-when-no-fact-decides) | The judged finish for Codex sessions ([L14](#4-decisions)): a confined `claude -p` review run by TJ's own code, never a hook and never an unconfined Codex, on a lane TJ chooses, against a selected plugin's "finished" convention or TJ's default; the Judged outcome, its withdrawal and their columns, reading 3b's turn columns | After #330's switch; after 3b, because it needs 3b's ending and turn columns. Step 7 depends on it. |
| Built | This design is marked Built when its last part merges: 3c or 2l, whichever is later | After 3c and 2l |
| 5, 7, 9 | Their carried cases, which belong to those steps and don't hold this design's status; step 7 brings the judged finish to Claude | With each step |
| Conventions | Proposals through `dev:adopting-conventions`, made once 2j ships: retire `dev:pull-requests`' after-merge cleanup clause, now TJ's work; and add to `dev:work-items` that a closing keyword declares the merge as the resolution, which TJ and the platforms then carry out | After 2j; the standards' maintainer decides |

---

## 10. Design checklists

The Rust and Diesel checklist answers are in [their own page](checklists.md#1-rust).

---

## 11. Status and change log

**Proposed, 4 Dec 2026, for Tommy to accept with #151.** Tommy accepted L4 to L9, L11 and removing the old sibling folders on 2 Dec 2026, and L1, L2, L12 and L4's changed checks on 3 Dec 2026 ("just get on with all of this", [recorded on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7389813370)).

### 11.1 Awaiting Tommy's acceptance

Everything changed on 4 Dec 2026 awaits his acceptance with [#151](https://github.com/tjentic/tjentic/pull/151), one change per row, so each can be checked off. Each row names its decision: Tommy's, with its date, or the design's own; the review passes behind them are in the PR body. The [requirements](requirements.md) were written after this design, so Tommy accepts them first, then this design, checked against them. This is the one list; the core design's steps link here rather than restating it.

| Change | Decision | Where it's written |
| --- | --- | --- |
| L13's forms and folder scope: `tj recover <session id>`, `--list`, `--search`, and the sessions under the current folder | Tommy, 4 Dec 2026 | [L13](decisions.md#13-l13-tj-recovers-forms-for-one-session-listing-and-search), [`tj recover`](recovery.md#1-tj-recover) |
| L9: every part is built after #330's switch, which builds 2g and 2h; 2i's `cli` gains `finish` only, and [#318](https://github.com/tjentic/tjentic/issues/318)'s `tj status` comes before the 2i and 2j cases that observe it | Tommy, 4 Dec 2026, accepting #330's design | [L9](decisions.md#9-l9-where-it-goes-in-the-build-order), [delivery](#9-delivery) |
| A change in a worktree under `.worktrees/` blocks every session there when it was made, and a later session's arrival never clears it; a look watches an unfinished session's recorded branches too; a rebase, merge, cherry-pick or bisect in progress counts as its branch when `tj recover` checks a worktree | The design's own, 4 Dec 2026 | [what is left](tabs-and-work.md#2-how-tj-learns-the-work-is-finished), [watching](tabs-and-work.md#3-watching-for-it), [`tj recover`](recovery.md#1-tj-recover) |
| A pull request corroborates by a commit TJ recorded on its head branch appearing in GitHub's `PullRequest.commits`, with no base commit of TJ's; a look's per-commit questions are aliases of its one request; an open item stays watched until seen closed; the `finish` tool on a finished session releases a typed-turn hold or returns `AlreadyFinished` | The design's own, 4 Dec 2026 | [which pull requests](tabs-and-work.md#21-which-pull-requests-are-the-sessions), [watching](tabs-and-work.md#3-watching-for-it), [checklists](checklists.md#1-rust) |
| An agent's `tj finish` names only its own session, refused otherwise with `NotOwnSession`; a recreation records each session's branch, or its detached head, in `session_branches`; the shared-change rule holds until the first session finishes, then §2.2's; `tj finish` takes a fresh look first; `PullRequest.commits` is paged, with every alias kind bounded | The design's own, 4 Dec 2026 | [L15](decisions.md#15-l15-tj-finish-with-no-argument), [`tj recover`](recovery.md#1-tj-recover), [the work](tabs-and-work.md#2-how-tj-learns-the-work-is-finished), [watching](tabs-and-work.md#3-watching-for-it) |
| A look asks separately whether each watched branch has an open pull request, and anything unread is unknown; one removal at a time per repository, under a lock in Git's common directory, and only of worktrees the runtime's own store recorded; `AncestryUnknown` refuses every form of `tj finish`; 2l uses the core's HTTP client as it is; an Azure transition is owed only for a tracked session's pull request merged after its link; the runtime spends one rate budget for you, keeping a reserve | The design's own, 4 Dec 2026 | [watching](tabs-and-work.md#3-watching-for-it), [removal](removal.md#1-when), [L15](decisions.md#15-l15-tj-finish-with-no-argument), [completing the tracker item](tabs-and-work.md#5-completing-the-tracker-item) |
| L14's judged fallback | Tommy, 4 Dec 2026 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| L15's `tj finish` with no argument | Tommy, 4 Dec 2026 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| 2j's install stated as two guarantees, whose mechanics 2j's own build designs | Tommy, 4 Dec 2026 | [running it](#7-running-it) |
| 2k finds a session by ID only until [#310](https://github.com/tjentic/tjentic/issues/310) | The design's own, 4 Dec 2026, for L13 | [`tj recover`](recovery.md#1-tj-recover) |
| Sessions in no repository reopen under "Other folders" | The design's own, 4 Dec 2026, for L13 | [`tj recover`](recovery.md#1-tj-recover) |
| Every reopening form checks for an update first, superseding the self-update design's `--resume` row; tabs a bulk form opens skip their own check | The design's own, 4 Dec 2026, for L13 | [`tj recover`](recovery.md#1-tj-recover) |
| A session is reopened only once its launch is confirmed, and `--pause-on-error` covers any exit before then | The design's own, 4 Dec 2026, for L13 | [`tj recover`](recovery.md#1-tj-recover) |
| A detached `HEAD` opens only at a commit the session had there | The design's own, 4 Dec 2026, for L13 | [`tj recover`](recovery.md#1-tj-recover) |
| `tj recover <session id>` restores a registered worktree in place | The design's own, 4 Dec 2026, for L13 | [`tj recover`](recovery.md#1-tj-recover) |
| Only Unfinished sessions are judged, and Codex sessions only on opt-in | The design's own, 4 Dec 2026, for L14 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| The review has no tools at all | The design's own, 4 Dec 2026, for L14 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| Judged records nothing if a newer look changed the work, the session's `turn_seq` changed, or a turn is in progress; no wall clock is compared | The design's own, 4 Dec 2026, for L14 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| The withdrawal marker, by `turn_seq`: judging resumes only after a typed turn with a higher `turn_seq` ends | The design's own, 4 Dec 2026, for L14 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| Before judging, and before ending any session automatically, TJ requires a look begun after the session's last turn ended, taking one if the latest is older | The design's own, 4 Dec 2026, for L5 and L14 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides), [ending](tabs-and-work.md#4-ending-a-finished-session) |
| The launcher keeps its descendants on Linux, as a child subreaper, so an exited parent can't hide it from `--abandon`; on Windows, where no crate names a job and tests membership without unsafe code, the walk ends normally past a terminal host or desktop shell, and a missing or reused parent below them refuses; the plan records the gap | The design's own, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| `tj recover` counts only `client` launches as open; a `wake` launch records the wake turn, not a TJ process | The design's own, 4 Dec 2026 | [`tj recover`](recovery.md#1-tj-recover), [the tab](tabs-and-work.md#11-the-tab) |
| A session whose launch records that its launcher reports no turns is never judged | The design's own, 4 Dec 2026, for L14 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| What is left splits into blocking and listed parts | The design's own, 4 Dec 2026, for L15, and so L1, L4 and L5 | [how TJ learns](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) |
| Every `tj finish` that records or ends makes the checks, ends a running session at L5's safe point, and on a held session releases the hold through `HoldReleased` | The design's own, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument), [ending](tabs-and-work.md#4-ending-a-finished-session) |
| `tj finish` returns `recorded`, not `ending`, where the running launch's launcher doesn't take events | The design's own, 4 Dec 2026, for L15 | [ending](tabs-and-work.md#4-ending-a-finished-session) |
| A declaration records `tj finish` or the `finish` tool, and `--abandon` records Abandoned | The design's own, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| `--abandon` needs an ID and is refused under any TJ launcher or `codex app-server`, or wherever its ancestry can't be checked | The design's own, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| Looks, `tj finish` and releasing a hold all subtract the session's `finish_items` from what is left | The design's own, 4 Dec 2026, for L15 | [how TJ learns](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) |
| `finish_items` records every blocking kind `--abandon` gives up, each by its key, and `tj status` shows them | The design's own, 4 Dec 2026, for L15 | [how TJ learns](tabs-and-work.md#2-how-tj-learns-the-work-is-finished), [checklists](checklists.md#1-rust) |
| Only Kitty is trusted as the terminal; a terminal refusing `tcgetattr` has hung up on every POSIX system | The design's own, 4 Dec 2026, from building 2i in open draft [#278](https://github.com/tjentic/tjentic/pull/278) | [the tab](tabs-and-work.md#11-the-tab) |
| A terminate signal after the client exited on its own leaves its ending | The design's own, 4 Dec 2026, from building 2i in open draft [#278](https://github.com/tjentic/tjentic/pull/278) | [the tab](tabs-and-work.md#11-the-tab) |
| `procfs` reads start ticks and the boot ID on Linux, recorded when a launch opens, not when it binds; `zbus` asks logind and systemd | The design's own, 4 Dec 2026, from building 2i in open draft [#278](https://github.com/tjentic/tjentic/pull/278) | [the tab](tabs-and-work.md#11-the-tab), [checklists](checklists.md#1-rust) |
| The client's spawn time is 2i's, and the launch's confirmation 2k's | The design's own, 4 Dec 2026 | [checklists](checklists.md#1-rust) |
| Each launch records whether its launcher takes `Finished` events and reports turns | The design's own, 4 Dec 2026 | [the tab](tabs-and-work.md#11-the-tab) |
| A wake turn is a launch of its session, of kind `wake`, ending `finished` or `failed`, and never decides the tab | The design's own, 4 Dec 2026 | [the tab](tabs-and-work.md#11-the-tab) |
| Codex binding: looks at about 3 seconds, doubling to 30; the oldest of several labelled threads is bound; a running bind finishes within 15 seconds; a launcher killed outright can leave its thread unbound | The design's own, 4 Dec 2026, from building 2i in closed [#279](https://github.com/tjentic/tjentic/pull/279) | [the tab](tabs-and-work.md#11-the-tab) |
| A running session of any outcome, and a Merged or Judged session's worktree until removed, give their repository a reason to look; each look asks about Merged sessions' branches; a finished session's launch ending takes one look | The design's own, 4 Dec 2026 | [watching](tabs-and-work.md#3-watching-for-it) |
| A `Finished` event belongs to its launch and expires with it; expiry only decides whether a launcher takes it, and the runtime acts on every `Finished` and `Reopened` for removals | The design's own, 4 Dec 2026 | [watching](tabs-and-work.md#3-watching-for-it) |
| 2k's first pull requests, restoring in place, merge before 2j | The design's own, 4 Dec 2026, for L9 | [delivery](#9-delivery) |
| `tj status` never fetches or writes, and shows "unknown until the first look"; each repository's last fetch and look error, and each branch's facts, are recorded | The design's own, 4 Dec 2026 | [kept worktrees](removal.md#5-kept-worktrees), [checklists](checklists.md#1-rust) |
| A recreated worktree no launch has used, whose tip hasn't moved, goes after a quiet day; its branch is deleted only while its tip is the journalled head | The design's own, 4 Dec 2026 | [evidence](removal.md#2-evidence-that-permits-removal), [removing](removal.md#4-removing) |
| The old sibling folders lose only merged and recreated worktrees | The design's own, 4 Dec 2026, for L3 | [gates](removal.md#3-gates) |
| An open pull request keeps a worktree (gate 10) | The design's own, 4 Dec 2026 | [gates](removal.md#3-gates) |
| GitHub's branch deletion turned on before 2j | The design's own, 4 Dec 2026, for L7 | [running it](#7-running-it) |
| A pending Azure Boards transition keeps the runtime running, backs off and is given up after 7 days | The design's own, 4 Dec 2026 | [the tracker](tabs-and-work.md#5-completing-the-tracker-item) |
| Each part's tables and columns are added to TJ's fresh database after #330's switch; `repositories` and `branch_facts` among them | The design's own, 4 Dec 2026 | [checklists](checklists.md#1-rust) |
| Declaring the session tables stable, each listed in the open question, so every part migrates forward and keeps every row: recommended | The design's own, 4 Dec 2026 | [open questions](#8-open-questions) |
| A `VACUUM INTO` copy before each part's migration, and a rollback for each part that changes the store | The design's own, 4 Dec 2026 | [running it](#7-running-it) |
| No rollback of any part, before or after 2j, loses a `removals` or `removal_entries` row once 2j has removed anything; 2j's build owns the guarantee | The design's own, 4 Dec 2026 | [running it](#7-running-it) |
| The ancestry walk stops at the shared daemon, for every form of `tj finish`; from step 3 it passes a Codex session's own app-server, which its launch records, and before step 3, under #330's `--no-daemon` launcher, any app-server is the daemon | The design's own, 4 Dec 2026 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| Assuming the daemon route, #330's [open question 2](../rust-only/design.md#9-open-questions): a wake launch records the daemon, ends when the daemon reports its turn ended, and is `lost` only when the daemon is gone or the boot changed; while its state can't be read it counts as running, and `tj status` shows "wake turn state unknown" | The design's own, 4 Dec 2026 | [the tab](tabs-and-work.md#11-the-tab) |
| A worktree in an old sibling folder, or one TJ recreated, opens only while it holds the session's recorded branch or is detached at a commit recorded for it; any other checkout, primary or linked, is yours and opens whatever branch it holds | The design's own, 4 Dec 2026 | [recovery](recovery.md) |
| A recreated sibling folder reopens on the session's recorded branch, or detached at a commit recorded for it | The design's own, 4 Dec 2026 | [recovery](recovery.md) |
| A session with no recorded branch or commit opens its `.worktrees/` folder as it is, with the branch reported, unless another session's records hold that folder on its current branch | The design's own, 4 Dec 2026 | [recovery](recovery.md) |
| Which session finished changes only a removal's timing, never whether it rests on evidence | The design's own, 4 Dec 2026 | [evidence](removal.md#2-evidence-that-permits-removal) |
| `watch_pull_request`'s closeout keeps setting the item's phase to `closed` in the Rust store's `items`; changing how ownership is released is #334's, and the question on the receipt is gone | The design's own, 4 Dec 2026 | [watching for it](tabs-and-work.md#3-watching-for-it) |
| A judgement finishes an abandoned session only while it is still open and idle; once it is closed, only `tj finish` does | The design's own, 4 Dec 2026, for L14 | [the work](tabs-and-work.md#12-the-work) |
| The runtime stays up while a wake turn runs | The design's own, 4 Dec 2026 | [watching for it](tabs-and-work.md#3-watching-for-it) |
| Every judge run, whatever it answered, an error or a timeout included, stores the `turn_seq` it ran at, and judging again needs a higher one | The design's own, 4 Dec 2026, for L14 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| The why lives only in the requirements: the problem and the outcome asked; the design links them | The design's own, 4 Dec 2026 | [requirements](requirements.md#1-outcome) |
| 2j records each recreation in `recreations`, which a sweep reads, so a recreated worktree is held to recreated evidence only | The design's own, 4 Dec 2026 | [evidence](removal.md#2-evidence-that-permits-removal) |
| Any ending of a launch, `lost` included, and a reopen clear its turn in progress | The design's own, 4 Dec 2026, for L14 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| A turn records whether you typed it, and the agent's `tj finish` releases the hold only in a typed turn | The design's own, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| `tj recover` doesn't open a session while a wake turn of it runs, reporting "wake turn running" | The design's own, 4 Dec 2026 | [`tj recover`](recovery.md#1-tj-recover) |
| The requirements' Done when lines are numbered, and each case names the line it checks | The design's own, 4 Dec 2026 | [requirements](requirements.md#5-done-when), [cases](cases.md) |
| On Windows the walk ends normally once past `explorer.exe`, `WindowsTerminal.exe`, `OpenConsole.exe` or `conhost.exe`; a missing or reused parent below them refuses | Tommy, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| Who ran `tj finish` is decided by ancestry: an agent's call releases a typed-turn hold only for its own session; another session's agent is refused | Tommy, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| On Linux, the runtime and each launch record their PID namespace by `/proc/self/ns/pid`, and a caller whose namespace differs from the runtime's, or can't be read, gets `AncestryUnknown` from any walk; `NSpid` isn't used | The design's own, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| The judge runs outside any transaction, and Judged is recorded in one short transaction that rechecks the turn and the look | The design's own, 4 Dec 2026, for L14 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| A recreated worktree is held to recreated evidence only until new work appears in it, then is an ordinary worktree | The design's own, 4 Dec 2026, for L6 | [evidence](removal.md#2-evidence-that-permits-removal) |
| Finishing a half-done removal redoes saving history-only commits before `git worktree remove --force` | The design's own, 4 Dec 2026 | [removing](removal.md#42-finishing-a-removal-cut-off-halfway) |
| How 2i retires `worktree_claims` is stated once, in the open question | The design's own, 4 Dec 2026 | [open questions](#8-open-questions) |
| A call is yours only under no launcher, or under the named session's own launcher while it reports turns and has none in progress; every other call is an agent's, and `By::Agent` carries the session it is under | Tommy, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| A recreation records its head as a commit for every session whose records hold that folder, so each opens there under the strict rule until another session moves it onto its own branch | The design's own, 4 Dec 2026 | [recovery](recovery.md) |
| The launcher, as a child subreaper, waits on what it adopts | The design's own, 4 Dec 2026, for L15 | [checklists](checklists.md#1-rust) |
| Gate 1 times a sibling folder's merged worktree by the evidence rules | The design's own, 4 Dec 2026 | [gates](removal.md#3-gates) |
| Each part that changes the store has an upgrade case from the part before | The design's own, 4 Dec 2026 | [cases](cases.md#2-cases-by-part) |
| The plan's gaps link [#369](https://github.com/tjentic/tjentic/issues/369), [#370](https://github.com/tjentic/tjentic/issues/370) and [#371](https://github.com/tjentic/tjentic/issues/371) | The design's own, 4 Dec 2026 | [plan](../../plans/migration/PLAN.md#current-checkpoint) |
| A journalled branch that no longer exists is created again at the journalled head; recreation detaches only when the name points at another commit | The design's own, 4 Dec 2026, for L6 | [recovery](recovery.md), [L6](decisions.md#6-l6-a-missing-worktree-at-tj-recover) |
| The typed-turn hold check applies only to a held session, so `! tj finish` on a finished Claude session before step 7 returns `recorded` | Tommy, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| Each part's upgrade case starts from the builds it depends on, and one shared case covers a failing and a racing migration | The design's own, 4 Dec 2026 | [cases](cases.md#2-cases-by-part) |
| A recreated worktree's branch is deleted only at its journalled head while it has no new work | The design's own, 4 Dec 2026 | [removing](removal.md#4-removing) |
| Rolling back closes the tabs, stops the runtime, installs the previous build pinned, deletes the SQLite journal files, then copies the backup | The design's own, 4 Dec 2026 | [running it](#7-running-it) |
| An agent's bare `tj finish` in a real Codex sandbox finishes its session (3b), and in Claude's (step 7) | The design's own, 4 Dec 2026, for L15 | [cases](cases.md#25-step-3b-ending-finished-sessions-and-tjs-worktree-tool) |
| New work in a recreated worktree is measured against the head it was recreated at, so one recreated detached goes again once its session stops unchanged | The design's own, 4 Dec 2026, for L6 | [evidence](removal.md) |
| Codex can't be confined for the judged finish, recorded as a plan gap with its next step | The design's own, 4 Dec 2026 | [plan](../../plans/migration/PLAN.md#current-checkpoint) |
| Each link stores `seen_open`, set when the item is read open as it is linked or at any later look, never cleared, and item-closed evidence is the item closed now with `seen_open` | The design's own, 4 Dec 2026 | [the work](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) |
| `tj finish` from the agent, in a turn you typed, releases the hold | The design's own, 4 Dec 2026, for L15 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| An ended launch stores a `LaunchEnding`, a client or a wake ending | The design's own, 4 Dec 2026 | [checklists](checklists.md#1-rust) |
| 2i retires `Claim` and `worktree_claims` ([how](#8-open-questions)), since its binding replaces claims; #330's switch keeps them until then | The design's own, 4 Dec 2026 | [checklists](checklists.md#1-rust) |
| 3b adds the turn columns its driver writes, and 3c only reads them | The design's own, 4 Dec 2026 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides), [checklists](checklists.md#1-rust) |
| A launch in a worktree being removed, or kept as stuck, is refused when it opens and when it binds, and a change snapshot is taken when it opens | The design's own, 4 Dec 2026 | [the work](tabs-and-work.md#12-the-work), [checklists](checklists.md#1-rust) |
| `Session::release_hold` returns its own `ReleaseError`, and `Removal::gone` its own `GoneError` | The design's own, 4 Dec 2026 | [checklists](checklists.md#1-rust) |
| A handoff recipient always gets a worktree of its own, from 3b | The design's own, 4 Dec 2026 | [where worktrees come from](recovery.md#2-where-a-sessions-worktree-and-pull-requests-come-from) |
| The design is Built when 3c or 2l merges last; step 3's recovery case needs 2j and 2k; step 5 depends on 3b; step 7 follows 3b and 3c | The design's own, 4 Dec 2026 | [delivery](#9-delivery) |
| Each part is built after #330's switch, outside its [stages](../rust-only/design.md#6-delivery), with the earlier pull requests as reference implementations | Tommy, 4 Dec 2026, Rust only | [delivery](#9-delivery) |
| A requirements page, written from the design | The design's own, 4 Dec 2026 | [requirements](requirements.md) |
| The design moved to `designs/session-lifecycle/design.md` | The design's own, 4 Dec 2026 | This page |

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 1 Dec 2026 | First proposal, after reading TJ Agents' closeout, cleanup and recovery plans and code, TJentic's session store, waits and recovery, the plan's managed workflow roadmap, the core design's sections 1 and 6, and nine other tools that run agents in worktrees |
| 1 Dec 2026 | Revised on review: claims decided whose work a branch carried, made only under `.worktrees/` and never moved; step 2i split into 2i to 2l; L2 needed Tommy; L11 added; a removal Git refuses can end as stuck; TJ never deletes files itself or prunes; unused worktrees no session claimed go after a quiet day; recreated evidence removes a worktree brought back only to read a finished session. Claims were replaced on 2 Dec 2026. |
| 2 Dec 2026 | Tommy's review: L4 to L9, L11 and the old sibling folder accepted; L2 and finish detection reopened, with tab state recorded apart from work state and `tj recover --open` ([4.1](#41-tommys-review-2-december-2026)) |
| 2 Dec 2026 | Revised for Tommy's review. A session's tab is recorded on each launch as it ends, and counts as closed only on positive evidence; `tj recover --open` reopens tabs that stopped while open, and the bare form unfinished work (L2). Claims, baselines, guests and settled claims are gone: a pull request is the session's when TJ's tools recorded it, or when TJ's launch records, the worktree's `HEAD` log, the commit and GitHub agree, and every outcome needs nothing left (L1). The `pull_request` tool is added to step 3b and step 7 (L12). The accepted removal of the old sibling folders is applied to gate 1. |
| 2 Dec 2026 | Revised on review: a quit needs the terminal still up; sessions running at the upgrade reopen with `--open`; one nothing left for every outcome, covering every branch and worktree; own commits recorded as found; `lost` derived; a wider gate 6; a commit is merged when any merged pull request carries it; in your checkout only what a session left while it ran there alone counts, its `finish` tool lists that rather than refusing, and changes TJ can't date count for no one; unknown work stays unknown; old launches' process identity is filled at the first start. |
| 3 Dec 2026 | Accepted by Tommy: L1, L2, L4's changed checks and L12 as recommended ([PR #151](https://github.com/tjentic/tjentic/pull/151)) |
| 3 Dec 2026 | 2i upgrades version 7 to 8 in place, subject to Tommy declaring `sessions` and `launches` stable; work events go through a `work_events` outbox; without logind or systemd a hangup is `hangup`; sweep candidates' branches are watched; gate 1 lets recreated sibling folders go; Azure transitions are recorded and applied once; an item already closed when linked finishes nothing, and a session with several items finishes by them only when all are closed; deleting a branch removes its config. |
| 3 Dec 2026 | `tj recover` compares a worktree's branch with those its session had there, and recreates a missing worktree through `tj-listener sessions recreate`, shipped with 2j, detached at its journalled head when its branch moved; a finished session that runs again and gains work is unfinished again; a new `tj codex` launch binds its thread while Codex runs; a corroborating commit must be one the pull request's base didn't hold; reopened tabs get the environment today's terminal adapter forwards. |
| 3 Dec 2026 | `watch_pull_request`'s receipt keeps closing the workflow item's phase until step 8; the Rust drivers of steps 3 and 7 record the same endings; a recreated worktree is removed only on recreated evidence until its session has launched there; nothing left covers every checkout outside `.worktrees/` a session was in; a `Finished` event with no launch running is taken at once; reopened means the client started; the session process rereads the work before ending; listing options never reopen; a kept worktree removed by hand is recorded gone; `tab-closed` needs the terminal's own hangup, not a `SIGHUP` alone. |
| 4 Dec 2026 | Changed while building 2i and 2k's first half, for Tommy to accept with [#278](https://github.com/tjentic/tjentic/pull/278), [#285](https://github.com/tjentic/tjentic/pull/285) and [#287](https://github.com/tjentic/tjentic/pull/287): only Kitty is trusted as the terminal; version 8 also holds `worktrees.common_dir`, `session_commits.recorded_at`, `merged_commits` and `session_links.item_open`; an ending is decided from how the client exited, and a terminate signal decides it only while the client runs or during the wait after a hangup; a terminal refusing `tcgetattr` has hung up on every POSIX system; `procfs` reads a launch's process start on Linux; the Python `tj` gains `tj status` and `tj finish`; a worktree moved with `git worktree move` is an unknown fact; a missing worktree Git still registers is restored in place; one `tj recover` runs per repository at a time. |
| 4 Dec 2026 | Tommy decided [L13](#4-decisions): `tj recover <session id>` reopens one session, by ID or tab name, `--search` searches and `--resume` is gone. |
| 4 Dec 2026 | Changed while building 2i, for Tommy to accept with [#278](https://github.com/tjentic/tjentic/pull/278): the launcher reads its terminal process through `psutil`, a new runtime dependency, instead of parsing `/proc`, so it finds the parent and its name on every platform and tells a reused process ID apart by its creation time. |
| 4 Dec 2026 | Tommy widened [L13](#4-decisions)'s scope: the bulk forms, `--list` and `--search` cover the sessions under the current folder, with each covered repository's worktrees wherever they are, grouped by project, instead of one repository at its root; each repository keeps its own lock, taken in turn and skipped when held, and its own forge look and restore; the line naming other repositories goes; there is no `--project`, and the shipped `--all` goes. |
| 4 Dec 2026 | Tommy decided [L14](#4-decisions): a judged finish, a short headless review TJ runs and controls, for a session with no pull request, no item and nothing left, consulted after the facts and the agent's `finish` tool and never overriding a fact; step 3c builds it after 3b. And [L15](#4-decisions): `tj finish` with no argument finishes the session it runs in, found through its parent processes, and refuses outside a TJ session; built in #285. |
| 4 Dec 2026 | Changed while building 2i, for Tommy to accept with [#279](https://github.com/tjentic/tjentic/pull/279): binding a Codex thread while Codex runs narrows the loss after a hangup or `SIGTERM` but doesn't close it. Looks run about 3 seconds after Codex starts and then at doubling intervals up to 30 seconds; of several threads carrying the launch's label the oldest is bound, and the others are named in a warning after Codex stops. A running bind finishes within 15 seconds, a thread first found after the signal is bound only if the last look finishes within 3 seconds, and a launcher killed outright leaves its thread unbound if no look, up to 30 seconds apart, had found it. An unbound launch is listed, never reopened, by either bulk form of `tj recover`. |
| 4 Dec 2026 | Changed while building 2i, for Tommy to accept with [#278](https://github.com/tjentic/tjentic/pull/278), on TJ's review of it: a launch's ending is decided from how its client exited. A terminate signal decides it while the client runs, or during the wait after a hangup; one after the client exited on its own, during TJ's cleanup or while it binds a Codex thread, changes nothing. You did quit, and recording `terminated` would make `--open` reopen a session you closed. |
| 4 Dec 2026 | Restructured for Tommy's decision of 4 Dec 2026 to make TJ Rust only now ([#330](https://github.com/tjentic/tjentic/issues/330)): each part is built after #330's switch, outside its stages; the store's tables are those of TJ's fresh database, so the version 7 upgrade, the question of declaring `sessions` and `launches` stable, the supersession of the importer removal design's D1, the cutover launch and the `closed` ending are gone; the Python checklist, the Python hand-over, `psutil`, `jeepney` and the cases that only tested the Python launcher or the upgrade are dropped; [#278](https://github.com/tjentic/tjentic/pull/278), [#279](https://github.com/tjentic/tjentic/pull/279), [#285](https://github.com/tjentic/tjentic/pull/285), [#287](https://github.com/tjentic/tjentic/pull/287) and [#326](https://github.com/tjentic/tjentic/pull/326) are reference implementations; gate 5's holds wait for [#334](https://github.com/tjentic/tjentic/issues/334). |
| 4 Dec 2026 | Tommy decided how 2j installs: the design states two guarantees, nothing is removed until he has seen what will be, and a bad build can be rolled back without losing a worktree. The preview, the first-hour hold, the rollback steps, the journal's rollback use, `<path>.tj-partial` and `tj status --look` leave the design, to be designed and reviewed with 2j's own build. #330's design, accepted the same day, builds the switch in stages; the session lifecycle comes after them ([§6 of #330's design](../rust-only/design.md#6-delivery)). |
| 4 Dec 2026 | For TJ's review at 9d29331: whether the parts migrate forward and keep every row became an [open question](#8-open-questions) for Tommy, declaring `sessions` and `launches` stable from #330's baseline, 2i included, recommended, because `personal:migrations` and #330's development rule allow forward migrations only on a stable schema; 3b adds the turn columns its driver writes and 3c only reads them; a launch is refused, and a change snapshot taken, when it opens as well as when it binds; a [requirements page](requirements.md) is written from the design. |

The change log records changes of approach only. What each of TJ's review passes changed is in the [review-pass history on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7418414659). Each review pass and its finding counts are in the [review history on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7412065866), and each pass's findings and dispositions in the [review record](https://github.com/tjentic/tjentic/pull/151#issuecomment-7390917841).

</details>

**Not verified:**

- A terminal refusing `tcgetattr` on macOS.
- Kitty closing a tab when its program exits with nothing else holding it (documented behaviour, checked in 3b).
- What a launcher sees when KDE logs out or shuts down, and what logind and `systemctl` report meanwhile.
- Whether `sysinfo` reads every process's working folder on Windows.
- Whether Codex can disallow `git worktree add` and `gh pr create`.
- How Claude's screen shows turn boundaries in its transcript.
- `gh api graphql` with an alias per branch at 50 branches.
- Whether `Commit.associatedPullRequests` returns a squash-merged pull request for the commits it carried; if not, those commits stay left and the session unfinished, never the reverse.

**Verified, marked ✔:**

- Here on Git 2.56.1, 1 Dec 2026: the `git worktree remove` behaviours, by this design and by its reviewer; the `--untracked-files=all` override; which folders carry `CACHEDIR.TAG`; the Azure Boards app's rules, from its documentation.
- 2 Dec 2026: on Git 2.56.1, the `HEAD` log times of a commit, an amend, a rebase, a cherry-pick and checkouts, against their committer times; on Kitty 0.51.1, that closing one tab sends its program `SIGHUP` while Kitty, the parent of the tab's session leader, keeps running; and, with a stand-in terminal that owned a pty and exited, that its program got `SIGHUP` and the terminal was gone half a second later.
- By the reviewer, 2 Dec 2026: Claude Code 2.1.332 exits with status 0 when its terminal hangs up; `git reflog expire --all` in the primary checkout empties a linked worktree's `HEAD` log.
- Here, 2 Dec 2026: polling a terminal reports `POLLHUP` once it hangs up and nothing before; ext4 here reports a worktree folder's creation time.

**Code read:** at `28d519a`, 1 Dec 2026, at `f2d5d67`, 2 Dec 2026, and at `f2ac792`, 4 Dec 2026, for the recover command, the handoff recipient and `tj handoff --successor`.

---

## 12. Glossary

| Word | Meaning |
| --- | --- |
| Cache | A folder its tool marks with a `CACHEDIR.TAG` file as safe to delete and rebuild |
| Corroborated | Linked to a session by four independent facts agreeing, when no TJ tool recorded the link ([which pull requests are the session's](tabs-and-work.md#21-which-pull-requests-are-the-sessions)) |
| Disposable | Ignored output a project declares rebuildable, in `.tjentic/config.toml` |
| Ending | How a launch ended, recorded by the session process that saw it: `quit`, `tab-closed`, `hangup`, `terminated`, `crashed`, `finished` or `not-started`. A launch with no ending whose process is gone reads as `lost`. |
| Finished | A session's work has an outcome: merged, item closed, declared, abandoned or, from step 3c, judged |
| Gate | One condition a worktree must meet before TJ removes it |
| In a worktree | A session is in a worktree while its running launch began there, or while TJ's `worktree` tool has made it for that launch |
| Journal | The store row TJ writes before a removal and completes after, so a removal cut off halfway resumes |
| Linked worktree | Any checkout of a repository other than its primary one |
| Nothing left | No pull request of the session's is open, its commits are merged, no worktree it was in holds a change made while it was there, even after another session arrived, or a `HEAD` outside a merge or the default branch, and your checkout holds nothing it left there alone; no fact TJ needs is unknown and no subagent of it is running ([how TJ learns the work is finished](tabs-and-work.md#2-how-tj-learns-the-work-is-finished)) |
| Own commit | A commit a worktree's `HEAD` log moved to, in the same second as its committer time, while the session, with its subagents, was the only session in that worktree |
| Shared commit | A commit made the same way while several sessions were in the worktree. It links no pull request, and keeps each of them unfinished until merged. |
| Primary checkout | The first checkout of a repository, which holds its Git folder |
| Quiet hour | How long a merged worktree where no session finished by that merge must go unchanged, after TJ first saw the merge, before TJ removes it; an unused one waits a day |
| Recorded | Linked to a session by TJ's own tool as it happened: `pull_request` or `watch_pull_request` |
| Saved ref | A ref under `refs/tj/saved/` that keeps a commit only a worktree's history reached |
| Starter | The first session TJ launched in a worktree under `.worktrees/` since Git made it, or the one TJ's `worktree` tool made it for |
| Stopped while open | A tab whose launch ended in any way other than you closing it or TJ ending it: a hangup with the terminal gone, `SIGTERM`, a crash, or no ending at all |
| Tab | Whether a session is open, closed by you, closed by TJ or stopped while open, from its last started `client` launch's ending |
| Untracked | A session recorded since step 2i with no work of its own: no item, no worktree it started, no own or shared commits and no pull request |
| Work | Whether what a session was doing is done: unknown, untracked, unfinished or finished |

## Sources

Read 1 Dec 2026.

- TJ Agents: [merge-worktree-cleanup](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/merge-worktree-cleanup/MERGE_WORKTREE_CLEANUP_PLAN.md), [verified-self-close](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/verified-self-close/GOAL.md), [verified-terminal-cleanup](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/verified-terminal-cleanup/GOAL.md), [outcome-verified-completion](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/outcome-verified-completion/GOAL.md), [prune-worktrees](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/.agents/engineering/utility/prune-worktrees/SKILL.md), [recover-agents](https://github.com/tj-agents/core/blob/1851c00c0e31a45a3784b7adf4aa4d5f92a03723/.agents/machine/utility/recover-agents/SKILL.md), [SessionCloseOperation](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/SessionCloseOperation/PLAN.md), [completion-ownership](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/completion-ownership/GOAL.md), [concurrent-session-close](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/concurrent-session-close/GOAL.md), [reaper-startup-handshake](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/reaper-startup-handshake/GOAL.md), [BUGS and MISTAKES](https://github.com/tj-agents/core/blob/8b5aa384992434a387c329df2843d6eb78a50f0b/BUGS.md), [PR #121](https://github.com/tj-agents/core/pull/121), the Rust [closeout](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/closeout.rs) and [lifecycle](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/lifecycle.rs), and [`tj recover`](https://github.com/tj-agents/agent/blob/475d4d591c5b1e2963c7ea5feb281d7aad52d7e0/.agents/agent/runtime/tj_recover.py). `plans/close-finished-sessions/GOAL.md` never existed in Git.
- Conventions, at the pins above: [`dev:pull-requests`](https://github.com/tjentic/dev-standards/blob/08fd926/plugins/dev/skills/conventions/pull-requests/SKILL.md) (cleanup after the merge), [`dev:work-items`](https://github.com/tjentic/dev-standards/blob/08fd926/plugins/dev/skills/conventions/work-items/SKILL.md) (In Review, resolving), [`dev:branching`](https://github.com/tjentic/dev-standards/blob/08fd926/plugins/dev/skills/conventions/branching/SKILL.md) (worktree location, persistent branches).
- Other tools: the commits and issues linked in [what other tools do](#11-what-other-tools-do).
- Microsoft: [work item type states](https://learn.microsoft.com/en-us/rest/api/azure/devops/wit/work-item-type-states/list?view=azure-devops-rest-7.1) and [linking GitHub to Azure Boards](https://learn.microsoft.com/en-us/azure/devops/boards/github/link-to-from-github?view=azure-devops).
- [Cache Directory Tagging Specification](https://bford.info/cachedir/).
