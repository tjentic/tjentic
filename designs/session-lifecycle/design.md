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

- **Finished means merged.** A session TJ launched in a worktree under `.worktrees/` is finished when its own pull requests have merged and nothing of its work is left. Its pull requests are those TJ recorded for it, or those three independent facts tie to it ([L1](#3-decisions)).
- **It ends between turns, out of sight.** Its session process ends the client only when the client's own transcript proves the turn ended, after a quiet minute, while its Kitty tab isn't in front of you and no turn began after the finish. The tab closes because TJ's program exited. Any doubt leaves the session open until you close it.
- **Its worktree goes only on proof.** The runtime removes a worktree under `.worktrees/` only when eleven gates hold, checked again just before Git runs: merged, clean, nothing ignored but caches, no process inside, no open pull request, no unfinished session, every fact known.
- **Tommy sees first, and a rollback loses nothing.** A repository's removals start only once Tommy has confirmed its preview. What a removed worktree needs to come back lives outside the store, so no reset or rollback loses it.

---

## 1. Boundary

| Inside | Outside, for [later stages](#7-later-stages) | Talks to |
| --- | --- | --- |
| Which pull requests are a session's, and the Merged outcome | Every other outcome: declared, abandoned, item closed, judged | GitHub, through your `gh` |
| Ending a finished session between turns | The `tj finish` command and TJ's `finish`, `pull_request` and `worktree` tools | Git |
| Removing worktrees under `.worktrees/` | Worktrees anywhere else, and deleting any branch | Each client's own transcript, through the `history` adapter |
| `tj worktrees`, which shows each worktree's verdict, and the preview Tommy confirms | `tj status`, which [#318](https://github.com/tjentic/tjentic/issues/318) builds after this | Kitty's remote control, through the `terminal` adapter |
| | Reopening and recreating, `tj recover`'s forms | The process table |

---

## 2. Plan

### 2.1 A session's work and its pull requests

- **In a worktree.** A session is in a worktree while a launch of it that began there is running. TJ identifies a worktree by its Git folder, `.git/worktrees/<id>`, and that folder's creation time, so one made again at the same path is a new worktree. A session that works there through absolute paths from another folder isn't in it.
- **Own and shared commits.** A commit is a session's own when the worktree's `HEAD` log moved to it, in the same second as its committer time, while that session was the only one in the worktree. Made while several were there, it is shared: it links no pull request and keeps each of them unfinished until merged.
- **Its work.** A session has work when it has a linked item, an own or shared commit, or a pull request. With none it is untracked, and holds no worktree. A session the store doesn't hold, such as one from before this version, is unknown and holds none either ([L10](#3-decisions)).
- **Its pull requests**, most deterministic first ([L1](#3-decisions)):
  1. **Recorded:** registered for the session with `watch_pull_request`.
  2. **Corroborated:** all three facts hold. Its head repository is this one, by GitHub's ID. Its head branch is one the worktree had checked out while the session was in it. Its commit list, `PullRequest.commits`, holds one of the session's own commits recorded on that branch.

  Why three facts: each rules out a different mistake, a fork's branch of the same name, another session's pull request stacked on this branch, and a colleague's branch checked out here later.

### 2.2 Finished

The work is **Merged** when at least one pull request is the session's, every one is merged or closed, at least one merged, and **nothing is left**:

| Left | Why it keeps the session unfinished |
| --- | --- |
| An open pull request of the session's | Work under review ends by its merge |
| An own or shared commit that isn't merged: in the fetched head of a merged pull request of this repository, an ancestor of one, or in the freshly fetched default branch | Squash and rebase merges rewrite commits, so only the head GitHub merged still holds them |
| A change, or a `HEAD` that isn't merged, in a worktree under `.worktrees/` the session was in, while that worktree exists | Uncommitted work is work, whoever made it |
| A fact TJ needs and can't read, such as an unread page or a worktree moved with `git worktree move` | Unknown is never finished |

- A look that finds something left again, before the worktree is removed, makes the work unfinished again.
- Given up: a change by a later session in the same worktree keeps the first unfinished too, because this version doesn't date changes.

### 2.3 Looking

- **Who looks:** the runtime, for each repository with a reason: a running or unfinished session in its `.worktrees/`, a finished session's worktree not yet removed, or, in a repository it owns ([§2.6](#26-seen-first-and-rolled-back-safely)), any worktree under `.worktrees/`.
- **When:** at the runtime's existing poll cadence, when it starts, and before it exits idle.
- **What:** first it reads each worktree's branch, head and new `HEAD` log entries, and records own commits and branches. Then it sends one GraphQL request through `gh` per repository, and fetches the default branch and `refs/pull/<n>/head` of each merged candidate. The request asks for: the repository's open pull requests, each watched branch's pull requests, the recorded ones, each candidate's commit list, and which pull requests carry each commit not yet known merged.
- **Bounded, and nothing unread counts as none.** Each kind is paged with a limit, and what doesn't fit waits for the next look. A page not read or a request that failed makes those pull requests unknown, so a branch reused for a new open pull request is never read as merged. Looks pause while `rateLimit.remaining` is below 1,000 points, kept for your own `gh`.

### 2.4 Ending a finished session

Built on the launcher the switch gives `tj claude` and `tj codex` ([L5](#3-decisions)).

| # | Step | Why |
| --- | --- | --- |
| 1 | The runtime records the outcome for the launch running then. Only that launch's session process acts on it. A later launch, such as one resumed to read the session, never does. | A finish ends the run that did the work, never a later one |
| 2 | The session process waits for a safe point: the client's own transcript shows its last turn completed, with no tool call waiting for its result, a subagent's or a permission prompt's included, and nothing written for 60 seconds. A transcript TJ can't read, or can't prove a turn ended in, means no safe point. | Never end a client mid-turn. A final report reaches you first. |
| 3 | A turn that began after the outcome was recorded holds the session until you close the tab | A turn means someone still wants the session |
| 4 | It waits while the session is in front of you: its Kitty tab active in the focused window. TJ trusts `KITTY_WINDOW_ID` only when `kitten @ ls` shows that window's process as an ancestor of the launcher. Outside Kitty, or when TJ can't tell, it never ends the session. | You may be reading or typing in it |
| 5 | Just before ending, it needs a look begun after the last turn ended, and doesn't end a session no longer finished | The work may have changed in the last turn |
| 6 | It ends the client's process groups as step 2g does (`SIGTERM`, 5 seconds, `SIGKILL`, then escaped descendants), records the launch ended `finished`, and exits with status 0 | Identity comes from TJ's own launch record, never from the agent or a pattern |
| 7 | The tab closes because its program exited. TJ never searches for a tab or closes one. A `tj` you started from your own shell leaves you at that shell. | Finding a tab by its title failed in TJ Agents: clients rewrite titles |
| 8 | The runtime sees the launch end and its groups gone, then sweeps that worktree | Removal starts only once the session has let go |

### 2.5 Removing a worktree

The runtime sweeps after a launch ends and at each look. Every gate must hold, and all are checked again right before Git runs. `tj worktrees` shows each worktree's verdict from the same evaluation, without fetching or writing.

| # | Gate | Kept when |
| --- | --- | --- |
| 1 | Location | It isn't `<checkout>/.worktrees/<name>` of the same repository |
| 2 | Registration | It isn't a linked worktree registered in this repository, its `.git` file and Git's `gitdir` entry don't name each other, or it is the primary checkout |
| 3 | Lock | `git worktree lock` holds it, as Claude Code does for its running subagents |
| 4 | Nested | A `.git` file or folder lies anywhere below its top, ignored folders included: Git would delete a nested repository with it |
| 5 | Sessions | A TJ launch is running in it, or a session with unfinished work is or was in it |
| 6 | In use | Any process of yours has its working folder, executable or a command-line path inside it, or on Linux a file inside open or mapped. One of yours TJ can't read keeps it. |
| 7 | Changes | `git status --porcelain=v2 --untracked-files=all --ignore-submodules=none` shows anything, a `skip-worktree` or `assume-unchanged` file is present, or a merge, rebase, cherry-pick, revert or bisect is in progress |
| 8 | Ignored | It holds an ignored entry that isn't inside a folder marked with a [`CACHEDIR.TAG`](https://bford.info/cachedir/), such as a local `.env` ([L11](#3-decisions)) |
| 9 | Merged | A pull request of this repository from its branch merged, the merge commit is in the base just fetched, and its `HEAD` is that pull request's fetched head or an ancestor of it. A detached `HEAD` has no branch, so it is kept. Unless a session in it finished by that merge, TJ also first saw the merge an hour ago and nothing in it changed since. |
| 10 | Open pull request | An open pull request of the repository has its branch as head, or its `HEAD` as head commit, in a complete listing begun at most 5 minutes before the last check |
| 11 | Known and owned | Any fact above couldn't be read, or this store isn't the repository's removal owner ([§2.6](#26-seen-first-and-rolled-back-safely)) |

Then, holding `<git-common-dir>/tjentic-removal.lock`, one removal at a time per repository:

1. **Save** every commit only the worktree's `HEAD` log or branch log reaches, which no other ref and no merged head reaches, under `refs/tj/saved/`.
2. **Record what brings it back,** its path, branch and head, where [§2.6](#26-seen-first-and-rolled-back-safely) says.
3. **Check every gate again,** then mark it removing. That write refuses if a launch opened there since the check, and a launch refuses a worktree being removed, so the two never meet.
4. **Run `git worktree remove <path>`,** without `--force`, so Git checks once more. Git refusing keeps the worktree, with Git's message.
5. **Record it removed** only once the folder is gone and Git no longer lists it.

- **Cut off** at any point, the removal is settled at the next start: removed if gone, evaluated again from the gates if intact.
- **Partly deleted,** when Git fails midway, it is kept, reported once and never retried, and launches there are refused until a person restores or removes it. Every gate held, so it held nothing but tracked files at a saved head and caches.
- **Never by hand:** TJ deletes no file itself and never runs `git worktree prune`.

### 2.6 Seen first, and rolled back safely

These are Tommy's guarantees of 4 Dec 2026. The removal step designs their mechanics and is reviewed against them.

- **Nothing is removed until Tommy has seen what will be.** A store removes in a repository only once Tommy has seen that repository's preview, the worktrees that would go and why, and confirmed it. Confirming makes the store the repository's removal owner, recorded in its Git common folder. An agent can't give the confirmation, and a scratch or development store never becomes an owner on its own. A store reset makes a new store, which owns nothing until Tommy confirms again.
- **A bad build can be rolled back without losing a worktree.** What recreates each removed worktree, its path, branch, head and saved refs, is kept where neither a store reset nor an older build deletes it. So this version doesn't depend on #151's open question of a forward-only store.

---

## 3. Decisions

The options behind each numbered decision are in the [full design's decisions](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/decisions.md).

| # | Decision | Here | Status |
| --- | --- | --- | --- |
| L1 | How TJ learns the work is finished | Recorded or corroborated pull requests and nothing left, for the Merged outcome only | Tommy, 3 Dec 2026; scope cut by this page |
| L3 | Which worktrees TJ removes | Under `.worktrees/` only, through eleven gates, saving history-only commits | This page, cut from the full design |
| L5 | How a finished session ends | Between turns, a quiet minute, never in front of you; a turn begun after the finish holds it until you close the tab | Tommy, 2 Dec 2026; the turn read from the transcript is this page's |
| L7 | Remote branches | GitHub's "Automatically delete head branches"; this version deletes no local branch either | Tommy, 2 Dec 2026 |
| L10 | Sessions recorded before this version | Unknown, and hold no worktree | This design |
| L11 | Ignored files | Tagged caches go; anything else ignored keeps the worktree. Declared `disposable` patterns come later. | Tommy, 2 Dec 2026; patterns deferred by this page |
| L17 | Build order | Straight after the switch, before `tj dashboard` and `tj status` | Tommy, 5 Dec 2026 |
| L18 | Turn boundaries before the drivers | From each client's own transcript, read by the `history` adapter; no proof, no ending | This page |
| L19 | Where a rollback-safe record lives | Outside the store; the removal step chooses where | This page, under Tommy's guarantee |

---

## 4. What could go wrong

| Risk | What is done |
| --- | --- |
| Removal destroys work | Eleven gates, checked twice, then Git's own check; history-only commits saved first; anything unknown keeps |
| A session ends mid-turn or while you read it | Ended only on a proven turn end, a quiet minute, out of sight in Kitty; otherwise never by TJ |
| Someone else's merge finishes a session | Only a recorded or corroborated pull request counts. A wrong finish only ends a session early; removal never relies on it. |
| TJ ends the wrong process | Only process groups its launch record holds, checked by start time |
| A scratch or development build removes in a real clone | It isn't the removal owner until Tommy confirms there |
| A rollback or store reset loses a worktree | Its records live outside the store, and a reset store owns nothing |
| GitHub unreachable, rate-limited or partly read | Nothing finishes and nothing is removed; `tj worktrees` shows the last look and its error |
| Re-runs and partial failure | Looks are idempotent; a cut-off removal is settled at the next start; a partly deleted worktree is kept and reported once |
| Load | One request per repository per look, paused below a reserve |

---

## 5. Tests

Tiers as in the [core design](../core.md#6-build-order): unit beside the code, `tests/it` with real Git and SQLite and a fake `gh`, or by hand.

| Case | Passes when | Tier | Done when |
| --- | --- | --- | --- |
| Finished without the agent | A stand-in agent that never mentions closing commits in `.worktrees/x`; its pull request merges; the session is recorded Merged, ended between turns and its worktree removed, with no agent turn after its last answer | Integration | D1, D2 |
| Every merge method | Squash, rebase and merge-commit merges each finish the work; a commit after the merge, a second open pull request or an unmerged second branch keeps it unfinished | Integration | D1 |
| Merge from the forge | Merged by the agent, in the browser or by auto-merge, the same finish | Integration | D1 |
| Corroboration | A fork's pull request on the same branch name, a pull request stacked on the session's branch, and a colleague's branch checked out later are not the session's | Integration | D1 |
| Shared commits | A commit made while two sessions were in the worktree links no pull request and keeps both unfinished until merged | Integration | D1 |
| Nothing unread | With a page of open pull requests unread, or `gh` failing, nothing finishes and gate 10 keeps | Integration | D1, D3 |
| Not mid-turn | A transcript whose last turn is in progress, waits on a tool result, or changed under 60 seconds ago keeps the session; an unreadable transcript keeps it | Unit, integration | D2 |
| A later turn holds | A turn that began after the outcome was recorded keeps the session until its tab closes; the turn running when it was recorded doesn't | Integration | D2 |
| Not in front | A stand-in Kitty whose window is the active tab of the focused window keeps the session; one whose window ID names no ancestor of the launcher, or no Kitty at all, keeps it | Integration, fake `kitten` | D2 |
| A resumed session isn't ended | A finish recorded for one launch is never acted on by a later launch of the session | Integration | D2 |
| Each gate | One fixture per gate, each kept with its reason: outside `.worktrees/`, the primary checkout, locked, a nested repository inside `target/`, an unfinished session, a process inside, an untracked file under `status.showUntrackedFiles=no`, an edited `skip-worktree` file, a rebase in progress, an ignored `.env`, a detached `HEAD`, a merge not in the fetched base, an open pull request from its branch or at its head | Integration | D3 |
| Quiet hour | A merged worktree no session finished by is kept for an hour after TJ first saw the merge, and while it changes | Integration, clock passed in | D3 |
| Checked again | A file written between the decision and Git keeps the worktree; a launch opened between the check and the removing mark keeps it, and the launch runs | Integration, hook between the two | D3 |
| Nested content and saved commits survive | A nested repository keeps its commits; a commit left on a detached `HEAD` gets a `refs/tj/saved/` ref | Integration | D3, D5 |
| Truthful state | `tj worktrees` says removed only once the folder is gone and Git has forgotten it; a cut-off removal is settled at the next start | Integration | D3 |
| Unowned clone | A scratch runtime in a clone no store owns removes nothing, and `tj worktrees` names gate 11 | Integration | D4 |
| Tommy confirms | After the preview is confirmed, the worktrees it listed go; a confirmation from a process an agent runs is refused | Integration, and by hand on this machine | D4 |
| Rollback | After removals, a store reset and an older build each leave the records and refs to recreate every removed worktree, and `git worktree add` from them restores it | Integration, and rehearsed by hand on scratch folders | D5 |

---

## 6. Delivery and running it

Each step is a pull request on lane L3, built after the switch, with its cases, docs and a clean `tj review`.

| Step | Builds | After |
| --- | --- | --- |
| A | Finished work: looks, own commits, corroboration, the Merged outcome and their tables; `tj worktrees` shows each session's work | The switch |
| B | Removal: the gates, `tj worktrees`'s verdicts and preview, the owner's confirmation, saved refs, the rollback-safe record and the sweep | A |
| C | Ending: the transcript spike for both clients first, then the safe point, Kitty's front check and the launcher's ending | A |

**Running it.** `gh` signed in, Kitty with remote control reachable, as the switch's handoff already needs. Build and verify against scratch folders only, as `AGENTS.md` requires. Before B installs, Tommy turns on "Automatically delete head branches" on his repositories ([L7](#3-decisions)). Rollback: reinstall the previous build with the switch's installer; removed worktrees come back from their records.

---

## 7. Later stages

Each is in the [full design at 9160b1a](https://github.com/tjentic/tjentic/tree/9160b1a/designs/session-lifecycle), and gets its own reviewed change.

| Later stage | Full design |
| --- | --- |
| Each launch's tab ending, and `tj recover` reopening by work, tab or ID (L2, L13) | [tabs-and-work §1](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/tabs-and-work.md#1-a-sessions-tab-and-its-work), [recovery](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/recovery.md) |
| Recreating a removed worktree for its session, restoring a partly deleted one, and [#307](https://github.com/tjentic/tjentic/issues/307) (L6) | [removal §4](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/removal.md#4-removing) |
| `tj finish` and its checks, `--abandon`, [#333](https://github.com/tjentic/tjentic/issues/333), [#370](https://github.com/tjentic/tjentic/issues/370), [#371](https://github.com/tjentic/tjentic/issues/371) (L4, L15) | [decisions L15](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/decisions.md#15-l15-tj-finish-with-no-argument) |
| TJ's `finish`, `pull_request` and `worktree` tools, and the drivers' turn events (L12, step 3b) | [tabs-and-work §4](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/tabs-and-work.md#4-ending-a-finished-session) |
| Item closed, and Azure Boards transitions (L8, 2l) | [tabs-and-work §5](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/tabs-and-work.md#5-completing-the-tracker-item) |
| The judged finish (L14, 3c) | [decisions L14](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/decisions.md#14-l14-a-judged-finish-when-no-fact-decides) |
| Unused and recreated evidence, stacked pull requests whose base was deleted, the old sibling folders, `disposable` patterns, deleting local branches, and the runtime staying up for a quiet hour | [removal §2, §3](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/removal.md#2-evidence-that-permits-removal) |
| Sessions outside `.worktrees/`, dating changes by snapshot, and retiring claims (L16) | [tabs-and-work §2](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/tabs-and-work.md#2-how-tj-learns-the-work-is-finished) |
| Front detection in tmux, opening tabs elsewhere, and restricting Kitty's remote control ([#413](https://github.com/tjentic/tjentic/issues/413)) | [design §8](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/design.md#8-open-questions) |

---

## 8. Open questions

- [ ] **Turn boundaries from the transcript** (owner: step C's builder). Which record in Claude's transcript and Codex's rollout proves a turn ended with no tool call waiting? Step C starts with this spike on the pinned clients. A client without a proof isn't ended by TJ until its driver reports turns: Codex's in core step 3, Claude's in step 7.
- [ ] **A forward-only store** (owner: Tommy). Still open in the full design. This version doesn't depend on it ([§2.6](#26-seen-first-and-rolled-back-safely)).

---

## 9. Checklist answers

**`rust:design-checklist`**

- **Crates:** one package, `tj`. No new dependency: `sysinfo`, `serde_json`, `chrono` and `gh` and `git` as commands, as today; Linux's open files are read from `/proc` with the standard library.
- **Modules:**
  - `domain::session::work`, new: a session's work, its pull requests and own commits, what is left and the Merged outcome. Use cases in `work/service.rs`: a look, and deciding a session's work.
  - `domain::cleanup`, new: the gates, a worktree's verdict and a removal's states. Use cases in `cleanup/service.rs`: evaluate, which reads only, and sweep.
  - `github` gains the look's GraphQL request; `worktree` gains `HEAD` logs, status, hidden flags, saved refs and removal; `processes` gains who is inside a folder; `history` gains the turn's end; `terminal` gains whether a window is in front; `sqlite` gains the tables; `cli` gains `worktrees`.
  - No `shared` or `common` module.
- **Visibility:** as the [core design](../core.md#22-modules-of-tj) says: `pub` only for what `main.rs`, `cli` and `tests/it` use.
- **Wiring:** `main` reads the clock, `KITTY_WINDOW_ID` and `KITTY_LISTEN_ON`, and builds the Git, GitHub, process, history and Kitty adapters, passing them in.
- **Names:** `work::State`, `work::Outcome`, `work::Pull`, `work::Link`, `work::Commit`, `work::Left`; `cleanup::Checkout`, `cleanup::Verdict`, `cleanup::Evidence`, `cleanup::Reason`, `cleanup::Removal`. No category words.
- **Values:** `work::Link::{Recorded, Corroborated { commit }}`; `work::Left` with `is_nothing()`; `cleanup::Checkout`, built only by the `worktree` adapter from what Git reports; `cleanup::Evidence::Merged { pull, head }`; `cleanup::Verdict::{Remove(Evidence), Keep(Reason)}`; `cleanup::Reason`, one variant per gate, carrying what kept it, plus `Unknown(fact)`. Each built only by its adapter, so none has a parse.
- **Entities:** `Session`, kept, gains its `work::State`. `cleanup::Removal` has a `TypedUuid<Removal>`, assigned before the store sees it, with getters for path, branch, head, state and saved refs.
- **Aggregates:** `Session` is the root of its work and pull requests. `Removal` is its own root and holds session handles, not sessions.
- **State:** `work::State::{Unknown, Untracked, Unfinished, Finished { at, outcome, launch }}`, changed only by `Session::finish` and `Session::reopen_work`, each returning a result. `work::Outcome::Merged { pulls }`. `cleanup::State::{Kept(Reason), Removing, Removed, Failed { git }}`; `Removal::begin` refuses unless every gate held, and `finish` unless the folder is gone.
- **Behaviour:** what is left is `Left`'s; a gate's verdict is `cleanup::service::evaluate`'s, a free function over a `Checkout` and the look's facts, because no one value owns all eleven.
- **Events:** the Merged outcome, which the session process of that launch takes once; a launch's end, which the runtime's sweep reacts to. A removal raises none: nobody reacts.
- **Ports:** `work::ports::Forge` (GitHub), `work::ports::Checkouts` and `cleanup::ports::Worktrees` (Git, reads and writes apart, so `evaluate` can't write), `session::ports::Processes` (kept, extended), `session::ports::Turns` (the transcripts) and `session::ports::Front` (Kitty). Each stands for an external boundary; none exists only to be mocked. The clock is passed in.
- **Wire and row types:** GraphQL and `kitten @ ls` JSON in their adapters, rows in `sqlite`; no domain type derives serde.
- **Storage:** Diesel, as `diesel:persistence` says. New tables for session commits, branches, pull requests and outcomes, each repository's last look, and when each merge was first seen. The baseline changes under the switch's development rule; the rollback-safe record is outside the store. A look's writes and the removing mark are each one immediate transaction. Failures map to not found, conflict and unavailable.
- **Errors:** `LookError { Gh, Rejected, Response, Fetch }`; `SweepError { Busy, Store }`, where a gate that can't read keeps the worktree as `Reason::Unknown` rather than failing; `RemoveError { Launched, Git { message }, Record, Store }`, `Launched` when a launch opened there after the last check; `EndError { Signal, Store }`. A lower error is the source of the variant naming what failed.
- **Panics:** none new.
- **Tests:** as in [§5](#5-tests). Unit tests beside the rules; `tests/it` modules `work`, `cleanup` and `ending`, with real Git and SQLite, a fake `gh` and a fake `kitten`.
- **Toolchain:** unchanged. No `unsafe`.

---

## 10. Status and change log

**Proposed, 5 Dec 2026.**

| Date | Change |
| --- | --- |
| 1–4 Dec 2026 | The full design, through many review rounds, at [9160b1a](https://github.com/tjentic/tjentic/tree/9160b1a/designs/session-lifecycle) |
| 5 Dec 2026 | Cut to this first version, for Tommy's order of 5 Dec 2026: the Merged outcome, ending between turns and removal under `.worktrees/`, on the Rust-only `tj` |

Not verified: whether Claude's transcript and Codex's rollout prove a turn's end. Code read: `rust-only` at `9579937`, 5 Dec 2026.
