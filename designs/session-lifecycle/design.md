# Design: a merged session ends itself and its worktree goes

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026 |
| Requirements | [requirements.md](requirements.md) |
| Work item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Level | Full, as the [requirements](requirements.md#7-blast-radius-and-level) say |

### In 30 seconds

- **Finished means merged.** A session is finished when its own pull requests have merged into the default branch and nothing of its work is left.
- **It ends between turns, out of sight.** TJ ends it only when the client's transcript proves the turn ended, after a quiet minute, with its tab not in front of you.
- **Its worktree goes only on proof.** Eleven checks must hold, run again just before Git removes it. Anything unknown keeps it.
- **Tommy sees first, and a rollback loses nothing.** Removal starts in a repository only once Tommy confirms its preview, and what brings a worktree back is kept outside TJ's store.

---

## 1. How a finished session ends

```mermaid
sequenceDiagram
    participant GH as GitHub
    participant RT as TJ runtime
    participant SP as Session process (tj claude or tj codex)
    participant CL as Client (Claude Code or Codex)
    participant G as Git
    GH-->>RT: the session's pull request merged
    RT->>G: reads the worktree: anything left?
    RT->>SP: this launch is finished
    SP->>CL: reads its transcript until the turn has ended
    SP->>RT: looks again, then checks turn and focus once more
    SP->>CL: ends its process groups
    SP-->>SP: exits, so the tab closes
    RT->>G: runs the eleven checks again, then git worktree remove
```

A worked example:

1. **You hand off item #700.** TJ opens a Kitty tab running `tj claude` in `.worktrees/700-fix`.
   - The agent commits on `fix/700`, opens a pull request and answers its last turn.
2. **The pull request merges,** by the agent, in the browser or by auto-merge.
   - The runtime's next look sees it merged into `main`, and nothing else of the session's is open or unmerged.
3. **The session ends.** You are working in another tab.
   - Its transcript shows the last turn complete and nothing written for 60 seconds, so TJ ends the client.
   - The tab closes, because `tj` exited.
4. **The worktree goes.** Every check holds, so TJ runs `git worktree remove .worktrees/700-fix`.
   - `tj worktrees` lists it as removed, with the branch and head that would bring it back.

---

## 2. Finished work

**Terms.** A *launch* is one run of a session in a tab. A session is *in* a worktree while a launch of it that started there runs. A commit is the session's *own* when the worktree's `HEAD` moved to it while that session alone was there.

### 2.1 Which pull requests are the session's

| Kind | Rule | Why |
| --- | --- | --- |
| Recorded | Registered for the session with TJ's `watch_pull_request` tool | The session said so through TJ |
| Corroborated | Its head is this repository, its head branch was checked out while the session was in the worktree, and it holds one of the session's own commits | Each fact rules out one mistake: a fork's branch of the same name, a pull request stacked on this branch, a colleague's branch checked out later |

- Commits a rebase makes belong to the branch being rebased, read from its `rebase (finish)` reflog entry.
- A commit made while two sessions were in the worktree is *shared*: it links no pull request and keeps both sessions unfinished until it merges.

### 2.2 When the work is finished

The work is finished when at least one of the session's pull requests merged into the default branch, every other one is merged or closed, and nothing is left:

| Left | Why it keeps the session unfinished |
| --- | --- |
| An open pull request of the session's | Work under review ends by its merge |
| An own or shared commit a branch or `HEAD` still reaches that no merged pull request holds | Squash and rebase merges rewrite commits, so only the merged head proves them merged |
| A change, or an unmerged `HEAD`, in a worktree the session was in | Uncommitted work is work, whoever made it |
| A fact TJ couldn't read | Unknown is never finished |

- A pull request merged into another branch doesn't count.
- A session with no item, commit or pull request is *untracked* and holds no worktree. So does one TJ's store doesn't hold, such as one from before a [store reset](../../docs/sessions/README.md#when-the-store-is-reset) ([L5](#4-decisions)).

### 2.3 Looking

- The runtime looks at each repository with an undecided session or a worktree waiting to go, at its existing poll cadence, when it starts and before it exits idle.
- One GraphQL request through your `gh` per repository reads the pull requests; TJ then fetches the default branch and each merged pull request's head.
- Each kind of listing is paged with a limit. A page not read makes those pull requests unknown, never absent.
- Looks pause while fewer than 1,000 GitHub API points remain, which are kept for your own `gh`.

---

## 3. Ending and removing

### 3.1 Ending a finished session

The session process that runs `tj claude` or `tj codex` ends its own client ([L3](#4-decisions)):

| # | Step | Why |
| --- | --- | --- |
| 1 | The runtime marks the launch running at the merge finished. A later launch, such as one resumed to read the session, is never ended. | A finish ends the run that did the work |
| 2 | Wait for a safe point: the transcript shows the last turn complete, no tool call or permission prompt waiting, no background task running except TJ's own `tj watch` for this session, and nothing written for 60 seconds ([L7](#4-decisions)) | Never end a client mid-turn, or while it waits on work it started. The final report reaches you first. |
| 3 | A turn begun after the finish holds the session until you close the tab | Someone still wants it |
| 4 | Wait while its Kitty tab is the active tab of the focused window. Outside Kitty, or when TJ can't tell, never end it. | You may be reading or typing |
| 5 | Look once more, then check steps 2 to 4 again just before ending; if one fails, start over at step 2 | The work, the turn or your focus may have changed meanwhile |
| 6 | End the client's process groups as TJ [ends any session](../../docs/architecture/README.md#process-groups), record the launch ended, and exit with the client's code | Only groups in TJ's own launch record are touched |
| 7 | The tab closes. A handoff tab, which Kitty holds open after its program exits, is closed with `kitten @ close-window` on the launcher's own verified window. | Finding a tab by title failed in TJ Agents: clients rewrite titles |

- **Given up: an unsent draft** in a tab out of sight is lost, until TJ's drivers draw the composer. The conversation itself is kept.
- **Given up: resuming after removal** needs `git worktree add` from the removal record first, then `tj recover <session id>`.

### 3.2 Removing a worktree

The runtime sweeps after a launch ends and at each look. A worktree goes only when every check holds:

| # | Check | Kept when |
| --- | --- | --- |
| 1 | Location | It isn't `<checkout>/.worktrees/<name>` of the same repository |
| 2 | Registration | Git doesn't list it as a linked worktree of this repository, or it is the main checkout |
| 3 | Lock | `git worktree lock` holds it, as Claude Code does for running subagents |
| 4 | Nested | A Git repository lies anywhere inside it, which Git would delete with it |
| 5 | Sessions | A TJ launch runs in it, a session with unfinished work was in it, or a session claims it |
| 6 | In use | A process of yours has its folder, program, a path in its command line, or on Linux an open file inside it; or TJ can't read one |
| 7 | Changes | `git status` shows anything, untracked files included, a hidden-change flag is set, or a merge, rebase or similar is in progress |
| 8 | Ignored | It holds an ignored file outside a folder tagged with [`CACHEDIR.TAG`](https://bford.info/cachedir/), such as a local `.env` ([L6](#4-decisions)) |
| 9 | Merged | Its `HEAD` isn't held by a pull request from its branch merged into the default branch. Unless a session finished by that merge, an hour hasn't passed since the merge was seen, the worktree was made or `HEAD` last moved. |
| 10 | Open pull request | An open pull request has its branch or its `HEAD` as head, in a listing at most 5 minutes old |
| 11 | Known and owned | Any fact above couldn't be read, or this store isn't the repository's removal owner ([section 3.3](#33-seen-first-and-rolled-back-safely)) |

Then, one removal at a time per repository:

1. **Save** every commit only this worktree reaches under `refs/tj/saved/`.
2. **Record** its path, branch and head where a rollback can't lose them.
3. **Check every gate again,** then mark it *removing*, which a new launch there refuses.
4. **Run `git -c status.showUntrackedFiles=all worktree remove <path>`,** without `--force`, so Git checks once more.
5. **Record it removed** once the folder is gone and Git no longer lists it.

- A worktree still marked removing, because TJ was cut off or Git failed midway, is kept and refuses launches until it is either gone or *intact*: registered, with its own `git status` clean.
- TJ deletes no file itself and never runs `git worktree prune`.

### 3.3 Seen first, and rolled back safely

- **Nothing is removed until Tommy has seen what will be.** `tj worktrees` shows each worktree's verdict and why. Confirming its preview makes the store the repository's removal owner; an agent can't confirm, and a scratch or reset store owns nothing.
- **A rollback loses no worktree.** Each removal's record and each removing mark are kept in the repository's Git folder, `<git-common-dir>/tjentic/removed/`, which no store reset or older build touches ([L8](#4-decisions)).

---

## 4. Decisions

| # | Question | Chosen | Not chosen, and why | Status |
| --- | --- | --- | --- | --- |
| L1 | How TJ learns the work is finished | Recorded or corroborated pull requests merged, and nothing left | Recorded only: most sessions never register one. The agent's word: TJ Agents relied on it and got it wrong. | How pull requests link: decided by Tommy, 3 Dec 2026. Finishing only on a merge, not on a closed item: undecided, Tommy |
| L2 | Which worktrees TJ removes | Under `.worktrees/` only, through eleven checks, saving unreachable commits | Any worktree: one elsewhere may be yours. Fewer checks: each stops a way to lose work. | Undecided: Tommy |
| L3 | How a finished session ends | Between turns, after a quiet minute, never in front of you | At the merge: it would cut off the final report | Decided by Tommy, 2 Dec 2026 |
| L4 | Branches | GitHub deletes merged remote branches; TJ deletes none | TJ deleting local ones: a kept branch costs nothing and helps bring a worktree back | Remote: decided by Tommy, 2 Dec 2026. Local: undecided, Tommy |
| L5 | Sessions the store doesn't hold | Hold no worktree | Holding every worktree they might have used: after a reset nothing would ever go. The other checks still protect the work. | Undecided: Tommy |
| L6 | Ignored files | Tagged caches go; anything else ignored keeps the worktree | Removing everything ignored: a local `.env` would be lost | Decided by Tommy, 2 Dec 2026 |
| L7 | How TJ knows a turn ended | The client's own transcript, which TJ's `history` adapter already reads | Waiting for TJ's drivers: nothing would end until they're built. A hook: TJ uses none. Quiet time alone: ends a session waiting on a test run. | Undecided: Tommy |
| L8 | Where the removal record lives | The repository's Git folder | TJ's store: a new build resets it and a rollback restores an older copy | Undecided: Tommy |

---

## 5. What could go wrong

| Risk | What is done |
| --- | --- |
| Removal destroys work | Eleven checks run twice, then Git's own; unreachable commits saved first; anything unknown keeps |
| A session is ended mid-turn or while you read it | Only on a proven turn end, a quiet minute and out of sight, all checked again just before |
| A wrong finish removes a worktree at once | Only recorded or corroborated pull requests count, and checks 6 to 10 still prove it clean and merged |
| TJ ends the wrong process | Only process groups in its own launch record, checked by start time |
| A scratch build removes in a real clone | It owns no repository until Tommy confirms there |
| Installing it resets the store | Earlier sessions become unknown and hold no worktree ([L5](#4-decisions)); the reset store owns nothing until Tommy confirms again |
| GitHub unreachable or rate-limited | Nothing finishes and nothing is removed; `tj worktrees` shows the last look and its error |
| A removal cut off midway | The removing mark keeps the worktree and refuses launches until it is gone or intact |

---

## 6. Tests

Integration cases use real Git and SQLite with a fake `gh` and a fake `kitten`; the clock is passed in.

| # | Case | Passes when | Done when |
| --- | --- | --- | --- |
| 1 | Finished without the agent | An agent that never mentions closing has its pull request merged; the session is ended between turns and its worktree removed | D1, D2 |
| 2 | Every merge method | Squash, rebase and merge commits each finish; a later commit, a second open pull request or an unmerged branch keeps it unfinished | D1 |
| 3 | Only the default branch | A merge into another branch keeps the session unfinished | D1 |
| 4 | Linking | A rebased branch's pull request opened without `watch_pull_request` links; a fork's same-named branch, a stacked pull request and a colleague's branch don't | D1 |
| 5 | Shared and late commits | A shared commit keeps both sessions unfinished; a commit made just before the tab closes is the session's | D1 |
| 6 | Nothing unread | With a page unread or `gh` failing, nothing finishes | D1 |
| 7 | Not mid-turn | A turn in progress, a waiting tool call, a background run or a write under 60 seconds ago keeps the session; TJ's own `tj watch` doesn't | D2 |
| 8 | Later turn, later launch | A turn begun after the finish holds the session; a later launch of it is never ended | D2 |
| 9 | Not in front | The active tab of the focused window, a window TJ can't verify, or no Kitty keeps the session | D2 |
| 10 | Checked again | Focusing the tab or starting a turn during the last look stops the ending | D2 |
| 11 | The tab closes | A held handoff tab closes; a `tj` started from your shell leaves the shell; a failed close keeps the worktree | D2 |
| 12 | Each check | One worktree per check, each kept with its reason, including an untracked file under `status.showUntrackedFiles=no` | D3 |
| 13 | Checked before Git | A file written, or a launch opened, between the decision and Git keeps the worktree | D3 |
| 14 | Cut off midway | A removing worktree that is gone is recorded removed; an intact one becomes ordinary; a partly deleted one stays refused | D3 |
| 15 | Preview | A store that owns nothing removes nothing; after Tommy confirms, what the preview listed goes; a confirmation from an agent is refused | D4 |
| 16 | Brought back | Saved refs and the record recreate a removed worktree; the quiet hour keeps it until `tj recover` reopens the session | D5 |
| 17 | Rollback | After removals, the previous build with its store copy still finds every record and saved ref | D5 |

---

## 7. Delivery and running it

One pull request from `main`, built in this order, with its docs in `docs/sessions/` and `docs/architecture/`:

| # | Builds | Cases |
| --- | --- | --- |
| 1 | Whether each client's transcript proves a turn ended ([open question](#8-open-questions)); a client without a proof is left out of step 4 | None |
| 2 | Finished work: looks, own commits, linking and the finished state | 2 to 6 |
| 3 | Removal: the checks, `tj worktrees` and its preview, saved refs, the record and the sweep | 12 to 17 |
| 4 | Ending: the safe point, Kitty's focus check, ending the client and closing its tab | 1, 7 to 11 |

- **Needs:** `gh` signed in, and Kitty with remote control, as a handoff already does. Turn on GitHub's automatic deletion of merged head branches in each repository.
- **Installing:** the new tables reset the store, keeping a copy; close sessions first.
- **Rollback:** install the previous build and restore the store copy. Removed worktrees aren't lost: their records and saved refs are in the Git folder.

---

## 8. Open questions

- [ ] **Turn ends from the transcript** (owner: whoever builds step 1). Which records in Claude's transcript and Codex's rollout prove a turn ended, with nothing waiting and no background task but TJ's own `tj watch`?

---

## 9. Rust design checklist

- **Crates:** the one package `tj`, with `sysinfo`, `serde_json`, `chrono`, and `gh` and `git` as commands, as today. New: `procfs` 0.18, on Linux only, for open files and command lines, over hand-parsing `/proc`. Not `cachedir`: the tag check is one fixed 43-byte read, and the crate has had no release since 2023.
- **Modules:** new `domain::session::work` (a session's work and finished state) and `domain::cleanup` (the checks and a removal), each with a `service.rs`. The `github`, `worktree`, `processes`, `history`, `terminal`, `sqlite` and `cli` adapters each gain what their part needs. No shared or common module.
- **Types:** `work::State` is `Unknown`, `Untracked`, `Unfinished` or `Finished`; `work::Link` is `Recorded` or `Corroborated`. `cleanup::Verdict` is `Remove(Evidence)` or `Keep(Reason)`, one reason per check plus `Unknown` and `Removing`.
- **Entities and state:** `Session` gains its `work::State`, moved only by methods that refuse other moves. `cleanup::Removal` is its own aggregate, `Kept`, `Removing` or `Removed`, and `begin` refuses unless every check held.
- **Ports:** `work::ports::Forge`, `work::ports::Checkouts`, `cleanup::ports::Worktrees` (reads and writes apart), and `session::ports::Turns` and `Front`. Each is an outside boundary.
- **Storage:** Diesel tables for session commits, branches, pull requests, merges first seen and removal state, in the rewritten development baseline. The removal record and mark live outside the store.
- **Errors:** `LookError`, `SweepError`, `RemoveError` and `EndError`, each naming what failed with the lower error as its source. A check that can't read keeps the worktree rather than failing. No new panics.
- **Visibility, wiring and toolchain:** `pub` only for what `main`, `cli` and `tests/it` use; `main` reads the clock and Kitty's variables and passes the adapters in; no `unsafe`.

---

## 10. Status

Proposed, 23 Dec 2026. Not verified: whether Claude's transcript and Codex's rollout prove a turn's end. The code was read on `main` at `68a6d2f`, 23 Dec 2026.
