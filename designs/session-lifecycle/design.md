# A merged session ends itself and its worktree goes

| Fact | Value |
| --- | --- |
| Status | Proposed, 5 Dec 2026, for Tommy to accept with [#151](https://github.com/tjentic/tjentic/pull/151) |
| Requirements | [requirements.md](requirements.md), proposed with this design |
| Item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Level | Full: removal deletes what `git revert` can't bring back, and the change adds two domain modules and store tables to the Rust core |
| Builds on | The [Rust-only design](../rust-only/design.md): the crate `tj` at the root, `store.sqlite3`, the runtime, step 2g's process groups and the `terminal` adapter that opens a handoff's Kitty tab |
| Cut from | The [full session lifecycle design at 9160b1a](https://github.com/tjentic/tjentic/tree/9160b1a/designs/session-lifecycle), proposed on 4 Dec 2026. This page keeps its accepted decisions and every removal gate that protects work. What it leaves out is listed in [later stages](#7-later-stages). |

### In 30 seconds

- **Finished means merged.** A session TJ launched under `.worktrees/` is finished when its own pull requests have merged into the default branch and nothing of its work is left ([L1](#3-decisions)).
- **It ends between turns, out of sight.** TJ ends it only when the transcript proves the turn and any background work ended, after a quiet minute, with its Kitty tab out of sight. Any doubt leaves it open.
- **Its worktree goes only on proof.** Eleven gates must hold, checked again just before Git runs: merged, clean, nothing ignored but caches, nothing running inside, every fact known.
- **Tommy sees first, and a rollback loses nothing.** Removals start only once Tommy confirms a repository's preview. What brings a worktree back lives outside the store.

---

## 1. Boundary

| Inside | Outside, for [later stages](#7-later-stages) | Talks to |
| --- | --- | --- |
| Which pull requests are a session's, and the Merged outcome | Every other outcome: declared, abandoned, item closed, judged | GitHub, through your `gh` |
| Ending a finished session between turns | The `tj finish` command and TJ's `finish`, `pull_request` and `worktree` tools | Git |
| Removing worktrees under `.worktrees/` | Worktrees anywhere else, and deleting any branch | Each client's own transcript, through the `history` adapter |
| `tj worktrees`, which shows each worktree's verdict, and the preview Tommy confirms | `tj status`, which [#318](https://github.com/tjentic/tjentic/issues/318) builds after this | Kitty's remote control, through the `terminal` adapter |
| | Recreating a removed worktree for you, and `tj recover`'s new forms | The process table, through `sysinfo` and `/proc` |

---

## 2. Plan

### 2.1 A session's work and its pull requests

- **In a worktree.** A session is in a worktree while a launch of it that began there is running. TJ identifies a worktree by its Git folder, `.git/worktrees/<id>`, and that folder's creation time, so one made again at the same path is a new worktree. A session that works there through absolute paths from another folder isn't in it.
- **Own and shared commits.** A commit is a session's own when the worktree's `HEAD` log moved to it, in the same second as its committer time, while that session was the only one in the worktree. Made while several were there, it is shared: it links no pull request and keeps each of them unfinished until merged.
- **Commits a rebase made.** While a rebase runs, `HEAD` is detached, so TJ gives its commits to the branch being rebased. It reads that branch's reflog entry `rebase (finish): refs/heads/<b>`, which covers the commits from the rebase's start to its finish.
- **Its work.** A session has work when it has a linked item, an own or shared commit, or a pull request. With none it is untracked, and holds no worktree. A session the store doesn't hold, such as one from before this version or a store reset, is unknown and holds none either ([L10](#3-decisions)).
- **Its pull requests**, most deterministic first ([L1](#3-decisions)):
  1. **Recorded:** registered for the session with `watch_pull_request`.
  2. **Corroborated:** all three facts hold. Its head repository is this one, by GitHub's ID. Its head branch is one the worktree had checked out while the session was in it. Its commit list, `PullRequest.commits`, holds one of the session's own commits recorded on that branch.

  Why three facts: each rules out a different mistake, a fork's branch of the same name, another session's pull request stacked on this branch, and a colleague's branch checked out here later.

### 2.2 Finished

The work is **Merged** when a launch of the session ran in a worktree under `.worktrees/`, at least one pull request is the session's, every one is merged or closed, at least one merged into the repository's default branch, and **nothing is left**. A pull request counts as merged only when its base is the default branch and the fetched tip of that branch holds its merge commit; one merged into any other branch keeps the session unfinished.

| Left | Why it keeps the session unfinished |
| --- | --- |
| An open pull request of the session's | Work under review ends by its merge |
| An own or shared commit that a local branch or a worktree's `HEAD` still reaches, and that isn't merged: in the fetched head of a pull request merged into the default branch, an ancestor of one, or in the freshly fetched default branch | Squash and rebase merges rewrite commits, so only the head GitHub merged still holds them. A commit amended, rebased, squashed or reset away is no longer work: the `HEAD` log alone keeps nothing, and removal saves it as a ref anyway. |
| A change, or a `HEAD` that isn't merged, in a worktree under `.worktrees/` the session was in, while that worktree exists | Uncommitted work is work, whoever made it |
| A fact TJ needs and can't read, such as an unread page or a worktree moved with `git worktree move` | Unknown is never finished |

- A look that finds something left again, before the worktree is removed, makes the work unfinished again.
- Given up: a change by a later session in the same worktree keeps the first unfinished too, because this version doesn't date changes.

### 2.3 Looking

- **Who looks:** the runtime, for each repository with a reason: a session TJ launched under its `.worktrees/` whose work isn't decided yet, meaning not finished, nor untracked once its launches have ended; a finished session's worktree not yet removed; or, in a repository it owns ([seen first](#26-seen-first-and-rolled-back-safely)), any worktree under `.worktrees/`.
- **When:** at the runtime's existing poll cadence, when it starts, and before it exits idle. When a launch ends, the runtime reads its worktree's `HEAD` log once more before deciding anything, so a commit made just before the tab closed is the session's.
- **What:** first it reads each worktree's branch, head and new `HEAD` log entries, and records own commits and branches.
  - Then one GraphQL request through `gh` per repository asks for its open pull requests, each watched branch's pull requests, the recorded ones, each candidate's commit list, and which pull requests carry each commit not yet known merged.
  - It fetches the default branch and `refs/pull/<n>/head` of each merged candidate.
- **Bounded, and nothing unread counts as none.** Each kind is paged with a limit, and what doesn't fit waits for the next look. A page not read or a request that failed makes those pull requests unknown, so a branch reused for a new open pull request is never read as merged. Looks pause while `rateLimit.remaining` is below 1,000 points, kept for your own `gh`.

### 2.4 Ending a finished session

Built on the launcher the switch gives `tj claude` and `tj codex` ([L5](#3-decisions)). That launcher hands the client the terminal's foreground, so the client reads your keys directly and TJ never sees them.

| # | Step | Why |
| --- | --- | --- |
| 1 | The runtime records the outcome for the launch running then. Only that launch's session process acts on it. A later launch, such as one resumed to read the session, never does. | A finish ends the run that did the work, never a later one |
| 2 | The session process waits for a safe point. The client's own transcript must show its last turn completed, with no tool call waiting for its result, a subagent's or a permission prompt's included, and no background task outstanding: no background shell, background subagent or monitor still running. The one exception is the task or monitor running TJ's own `tj watch` for this session, identified by its command line from TJ's launch record, never by a name pattern. Nothing may have been written for 60 seconds. A transcript TJ can't read, or can't prove all of this from, means no safe point ([L18](#3-decisions)). | Never end a client mid-turn, or while it waits on work it started. A final report reaches you first. |
| 3 | A turn that began after the outcome was recorded holds the session until you close the tab | A turn means someone still wants the session |
| 4 | It waits while the session is in front of you: its Kitty tab active in the focused window. TJ trusts `KITTY_WINDOW_ID` only when `kitten @ ls` shows that window's process as an ancestor of the launcher. Outside Kitty, or when TJ can't tell, it never ends the session. | You may be reading or typing in it. Typing needs focus. |
| 5 | It needs a look begun after the last turn ended, and doesn't end a session no longer finished. Then it checks steps 2, 3 and 4 again, immediately before step 6; if any fails, it starts over from step 2. | The work, the turn or your focus may have changed during the look |
| 6 | It ends the client's process groups as step 2g does (`SIGTERM`, 5 seconds, `SIGKILL`, then escaped descendants), records the launch ended `finished`, and exits as the [Rust-only design's exit codes](../rust-only/design.md#21-one-entry-who-is-calling) say: the client's own code, or 128 plus the signal that ended it | Identity comes from TJ's own launch record, never from the agent or a pattern |
| 7 | The tab closes because its program exited. A handoff's tab may run under Kitty's hold, as today's does (`kitten run-shell` with `KITTY_HOLD=1`), which would leave a shell there, so the launcher closes its own window, the one step 4 verified as its ancestor, with `kitten @ close-window --match id:<id>`, when `kitten @ ls` shows that window's program is this launcher or Kitty's hold around it. A `tj` you started from your own shell leaves you at that shell. TJ closes only its own verified window, never searches for one. If closing fails, the tab stays, gate 6 keeps the worktree, and `tj worktrees` says why. | Finding a tab by its title failed in TJ Agents: clients rewrite titles. Your shell may hold jobs of yours. |
| 8 | The runtime sees the launch end and its groups gone, reads its worktree once more, then sweeps that worktree | Removal starts only once the session has let go |

- **Given up: an unsent draft.** TJ can't see what you typed but haven't sent, so a draft left in a tab out of sight is lost when TJ ends the session, until step 7's driver draws Claude's composer and step 3's relays Codex's. The conversation itself is kept.
- **Given up: resuming after removal.** Once its worktree is removed, `tj recover <session id>` refuses, because the recorded folder is gone.
  - The removal record holds the path, branch and head, so `git worktree add <path> <branch or saved ref>` and then `tj recover <session id>` bring it back.
  - A worktree restored this way is a new one, so gate 9's quiet hour keeps it from a sweep in between. TJ doing this for you is a [later stage](#7-later-stages).

### 2.5 Removing a worktree

The runtime sweeps after a launch ends and at each look. Every gate must hold, and all are checked again right before Git runs. `tj worktrees` shows each worktree's verdict from the same evaluation, without fetching or writing.

| # | Gate | Kept when |
| --- | --- | --- |
| 1 | Location | It isn't `<checkout>/.worktrees/<name>` of the same repository |
| 2 | Registration | It isn't a linked worktree registered in this repository, its `.git` file and Git's `gitdir` entry don't name each other, or it is the primary checkout |
| 3 | Lock | `git worktree lock` holds it, as Claude Code does for its running subagents |
| 4 | Nested | A `.git` file or folder lies anywhere below its top, ignored folders included: Git would delete a nested repository with it |
| 5 | Sessions | A TJ launch is running in it, a session with unfinished work is or was in it, or a live `worktree_claims` claim names it |
| 6 | In use | Any process of yours has its working folder, executable or a command-line path inside it, or on Linux a file inside open or mapped. A process of yours whose folder and files can't be read, such as a non-dumpable `ssh-agent`, is judged by its command line, which `/proc` still gives. One of yours TJ can't read at all keeps it. |
| 7 | Changes | `git status --porcelain=v2 --untracked-files=all --ignore-submodules=none` shows anything, a `skip-worktree` or `assume-unchanged` file is present, or a merge, rebase, cherry-pick, revert or bisect is in progress |
| 8 | Ignored | It holds an ignored entry that isn't inside a folder marked with a [`CACHEDIR.TAG`](https://bford.info/cachedir/), such as a local `.env` ([L11](#3-decisions)) |
| 9 | Merged | A pull request of this repository from its branch merged into the default branch, whose fetched tip holds the merge commit, and its `HEAD` is that pull request's fetched head or an ancestor of it. A detached `HEAD` has no branch, so it is kept. Unless a session in it finished by that merge, an hour has passed since the latest of: TJ first seeing the merge, its Git folder being created, and the newest entry in its `HEAD` log. |
| 10 | Open pull request | An open pull request of the repository has its branch as head, or its `HEAD` as head commit, in a complete listing begun at most 5 minutes before the last check |
| 11 | Known and owned | Any fact above couldn't be read, or this store isn't the repository's removal owner ([seen first](#26-seen-first-and-rolled-back-safely)) |

- Given up: a process of yours that started inside the worktree, can't be read and has no path in its command line isn't seen by gate 6. Gate 7 and Git's own check still keep any file it wrote.

Then, holding `<git-common-dir>/tjentic-removal.lock`, one removal at a time per repository:

1. **Save** every commit only the worktree's `HEAD` log or branch log reaches, which no other ref and no merged head reaches, under `refs/tj/saved/`.
2. **Record what brings it back,** its path, branch and head, where [rolled back safely](#26-seen-first-and-rolled-back-safely) says.
3. **Check every gate again,** then mark it removing. That write refuses if a launch opened there since the check, and a launch refuses a worktree marked removing, so the two never meet.
4. **Run `git -c status.showUntrackedFiles=all worktree remove <path>`,** without `--force`, so Git checks once more, whatever the repository sets. Git refusing with the worktree intact clears the mark and keeps the worktree, with Git's message.
5. **Record it removed** only once the folder is gone and Git no longer lists it.

- **Marked removing and still there,** whether TJ was cut off or Git failed midway, a worktree is never evaluated from the gates again:
  - it is kept, and launches there are refused, until it is gone, then recorded removed, or intact, then ordinary again, so any later removal goes through every gate;
  - **intact** means gate 2's registration checks hold, and `git --git-dir=<common>/worktrees/<id> --work-tree=<path> status --porcelain=v2 --untracked-files=all` shows nothing. A missing `.git` file is never intact;
  - `tj worktrees` shows the Git commands that restore it or finish removing it;
  - the mark is kept with the rollback-safe record, so a store reset or a rollback still refuses launches there.

  Every gate held before the mark, so it held only tracked files at a saved head and caches.
- **Never by hand:** TJ deletes no file itself and never runs `git worktree prune`.

### 2.6 Seen first, and rolled back safely

These are Tommy's guarantees of 4 Dec 2026. The removal step designs their mechanics and is reviewed against them.

- **Nothing is removed until Tommy has seen what will be.** A store removes in a repository only once Tommy has seen its preview, the worktrees that would go and why, and confirmed it.
  - Confirming makes the store the repository's removal owner, recorded in its Git common folder. An agent can't give the confirmation.
  - A scratch or development store never becomes an owner on its own, and a reset store owns nothing until Tommy confirms again.
- **A bad build can be rolled back without losing a worktree.** What recreates each removed worktree, its path, branch, head and saved refs, and each removing mark, is kept where neither a store reset nor an older build deletes it ([L19](#3-decisions)). So this version doesn't depend on #151's open question of a forward-only store.

---

## 3. Decisions

The options behind L1 to L11 are in the [full design's decisions](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/decisions.md).

| # | Decision | Here | Status |
| --- | --- | --- | --- |
| L1 | How TJ learns the work is finished | Recorded or corroborated pull requests and nothing left, for the Merged outcome only | Decided by Tommy, 3 Dec 2026; the cut to Merged proposed for Tommy |
| L3 | Which worktrees TJ removes | Under `.worktrees/` only, through eleven gates, saving history-only commits | Proposed for Tommy |
| L5 | How a finished session ends | Between turns, a quiet minute, never in front of you; a turn begun after the finish holds it until you close the tab | Decided by Tommy, 2 Dec 2026 |
| L7 | Remote branches | GitHub's "Automatically delete head branches"; this version deletes no local branch either | Decided by Tommy, 2 Dec 2026; no local deletion proposed for Tommy |
| L10 | Sessions TJ doesn't hold | Unknown, and hold no worktree | Proposed for Tommy, as in the full design |
| L11 | Ignored files | Tagged caches go; anything else ignored keeps the worktree. Declared `disposable` patterns come later. | Decided by Tommy, 2 Dec 2026; deferring patterns proposed for Tommy |
| L17 | Build order | Straight after the switch, before `tj dashboard` and `tj status` | Decided by Tommy, 5 Dec 2026 |
| L18 | Turn boundaries before the drivers | From each client's own transcript | Proposed for Tommy |
| L19 | Where the rollback-safe record lives | Outside the store; the removal step chooses where | Proposed for Tommy |

<details>
<summary>L18: how does TJ know a turn ended before the drivers report turns?</summary>

| Option | Chosen | Rejected because |
| --- | --- | --- |
| Read the client's own transcript, through the `history` adapter, which already reads it for recovery: the last turn completed, nothing waiting, no background task, 60 seconds quiet | Yes | |
| Wait for the drivers, core steps 3 and 7 | | Nothing would end before then, against Tommy's order of 5 Dec 2026 |
| A client hook at the end of each turn | | TJ uses no hooks ([vision](../../VISION.md#6-what-tj-never-does)) |
| End after a period of quiet alone | | Ends a session waiting on a background test run or a permission prompt |

Given up: a client whose transcript can't prove all of it isn't ended by TJ until its driver reports turns.

</details>

<details>
<summary>L19: where does the record that recreates a removed worktree live?</summary>

| Option | Chosen | Rejected because |
| --- | --- | --- |
| Outside the store, where no store reset or older build deletes it; the removal step chooses where | Yes | |
| In `store.sqlite3` | | The switch's development rule resets the store on every schema change, and a rollback restores an older copy |
| In the store, once it migrates forward only | | Waits on #151's open question, and a rollback still restores an older copy |

Given up: two places to read a removal from, the store for what TJ is doing and the record for what brings a worktree back.

</details>

---

## 4. What could go wrong

| Risk | What is done |
| --- | --- |
| Removal destroys work | Eleven gates, checked twice, then Git's own check; history-only commits saved first; anything unknown keeps |
| A session ends mid-turn, during background work or while you read it | Ended only on a proven turn end with nothing in the background, a quiet minute, out of sight in Kitty; otherwise never by TJ |
| An unsent draft in a tab out of sight is lost | Accepted until the drivers draw the composer; TJ can't see your keys, and the conversation is kept |
| A wrong finish | Only a recorded or corroborated pull request counts. A finish lifts gate 5 and skips the quiet hour, so a wrong one can remove a worktree straight away, but only one that gates 6 to 10 prove clean, with no process inside, holding merged commits and with no open pull request. |
| TJ ends the wrong process | Only process groups its launch record holds, checked by start time |
| A scratch or development build removes in a real clone | It isn't the removal owner until Tommy confirms there |
| Installing a step resets the store | Under the [switch's development rule](../rust-only/design.md#28-the-store), each step's schema change resets `store.sqlite3`, keeping a copy: items, waits, transfers and earlier sessions are dropped, and earlier sessions become Unknown. The reset store owns no repository until Tommy confirms again, and removal records live outside it. |
| A rollback loses a worktree | Its records live outside the store, so restoring an older store copy loses none |
| GitHub unreachable, rate-limited or partly read | Nothing finishes and nothing is removed; `tj worktrees` shows the last look and its error |
| Re-runs and partial failure | Looks are idempotent; a worktree marked removing and still there is kept until it is gone or intact |
| Load | One request per repository per look, paused below a reserve |

---

## 5. Tests

Tiers as in the [core design](../core.md#6-build-order): unit beside the code, `tests/it` with real Git and SQLite and a fake `gh`, or by hand.

| # | Case | Passes when | Tier | Done when |
| --- | --- | --- | --- | --- |
| 1 | Finished without the agent | A stand-in agent that never mentions closing commits in `.worktrees/x`; its pull request merges; the session is recorded Merged, ended between turns and its worktree removed, with no agent turn after its last answer | Integration | D1, D2 |
| 2 | Every merge method | Squash, rebase and merge-commit merges each finish the work; a commit after the merge, a second open pull request or an unmerged second branch keeps it unfinished | Integration | D1 |
| 3 | Only into the default branch | A pull request merged into another branch keeps the session unfinished | Integration | D1 |
| 4 | Rewritten commits | An own commit amended, rebased away before the merge, or reset away no longer keeps the session unfinished | Integration | D1 |
| 5 | Rebased, then merged | A session rebases its branch, opens a pull request without `watch_pull_request`, and it merges: the rebase's commits are the branch's, the pull request links, and the session finishes | Integration | D1 |
| 6 | Last read at the end | A commit made just before the tab closes is the session's, and keeps it unfinished until merged | Integration | D1 |
| 7 | Merge from the forge | Merged by the agent, in the browser or by auto-merge, the same finish | Integration | D1 |
| 8 | Corroboration | A fork's pull request on the same branch name, a pull request stacked on the session's branch, and a colleague's branch checked out later are not the session's | Integration | D1 |
| 9 | Shared commits | A commit made while two sessions were in the worktree links no pull request and keeps both unfinished until merged | Integration | D1 |
| 10 | Nothing unread | With a page of open pull requests unread, or `gh` failing, nothing finishes | Integration | D1 |
| 11 | Not mid-turn | A transcript whose last turn is in progress, waits on a tool result, or changed under 60 seconds ago keeps the session; an unreadable transcript keeps it; TJ's own `tj watch` for the session, named in its launch record, doesn't | Unit, integration | D2 |
| 12 | Background work holds | A background test run the agent waits on, a background subagent and a monitor each hold the session after its turn ends; the background task running TJ's own `tj watch` doesn't, and a task merely named like it does | Unit, integration | D2 |
| 13 | A later turn holds | A turn that began after the outcome was recorded keeps the session until its tab closes; the turn running when it was recorded doesn't | Integration | D2 |
| 14 | Not in front | A stand-in Kitty whose window is the active tab of the focused window keeps the session; one whose window ID names no ancestor of the launcher, or no Kitty at all, keeps it | Integration, fake `kitten` | D2 |
| 15 | Checked again before the signal | You focus the tab, or a turn starts, while step 5's look runs: the session isn't ended, and the wait starts over | Integration, fake `kitten`, hook during the look | D2 |
| 16 | A resumed session isn't ended | A finish recorded for one launch is never acted on by a later launch of the session | Integration | D2 |
| 17 | Exit code | An ended session's `tj` exits with the client's code, or 128 plus the signal that ended it | Integration | D2 |
| 18 | A held handoff tab closes | A handoff tab under Kitty's hold closes after its session ends; a `tj` started from your own shell leaves the shell's window open; a failed close keeps the worktree with the reason | Integration, fake `kitten` | D2 |
| 19 | Each gate | One fixture per gate, each kept with its reason: outside `.worktrees/`, the primary checkout, locked, a nested repository inside `target/`, an unfinished session, a live claim, a process inside, an untracked file under `status.showUntrackedFiles=no`, an edited `skip-worktree` file, a rebase in progress, an ignored `.env`, a detached `HEAD`, a merge into another branch, a merge not in the fetched default branch, an open pull request from its branch or at its head, an unread page or `gh` failing | Integration | D3 |
| 20 | An unreadable process | A non-dumpable `ssh-agent` whose command line names a socket inside the worktree keeps it; one whose command line names nothing there doesn't | Integration, Linux | D3 |
| 21 | Quiet hour | A merged worktree no session finished by is kept for an hour from the latest of the merge's first sighting, its Git folder's creation and its newest `HEAD` log entry | Integration, clock passed in | D3 |
| 22 | Checked again | With `status.showUntrackedFiles=no` set in the repository, a file written between the decision and Git keeps the worktree; a launch opened between the check and the removing mark keeps it, and the launch runs | Integration, hook between the two | D3 |
| 23 | Marked removing, gone | A worktree marked removing whose folder is then gone is recorded removed at the next sweep | Integration | D3 |
| 24 | Marked removing, intact | A worktree marked removing, cut off before Git ran, is intact, so it is ordinary at once, and a later removal goes through every gate again | Integration | D3 |
| 25 | Marked removing, partly deleted | A worktree Git deleted part of stays kept with launches refused until restored or gone; with its `.git` file missing, or a file missing that `git status` against its own Git folder reports, it isn't intact | Integration | D3 |
| 26 | Saved commits and nested content | A commit amended or reset away, and one left on a detached `HEAD`, each get a `refs/tj/saved/` ref; a nested repository keeps its commits | Integration | D3, D5 |
| 27 | Truthful state | `tj worktrees` says removed only once the folder is gone and Git has forgotten it | Integration | D3 |
| 28 | Unowned clone | A scratch runtime in a clone no store owns removes nothing, and `tj worktrees` names gate 11 | Integration | D4 |
| 29 | Tommy confirms | After the preview is confirmed, the worktrees it listed go; a confirmation from a process an agent runs is refused | Integration, and by hand on this machine | D4 |
| 30 | Resumed by hand | After removal, `tj recover <session id>` refuses; after `git worktree add` from the removal record, a sweep before the resume keeps the worktree for its quiet hour, and `tj recover <session id>` reopens the session there | Integration, clock passed in | D5 |
| 31 | Rollback | After removals, reinstalling the previous build and restoring the store copy the newer build made before its reset leaves the records and refs to recreate every removed worktree, and a partly deleted worktree still refuses launches; records made since are lost, worktrees aren't | Integration, and rehearsed by hand on scratch folders | D5 |

---

## 6. Delivery and running it

Step A may start as soon as Tommy accepts this design, without waiting for the switch. Each step branches from `rust-only`, stacked on the open stage branches it needs, such as stage 2b ([#407](https://github.com/tjentic/tjentic/pull/407)) for process groups and stage 5a for session records and the launcher. Each merges into `main` after stage 10, the cutover, never into `rust-only`. Each is a pull request on lane L3 with its cases, docs and a clean `tj review`.

| Step | Builds | Cases | After | State |
| --- | --- | --- | --- | --- |
| A | Finished work: looks, own commits, rebases, corroboration, the Merged outcome and their tables; `tj worktrees` shows each session's work | 2 to 10 | Tommy's acceptance; stacked on the stages it needs | Not started |
| B | Removal: the gates, `tj worktrees`'s verdicts and preview, the owner's confirmation, saved refs, the rollback-safe record and removing mark, and the sweep | 19 to 31 | A | Not started |
| C | Ending: the transcript spike for both clients first, then the safe point, Kitty's front check, the launcher's ending and closing its own window | 1, 11 to 18 | A, B, stage 5a | Not started |

**Running it.**

- Builds use `CARGO_BUILD_JOBS=1` and run only the tests the change touches, because this machine is short of memory. CI runs the rest.
- `gh` signed in, Kitty with remote control reachable, as the switch's handoff already needs. Build and verify against scratch folders only, as `AGENTS.md` requires.
- Installing each step resets `store.sqlite3` under the [switch's development rule](../rust-only/design.md#28-the-store), keeping a copy named `store.sqlite3.<version>.<UTC time>.bak`.
  - Items, waits, transfers and earlier sessions are dropped, and earlier sessions become Unknown ([L10](#3-decisions)).
  - Close sessions first and register waits again after, as the switch's [running it](../rust-only/design.md#7-running-it) says.
- Before B installs, Tommy turns on "Automatically delete head branches" on his repositories ([L7](#3-decisions)).
- **Rollback:** reinstall the previous build with the switch's installer, and put back the store copy this build made before its reset, since an older build refuses a newer store. Records made since are lost. Removed worktrees aren't: their records, removing marks and saved refs are outside the store.

---

## 7. Later stages

Each is in the [full design at 9160b1a](https://github.com/tjentic/tjentic/tree/9160b1a/designs/session-lifecycle), and gets its own reviewed change.

| Later stage | Full design |
| --- | --- |
| Each launch's tab ending, and `tj recover` reopening by work, tab or ID (L2, L13) | [a session's tab](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/tabs-and-work.md#1-a-sessions-tab-and-its-work), [`tj recover`](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/recovery.md) |
| Recreating a removed worktree for its session, restoring a partly deleted one, and [#307](https://github.com/tjentic/tjentic/issues/307) (L6) | [removing a worktree](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/removal.md#4-removing) |
| `tj finish` and its checks, `--abandon`, [#333](https://github.com/tjentic/tjentic/issues/333), [#370](https://github.com/tjentic/tjentic/issues/370), [#371](https://github.com/tjentic/tjentic/issues/371) (L4, L15) | [`tj finish` with no argument](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/decisions.md#15-l15-tj-finish-with-no-argument) |
| TJ's `finish`, `pull_request` and `worktree` tools, and the drivers' turn events (L12, step 3b) | [ending a finished session](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/tabs-and-work.md#4-ending-a-finished-session) |
| Item closed, and Azure Boards transitions (L8, 2l) | [completing the tracker item](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/tabs-and-work.md#5-completing-the-tracker-item) |
| The judged finish (L14, 3c) | [a judged finish](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| Unused and recreated evidence, stacked pull requests and merges into other branches, the old sibling folders, `disposable` patterns, deleting local branches, and the runtime staying up for a quiet hour | [evidence that permits removal](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/removal.md#2-evidence-that-permits-removal) |
| Sessions outside `.worktrees/`, dating changes by snapshot, and retiring claims (L16) | [how TJ learns the work is finished](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/tabs-and-work.md#2-how-tj-learns-the-work-is-finished) |
| Front detection in tmux, opening tabs elsewhere, and restricting Kitty's remote control ([#413](https://github.com/tjentic/tjentic/issues/413)) | [open questions](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/design.md#8-open-questions) |

---

## 8. Open questions

- [ ] **Turn boundaries from the transcript** (owner: step C's builder). Which records in Claude's transcript and Codex's rollout prove a turn ended, with no tool call waiting and no background shell, subagent or monitor running except TJ's own `tj watch`?
  - Step C starts with this spike on the pinned clients.
  - A client without a proof isn't ended by TJ until its driver reports turns: Codex's in core step 3, Claude's in step 7.
- [ ] **A forward-only store** (owner: Tommy). Still open in the full design. This version doesn't depend on it ([rolled back safely](#26-seen-first-and-rolled-back-safely)).

---

## 9. Checklist answers

**`python:design-checklist`:** doesn't apply, because `rust-only` has no Python.

**`rust:design-checklist`**

- **Crates:** one package, `tj`. `sysinfo`, `serde_json`, `chrono`, and `gh` and `git` as commands, as today. Compared on crates.io on 5 Dec 2026:

  | Need | Crate | Version | Updated | Dependents | Chosen |
  | --- | --- | --- | --- | --- | --- |
  | Open and mapped files and command lines from `/proc`, Linux only | `procfs` | 0.18.0 | 30 Aug 2025 | 255 | Yes, over hand-parsing `fd`, `maps` and `cmdline` with the standard library, which would rewrite the escaping and errors `procfs` handles |
  | A cache folder's `CACHEDIR.TAG` | `cachedir` | 0.3.1 | 1 Dec 2023 | 5 | No: the check is the [specification's](https://bford.info/cachedir/) fixed 43-byte signature at the file's start, one read and one comparison, and the crate has had no release in two years and 5 dependents |

- **Modules:**
  - `domain::session::work`, new: a session's work, its pull requests and own commits, what is left and the Merged outcome. Use cases in `work/service.rs`: a look, and deciding a session's work.
  - `domain::cleanup`, new: the gates, a worktree's verdict and a removal's states. Use cases in `cleanup/service.rs`: evaluate, which reads only, and sweep.
  - Adapters: `github` gains the look's GraphQL request; `worktree` gains `HEAD` and branch logs, status, hidden flags, saved refs and removal; `processes` gains who is inside a folder.
  - `history` gains the turn's end; `terminal` gains whether a window is in front and closing the launcher's own window; `sqlite` gains the tables; `cli` gains `worktrees`.
  - No `shared` or `common` module.
- **Visibility:** as the [core design's modules](../core.md#22-modules-of-tj) say: `pub` only for what `main.rs`, `cli` and `tests/it` use.
- **Wiring:** `main` reads the clock, `KITTY_WINDOW_ID` and `KITTY_LISTEN_ON`, and builds the Git, GitHub, process, history and Kitty adapters, passing them in.
- **Names:** `work::State`, `work::Outcome`, `work::Pull`, `work::Link`, `work::Commit`, `work::Left`; `cleanup::Checkout`, `cleanup::Verdict`, `cleanup::Evidence`, `cleanup::Reason`, `cleanup::Removal`. No category words.
- **Values,** each built only by its adapter from what Git, GitHub or the transcript reports, so none has a parse:
  - `work::Link::{Recorded, Corroborated { commit }}`, and `work::Left` with `is_nothing()`.
  - `cleanup::Checkout`, what Git and the process table say about one worktree.
  - `cleanup::Evidence::Merged { pull, head }` and `cleanup::Verdict::{Remove(Evidence), Keep(Reason)}`.
  - `cleanup::Reason`, one variant per gate carrying what kept it, plus `Unknown(fact)` and `Removing`.
- **Entities:**
  - `Session`, kept, gains its `work::State`.
  - `cleanup::Removal` has a `TypedUuid<Removal>`, assigned before the store sees it, with getters for path, branch, head, state and saved refs.
  - Each is restored from its rows by a `pub(crate) restore`, as `Session::restore` is today. It checks the rows' invariants, and a state it doesn't know reads as kept.
- **Aggregates:** `Session` is the root of its work and pull requests. `Removal` is its own root and holds session handles, not sessions.
- **State:**
  - `work::State::{Unknown, Untracked, Unfinished, Finished { at, outcome, launch }}`, with `work::Outcome::Merged { pulls }`.
  - `Session::record_work` moves Untracked to Unfinished when work appears, and Unknown to Unfinished when a launch of this version runs the session ([L10](#3-decisions)).
  - `Session::finish` moves Unfinished to Finished, and `Session::reopen_work` moves it back. Each returns a result refusing any other move.
  - `cleanup::State::{Kept(Reason), Removing, Removed}`. `Removal::begin` refuses unless every gate held.
  - `Removal::finish` refuses unless the folder is gone and Git no longer lists it. `Removal::intact` clears `Removing` only when the worktree is intact.
- **Behaviour:** what is left is `Left`'s; a gate's verdict is `cleanup::service::evaluate`'s, a free function over a `Checkout` and the look's facts, because no one value owns all eleven.
- **Events:** the Merged outcome, which the session process of that launch takes once; a launch's end, which the runtime's last read and sweep react to. A removal raises none: nobody reacts.
- **Ports:**
  - `work::ports::Forge` (GitHub); `work::ports::Checkouts` and `cleanup::ports::Worktrees` (Git, reads and writes apart, so `evaluate` can't write).
  - `session::ports::Processes` (kept, extended), `session::ports::Turns` (the transcripts) and `session::ports::Front` (Kitty).
  - Each stands for an external boundary; none exists only to be mocked. The clock is passed in.
- **Wire and row types:** GraphQL and `kitten @ ls` JSON in their adapters, rows in `sqlite`; no domain type derives serde.
- **Storage:**
  - Diesel, as `diesel:persistence` says. New tables for session commits, branches, pull requests and outcomes, each repository's last look, when each merge was first seen, and each removal's state.
  - The baseline changes under the switch's development rule. The rollback-safe record and the removing mark are outside the store.
  - A look's writes and the removing mark are each one immediate transaction. Failures map to not found, conflict and unavailable.
- **Errors:**
  - `LookError { Gh, Rejected, Response, Fetch }`.
  - `SweepError { Busy, Store }`; a gate that can't read keeps the worktree as `Reason::Unknown` rather than failing.
  - `RemoveError { Launched, Git { message }, Record, Store }`, `Launched` when a launch opened there after the last check.
  - `EndError { Signal, Close, Store }`, `Close` when Kitty refused to close the launcher's window.
  - A lower error is the source of the variant naming what failed.
- **Panics:** none new.
- **Tests:** as in [the tests](#5-tests). Unit tests beside the rules; `tests/it` modules `work`, `cleanup` and `ending`, with real Git and SQLite, a fake `gh` and a fake `kitten`.
- **Toolchain:** unchanged. `procfs` only on Linux. No `unsafe`.

---

## 10. Status and change log

**Proposed, 5 Dec 2026.** Not verified: whether Claude's transcript and Codex's rollout prove a turn's end and the absence of background work; whether stage 6a's `terminal` adapter keeps Kitty's hold for a handoff's tab, which today's Python handoff uses and `rust-only` doesn't build yet. Code read: `rust-only` at `9579937`, 5 Dec 2026.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 1–4 Dec 2026 | The full design, through many review rounds, at [9160b1a](https://github.com/tjentic/tjentic/tree/9160b1a/designs/session-lifecycle) |
| 5 Dec 2026 | Cut to this first version, for Tommy's order of 5 Dec 2026: the Merged outcome, ending between turns and removal under `.worktrees/`, on the Rust-only `tj` |
| 5 Dec 2026 | After TJ's review: merges into the default branch only; rewritten commits stop counting; background work holds a session; a last read when a launch ends; one rule for a worktree marked removing; drafts and resuming after removal given up; rollback restores the store copy; `procfs` for `/proc` |
| 5 Dec 2026 | After TJ's second review: a handoff's held window closed by the launcher; TJ's own `tj watch` doesn't hold a session; every check again just before the signal; intact read from the worktree's own Git folder; rebased commits given to their branch; the quiet hour's start defined; a live claim keeps a worktree; the removing mark kept outside the store; steps stacked on `rust-only`'s stages |

</details>
