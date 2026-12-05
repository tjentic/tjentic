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

- **TJ records two facts about every session: its tab and its work.** Each launch records how its tab ended, and a tab counts as closed by you only on positive evidence, so a mistake brings a tab back rather than losing one. A session's work is unfinished until an outcome holds, whatever happens to its tab.
- **TJ learns that work is finished from facts, never from one signal.**
  - **Declared** by `tj finish` or TJ's `finish` tool, which refuse while anything blocking is left; only `tj finish <session id> --abandon`, from your own terminal, gives work up ([L15](#4-decisions)).
  - **Merged** when the session's pull requests merge, or **item closed** when its item closes, with nothing of its work left anywhere else.

    A pull request is the session's when TJ's tools recorded it, or when three facts agree: its head repository is this one, its head branch is one the session had checked out, and its commit list holds one of the session's own recorded commits.
  - **Judged,** from step 3c, by a short confined review, only where no fact can decide ([L14](#4-decisions)).
- **A finished session ends between turns, then its worktree goes.** TJ waits for the turn to end and a minute of quiet, never while its tab is in front of you.

  The runtime then removes the worktree and its local branch only on [evidence](removal.md#2-evidence-that-permits-removal) Git and GitHub prove, through eleven gates checked twice, saving history-only commits first. Any doubt keeps the worktree and says why.
- **`tj recover` reopens every unfinished session under the current folder, and `tj recover --open` every tab that stopped while open,** after asking GitHub what finished meanwhile, in new tabs of the current Kitty window. `tj recover <session id>` reopens one session, and `--list` and `--search` open nothing ([L13](#4-decisions)).
- **Six parts build it,** after #330's switch: 2i, a session's tab and work; 2j, worktree removal; 2k, `tj recover`; 2l, Azure Boards items; 3b, ending finished sessions and TJ's `worktree`, `pull_request` and `finish` tools; 3c, the judged finish.

---

## 1. What it fixes

The problem and the outcome Tommy asked for are in the [requirements](requirements.md#1-outcome-and-problem). Where this design fixes each problem:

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
| Completing Azure Boards items ([L8](#4-decisions)) | Opening tabs in tmux and Windows Terminal, an [open question](#8-open-questions); tmux front detection is 3b's | The store, and each session process over the runtime's socket |
| Every form of `tj recover`, `tj finish`, and the records [#318](https://github.com/tjentic/tjentic/issues/318)'s `tj status` shows | Sessions recorded before step 2i, which `tj recover --search` finds and only `tj recover <session id>` reopens ([L10](#4-decisions)) | Git's `HEAD` log of each worktree under `.worktrees/` |
| TJ's `worktree`, `pull_request` and `finish` tools | Processes that escape with `setsid`, the cgroup gap the [core design](../core.md#the-terminal-process-groups-and-ending-a-session) already records | |
| | `tj status` itself, its command and output, which [#318](https://github.com/tjentic/tjentic/issues/318) builds ([#328's design](https://github.com/tjentic/tjentic/blob/e8a96f05c6e819f98944119394d12b9f0e2f88ec/designs/tj-status/design.md)) | |
| | A board or TUI of items and their sessions, which the [plan](../../plans/migration/PLAN.md#the-developers-workflow) records as later work | |

This page uses the commands of the one Rust `tj` that [#330](https://github.com/tjentic/tjentic/issues/330) makes. There is no `tj-listener` and no Python launcher in what it describes.

---

## 3. The plan

The plan is split into sub-designs, each owning one part of the mechanism.

| Sub-design | What it owns | Built in |
| --- | --- | --- |
| [A session's tab and its work](tabs-and-work.md) | How each launch's tab ended, closed only on positive evidence; a session's work, what is left and which pull requests are its own; watching GitHub once per repository at each look; ending a finished session between turns; completing the tracker item, where GitHub closes its own issues and TJ applies the Azure Boards app's default rule | 2i, 2l, 3b |
| [Removing a worktree](removal.md) | Removal ownership, the evidence and eleven gates that permit a removal, checked twice, the journal, saved refs and kept worktrees | 2j |
| [`tj recover`, and where worktrees come from](recovery.md) | Every form of `tj recover`, restoring and recreating missing worktrees, TJ's `worktree` and `pull_request` tools, and what you see. `tj status` is [#318](https://github.com/tjentic/tjentic/issues/318)'s, in [#328's design](https://github.com/tjentic/tjentic/blob/e8a96f05c6e819f98944119394d12b9f0e2f88ec/designs/tj-status/design.md), and 2i and 2j give it the lifecycle's records. | 2k, 3b |
| [The options behind each decision](decisions.md) | The options considered for L1 to L16, which was chosen and what was given up, and L15's rules for `tj finish` | — |
| [Acceptance cases](cases.md) | Every case, in the earliest part that can pass it, and TJ Agents' failures | Each part |
| [Design checklists](checklists.md) | The Rust and Diesel checklist answers, the store's tables and the error types | Each part |

---

## 4. Decisions

Each decision's options, and why one was chosen, are in [the options behind each decision](decisions.md). A decision changed on 4 Dec 2026 awaits Tommy's acceptance in [one list](#111-awaiting-tommys-acceptance).

| # | Decision | Outcome | Status |
| --- | --- | --- | --- |
| [L1](decisions.md#1-l1-how-does-tj-learn-a-sessions-work-is-finished) | How TJ learns a session's work is finished | Outcomes from TJ's commands, GitHub and the tracker. A pull request is the session's when TJ's tools recorded it, or when three independent facts agree. Nothing may be left for an automatic outcome, and nothing blocking for a declaration. | Tommy, 3 Dec 2026; changed by L15 on 4 Dec 2026 |
| [L2](decisions.md#2-l2-what-does-a-tab-record-and-what-does-tj-recover-reopen) | What a tab records, and what `tj recover` reopens | The tab recorded apart from the work, closed only on positive evidence; `tj recover` reopens unfinished work, and `--open` tabs that stopped while open | Tommy, 3 Dec 2026 |
| [L3](decisions.md#3-l3-which-worktrees-does-tj-remove-and-how) | Which worktrees TJ removes, and how | Under `.worktrees/`, and merged or recreated ones in the old sibling folders, through eleven gates, saving history-only commits first; a cut-off removal is covered by the guarantees in [removal §4.1](removal.md#41-a-removal-cut-off), designed with 2j's stage | This design |
| [L4](decisions.md#4-l4-a-session-that-never-opens-a-pull-request) | A session that never opens a pull request | TJ's `finish` tool, with checks: anything blocking refuses it, and what is left outside `.worktrees/` is listed. `tj finish` makes the same checks. | Tommy, 2 and 3 Dec 2026; changed by L15 on 4 Dec 2026 |
| [L5](decisions.md#5-l5-how-does-a-finished-session-end) | How a finished session ends | Between turns, after a minute of quiet, never while its tab is in front; a turn you type holds it until you close the tab or run `tj finish` | Tommy, 2 Dec 2026; changed by L15 on 4 Dec 2026 |
| [L6](decisions.md#6-l6-a-missing-worktree-at-tj-recover) | A missing worktree at `tj recover` | Recreate it and say so | Tommy, 2 Dec 2026 |
| [L7](decisions.md#7-l7-remote-branches) | Remote branches | GitHub's "Automatically delete head branches" on; TJ deletes only local branches | Tommy, 2 Dec 2026 |
| [L8](decisions.md#8-l8-tracker-items) | Tracker items | GitHub's own closing; on Azure Boards the app's default rule, with `complete = "allow"` | Tommy, 2 Dec 2026 |
| [L9](decisions.md#9-l9-where-it-goes-in-the-build-order) | Where it goes in the build order | 2i, 2j, 2k and 2l in step 2, 3b and 3c after step 3, each built after #330's switch | Tommy, 2 Dec 2026; changed on 4 Dec 2026 |
| [L10](decisions.md#10-l10-sessions-recorded-before-step-2i) | Sessions recorded before step 2i | Unknown: found by `tj recover --search`, reopened only by ID, tracked once resumed | This design |
| [L11](decisions.md#11-l11-ignored-files-in-a-worktree) | Ignored files in a worktree | Caches and the project's `disposable` patterns go; anything else ignored keeps the worktree | Tommy, 2 Dec 2026 |
| [L12](decisions.md#12-l12-recording-a-sessions-pull-requests) | Recording a session's pull requests | TJ's `pull_request` tool, from step 3b for Codex and step 7 for Claude, and `gh pr create` disallowed once it exists | Tommy, 3 Dec 2026 |
| [L13](decisions.md#13-l13-tj-recovers-forms-for-one-session-listing-and-search) | `tj recover`'s forms | `tj recover <session id>`, `--list` and `--search`; the bulk forms cover the sessions under the current folder; no `--resume`, `--project` or `--all` | Tommy, 4 Dec 2026 |
| [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) | A judged finish when no fact decides | A short confined review TJ runs judges an idle Unfinished session with no pull request, no item and nothing left; it never overrides a fact, and `tj recover <session id>` undoes it. Built in step 3c. | Tommy, 4 Dec 2026 |
| [L15](decisions.md#15-l15-tj-finish-with-no-argument) | `tj finish` with no argument | Finishes the session it runs in, found through its parent processes. Every `tj finish` makes L4's checks; only `--abandon`, from your own terminal, gives work up. Who ran it, its authority, holds and refusals are L15's. | Tommy, 4 Dec 2026, bare `tj finish`; this design, the checks on every `tj finish` and the `--abandon` rules |
| [L16](decisions.md#16-l16-how-2i-retires-claims) | How 2i retires claims | 2i drops `worktree_claims` and its rows, and removes `tj sessions claim`, `release` and `claims` | This design |

### 4.1 Tommy's review, 2 December 2026

Tommy accepted L4 to L9, L11 and removing the old sibling folder as recommended. He reopened L2, asking for a session's tab and its work as two facts and for `tj recover --open`, and how TJ learns a session is finished: "as deterministic as possible", from several things that happened rather than one signal.

This design answered both, and on 3 Dec 2026 he accepted L1, L2, L12 and L4's changed checks ("just get on with all of this", [recorded on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7389813370)). A TUI of work items and their sessions is later work, recorded in the [plan](../../plans/migration/PLAN.md).

---

## 5. What could go wrong

| Risk | What is done about it |
| --- | --- |
| Removal destroys work | Eleven [gates](removal.md#3-gates), checked again just before Git runs, with Git's own check after TJ's; commits only history reaches saved as refs; a cut-off removal covered by the guarantees in [removal §4.1](removal.md#41-a-removal-cut-off), designed with 2j's stage. Each has a case. |
| A session finishes by someone else's merge | A merge finishes only a session whose pull request it is, [recorded or corroborated](tabs-and-work.md#21-which-pull-requests-are-the-sessions). A wrong finish only ends a session early, and `tj recover <session id>` brings it back. |
| An agent finishes a session it shouldn't | Every `tj finish` makes the `finish` tool's checks, an agent may finish only its own session, and only you give work up. A call under a `claude` or `codex` client TJ didn't launch counts as an agent's too. This stops mistakes, not deliberate escapes ([L15](decisions.md#15-l15-tj-finish-with-no-argument)). |
| TJ ends the wrong session or process | It ends only process groups it started, by the launch's record and start time ([step 2g](../core.md#step-2g-process-groups-and-the-terminal)), never by a pattern and never a tab it didn't open |
| A session ends while you use it | Between turns only, after a minute of quiet, never while it is in front of you where TJ can tell, its Kitty tab active in the focused window or its tmux pane active in an attached session, and a turn you type holds it. Where TJ can't tell, as in Windows Terminal or a plain terminal, the session process ends the client only on a `Finished` or `HoldReleased` event that carries `may_end_unseen`, set only when you ran `tj finish` (`By::You`), at the safe point after the turn and a quiet minute; otherwise the session ends when its tab closes. An agent's `tj finish` or `finish` tool there records the outcome, writes the event with `may_end_unseen` unset and returns `recorded`, not `ending`. Left: a draft in a background tab. The conversation is never lost: `tj recover <session id>` resumes it. |
| A merge is misread | The pull request's head compared, not ancestry of `main`; forks filtered by GitHub's repository ID; anything unread is unknown, and unknown keeps |
| Two sessions in one worktree | Each is finished by its own commits and recorded pull requests; commits made while both were there link no pull request and keep both unfinished until merged |
| A closed tab misread | Closed only on a quit with the terminal still up, or a hangup with four facts agreeing; anything else counts as stopped while open, so the worst case is a tab `--open` reopens that you close again |
| Load on GitHub, and its rate limit | One request per repository on each look, from one budget for you across repositories, slowing as it falls and stopping above a reserve ([watching](tabs-and-work.md#3-watching-for-it)). While TJ can't look, nothing finishes and nothing is removed, and `tj status` says why. |
| Alerting | Kept worktrees show their reason in `tj status`. An unexpected Git or forge error becomes a `Report` ([step 2d](../core.md#step-2d-reports)) once, not on every look. |
| Unknown subscribers | Closing a GitHub issue is GitHub's own notification, and an Azure transition notifies the item's followers as the Azure Boards app would. Someone's terminal open in a worktree is gate 6. |
| Readiness of what depends on it | `tj recover` relies on 2i, and recreating worktrees comes with 2j. Ending sessions relies on the drivers' turn events, so Claude sessions are ended for you only from step 7. |
| Re-runs and partial failure | Watching is idempotent. A removal cut off is finished or kept safely at the next start, and records nothing as removed until it is; one Git refuses is kept with Git's message and reported once. A tracker write reads the state first. |
| Two runtimes | One runtime per state folder ([step 2f](../core.md#starting-and-stopping-the-runtime)), and only the runtime removes. A sweep holds `<git-common-dir>/tjentic-removal.lock`, and a store removes only in a repository whose removal owner Tommy made it by confirming its preview, so a scratch or development store never removes in a real clone he hasn't confirmed there ([removal](removal.md#1-when)) |
| Windows | A folder some process holds can't be deleted. If TJ can name the process, the worktree is kept with `InUse` and the next sweep tries again; otherwise it is kept with Git's message, as `GitRefused` while intact or `Stuck` once partly deleted. |
| You remove a worktree yourself meanwhile | TJ records it gone, keeps the links it found, and reopens an unfinished session that was in it in a recreated worktree ([L6](#4-decisions)) |
| An agent tidies up after its merge, as `dev:pull-requests` says | Moving back to the default branch counts as holding nothing; deleting the branch or the worktree leaves TJ less to do |
| A judged finish ends unfinished work, or a transcript steers it | Only idle Unfinished sessions with no pull request, no item and nothing left are judged, by a review with no tools; anything but `done` keeps the session, and a Codex session's turns go to Claude only if you opt in ([L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides)) |
| `tj recover` opens many tabs | Only the sessions under the folder you run it in: one project's from its folder, every project's from `~` |
| Kitty's remote control | `tj recover`'s bulk forms use the remote control #330's terminal adapter already needs to open a handoff recipient, and 2k adds no Kitty configuration. Its install only checks that remote control is reachable and, if not, says exactly what to set, linking [Kitty's docs](https://sw.kovidgoyal.net/kitty/remote-control/). Left: with Kitty's remote control on, any of your processes, agents included, can read and type into other tabs. Restricting it belongs to #330's terminal adapter ([#413](https://github.com/tjentic/tjentic/issues/413)). |

---

## 6. The tests

The acceptance cases are in [their own page](cases.md): [TJ Agents' failures as acceptance cases](cases.md#1-tj-agents-failures-as-acceptance-cases), then the [cases by part](cases.md#2-cases-by-part).

Each case sits in the earliest part that can pass it, so each part can pass its table before the next starts, as the [core design's build order](../core.md#6-build-order) requires.

---

## 7. Running it

**Prerequisites.** `gh` signed in. Kitty with `allow_remote_control` and `listen_on`, both set here, as #330's terminal adapter already needs; 2k's install checks that remote control is reachable. An Azure Boards tracker that TJ should complete needs `complete = "allow"`.

A project whose ignored build output carries no `CACHEDIR.TAG` lists it under `[worktrees] disposable`.

**This machine today.** The 29 worktrees of this clone on 1 Dec 2026. Nothing is removed here until Tommy confirms this repository's removal preview, which makes the live store its removal owner ([removal](removal.md#1-when)); a scratch runtime never removes here.

| Where | How many | What step 2j does |
| --- | --- | --- |
| `.worktrees/` inside `~/projects/tjentic/tjentic` | 3, each with an open pull request or this design | Keeps them until their pull requests merge |
| The old sibling folder `~/projects/tjentic/tjentic.worktrees/` | 17 | The live store removes those merged, timed by [the evidence](removal.md#2-evidence-that-permits-removal), whether or not a session of its used them, and reports the rest ([open question](#8-open-questions), accepted) |
| The old sibling folder `~/projects/tjdevkit/tjterm.worktrees/` | 4 | The same |
| Claude Code's `.claude/worktrees/` | 3, two locked by a running Claude | Reports them; Claude Code cleans its own |
| `~/projects/tjentic/tjentic` | 1, a linked worktree whose pull request merged | Keeps it: outside `.worktrees/`, and holding worktrees |
| The primary checkout `~/projects/tjdevkit/tjterm` | 1, on `local/installed-preview` with 4 changed files | Never |

**Order, for each part,** once [#330](https://github.com/tjentic/tjentic/issues/330)'s switch has made TJ Rust only:

1. Before 2j installs, turn on GitHub's "Automatically delete head branches" on each tjentic repository ([L7](#4-decisions)). It was off on every one of them on 4 Dec 2026, and changing it is a repository setting that needs Tommy's approval.
2. Build and verify against scratch folders only, as `AGENTS.md` requires: `XDG_STATE_HOME`, `LOCALAPPDATA`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `XDG_CONFIG_HOME`, `APPDATA` and `XDG_CACHE_HOME` pointed at empty folders. The tests use disposable repositories and never a real worktree.

**Rolling back a part that changes the store.** Just before a part's migration runs, TJ copies the database with `VACUUM INTO` to a file beside it.

Each part that changes the store, 2i, 2j, 2k, 2l, 3b and 3c, is rolled back by reinstalling the previous Rust build, pinned to its commit, with [#330's installer](../rust-only/design.md#27-install-and-self-update), and restoring the backup taken before that part's migration, losing the rows recorded since, except what 2j's second guarantee below keeps.

An Azure Boards transition already applied stays applied.

**2j's guarantees** (Tommy, 4 Dec 2026, "guarantees only"):

1. Nothing is removed in a repository until Tommy has seen its removal preview and confirmed it ([removal](removal.md#1-when)).
2. Once 2j has run, no rollback of any part, including one back to a part installed before 2j, loses a worktree or the records needed to recreate one.

The preview, any hold after installing, the rollback steps and the journal's part in them are designed and reviewed with 2j's own stage, after the switch ([§6 of #330's design](../rust-only/design.md#6-delivery)).

---

## 8. Open questions

- [ ] **A forward-only store from 2i** (owner: Tommy, before 2i's store change).

  While its schema is in development, #330 resets the whole `store.sqlite3` ([§2.8 of #330's design](../rust-only/design.md#28-the-store)), so a per-table declaration can't hold, and any part's change would reset the rows written before it, a removal journal included.

  The question: from 2i, does the whole `store.sqlite3` migrate forward only, with no baseline reset of any table again? 2j depends on the answer: it removes nothing until the answer is yes. *Recommendation:* yes.

  Every part from 2i on then adds a forward migration that keeps every row, converting what #330's baseline wrote ([storage](checklists.md#1-rust)). The answer covers the whole store, so [§2.8 of #330's design](../rust-only/design.md#28-the-store), which still describes tables declared stable one by one, should follow it.
- [x] **How 2i retires claims** (decided by this design, [L16](#4-decisions)).

  2i's migration drops `worktree_claims` and its rows, whatever the answer on a forward-only store, and the same change removes `tj sessions claim`, `release` and `claims`, `domain::session`'s `Claim` and the store's claim operations, in one cutover: its binding, a session's own commits and its recorded pull requests replace them.
- [x] **The old sibling folder** (owner: Tommy; accepted as recommended, 2 Dec 2026). 17 worktrees here sit in `tjentic.worktrees/`, beside the clone, where `dev:branching` now forbids them. Step 2j treats `<checkout>.worktrees/` as TJ's for merged removal only, timed by [the evidence](removal.md#2-evidence-that-permits-removal), and never creates one there.
- [ ] **Opening tabs in tmux and Windows Terminal** (owner: Tommy). Front detection in tmux, so a finished session isn't ended in the pane you are in, is designed for 3b ([checklists](checklists.md#1-rust)); this question is only about opening tabs. *Recommendation:* add them to the `terminal` adapter when you use either.

  Until then the bulk forms of `tj recover` refuse outside Kitty, `tj recover <session id>` reopens in the current terminal, and `--list` and `--search` open nothing. The plan records the gap.
- [ ] **What a launcher sees at logout and shutdown** (owner: Tommy, before 2i's launch endings merge, after #330's switch).

  Checked by hand on 4 Dec 2026 against Kitty 0.51.1 with the Python launcher of open draft [#278](https://github.com/tjentic/tjentic/pull/278): closing one tab recorded `tab-closed`, and a clean quit `quit` ([evidence](https://github.com/tjentic/tjentic/pull/278#issuecomment-7400064179)).

  Not yet checked: quitting Kitty, a KDE logout and a shutdown, and what logind and `systemctl` report meanwhile. If any of them would be recorded as a close, the rule changes before 2i merges, and each is checked again against the Rust launcher.
- [x] **Where #328's `tj status` and this design disagreed** (owner: [#318](https://github.com/tjentic/tjentic/issues/318); settled on 4 Dec 2026 in [#328's design at e8a96f0](https://github.com/tjentic/tjentic/blob/e8a96f05c6e819f98944119394d12b9f0e2f88ec/designs/tj-status/design.md#21-states), [#318's answer](https://github.com/tjentic/tjentic/pull/328#issuecomment-7425555942)):
  1. **Finished comes from this design's facts.** A Codex session this design records as finished shows Finished, with its activity "unknown" beside it. With no recorded finish it stays Unknown.
  2. **`lost` is carried.** The status model's ending field carries this design's derived `lost`. "Stopped" is only a display state, grouping `lost` with the stopped-while-open endings.
- [ ] **Claude's screen and its turns** (owner: step 7's builder). Whether the transcript shows turn boundaries reliably enough to end a Claude screen session; if not, step 9 closes the gap.

---

## 9. Delivery

Tommy made TJ Rust only on 4 Dec 2026 ([#330](https://github.com/tjentic/tjentic/issues/330), with [#330's requirements](../rust-only/requirements.md)).

`main` is frozen until the switch, which replaces the Python launcher and starts Rust on a fresh `store.sqlite3`, never opening Python's database ([R13](../rust-only/design.md#3-decisions)).

#330's design builds the switch in stages ([§6](../rust-only/design.md#6-delivery)); the session lifecycle isn't among them, and each part below is built on the Rust-only `tj` after the switch.

The pull requests opened for these parts before the switch are reference implementations, not merged work:

- open drafts [#278](https://github.com/tjentic/tjentic/pull/278) (2i's launch endings) and [#326](https://github.com/tjentic/tjentic/pull/326) (2k's `tj recover` by ID, list and search);
- closed [#279](https://github.com/tjentic/tjentic/pull/279) (2i's Codex binding), [#285](https://github.com/tjentic/tjentic/pull/285) (2i's work and `tj finish`) and [#287](https://github.com/tjentic/tjentic/pull/287) (2k's `--open`).

| Part | What it builds | State |
| --- | --- | --- |
| This design | This page, the [core design](../core.md#6-build-order)'s parts 2i to 2l and steps 3b and 3c, and the [plan](../../plans/migration/PLAN.md) | Proposed, 4 Dec 2026: Tommy accepted it on 3 Dec 2026, and the changes since [await his acceptance](#111-awaiting-tommys-acceptance) with [#151](https://github.com/tjentic/tjentic/pull/151) |
| [2i](../core.md#step-2i-finished-work) | Each launch's ending and each session's tab, work and outcomes, own commits, linked pull requests, watching GitHub, `tj finish`, the records [#318](https://github.com/tjentic/tjentic/issues/318)'s `tj status` shows, and their tables | After #330's switch; #318's `tj status` before the cases that observe it |
| [2j](../core.md#step-2j-worktree-removal) | Removal, removal ownership, saved refs, the `disposable` setting with this repository's own patterns, the two install guarantees of [running it](#7-running-it), and recreating a missing worktree, with [#307](https://github.com/tjentic/tjentic/issues/307) for worktrees Git has forgotten | After 2i and 2k's restoring in place; 2j removes nothing until Tommy answers yes to a forward-only store, so a later upgrade can't reset its removal journal ([§8](#8-open-questions)) |
| [2k](../core.md#step-2k-tj-recover-reopens-sessions-by-work-tab-or-id) | Every form of `tj recover` ([L13](#4-decisions)), restoring registered worktrees in place, the Kitty adapter and an install check that Kitty's remote control is reachable; names come with [#310](https://github.com/tjentic/tjentic/issues/310), and [`docs/sessions`](../../docs/sessions/README.md) describes the lifecycle as it then works | After #330's switch; its first pull requests, restoring in place, merge before 2j ([L9](#4-decisions)) |
| [2l](../core.md#step-2l-azure-boards-items) | Azure Boards state and completion | After 2i |
| [3b](../core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool) | Ending finished Codex sessions, the `worktree`, `pull_request` and `finish` tools, `gh pr create` disallowed, handoff tabs in a worktree of their own, and the turn columns its driver writes | After 3 and 2k |
| [3c](../core.md#step-3c-a-judged-finish-when-no-fact-decides) | The judged finish ([L14](#4-decisions)): a confined `claude -p` review run by TJ's own code, and the Judged outcome and its withdrawal | After 3b; step 7 depends on it |
| Built | This design is marked Built when its last part merges: 3c or 2l, whichever is later | After 3c and 2l |
| 5, 7, 9 | Their carried cases; step 7 brings the judged finish to Claude | With each step |
| Conventions | Proposals through `dev:adopting-conventions`, once 2j ships: retire `dev:pull-requests`' after-merge cleanup clause, now TJ's work, and add to `dev:work-items` that a closing keyword declares the merge as the resolution | After 2j; the standards' maintainer decides |

---

## 10. Design checklists

The Rust and Diesel checklist answers are in [their own page](checklists.md#1-rust).

---

## 11. Status and change log

**Proposed, 4 Dec 2026, for Tommy to accept with #151.** Tommy accepted L4 to L9, L11 and removing the old sibling folders on 2 Dec 2026, and L1, L2, L12 and L4's changed checks on 3 Dec 2026 ("just get on with all of this", [recorded on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7389813370)).

### 11.1 Awaiting Tommy's acceptance

Everything changed on 4 Dec 2026 awaits his acceptance with [#151](https://github.com/tjentic/tjentic/pull/151), one decision per row, grouped by topic, so each can be checked off. Each names who decided it: Tommy, with the date, or this design.

The [requirements](requirements.md) were written after this design, so Tommy accepts them first, then this design, checked against them. The core design's steps link here rather than restating it.

| Topic | Decision | Decided by | Where |
| --- | --- | --- | --- |
| Build and store | Every part is built after #330's switch, outside its stages, with the earlier pull requests as reference implementations; 2i's `cli` gains `finish` only, and #318 builds `tj status` | Tommy, 4 Dec 2026 | [L9](decisions.md#9-l9-where-it-goes-in-the-build-order), [delivery](#9-delivery) |
| Build and store | 2k's first pull requests, restoring in place, merge before 2j; the design is Built when 3c or 2l merges last | This design | [L9](decisions.md#9-l9-where-it-goes-in-the-build-order) |
| Build and store | 2l uses the core's HTTP client as it is, through the ports, so it doesn't depend on step 4a | This design | [step 2l](../core.md#step-2l-azure-boards-items) |
| Build and store | A forward-only `store.sqlite3` from 2i, with no baseline reset of any table again, is recommended, so every part keeps every row; 2j removes nothing until Tommy says yes | This design | [open questions](#8-open-questions) |
| Build and store | Rows from #330's baseline convert: endings it wrote map to an `Ending`, unknown text kept as `Recorded`, whose tab is Unknown, and a launch with no boot ID or start ticks is lost when its process ID is gone or isn't a TJ launcher, running when a TJ launcher there has the start time `wrapper_started_at` records, and unknown otherwise, never `lost` from the clock | This design | [the tab](tabs-and-work.md#11-the-tab), [storage](checklists.md#1-rust) |
| Build and store | A `VACUUM INTO` copy before each part's migration; a part is rolled back by reinstalling the previous build with #330's installer and restoring that copy | This design | [running it](#7-running-it) |
| Build and store | A requirements page, with numbered Done when lines each case names; this design moved to `designs/session-lifecycle/` | This design | [requirements](requirements.md) |
| Build and store | 2i drops `worktree_claims` and its rows, and removes `tj sessions claim`, `release` and `claims` | This design | [L16](decisions.md#16-l16-how-2i-retires-claims) |
| The tab | Only Kitty is trusted as the terminal; a terminal refusing `tcgetattr` has hung up on every POSIX system; a signal after the client exited on its own leaves its ending; `procfs` and `zbus` read the facts | This design, from building 2i in [#278](https://github.com/tjentic/tjentic/pull/278) | [the tab](tabs-and-work.md#11-the-tab) |
| The tab | An ended launch stores a `LaunchEnding`; each launch records whether its launcher takes `Finished` events and reports turns; a wake turn is a launch of kind `wake`, recorded through the Codex daemon as #330's open question 2 assumes, and never decides the tab | This design | [the tab](tabs-and-work.md#11-the-tab) |
| The tab | A new Codex launch binds its thread while Codex runs, narrowing but not closing the window a hangup leaves | This design, from [#279](https://github.com/tjentic/tjentic/pull/279) | [the tab](tabs-and-work.md#11-the-tab) |
| The work | What is left splits into blocking and listed parts; a change under `.worktrees/` blocks every session there when it was made | This design | [what is left](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) |
| The work | A pull request corroborates by a session's recorded commit in GitHub's `PullRequest.commits` on its head branch; item-closed evidence needs `seen_open` | This design | [which pull requests](tabs-and-work.md#21-which-pull-requests-are-the-sessions) |
| The work | A look asks whether each watched branch has an open pull request, pages the rest, and treats anything unread as unknown; one rate budget for you, with a reserve | This design | [watching](tabs-and-work.md#3-watching-for-it) |
| The work | The runtime stays running while a removal, a tracker transition or a wake turn waits; `watch_pull_request`'s closeout keeps setting the item's phase, and how ownership is released is [#334](https://github.com/tjentic/tjentic/issues/334)'s | This design | [watching](tabs-and-work.md#3-watching-for-it) |
| The work | Before judging or ending a session automatically, TJ needs a look begun after its last turn ended; a `Finished` event belongs to its launch and expires with it | This design | [ending](tabs-and-work.md#4-ending-a-finished-session) |
| `tj finish` | `tj finish` with no argument finishes the session it runs in | Tommy, 4 Dec 2026 | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| `tj finish` | Every form makes the `finish` tool's checks; only `--abandon`, from your own terminal, gives work up | This design | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| `tj finish` | Who ran it is decided by ancestry; an agent finishes only its own session; a typed-turn hold is released by you or in a turn you typed | This design | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| `tj finish` | On Windows the walk ends normally past a terminal host or desktop shell | This design | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| `tj finish` | The launcher is a child subreaper; the walk stops at the shared daemon and passes a session's own app-server; PID namespaces are compared; `AncestryUnknown` refuses every form | This design | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| `tj finish` | What a finish records and returns: `finish_items`, `HoldReleased`, and `recorded` where a launcher can't take events | This design | [L15](decisions.md#15-l15-tj-finish-with-no-argument) |
| Judged finish | L14's judged fallback | Tommy, 4 Dec 2026 | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| Judged finish | Who is judged, the confinement, lane L4 of `agent:lanes`, the checks as Judged is recorded, and the withdrawal by `turn_seq` | This design | [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| Removal | 2j's install stated as two guarantees, a preview Tommy confirms and no rollback losing a worktree or the records to recreate one, whose steps 2j's own stage designs | Tommy, 4 Dec 2026 | [running it](#7-running-it) |
| Removal | A store removes in a repository only once Tommy has confirmed its preview there, making the store its removal owner; one removal at a time per repository | This design | [removal](removal.md#1-when), [running it](#7-running-it) |
| Removal | `Removing` is set only right before Git runs, and a process in the way keeps the worktree as `Kept` with `InUse`; a removal cut off is finished or kept safely, as guarantees 2j's stage designs | This design, and Tommy, 4 Dec 2026, for the guarantees | [removing](removal.md#4-removing) |
| Removal | Which session finished changes only a removal's timing; an open pull request keeps a worktree; gate 1 times the old sibling folders by the evidence | This design | [evidence](removal.md#2-evidence-that-permits-removal), [gates](removal.md#3-gates) |
| Removal | Recreated evidence, read from `recreations`, holds until new work appears; while it has no new work, a recreated worktree's branch is deleted only at its journalled head | This design | [evidence](removal.md#2-evidence-that-permits-removal) |
| Removal | GitHub's branch deletion turned on before 2j; a launch is refused in a worktree being removed or kept as stuck | This design | [running it](#7-running-it), [the work](tabs-and-work.md#12-the-work) |
| `tj recover` | L13's forms and folder scope | Tommy, 4 Dec 2026 | [L13](decisions.md#13-l13-tj-recovers-forms-for-one-session-listing-and-search) |
| `tj recover` | Every reopening form checks for an update first; a session counts as reopened once its launch is confirmed; reopened tabs get the folders' variables | This design | [`tj recover`](recovery.md#1-tj-recover) |
| `tj recover` | Each kind of worktree opens only on a branch or commit recorded for the session; an operation in progress counts as its branch; a registered worktree is restored in place | This design | [`tj recover`](recovery.md#1-tj-recover) |
| `tj recover` | A recreation records the branch or head only for the sessions its journal entry lists | This design | [`tj recover`](recovery.md#1-tj-recover) |
| `tj recover` | Found by ID only until #310 names tabs; sessions in no repository reopen under "Other folders"; a session with a running wake turn isn't opened; a handoff recipient gets a worktree of its own, from 3b | This design | [`tj recover`](recovery.md#1-tj-recover) |
| Tracker | An Azure transition is owed only for a tracked session's linked pull request that a look saw open while 2l was installed and `complete = "allow"` was set, and later saw merged, once each, retried while pending and given up after 7 days; an open item stays watched until seen closed | This design | [completing the tracker item](tabs-and-work.md#5-completing-the-tracker-item) |

<details>
<summary>Change log</summary>

The change log records changes of approach only. Each review pass, its findings and their dispositions are in the PR body of [#151](https://github.com/tjentic/tjentic/pull/151).

| Date | Change |
| --- | --- |
| 1 Dec 2026 | First proposal, after reading TJ Agents' closeout, cleanup and recovery plans and code, TJentic's session store, waits and recovery, and nine other tools that run agents in worktrees |
| 1 Dec 2026 | Revised: step 2i split into 2i to 2l; L11 added; a removal Git refuses can end as stuck; TJ never deletes files itself or prunes |
| 2 Dec 2026 | Tommy's review ([4.1](#41-tommys-review-2-december-2026)), then revised for it: a session's tab recorded apart from its work, `tj recover --open`, claims replaced by recorded and corroborated pull requests, and the `pull_request` tool (L12) |
| 3 Dec 2026 | Accepted by Tommy: L1, L2, L4's changed checks and L12. Then: Azure transitions recorded and applied once; a missing worktree recreated from its journal; a new `tj codex` launch binds its thread while Codex runs |
| 4 Dec 2026 | Changed while building 2i and 2k in [#278](https://github.com/tjentic/tjentic/pull/278), [#279](https://github.com/tjentic/tjentic/pull/279), [#285](https://github.com/tjentic/tjentic/pull/285) and [#287](https://github.com/tjentic/tjentic/pull/287): only Kitty trusted; an ending decided from how the client exited; Codex binding timings |
| 4 Dec 2026 | Tommy decided L13, `tj recover`'s forms and folder scope; L14, the judged finish; and L15, `tj finish` with no argument |
| 4 Dec 2026 | Restructured for Tommy's decision to make TJ Rust only ([#330](https://github.com/tjentic/tjentic/issues/330)): each part built after the switch, on TJ's fresh database, with the earlier pull requests as reference implementations; how 2j installs reduced to two guarantees |
| 4 Dec 2026 | Whether the parts migrate forward became an open question; a requirements page written; Tommy gives each repository's removals to a store by confirming its preview |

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
| Corroborated | Linked to a session by three independent facts agreeing, its head repository, its head branch and a recorded commit in its commit list, when no TJ tool recorded the link ([which pull requests are the session's](tabs-and-work.md#21-which-pull-requests-are-the-sessions)) |
| Disposable | Ignored output a project declares rebuildable, in `.tjentic/config.toml` |
| Ending | How a launch ended, recorded by the session process that saw it: `quit`, `tab-closed`, `hangup`, `terminated`, `crashed`, `finished` or `not-started`, or, for a launch from #330's baseline, the text it recorded. A launch with no ending whose process is gone reads as `lost`. |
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

- TJ Agents: [merge-worktree-cleanup](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/merge-worktree-cleanup/MERGE_WORKTREE_CLEANUP_PLAN.md), [verified-self-close](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/verified-self-close/GOAL.md), [verified-terminal-cleanup](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/verified-terminal-cleanup/GOAL.md), [outcome-verified-completion](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/outcome-verified-completion/GOAL.md), [prune-worktrees](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/.agents/engineering/utility/prune-worktrees/SKILL.md), [recover-agents](https://github.com/tj-agents/core/blob/1851c00c0e31a45a3784b7adf4aa4d5f92a03723/.agents/machine/utility/recover-agents/SKILL.md), [SessionCloseOperation](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/SessionCloseOperation/PLAN.md), [completion-ownership](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/completion-ownership/GOAL.md), [concurrent-session-close](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/concurrent-session-close/GOAL.md), [reaper-startup-handshake](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/reaper-startup-handshake/GOAL.md), [BUGS and MISTAKES](https://github.com/tj-agents/core/blob/8b5aa384992434a387c329df2843d6eb78a50f0b/BUGS.md), [PR #121](https://github.com/tj-agents/core/pull/121), the Rust [closeout](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/closeout.rs) and [lifecycle](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/lifecycle.rs), and [`tj recover`](https://github.com/tj-agents/agent/blob/475d4d591c5b1e2963c7ea5feb281d7aad52d7e0/.agents/agent/runtime/tj_recover.py).

  `plans/close-finished-sessions/GOAL.md` never existed in Git.
- Conventions, at the pins above: [`dev:pull-requests`](https://github.com/tjentic/dev-standards/blob/08fd926/plugins/dev/skills/conventions/pull-requests/SKILL.md) (cleanup after the merge), [`dev:work-items`](https://github.com/tjentic/dev-standards/blob/08fd926/plugins/dev/skills/conventions/work-items/SKILL.md) (In Review, resolving), [`dev:branching`](https://github.com/tjentic/dev-standards/blob/08fd926/plugins/dev/skills/conventions/branching/SKILL.md) (worktree location, persistent branches).
- Other tools: the commits and issues linked in [what other tools do](#11-what-other-tools-do).
- Microsoft: [work item type states](https://learn.microsoft.com/en-us/rest/api/azure/devops/wit/work-item-type-states/list?view=azure-devops-rest-7.1) and [linking GitHub to Azure Boards](https://learn.microsoft.com/en-us/azure/devops/boards/github/link-to-from-github?view=azure-devops).
- [Cache Directory Tagging Specification](https://bford.info/cachedir/).
