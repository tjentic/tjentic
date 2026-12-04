# Finished sessions close themselves, and `tj recover` reopens the rest

| Fact | Value |
| --- | --- |
| Status | Proposed 1 Dec 2026, revised the same day after ten independent review passes. Tommy reviewed it on 2 Dec 2026, accepting seven decisions and reopening L2 and how TJ learns a session is finished ([his review](#41-tommys-review-2-december-2026)). Revised for both on 2 Dec 2026, reviewed independently, and proposed again. Accepted by Tommy on 3 Dec 2026: L1, L2, L12 and L4's changed checks, as recommended ("just get on with all of this", [recorded on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7389813370)). |
| Item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Outcome asked | Tommy, 1 Dec 2026: `tj recover` with no arguments, at a repository's root, reopens every unfinished agent session, each in its recorded worktree, each in a tab of the existing terminal window. When an agent's work is finished, TJ ends that session, removes its worktree and branch, and updates the tracker item's status: nobody by hand, no agent asked. Tommy, 2 Dec 2026: a tab's state and a session's work are two recorded facts, and `tj recover --open` reopens the sessions that were open when they stopped. |
| Scope | What TJ records about a session's tab and its work, how TJ learns the work is finished, ending a finished session, removing worktrees and branches, completing tracker items, and `tj recover` |
| Build | New parts [2i](core.md#step-2i-finished-work), [2j](core.md#step-2j-worktree-removal), [2k](core.md#step-2k-tj-recover-reopens-unfinished-sessions) and [2l](core.md#step-2l-azure-boards-items) of the core design's step 2, and [3b](core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool) after step 3, with cases carried into steps 5, 7, 8 and 9 |
| Code read | `main` at [`28d519a`](https://github.com/tjentic/tjentic/commit/28d519a), 1 Dec 2026, and again at [`f2d5d67`](https://github.com/tjentic/tjentic/commit/f2d5d67), 2 Dec 2026, for the launcher's ending and the session store |
| Standards followed | The marketplace's pins on 2 Dec 2026: `dev-standards@08fd926`, `rust-standards@7671982` (Rust and Diesel), `documentation-standards@9be7801`, `agent-standards@42d7fba`, `personal-standards@886131b`, `github-standards@a29436f`, `python-standards@9459894` |

### In 30 seconds

- **TJ records two facts about every session: its tab and its work.** Each launch records how its tab ended: you closed it, TJ ended it, or it stopped while open, as at a shutdown, a crash or a killed process. A closed tab is recorded only when the session process saw you quit with its terminal still up, or saw that one tab hang up while the terminal ran on and nothing was logging out or shutting down. Everything else counts as stopped while open, so a mistake brings a tab back rather than losing one. A session's work is unfinished until an outcome holds, whatever happens to its tab.
- **TJ learns that work is finished from facts, never from one signal.** You or the agent declare it, with `tj finish` or TJ's `finish` tool. Or a pull request that is the session's merges, or its item closes, and nothing of its work is left anywhere else. TJ knows which pull requests are a session's because the session records them through TJ's own tools as it opens them. Where no tool recorded one, TJ links it only when four independent sources agree: TJ's launch records, the worktree's Git `HEAD` log, the commit itself and GitHub.
- **A finished session ends between turns, then its worktree goes.** TJ waits for the turn to end and a minute of quiet, and never ends a session whose tab is in front of you. It ends the client and exits, and the terminal closes the tab. Only then does the background runtime remove the worktree and its local branch. It checks ten gates, and checks them again just before it removes anything. Commits found only in Git's history are saved first, and any doubt keeps the worktree and says why. It never touches the primary checkout, a worktree outside `.worktrees/` except merged ones in the old sibling folders after the quiet hour, a locked one, or one that holds another repository. A removal never relies on which session finished: Git and GitHub must prove that everything in the worktree is merged.
- **`tj recover` reopens every unfinished session, and `tj recover --open` every session that was open when it stopped.** Both work in any checkout of a repository. Each first asks GitHub what finished while TJ wasn't running, then reopens that repository's sessions at once, each in its recorded worktree, in new tabs of the current Kitty window. A worktree that has gone is recreated, and the command reports what it reopened.
- **Five parts build it:** 2i, a session's tab and work; 2j, worktree removal; 2k, `tj recover` reopening; 2l, Azure Boards items; 3b, ending finished sessions with the Codex driver, and TJ's `worktree`, `pull_request` and `finish` tools. Each has acceptance cases, including one for each of TJ Agents' failures.

---

## 1. The problem

| Problem | Effect | Fixed by |
| --- | --- | --- |
| Nothing records whether a session's work is finished. The store's `Ended` state means the tab closed. | After step 2c merged in [PR #143](https://github.com/tjentic/tjentic/pull/143), its session still showed in `tj recover` like unfinished work | [How TJ learns the work is finished](#32-how-tj-learns-the-work-is-finished) |
| Every launch that started ends with the reason `closed`, whatever happened ([`lease.py`](../src/tjentic/sessions/lease.py)), and a launch killed outright, as at a power loss, records nothing | A tab you closed, a shutdown and a crash look the same, so nothing can reopen only what was open when the machine stopped | [A session's tab](#31-a-sessions-tab-and-its-work) |
| TJ records a closeout receipt when a watched pull request merges ([`wait.rs`](../tj/src/domain/wait.rs)), and `tj-listener` prints it once ([`cli.rs`](../tj/src/cli.rs)). The same save closes the workflow item's phase, so `tj handoff` stops treating the item as owned, but nothing acts on the session | The merge changes nothing about the session or its worktree | [Watching for it](#33-watching-for-it) |
| Nothing removes a worktree | About 40 worktrees on 1 Dec 2026, of which 14 were merged and idle and were removed by hand. This clone still has 29, listed in [running it](#7-running-it). | [Removing a worktree](#35-removing-a-worktree) |
| The store has a worktree column and a claims table, but the launcher never claims a worktree, and nothing ties a pull request to one session's work. `tj handoff` opens its recipient in the sender's worktree. | This design's own handoff on 1 Dec 2026 placed it in `.worktrees/core-step-2a`, which held another session's branch | [Which pull requests are the session's](#which-pull-requests-are-the-sessions) |
| `tj recover` only lists conversations, and `--resume` refuses when the recorded folder is gone ([`docs/sessions`](../docs/sessions/README.md#find-a-past-conversation)) | After a reboot each session is found and resumed by hand, one at a time | [`tj recover`](#37-tj-recover) |
| No launch records its tab: the Python launcher never passes `--terminal-kind` to `sessions open` ([`lease.py`](../src/tjentic/sessions/lease.py)) | TJ couldn't find a tab to close if it tried | TJ never needs to: [ending a finished session](#34-ending-a-finished-session) |

The obvious shortcuts fail, and TJ Agents tried most of them ([its failures](#61-tj-agents-failures-as-acceptance-cases)):

- **Asking the agent to close itself or run a cleanup skill.** For days, sessions reported "closed and cleaned" when they weren't. Closing depended on agents running scripts, which finished sessions skipped at least five times. Agents couldn't find their own tab or, inside a sandbox, their own identity, and the running session held the worktree. One repair cost 428 tool calls.
- **A client hook at the end of a turn.** The [principles](../AGENTS.md#principles) rule hooks out, and TJ Agents' two `Stop` callbacks returned contradictory verdicts for one close.
- **"Remove every worktree whose pull request merged" with `git worktree remove --force` and `git branch -D`.** Klaus, claude-squad, ccmanager and Crystal do this, and lose work ([other tools](#11-what-other-tools-do)). Without `--force` Git isn't safe either. Tested on Git 2.56.1 ✔, `git worktree remove` deleted all of the following:
  - a worktree nested inside the one removed, with its untracked file;
  - an untracked file, under `status.showUntrackedFiles=no`;
  - an independent repository with its own commits, inside an ignored folder;
  - an edited file marked `skip-worktree`.

  It also left commits that only the worktree's `HEAD` log reached unreachable. On this machine `~/projects/tjentic/tjentic` is itself a linked worktree whose pull request merged, and it holds `.worktrees/` with the live sessions, this one included.
- **"The branch in the session's folder merged, so the session is done."** Every session started in `~/projects/tjentic/tjentic` would be finished on sight, because that checkout sits clean at the head of merged [PR #2](https://github.com/tjentic/tjentic/pull/2). This design's own session, placed in another session's worktree, would have finished when that session's pull request merged.
- **Removing worktrees by age.** It is safe only where every change is committed automatically, which no client does.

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
| How each launch's tab ended, and so each session's tab | Merging, which [step 3](core.md#63-step-3-codex-driver-and-relay)'s merge tool does | GitHub, through your `gh`: pull requests by branch, issue state, rulesets |
| Each session's work, which pull requests are its own, and how it finished | Deleting remote branches ([L7](#4-decisions)) | Azure Boards: work item state and the states of its type |
| Watching pull requests and items | Moving an item to In Review when its pull request opens, which [`dev:work-items`](#sources) asks of agents today: deterministic, so TJ's to take over, recorded in the [plan](../plans/migration/PLAN.md#tracker-item-creation) | Git |
| Ending a finished session between turns | Ending a subagent, which `close_agent` does in [step 5](core.md#65-step-5-delegation-on-codex-and-tj-open) | The process table, and logind on Linux |
| Removing worktrees and local branches | Worktrees outside `.worktrees/`, which are reported and never removed, except merged ones in the old `<checkout>.worktrees/` sibling folders after the quiet hour | Kitty's remote control |
| Completing Azure Boards items ([L8](#4-decisions)) | Tabs in tmux and Windows Terminal, a recorded gap | The store, and each session process over the runtime's socket |
| `tj recover`, `tj recover --open`, `tj finish`, `tj status` | Sessions recorded before step 2i, which are listed and never reopened by themselves ([L10](#4-decisions)) | Git's `HEAD` log of each worktree under `.worktrees/` |
| TJ's `worktree`, `pull_request` and `finish` tools | Processes that escape with `setsid`, the cgroup gap the [core design](core.md#the-terminal-process-groups-and-ending-a-session) already records | |
| | A board or TUI of items and their sessions, which the [plan](../plans/migration/PLAN.md#the-developers-workflow) records as later work | |

This page uses the command names that stay after [cutover](core.md#68-step-8-cutover-to-one-tj). Until then the Rust commands are `tj-listener finish`, `tj-listener status` and `tj-listener recover`.

---

## 3. The plan

### 3.1 A session's tab and its work

From [step 2i](core.md#step-2i-finished-work). TJ records two facts about every session, apart from each other. Its **tab** says whether you had it open. Its **work** says whether what it was doing is done. Closing a tab never finishes work, and finished work closes a tab only by [ending the session](#34-ending-a-finished-session).

**The tab.** The session process records how its launch ended, from what it saw itself: the Python launcher until each client's driver replaces it. Each Rust driver records the same endings from the same evidence: `tj-listener codex` from step 3 and `tj-listener claude` from step 7, each carrying step 2i's ending cases. A session's tab is its last started launch's.

| What the session process sees | Recorded ending | Tab |
| --- | --- | --- |
| The launch is running | None yet | Open |
| The client exits with status 0, no hangup or terminate signal has reached the session process, and its terminal hasn't hung up: polling it reports no hangup (`POLLHUP`). You quit it, with `/exit` or Ctrl+D. | `quit` | Closed by you |
| The launch's own terminal reports a hangup (`POLLHUP`), whatever the client's exit status, and four facts agree. A `SIGHUP` alone isn't enough: a crashed or killed shell, or `kill -HUP`, sends one while the tab is still open. The terminal process, the parent of the launch's session leader, is Kitty and is still running 3 seconds later. Any other parent, such as a flatpak or systemd helper that outlives the terminal, can't be trusted to be it, so that hangup records `hangup`. A launcher that can't find the parent keeps watching its terminal for the hangup. logind isn't preparing to shut down. Your logind session isn't `closing`, as it is once a logout has ended with processes still running. `systemctl is-system-running` doesn't answer `stopping`. | `tab-closed` | Closed by you |
| Any other hangup: a `SIGHUP` with no `POLLHUP` on the terminal, the terminal went too, or the system or your login session is stopping | `hangup` | Stopped while open |
| `SIGTERM`: systemd stopping your session at logout or shutdown, or a `kill` | `terminated` | Stopped while open |
| The client exits non-zero or by a signal, with no hangup | `crashed` | Stopped while open |
| TJ ended it because its work finished, or because you ran `tj finish` on it | `finished` | Closed by TJ |
| No ending recorded, and its process is gone. On Linux TJ compares the boot's ID and the process's start in clock ticks after boot, from `/proc`, which a clock change doesn't move; on Windows, the process's creation time. Both are recorded when the launch binds. For a launch bound before the upgrade, the runtime's first start after it fills them from `/proc` if its wrapper still runs, matched by process ID and the recorded start time. | None: TJ derives `lost` whenever it reads the launch, and never stores it | Stopped while open |
| The client never started | `not-started`, as today | The launch before it decides |

| Rule | Why |
| --- | --- |
| A tab is closed by you only when the session process saw you quit the client with its terminal still up, or saw all four facts of a closed tab | Closing one Kitty tab sends its program `SIGHUP` and leaves Kitty running ✔. Claude Code 2.1.332 exits with status 0 when its terminal hangs up ✔ (by the reviewer), so the exit status alone can't tell a quit from a closed tab. Polling a terminal reports `POLLHUP` at once after it hangs up, and nothing before ✔. A terminal that quits, as Kitty does when KDE logs out, is gone within half a second of the hangup ✔, and systemd sends `SIGTERM` to whatever is left. The facts come from the kernel's signal and terminal, the process table, logind and systemd, so no one of them decides. |
| Every other ending counts as stopped while open | A wrong "stopped" costs a tab that `tj recover --open` reopens and you close again. A wrong "closed" costs a session you wanted that doesn't come back. |
| After a hangup the launcher waits those 3 seconds, writing nothing to the terminal, then records the ending and exits | The process that saw the ending records it. Killed meanwhile, as at a shutdown, it records nothing, which reads as `lost`. |
| `lost` is derived, never stored | A stored `lost` is permanent: a check that went wrong once would end a running launch for good, its real ending would then be refused, and `--open` could open it a second time. Derived, it is right again at the next read. |
| Launches that ended before step 2i's migration say `closed`, and their tab is unknown | It means "ended, cause not recorded". The new endings have new names, so history needs no rewrite. |
| A launch still unended when the migration runs belongs to the cutover. However its old launcher ends it, `closed` included, its tab counts as stopped while open, and its session's work is untracked rather than unknown. | An old launcher records `closed` for every ending, so nothing it records can be a close. Without this, the first shutdown after the upgrade would leave every session that was open out of both forms of `tj recover`. The first `tj recover --open` after it reopens what was open, and a session whose launcher was killed before the upgrade comes back once too. |

Without logind and systemd, TJ can't confirm the system isn't stopping, so a hangup is recorded `hangup`: a tab you closed may come back with `--open`, and nothing is lost. Windows has no hangup, so there every ending except `quit` and `finished` counts as stopped while open, until a Windows Terminal adapter exists. What KDE's logout and shutdown look like to a launcher is an [open question](#8-open-questions), checked by hand before 2i merges. If any of them would be recorded as a close, the rule changes first.

**The work.**

| Work | Meaning |
| --- | --- |
| Unknown | Recorded before step 2i, and ended before its migration. `tj recover --list` shows it, and neither form of `tj recover` reopens it ([L10](#4-decisions)). |
| Untracked | Since step 2i, with no work of its own |
| Unfinished | It has work of its own, and no outcome in [3.2](#32-how-tj-learns-the-work-is-finished) holds |
| Finished | An outcome holds, recorded with when and its evidence |

A session's own work is any of these, each a fact TJ records or reads:

- **Its item:** a tracker item linked to it, as the store's links record today.
- **The worktree it started:** a worktree under `.worktrees/` where it was the first session TJ launched since Git made the worktree, or one TJ's `worktree` tool made for it. A worktree has one starter, recorded when TJ first sees it, and that never changes.
- **Its commits:** commits made in a worktree under `.worktrees/` while it was the only session there, its **own commits**, and **shared commits**, made while it was one of several. Shared commits link no pull request, but they are work, so each session that made them is unfinished until they are merged ([which are its own](#which-pull-requests-are-the-sessions)).
- **Its pull requests:** those recorded for it through TJ's tools, or linked by corroboration ([the same](#which-pull-requests-are-the-sessions)).

A session **is in** a checkout while its running launch began there, or while TJ's `worktree` tool has made that worktree for its running launch. A session in a checkout outside `.worktrees/`, such as the primary checkout or `~/projects/tjentic/tjentic` here, has no worktree of its own. Those checkouts are yours, and you work in them too: TJ never removes them, and can't tell your commits there from a session's. So commits there aren't a session's work and link no pull request to it. A conversation there finishes by a pull request TJ's tools recorded for it, by its item or by a declaration, once nothing is left. From 2i, a new `tj codex` launch is bound to its thread while Codex runs: the launcher looks every few seconds for the attested thread, the rollout holding its launch label, and binds it once found, rather than after Codex exits. A hangup or `SIGTERM` therefore can't leave a session that has had a turn unrecorded. Until it is bound, its launch counts as a session in its worktree. A launch that ends unbound is listed by `tj recover --list` as a conversation TJ can't name, and isn't reopened. A session TJ records as another's subagent counts as its parent: it is never a second session in a checkout, and its commits are its parent's.

| Rule | Why |
| --- | --- |
| A session gains work of its own at any time, and is then unfinished. It never goes back to untracked. Unknown work stays unknown, whatever TJ records, until `tj recover --resume` tracks the session ([L10](#4-decisions)). | A question that turns into a change is then work to come back to |
| A worktree is identified by Git's folder for it, `.git/worktrees/<id>`, and that folder's creation time. One made again at the path of an old one is a new worktree, with a new starter. | Git makes that folder afresh for a new worktree, and Rust's `Metadata::created` reads its creation time on Linux and Windows (✔ on ext4 here). The `HEAD` log can't be the identity: Git expires its entries, and `git reflog expire --all` in the primary checkout emptied a linked worktree's log ✔ (by the reviewer). |
| A launch in a worktree TJ is removing is refused, saying so | Removal and a new session must never meet in one folder |
| Step 2i's migration drops the store's `worktree_claims` table, and retires `tj-listener sessions claim`, `release` and `claims` | They came from TJ Agents' Agent Store, and nothing uses them: the Python launcher never claims. A claim said who owned a worktree, not who did the work in it. Commits say that, so a session placed in another session's worktree, as this design's own was, is finished only by work of its own. |

Given up: a session started in a worktree and then abandoned stays unfinished until `tj finish`.

### 3.2 How TJ learns the work is finished

From [step 2i](core.md#step-2i-finished-work). Every outcome comes from a source that records it as a fact: TJ's own commands and tools, GitHub, the tracker and Git. One judgement is left: which pull requests carry a session's work when no TJ tool recorded them. TJ makes it only when several independent facts agree.

| Outcome | TJ records it when | Source of truth |
| --- | --- | --- |
| Declared | You run `tj finish <session>`. Or the agent calls TJ's `finish` tool and its checks pass ([L4](#4-decisions)). | TJ's own command and tool |
| Merged | At least one pull request is the session's, every one of them is merged or closed, at least one merged, and nothing is left. | GitHub's state of each pull request |
| Item closed | The session's item is closed on GitHub, or in a `Completed` or `Removed` category state on Azure Boards, and it closed after the session was linked to it. The session has no pull request, and nothing is left. An item already closed when the session was linked, such as one reopened for a follow-up, finishes nothing until it is reopened and closed again. TJ records each link's item state at its first look after the link, so a later look that sees it closed decides, and no clocks are compared. A session linked to several items finishes this way only when every one is closed, each after its link. | The tracker's state |

**Nothing left** holds when all of these do. TJ's `finish` tool checks the same ([L4](#4-decisions)).

- No pull request of the session's is open.
- Each of its own and shared commits that a local branch or a worktree's `HEAD` still reaches is merged: it is in the fetched head of a merged pull request of this repository, whoever's it was, an ancestor of one, or the freshly fetched default branch.
- Each worktree under `.worktrees/` it has been in, while the worktree exists and no other session has been in it since, has no changes, as [gate 7](#35-removing-a-worktree) checks them, and its `HEAD` is merged in the same sense.
- Each checkout outside `.worktrees/` that it is in or was in holds nothing it left there, whether or not its tab is still open. Call a time **alone** when a launch of the session was running there and no other session was. Then the checkout has no commit that a local branch or its `HEAD` still reaches, that is neither merged, as above, nor reachable from a remote-tracking ref TJ just fetched, and that its `HEAD` log moved to while alone, in the same second as the commit's committer time. It also has no change that appeared while alone. TJ snapshots the checkout's changes, by path and the hash of their content, when any launch there binds or ends, at every look, and before the runtime exits. Between two consecutive snapshots the same sessions were there throughout, so each change is dated to the pair that first saw it. A change first seen by a snapshot that also finds a launch there gone with no ending, or by the first snapshot after the runtime was down, isn't counted, because TJ can't tell when it appeared. Commits on a remote, and changes not dated to a time alone, are yours or another session's, and are listed, not counted.

| Rule | Why |
| --- | --- |
| The worktree is compared with the pull request's head, which TJ fetches as `refs/pull/<n>/head`, not with the base branch | Squash and rebase merges then count, and so does a head GitHub moved past the worktree's, such as with an accepted suggestion. A commit made after the merge, a second pull request or a change not yet committed keeps the work unfinished. |
| A commit is merged when any merged pull request of the repository carries it, not only one of the session's | A shared commit links no pull request, and a squash or rebase merge rewrites a commit, so only the head GitHub merged still holds it. Whose pull request merged it doesn't change whether it is left. TJ asks GitHub which pull requests carry each commit not yet known merged (`Commit.associatedPullRequests`), and checks the commit is in each one's fetched head. A commit GitHub has never seen can't be merged, so the question misses nothing. |
| A worktree back on the default branch holds nothing | That is what [`dev:pull-requests`](#sources) tells agents to do after a merge |
| A session with pull requests of its own isn't finished by its item | An item can span several pull requests, as #150 does. A build's pull request may close it while another session's work is still under way. Commits not yet merged are left, so they keep a session unfinished too. |

#### Which pull requests are the session's

Most deterministic first:

1. **Recorded.** The session tells TJ as it happens, through TJ's own tools. TJ's `pull_request` tool pushes the branch, opens the pull request and records it for the session ([L12](#4-decisions)): from step 3b for Codex and step 7 for Claude, as with the `worktree` and `finish` tools. `watch_pull_request`, which both launchers serve today, records the pull request and the head a session waits for. A pull request TJ's tools recorded is the session's wherever the session is, inside `.worktrees/` or not. Once the `pull_request` tool exists, TJ launches each client with `gh pr create` disallowed, alongside `gh pr merge`, which the core design's drivers disallow. That is a guardrail, not a lock: `gh api` gets round it, and corroboration covers what slips through.
2. **Corroborated.** A pull request no tool recorded is the session's only when every fact below holds. Each comes from a different source and rules out a different mistake.

| Fact | Source | Rules out |
| --- | --- | --- |
| Its head repository is this repository, by GitHub's ID | GitHub | A fork's branch of the same name, and the spelling of a renamed remote |
| Its head branch is one the worktree had checked out while the session was in it | The worktree's `HEAD` log, which records every checkout | Another session's pull request stacked on this branch |
| Its head contains one of the session's own commits that its base branch didn't already hold when the pull request was opened, so the commit is part of what the pull request brings. The worktree's `HEAD` log moved to that commit while the session was the only session in the worktree, in the same second as the commit's committer time. | TJ's launch records, the `HEAD` log, the commit itself and the pull request's base | A colleague's newer branch cut after the session's commit merged; a pull request merged before the session arrived; an old branch name checked out again; a commit made elsewhere and checked out here; work done while another session was there too; a session that only looked |
| That commit is in the head GitHub holds, fetched as `refs/pull/<n>/head` | GitHub and Git | A local branch that differs from what merged |

✔ On Git 2.56.1, a commit, an amend, each commit a rebase replayed and a cherry-pick each wrote their `HEAD` log entry in the same second as their committer time. A checkout of an existing commit wrote its entry later than the commit's time. TJ records each own and shared commit, and each branch the worktree had checked out while the session was in it, as it reads them. It records a corroborated link when it finds it, with the commit that made it. So a pull request opened after the worktree went, or after its log expired, is still linked.

Not used, because each is one signal that is wrong on its own:

- The branch in the session's folder merged. That finishes every session started in a checkout whose branch merged long ago.
- A merge time compared with a launch time, which mixes GitHub's clock with this machine's.
- The agent's shell commands. TJ Agents parsed them and missed merges made elsewhere ([case 11](#61-tj-agents-failures-as-acceptance-cases)).
- The agent saying it is done, other than through the `finish` tool.
- Inactivity, which ends a session that is waiting for your answer.

**Rules.**

- **A merge counts only while the worktree still matches it.** If the worktree gains changes, commits or a new pull request before TJ starts removing it, and no other session has been in it since the finish, the session is unfinished again. Where another session has been in it, the change is that session's, so the first stays finished and the gates keep what is new. The other outcomes stay, because nothing in the worktree decides them, until the session runs again.
- **A finished session that runs again is read again.** While a launch of a finished session runs, after `tj recover --resume` for example, every look reads the checkouts it is in. A new own commit, a new pull request of its own, or changes in a worktree only it is in make its work unfinished again, whatever its outcome, so `tj recover` reopens it after a shutdown.
- **TJ reads each checkout's branch, head and new `HEAD` log entries at every look**, for every checkout of the repository that a session neither finished nor unknown is in or was in, and every checkout a running launch of a finished session is in, and records what it finds. It reads on from the last entry it recorded, found by its time and commit, not by its place in the file. A log that shrank or lost its first entries has expired, not been recreated.
- **A removal never relies on a link.** A wrong link can only end a session early, which `tj recover --resume` undoes, in a recreated worktree if need be ([L6](#4-decisions)). A worktree goes only when Git and GitHub prove that everything in it is merged or in the default branch ([3.5](#35-removing-a-worktree)).
- **This replaces a plan rule.** The [plan](../plans/migration/PLAN.md#candidate-feature-merges) says "A merged PR alone cannot finish a session". The rule existed because TJ Agents' agent had to deliver its final result before it closed itself. Here TJ ends a session only after its turn ends, and keeps the final message readable ([ending](#34-ending-a-finished-session)). So the merge of the session's own pull requests, with nothing left, is the finished fact. The plan's row is updated in this change.

Given up:

- A session that reviews or merges a pull request someone else wrote, and commits nothing, finishes by its `finish` tool or `tj finish`, or by that pull request merging if it registered it with `watch_pull_request`.
- Shared commits, made while two sessions were in one worktree, link no pull request, so those sessions finish by a recorded pull request, their item or a declaration, once the shared commits are merged. Two sessions that `tj recover` reopens in one worktree share it again. Today's handoff opens its recipient in the sender's worktree and meets this until step 8 gives each recipient a worktree of its own.
- A session that works in a worktree through absolute paths from another folder isn't in it, so its commits there aren't its own until step 3b's `worktree` tool puts it there.
- A rebase run with `--committer-date-is-author-date` keeps the old commit times, so the commits it replays aren't counted.
- A `HEAD` log entry Git expired before TJ read it, after 90 days by default, is gone. TJ reads at every look, so only entries written while no runtime ran for that long are lost.
- Commits that no branch reaches any more, such as those an amend or a rebase replaced, or those on a branch deleted unmerged, keep nothing unfinished. Removal saves them as refs ([3.5](#35-removing-a-worktree)); in your checkout they stay in Git's history until it expires them.
- In your checkout, a session's edit counts by its path and content, so a later edit to the same file by you replaces it, and a change TJ couldn't date counts for no one. Both are listed.

### 3.3 Watching for it

From [step 2i](core.md#step-2i-finished-work). The background runtime does the watching: it holds every session's work, and only it outlives every session.

| When | What the runtime does | Why |
| --- | --- | --- |
| While it runs | For each repository with an unfinished session, a pending removal or a worktree to sweep, one GraphQL request through `gh`. It asks for the pull requests of every watched branch, one alias per branch, with branch names passed as variables, for each recorded pull request by number, and for the state of every linked issue. A watched branch is one the `HEAD` log shows checked out in a worktree under `.worktrees/` that an unfinished session is or was in, or the branch of any worktree due for a sweep, including hand-made ones and those in the old sibling folders, so their merges are seen too. Before it asks, it reads each such worktree's branch, head and new `HEAD` log entries, two quick Git reads, and records its starter and any commits that are a session's own. It uses the wait loop's existing cadence: every 15 seconds, backing off to 2 minutes while nothing changes. | One request per repository, not per session. At the fastest cadence that is 240 requests an hour per repository, against GitHub's GraphQL limit of 5,000 points an hour. |
| When it starts | The same, at once | Catches merges made while no TJ ran |
| Before `tj recover` chooses | The same, for the repository it was asked about, for up to 10 seconds | A session whose pull request merged overnight isn't reopened only to close again |
| Before it exits idle | The same, once more | A tab closed last is cleaned up before the runtime leaves |

- **The repository is GitHub's, not the remote's spelling.** TJ asks `gh repo view` once per repository for its name and ID, following renames. Here `origin` still says `tjdevkit/tjterm`, which GitHub forwards to `tjentic/tjentic`. A pull request counts only when its head repository has that ID.
- **The runtime stays running** while a session is open, an unfinished session has an open pull request, or a removal is in progress or waiting for a process to leave. This widens [step 2f](core.md#starting-and-stopping-the-runtime)'s "no pull-request wait remains".
- **It moves its working folder to your home folder when it starts.** A runtime started from a tab would otherwise keep that tab's worktree as its working folder, and so block its removal.
- **GitHub unreachable or `gh` signed out:** nothing changes, and `tj status` says when TJ last looked. Unknown is never finished.
- **`watch_pull_request`'s closeout receipt** no longer finishes a session. It still closes the workflow item's phase in the same save, which is how an item stops being owned for `tj handoff`, and that stays until step 8 moves the item workflow into Rust and gives it another closer. The pull request the tool records is the session's, a recorded link ([3.2](#which-pull-requests-are-the-sessions)).

### 3.4 Ending a finished session

From [step 3b](core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool), with the Codex driver; Claude follows in step 7.

| Step | What happens | Why |
| --- | --- | --- |
| 1 | The runtime records the outcome, and the store sends the session process a message, through the `work_events` outbox, delivered once. A `Finished` event recorded while no launch of the session was running is marked taken at once, so a session you resume later to read is never ended for it. | The runtime knows the forge. Only the session process knows turns, and it owns the client. |
| 2 | The session process waits for a safe point: the turn has ended, no subagent is running, no permission prompt is waiting and nothing is queued | An agent's final report reaches you before anything closes. TJ Agents closed sessions mid-report. |
| 3 | It waits for 60 seconds of quiet ([L5](#4-decisions)). A turn you type holds the session open: the work stays finished, but TJ won't end the session; it ends when you close the tab or run `tj finish`. A turn TJ starts, such as a message, restarts the wait. Just before it ends the session, the process reads the work state again and doesn't end a session whose work is no longer finished. | You may still want the session. The relay sees which turns come from the terminal. |
| 4 | On Kitty, it waits while the tab is the active tab of the focused window | You may be reading it. Typing needs focus, so a draft you are typing is never lost. |
| 5 | It ends the client's process groups as [step 2g](core.md#step-2g-process-groups-and-the-terminal) does (`SIGTERM`, 5 seconds, `SIGKILL`, then escaped descendants), records its launch's end as `finished`, and exits with status 0 | Identity comes from TJ's own launch record, never from inside the agent, never by matching a pattern |
| 6 | The terminal closes the tab, because its program exited. TJ never searches for a tab or closes one itself. Tabs TJ opens don't use Kitty's `--hold`, which would leave a shell there ([`terminal.py`](../src/tjentic/terminal.py) uses it for handoffs today, and step 3b drops it). From step 2k, when a launch in a tab TJ opened fails to start, TJ's launcher keeps the tab open itself, showing the error until you press a key. TJ marks such a launch with a hidden option on its command line rather than an environment variable, so nothing the agent runs in the tab inherits it. | Finding a tab by its title is what failed in TJ Agents: clients rewrite titles. A session you started from your own shell leaves you at that shell, whose folder then keeps the worktree until you leave it. |
| 7 | The runtime sees the launch end, checks that every group it recorded is gone, and only then [removes the worktree](#35-removing-a-worktree) | Removal starts only once the session has let go |

`tj status` lists finished sessions with their outcome, the pull request or item, and the session's last message, read from its transcript through the history adapter. `tj recover --resume <session>` resumes any of them ([3.7](#37-tj-recover)).

`tj finish <session>` ends a running session at the end of its current turn, with no quiet wait: you asked. Until step 3b it only records the outcome, and the worktree waits until you close the tab.

### 3.5 Removing a worktree

From [step 2j](core.md#step-2j-worktree-removal), in the runtime. Only one runtime runs, so only one process ever removes.

**When.** After a session finishes and its processes are gone; for every other worktree under `.worktrees/`, or in an old sibling folder, of a repository TJ has run a session in, at each look; and every minute while a removal waits for a process to leave.

**Evidence that permits removal.** Each is proven by Git and GitHub, never by which session finished.

- **Merged:** a pull request from the worktree's branch merged into its base, the merge commit is in that base branch just fetched, no pull request from the branch is open, and everything the worktree holds is in the merge, as [nothing left](#32-how-tj-learns-the-work-is-finished) compares it.
- **Unused:** its `HEAD` is in the freshly fetched default branch and it has no changes, and either the last session in it has finished work and nothing in it changed since that finish, or nothing in it has changed for a day: its `HEAD` log and every file that isn't ignored are more than a day old. Any other worktree waits the day, because one you created a moment ago looks the same. It also covers one an agent tidied up after its merge, as `dev:pull-requests` says: switching to the default branch leaves no branch to show the merge.
- **Quiet, unless a session in it finished by that merge:** besides merged evidence, TJ first saw the merge at least an hour ago, and nothing in the worktree changed since then: its `HEAD` log and every file that isn't ignored are older than that moment. Both times are this machine's, so GitHub's clock never enters. A session that works there through absolute paths, as agents do until [step 3b](#38-where-a-sessions-worktree-and-pull-requests-come-from)'s `worktree` tool, has no process inside for gate 6 to see. The plan's "recheck the session for pending work" has no session to recheck here, so an hour without Git activity stands in for it.
- **Recreated:** `tj recover` recreated it from a removal journal, and its `HEAD` is still that journal's head, it has no changes, no session runs there, and the session it was recreated for has launched there since and stopped, or never bound within `tj recover`'s wait ([3.7](#37-tj-recover) step 6). So a tab still starting is never left without its folder. Until that has happened, a recreated worktree is removed on this evidence only: merged or unused evidence doesn't make it eligible, whatever its session's outcome. It was proven merged when TJ first removed it, and came back only so a finished session could be read in place, as [L6](#4-decisions) intends.

**Gates.** Every one must hold. All are checked again right before Git runs. TJ reads Git with `--no-optional-locks`, so its own reads never rewrite a worktree's index ✔ by the reviewer.

| # | Gate | Refused when | Why |
| --- | --- | --- | --- |
| 1 | Location | The path isn't `<checkout>/.worktrees/<name>` of the same repository. For merged evidence after the quiet hour, or recreated evidence for a worktree `tj recover` recreated there, an old sibling folder `<checkout>.worktrees/<name>` beside any checkout of the repository also passes. | `dev:branching` puts every worktree under `.worktrees/`. The old sibling folders are where worktrees went before that rule, and Tommy accepted removing them on 2 Dec 2026, so they go once merged and quiet. The rest belong to someone else, such as Claude Code's `.claude/worktrees/`, or `~/projects/tjentic/tjentic` here. They are reported, never removed. TJ never creates a new worktree in a sibling folder. `tj recover` recreates one there only at the path a session was recorded in, because a client finds a conversation by its folder ([L6](#4-decisions)). |
| 2 | Registration | It isn't a linked worktree registered in this repository, its `.git` file and the `gitdir` entry Git keeps for it don't name each other, or it is the primary checkout | Proves it is a worktree of this repository and not its main checkout. Git can't prove it is the same worktree as before: one removed and added again at the same path looks identical (✔ by the reviewer), so nothing here relies on that. |
| 3 | Lock | `git worktree lock` holds it | Claude Code locks the worktrees of its running subagents: two here on 1 Dec 2026. Locking is also how you hold a worktree you want kept. |
| 4 | Nested | A `.git` file or folder lies anywhere below its top, ignored folders included: a nested worktree, a submodule or an independent repository | ✔ `git worktree remove` deleted each with its contents |
| 5 | Unfinished or held | A session with unfinished work is or was in it, a running session is in it, or a workflow item whose worktree it is is on hold (`items.worktree` and `items.hold`, set by `tj workflow hold`, until step 8 retires it) | `tj recover` will reopen that session there; a hold is the plan's explicit "keep this" |
| 6 | In use | Any process has its working folder, its executable or a path on its command line inside it, found through `sysinfo` on Linux and Windows, or on Linux has a file inside it open or mapped, read from `/proc` | An editor, a shell, a language server, or something a session left behind. A session can also run its plugins and tools from another worktree: on 2 Dec 2026 a Claude here loaded its plugin folder and MCP server from a worktree in `tjentic.worktrees/` while working in another (by the reviewer). TJ names it. |
| 7 | Changes | `git status --porcelain=v2 --untracked-files=all --ignore-submodules=none` shows anything; the flag overrides the repository's `status.showUntrackedFiles` ✔. Or an index entry marked `skip-worktree` or `assume-unchanged` has its file present (`git ls-files -v`). Or a merge, rebase, cherry-pick, revert or bisect is in progress. | ✔ Git's own check deleted an untracked file under `status.showUntrackedFiles=no`, and an edited `skip-worktree` file that `git status` doesn't show |
| 8 | Ignored | It holds an ignored entry that is neither a cache, meaning a folder with a [`CACHEDIR.TAG`](https://bford.info/cachedir/), nor matches the project's `disposable` patterns ([L11](#4-decisions)) | A local `.env` or notes in an ignored folder can be someone's only copy. Cargo's `target/`, uv's `.venv/`, and pytest's, mypy's and Ruff's caches mark themselves ✔. |
| 9 | Evidence | Merged, unused, quiet or recreated, as above, doesn't hold. A detached `HEAD` has no branch, so it has no merge evidence. | [3.2](#32-how-tj-learns-the-work-is-finished) |
| 10 | Known | Any fact above couldn't be read | Unknown is not gone |

**Removing.** The store row is the journal, so a removal cut off halfway resumes rather than repeats.

1. Record `Removing`, with the head, the branch and the ignored entries that will go.
2. **Save commits only Git's history reaches.** Some commits in the worktree's `HEAD` log or its branch's log may be reachable from no other ref and not from the merged head: work on a detached `HEAD`, or commits a reset dropped. For each newest such commit, TJ writes a ref `refs/tj/saved/<removal>/<n>`, and the record lists them. Removing the worktree and the branch deletes both logs, and Git would later prune the commits ✔.
3. Check every gate again.
4. Run `git worktree remove <path>`, without `--force`, so Git checks once more.
5. Once the worktree is gone, TJ deletes the local branch if it still exists and its tip is in the merge, the merged head or an ancestor of it, or for an unused worktree in the default branch. It runs `git update-ref -d refs/heads/<branch> <tip>` with the tip it just read, so Git deletes the branch only if nothing moved it since, and then `git config --remove-section branch.<branch>` if that section exists, so a later branch of the same name inherits no upstream. First TJ checks that no other worktree has the branch checked out. It never deletes the default branch, nor a branch a GitHub ruleset protects, the repository's way of naming a branch as persistent. A branch already gone, deleted by an agent as `dev:pull-requests` says, is fine. A branch holding commits the merge lacks is kept, and the record says why. For a recreated worktree, the merge in steps 2 and 5 is the one its first removal proved, which that removal's record keeps.
6. Record `Removed`, with what happened to the branch, only once the folder is gone and Git no longer lists the worktree. An empty folder left behind is not removed.

**When Git refuses.** If a process TJ can name works inside, the removal stays `Removing` and is retried every minute until the process leaves. Any other refusal, such as a file a scanner or indexer holds on Windows, keeps the removal as stuck, with Git's message and what remains. `tj status` reports it once, TJ tries it again only when the runtime next starts, and a launch there is refused.

**Finishing a removal cut off halfway.** A half-deleted worktree fails Git's own check, because its tracked files are missing. While its `.git` file is still there, TJ finishes it with `git worktree remove --force`, the only use of `--force`. It does so only when every gate holds again, with deletions of tracked files allowed, and when the ignored entries present are among those the journal listed. So nothing written since the removal began is deleted, whoever restored the folder, except inside caches the journal listed, which their tools rebuild. Once Git has deleted the `.git` file, `git status` there reads the enclosing checkout instead ✔ by the reviewer, so nothing can be checked: the removal is kept as stuck, with what remains. TJ never deletes files itself, and never runs `git worktree prune`, which acts on every worktree of the repository ✔ by the reviewer. A worktree in `Removing` isn't read for work, and no launch may begin there.

**Kept worktrees.** Each is recorded with its reason: changes, a hidden file, an ignored file, a process and its name, an open pull request, a lock, a hold, a stuck removal, a location TJ doesn't own. `tj status` lists them until they go. A kept worktree is shown, not reported again and again.

### 3.6 Completing the tracker item

From [step 2i](core.md#step-2i-finished-work) for GitHub and [step 2l](core.md#step-2l-azure-boards-items) for Azure Boards. TJ carries out what a merged pull request declares, as the platforms do, and nothing else.

| Tracker | What happens | Why |
| --- | --- | --- |
| GitHub Issues | GitHub closes an issue named by a closing keyword, such as `Closes #150`, in a pull request merged into the default branch. TJ reads the state. It writes nothing. | GitHub already does it. A design pull request says `Refs #150`, and its issue stays open for the build. |
| Azure Boards | For a pull request merged into the default branch, each `fix`, `fixes` or `fixed` directly before `AB#<id>`, in any case, moves that one item. The target is the first state of its type in the `Resolved` category, or the first in `Completed` when there is none, read from the [states API](https://learn.microsoft.com/en-us/rest/api/azure/devops/wit/work-item-type-states/list?view=azure-devops-rest-7.1). An item already in a `Resolved`, `Completed` or `Removed` category state isn't written. The write adds a history line naming the pull request and the merge commit. | This is the [Azure Boards app](https://learn.microsoft.com/en-us/azure/devops/boards/github/link-to-from-github?view=azure-devops)'s default rule ✔. A state or category name before `AB#`, such as `Closed AB#7`, is left to the app, so TJ only ever does what the app would do. Where the app is installed it acts first, and TJ finds nothing to write. |
| Policy | TJ writes to Azure Boards only when the tracker's settings say `complete = "allow"`, as `create = "allow"` gates creating items ([L8](#4-decisions)) | The plan asks TJ to consult the project's policy before transitioning the tracker |
| The item stays open | When every session linked to an item has finished and the item is still open, `tj status` says so | A final pull request that said `Refs` instead of `Closes` would otherwise leave the item open unnoticed. Closing it is a judgement, so TJ shows it rather than closing it. |

**How this fits `dev:work-items`.** The convention says "a merged PR alone does not resolve it". A closing keyword is the pull request's author declaring that merging meets the item's resolution condition. The convention decides whether to write one, and TJ only carries out what was written, as GitHub does. A one-sentence clarification of this is proposed to `dev:work-items` ([delivery](#9-delivery)).

A failed write is retried at the next look. TJ reads the state before each write, so a write whose answer was lost isn't repeated. TJ records each transition it applied, by pull request and item, and never applies one twice: like the Azure Boards app, it acts on the merge, not on every look, so an item a person moves back stays where they put it. A session's finish never waits for its tracker.

### 3.7 `tj recover`

From [step 2k](core.md#step-2k-tj-recover-reopens-unfinished-sessions). `tj recover` has two forms, one for each fact in [3.1](#31-a-sessions-tab-and-its-work) ([L2](#4-decisions)).

| Form | Reopens | For |
| --- | --- | --- |
| `tj recover` | Every session whose work is unfinished, whatever its tab. One whose tab you closed comes back until its work is finished. | The outcome asked on 1 Dec 2026: no unfinished work is forgotten |
| `tj recover --open` | Every session whose tab stopped while open, whatever its work, except work already finished. Untracked sessions, such as a question asked in the primary checkout, come back too. | After a shutdown, a crash or a terminal that quit: your tabs as they were |

Both leave out unknown sessions, subagents and sessions already running, so running both reopens each session once. A finished session is reopened only by `tj recover --resume`.

| Step | What `tj recover` does, in either form | Why |
| --- | --- | --- |
| 1 | Finds the repository of the current folder by its common Git folder, so any of its checkouts works. Outside a repository it refuses and points at `tj recover --list`. Only one `tj recover` reopens a repository's sessions at a time; a second refuses while the first runs, so no session opens twice. | You asked for "at a repository's root". The checkout you call the root here, `~/projects/tjentic/tjentic`, is itself a linked worktree. |
| 2 | Asks the forge about that repository's sessions ([3.3](#33-watching-for-it)), for up to 10 seconds. If it can't, it uses what it last knew and says so. | Work finished while the machine was off isn't reopened |
| 3 | Chooses the repository's sessions that the form reopens and whose last launch's TJ process isn't running, checked as [3.1](#31-a-sessions-tab-and-its-work) checks a lost launch. Subagents are left out, and handoff recipients included. Until [#265](https://github.com/tjentic/tjentic/issues/265) removes `tj handoff --successor`, a predecessor it retired is left out while its successor runs or is itself reopened, so the pair never comes back twice; otherwise the predecessor's own work decides, and nothing it left is dropped. | Subagents come back with their parent, through `resume_agent`. A session already running is never opened twice. |
| 4 | Checks each recorded worktree. A folder under `.worktrees/` that now holds a branch the session never had there, neither the one its last launch recorded when it bound, which no look overwrites, nor one TJ saw it check out there itself (`session_branches`), or that isn't a worktree of the repository any more, isn't opened, and the session is reported. A session that switched or created a branch in its own worktree therefore reopens on it. A launch bound before the upgrade has no recorded branch, so its folder is opened as it is, and a branch other than the one TJ first read there is reported. A folder elsewhere is opened as recorded, whatever branch it now holds, and a changed branch is reported. A missing one is recreated at the same path ([L6](#4-decisions)): one TJ removed from its journal's branch and head, fetching `refs/pull/<n>/head` if the commit is gone. One Git still registers is restored in place from that registration and its index, keeping its branch or detached `HEAD` and any rebase, and is then checked as if it had never gone; TJ never removes a registration to recreate a worktree, and one that is locked, whose index is mid-merge, or whose folder was moved with `mv` into `.worktrees/` or `<checkout>.worktrees/`, found by its `.git` file, is reported, not restored. Any other that TJ recorded as a checkout of this repository comes from the branch of the most recent launch there, of any session, the local branch first and then the remote; without that record TJ can't tell which repository the folder was, as with a clone under `.worktrees/`, so it reports it and makes nothing. Each worktree restored or recreated is reported. A restore is built beside the folder and renamed into place, so one cut off leaves no half-written worktree. TJ never moves an existing branch. If the branch's name now names another commit, as the default branch does after a later merge, a worktree TJ removed is recreated detached at the head its journal recorded, and the report says so; any other such worktree is reported and not opened, as is one with nothing to recreate from. | A session is never opened in another session's worktree or in the wrong folder, a failure the plan already records. Clients find a conversation by its folder, so it can't be opened in another one either. Switching branch in your own checkout is normal and changes nothing. |
| 5 | Opens every tab at once in the current Kitty window: `kitten @ --to $KITTY_LISTEN_ON launch --type=tab --match window_id:$KITTY_WINDOW_ID --cwd <worktree> --tab-title <title> --var tj_session=<session> --keep-focus --env <name>=<value>… -- <command>`, where the command carries TJ's hidden `--pause-on-error` option, and `--env` forwards the variables today's terminal adapter forwards: `PATH`, `CODEX_HOME`, `CLAUDE_CONFIG_DIR`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `LOCALAPPDATA` and `APPDATA`, so a reopened tab uses the same state and client folders, scratch ones in a test, as the `tj recover` that opened it. First it checks that `kitten @ ls` lists that window. | Opening N sessions takes about one startup, not N. TJ Agents trusted inherited terminal variables without checking them. |
| 6 | Reports a session as reopened only once its launch records that the client started: the launcher marks the launch started after the standards check and the client's own start, Codex's `acquire` included, not at bind. It waits 30 seconds for that, and otherwise says what it saw. Before it opens any tab, `tj recover` runs the same self-update as `--resume`, so every tab finds `tj` current and the wait never includes a build. | A tab that started, or a launch that bound, is not a session picked up |
| 7 | Names the other repositories that have sessions the same form would reopen | After a shutdown you needn't remember where else to run it |

The command each tab runs is the installed launcher for its client: `tj recover --resume <session>` until the Rust driver for that client exists, `tj-listener codex resume <session>` from step 3b, and `tj-listener claude` from step 7.

Other forms:

- `tj recover --list` lists this project's conversations, which the bare command does today, now with their tab and their work. 2k adds `--list` to both parsers. `tj-listener recover` reopens only when it is given no listing option; `--list`, `--limit`, `--all` or `--json` list, so the Python listing path keeps working.
- `tj recover <text>` searches, and `tj recover --resume <session>` resumes one, finished or untracked too. A missing worktree is recreated as in step 4, where today it refuses: the Python `--resume` asks `tj-listener sessions recreate <session>` to recreate it before it opens the session. That command ships no later than 2j, with removal, so nothing TJ removes is out of reach, and 2k's reopening uses it too.

Outside Kitty, both forms refuse and name what they found. tmux and Windows Terminal are a recorded gap.

Until cutover, the Python `tj recover` with no query and no option you typed hands over to `tj-listener recover`, so the command you type does this. It decides from the arguments you typed, before it adds its own `--limit` for the listener ([`cli.py`](../src/tjentic/cli.py)). 2k adds `--open` to its parser, and `tj recover --open` hands over to `tj-listener recover --open` the same way.

### 3.8 Where a session's worktree and pull requests come from

From [step 3b](core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool).

- **TJ's `worktree` tool** creates `.worktrees/<name>` on a new `<type>/<name>` branch from the freshly fetched default branch, or on an existing branch to continue its pull request, and records the session that called it as the worktree's starter, in it from then on. `dev:branching`'s location and naming rules thereby become TJ's code, as the [vision](../VISION.md#3-principles) asks of deterministic work.
- **A session launched in a worktree under `.worktrees/`** is its starter if it is the first session there, from step 2i ([3.1](#31-a-sessions-tab-and-its-work)).
- **TJ's `pull_request` tool** pushes the session's branch, checks the body, opens the pull request, links its item and records it for the session ([L12](#4-decisions)). From then on `gh pr create` is disallowed in the clients, like `gh pr merge`, with the same gap.
- **`git worktree add` is disallowed** in the clients, like `gh pr merge`. It is a guardrail, not a lock: `git -C` and scripts get round it, and the plan records the gap.
- **A worktree made by hand** has no starter until a session launches there, so it is removed only with merged evidence after a quiet hour, or unused after a quiet day. While it holds unpublished work, `tj status` lists it as belonging to no session.
- **The handoff** creates its recipient's worktree through the same operation from [step 8](core.md#68-step-8-cutover-to-one-tj). It never opens the recipient in the sender's worktree when that worktree holds another branch: today's case.

### 3.9 What you see

```text
$ tj recover
Asked GitHub about 5 sessions in tjentic/tjentic.
Reopened      claude 7f3a…  docs/150-session-lifecycle    .worktrees/150-session-lifecycle
Already open  codex  019d…  feature/61-self-update        .worktrees/core-step-2a
Recreated     codex  01a2…  fix/42-resume-saved-sessions  .worktrees/fix-42-resume-saved-sessions
              from origin/fix/42-resume-saved-sessions; changes not committed before it was deleted are gone
Not opened    claude 9c1e…  its worktree and branch are both gone
Finished      2 sessions whose pull requests merged while TJ wasn't running; their worktrees were removed
```

```text
$ tj recover --open
Asked GitHub about 7 sessions in tjentic/tjentic.
Reopened      claude 3b9d…  main                          ~/projects/tjentic/tjentic        stopped while open: Kitty quit
Reopened      claude 7f3a…  docs/150-session-lifecycle    .worktrees/150-session-lifecycle  stopped while open: lost
Left closed   codex  5d1c…  you closed its tab at 14:02; tj recover reopens it, because its work is unfinished
```

```text
$ tj status
Finished
  codex 01a2…  Merged https://github.com/tjentic/tjentic/pull/143 at 4b1e0c2, linked by its commit 9f2c1d0
               "Step 2c is merged. Nothing else is open."
               Saved refs/tj/saved/5c0e…/1 (a commit only its HEAD log reached)
Kept worktrees
  .worktrees/store-schema             3 files changed, 1 untracked
  .worktrees/lanes-docs               nvim (pid 41022) is working in it
  .worktrees/notes                    ignored .env is neither a cache nor disposable
  ../tjentic.worktrees/readme-layout  old sibling folder, not merged; goes once merged and quiet
  .claude/worktrees/agent-3f1c        outside .worktrees/, not TJ's to remove
Open items whose sessions have all finished
  #131  https://github.com/tjentic/tjentic/issues/131
```

---

## 4. Decisions

| # | Decision | Outcome | Status |
| --- | --- | --- | --- |
| L1 | How TJ learns a session's work is finished | **Recommended:** outcomes from TJ's commands, GitHub and the tracker. A pull request is the session's when TJ's tools recorded it, or when four independent sources agree. Nothing may be left, except when you declare it finished yourself. | Decided by Tommy, 3 Dec 2026 |
| L2 | What a tab records, and what `tj recover` reopens | **Recommended:** the tab recorded apart from the work, closed only on positive evidence; `tj recover` reopens unfinished work, and `tj recover --open` tabs that stopped while open. The other forms of `tj recover` are [L13](#4-decisions)'s. | Decided by Tommy, 3 Dec 2026 |
| L3 | Which worktrees TJ removes, and how | Only under `.worktrees/`, through ten gates, saving history-only commits first, never with `--force` except to finish its own journalled removal | Decided by this design |
| L4 | A session that never opens a pull request | **Recommended:** TJ's `finish` tool, with checks | Decided by Tommy, 2 Dec 2026; its changed checks on 3 Dec 2026 |
| L5 | How a finished session ends | **Recommended:** between turns, after a minute of quiet, never while its tab is in front, and a turn you type holds it | Decided by Tommy, 2 Dec 2026 |
| L6 | A missing worktree at `tj recover` | **Recommended:** recreate it and say so | Decided by Tommy, 2 Dec 2026 |
| L7 | Remote branches | **Recommended:** turn on GitHub's "Automatically delete head branches" on the tjentic repositories; TJ deletes only local branches | Decided by Tommy, 2 Dec 2026 |
| L8 | Tracker items | **Recommended:** GitHub's own closing; on Azure Boards the app's default rule, with `complete = "allow"` | Decided by Tommy, 2 Dec 2026 |
| L9 | Where it goes in the build order | **Recommended:** 2i, 2j, 2k and 2l in step 2, and 3b after step 3 | Decided by Tommy, 2 Dec 2026; the order is unchanged, and what 2i and 3b build follows L2 and L12 |
| L10 | Sessions recorded before step 2i | Unknown: listed, never reopened by themselves, tracked once resumed; those running at the upgrade are untracked | Decided by this design |
| L11 | Ignored files in a worktree | **Recommended:** caches and the project's `disposable` patterns go; anything else ignored keeps the worktree | Decided by Tommy, 2 Dec 2026 |
| L12 | Recording a session's pull requests | **Recommended:** TJ's `pull_request` tool, from step 3b for Codex and step 7 for Claude, records each pull request for its session, and `gh pr create` is disallowed once it exists | Decided by Tommy, 3 Dec 2026 |
| L13 | `tj recover`'s forms for one session, listing and search | `tj recover <session id>` reopens one session, tried as an ID first and then as a tab name; `--list` lists unfinished work; `--search TEXT` searches; `--resume` is gone | Decided by Tommy, 4 Dec 2026 |

<details>
<summary>L1. How does TJ learn a session's work is finished?</summary>

**Recommended:** the outcomes, links and rules in [3.2](#32-how-tj-learns-the-work-is-finished). Each outcome is a fact that TJ's commands, GitHub or the tracker record. The one judgement, which pull requests are a session's, is recorded by TJ's tools where they exist. Otherwise four independent sources must agree.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| Pull requests recorded by TJ's tools, else corroborated by four sources; nothing left, except your own `tj finish` | Yes | |
| Claims and a pull request number baseline: the first proposal | | A claim says who owned a worktree, not who did the work in it. A session placed in another's worktree became a guest that no merge could finish. Sessions from before step 2i needed settled claims. A pull request counted when its number was above a baseline or TJ had seen it open, so a review session finished when the pull request it reviewed merged. Ten review passes went into those edge cases. A session's own commits replace all of it with a fact Git already records. |
| Recorded pull requests only | | Deterministic, but nothing finishes by a merge until step 3b for Codex and step 7 for Claude. Worktrees would keep piling up until then: on 1 Dec 2026, 14 were merged and idle. |
| The agent's shell commands, such as `gh pr create` and `gh pr merge` | | TJ Agents parsed them and missed merges made in the browser or by auto-merge |
| The agent says it is done | | TJ Agents' failure: finished sessions skipped their close at least five times. The `finish` tool keeps this only with TJ's checks. |
| The branch in the session's folder merged | | Finishes every session started in a checkout whose branch merged long ago, every session whose local branch is behind an earlier merge, and every session placed in another's worktree |
| A merged pull request, whatever the worktree holds | | A commit made after the merge, or a second pull request, would be thrown away or orphaned |
| Only the item closing | | A design pull request says `Refs`, so its item stays open for the build. An item can span several pull requests, and many sessions have no item. |
| Age or inactivity | | Ends a session waiting on your answer; safe only with automatic commits |

Given up: as listed in [3.2](#32-how-tj-learns-the-work-is-finished).

</details>

<details>
<summary>L2. What does a tab record, and what does <code>tj recover</code> reopen?</summary>

**Recommended:** the two facts recorded apart, as in [3.1](#31-a-sessions-tab-and-its-work), and the two forms of `tj recover` in [3.7](#37-tj-recover).

How a closed tab is told from one that stopped:

| Option | What it means |
| --- | --- |
| **Only positive evidence counts as a close (recommended)** | A tab is closed by you only when the session process saw you quit the client with its terminal still up, or saw a hangup while its terminal kept running and logind and systemd reported no logout or shutdown. Every other ending counts as stopped while open. Each fact is one the session process observes itself. |
| Ask logind alone, the first proposal | A KDE logout quits Kitty before logind prepares to shut down, so the launcher would see a plain hangup and record a close |
| Trust the client's exit status | Claude Code exits with status 0 when its terminal hangs up ✔, so every closed tab and every logout would look like a quit |
| Record only that a launch ended, as today | A crash, a shutdown and a closed tab look alike, so `--open` can't exist |
| Close sessions only through a TJ key or command, and count every other ending as stopped | Deterministic, but you close tabs with Kitty's own keys, so every one of them would come back with `--open`. The later TUI closes sessions this way as well. |

What each form reopens:

| Option | `tj recover` | `tj recover --open` |
| --- | --- | --- |
| **One form for each fact (recommended)** | Unfinished work, whatever its tab | Tabs that stopped while open, whatever their work, except finished work |
| The bare form reopens both | Unfinished work, and tabs that stopped while open | Only tabs that stopped while open. One command after a reboot brings everything back, but the bare form then reopens conversations with no work, which the outcome asked on 1 Dec 2026 didn't include. |
| The bare form reopens unfinished work only if its tab was open | Unfinished work whose tab stopped while open | As recommended. Closing a tab would hide unfinished work until someone remembers it: the hand step the outcome removes. |

Where `--open` looks:

| Option | What it means |
| --- | --- |
| **The current repository, like the bare form (recommended)** | One rule for both forms. A shutdown stops every repository's sessions, so you run it in each, and each run names the other repositories that have sessions to reopen. |
| Every repository | One command after a shutdown, but tabs that were in several windows would open in one, and sessions of other repositories would open from this one |

Given up: a tab closed by quitting Kitty, including by closing the last tab Kitty had open, counts as stopped while open, because the terminal went with it. `--open` reopens it, and you close it again. A session you closed whose work is unfinished comes back at `tj recover` until you run `tj finish`.

</details>

<details>
<summary>L3. Which worktrees does TJ remove, and how?</summary>

**Decided by this design:** the evidence, gates and steps in [3.5](#35-removing-a-worktree).

| Option | Chosen | Rejected because |
| --- | --- | --- |
| `.worktrees/` only; ten gates; history-only commits saved as refs; Git's own check; `--force` only to finish a journalled removal that can hold nothing new | Yes | |
| Only worktrees TJ created | | None exist until step 3b, so every worktree piling up until then would stay. The gates make the location rule enough. |
| Any merged worktree, anywhere | | Would remove `~/projects/tjentic/tjentic`, a linked worktree whose pull request merged, and with it the `.worktrees/` inside it |
| Keep a worktree whose history holds commits reachable nowhere else | | Every amend and rebase leaves such commits, so most worktrees would stay. A saved ref costs nothing and keeps them. |
| `--force` to finish a cut-off removal after checking the worktree's identity | | Git can't prove identity: a worktree removed and added again at the same path looks the same. Allowing only deletions makes identity unnecessary. |
| TJ deletes what a cut-off removal left once the `.git` file is gone | | Needs symlink-safe deletion, Git's content filters, exact file names and `git worktree prune`, which acts on every worktree of the repository (third review). Keeping it as stuck is rare and safe. |

Given up: worktrees outside `.worktrees/` and the old sibling folders stay until someone removes them, except merged ones in a sibling folder after the quiet hour ([open question](#8-open-questions), accepted). Saved refs stay until someone deletes them.

</details>

<details>
<summary>L4. A session that never opens a pull request</summary>

An investigation, or a question answered with no code, has no merge to wait for.

| Option | What it means |
| --- | --- |
| **TJ's `finish` tool, with checks (recommended)** | The agent calls `finish` with a one-line summary. TJ refuses it, saying why, while a subagent runs or anything is left, as [3.2](#32-how-tj-learns-the-work-is-finished) defines it: an open pull request of the session's, its own or shared commits not yet merged, changes in a worktree under `.worktrees/` it was in, or, in your checkout, commits on no remote and changes made while it ran there alone. In your checkout the tool lists those instead of refusing, because you work there too and the agent knows which are its own; an automatic outcome waits for them. An open pull request means the merge will finish the session. If the agent never calls it, the session stays unfinished and `tj recover` reopens it: nothing is lost. Arrives with each driver's tools: step 3b for Codex, step 7 for Claude's screen. |
| Only you, or the item closing | Every such session waits for `tj finish` or its item. Simple, but sessions pile up in `tj recover` and you do it by hand. |
| Inactivity | A session idle for some hours finishes. Rejected for the reason in L1. |

Whether the work is done is a judgement only the agent or you can make, so a tool the agent may call is not a deterministic step left to an agent. TJ checks the deterministic part.

</details>

<details>
<summary>L5. How does a finished session end?</summary>

| Option | What it means |
| --- | --- |
| **Between turns, a minute of quiet, not in front, your turn holds (recommended)** | As in [3.4](#34-ending-a-finished-session). The minute lets a message TJ sent finish. Not ending a tab in front of you keeps you from losing what you are reading or typing. A turn you type means you still want it. Costs: a tab you left in the background with an unsent draft loses the draft. The minute and the Kitty check are each a little more code. |
| At the end of the turn, at once | Simplest. The tab can vanish while you read the agent's last answer, a TJ Agents failure. |
| Only when you confirm | Never surprising, but it is the hand step you asked to remove |

</details>

<details>
<summary>L6. A missing worktree at <code>tj recover</code></summary>

| Option | What it means |
| --- | --- |
| **Recreate it, and say so (recommended)** | One TJ removed comes back from its journal: the same branch at the head it had, fetched from `refs/pull/<n>/head` if the commit is gone, so a finished session can be resumed and read in place; TJ removes it again once that session stops, if nothing in it changed. Any other comes back from its branch, local or else remote. `tj recover` says what it recreated, and that changes never committed are gone. With nothing to recreate it from, it reports the session and opens nothing. |
| Report it and skip | What the plan asks today, and what `--resume` does. You recreate the worktree by hand, which is the hand step the outcome removes, and a finished session can't be resumed once TJ removed its worktree. |

Never: open the session somewhere else. TJ Agents did that, and the plan records it as a failure.

</details>

<details>
<summary>L7. Remote branches</summary>

| Option | What it means |
| --- | --- |
| **GitHub deletes them (recommended)** | Turn on "Automatically delete head branches" (`delete_branch_on_merge`, off on `tjentic/tjentic` on 1 Dec 2026) for the tjentic repositories, as step 1 added rulesets. GitHub retargets a stacked pull request to the merged one's base when it deletes that base. Deleting a base branch by hand closes the pull requests on it, as an agent did on 29 Nov 2026. Step 3's merge tool already deletes a branch once its pull request shows merged. TJ removes only local branches. In repositories you don't own, remote branches stay. |
| TJ deletes them | `git push --delete` with `--force-with-lease` at the merged head, refused while any open pull request has the branch as its base. Works everywhere, but repeats what GitHub does better. |
| Leave them | They pile up on GitHub, harmless but untidy |

</details>

<details>
<summary>L8. Tracker items</summary>

| Option | What it means |
| --- | --- |
| **The platforms' own rules (recommended)** | As in [3.6](#36-completing-the-tracker-item). GitHub closes by its closing keywords, and TJ writes nothing. On Azure Boards TJ applies the app's default rule under `complete = "allow"`, so it never does what the app wouldn't. `tj status` shows items left open after all their sessions finished. |
| Never write | Azure items stay open unless the team installs the Azure Boards app. That is the "nobody by hand" outcome only where the app exists. |
| Mirror the whole app | Also state and category names before `AB#`. More to build for a form rarely written. |
| Close every item linked to a finished session | Closes an item whose build is still to come, like a design's, and breaks `dev:work-items` |

</details>

<details>
<summary>L9. Where it goes in the build order</summary>

| Option | What it means |
| --- | --- |
| **2i to 2l in step 2, and 3b after step 3 (recommended)** | **2i** after 2f: each session's tab and work, watching GitHub, `tj finish` and `tj status`, for every session, whichever launcher started it. **2j** after 2i and 2g: worktree removal, built and reviewed alone because it destroys data. **2k** after 2j: `tj recover` reopening, through each client's installed launcher. **2l** after 2h and 2i: Azure Boards, which needs 2h's HTTP on tokio. **3b** after 3 and 2k: TJ ends finished Codex sessions, and the `worktree`, `pull_request` and `finish` tools. Steps 5, 7, 8 and 9 carry their cases. Each part adds at most one domain module, as the core design asks. Since Tommy accepted the order, 2i also records how each launch ended ([L2](#4-decisions)), and 3b also builds the `pull_request` tool ([L12](#4-decisions)). Claude sessions are ended for you only from step 7; until then you close their tab and TJ does the rest. |
| All of it in step 3b | One step, but nothing is cleaned up until the Codex driver ships, and Claude sessions still pile up |
| After cutover | One build for both clients, and months more of removing worktrees by hand |

The core design said worktree commands wait for the core. Cleanup and recovery are the harness's own lifecycle, not a command, so 2i to 2l are core.

</details>

<details>
<summary>L10. Sessions recorded before step 2i</summary>

**Decided by this design:** their work is unknown, except for sessions still running when the migration runs, which belong to the cutover: their work is untracked, and their tab counts as stopped while open once their old launcher ends them ([3.1](#31-a-sessions-tab-and-its-work)). `tj recover --list` shows them. `tj recover` never reopens them by itself, and `tj recover --resume` tracks one from then on. Treating every recorded conversation as unfinished would reopen months of them. Their tab is unknown too, so `tj recover --open` doesn't reopen them either. Unknown work doesn't hold a worktree, so a worktree they were in is still removed with merged evidence after the quiet hour, or unused after a quiet day, because neither needs a session.

</details>

<details>
<summary>L11. Ignored files in a worktree</summary>

`git worktree remove` deletes ignored files without asking. Most are build output, but a local `.env` or notes in an ignored folder can be someone's only copy.

| Option | What it means |
| --- | --- |
| **Caches and declared patterns go; anything else keeps the worktree (recommended)** | A folder holding a `CACHEDIR.TAG` declares itself a cache that its tool can rebuild: Cargo's `target/`, uv's `.venv/`, and pytest's, mypy's and Ruff's caches here ✔. A project lists any other rebuildable output in `.tjentic/config.toml` as `[worktrees] disposable = [...]`, in `.gitignore` syntax, which Git itself matches. Anything else ignored keeps the worktree, and `tj status` names it. Step 2j adds TJentic's own list: `dist/`, `build/`, `*.egg-info/` and `__pycache__/`. |
| Delete them, as Git does, and list them | Nothing piles up, but a `.env` that existed only there is gone |
| Move them to a holding folder for a week | Keeps gigabytes of build output, which is half of what removing worktrees is for |

</details>

<details>
<summary>L12. Recording a session's pull requests</summary>

Opening a pull request is deterministic work, which the [vision](../VISION.md#3-principles) gives to TJ's code rather than a skill, and the plan gave it to a TJ tool before [#169](https://github.com/tjentic/tjentic/issues/169) moved its design sections out: the agent writes the title and description, and the tool checks the body, pushes, opens the pull request and links its item. No step of the core design builds it yet. This decision says when it arrives and what it records.

| Option | What it means |
| --- | --- |
| **The `pull_request` tool from step 3b for Codex and step 7 for Claude, as the `finish` tool, recording each pull request for its session, with `gh pr create` disallowed once it exists (recommended)** | Every pull request a TJ session opens is then the session's by TJ's own record, so finishing by a merge is deterministic. Corroboration stays for pull requests opened in the browser or through `gh api`, and for sessions from before the tool. |
| The tool, with `gh pr create` still allowed | Agents used to `gh pr create` keep using it, and those pull requests rest on corroboration |
| No tool | Every finish by a merge rests on corroboration, and the plan's pull-request tool still has no step |

</details>

<details>
<summary>L13. <code>tj recover</code>'s forms for one session, listing and search</summary>

**Decided by Tommy, 4 Dec 2026**, relayed by the coordinating session. The bulk forms stay as [L2](#4-decisions) decided. The rest:

| Form | What it does |
| --- | --- |
| `tj recover <session id>` | Reopens that session, a Claude session or a Codex thread, finished or untracked too. A tab name may also match, once [#310](https://github.com/tjentic/tjentic/issues/310) makes a session's name its tab title, but the ID is tried first. When several sessions match a name, it lists them and opens none. A missing worktree is restored as `tj recover` restores one. |
| `tj recover --list` | Lists this repository's unfinished work, each session with its ID, name, tab and work, and opens nothing. `--all`, `--limit` and `--json` shape the list. Outside a repository, the bulk forms point at it. |
| `tj recover --search TEXT` | Searches the conversations' text, which `tj recover <text>` does today |
| `--resume` | Gone, with no alias, by `personal:one-cutover`. Every `tj recover --resume <session>` becomes `tj recover <session id>`, including the command each reopened tab runs until the Rust drivers. |

Whenever TJ shows how to reopen a session, it prints the session's ID. The forms are built in step 2k ([`tj recover`](#37-tj-recover)); until then, resuming one session is the Python `tj recover --resume`, which 2j's recreation already serves.

| Option | What it means |
| --- | --- |
| **An ID, or a tab name, as the bare argument (chosen)** | The command you type most takes what TJ prints. A name is easier to remember than an ID once #310 names tabs. |
| Keep `--resume <id>` and the bare argument as search | Today's interface. Resuming, the common case, needs a flag, and a search is rarely what a bare word means. |

</details>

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

**Answered in this revision, 2 Dec 2026:** the tab and the work in [3.1](#31-a-sessions-tab-and-its-work), the two forms of `tj recover` in [3.7](#37-tj-recover), and their choices in L2. How TJ learns that work is finished is in [3.2](#32-how-tj-learns-the-work-is-finished), with L1 and the new L12. The migration is in the [Rust checklist](#101-rust)'s storage row.

**Accepted, 3 Dec 2026:** L1, L2, L12 and L4's changed checks, as recommended ("just get on with all of this", [recorded on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7389813370)). Earlier that day he asked for "at least tj recover that loads up all unfinished work and tj recover --open opening all previously opened stuff".

**Later, outside this design:** a TUI that lists work items, their status, and the agents and sessions on each. Selecting an item lists its agents, and a session can be closed from the TUI or by a command. The [plan](../plans/migration/PLAN.md) records it.

---

## 5. What could go wrong

| Risk | What is done about it |
| --- | --- |
| Removal destroys work | The ten gates, checked again just before Git runs; Git's own check after TJ's; untracked files counted whatever the repository's configuration says; hidden index flags, nested repositories and uncached ignored files refused; commits only history reaches saved as refs; `--force` only for a removal that can hold nothing new. Each has a case. |
| A session finishes by someone else's merge | A merge finishes only a session whose pull request it is: recorded by TJ's tools, or carrying a commit the session made while it was alone in its worktree, from that worktree's branch. A wrong finish only ends a session early, and `tj recover --resume` brings it back. |
| TJ ends the wrong session or process | It ends only process groups it started, by the launch's record and start time ([step 2g](core.md#step-2g-process-groups-and-the-terminal)), never by a pattern and never a tab it didn't open |
| A session ends while you use it | Between turns only, after a minute of quiet, never while its tab is in front on Kitty, and a turn you type holds it. Left: a draft in a background tab, or any tab outside Kitty. The conversation is never lost, and resumes with `tj recover --resume <session>`, in a recreated worktree if TJ removed it. |
| A merge is misread | The pull request's head compared, not ancestry of `main`; forks filtered by GitHub's repository ID; any fact not read means keep |
| Two sessions in one worktree | Each is finished by its own commits and recorded pull requests. Commits made while both were in it belong to neither. |
| A closed tab misread | A tab counts as closed only on a quit with the terminal still up, or a hangup with four facts agreeing; anything else counts as stopped while open, so the worst case is a tab `--open` reopens that you close again |
| Load on GitHub and Azure | One request per repository and per tracker on each look, on the existing backoff; no request per session |
| Rate limit or `gh` signed out | Nothing finishes and nothing is removed. `tj status` says when TJ last looked and why it couldn't. |
| Alerting | Kept worktrees show their reason in `tj status`. An unexpected Git or forge error becomes a `Report` ([step 2d](core.md#step-2d-reports)) once, not on every look. |
| Unknown subscribers | Closing a GitHub issue is GitHub's own notification. An Azure transition notifies the item's followers as the Azure Boards app would. Nothing subscribes to a local branch. Someone's terminal open in a worktree is gate 6. |
| Readiness of what depends on it | `tj recover` relies on 2i's work and 2j's journal, so it ships after both. Ending sessions relies on the drivers' turn events, so each client gets it with its driver. Claude's screen has no turn events of its own until step 7 reads its transcript, so Claude sessions are ended for you only from then. |
| Re-runs and partial failure | Watching is idempotent. A removal resumes from its journal and records nothing as removed until it is. One Git refuses for any reason but a process TJ can name is kept as stuck and reported once, so it neither loops nor keeps the runtime running. A tracker write reads the state first. Deleting a branch already gone is done. |
| Two runtimes | One lock ([step 2f](core.md#starting-and-stopping-the-runtime)); only the runtime removes |
| Windows | A folder some process holds can't be deleted. If TJ can name the process, the removal waits for it; otherwise it is kept as stuck. Nothing records it as removed. Long paths and links inside are cases. |
| You remove a worktree yourself meanwhile | The folder is gone and Git forgets it, so TJ records it gone. Links already found stay recorded, and an unfinished session that was in it is reopened in a recreated worktree ([L6](#4-decisions)), which starts a new `HEAD` log. |
| An agent tidies up after its merge, as `dev:pull-requests` says | Moving back to the default branch counts as holding nothing; deleting the branch or the worktree leaves TJ less to do. The clause is proposed for removal once 2j ships ([delivery](#9-delivery)). |
| `tj recover` opens many tabs | It opens the sessions of one repository, which is what was asked |

---

## 6. The tests

Each case is something to observe. The tier says where its test lives, as in the [core design](core.md#6-build-order): a unit test beside the code, the integration binary `tests/it` with real Git and a fake `gh`, or the native rig with real clients.

### 6.1 TJ Agents' failures as acceptance cases

Every failure found in TJ Agents' closeout, cleanup and recovery becomes a case. Sources are pinned in [sources](#sources).

| # | Failure in TJ Agents | Case | Part |
| --- | --- | --- | --- |
| 1 | Closing happened only if the agent remembered; finished sessions skipped it at least five times | **Finished without the agent.** A stub agent that never mentions closing has its session ended and its worktree removed after its pull request merges, with no agent turn, skill or prompt after its final answer | 3b |
| 2 | "Done" reported while the client and worktree were still open, for days | **Truthful state.** `tj status` says removed only once the folder is gone, Git has forgotten it and the branch is gone; anything else shows as pending, with the step and the reason | 2j |
| 3 | The running session or a shell held the worktree, so it couldn't be removed | **Removed only after release.** Removal starts only after the session's processes are gone; a process working inside keeps the worktree, named | 2j |
| 4 | An empty or half-removed folder counted as success | **Leftovers are failure.** A folder that can't be fully deleted stays pending and is retried | 2j |
| 5 | TJ Agents couldn't find the session's tab; clients rewrite titles | **No tab search.** A session TJ ends closes its tab by exiting; nothing searches for a tab | 3b |
| 6 | A refused tab close fell back to killing the client and wrote "closed" | **No false close.** Nothing is recorded closed that TJ didn't observe ending | 3b |
| 7 | A session couldn't find its own identity inside Codex's sandbox | **Identity from the launch.** TJ ends a session from its own launch record, with nothing asked of the agent, also for a sandboxed Codex | 3b |
| 8 | The session closed before its final report reached you | **Report before close.** A merge mid-turn waits for the turn to end; the final message is in `tj status` and the resumed conversation | 3b |
| 9 | New input, a keep-open and duplicate completion signals raced | **Your turn holds.** A turn typed after the finish keeps the session open; two observations of one merge make one decision | 3b |
| 10 | A late detached reaper removed a worktree after closeout reported failure | **No orphan cleaner.** Only the runtime removes, from its journal; a removal cut off resumes at the next start, and nothing else removes later | 2j |
| 11 | Merge detection parsed the agent's shell commands and missed other merges | **Merge from the forge.** A pull request merged by the agent, by you in the browser or by auto-merge finishes the session the same way | 2i |
| 12 | Squash and rebase merges looked unmerged | **Every merge method.** Squash, rebase and merge-commit merges finish the work; a commit made after the merge keeps it | 2i |
| 13 | Cleanup ran as agent commands, which met permission prompts | **Outside the agent.** Removal runs in the runtime, with no prompt to anyone | 2j |
| 14 | Branch deletion was refused against a stale local `main` | **Fresh base.** TJ fetches before it decides; a local `main` behind doesn't block | 2j |
| 15 | Keeping a checkout kept its session open | **Ending apart from removal.** A finished session with changes in its worktree is ended and its worktree kept and listed | 3b |
| 16 | "Launched" printed when the terminal accepted the tab, not when the session resumed | **Reopened means picked up.** `tj recover` reports a session reopened only once its launch is bound | 2k |
| 17 | Closing cost hours of agent tool calls | **Closing is free.** No agent turn or token after the final answer; covered by case 1 | 3b |
| 18 | Windows long paths, and links that took the main checkout's files with them | **Safe delete.** A worktree with a path over 260 characters is removed on Windows; a link inside to another checkout is removed as a link and its target is untouched | 2j |
| 19 | Several sessions were recovered one after another | **All at once.** Reopening five sessions takes about as long as one | 2k |
| 20 | A session TJ didn't launch had no tab to focus | **Unknown stays put.** A session from before 2i is listed and never reopened by itself | 2k |

### 6.2 Cases by part

**Step 2i: a session's tab and its work**

| Case | Passes when | Tier |
| --- | --- | --- |
| A signal, not a closed tab | `kill -HUP` reaches the launcher while its terminal stays open; the launch ends `hangup`, not `tab-closed`, and `tj recover --open` reopens it | Integration, stand-in terminal |
| Left in your checkout, tab closed | A session in the primary checkout leaves an unpushed commit made alone there, its tab is closed, and its item closes. It stays unfinished, and `tj recover` reopens it. | Integration, real Git, fake `gh` |
| Several items | A session linked to two GitHub issues, with no pull request and nothing left, stays unfinished when one closes and finishes when the second closes | Integration, fake `gh` |
| A colleague's newer branch | A session's commit merges into `main`; a colleague's branch cut from `main` later is checked out in the session's worktree and its pull request merges. It isn't linked to the session, because its base already held the commit. | Integration, real Git, fake `gh` |
| Codex bound while it runs | A new `tj codex` session has a turn, and its terminal hangs up. Its thread was bound before the hangup, so `tj recover --open` reopens that conversation. | Integration, real processes, fake Codex |
| Step 2c, today | A session launched in a new worktree `.worktrees/x` commits there, and the pull request from its branch merges. The session is recorded finished, with the pull request's link and the commit that linked it, and `tj-listener status` shows it finished, not unfinished. On 1 Dec 2026 step 2c's session still showed as unfinished. | Integration, real Git, fake `gh` |
| Tab endings | Quitting the client, with its terminal up, records `quit`. A hangup while a stand-in terminal, a process owning the pty, keeps running records `tab-closed`, and so does one where a stand-in client exits with status 0 when its terminal hangs up, as Claude Code does. A hangup when that terminal exits records `hangup`, and so does one while a fake `busctl` says logind is preparing to shut down or the login session is `closing`. `SIGTERM` records `terminated`, and a client that exits non-zero or by a signal, with no hangup, records `crashed`. | pytest, a stand-in terminal and client, and fake `busctl` and `systemctl` on `PATH` |
| Tab closed in Kitty | Closing one Kitty tab records `tab-closed`. Quitting Kitty, logging out of KDE and shutting down each record `hangup` or `terminated`, or nothing, which reads as `lost`. | By hand on Kitty, recorded in the plan before 2i merges |
| Lost | A launcher killed with `SIGKILL` leaves no ending, and its tab reads as stopped while open, with nothing stored. A process ID the system reused isn't mistaken for it, and a running launch doesn't read as lost after the clock is stepped by an hour. | Integration, real processes |
| Old endings | A launch that ended `closed` before the migration has an unknown tab, and its session unknown work, even once TJ records commits it made. A launch unended at the migration, whose old launcher then ends it `closed` or is killed, reads as stopped while open, and its session as untracked; `tj recover --open` reopens it once. A clock step after the upgrade doesn't make a running one read as lost. | Integration, real SQLite and processes |
| Merged before the session | A session launched in a clean worktree whose branch's pull request merged before the launch stays unfinished, and so does one whose local branch is behind a head GitHub merged before. So does one that checks out a branch whose name an earlier merged pull request used. A pull request that carries a commit the session makes finishes it when merged. | Integration, real Git, fake `gh` |
| Own commits | A commit, an amend, a rebase and a cherry-pick made while the session is alone in its worktree are its own, and so is a commit its subagent makes there. A checkout of an existing commit isn't, nor a commit made in another checkout and checked out here, nor one replayed by a rebase with `--committer-date-is-author-date`. A commit made while a second session was in the worktree is shared: it links nothing, and keeps both sessions unfinished until it is merged. | Unit for the rule on recorded data, integration with real Git |
| Corroboration | A pull request from another branch stacked on the session's branch isn't the session's. Neither is a fork's pull request from a branch of the same name. A pull request whose head no longer contains the session's commit, after a force-push, isn't linked by it. | Integration, real Git, fake `gh` |
| Recorded link | A pull request registered through `watch_pull_request` finishes the session when it merges and nothing is left, even with no commit of the session's own, and even for a session outside `.worktrees/` | Integration, fake `gh` |
| Outside `.worktrees/` | A session launched in a linked worktree outside `.worktrees/`, like `~/projects/tjentic/tjentic` here, commits, and a pull request no TJ tool recorded merges. It isn't finished by the merge, and its commits don't make it unfinished. Its item closing finishes it once its commits made there alone are on a remote and no change made while it ran there alone is left; before then it doesn't. Commits and changes you make there while it isn't running, or while another session is there, don't hold it. | Integration, real Git, fake `gh` |
| Squash-merged shared commits | Two sessions commit together in one worktree, and the pull request the first opens through the tool is squash-merged. Both have nothing left, and each finishes by its own outcome. | Integration, real Git, fake `gh` |
| Another session's worktree | A session launched in a worktree another session started isn't its starter, and the starter's merge doesn't finish it. With no commits and no item it is untracked. On 1 Dec 2026 the handoff for #150 placed this design's session in `.worktrees/core-step-2a`, another session's worktree. | Integration, real Git |
| Both in one worktree | A worktree's starter and a later session there each finish by their own commits. Commits made while both were in it keep both unfinished until merged, including after `tj recover` reopens both at once after a reboot. | Integration, real Git, fake `gh` |
| Starter | The first session launched in a worktree since Git made it is its starter. A session launched there after another, a session resumed there, and one first launched in a folder inside the worktree and reopened at its root, aren't, or stay so. A worktree whose `HEAD` log Git expired keeps its starter. A worktree made again at the same path, whose Git folder is new, gets a new starter. | Integration, real SQLite and Git |
| Another session's change after the merge | After a session's pull request merges, a change or commit by another session in the same worktree, including one launched before the merge and still running, leaves the first finished. The gates keep the worktree until the other session's work is finished. | Integration, real Git |
| Change after the merge | A change or a commit in the worktree after the merge, with no other session in it since, makes the session unfinished again, and cancels a removal not yet started | Integration, real Git |
| Recreated and read | A finished session is resumed in a worktree `tj recover` recreated from its journal. Once it stops, with nothing changed, TJ removes the worktree again on Recreated evidence, deleting the branch only if its tip is in the first removal's merge. A look between the recreation and the session's launch keeps it, and so does a commit there. | Integration, real Git |
| Every merge method | Squash, rebase and merge-commit merges each finish the work. So does a pull request whose head GitHub moved past the worktree's `HEAD`, such as an accepted suggestion. A commit after the merge, a second pull request, or a branch force-pushed after the merge each keep it unfinished. | Unit for the rule, integration for Git |
| Merged anywhere | The same finish whether the agent, you in the browser or auto-merge merged | Integration, fake `gh` |
| Agent tidies up | An agent that, after the merge, switches the worktree to the fetched default branch and deletes the branch, as `dev:pull-requests` says, still has its work finished | Integration, real Git |
| Item closed | A session with a linked GitHub issue and no pull request finishes when the issue closes and nothing is left. A session linked to an issue already closed doesn't finish at the first look. A session with a pull request doesn't, and nor does one with commits not yet merged. | Integration, fake `gh` |
| Second branch | A session that also commits on a second branch it doesn't push isn't finished when its first pull request merges. Once that branch's commits are merged, or the branch is deleted unmerged, it is. | Integration, real Git, fake `gh` |
| Worktree removed by hand | A worktree removed by hand before its pull request is opened in the browser still links that pull request to its session, from the commits TJ recorded | Integration, real Git, fake `gh` |
| `tj finish` | Records Declared by you. The launch's `finished` ending comes with 3b, when TJ ends a finished session. | Integration |
| Untracked and unknown | A session whose launches all ended before the migration is unknown. One bound since that starts a worktree, commits in one or has an item is unfinished. One with none of these, in another session's worktree or in the primary checkout, is untracked. | Integration, real SQLite |
| Renamed repository | With `origin` naming the repository's old name, which GitHub forwards, pull requests are still matched | Integration, fake `gh` |
| One request per repository | Ten unfinished sessions in one repository cost one `gh` call per look | Integration, fake `gh` counting calls |
| Offline merge | A pull request merged while no runtime ran is found at the next start | Integration, fake `gh` |
| Runtime's folder | A runtime started from a tab in a worktree has your home folder as its working folder | Integration, real processes |
| Item left open | An open item whose sessions have all finished is listed by `tj status` | Integration, fake `gh` |
| GitHub completion | TJ writes nothing to GitHub Issues | Integration, fake `gh` recording calls |
| Migration | The upgrade from version 7 keeps a copy at `.v7.bak` and turns every existing session unknown, except those with an unended launch, which become untracked with that launch marked as the cutover's. It keeps every launch's ending as it was and drops `worktree_claims`. `sessions claim`, `release` and `claims` are gone. An upgrade that fails partway leaves version 7 and its records. A version 6 or older database is still replaced, with its copy beside it. The previous build refuses the upgraded database with its message, and restoring the backup brings it back. | Integration, real SQLite |

**Step 2j: worktree removal**

| Case | Passes when | Tier |
| --- | --- | --- |
| Kept, then removed by hand | A worktree kept with a reason is removed by hand; the next look records it removed, and a new worktree at the same path binds | Integration, real Git |
| Recreated, not yet launched | A merge-finished session's worktree, recreated by `tj recover --resume`, isn't removed by a sweep before the session's launch binds, whatever merged evidence holds | Integration, real Git and processes |
| Recreated after the branch moved | A worktree removed as unused on `main` is recreated detached at its journalled head by `tj recover --resume` after `main` moved on, and the session opens there | Integration, real Git |
| Resume after removal | After 2j removes a finished session's worktree, `tj recover --resume <session>` recreates it at its recorded path from the removal's journal, says so, and opens the session there | Integration, real Git and processes |
| Step 2c, removed | After the step 2c case's tab closes, its worktree and local branch are gone within 3 minutes. On 1 Dec 2026 they stayed until removed by hand. | Integration, real Git and processes, fake `gh` |
| Each gate | One fixture per gate, each kept with its reason: outside `.worktrees/`, the primary checkout, a locked worktree, a nested worktree, a submodule, an independent repository inside `target/`, a worktree an unfinished session is in, a process working inside, a staged, unstaged or untracked file under `status.showUntrackedFiles=no`, an edited `skip-worktree` file, an edited `assume-unchanged` file, a rebase in progress, an ignored `.env`, a detached `HEAD`, a merge commit not on the fetched base, `gh` failing | Integration, real Git and processes |
| Nested content survives | In each nested fixture, the nested repository's commits and untracked files survive. ✔ Git alone deleted them. | Integration, real Git |
| Caches go | A worktree holding only tagged caches and the project's disposable patterns, otherwise clean and merged, is removed, and the record lists what went | Integration, real Git |
| History-only commits saved | A commit made on a detached `HEAD` and left, and one dropped by a reset, each get a `refs/tj/saved/…` ref before removal, and `git fsck --unreachable --no-reflogs` doesn't list them afterwards | Integration, real Git |
| Checked again | A file written between the decision and the removal keeps the worktree | Integration, with a hook between the two |
| Unused | A finished session's clean worktree whose `HEAD` is on the fetched default branch, with nothing changed since the finish, is removed. The same worktree where no session finished is kept for a day, then removed. So is one an agent tidied up after its merge. | Integration, real Git, the clock passed in |
| Quiet hour | A merged worktree where no session finished by that merge is kept for an hour after TJ first saw the merge, and kept while its files or `HEAD` change. TJ's own reads don't count. GitHub's `mergedAt` is never compared with local times. | Integration, the clock passed in |
| Held | A worktree whose workflow item is on hold is kept, with the hold as its reason, whether or not a TJ session was recorded there | Integration, real SQLite |
| Branch | Deleted only when its tip is in the merge, with the tip just read. A branch behind the merged head is deleted. A branch the agent already deleted is fine. A branch with commits the merge lacks, one moved between the read and the delete, one another worktree holds, the default branch and a ruleset-protected branch are all kept, with the reason. In every case the removal ends as removed, never stuck in `Removing`. | Integration, real Git, fake `gh` |
| Fresh base | With local `main` behind `origin/main`, a merged worktree is still removed | Integration, real Git |
| Journal | A runtime killed between `Removing` and `Removed` finishes the removal at its next start; nothing is recorded removed early | Integration, real Git, SQLite and processes |
| Cut off, then restored | A removal cut off halfway finishes with `--force` when only deletions remain. If someone restored the worktree and wrote a file, an edited `skip-worktree` file or a repository inside a listed cache meanwhile, it is kept, and what they wrote survives. | Integration, real Git |
| Cut off after `.git` | A removal cut off after Git deleted the `.git` file is kept as stuck, with what remains, reported once, and the runtime still exits when idle. Another worktree of the repository whose folder is missing is untouched. | Integration, real Git |
| No launch while removing | A launch in a worktree being removed is refused, saying so | Integration |
| Runtime stays for a removal | With the last session closed and a removal waiting on a process, the runtime stays and removes the worktree once the process leaves | Integration, real processes |
| Windows | A folder held by a process TJ can name stays `Removing` and is retried; one held by a process TJ can't name is kept as stuck; neither is recorded removed; a path over 260 characters is removed | Integration, Windows CI |
| Links | A link inside a worktree to another checkout is removed as a link, and its target is untouched | Integration, real files |
| Used from elsewhere | A merged, quiet worktree in an old sibling folder that holds the executable, plugin folder or an open file of a process working elsewhere is kept, naming the process | Integration, real processes |
| Installed | `tj-listener status` on this machine lists each worktree with its verdict, and the runtime removes exactly those it says it would | By hand, recorded in the plan |

**Step 2k: `tj recover` reopens unfinished sessions**

| Case | Passes when | Tier |
| --- | --- | --- |
| Reopened means started | A reopened Codex tab whose resume fails with "already has an active writer" after binding is reported as not reopened, with what was seen | Integration, fake app-server |
| Listing still lists | `tj recover --list`, and the Python listing with `--limit`, `--all` or `--json`, list conversations and reopen nothing | Integration |
| Own branch, scratch state | A session that created and checked out a new branch in its own worktree reopens on it. Run with scratch `XDG_STATE_HOME`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, each reopened tab uses those folders, never the live ones. | Integration, real Git, Kitty |
| `--open` typed | `tj recover --open`, typed at the installed Python `tj`, reaches `tj-listener recover --open` and opens the tabs that stopped while open; the parser doesn't refuse it | Integration, installed entry point |
| After a reboot | With every session process and the runtime killed, `tj-listener recover` in any checkout of the repository opens exactly the sessions it should, each in its recorded worktree, in new tabs of the current Kitty window. Those are its top-level sessions with unfinished work, whatever their tab. Finished and untracked sessions, subagents, unknown sessions and other repositories' sessions stay closed. | Integration, fake `kitten` recording its arguments, and by hand on Kitty |
| Open tabs | `tj-listener recover --open` reopens exactly the top-level sessions whose tab stopped while open (`hangup`, `terminated`, `crashed` or `lost`), untracked ones included. A tab you closed, a session TJ ended, finished work and unknown sessions stay closed. Run after the bare form, it opens no session twice. | Integration, fake `kitten` recording its arguments |
| Merged overnight | A session whose pull request merged while TJ wasn't running isn't reopened, and its worktree is removed | Integration, fake `gh` |
| Already open | A session whose TJ process is running is reported, not opened again | Integration, real processes |
| Missing worktree | One TJ removed is recreated from its journal; any other from its local branch, else its remote one; each is reported. With nothing to recreate from, the session is reported, not opened, and never opened elsewhere. A folder under `.worktrees/` that now holds another branch, and a branch name that now names another commit, are reported, and nothing is opened or moved. Two sessions recorded in one worktree both reopen there, and a missing one is recreated once, on the branch of the latest launch there. One Git still registers comes back on its registered branch or detached `HEAD`, and a session recorded on another branch is reported; one locked or mid-merge is reported, with its registration kept. A primary checkout that switched branch is opened as recorded. `--resume` does the same. | Integration, real Git |
| Pause on error from Rust | From 3b and step 7, a failed start of `tj-listener codex resume` or `tj-listener claude` in a tab TJ opened keeps its error on screen until a key is pressed | Native |
| Reopened means picked up | A session is reported reopened only once its launch binds; one that doesn't within 30 seconds is reported with what TJ saw | Integration, fake launcher |
| All at once | Five sessions reopen in about the time of one | Integration, fake launcher with a delay |
| Window checked | With `KITTY_WINDOW_ID` naming a window `kitten @ ls` doesn't list, or outside Kitty, nothing opens and the refusal names what was found | Integration, fake `kitten` |
| No hold | Tabs `tj recover` opens don't pass `--hold`. A launch that fails to start in one keeps its error on screen until a key is pressed. | Integration, fake `kitten`, and pytest |
| Outside a repository | Refuses and points at `--list` | Integration |
| Other repositories | After reopening, each form names the other repositories with sessions it would reopen there | Integration, fake `kitten` |
| Sibling folder | A missing worktree recorded in an old sibling folder is recreated at its recorded path, and no new worktree is made there | Integration, real Git |
| Python hands over | The Python `tj recover` with no query and no option runs `tj-listener recover`; `--list` lists, a query searches and `--resume` resumes | pytest, and by hand |

**Step 2l: Azure Boards items**

| Case | Passes when | Tier |
| --- | --- | --- |
| Item closed | A session with a linked Azure Boards item, no pull request and nothing left finishes when the item reaches a `Completed` or `Removed` category state | Integration, local HTTP server for Azure |
| The app's rule | A pull request into the default branch saying `Fixes AB#7, fixes AB#8, AB#9` merges. With `complete = "allow"`, 7 and 8 move to the first `Resolved` state, or `Completed` when the type has none, each with a history line naming the pull request; 9 doesn't move. `Closed AB#10` moves nothing. An item already there, no write. Without the setting, no write, and `tj status` says so. A pull request into another branch changes nothing. | Integration, local HTTP server for Azure |
| Lost answer | A write whose answer was lost isn't repeated: TJ reads the state first | Integration, local HTTP server dropping one answer |

**Step 3b: ending finished sessions, and TJ's worktree tool**

| Case | Passes when | Tier |
| --- | --- | --- |
| Work reopened while ending | A merge finishes a session, and the agent commits during the quiet wait; the session isn't ended, and its work reads unfinished | Integration, fake app-server |
| Resumed to read | A session that finished with its tab closed is resumed with `tj recover --resume`, and is not ended after a minute of quiet | Integration, fake app-server |
| Finished without the agent | A stub Codex agent that never mentions closing opens a pull request, and it merges. Within 3 minutes plus the quiet minute, the session's processes are gone, its tab is closed, and its worktree and branch are removed. No agent turn follows its final answer. | Native, `tmux` |
| Report before close | A merge mid-turn ends the session only after the turn; the final message shows in `tj status` and in the resumed conversation | Native |
| Your turn holds | A turn typed after the finish keeps the session open; it ends when you close the tab or run `tj finish` | Native, `tmux` |
| Not in front | On Kitty, a finished session whose tab is in front stays until you switch away | Integration, fake `kitten`, and by hand on Kitty |
| Ending apart from removal | A finished session with a changed file in its worktree is ended, and its worktree is kept and listed | Native |
| Started from a shell | A session started from your shell returns you to it; the worktree is removed once you leave it | Native, `tmux` |
| Handoff tab closes | A handoff recipient's tab, opened without `--hold`, closes when TJ ends its session; a failed start leaves the tab showing the error | Native, and by hand on Kitty |
| Identity from the launch | Ending touches only the groups TJ recorded, also for a sandboxed Codex | Native |
| `finish` tool (L4) | Refused while a subagent runs or anything is left, naming what. In a primary checkout, it is accepted with a changed file or an unpushed commit, and lists each, saying which appeared while the session ran there alone. Accepted otherwise, and the session ends. | Native |
| `worktree` tool | Creates `.worktrees/<name>` from the fetched default branch, records the calling session as its starter and puts the session in it; an existing branch is checked out to continue its pull request. The session's commits there are its own, though its launch began elsewhere. | Native |
| `pull_request` tool (L12) | Pushes the branch, opens the pull request, links its item and records it for the session; the merge then finishes the session with no corroboration. `gh pr create` is refused, because TJ launched Codex with it disallowed, or the plan records that Codex can't. | Native |
| `git worktree add` refused | Codex refuses it, because TJ launched it disallowed; or the plan records that Codex can't | Native |
| Recover through Rust | `tj recover` reopens a Codex session through `tj-listener codex resume` | Native |

**Cases carried into later steps.** These cases belong to later steps and live in their tables in the core design:

- **Step 5:** a session with a running subagent is never ended ([step 5](core.md#65-step-5-delegation-on-codex-and-tj-open)).
- **Steps 3 and 7:** `tj-listener codex` and `tj-listener claude` record each launch's ending as the Python launcher does, and pass step 2i's ending cases ([step 3](core.md#63-step-3-codex-driver-and-relay)).
- **Step 7:** Claude's own screen ends finished sessions and offers the `worktree`, `pull_request` and `finish` tools, and `tj recover` reopens Claude through Rust ([step 7](core.md#67-step-7-claudes-own-screen-claude-delegation-and-the-acp-subagent-view)).
- **Step 8:** a handoff opens its recipient in a worktree of its own, never the sender's, which this design's own handoff did not ([step 8](core.md#68-step-8-cutover-to-one-tj)).
- **Step 9:** step 3b's ending cases hold in TJ's own view ([step 9](core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation)).

---

## 7. Running it

**Prerequisites.** `gh` signed in. Kitty with `allow_remote_control` and `listen_on`, both set here. An Azure Boards tracker that TJ should complete needs `complete = "allow"`. A project whose ignored build output carries no `CACHEDIR.TAG` lists it under `[worktrees] disposable`.

**This machine today.** The 29 worktrees of this clone on 1 Dec 2026:

| Where | How many | What step 2j does |
| --- | --- | --- |
| `.worktrees/` inside `~/projects/tjentic/tjentic` | 3, each with an open pull request or this design | Keeps them until their pull requests merge |
| The old sibling folder `~/projects/tjentic/tjentic.worktrees/` | 17 | Removes those merged, after the quiet hour, and reports the rest ([open question](#8-open-questions), accepted) |
| The old sibling folder `~/projects/tjdevkit/tjterm.worktrees/` | 4 | The same |
| Claude Code's `.claude/worktrees/` | 3, two locked by a running Claude | Reports them; Claude Code cleans its own |
| `~/projects/tjentic/tjentic` | 1, a linked worktree whose pull request merged | Keeps it: outside `.worktrees/`, and holding worktrees |
| The primary checkout `~/projects/tjdevkit/tjterm` | 1, on `local/installed-preview` with 4 changed files | Never |

**Order, for each part.**

1. Build and verify against scratch folders only, as `AGENTS.md` requires: `XDG_STATE_HOME`, `LOCALAPPDATA`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME` pointed at empty folders. The tests use disposable repositories and never a real worktree.
2. Before installing 2j, see what it would do here without letting it act. Copy the live workflow database into a scratch state folder, with `XDG_STATE_HOME`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME` pointed at scratch folders, so the new build never opens the live file, as `AGENTS.md` asks. Run the new build's `tj-listener status` against the copy, and read each verdict. `status` only reads: it never starts the runtime and never removes anything.
3. Back up the workflow database, then install. The first session of the new build migrates the database and starts the runtime, which then acts.

**Rollback.** Revert the part's pull request and reinstall, then restore the database backup: the migration raises `user_version`, and an older build refuses a newer database ([`sqlite.rs`](../tj/src/sqlite.rs)). Sessions recorded since the backup drop out of TJ's store; their conversations stay in each client's history and resume by ID. A removed worktree comes back from its merged pull request: `git worktree add .worktrees/<name> <head>`, fetching `refs/pull/<n>/head` if needed. History-only commits are under `refs/tj/saved/`. Caches don't come back; their tools rebuild them.

---

## 8. Open questions

- [ ] **Keeping sessions and launches through 2i's upgrade** (owner: Tommy, before 2i merges). `personal:migrations` keeps an in-place upgrade only for a schema its owner has declared stable. *Recommendation:* declare `sessions` and `launches` stable from 2i, so the sessions open when you install it come back with `tj recover --open`. If not, 2i replaces version 7 like any older schema, keeping `.v7.bak`: nothing recorded before it is reopened, and recovery starts with the first launch after the install.
- [ ] **A separate requirements page** (owner: Tommy). `design:levels` now asks full-level work for `requirements.md` before the design. This design was accepted before that convention, with your outcome and review as its requirements (the Outcome asked row and [4.1](#41-tommys-review-2-december-2026)). *Recommendation:* no separate page for this design; new full-level work gets one.
- [x] **The old sibling folder** (owner: Tommy; accepted as recommended, 2 Dec 2026). 17 worktrees here sit in `tjentic.worktrees/`, beside the clone, where `dev:branching` now forbids them. *Recommendation:* let step 2j treat `<checkout>.worktrees/` as TJ's for merged removal after the quiet hour only, so they go without anyone, and never create one there.
- [ ] **`watch_pull_request` after step 2i** (owner: Tommy, decided when step 3 rebuilds TJ's tools). Its closeout receipt no longer finishes a session, but it still closes the workflow item's phase, and the pull request it records is the session's. *Recommendation:* keep the tool and its receipt's item closing until step 8, and its record links a pull request to its session until the `pull_request` tool exists, and retire the receipt.
- [ ] **tmux and Windows Terminal tabs** (owner: Tommy). *Recommendation:* add them to the `terminal` adapter when you use either; until then `tj recover` refuses outside Kitty and the plan records the gap.
- [ ] **What a launcher sees at logout and shutdown** (owner: step 2i's builder). Whether KDE's logout quits Kitty before systemd sends `SIGTERM`, whether it closes Kitty's windows while Kitty runs on for 3 seconds, which logind doesn't show, and what logind and `systemctl` report meanwhile; checked by hand before 2i merges. If any of them would be recorded as a close, the rule changes before 2i merges.
- [ ] **Claude's screen and its turns** (owner: step 7's builder). Whether the transcript shows turn boundaries reliably enough to end a Claude screen session; if not, step 9 closes the gap.

---

## 9. Delivery

| Step | What it builds | State |
| --- | --- | --- |
| This design | This page, the [core design](core.md#6-build-order)'s parts 2i to 2l and step 3b, and the [plan](../plans/migration/PLAN.md) | Accepted by Tommy, 3 Dec 2026, in [PR #151](https://github.com/tjentic/tjentic/pull/151) |
| [2i](core.md#step-2i-finished-work) | Each launch's ending and each session's tab, work and outcomes, starters and own commits, linked pull requests, watching GitHub, `tj finish`, `tj status`, and the store migration | Not started; after 2f |
| [2j](core.md#step-2j-worktree-removal) | Removal, saved refs, TJentic's `disposable` list, and `tj-listener sessions recreate`, which `tj recover --resume` calls for a missing worktree | Not started; after 2i and 2g |
| [2k](core.md#step-2k-tj-recover-reopens-unfinished-sessions) | Both forms of `tj recover`, reopening through 2j's recreation, the Kitty adapter and the Python hand-over; [`docs/sessions`](../docs/sessions/README.md) describes tabs, work, finishing, removal and recovery as they then work, and each part before it updates `docs/` for what it shipped | Not started; after 2j |
| [2l](core.md#step-2l-azure-boards-items) | Azure Boards state and completion | Not started; after 2h and 2i |
| [3b](core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool) | Ending finished Codex sessions, the `worktree`, `pull_request` and `finish` tools, `gh pr create` disallowed, handoff tabs without `--hold`; `docs/sessions` updated for them, and this design marked built | Not started; after 3 and 2k |
| 5, 7, 8, 9 | Their carried cases | With each step |
| Conventions | Proposals through `dev:adopting-conventions`, made once 2j ships: retire `dev:pull-requests`' after-merge cleanup clause, now TJ's work; and add to `dev:work-items` that a closing keyword declares the merge as the resolution, which TJ and the platforms then carry out | After 2j; the standards' maintainer decides |

---

## 10. Design checklists

### 10.1 Rust

**Structure**

| Decision | Answer |
| --- | --- |
| Crates | One package, `tj`, as now |
| Modules | Every command TJ runs in a tab it opened takes a hidden `--pause-on-error` option: the Python `tj recover --resume` from 2k, `tj-listener codex resume` from 3b and `tj-listener claude` from step 7. **2i:** `domain::session::work`, new, owns a session's work: whether it is finished and how, which pull requests are its own, each worktree's starter and the commits that are a session's own, with its use cases in `work/service.rs`: watching, finishing, `tj finish`. `domain::session` gains `Ending` and `Tab`, how a launch ended and what that makes the session's tab, replacing the free-text `EndReason`, and loses `Claim`. `github` gains pull requests by branch and by number, issue state and rulesets; `worktree` gains reading a worktree's state and `HEAD` log; `sqlite` the columns and tables; `cli` `finish` and `status`, and `sessions end` takes an `Ending`. `processes` reads a process's boot ID and start ticks on Linux. **2j:** `domain::cleanup`, new, owns whether a worktree may be removed and the removal's journal, with `cleanup/service.rs` sweeping and removing. `worktree` gains status, hidden flags, history-only commits, saving refs, removal and branch deletion; `processes` gains which processes work inside a folder. `cli` gains `sessions recreate <session>`, which recreates a session's missing worktree as recovery step 4 describes, from the removal's journal or the session's branch. **2k:** `domain::session::service` gains reopening for both forms; `terminal`, the Kitty adapter planned for `tj open`, arrives here; `cli::recover` only parses and prints. **2l:** `domain::item` gains reading state and the `Completion` port; `azure` implements them. **3b:** the session loop's ending, and `tool`'s `worktree`, `pull_request` and `finish`. No `shared` or `common` module. Each part adds at most one domain module. |
| Visibility | As in the [core design](core.md#22-modules-of-tj): `pub` only for what `main.rs`, `cli` and `tests/it` use, and the types that API exposes |
| Wiring | `main` reads the clock, `KITTY_LISTEN_ON` and `KITTY_WINDOW_ID`, builds the Git, process, GitHub, Azure and Kitty adapters, and passes them in |
| Names | `session::Ending`, `session::Tab`, `session::Closer`, `session::Stop`, `session::Recovery`; `work::State`, `work::Outcome`, `work::Declarer`, `work::Event`, `work::Worktree`, `work::Visit`, `work::HeadMove`, `work::Commit`, `work::Pull`, `work::Link`, `work::Left`, in a submodule because step 3 gives `session::Event` to what a client did; `cleanup::Removal`, `cleanup::Checkout`, `cleanup::Verdict`, `cleanup::Evidence`, `cleanup::Reason`, `cleanup::State`; `item::ports::Completion`; `terminal::Kitty`, `terminal::Window`. No category words. |

**Domain types**

| Decision | Answer |
| --- | --- |
| Values | `forge::Branch`, the existing `worktree::Branch` (a name and its commit) moved into the domain, because `work::Worktree` holds it: built only by the worktree adapter from what Git reports, so it has no parse; the adapter passes names back to Git as full `refs/heads/<name>` refs, which can't be read as options. `forge::Oid` and `forge::Pull`, kept; `Pull` gains its base branch, its description and its head repository's ID. `work::HeadMove`: one `HEAD` log entry, the commit it moved to, when, that commit's committer time and the branch checked out, built only by the worktree adapter. `work::Visit`: a session in a worktree from one time until another or still, built from launch records and the `worktree` tool's record. `work::Pull { repository, number, link }` with `work::Link::{Recorded(Tool), Corroborated { commit }}` and `work::Tool::{PullRequest, WatchPullRequest}`. `work::Left`: everything [nothing left](#32-how-tj-learns-the-work-is-finished) checks, each listed: the session's open pull requests, its own and shared commits not yet merged on any branch, each worktree it was in that has changes or a `HEAD` outside every merge, and what it left in a checkout outside `.worktrees/`, with `is_nothing()`. `work::Commit`: an own or shared commit as TJ recorded it, with its branch and time. `session::Ending::{Quit, TabClosed, HungUp, Terminated, Crashed, Finished, NotStarted, Unrecorded}`. The `sessions end` command parses a name strictly, with `EndingError`, and accepts `closed` as `Unrecorded` for launchers started before the upgrade. A stored row reads a name it doesn't know, such as `closed`, as `Unrecorded` and keeps the text, because an ended launch is never written again. `Wrapper`, kept, gains the boot's ID and the process's start ticks on Linux, or its creation time on Windows, in place of a start time computed from the clock. `cleanup::Checkout`: what Git and the process table say about one worktree, built only by the adapter. `cleanup::Evidence::{Merged { pull, head }, Unused, Recreated { from: TypedUuid<Removal> }}`. `cleanup::Verdict::{Remove(Evidence), Keep(Reason)}`. `cleanup::Reason::{Outside, Unregistered, Primary, Locked, Nested(path), Unfinished(session), Held(item), InUse { pid, name }, Changed(count), Hidden(path), Ignored(paths), NoEvidence, NotLanded, Quiet(until), Stuck { git, remaining }, BranchAhead, Unknown(fact)}`. `terminal::Window`, a Kitty window ID, numeric, checked against `kitten @ ls`. `Summary`, the agent's line for `finish`: non-empty, at most 200 characters, with `SummaryError`. The `complete` setting reuses `project::Policy`, as `create` does. |
| Entities | `Session`, kept, gains `work: work::State` and its pull requests. `Launch`, kept: `LaunchState::Ended` holds an `Ending` instead of an `EndReason`. `work::Worktree`, with `Id<Worktree>` from the store, unique by its Git folder and that folder's creation time, with getters for its path, branch, head and starter. `cleanup::Removal`, with `TypedUuid<Removal>`, assigned when TJ first decides about a worktree, and getters for its path, branch, head, state, the evidence it was removed on, discarded entries and saved refs. |
| Aggregates | `Session` is the root of its work, links and pull requests. `work::Worktree` is its own root and holds its starter's session ID, not the session; its starter is set once, when TJ first sees it or the `worktree` tool makes it. `Removal` is its own root and holds the session IDs it waits on, not the sessions. |
| State | `work::State::{Unknown, Untracked, Unfinished, Finished { at, outcome }}`, changed only through `Session::track()`, `Session::finish(outcome, left, now)` and `Session::reopen_work()`, the last for a worktree that changed after a merge, or new work by a finished session that runs again. `work::Outcome::{Merged { pulls, head }, ItemClosed { item }, Declared { by: Declarer, summary }}`, with `Declarer::{You, Agent}`. `session::Tab::{Open, Closed(Closer), Stopped(Stop), Unknown}`, with `Closer::{You, Tj}` and `Stop::{HungUp, Terminated, Crashed, Lost, Cutover}`, `Cutover` for a cutover launch its old launcher ended, derived from the session's last started launch and never stored, so a tab can't hold an ending that isn't a stop. `cleanup::State::{Kept { reason, since }, Removing { head, branch, started_at }, Removed { at, branch: Disposal }}`, with `cleanup::Disposal::{Deleted, AlreadyGone, Kept(BranchKept)}` for the branch, with `cleanup::BranchKept::{Ahead, Default, Protected, CheckedOutElsewhere, Moved}`. `Removal::start` accepts `Kept`. `Removal::keep` accepts `Kept` and `Removing`, which is how a removal Git refused becomes stuck. `Removal::finish` accepts `Removing`. `Removal::gone` accepts `Kept` for a worktree Git no longer lists and whose folder is gone, removed by someone else, and records it removed with its branch `AlreadyGone` or kept, so its path is free again. |
| Behaviour | `Launch::tab(&self) -> Tab`. `Worktree::commits(&self, moves: &[HeadMove], visits: &[Visit]) -> Vec<(Handle, Commit)>` applies the same-second rule, and marks a commit shared when more than one session was in the worktree, counting a subagent as its parent. `Session::link(&mut self, pull)` records a pull request once, recorded or corroborated. `Session::finish` refuses a merge or an item outcome while `left` isn't nothing; a declaration carries no `left`, because you decide yours and the `finish` tool makes L4's checks. `Session::reopens_with(&self, form: Recovery, launch, processes)` for both forms of `tj recover`, with `Recovery::{Unfinished, Open}`. `Checkout::verdict(&self, evidence, sessions, now) -> Verdict` decides a removal from facts, including whether each merged head contains the worktree's `HEAD`, which the `Checkouts` port asks Git and `Checkout` carries. `tracker::Selection::fixed_by(&self, pull)` reads the app's default `AB#` rule. No free functions. |
| Events | `work::Event::Finished`: the session process ends the session, and the runtime queues the removal. `work::Event::Reopened`: the runtime cancels a removal not yet started, and the session process drops a pending end. `Session::finish` and `reopen_work` push them, and the store's `save` drains them into a `work_events` table, the outbox, in the same transaction, with a receipt for each consumer: the session process and the runtime for both. Step 2e's messages carry text into a conversation, so they can't carry these. `cleanup` raises none: only `tj status` reads it. |

**Boundaries**

| Decision | Answer |
| --- | --- |
| Ports | `forge::ports::Pulls` (GitHub; Azure Repos later), `item::ports::Tracker` gains `state` (GitHub in 2i, Azure in 2l), `item::ports::Completion` (Azure only, because GitHub completes on its own), `work::ports::Worktrees` (Git: a worktree's branch, head, changes and `HEAD` log, and whether a commit is in a head), `cleanup::ports::Checkouts` (Git and the process table), `session::ports::Tabs` (Kitty; tmux and Windows Terminal later). Each is an external boundary, and the `worktree` adapter implements both Git ports. The clock is passed in. |
| Wire and row types | `github` owns the GraphQL response types, `azure` the state and type-state types, `worktree` the parsed `git log -g` lines, and `sqlite` the rows for the new columns, `worktrees`, `session_pulls`, `removals` and `removal_entries`. Each converts at its edge, and no domain type derives serde. |
| Storage | Diesel and SQLite, as now, through the store's one baseline, recorded in `user_version`, as the [importer removal design](remove-agent-store/design.md) left it: no `__diesel_schema_migrations` beside it. One immediate transaction per finish, per link, per worktree record and per removal state change; network and Git calls stay outside transactions. Busy maps to unavailable and is retried on the next look. A unique path among removals not yet removed maps to conflict, and binding checks it in the same transaction. **2i's upgrade**: the baseline becomes version 8, since steps 2d and 2e took 6 and 7. `Store::open` copies a version 7 database to `.v7.bak` and upgrades it in place, in one write transaction under the replace lock, rather than replacing it as it replaces versions 1 to 6, because its sessions and launches are what `tj recover --open` reopens after the upgrade. `personal:migrations` keeps upgrades only for a schema its owner has declared stable, so the upgrade rests on Tommy declaring `sessions` and `launches` stable from 2i, which 2i's pull request asks him to do: his asked outcome of 3 Dec 2026, `tj recover --open` reopening what was open, needs them kept. Each later part that changes the schema adds its own in-place step the same way. The upgrade adds `sessions` columns for work, outcome, its reference, declarer, summary and finished time, and sets every existing session's work to unknown, or untracked where a launch is unended; adds `launches` columns for the wrapper's boot ID and start ticks, the branch its folder held when it bound, when the client started, and `cutover`, set on every launch unended at the migration, whose boot ID and ticks the runtime's first start fills for wrappers still running; adds `worktrees` (each checkout TJ reads: path, Git folder and its creation time, the repository's common Git folder, branch, head, starter under `.worktrees/` only, the launch the `worktree` tool made it for, the last `HEAD` log entry read, by its time and commit, last seen), `session_commits` (session, checkout, commit, branch, time, whether shared, when recorded), `merged_commits` (a repository's common Git folder and a commit TJ has seen merged, so it is never asked about again), `session_branches` (session, checkout, branch, first seen), `checkout_changes` (checkout, path, content hash, the snapshot that first saw it, and the session running there alone since the one before, if any), for checkouts outside `.worktrees/` and `session_pulls` (session, repository ID, number, how it was linked, the commit for a corroborated link, when); adds `work_events` (session, kind, when, and when the session process and the runtime each took it); adds to `session_links` whether each linked item was open at TJ's first look after the link, and whether it was open at the latest look that asked; drops `worktree_claims`. It leaves every launch's ending as it was: the new endings are new names. The `sessions end` command checks each name it is given. **2j**, upgrading 8 to 9 in place, adds `removals`, each with the evidence it was removed on, and `removal_entries` (discarded entries and saved refs). **2l**, upgrading in place, adds `item_transitions` (pull request, item, state written, when), so a transition is applied once. `Session`, `Worktree` and `Removal` are restored from their rows. |

**Errors**

| Decision | Answer |
| --- | --- |
| Error enums | `Session::track` can't fail: tracking a tracked session changes nothing, and neither does linking a pull request twice. `Session::finish` returns `work::FinishError::{AlreadyFinished, Left(Left)}`; `Session::reopen_work` returns `NotFinished`. The `sessions end` command's parse returns `EndingError` for a name it doesn't know. Binding gains `BindError::Removing`, for a launch in a worktree being removed; `ClaimError` and `ReleaseError` go with claims. Each of `Removal`'s three transitions has its own error, because they fail for different reasons: `start` returns `cleanup::StartError::{Removing, Removed}`, `keep` returns `cleanup::KeepError::Removed`, and `finish` returns `cleanup::FinishError::{Kept, Removed}`. `DeclareError` for the `finish` tool: `OpenPull`, `SubagentRunning`, `Unpublished`, `Store`. `OpenPullError` for the `pull_request` tool: `NotPushed`, `Body`, `Forge`, `Store`. `RemoveError`: `Refused` with Git's message, `Residual`, `Git`, `Store`. `ReopenError`: `NoTerminal`, `WindowGone`, `WorktreeGone`, `Launch`, `NotPickedUp`. Per port: `PullsError` (`Unavailable`, `SignedOut`, `Malformed`), the tracker's `StateError`, `CompleteError`, `WorktreeError` (`Git`, `Gone`), `CheckoutError` (`Git`, `Processes`), `TabError` (`NoTerminal`, `WindowGone`, `Launch`). Store calls keep `StoreError`. Lower errors are kept as the source inside a variant naming what failed. |
| Panics | None new |

**Dependencies**

| Decision | Answer |
| --- | --- |
| Crates compared | None added. **Git:** `gix` 0.91 reads status but has no worktree removal with Git's checks; `git2` 0.21 binds libgit2, a C library whose worktree prune lacks them too. The `git` command is kept, as the worktree adapter uses it now, because removal must run Git's own check. **GitHub:** `graphql_client` 0.16 generates typed queries but needs a token and HTTP of its own. `gh api graphql` with serde types uses your `gh` login, as the listener does now, and `octocrab` was compared in the core design. **Patterns:** Git matches the `disposable` patterns itself (`git ls-files --exclude-from`), so `globset` isn't needed. Working folders come from `sysinfo`, already a dependency, which reads them on Linux and Windows. Kitty is driven with `kitten @`, which ships with Kitty; no maintained crate speaks its remote-control protocol. Azure uses the HTTP client of step 2h. |

**Tests and toolchain**

| Decision | Answer |
| --- | --- |
| Tests | The cases in [6.2](#62-cases-by-part), with their tiers. The verdicts, the work rules, own commits and tab endings are unit tests on data. Own commits and corroboration also run against real Git. Removal needs real Git and real processes. Recovery needs a fake `kitten` and a fake launcher. Ending needs the native rig. The clock is passed in. |
| Toolchain | The `uuid` dependency gains its `v4` feature, for `TypedUuid<Removal>`. No other change, and no `unsafe`. |

### 10.2 Python

Python changes in three parts: step 2i (the launcher records how its launch ended), step 2k (the hand-over and showing a failed start) and step 3b (handoff tabs without `--hold`).

| Decision | Answer |
| --- | --- |
| Distribution | The existing `tjentic` |
| Modules | None new. In 2i, `tjentic.sessions.lease` records the launch's ending: `_orderly_exit` remembers which signal arrived, and the lease reads the client's exit status, polls its terminal for a hangup, and after a hangup waits up to 3 seconds for the terminal and asks `_stopping()`. In 2j, `tj recover --resume` calls `tj-listener sessions recreate` when the session's recorded folder is missing, before it opens the session. In 2k, `tjentic.cli.recover` hands over, and `tj recover --resume` gains a hidden `--pause-on-error` option, which TJ puts on the command of each tab it opens, to wait for a key after a failed start. In 3b, `tjentic.terminal` drops `--hold`. |
| Public API | 2i adds `tj status` and `tj finish <session> [--summary]`, handed over to `tj-listener status` and `tj-listener finish` with TJ's state folder. `tj recover` gains `--open` and `--list` in 2k, handed over to `tj-listener recover --open`, and `tj recover --resume` calls `tj-listener sessions recreate` for a missing worktree. Nothing else changes. |
| Entry point and I/O | `tjentic.cli.main` stays the only entry point. `recover` decides from the parsed arguments it already receives. The lease finds its terminal once, when it opens: the parent of its session leader, read from `/proc` with its start time, so a reused process ID isn't mistaken for it. `_stopping()` runs `busctl`, for logind's shutdown state and your session's, and `systemctl`, each with a one-second timeout, only on Linux and only after a hangup. No import does I/O. |
| Dependency direction | Unchanged |
| Records and values | None new |
| Closed choices | `Ending`, a `StrEnum` of the endings the launcher records: `quit`, `tab-closed`, `hangup`, `terminated`, `crashed` and `not-started`. Its values are the names `sessions end` takes. |
| Dispatch | None |
| Behaviour owner | `Lease` decides its ending, because it saw the signal and the exit status. `recover` owns the hand-over decision. `_terminal()` and `_stopping()` are module functions, stateless questions to the system. |
| Open modelling choices | None |
| Adapters | logind and systemd, through their commands, in `tjentic.sessions.lease`; Kitty stays in `tjentic.terminal` |
| Protocols | None |
| Exceptions | None new |
| Absence and failure | A terminal that can't be read counts as gone, and `_stopping()` answers yes when it can't tell, so an ending that isn't proven a close is recorded `hangup`: at worst a tab reopens. Outside Linux the terminal check isn't made, and a hangup is recorded `hangup`. |
| Reporting | `main` already catches `TjenticError` and `OSError`, prints one line and exits non-zero ([`cli.py`](../src/tjentic/cli.py)). The hand-over returns the Rust command's exit status unchanged. |
| Packages compared | `jeepney` reads D-Bus in pure Python; `busctl` and `systemctl` ship wherever logind runs, and one read after a hangup doesn't justify a dependency. `psutil` reads processes on every platform; `/proc` gives the parent and start time on Linux, the only system where the check runs. Chosen: the commands and `/proc`. |
| Tests | `tests/test_cli.py`: `test_bare_recover_hands_over_to_the_listener`, `test_recover_with_a_query_still_searches`, `test_failed_start_in_a_tj_tab_waits_for_a_key`. `tests/test_lease.py`: `test_quit_ends_with_quit`, `test_hangup_with_the_terminal_running_ends_tab_closed`, `test_hangup_when_the_terminal_exits_ends_hangup`, `test_hangup_during_shutdown_ends_hangup`, `test_hangup_in_a_closing_login_session_ends_hangup`, `test_client_exiting_zero_on_hangup_ends_tab_closed`, `test_terminate_ends_terminated`, `test_crash_ends_crashed`, with a stand-in terminal that owns the session's pty, and fake `busctl` and `systemctl` on `PATH`. `tests/test_handoff.py`: `test_handoff_tab_does_not_hold`. The 3-second wait is a parameter the tests shorten. No randomness. |
| Toolchain | No change |

---

## 11. Status and change log

**Accepted, 3 Dec 2026.** Tommy accepted L4 to L9, L11 and removing the old sibling folders on 2 Dec 2026, and L1, L2, L12 and L4's changed checks on 3 Dec 2026 ("just get on with all of this", [recorded on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7389813370)).

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 1 Dec 2026 | First proposal, after reading TJ Agents' closeout, cleanup and recovery plans and code, TJentic's session store, waits and recovery, the plan's managed workflow roadmap, the core design's sections 1 and 6, and nine other tools that run agents in worktrees |
| 1 Dec 2026 | Revised after the first independent review (lane L1), which found 1 critical, 5 high, 10 medium and 11 low findings. All are fixed, as in the [review record](https://github.com/tjentic/tjentic/pull/151#issuecomment-7390917841). The approach changed: claims decide whose work a branch is; step 2i split into 2i to 2l; L2 now needs Tommy; L11 added. |
| 1 Dec 2026 | Revised after the second pass, on the fixes only, which found 1 high, 3 medium and 7 low findings, none losing data on the common paths. All are fixed, as in the second table. The approach changed: claims are made only under `.worktrees/` and pass on only once the owner is finished, so the Replaced outcome is gone; a merge counts only after the claim; a removal Git refuses can end as stuck. |
| 1 Dec 2026 | Revised after the third pass, on the second fixes only, which found 4 medium and 5 low findings, one a verified loss through `git worktree prune`. All are fixed, as in the third table. The approach changed: claims never move; "merged after the claim" is what GitHub showed at the claim, not a clock; TJ never deletes files itself or prunes; unclaimed unused worktrees go after a quiet day. |
| 1 Dec 2026 | Revised after the fourth pass, on the third fixes only, which found 3 medium and 4 low findings, none losing data. All are fixed, as in the fourth table. The approach changed: a claim's baseline is GitHub's newest pull request number and the pull requests open at the claim; a session claims only at its first launch in a worktree; a worktree is kept while any unfinished session, guests included, is recorded there. |
| 1 Dec 2026 | Revised after the fifth pass, on the fourth fixes only, which found 1 medium and 3 low findings, none losing data. All are fixed, as in the fifth table: one wording for when a claim ends; claims since step 2i, except for former guests; a pull request counts once TJ saw it open during the claim, and the moved-head condition is dropped. |
| 1 Dec 2026 | Revised after the sixth pass, on the fifth fixes only, which found 1 medium and 2 low findings, none losing data. All are fixed, as in the sixth table: a session claims only where no other session launched since the path was last gone, and TJ keeps a record of guests. |
| 1 Dec 2026 | Revised after the seventh pass, on the sixth fixes only, which found 1 medium and 5 low findings, none losing data. All are fixed, as in the seventh table: the condition about launches since a path was last gone is replaced by a one-time settlement in step 2i's migration, and an ended claim is kept and comes back with a worktree `tj recover` recreates. |
| 1 Dec 2026 | Revised after the eighth pass, on the seventh fixes only, which found 2 medium and 4 low findings, none losing data. All are fixed, as in the eighth table, by simplifying: a session claims only at its first launch at a path, read from the launches the store already records; step 2i's migration gives every worktree with older sessions a settled claim no session owns; ended claims are deleted, not kept or restored. |
| 1 Dec 2026 | Revised after the ninth pass, on the eighth fixes only, which found 1 medium and 3 low findings, none losing data. All are fixed, as in the ninth table: Recreated evidence removes a worktree brought back only to read a finished session; a guest's change doesn't reopen the claimant; launches compare worktree roots; cases for a claim ending. |
| 1 Dec 2026 | Revised after the tenth pass, on the ninth fixes only, which found nothing medium or worse and 4 low findings. All are fixed, as in the tenth table. A final check of those fixes found nothing material, and noted that the storage rows didn't yet say a removal keeps its evidence; they now do. |
| 2 Dec 2026 | Tommy's review: L4 to L9, L11 and the old sibling folder accepted; L2 and finish detection reopened, with tab state recorded apart from work state and `tj recover --open` ([4.1](#41-tommys-review-2-december-2026)) |
| 2 Dec 2026 | Revised for Tommy's review. A session's tab is recorded on each launch as it ends, and counts as closed only on positive evidence; `tj recover --open` reopens tabs that stopped while open, and the bare form unfinished work (L2). Claims, baselines, guests and settled claims are gone: a pull request is the session's when TJ's tools recorded it, or when TJ's launch records, the worktree's `HEAD` log, the commit and GitHub agree, and every outcome needs nothing left (L1). The `pull_request` tool is added to step 3b and step 7 (L12). The accepted removal of the old sibling folders is applied to gate 1. Checked against the marketplace's 2 Dec pins, including Diesel's. |
| 2 Dec 2026 | Revised after the independent review of that revision (lane L1), which found 9 medium and 7 low findings, none losing data through removal. All are fixed, as in the [review record](https://github.com/tjentic/tjentic/pull/151#issuecomment-7390917841): a quit needs the terminal still up; sessions running at the upgrade reopen with `--open`; one nothing left for every outcome, covering every branch and worktree; own commits recorded as found; `lost` derived; a wider gate 6. |
| 2 Dec 2026 | Revised after the second pass (lane L2), on those fixes only, which resolved 13 of the 16 findings, part-resolved 3, and found 2 medium and 4 low findings. All are fixed, as in the review record: a commit is merged when any merged pull request carries it; commits and new changes in your checkout are left; unknown work stays unknown; old launches' process identity is filled at the first start. |
| 2 Dec 2026 | Revised after the third pass (lane L2), on the second fixes only, which resolved all six and found 2 medium and 1 low findings, all in checkouts outside `.worktrees/` or the merged lookup. All are fixed, as in the review record: commits in your checkout are not a session's work; only what it left there alone counts, and its `finish` tool lists that rather than refusing. |
| 2 Dec 2026 | Revised after the fourth pass (lane L2), on the third fixes only, which resolved all three and found 1 medium and 1 low finding in the rule for your checkout. Both are fixed, as in the review record: commits there use the same merged test as in worktrees, and changes are snapshotted when each launch ends too. |
| 2 Dec 2026 | Checked after the fifth pass (lane L4), on the fourth fixes only, which resolved both and found nothing medium or worse: 4 low edge cases and 4 unclear phrases in the rule for your checkout. The phrases are reworded, changes TJ can't date count for no one, and the remaining edges are recorded as given up. |
| 3 Dec 2026 | Accepted by Tommy: L1, L2, L4's changed checks and L12 as recommended ([PR #151](https://github.com/tjentic/tjentic/pull/151)) |
| 3 Dec 2026 | Fixed after TJ's review of the merged branch: 2i upgrades version 7 to 8 in place, and asks Tommy to declare `sessions` and `launches` stable, as `personal:migrations` requires; 2k adds `--open` to the Python parser; work events go through a `work_events` outbox, not step 2e's messages; without logind or systemd a hangup is `hangup`; sweep candidates' branches are watched; gate 1 lets recreated sibling folders go; the review tables moved to #151. A separate requirements page, which `design:levels` now asks of full-level work, isn't added: Tommy accepted the outcome and this design before that convention, and his words are the Outcome asked row and section 4.1. |
| 3 Dec 2026 | Fixed after TJ's second review: Azure transitions are recorded and applied once; `work::Left` lists all of nothing left; an item already closed when linked finishes nothing; each removal transition has its own error; deleting a branch removes its config; keeping sessions through 2i's upgrade and a requirements page are open questions for Tommy. Not changed: the page's length and paragraph layout, and the crates compared, which an accepted design under build would rewrite for no change of approach. |
| 3 Dec 2026 | Fixed after TJ's third review: `tj recover` compares a worktree's branch with the one the session's own launch recorded; a finished session that runs again and gains work is unfinished again; `tj recover --resume` recreates a missing worktree through `tj-listener sessions recreate`, shipped no later than 2j; a new `tj codex` launch binds its thread while Codex runs; an item's state is recorded at the first look after its link; `--successor` declares its predecessor finished until #265 removes it. |
| 3 Dec 2026 | Fixed after TJ's fourth review: a worktree reopens on any branch its session checked out there; `--successor` declares nothing, and recovery reopens one of the pair; reopened tabs get the same environment as today's terminal adapter forwards; `sessions recreate` ships with 2j in every section. |
| 3 Dec 2026 | Fixed after TJ's fifth review: a corroborating commit must be one the pull request's base didn't already hold; a removed worktree whose branch moved on is recreated detached at its journalled head. |
| 3 Dec 2026 | Fixed after TJ's sixth review: `watch_pull_request`'s receipt keeps closing the workflow item's phase until step 8; each link records its item's first-look state, and a session with several items finishes by them only when all are closed; the Rust drivers of steps 3 and 7 record the same endings and carry 2i's ending cases. |
| 3 Dec 2026 | Fixed after TJ's seventh review: a recreated worktree is removed only on recreated evidence until its session has launched there; nothing left covers every checkout outside `.worktrees/` a session was in, tab open or not; a `Finished` event recorded with no launch running is taken at once, so a session resumed to read isn't ended. |
| 3 Dec 2026 | Fixed after TJ's eighth review: reopened means the client started, recorded by the launcher, and `tj recover` updates once before opening tabs; the session process rereads the work before ending and receives `Reopened`; 2k adds `--list`, and listing options never reopen; a kept worktree removed by hand is recorded gone. |
| 3 Dec 2026 | Fixed after TJ's review of #278: `tab-closed` needs the terminal's own `POLLHUP`; a `SIGHUP` alone is `hangup`. |
| 4 Dec 2026 | Fixed after TJ's second review of #278: only Kitty is trusted as the terminal; a launcher that can't find the parent still watches its terminal. |
| 4 Dec 2026 | Changed while building 2i, for Tommy to accept with #278 and #285: `worktrees.common_dir`, `session_commits.recorded_at`, `merged_commits` and `session_links.item_open` join version 8, so 2i still changes the schema once. An ending is decided from what held when the client exited, and a terminate signal at any time before the decision wins. A terminal counts as hung up when polling reports it (Linux) or it refuses `tcgetattr` (every POSIX system; unverified on macOS). A launch's process start is read through `procfs` on Linux and its boot time through `sysinfo` elsewhere. |
| 4 Dec 2026 | Changed while building 2i's work, for Tommy to accept with #285: the Python `tj` gains `tj status` and `tj finish`, as section 1 and the 2i step already named them; a worktree moved with `git worktree move` isn't followed, and is an unknown fact that holds every session that ran in it unfinished until `tj finish` declares it. |
| 4 Dec 2026 | Changed while building 2k's first half, for Tommy to accept with #287: a missing worktree Git still registers is restored in place from its registration, never by removing it, and checked as if it had never gone; any other missing worktree comes from the branch of the latest launch there, and only if TJ recorded it as this repository's checkout; one `tj recover` runs per repository at a time. |

Each review pass's findings and their dispositions are in the [review record on #151](https://github.com/tjentic/tjentic/pull/151#issuecomment-7390917841).

</details>

Not verified: Kitty closing a tab when its program exits with nothing else holding it (documented behaviour, checked in 3b). What a launcher sees when KDE logs out or shuts down, and what logind and `systemctl` report meanwhile. Whether `sysinfo` reads every process's working folder on Windows. Whether Codex can disallow `git worktree add` and `gh pr create`. How Claude's screen shows turn boundaries in its transcript. `gh api graphql` with an alias per branch at 50 branches. Whether `Commit.associatedPullRequests` returns a squash-merged pull request for the commits it carried; if not, those commits stay left and the session unfinished, never the reverse. Verified here on Git 2.56.1, 1 Dec 2026, marked ✔: the `git worktree remove` behaviours, by this design and by its reviewer; the `--untracked-files=all` override; which folders carry `CACHEDIR.TAG`; the Azure Boards app's rules, from its documentation. Verified on 2 Dec 2026, marked ✔: on Git 2.56.1, the `HEAD` log times of a commit, an amend, a rebase, a cherry-pick and checkouts, against their committer times; on Kitty 0.51.1, that closing one tab sends its program `SIGHUP` while Kitty, the parent of the tab's session leader, keeps running; and, with a stand-in terminal that owned a pty and exited, that its program got `SIGHUP` and the terminal was gone half a second later. Verified by the reviewer, 2 Dec 2026, marked ✔: Claude Code 2.1.332 exits with status 0 when its terminal hangs up; `git reflog expire --all` in the primary checkout empties a linked worktree's `HEAD` log. Verified here, 2 Dec 2026, marked ✔: polling a terminal reports `POLLHUP` once it hangs up and nothing before; ext4 here reports a worktree folder's creation time. Code read at `28d519a`, 1 Dec 2026, and at `f2d5d67`, 2 Dec 2026.

---

## 12. Glossary

| Word | Meaning |
| --- | --- |
| Cache | A folder its tool marks with a `CACHEDIR.TAG` file as safe to delete and rebuild |
| Corroborated | Linked to a session by four independent facts agreeing, when no TJ tool recorded the link ([3.2](#which-pull-requests-are-the-sessions)) |
| Disposable | Ignored output a project declares rebuildable, in `.tjentic/config.toml` |
| Ending | How a launch ended, recorded by the session process that saw it: `quit`, `tab-closed`, `hangup`, `terminated`, `crashed`, `finished` or `not-started`. A launch with no ending whose process is gone reads as `lost`. |
| Finished | A session's work has an outcome: merged, item closed or declared |
| Gate | One condition a worktree must meet before TJ removes it |
| In a worktree | A session is in a worktree while its running launch began there, or while TJ's `worktree` tool has made it for that launch |
| Journal | The store row TJ writes before a removal and completes after, so a removal cut off halfway resumes |
| Linked worktree | Any checkout of a repository other than its primary one |
| Nothing left | No pull request of the session's is open, its commits are merged, the worktrees it was in hold nothing outside a merge or the default branch, and your checkout holds nothing it left there alone ([3.2](#32-how-tj-learns-the-work-is-finished)) |
| Own commit | A commit a worktree's `HEAD` log moved to, in the same second as its committer time, while the session, with its subagents, was the only session in that worktree |
| Shared commit | A commit made the same way while several sessions were in the worktree. It links no pull request, and keeps each of them unfinished until merged. |
| Primary checkout | The first checkout of a repository, which holds its Git folder |
| Quiet hour | How long a merged worktree where no session finished by that merge must go unchanged, after TJ first saw the merge, before TJ removes it; an unused one waits a day |
| Recorded | Linked to a session by TJ's own tool as it happened: `pull_request` or `watch_pull_request` |
| Saved ref | A ref under `refs/tj/saved/` that keeps a commit only a worktree's history reached |
| Starter | The first session TJ launched in a worktree under `.worktrees/` since Git made it, or the one TJ's `worktree` tool made it for |
| Stopped while open | A tab whose launch ended in any way other than you closing it or TJ ending it: a hangup with the terminal gone, `SIGTERM`, a crash, or no ending at all |
| Tab | Whether a session is open, closed by you, closed by TJ or stopped while open, from its last started launch's ending |
| Untracked | A session since step 2i, or running at its migration, with no work of its own: no item, no worktree it started, no own or shared commits and no pull request |
| Work | Whether what a session was doing is done: unknown, untracked, unfinished or finished |

## Sources

Read 1 Dec 2026.

- TJ Agents: [merge-worktree-cleanup](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/merge-worktree-cleanup/MERGE_WORKTREE_CLEANUP_PLAN.md), [verified-self-close](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/verified-self-close/GOAL.md), [verified-terminal-cleanup](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/verified-terminal-cleanup/GOAL.md), [outcome-verified-completion](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/outcome-verified-completion/GOAL.md), [prune-worktrees](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/.agents/engineering/utility/prune-worktrees/SKILL.md), [recover-agents](https://github.com/tj-agents/core/blob/1851c00c0e31a45a3784b7adf4aa4d5f92a03723/.agents/machine/utility/recover-agents/SKILL.md), [SessionCloseOperation](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/SessionCloseOperation/PLAN.md), [completion-ownership](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/completion-ownership/GOAL.md), [concurrent-session-close](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/concurrent-session-close/GOAL.md), [reaper-startup-handshake](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/reaper-startup-handshake/GOAL.md), [BUGS and MISTAKES](https://github.com/tj-agents/core/blob/8b5aa384992434a387c329df2843d6eb78a50f0b/BUGS.md), [PR #121](https://github.com/tj-agents/core/pull/121), the Rust [closeout](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/closeout.rs) and [lifecycle](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/run/lifecycle.rs), and [`tj recover`](https://github.com/tj-agents/agent/blob/475d4d591c5b1e2963c7ea5feb281d7aad52d7e0/.agents/agent/runtime/tj_recover.py). `plans/close-finished-sessions/GOAL.md` never existed in Git.
- Conventions, at the pins above: [`dev:pull-requests`](https://github.com/tjentic/dev-standards/blob/235767b/plugins/dev/skills/conventions/pull-requests/SKILL.md) (cleanup after the merge), [`dev:work-items`](https://github.com/tjentic/dev-standards/blob/235767b/plugins/dev/skills/conventions/work-items/SKILL.md) (In Review, resolving), [`dev:branching`](https://github.com/tjentic/dev-standards/blob/235767b/plugins/dev/skills/conventions/branching/SKILL.md) (worktree location, persistent branches).
- Other tools: the commits and issues linked in [what other tools do](#11-what-other-tools-do).
- Microsoft: [work item type states](https://learn.microsoft.com/en-us/rest/api/azure/devops/wit/work-item-type-states/list?view=azure-devops-rest-7.1) and [linking GitHub to Azure Boards](https://learn.microsoft.com/en-us/azure/devops/boards/github/link-to-from-github?view=azure-devops).
- [Cache Directory Tagging Specification](https://bford.info/cachedir/).
