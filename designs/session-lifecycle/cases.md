# Session lifecycle: acceptance cases

| Fact | Value |
| --- | --- |
| Part of | The [session lifecycle design](design.md), whose status, decisions and change log cover this page |
| Tiers | As in the [core design](../core.md#6-build-order): a unit test beside the code, the integration binary `tests/it` with real Git and a fake `gh`, or the native rig with real clients |

### In 30 seconds

- Each case is something to observe, in the earliest part that can pass it. Where a case has a half an earlier part can pass and a half that needs a later part, each half is a case in its own part.
- Every failure found in TJ Agents' closeout, cleanup and recovery is a case.
- Cases for the Rust drivers of steps 3, 5, 7, 8 and 9 live in those steps' tables in the core design.

---

## 1. TJ Agents' failures as acceptance cases

Every failure found in TJ Agents' closeout, cleanup and recovery becomes a case. Sources are pinned in the main page's [sources](design.md#sources).

| # | Failure in TJ Agents | Case | Part |
| --- | --- | --- | --- |
| 1 | Closing happened only if the agent remembered; finished sessions skipped it at least five times | **Finished without the agent.** A stub agent that never mentions closing has its session ended and its worktree removed after its pull request merges, with no agent turn, skill or prompt after its final answer | 3b |
| 2 | "Done" reported while the client and worktree were still open, for days | **Truthful state.** `tj status` says removed only once the folder is gone and Git has forgotten it. A branch TJ kept is listed with its reason as a remainder, not as pending. Anything short of removed shows as pending, with the step and the reason. | 2j |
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
| 16 | "Launched" printed when the terminal accepted the tab, not when the session resumed | **Reopened means confirmed.** `tj recover` reports a session reopened only once its client has run a few seconds, not when the tab opens, the launch binds or the client is spawned | 2k |
| 17 | Closing cost hours of agent tool calls | **Closing is free.** No agent turn or token after the final answer; covered by case 1 | 3b |
| 18 | Windows long paths, and links that took the main checkout's files with them | **Safe delete.** A worktree with a path over 260 characters is removed on Windows; a link inside to another checkout is removed as a link and its target is untouched | 2j |
| 19 | Several sessions were recovered one after another | **All at once.** `tj recover` reopens five sessions in about the time of one | 2k |
| 20 | A session TJ didn't launch had no tab to focus | **Unknown stays put.** A session from before 2i is found by `tj recover --search`, reopened by `tj recover <session id>` and never reopened by itself | 2k |

---

## 2. Cases by part

### 2.1 Step 2i: a session's tab and its work

| Case | Passes when | Tier |
| --- | --- | --- |
| A signal, not a closed tab | `kill -HUP` reaches the launcher while its terminal stays open; the launch ends `hangup`, not `tab-closed`, and its tab reads as stopped while open | Integration, stand-in terminal |
| Left in your checkout, tab closed | A session in the primary checkout leaves an unpushed commit made alone there, its tab is closed, and its item closes. It stays unfinished. | Integration, real Git, fake `gh` |
| Several items | A session linked to two GitHub issues, with no pull request and nothing left, stays unfinished when one closes and finishes when the second closes | Integration, fake `gh` |
| A colleague's newer branch | A session's commit merges into `main`; a colleague's branch cut from `main` later is checked out in the session's worktree and its pull request merges. It isn't linked to the session, because its base already held the commit. | Integration, real Git, fake `gh` |
| Codex bound while it runs | A new `tj codex` session has a turn, and a look about 3 seconds after Codex started finds and binds its thread. Its terminal then hangs up. Its thread was bound before the hangup, so the store records that conversation as the session's, with its tab stopped while open. | Integration, real processes, fake Codex |
| Codex bind after a signal | A bind already running when `SIGTERM` arrives finishes, within its 15-second limit. A thread the running looks never found is bound by the last look when that look finishes within 3 seconds of the signal; with a fake Codex that answers after the 3 seconds, the launch ends unbound and the ending is still recorded. | Integration, real processes, fake Codex |
| Several threads, the oldest bound | A launch whose Codex starts a second thread with `/new` binds the oldest thread carrying its label; the other stays untracked and is named in a warning printed after Codex stops, not on Codex's screen | Integration, real processes, fake Codex |
| Codex killed before a look | A launcher killed with `SIGKILL` before any look found its thread leaves the launch unbound: `tj status`, from [#285](https://github.com/tjentic/tjentic/pull/285), and the store both show the launch ended with no session | Integration, real processes, fake Codex |
| Step 2c, today | A session launched in a new worktree `.worktrees/x` commits there, and the pull request from its branch merges. The session is recorded finished, with the pull request's link and the commit that linked it, and `tj-listener status` shows it finished, not unfinished. On 1 Dec 2026 step 2c's session still showed as unfinished. | Integration, real Git, fake `gh` |
| Tab endings | Quitting the client, with its terminal up, records `quit`. A terminal that refuses `tcgetattr` with `EIO` counts as hung up, with no `POLLHUP` read. A hangup when the terminal exits records `hangup`, and so does one while a fake `busctl` says logind is preparing to shut down or the login session is `closing`. `SIGTERM` records `terminated` when it arrives while the client runs, and also during the 3-second wait after a hangup. `SIGTERM` after the client quit with status 0 and no hangup, while the launcher still binds a Codex thread, leaves `quit`, and after a crash leaves `crashed`. A launch TJ cuts short after an error or a Ctrl+C records `terminated`. A client that exits non-zero or by a signal, with no hangup, records `crashed`. | pytest, a stand-in terminal and client, and fake `busctl` and `systemctl` on `PATH` |
| Tab closed under Kitty | A hangup while a stand-in terminal named `kitty`, the parent of the session leader and owning the pty, keeps running records `tab-closed`, and so does one where a stand-in client exits with status 0 when its terminal hangs up, as Claude Code does | pytest, a stand-in terminal named `kitty` |
| Hangup under another terminal | The same hangup with a stand-in terminal of any other name records `hangup`, because only Kitty is trusted as the terminal | pytest, a stand-in terminal |
| Tab closed in Kitty | Closing one Kitty tab records `tab-closed`. Quitting Kitty, logging out of KDE and shutting down each record `hangup` or `terminated`, or nothing, which reads as `lost`. | By hand on Kitty, recorded in the plan before 2i merges |
| Lost | A launcher killed with `SIGKILL` leaves no ending, and its tab reads as stopped while open, with nothing stored. A process ID the system reused isn't mistaken for it, and a running launch doesn't read as lost after the clock is stepped by an hour. | Integration, real processes |
| Old endings | A launch that ended `closed` before the migration has an unknown tab, and its session unknown work, even once TJ records commits it made. A launch unended at the migration, whose old launcher then ends it `closed` or is killed, reads as stopped while open, and its session as untracked. A clock step after the upgrade doesn't make a running one read as lost. | Integration, real SQLite and processes |
| Merged before the session | A session launched in a clean worktree whose branch's pull request merged before the launch stays unfinished, and so does one whose local branch is behind a head GitHub merged before. So does one that checks out a branch whose name an earlier merged pull request used. A pull request that carries a commit the session makes finishes it when merged. | Integration, real Git, fake `gh` |
| Own commits | A commit, an amend, a rebase and a cherry-pick made while the session is alone in its worktree are its own, and so is a commit its subagent makes there. A checkout of an existing commit isn't, nor a commit made in another checkout and checked out here, nor one replayed by a rebase with `--committer-date-is-author-date`. A commit made while a second session was in the worktree is shared: it links nothing, and keeps both sessions unfinished until it is merged. | Unit for the rule on recorded data, integration with real Git |
| Corroboration | A pull request from another branch stacked on the session's branch isn't the session's. Neither is a fork's pull request from a branch of the same name. A pull request whose head no longer contains the session's commit, after a force-push, isn't linked by it. | Integration, real Git, fake `gh` |
| Recorded link | A pull request registered through `watch_pull_request` finishes the session when it merges and nothing is left, even with no commit of the session's own, and even for a session outside `.worktrees/` | Integration, fake `gh` |
| Outside `.worktrees/` | A session launched in a linked worktree outside `.worktrees/`, like `~/projects/tjentic/tjentic` here, commits, and a pull request no TJ tool recorded merges. It isn't finished by the merge, and its commits don't make it unfinished. Its item closing finishes it once its commits made there alone are on a remote and no change made while it ran there alone is left; before then it doesn't. Commits and changes you make there while it isn't running, or while another session is there, don't hold it. | Integration, real Git, fake `gh` |
| Another session's worktree | A session launched in a worktree another session started isn't its starter, and the starter's merge doesn't finish it. With no commits and no item it is untracked. On 1 Dec 2026 the handoff for #150 placed this design's session in `.worktrees/core-step-2a`, another session's worktree. | Integration, real Git |
| Both in one worktree | A worktree's starter and a later session there each finish by their own commits. Commits made while both were in it keep both unfinished until merged. | Integration, real Git, fake `gh` |
| Starter | The first session launched in a worktree since Git made it is its starter. A session launched there after another, a session resumed there, and one first launched in a folder inside the worktree and resumed at its root, aren't, or stay so. A worktree whose `HEAD` log Git expired keeps its starter. A worktree made again at the same path, whose Git folder is new, gets a new starter. | Integration, real SQLite and Git |
| Another session's change after the merge | After a session's pull request merges, a change or commit by another session in the same worktree, including one launched before the merge and still running, leaves the first finished | Integration, real Git |
| Change after the merge | A change or a commit in the worktree after the merge, with no other session in it since, makes the session unfinished again | Integration, real Git |
| Moved worktree | A worktree moved with `git worktree move` isn't followed: every session that ran in it stays unfinished, with the move reported as an unknown fact; `tj finish` refuses, naming the move, and `tj finish <session id> --abandon` declares it | Integration, real Git |
| Every merge method | Squash, rebase and merge-commit merges each finish the work. So does a pull request whose head GitHub moved past the worktree's `HEAD`, such as an accepted suggestion. A commit after the merge, a second pull request, or a branch force-pushed after the merge each keep it unfinished. | Unit for the rule, integration for Git |
| Merged anywhere | The same finish whether the agent, you in the browser or auto-merge merged | Integration, fake `gh` |
| Closed and merged, then changed | A session finished as Merged whose tab is closed, with no other session in the repository unfinished, gains a commit in its worktree under `.worktrees/`. The repository is still looked at, with no sweep running, and the next look makes the session unfinished. | Integration, real Git, fake `gh` |
| Agent tidies up | An agent that, after the merge, switches the worktree to the fetched default branch and deletes the branch, as `dev:pull-requests` says, still has its work finished | Integration, real Git |
| Item closed | A session with a linked GitHub issue and no pull request finishes when the issue closes and nothing is left. A session linked to an issue already closed doesn't finish at the first look. A session with a pull request doesn't, and nor does one with commits not yet merged. | Integration, fake `gh` |
| Second branch | A session that also commits on a second branch it doesn't push isn't finished when its first pull request merges. Once that branch's commits are merged, or the branch is deleted unmerged, it is. | Integration, real Git, fake `gh` |
| Worktree removed by hand | A worktree removed by hand before its pull request is opened in the browser still links that pull request to its session, from the commits TJ recorded | Integration, real Git, fake `gh` |
| `tj finish` | With nothing blocking left, records Declared by you and prints `declared`. In a primary checkout with a changed file made while the session ran there alone, it accepts and lists the file. The launch's `finished` ending comes with 3b, when TJ ends a finished session. | Integration |
| An agent's `tj finish` refused (L15) | `tj finish` with no ID, run by a stand-in agent's shell tool inside a session whose worktree under `.worktrees/` has an unpushed commit, is refused, naming the commit; nothing is recorded | Integration, real Git and processes |
| `--abandon` refused inside a session (L15) | `tj finish <session id> --abandon` run under any running TJ launcher, the session's own or another's, is refused, naming the launcher; nothing is recorded | Integration, real processes |
| `--abandon` needs an ID (L15) | `tj finish --abandon` with no session ID is refused as a usage error | pytest, and integration |
| `--abandon` from a plain terminal (L15) | `tj finish <session id> --abandon`, run where no TJ launcher is among its parents, for a session with an unpushed commit records Declared by you, abandoned, lists the commit and prints `abandoned` | Integration, real Git and processes |
| `tj finish` on a finished session (L15) | On a session already finished, `tj finish` records nothing new, makes no checks, says the outcome is already recorded and prints `recorded`; ending a running one comes with 3b | Integration |
| Status and finish typed | `tj status` and `tj finish <session>`, typed at the installed Python `tj`, reach `tj-listener status` and `tj-listener finish` with TJ's state folder | Integration, installed entry point |
| Finish from its tab (L15) | `tj finish` with no ID, run as a child of a stand-in client under a running launch's launcher, declares that launch's session finished; with two launches running, only its own | Integration, real processes |
| Finish outside a session (L15) | `tj finish` with no ID, run from a shell no TJ launcher started, refuses, says no TJ session is running above it and asks for an ID; nothing is recorded. Run under a Codex launch not yet bound, it refuses with that reason. | Integration, real processes |
| Finish with a reused ID (L15) | A parent process whose ID matches a launch's launcher but whose start time doesn't is not taken for that launch | Integration, fake process table |
| Untracked and unknown | A session whose launches all ended before the migration is unknown. One bound since that starts a worktree, commits in one or has an item is unfinished. One with none of these, in another session's worktree or in the primary checkout, is untracked. | Integration, real SQLite |
| Renamed repository | With `origin` naming the repository's old name, which GitHub forwards, pull requests are still matched | Integration, fake `gh` |
| One request per repository | Ten unfinished sessions in one repository cost one `gh` call per look | Integration, fake `gh` counting calls |
| Offline merge | A pull request merged while no runtime ran is found at the next start | Integration, fake `gh` |
| Runtime's folder | A runtime started from a tab in a worktree has your home folder as its working folder | Integration, real processes |
| Item left open | An open item whose sessions have all finished is listed by `tj status` | Integration, fake `gh` |
| GitHub completion | TJ writes nothing to GitHub Issues | Integration, fake `gh` recording calls |
| Migration | The upgrade from version 7 keeps a copy at `.v7.bak` and turns every existing session unknown, except those with an unended launch, which become untracked with that launch marked as the cutover's. It keeps every launch's ending as it was and drops `worktree_claims`. `sessions claim`, `release` and `claims` are gone. An upgrade that fails partway leaves version 7 and its records. A version 6 or older database is still replaced, with its copy beside it. The previous build refuses the upgraded database with its message, and restoring the backup brings it back. If Tommy doesn't declare `sessions` and `launches` stable ([open questions](design.md#8-open-questions)), version 7 is replaced like version 6 instead, with its copy beside it. | Integration, real SQLite |

### 2.2 Step 2j: worktree removal

| Case | Passes when | Tier |
| --- | --- | --- |
| Kept, then removed by hand | A worktree kept with a reason is removed by hand; the next look records it removed, and a new worktree at the same path binds | Integration, real Git |
| Change after the merge cancels a removal | A change or a commit in the worktree after the merge, with no other session in it since, cancels a removal not yet started | Integration, real Git |
| Another session's change after the merge, kept | After the first session's pull request merges, the gates keep the worktree while another session's change or commit there is unfinished, and remove it once that work is finished | Integration, real Git |
| Recreated and read | A finished session is resumed by its ID in a worktree TJ recreated from its journal. Once it stops, with nothing changed, TJ removes the worktree again on recreated evidence, deleting the branch only if its tip is still at the first removal's point: the merge for merged evidence. A look between the recreation and the session's launch keeps it, and so does a commit there. | Integration, real Git |
| Merged overnight | A session whose pull request merged while TJ wasn't running isn't reopened or listed, and its worktree is removed | Integration, real Git, fake `gh` and `kitten` |
| Recreated, not yet launched | A merge-finished session's worktree, recreated when the session is resumed by its ID, isn't removed by a sweep before the session has launched there and stopped, whatever merged evidence holds | Integration, real Git and processes |
| Recreated after an unused removal | A worktree removed as unused is recreated for its session at the commit the journal recorded. With nothing new, it is removed again on recreated evidence, and its branch deleted only if its tip is still at that commit. After a commit on its branch past that point, it is kept until new evidence holds, and any commit the default branch doesn't reach is saved as a ref before a later removal. | Integration, real Git |
| Recreated after the branch moved | A worktree removed as unused on `main` is recreated detached at its journalled head when its session is resumed by its ID after `main` moved on, and the session opens there. Once it stops, a second `tj recover <session id>` opens that worktree again, still detached. | Integration, real Git |
| Resume after removal | After 2j removes a finished session's worktree, resuming the session by its ID recreates the worktree at its recorded path from the removal's journal, through `tj-listener sessions recreate`, says so, and opens the session there | Integration, real Git and processes |
| Step 2c, removed | After the step 2c case's tab closes, its worktree and local branch are gone within 3 minutes. On 1 Dec 2026 they stayed until removed by hand. | Integration, real Git and processes, fake `gh` |
| Each gate | One fixture per gate, each kept with its reason: outside `.worktrees/`, the primary checkout, a locked worktree, a nested worktree, a submodule, an independent repository inside `target/`, a worktree an unfinished session is in, a process working inside, a staged, unstaged or untracked file under `status.showUntrackedFiles=no`, an edited `skip-worktree` file, an edited `assume-unchanged` file, a rebase in progress, an ignored `.env`, a detached `HEAD`, a merge commit not on the fetched base, `gh` failing | Integration, real Git and processes |
| Nested content survives | In each nested fixture, the nested repository's commits and untracked files survive. ✔ Git alone deleted them. | Integration, real Git |
| Caches go | A worktree holding only tagged caches and the project's disposable patterns, otherwise clean and merged, is removed, and the record lists what went | Integration, real Git |
| History-only commits saved | A commit made on a detached `HEAD` and left, and one dropped by a reset, each get a `refs/tj/saved/…` ref before removal, and `git fsck --unreachable --no-reflogs` doesn't list them afterwards | Integration, real Git |
| Checked again | A file written between the decision and the removal keeps the worktree | Integration, with a hook between the two |
| Unused | A finished session's clean worktree whose `HEAD` is on the fetched default branch, with nothing changed since the finish, is removed. The same worktree where no session finished is kept for a day, then removed. So is one an agent tidied up after its merge. | Integration, real Git, the clock passed in |
| Quiet hour | A merged worktree where no session finished by that merge is kept for an hour after TJ first saw the merge, and kept while its files or `HEAD` change. TJ's own reads don't count. GitHub's `mergedAt` is never compared with local times. | Integration, the clock passed in |
| Held | A worktree whose workflow item is on hold is kept, with the hold as its reason, whether or not a TJ session was recorded there | Integration, real SQLite |
| Branch | Deleted only when its tip is in the merge, with the tip just read. A branch behind the merged head is deleted. A branch the agent already deleted is fine. A branch with commits the merge lacks, one moved between the read and the delete, one another worktree holds, the default branch and a ruleset-protected branch are all kept, with the reason. In every case the removal ends as removed, never stuck in `Removing`, and `tj status` lists a kept branch as a remainder. | Integration, real Git, fake `gh` |
| Fresh base | With local `main` behind `origin/main`, a merged worktree is still removed | Integration, real Git |
| Journal | A runtime killed between `Removing` and `Removed` finishes the removal at its next start; nothing is recorded removed early | Integration, real Git, SQLite and processes |
| Cut off, then restored | A removal cut off halfway finishes with `--force` when only deletions remain. If someone restored the worktree and wrote a file, an edited `skip-worktree` file or a repository inside a listed cache meanwhile, it is kept, and what they wrote survives. | Integration, real Git |
| Cut off after `.git` | A removal cut off after Git deleted the `.git` file is kept as stuck, with what remains, reported once, and the runtime still exits when idle. Another worktree of the repository whose folder is missing is untouched. | Integration, real Git |
| No launch while removing | A launch in a worktree being removed is refused, saying so | Integration |
| Runtime stays for a removal | With the last session closed and a removal waiting on a process, the runtime stays and removes the worktree once the process leaves. With a merged hand-made worktree waiting out its quiet hour, it stays and removes it when the hour is up. | Integration, real processes, the clock passed in |
| Windows | A folder held by a process TJ can name stays `Removing` and is retried; one held by a process TJ can't name is kept as stuck; neither is recorded removed; a path over 260 characters is removed | Integration, Windows CI |
| Links | A link inside a worktree to another checkout is removed as a link, and its target is untouched | Integration, real files |
| Used from elsewhere | A merged, quiet worktree in an old sibling folder that holds the executable, plugin folder or an open file of a process working elsewhere is kept, naming the process | Integration, real processes |
| Verdicts without the runtime | On a copy of a version 7 database, upgraded by the new build with scratch state folders and no runtime started, `tj-listener status` lists the worktrees the sweep would remove and each kept one's reason, from the same gate evaluation the sweep runs; nothing is removed and no runtime starts | Integration, real Git and SQLite, fake `gh` |
| Missing worktree recreated | One TJ removed is recreated from its journal, on its branch, or detached at its journalled head when the branch now names another commit, and the session opens there. Any other that Git no longer registers, with [#307](https://github.com/tjentic/tjentic/issues/307), is recreated from its local branch, else its remote one; one of those whose branch now names another commit is reported and not opened. Each recreation is reported. Two sessions recorded in one worktree both reopen there, and a missing one is recreated once, on the branch of the latest launch there. `tj recover <session id>` does the same for its one session. | Integration, real Git |
| Sibling folder | A missing worktree recorded in an old sibling folder is recreated at its recorded path, and no new worktree is made there | Integration, real Git |
| Harness at 2j | The [native recovery harness](#3-the-native-recovery-harness)'s deleted folder is reported in 2j's words through `tj-listener sessions recreate`, not as "Recorded directory is missing" | Native, installed entry point |
| Installed | `tj-listener status` on this machine lists each worktree with its verdict, and the runtime removes exactly those it says it would | By hand, recorded in the plan |

### 2.3 Step 2k: `tj recover` reopens sessions, by work, tab or ID

| Case | Passes when | Tier |
| --- | --- | --- |
| `--list` opens nothing | `tj recover --list` in a project's folder lists that project's sessions with unfinished work, whatever their tab, each with its ID, name, tab and work, ends with the hint `tj recover SESSION_ID`, and opens nothing. Finished, untracked and unknown sessions and other projects' sessions aren't listed. | Integration, through the installed Python `tj` |
| By ID | `tj recover <session id>` reopens a Claude session and a Codex thread by ID, finished and untracked ones too, each in its recorded worktree | Integration, real processes |
| No match | An argument that is no session's ID says so and opens nothing; a tab name is no match until [#310](https://github.com/tjentic/tjentic/issues/310) | Integration |
| `--resume` refused | `tj recover --resume <id>` is refused as an unknown option, and nothing opens | pytest |
| `--search` | `tj recover --search TEXT` lists the conversations under the current folder whose text matches, finished and unknown ones too, and opens nothing. Run from `~`, it finds matches in two projects, grouped by project; run from one project's folder, only that project's. | Integration |
| Lists never open | `--list`, `--search`, `--limit` and `--json`, alone or together, list and open nothing, through the Python hand-over too | Integration |
| `--project` and `--all` refused | `tj recover --project <path>` and `tj recover --all`, alone or with `--list`, are refused as unknown options by the installed Python `tj` and by `tj-listener recover`, and nothing is listed or opened | pytest, and integration |
| Reopened means confirmed | A reopened Codex tab whose resume fails with "already has an active writer" after binding, before it was confirmed, is reported as started, then exited, not as reopened, with what was seen | Integration, fake app-server |
| Confirmed mark | The real Python launcher, run by `tj recover <session id>` in a tab TJ opened against a stand-in client that keeps running, records its spawn time, then calls `tj-listener sessions started` after a few seconds; `tj recover` waits for that confirmation and reports the session reopened. | Integration, real launcher and store, fake `kitten` |
| Started, then exited | A stand-in client that is spawned and exits with an error after one second is never confirmed: its spawn time is recorded with its ending, through `sessions end --client-started-at`, `tj recover` reports it as started, then exited after 1 second, with that ending, and its tab keeps the error on screen until a key is pressed | Integration, real launcher and store, fake `kitten` |
| Confirmed within 30 seconds | A session is reported reopened only once its launch is confirmed; one not confirmed within 30 seconds, and still running, is reported with what TJ saw | Integration, fake launcher |
| Own branch, scratch state | A session that created and checked out a new branch in its own worktree reopens on it. Run with scratch `XDG_STATE_HOME`, `LOCALAPPDATA`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, each reopened tab uses those folders, never the live ones. | Integration, real Git, Kitty |
| `--open` typed | `tj recover --open`, typed at the installed Python `tj`, reaches `tj-listener recover --open` and opens the tabs that stopped while open; the parser doesn't refuse it | Integration, installed entry point |
| After a reboot | With every session process and the runtime killed, `tj-listener recover` in the repository's primary checkout or any linked worktree of it opens exactly the sessions it should, each in its recorded worktree, in new tabs of the current Kitty window. Those are its top-level sessions with unfinished work, whatever their tab. Finished and untracked sessions, subagents, unknown sessions and sessions of repositories with no checkout under that folder stay closed. | Integration, fake `kitten` recording its arguments, and by hand on Kitty |
| Open tabs | `tj-listener recover --open` reopens exactly the top-level sessions whose tab stopped while open (`hangup`, `terminated`, `crashed` or `lost`), untracked ones included. A tab you closed, a session TJ ended, finished work and unknown sessions stay closed, and so does a Codex launch that hung up before any look bound its thread, which `--list` names as a conversation TJ can't name. Run after the bare form, it opens no session twice. | Integration, fake `kitten` recording its arguments |
| A signal, reopened | A launch that ended `hangup` from a `kill -HUP` is reopened by `tj recover --open` | Integration, stand-in terminal, fake `kitten` |
| Left in your checkout, reopened | The session from step 2i's "Left in your checkout" case is reopened by `tj recover` in the primary checkout, though you closed its tab, and stays closed under `--open` | Integration, real Git, fake `gh` |
| Codex bound, reopened | The session from step 2i's "Codex bound while it runs" case is reopened by `tj recover --open` on its thread | Integration, real processes, fake Codex |
| Cutover launch, reopened once | A launch unended at the migration, whose old launcher then ends it `closed` or is killed, is reopened by the first `tj recover --open`, and not again while it runs | Integration, real SQLite and processes, fake `kitten` |
| Both reopened in one worktree | After a reboot, `tj recover` reopens two sessions recorded in one worktree there, and the commits they made together still keep both unfinished until merged | Integration, real Git, fake `kitten` |
| Already open | A session whose TJ process is running is reported, not opened again | Integration, real processes |
| Missing worktree | One Git still registers comes back on its registered branch or detached `HEAD`, and a session recorded on another branch is reported; one locked or mid-merge is reported, with its registration kept. One Git no longer registers is reported and not opened, and never opened elsewhere, until 2j recreates it. A folder under `.worktrees/` that now holds another branch is reported, and nothing is opened or moved. A primary checkout that switched branch is opened as recorded. `tj recover <session id>` does the same for its one session. | Integration, real Git |
| Detached `HEAD` | A session's worktree under `.worktrees/`, found detached at a commit the session made there, is opened as it is. Detached at a commit the session never had, such as one checked out by hand, it is reported and not opened. | Integration, real Git |
| All at once | Five sessions reopen in about the time of one | Integration, fake launcher with a delay |
| Window checked | With `KITTY_WINDOW_ID` naming a window `kitten @ ls` doesn't list, or outside Kitty, nothing opens and the refusal names what was found | Integration, fake `kitten` |
| No hold | Tabs `tj recover` opens don't pass `--hold`. A launch in one that exits before it is confirmed, whether its client failed to spawn or exited after it started, keeps its error on screen until a key is pressed. | Integration, fake `kitten`, and pytest |
| From `~` | `tj recover` run from a home folder that holds checkouts of two repositories, and isn't itself a repository, reopens both repositories' unfinished sessions in one run, in the current Kitty window, with tabs and report grouped by project; each repository gets its own forge look; no line names other repositories | Integration, real Git, fake `gh` and `kitten` |
| From a project's folder | Run from one repository's primary checkout, the bare form, `--open` and `--list` cover that repository's sessions, including one in an old sibling `<checkout>.worktrees/` folder outside it, and no session of a second repository beside it | Integration, real Git, fake `kitten` |
| From a folder with no session | Run from a subfolder of a checkout that holds no session's worktree, such as `designs/`, every bulk form and `--list` report that there is nothing in scope and open nothing; `tj recover <session id>` still reopens its session from there | Integration |
| One lock held | With another `tj recover` holding the first repository's lock, a run from `~` reports that repository as skipped, names the holder, and reopens the second repository's sessions | Integration, real processes, fake `kitten` |
| Other folders | From `~`, a session recorded in a folder that is in no repository is listed under "Other folders" and reopened there, with no forge look; a second run holding that group's lock skips it and reports so | Integration, fake `kitten` and `gh` counting calls |
| Other folder gone | A session whose recorded folder is gone and for which TJ recorded no common Git folder is reported as not reopened, and nothing is made | Integration |
| Update checked first | `tj recover`, `tj recover --open` and `tj recover <session id>` each run the self-update check before opening anything; `--list` and `--search` don't | pytest, with the update check faked |
| Harness at 2k | The [native recovery harness](#3-the-native-recovery-harness) passes with `tj recover <session id>`, `--search` and the folder scope in place of `--resume`, `--all` and the positional query, and the deleted primary checkout reported as not reopened | Native, installed entry point |
| Python hands over | The Python `tj recover` runs `tj-listener recover` from the current folder for the bare form, `--open`, `--list` and `--search`, passing `--limit` and `--json` only as typed, and resolves `tj recover <session>` through `tj-listener recover --resolve` before it reopens the session | pytest, and by hand |

### 2.4 Step 2l: Azure Boards items

| Case | Passes when | Tier |
| --- | --- | --- |
| Item closed | A session with a linked Azure Boards item, no pull request and nothing left finishes when the item reaches a `Completed` or `Removed` category state | Integration, local HTTP server for Azure |
| The app's rule | A pull request into the default branch saying `Fixes AB#7, fixes AB#8, AB#9` merges. With `complete = "allow"`, 7 and 8 move to the first `Resolved` state, or `Completed` when the type has none, each with a history line naming the pull request; 9 doesn't move. `Closed AB#10` moves nothing. An item already there, no write. Without the setting, no write, and `tj status` says so. A pull request into another branch changes nothing. | Integration, local HTTP server for Azure |
| Lost answer | A write whose answer was lost isn't repeated: TJ reads the state first | Integration, local HTTP server dropping one answer |
| Pending completion | With Azure answering 503, a merged `Fixes AB#7` is recorded pending in `item_transitions`, after every session has closed. The runtime keeps running and retries with growing gaps; once Azure answers, 7 moves and the transition is recorded applied. Left failing for 7 days, by a fake clock, TJ stops trying, records it failed, and `tj status` shows the failure. | Integration, local HTTP server for Azure, fake clock |

### 2.5 Step 3b: ending finished sessions, and TJ's worktree tool

| Case | Passes when | Tier |
| --- | --- | --- |
| Work reopened while ending | A merge finishes a session, and the agent commits during the quiet wait; the session isn't ended, and its work reads unfinished | Integration, fake app-server |
| Resumed to read | A session that finished with its tab closed is resumed with `tj recover <session id>`, and is not ended after a minute of quiet; `tj finish` run in it then prints `ending`, and it ends at the next safe point | Integration, fake app-server |
| Finished without the agent | A stub Codex agent that never mentions closing opens a pull request, and it merges. Within 3 minutes plus the quiet minute, the session's processes are gone, its tab is closed, and its worktree and branch are removed. No agent turn follows its final answer. | Native, `tmux` |
| Report before close | A merge mid-turn ends the session only after the turn; the final message shows in `tj status` and in the resumed conversation | Native |
| `tj finish` on a held session (L15) | On a session already finished that a turn you typed holds open, `tj finish` takes a fresh look, makes the checks, records nothing again, releases the hold and prints `ending`. The session ends only after the minute of quiet. With a running subagent it refuses, naming it, and the hold stays. When the fresh look finds a new unpushed commit, the session is unfinished again and `tj finish` refuses, naming the commit, as for any unfinished session. | Integration, fake app-server |
| `! tj finish` in the tab in front (L15) | On Kitty, `! tj finish` typed in a held session's tab, which is in front, prints `ending`; the session stays until you switch to another tab and the minute of quiet passes | Integration, fake `kitten`, and by hand on Kitty |
| Your turn holds | A turn typed after the finish keeps the session open; it ends when you close the tab, or after `tj finish` at the next safe point, without recording the outcome again | Native, `tmux` |
| Not in front | On Kitty, a finished session whose tab is in front stays until you switch away | Integration, fake `kitten`, and by hand on Kitty |
| Ending apart from removal | A finished session with a changed file in its worktree is ended, and its worktree is kept and listed | Native |
| Started from a shell | A session started from your shell returns you to it; the worktree is removed once you leave it | Native, `tmux` |
| Handoff tab closes | A handoff recipient's tab, opened without `--hold`, closes when TJ ends its session | Native, and by hand on Kitty |
| Handoff pauses on error | A recipient, `python -m tjentic.workflows.recipient` run with `--pause-on-error`, that exits before its launch is confirmed keeps its tab, showing the error, until a key is pressed | pytest, and by hand on Kitty |
| Pause on error from Rust | `tj-listener codex resume`, in a tab `tj recover` opened, that exits before it is confirmed keeps its error on screen until a key is pressed | Native |
| Identity from the launch | Ending touches only the groups TJ recorded, also for a sandboxed Codex | Native |
| Squash-merged shared commits | Two sessions commit together in one worktree, and the pull request the first opens through the tool is squash-merged. Both have nothing left, and each finishes by its own outcome. | Integration, real Git, fake `gh` |
| `finish` tool (L4) | Refused while anything blocking is left, a running subagent included, naming what. In a primary checkout, it is accepted with a changed file or an unpushed commit, and lists each, saying which appeared while the session ran there alone. Accepted otherwise, and the session ends. | Native |
| `worktree` tool | Creates `.worktrees/<name>` from the fetched default branch, records the calling session as its starter and puts the session in it; an existing branch is checked out to continue its pull request. The session's commits there are its own, though its launch began elsewhere. | Native |
| `pull_request` tool (L12) | Pushes the branch, opens the pull request, links its item and records it for the session; the merge then finishes the session with no corroboration. `gh pr create` is refused, because TJ launched Codex with it disallowed, or the plan records that Codex can't. | Native |
| `git worktree add` refused | Codex refuses it, because TJ launched it disallowed; or the plan records that Codex can't | Native |
| Recover through Rust | `tj recover` reopens a Codex session through `tj-listener codex resume` | Native |

### 2.6 Step 3c: a judged finish when no fact decides

[L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides), for Codex sessions; Claude's carry into step 7.

| Case | Passes when | Tier |
| --- | --- | --- |
| Judged finished and ended | An unfinished Codex session, in a worktree it started, with no pull request, no item and nothing left goes idle; a fake review run answers "done"; the session records Judged with the reason, ends after the quiet minute, not while in front, and `tj status` shows "judged finished" | Integration, fake app-server |
| Judged unclear, so it stays | The fake review answers "unclear", then fails outright on the next idle turn; nothing is recorded, and the session stays open and unfinished | Integration, fake app-server |
| An open pull request is never judged | A session with an open pull request, and one with an unmerged commit, go idle; no review runs and neither finishes | Integration, fake app-server, fake `gh` |
| A plain chat is never judged | An Untracked session, a question asked in the primary checkout, and an Unknown one go idle; no review runs | Integration, fake app-server |
| Any other answer is unclear | A review that prints prose, a verdict outside `done`, `not_done` and `unclear`, or malformed JSON records nothing, as `unclear` does | Integration, fake client |
| Work during the review | The review starts from look 41. A commit lands in the worktree, look 42 finds it and records new work, and then the fake review answers `done`: `work_look` is newer than 41, so nothing is recorded. With the commit made after the last look instead, Judged is recorded, and the next look finds the commit and makes the session unfinished again. | Integration, real Git and SQLite, fake client |
| A turn during the review | A turn you type starts after the review's inputs were taken, and the fake review then answers `done`; nothing is recorded, and the session stays unjudged | Integration, fake app-server and client |
| A wrong call undone | A judged session reopened with `tj recover <session id>` is unfinished again, with the withdrawal's time stored; a turn TJ starts doesn't make it eligible, and the first turn typed in it after that time does | Integration, fake app-server |
| New work after a judgement | A judged session whose worktree gains a commit before removal is unfinished again, as a merged one is; a declared one stays finished until it runs again | Integration, real Git |
| No plugin, TJ's default | In a repository that selects no plugin, the review is given TJ's own "finished" convention; with a plugin that supplies one, that plugin's | Integration, fake app-server |
| Facts first | A session the agent declared with `finish`, or whose item closed, is never reviewed | Integration |
| Confined | The review runs `claude -p` from an empty scratch folder with no tools, no settings, hooks, MCP servers or memory, no forge token and its inputs on standard input, on the model and effort its lane gives; a transcript asking it to write a file or run a command changes nothing on disk. With no Claude sign-in, a Codex session isn't judged, and Codex is never started for a review. | Native, and integration with a fake client |

### 2.7 Cases carried into later steps

These cases belong to later steps and live in their tables in the core design:

- **Step 3:** `tj-listener codex` records each launch's ending as the Python launcher does, and passes step 2i's ending cases ([step 3](../core.md#63-step-3-codex-driver-and-relay)).
- **Step 5:** a session with a running subagent is never ended ([step 5](../core.md#65-step-5-delegation-on-codex-and-tj-open)).
- **Step 7:** `tj-listener claude` records each launch's ending the same way and passes step 2i's ending cases. Claude sessions pass step 3c's judged-finish cases. Claude's own screen ends finished sessions and offers the `worktree`, `pull_request` and `finish` tools, `tj recover` reopens Claude through Rust, and `tj-listener claude` exiting before it is confirmed, in a tab TJ opened, pauses on error ([step 7](../core.md#67-step-7-claudes-own-screen-claude-delegation-and-the-acp-subagent-view)).
- **[#310](https://github.com/tjentic/tjentic/issues/310):** once a session's name is its tab title, `tj recover <name>` reopens the one session with that name; an argument that is one session's ID and another's name reopens the session with that ID; a name two sessions have lists both, with their IDs, and opens neither.
- **Step 8:** a handoff opens its recipient in a worktree of its own, never the sender's, which this design's own handoff did not ([step 8](../core.md#68-step-8-cutover-to-one-tj)).
- **Step 9:** step 3b's ending cases hold in TJ's own view ([step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation)).

---

## 3. The native recovery harness

`scripts/verify_native_recovery.py` drives the installed `tj` with real clients against a loopback model. Steps 3, 7 and 9 of the core design ask that its six steps pass for their drivers, so the steps are defined here, in the forms 2k leaves. The [store plan](../../plans/migration/STORE.md#installed-acceptance) records them as they run today.

1. **Start.** Under one scratch folder: a Codex session with `tj codex` in a linked worktree, a Codex session with plain `codex` in another repository, and a Claude session with plain `claude` in a second linked worktree. None has a tracker item.
2. **Stop.** Kill every TJ, Codex and Claude process and the Codex daemon.
3. **Find.** From the scratch folder, `tj recover --search` finds each by a phrase from it. From one repository's folder it finds only that repository's sessions, and from a folder outside the scratch folder it finds none.
4. **Resume.** From a folder outside the scratch folder, resume each with `tj recover <session id>`. The first model request names the original folder, offers `watch_pull_request`, carries TJ's handoff instructions and contains every selected standard; a project without a selection contains none.
5. **Refuse.** A duplicate resume of each, one of two concurrent resumes, a Claude session open outside TJ, a Codex session open with `codex resume <id>` or `codex resume --last`, and a session the Codex daemon retains are refused. A session whose primary checkout was deleted is reported as not reopened, and nothing starts. Close a managed Codex tab, resume the same ID, exit normally, and resume it again without restarting the daemon.
6. **Trust.** Revoke trust and resume again: TJ never grants trust itself.

2k changes the script's `--resume`, `--all` and positional query to these forms, and 2j changes the deleted-folder expectation from "Recorded directory is missing" to its report.
