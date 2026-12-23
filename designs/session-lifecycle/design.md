# Design: a merged session ends itself and its worktree goes

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026 |
| Requirements | [requirements.md](requirements.md) |
| Work item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Level | Full, as the [requirements](requirements.md#7-blast-radius-and-level) say |

### In 30 seconds

- **Finished means merged.** A session is finished when its own pull requests have merged into the default branch and nothing of its work is left.
- **It ends between turns, out of sight.** TJ ends it only when the client's transcript proves the turn ended, after a quiet minute, with its tab not showing.
- **Its worktree goes only on proof.** Eleven checks must hold. Anything unknown keeps it.
- **Tommy sees first, and a rollback loses nothing.** Removal starts in a repository only once Tommy confirms its preview, and what brings a worktree back is kept outside TJ's store.

---

## 1. How a finished session ends

**Terms.** A *worktree* here is a folder under the repository's `.worktrees/`. A *launch* is one run of `tj claude` or `tj codex` in a tab. A *look* is the runtime reading GitHub and Git for one repository.

```mermaid
sequenceDiagram
    participant GH as GitHub
    participant RT as TJ runtime
    participant SP as Session process (tj claude or tj codex)
    participant CL as Client (Claude Code or Codex)
    participant G as Git
    GH-->>RT: the session's pull request merged
    RT->>G: reads the worktree: anything left?
    SP->>RT: asks each minute: is my launch finished?
    RT-->>SP: finished, merged at this time
    SP->>CL: reads its transcripts until the turn has ended
    SP->>RT: asks again, then checks turn and tab once more
    SP->>CL: ends its process groups
    SP-->>SP: closes its tab, records the launch ended, exits
    RT->>G: marks the worktree, runs the checks again, git worktree remove
```

A worked example:

1. **You open `tj claude` in `.worktrees/700-fix`,** which you or another session made.
   - The agent commits on `fix/700`, opens a pull request and answers its last turn.
2. **The pull request merges,** by the agent, in the browser or by auto-merge.
   - The runtime's next look sees it merged into `main`, and nothing else of the session's is open or unmerged.
3. **The session ends.** You are working in another tab.
   - Its transcript shows the last turn complete and nothing written for 60 seconds, so TJ ends the client and its tab closes.
4. **The worktree goes.** Every check holds, so TJ runs `git worktree remove .worktrees/700-fix`.

What you see before the first removal in a repository, and after it:

```text
$ tj worktrees
.worktrees/700-fix   remove   pull request #700 merged; session ended
.worktrees/701-docs  keep     2 files changed
.worktrees/old-spike keep     ignored file .env
Confirm removals in tjentic/tjentic from now on? [y/N]
```

### 1.1 Boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| Which pull requests are a session's, and when its work is finished | A `tj finish` command, finishing on a closed item, and finishing by judgement | GitHub, through your `gh` |
| Ending a finished launch between turns, and closing its tab | Sessions launched outside `.worktrees/`, which TJ never ends | Each client's transcripts, through TJ's `history` adapter |
| Removing worktrees under `.worktrees/`, `tj worktrees` and its preview | Worktrees anywhere else, and deleting any branch | Kitty's remote control, Git, and the process table |

---

## 2. Decisions

| # | Question | Chosen | Not chosen, and why | Status |
| --- | --- | --- | --- | --- |
| L1 | How TJ learns the work is finished | Recorded or corroborated pull requests merged, and nothing left | Recorded only: most sessions never register one. The agent's word: TJ Agents relied on it and got it wrong. | How pull requests link: decided by Tommy, 3 Dec 2026. Finishing only on a merge, not on a closed item: undecided, Tommy |
| L2 | Which worktrees TJ removes | Under `.worktrees/` only, through eleven checks, saving unreachable commits | Any worktree: one elsewhere may be yours. Fewer checks: each stops a way to lose work. | Undecided: Tommy |
| L3 | How a finished session ends | Between turns, after a quiet minute, never while showing | At the merge: it would cut off the final report | Decided by Tommy, 2 Dec 2026 |
| L4 | Branches | GitHub deletes merged remote branches; TJ deletes none | TJ deleting local ones: a kept branch costs nothing and helps bring a worktree back | Remote: decided by Tommy, 2 Dec 2026. Local: undecided, Tommy |
| L5 | Sessions the store doesn't hold, and sessions with nothing left | Hold no worktree once their launches end | Holding every worktree they were in: after a reset, or a review handoff, nothing would ever go. The other checks still protect the files. | Undecided: Tommy |
| L6 | Ignored files | Tagged caches go; anything else ignored keeps the worktree | Removing everything ignored: a local `.env` would be lost | Decided by Tommy, 2 Dec 2026 |
| L7 | How TJ knows a turn ended | The client's own transcripts | Waiting for TJ's drivers: nothing would end until they're built. A hook: TJ uses none. Quiet time alone: ends a session waiting on a test run. | Undecided: Tommy |
| L8 | Where the removal record lives | The repository's Git folder | TJ's store: a new build resets it and a rollback restores an older copy | Undecided: Tommy |
| L9 | How TJ tells Tommy's confirmation from an agent's | Only on a terminal you type in, with no TJ launch or client among its parent processes | Environment markers: an agent's shell can unset them. A guard against an agent's mistake, not against one set on getting around it. | Undecided: Tommy |

---

## 3. Finished work

### 3.1 Which pull requests are the session's

A session is *in* a worktree while a launch of it that started there runs. A commit is its *own* when the worktree's `HEAD` log shows it made there, by a commit, amend, merge, cherry-pick or rebase, while that session was in it. A checkout, pull or reset makes no commit own.

| Kind | Rule | Why |
| --- | --- | --- |
| Recorded | Registered for the session with TJ's `watch_pull_request` tool | The session said so through TJ |
| Corroborated | Its head is this repository, its head branch was checked out while the session was in the worktree, and it holds one of the session's own commits | Each fact rules out one mistake: a fork's branch of the same name, a pull request stacked on this branch, a colleague's branch checked out to read |

- Commits a rebase makes belong to the branch being rebased, read from its `rebase (finish)` reflog entry.
- A commit made while several sessions were in the worktree is own for each of them, so its pull request links to all.

### 3.2 When the work is finished

The work is finished when at least one of the session's pull requests merged into the default branch, every other one is merged or closed, and nothing is left:

| Left | Why it keeps the session unfinished |
| --- | --- |
| An open pull request of the session's | Work under review ends by its merge |
| An own commit a branch or `HEAD` still reaches that neither a merged pull request's head nor the fetched default branch holds | Squash and rebase merges rewrite commits, so only the merged head proves them merged |
| A change, or an unmerged `HEAD`, in the worktree | Uncommitted work is work, whoever made it |
| A fact TJ couldn't read | Unknown is never finished |

- A pull request merged into another branch doesn't count.
- *Merged at* is the time GitHub gives for the last merge, not when TJ saw it.

### 3.3 Looking

- The runtime looks at each repository that has a running launch under `.worktrees/` or a worktree waiting to go, at its existing poll cadence and when it starts.
- One GraphQL request through your `gh` reads the pull requests; TJ then fetches the default branch and each merged pull request's head.
- Each kind of listing is paged with a limit. A page not read makes those pull requests unknown, never absent.
- Looks pause while fewer than 1,000 GitHub API points remain, kept for your own `gh`.

---

## 4. Ending and removing

### 4.1 Ending a finished launch

The session process that runs `tj claude` or `tj codex` ends its own client ([L3](#2-decisions)):

| # | Step | Why |
| --- | --- | --- |
| 1 | Each minute it asks the runtime whether its launch is finished, connecting again, as it does at start, when the runtime has been replaced | The runtime can't reach a session; a session always reaches the runtime |
| 2 | Wait for a safe point in every conversation the launch has had, including after Claude's `/clear` or Codex's `/new`: the last turn complete, nothing waiting, no background task but TJ's own `tj watch`, nothing written for 60 seconds ([L7](#2-decisions)). A conversation TJ can't name, such as a new Codex thread before it is bound, means no safe point. | Never end a client mid-turn. The final report reaches you first. |
| 3 | A turn begun after *merged at* holds the launch until you close the tab | Someone still wants it |
| 4 | Wait while its tab is the active tab of any Kitty window, focused or not. Outside Kitty, or when TJ can't tell, never end it. | Kitty can't say whether a window is in view on another screen |
| 5 | Ask once more, then check steps 2 to 4 again just before ending; if one fails, start over at step 2 | The work, the turn or the tab may have changed |
| 6 | End the client's process groups as TJ [ends any session](../../docs/architecture/README.md#process-groups) | Only groups in TJ's own launch record are touched |
| 7 | Close its tab: a handoff tab, which Kitty holds open, with `kitten @ close-window` on its own verified window. Then record the launch ended and exit with the client's code. If closing fails, the launch stays recorded as closing, which keeps the worktree, and `tj worktrees` says why. | Finding a tab by title failed in TJ Agents: clients rewrite titles |

- **Given up: an unsent draft** in a hidden tab is lost, until TJ's drivers draw the composer. The conversation is kept.
- **Given up: a session in a shared worktree** is ended when a pull request it shares merges, even if it had more to do. It ends only out of sight and between turns, and `tj recover` reopens it.
- **Given up: launches older than this build** connect with an older protocol and are never ended by TJ.

### 4.2 Removing a worktree

The runtime sweeps after a launch ends and at each look. A worktree goes only when every check holds:

| # | Check | Kept when |
| --- | --- | --- |
| 1 | Location | It isn't `<checkout>/.worktrees/<name>` of the same repository |
| 2 | Registration | Git doesn't list it as a linked worktree of this repository, or it is the main checkout |
| 3 | Lock | `git worktree lock` holds it, as Claude Code does for running subagents |
| 4 | Nested | A Git repository lies anywhere inside it, which Git would delete with it |
| 5 | Sessions | A TJ launch runs or is closing in it; a session that was in it has something [left](#32-when-the-work-is-finished); or an open wait or waiting handoff offer in TJ's store names it |
| 6 | In use | A process of yours has its folder, program, open file or a command-line path inside it. A process whose folder and files Linux hides, such as `ssh-agent`, is judged by its command line alone. |
| 7 | Changes | `git status` shows anything, untracked files included; a file is marked `skip-worktree` or `assume-unchanged`; or a merge, rebase or similar is in progress |
| 8 | Ignored | It holds an ignored file outside a folder tagged with [`CACHEDIR.TAG`](https://bford.info/cachedir/), such as a local `.env` ([L6](#2-decisions)) |
| 9 | Merged | Its `HEAD` isn't held by the fetched default branch or by a merged pull request's fetched head. Unless a session finished in this very worktree, an hour hasn't passed since the merge was seen, the worktree was made or `HEAD` last moved. |
| 10 | Open pull request | An open pull request has its branch or its `HEAD` as head, in a listing at most 5 minutes old |
| 11 | Known and owned | Any fact above couldn't be read, or this store isn't the repository's removal owner ([section 4.3](#43-seen-first-and-rolled-back-safely)) |

TJ knows a worktree by its Git folder and that folder's creation time, so one made again at the same path is new and waits its hour. Then, one removal at a time per repository:

1. **Mark it removing.** A launch records itself in the store before it reads the mark, and refuses a marked worktree, so the two never miss each other.
2. **Check every gate again.** If one fails, clear the mark and keep the worktree.
3. **Save** every commit only this worktree reaches under `refs/tj/saved/`, and **record** its path, branch and head.
4. **Run `git -c status.showUntrackedFiles=all worktree remove <path>`,** without `--force`, so Git checks once more.
5. **Record it removed** once the folder is gone and Git no longer lists it.

- A worktree still marked removing, because TJ was cut off or Git failed midway, is kept and refuses launches until it is gone or *intact*: registered, with its own `git status` clean.
- TJ deletes no file itself and never runs `git worktree prune`.
- An item recorded for a removed worktree stays in the tracker; `tj item status` there says the worktree was removed, as it does today for a replaced one.

### 4.3 Seen first, and rolled back safely

- **Nothing is removed until Tommy has seen what will be.** Answering yes to `tj worktrees`' question makes this store the repository's removal owner from then on, for every later sweep. TJ asks only on a terminal you type in, with no TJ launch or client among its parent processes ([L9](#2-decisions)). A scratch or reset store owns nothing.
- **A rollback loses no worktree.** Each removal's record and each removing mark are kept in `<git-common-dir>/tjentic/removed/`, one TOML file per worktree, which no store reset or older build touches ([L8](#2-decisions)):

```toml
path = ".worktrees/700-fix"
branch = "fix/700"
head = "4be2c19"
saved = ["refs/tj/saved/700-fix/1"]
state = "removed"
```

---

## 5. What could go wrong

| Risk | What is done |
| --- | --- |
| Removal destroys work | Eleven checks under the removing mark, then Git's own; unreachable commits saved first; anything unknown keeps |
| A session is ended mid-turn or while you read it | Only at a safe point in every conversation of the launch, with its tab not active anywhere, checked again just before |
| A wrong finish removes a worktree at once | Only recorded or corroborated pull requests count, and checks 6 to 10 still prove it clean and merged |
| TJ ends the wrong process | Only process groups in its own launch record, checked by start time |
| A scratch build or an agent starts removals | It owns no repository until Tommy confirms on his own terminal |
| Installing it resets the store | Earlier sessions hold no worktree ([L5](#2-decisions)), and the reset store owns nothing until Tommy confirms again |
| GitHub unreachable or rate-limited | Nothing finishes and nothing is removed; `tj worktrees` shows the last look and its error |
| A removal cut off midway | The mark keeps the worktree and refuses launches until it is gone or intact |
| Items, waits or offers recorded at a removed worktree | Open waits and waiting offers keep it (check 5); an item's status says the worktree was removed |

---

## 6. Tests

Integration cases use real Git and SQLite with a fake `gh` and a fake `kitten`; the clock is passed in.

| # | Case | Passes when | Done when |
| --- | --- | --- | --- |
| 1 | Finished without the agent | An agent that never mentions closing has its pull request merged; the launch ends between turns and its worktree goes | D1, D2 |
| 2 | Every merge method | Squash, rebase and merge commits each finish; a later commit, a second open pull request or an unmerged branch keeps it unfinished; a `HEAD` moved onto the fetched default branch doesn't | D1 |
| 3 | Only the default branch | A merge into another branch keeps the session unfinished | D1 |
| 4 | Linking | A rebased branch's pull request opened without `watch_pull_request` links; a fork's same-named branch, a stacked pull request and a colleague's branch checked out with `gh pr checkout` don't | D1 |
| 5 | Shared and late commits | A commit made with two sessions in the worktree links its pull request to both; a commit made just before the tab closes is the session's | D1 |
| 6 | Nothing unread | With a page unread or `gh` failing, nothing finishes | D1 |
| 7 | Not mid-turn | A turn in progress, a waiting tool call, a background run, a write under 60 seconds ago, or a new conversation after `/clear` or `/new` keeps the launch; TJ's own `tj watch` doesn't | D2 |
| 8 | Later turn, later launch | A turn begun after *merged at*, even before TJ saw the merge, holds the launch; a later launch of the session is never ended | D2 |
| 9 | Not showing | The active tab of any Kitty window, a window TJ can't verify, or no Kitty keeps the launch | D2 |
| 10 | Checked again | Showing the tab or starting a turn during the last ask stops the ending | D2 |
| 11 | The tab closes | A held handoff tab closes; a `tj` started from your shell leaves the shell; a failed close keeps the worktree, and `tj worktrees` says why | D2 |
| 12 | Each check | One worktree per check, each kept with its reason, including an untracked file under `status.showUntrackedFiles=no` and a hidden `ssh-agent` judged by its command line | D3 |
| 13 | Checked under the mark | A file written, or a launch recorded, after the mark keeps the worktree | D3 |
| 14 | Cut off midway | A marked worktree that is gone is recorded removed; an intact one becomes ordinary; a partly deleted one stays refused | D3 |
| 15 | Preview | A store that owns nothing removes nothing; after Tommy's yes, later sweeps remove; a yes from a process under a client is refused | D4 |
| 16 | Brought back | Saved refs and the record recreate a removed worktree, which waits its hour, so `tj recover` reopens the session there | D5 |
| 17 | Rollback | After removals, the previous build with its store copy still finds every record and saved ref | D5 |

---

## 7. Delivery and running it

One pull request from `main`, built in this order, with its docs in `docs/sessions/` and `docs/architecture/`. Nothing is built yet.

| # | Builds | Cases | State |
| --- | --- | --- | --- |
| 1 | Whether each client's transcripts prove a turn ended ([open question](#8-open-questions)); a client without a proof is left out of step 4 | None | Not started |
| 2 | Finished work: looks, own commits, linking and the finished state | 2 to 6 | Not started |
| 3 | Removal: the checks, `tj worktrees` and its preview, the mark, saved refs, the record and the sweep | 12 to 17 | Not started |
| 4 | Ending: the session's ask, the safe point, Kitty's tab check, ending the client and closing its tab | 1, 7 to 11 | Not started |

- **Needs:** `gh` signed in, and Kitty with remote control, as a handoff already does. Turn on GitHub's automatic deletion of merged head branches in each repository.
- **Installing:** the new tables reset the store, keeping a copy, and the new socket frame asks running sessions to restart; close sessions first.
- **Rollback:** install the previous build and restore the store copy. Removed worktrees aren't lost: their records and saved refs are in the Git folder.

---

## 8. Open questions

- [ ] **Turn ends from the transcripts** (owner: whoever builds step 1). Which records in Claude's transcript and Codex's rollout prove a turn ended, with nothing waiting and no background task but TJ's own `tj watch`, and how does TJ name the conversation a launch has open after `/clear` or `/new`?

---

## 9. Rust design checklist

- **Crates:** the one package `tj`, with `sysinfo`, `serde_json`, `chrono`, `toml`, and `gh` and `git` as commands, as today. New: `procfs` 0.18 on Linux only, for open files and command lines, over hand-parsing `/proc`. Not `cachedir` (0.3.1, December 2023, 5 dependents): the tag check is one fixed 43-byte read.
- **Modules:** new `domain::session::work` (a session's work and finished state) and `domain::cleanup` (the checks and a removal), each with a `service.rs`. The `github`, `worktree`, `processes`, `history`, `terminal`, `ipc`, `sqlite` and `cli` adapters each gain what their part needs. No shared or common module.
- **Values:** `work::Link` is `Recorded` or `Corroborated { commit }`; `work::Left` says what is left; `cleanup::Verdict` is `Remove(Evidence)` or `Keep(Reason)`, one reason per check plus `Unknown` and `Removing`. Each is built only by its adapter from what Git, GitHub or a transcript reports, so none has a parse.
- **Entities and state:** `Session` gains `work::State`, `Unknown`, `Untracked`, `Unfinished` or `Finished { merged_at }`, moved only by methods that refuse other moves. `cleanup::Removal` is its own aggregate, `Kept`, `Removing` or `Removed`; `begin` refuses unless every check held. `Left` owns what is left; `cleanup::service::evaluate`, a free function, owns the verdict, since no one value owns all eleven checks.
- **Events:** a finished launch, which its session process asks for; a launch's end, which the sweep reacts to. A removal raises none.
- **Ports:** `work::ports::Forge`, `work::ports::Checkouts`, `cleanup::ports::Worktrees` (reads and writes apart, so `evaluate` can't write), and `session::ports::Turns` and `Showing`. Each is an outside boundary; the clock is passed in.
- **Wire and row types:** the GraphQL reply, Kitty's `kitten @ ls` JSON, transcript records and the removal record's TOML stay in their adapters; a new `ipc` frame asks whether a launch is finished, which raises the protocol; Diesel rows stay in `sqlite`. No domain type derives serde.
- **Storage:** Diesel tables for own commits, branches, pull requests, merges first seen and removal state, in the rewritten development baseline. A look's writes and the removing mark are each one immediate transaction owned by its service; failures map to not found, conflict and unavailable.
- **Errors:** `LookError`, `SweepError`, `RemoveError` and `EndError`, each naming what failed with the lower error as its source. A check that can't read keeps the worktree rather than failing. No new panics.
- **Visibility and toolchain:** `pub` only for what `main`, `cli` and `tests/it` use; `main` reads the clock and Kitty's variables and passes the adapters in; no `unsafe`.

---

## 10. Status

Proposed, 23 Dec 2026. Not verified: whether Claude's transcript and Codex's rollout prove a turn's end, and how Kitty's `--hold` window reports itself. The code was read on `main` at `68a6d2f`, 23 Dec 2026.
