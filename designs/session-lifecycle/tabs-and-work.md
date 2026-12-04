# Session lifecycle: a session's tab and its work

| Fact | Value |
| --- | --- |
| Part of | The [session lifecycle design](design.md), whose status, decisions and change log cover this page |
| Built in | Steps [2i](../core.md#step-2i-finished-work), [2l](../core.md#step-2l-azure-boards-items) and [3b](../core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool), and the Rust drivers of steps 3 and 7 |
| Cases | [Cases by part](cases.md#2-cases-by-part) |

### In 30 seconds

- TJ records two facts about every session: how its tab ended, and whether its work is finished. Closing a tab never finishes work.
- A tab counts as closed by you only on positive evidence. Every other ending counts as stopped while open, so a mistake brings a tab back rather than losing one.
- Work finishes by a fact: a declaration, the merge of the session's own pull requests or the close of its item, and only once nothing of its work is left anywhere else.
- The background runtime watches GitHub for every repository with unfinished work. The session process ends a finished session between turns, and the terminal closes the tab.

---

## 1. A session's tab and its work

From [step 2i](../core.md#step-2i-finished-work). TJ records two facts about every session, apart from each other. Its **tab** says whether you had it open. Its **work** says whether what it was doing is done. Closing a tab never finishes work, and finished work closes a tab only by [ending the session](#4-ending-a-finished-session).

### 1.1 The tab

The session process records how its launch ended, from what it saw itself: the launcher of [#330](https://github.com/tjentic/tjentic/issues/330)'s `tj claude` and `tj codex` until each client's driver grows out of it, `tj codex`'s in step 3 and `tj claude`'s in step 7, each carrying step 2i's ending cases. Each launch also records what its launcher can do: whether it takes `Finished` events and whether it reports turns. Step 3b's Codex driver does both; a Claude launch before step 7's driver does neither. A session's tab is its last started launch's of kind `client`: a launch of kind `wake` never decides it.

The launcher decides the ending from how the client exited. A signal decides it only when it arrived before the client exited, or, after a hangup, during the wait that checks it; one before the client started makes the launch `not-started`. A terminal has **hung up** when it refuses `tcgetattr` with `EIO` or `ENXIO`, on every POSIX system, or, on Linux, when polling it reports a hangup (`POLLHUP`).

| What the session process sees | Recorded ending | Tab |
| --- | --- | --- |
| The launch is running | None yet | Open |
| The client exits with status 0, no hangup or terminate signal reached the session process while the client ran, and its terminal hasn't hung up. You quit it, with `/exit` or Ctrl+D. | `quit` | Closed by you |
| The launch's own terminal has hung up, whatever the client's exit status, and four facts agree. A `SIGHUP` alone isn't enough: a crashed or killed shell, or `kill -HUP`, sends one while the tab is still open. The terminal process, the parent of the launch's session leader, is Kitty and is still running 3 seconds later. Any other parent, such as a flatpak or systemd helper that outlives the terminal, can't be trusted to be it, so that hangup records `hangup`. A launcher that can't find the parent keeps watching its terminal for the hangup. logind isn't preparing to shut down. Your logind session isn't `closing`, as it is once a logout has ended with processes still running. systemd's `SystemState`, the state `systemctl is-system-running` prints, isn't `stopping`. | `tab-closed` | Closed by you |
| Any other hangup: a `SIGHUP` while the terminal hasn't hung up, the terminal went too, or the system or your login session is stopping | `hangup` | Stopped while open |
| A terminate signal while the client runs, or during the 3-second wait after a hangup: systemd stopping your session at logout or shutdown, or a `kill`. Also a launch TJ cuts short itself, after an error or a Ctrl+C. A signal after the client exited on its own, with no hangup, such as during TJ's cleanup or while it binds a Codex thread, changes nothing. | `terminated` | Stopped while open |
| The client exits non-zero or by a signal, with no hangup | `crashed` | Stopped while open |
| TJ ended it because its work finished, or because you ran `tj finish` on it | `finished` | Closed by TJ |
| No ending recorded, and its process is gone. On Linux TJ compares the boot's ID and the process's start in clock ticks after boot, from `/proc`, which a clock change doesn't move; on Windows, the process's creation time. Both are recorded when the launch opens, not when it binds, so a launch whose launcher was killed before it bound still reads as lost. | None: TJ derives `lost` whenever it reads the launch, and never stores it | Stopped while open |
| The client never started, including when a signal stopped the launch before it started it | `not-started`, as today | The launch before it decides |
| A wake turn, a launch of kind `wake`, ends | `finished` when the turn completed, `failed` when it didn't | None: a wake launch has no tab, and the session's last `client` launch decides it |

| Rule | Why |
| --- | --- |
| A tab is closed by you only when the session process saw you quit the client with its terminal still up, or saw all four facts of a closed tab | Closing one Kitty tab sends its program `SIGHUP` and leaves Kitty running ✔. Claude Code 2.1.332 exits with status 0 when its terminal hangs up ✔ (by the reviewer), so the exit status alone can't tell a quit from a closed tab. Polling a terminal reports `POLLHUP` at once after it hangs up, and nothing before ✔. A terminal that quits, as Kitty does when KDE logs out, is gone within half a second of the hangup ✔, and systemd sends `SIGTERM` to whatever is left. The facts come from the kernel's signal and terminal, the process table, logind and systemd, so no one of them decides. |
| A terminate signal wins over a hangup, while the client runs or during the wait after the hangup | A shutdown can hang up a terminal first and send `SIGTERM` next. Recording `tab-closed` for it would lose a tab that was open. |
| A signal after the client exited on its own doesn't change its ending | You did quit, so a quit stays `quit`. Recording `terminated` would make `--open` reopen a session you closed. A crash stays `crashed` the same way. |
| A launch TJ cuts short records `terminated` | You didn't close it and its work didn't finish, so it counts as stopped while open |
| `tcgetattr` is checked on every POSIX system, and `POLLHUP` on Linux | A hung-up terminal refuses `tcgetattr` wherever POSIX applies, so a client that exits 0 on a hangup isn't recorded as a quit outside Linux either |
| Every other ending counts as stopped while open | A wrong "stopped" costs a tab that `tj recover --open` reopens and you close again. A wrong "closed" costs a session you wanted that doesn't come back. |
| After a hangup the launcher waits those 3 seconds, writing nothing to the terminal, then records the ending and exits | The process that saw the ending records it. Killed meanwhile, as at a shutdown, it records nothing, which reads as `lost`. |
| `lost` is derived, never stored | A stored `lost` is permanent: a check that went wrong once would end a running launch for good, its real ending would then be refused, and `--open` could open it a second time. Derived, it is right again at the next read. |

Where TJ can't see all four facts:

- **Outside Linux,** TJ can't read the terminal process, logind or systemd, so a hangup it sees is recorded `hangup`.
- **On Linux without logind and systemd,** TJ can't confirm the system isn't stopping, so a hangup is recorded `hangup` there too: a tab you closed may come back with `--open`, and nothing is lost.
- **Windows** has no hangup, so there every ending except `quit` and `finished` counts as stopped while open, until a Windows Terminal adapter exists.
- **KDE's logout and shutdown** are an [open question](design.md#8-open-questions), checked by hand before 2i merges. If any of them would be recorded as a close, the rule changes first.

### 1.2 The work

| Work | Meaning |
| --- | --- |
| Unknown | A conversation in a client's history that TJ's store doesn't hold, as every conversation from before [#330](https://github.com/tjentic/tjentic/issues/330)'s switch is, or a session TJ recorded before 2i's tables existed, such as one launched between the switch and 2i, whose rows 2i keeps if the session tables are declared stable ([open question](design.md#8-open-questions)). `tj recover --search` finds it and `tj recover <session id>` reopens it, and neither bulk form of `tj recover` reopens it ([L10](design.md#4-decisions)). |
| Untracked | Since step 2i, with no work of its own |
| Unfinished | It has work of its own, and no outcome in [how TJ learns the work is finished](#2-how-tj-learns-the-work-is-finished) holds |
| Finished | An outcome holds, recorded with when and its evidence |

A session's own work is any of these, each a fact TJ records or reads:

- **Its item:** a tracker item linked to it, as the store's links record today.
- **The worktree it started:** a worktree under `.worktrees/` where it was the first session TJ launched since Git made the worktree, or one TJ's `worktree` tool made for it. A worktree has one starter, recorded when TJ first sees it, and that never changes.
- **Its commits:** commits made in a worktree under `.worktrees/` while it was the only session there, its **own commits**, and **shared commits**, made while it was one of several. Shared commits link no pull request, but they are work, so each session that made them is unfinished until they are merged ([which pull requests are its own](#21-which-pull-requests-are-the-sessions)).
- **Its pull requests:** those recorded for it through TJ's tools, or linked by corroboration ([the same](#21-which-pull-requests-are-the-sessions)).

Where a session is:

- A session **is in** a checkout while its running launch began there, or while TJ's `worktree` tool has made that worktree for its running launch.
- A session in a checkout outside `.worktrees/`, such as the primary checkout or `~/projects/tjentic/tjentic` here, has no worktree of its own. Those checkouts are yours, and you work in them too: TJ can't tell your commits there from a session's. TJ removes nothing outside `.worktrees/`, except merged or recreated worktrees in the old `<checkout>.worktrees/` sibling folders ([gate 1](removal.md#3-gates)).
- So commits there aren't a session's work and link no pull request to it. A conversation there finishes by a pull request TJ's tools recorded for it, by its item or by a declaration, once nothing is left.

From 2i, a new `tj codex` launch is bound to its thread while Codex runs, rather than after Codex exits:

- **Looks:** the launcher looks for the attested thread, the rollout holding its launch label, about 3 seconds after Codex starts and then at doubling intervals up to 30 seconds, and binds it once found.
- **Several threads:** when several carry the launch's label, as `/new` makes, TJ binds the oldest. The others stay untracked, and TJ names them in a warning once Codex has stopped, never on its screen.
- **A bind under way:** one started before a hangup or `SIGTERM` always finishes, within its 15-second limit.
- **After a signal:** the launcher looks once more, within 3 seconds, and a thread first found by that look is bound only if the look finishes in time.
- **Killed outright:** a launcher killed by `SIGKILL` or a power loss leaves its thread unbound if no look had found it yet, and looks are up to 30 seconds apart.
- **What that leaves:** binding early narrows the loss without closing it. A session that has had a turn can still end unbound, when no look found its thread in time or its launcher was killed outright.
- **Until it is bound,** its launch counts as a session in its worktree.
- **A launch that ends unbound** is listed by `tj recover --list` as a conversation TJ can't name, and neither bulk form reopens it, `--open` included: there is no conversation to resume. `tj recover --search` can still find the thread's text.

A wake turn, which runs on a session's thread when a pull request it waits on changes, is a launch of that session. Which process runs it is #330's open question ([question 2](../rust-only/design.md#9-open-questions), stage 6b's spike). The rules below assume Codex's shared daemon; the other routes change them so:

- **An app-server per wake:** the wake launch records that app-server's identity in place of the daemon's, and is `lost` when that app-server is gone.
- **No wake,** the notice held for the session's next turn: there are no wake launches, and their cases drop.

With the daemon:


- TJ records it, of kind `wake`, when it starts the turn through the daemon.
- It records the wake turn's identity, the thread and the turn's ID in the Codex daemon, and the daemon's identity, by boot ID, process ID and start ticks. It records no launcher.
- It ends when the daemon reports the turn ended, with an ending of its own: `finished` when the turn completed, or `failed` when it didn't.
- It is `lost`, derived as a `client` launch's is, only when the daemon is gone or the boot has changed. Gate 5 counts a lost wake launch as ended.
- The runtime stays up while any wake turn runs, and a new runtime reads each wake turn's state from the daemon as it starts.
- While a turn's state can't be read, its wake launch counts as running, so its worktree is kept, and `tj status` shows "wake turn state unknown".
- `tj recover` doesn't count it as an open tab, but doesn't open a session while a wake turn of it runs, reporting "wake turn running".
- It has no tab, so it never decides the session's tab: a tab you closed stays closed for `tj recover --open` after a wake turn.
- Its commits are own or shared by the normal rules, and the removal's gate 5 sees it running.

A session TJ records as another's subagent counts as its parent: it is never a second session in a checkout, and its commits are its parent's.

| Rule | Why |
| --- | --- |
| A session gains work of its own at any time, and is then unfinished. It never goes back to untracked. Unknown work stays unknown, whatever TJ records, until `tj recover <session id>` tracks the session ([L10](design.md#4-decisions)). | A question that turns into a change is then work to come back to |
| A worktree is identified by Git's folder for it, `.git/worktrees/<id>`, and that folder's creation time. One made again at the path of an old one is a new worktree, with a new starter. | Git makes that folder afresh for a new worktree, and Rust's `Metadata::created` reads its creation time on Linux and Windows (✔ on ext4 here). The `HEAD` log can't be the identity: Git expires its entries, and `git reflog expire --all` in the primary checkout emptied a linked worktree's log ✔ (by the reviewer). |
| A launch whose folder is a worktree TJ is removing, or has kept as stuck, is refused, saying so: when it opens, before the client starts, and again when it binds. A worktree kept for any other reason, such as changed files, takes a launch. | Removal and a new session must never meet in one folder, and a stuck removal may resume at the next start. A kept worktree is one TJ decided not to remove. |

Given up: a session started in a worktree and then abandoned stays unfinished until `tj finish <session id>`, run from any tab once its own is closed, or `tj finish <session id> --abandon`, run from a plain terminal, if it left work. From step 3c a judgement can finish it too, but only while the session is still open and idle; once it is closed, only `tj finish` does.

---

## 2. How TJ learns the work is finished

From [step 2i](../core.md#step-2i-finished-work). Every outcome comes from a source that records it as a fact: TJ's own commands and tools, GitHub, the tracker and Git. Two judgements are left:

- **Which pull requests carry a session's work** when no TJ tool recorded them. TJ makes it only when several independent facts agree.
- **Whether an unfinished session no fact can finish is done,** from step 3c: a short confined review TJ runs, the last automatic resort ("Judged" below, [L14](design.md#4-decisions)). It never overrides a fact.

| Outcome | TJ records it when | Source of truth |
| --- | --- | --- |
| Declared | `tj finish` runs in the session's tab, or `tj finish <session>` from anywhere; or the agent calls TJ's `finish` tool ([L4](design.md#4-decisions), [L15](design.md#4-decisions)). Either refuses while anything blocking is left, and lists what is left outside `.worktrees/`. It is recorded with which one declared it, `tj finish` or the `finish` tool, never with who typed it: an agent can run `tj finish` too. On a session already finished, the `finish` tool releases a typed-turn hold in a held session's typed turn, as `tj finish` does ([L15](design.md#4-decisions)); otherwise it returns `AlreadyFinished`, with the outcome, and changes nothing. | TJ's own command and tool |
| Abandoned | `tj finish <session id> --abandon`, run where no TJ launcher is among its parent processes, finishes the session with blocking work left, recorded with what was left ([L15](design.md#4-decisions)) | TJ's own command |
| Merged | At least one pull request is the session's, every one of them is merged or closed, at least one merged, and nothing is left. | GitHub's state of each pull request |
| Item closed | The session's item is closed on GitHub, or in a `Completed` or `Removed` category state on Azure Boards, and it closed after the session was linked to it. The session has no pull request, and nothing is left. An item already closed when the session was linked finishes nothing until it is reopened and closed again. Each link stores `seen_open`, never cleared: TJ reads the item's state as it makes the link, and open sets it; if that read fails, the first look decides, and any later look that sees the item open sets it too, so a reopening is remembered: item-closed evidence is the item closed now and `seen_open`, and no clocks are compared. A session linked to several items finishes this way only when every one meets it. | The tracker's state |
| Judged | From step 3c, and for a Codex session only if you opted in to sending its turns to Claude. The session's work is Unfinished, never Untracked or Unknown; it has no pull request and no item, nothing is left, and no other outcome holds. When it goes idle, a short confined review TJ runs, against a selected plugin's "finished" convention or TJ's own default, answers `done`, no newer look has changed the session's work, the session's turn count, `turn_seq`, is unchanged since the review's inputs were taken, and no turn is in progress. Not done, unclear, any other answer or a failed run records no outcome, but every run stores the `turn_seq` it ran at, so the session isn't judged again until a new turn. `tj status` shows "judged finished"; `tj recover <session id>` withdraws it ([L14](design.md#4-decisions)). | A review TJ runs, consulted after the facts and the agent's `finish` tool, and before you |

**What is left** comes in two parts. A declaration, by the `finish` tool or `tj finish`, refuses while anything **blocking** is left and accepts while listing what is **listed**. The automatic outcomes, Merged, Item closed and Judged, wait on both. **Nothing left** holds when neither part has anything.

Blocking:

- **An open pull request** of the session's.
- **Unmerged commits:** each of its own and shared commits, made in a worktree under `.worktrees/`, that a local branch or a worktree's `HEAD` still reaches and that isn't merged. A commit is merged when it is in the fetched head of a merged pull request of this repository, whoever's it was, an ancestor of one, or in the freshly fetched default branch.
- **Changes in a worktree under `.worktrees/`** made while it was there: each change, as the removal's [changes gate](removal.md#3-gates) counts them, that the snapshots below date to a time the session was in the worktree, while the worktree exists, and a `HEAD` there that isn't merged in the same sense.
  - A change blocks every session that was in the worktree when it was made. Another session arriving later never removes it from an earlier session's blockers.
  - While the first session is unfinished, a change made after a second session arrived is shared: it blocks both. Once the first session has finished, [§2.2's rule](#22-rules) applies instead: a change made after the finish while another session was there is that session's.
  - A change TJ can't date blocks every session that was in the worktree since the snapshot before it.
- **An unknown fact** TJ needs and can't read, such as a worktree moved with `git worktree move`, which TJ doesn't follow.
- **A running subagent** of the session.

Listed:

- **What it left in a checkout outside `.worktrees/`** that it is in or was in, whether or not its tab is still open. Call a time **alone** when a launch of the session was running there and no other session was.
  - **Each unpushed commit:** one that a local branch or the checkout's `HEAD` still reaches, that is neither merged, as above, nor reachable from a remote-tracking ref TJ just fetched, and that the `HEAD` log moved to while alone, in the same second as the commit's committer time.
  - **Each change** that appeared there while alone.

How TJ dates a change, in a worktree under `.worktrees/` or a checkout outside it:

- **Snapshots.** TJ records each change, by path and the hash of its content, when any launch there opens, before its client starts, when one binds or ends, at every look, and before the runtime exits.
- **Dating.** Between two consecutive snapshots the same sessions were there throughout, so each change is dated to the pair that first saw it.
- **Undated.** A change first seen by a snapshot that also finds a launch there gone with no ending, or by the first snapshot after the runtime was down, can't be dated. Outside `.worktrees/` it isn't counted; under `.worktrees/` it blocks, as above.
- **Not the session's.** Commits on a remote, and changes not dated to a time alone, are yours or another session's, and are listed as such, not counted.

| Rule | Why |
| --- | --- |
| The worktree is compared with the pull request's head, which TJ fetches as `refs/pull/<n>/head`, not with the base branch | Squash and rebase merges then count, and so does a head GitHub moved past the worktree's, such as with an accepted suggestion. A commit made after the merge, a second pull request or a change not yet committed keeps the work unfinished. |
| A commit is merged when any merged pull request of the repository carries it, not only one of the session's | A shared commit links no pull request, and a squash or rebase merge rewrites a commit, so only the head GitHub merged still holds it. Whose pull request merged it doesn't change whether it is left. TJ asks GitHub which pull requests carry each commit not yet known merged (`Commit.associatedPullRequests`), one alias per commit in the look's one GraphQL request, at most 50 commits a look, the rest in the next looks, and checks the commit is in each one's fetched head. A commit GitHub has never seen can't be merged, so the question misses nothing. |
| A worktree back on the default branch holds nothing | That is what [`dev:pull-requests`](design.md#sources) tells agents to do after a merge |
| A session with pull requests of its own isn't finished by its item | An item can span several pull requests, as #150 does. A build's pull request may close it while another session's work is still under way. Commits not yet merged are left, so they keep a session unfinished too. |
| A worktree moved with `git worktree move` isn't followed. What it holds is an unknown fact, so every session that ran in it stays unfinished, and the move blocks a declaration, until `tj finish <session id> --abandon` declares it. | TJ reads each checkout at the path it recorded, and after a move nothing is there to read. Unknown is never finished, and you know whether the moved worktree still holds work. |

### 2.1 Which pull requests are the session's

Most deterministic first:

1. **Recorded.** The session tells TJ as it happens, through TJ's own tools. TJ's `pull_request` tool pushes the branch, opens the pull request and records it for the session ([L12](design.md#4-decisions)): from step 3b for Codex and step 7 for Claude, as with the `worktree` and `finish` tools. `watch_pull_request`, which both launchers serve today, records the pull request and the head a session waits for. A pull request TJ's tools recorded is the session's wherever the session is, inside `.worktrees/` or not. Once the `pull_request` tool exists, TJ launches each client with `gh pr create` disallowed, alongside `gh pr merge`, which the core design's drivers disallow. That is a guardrail, not a lock: `gh api` gets round it, and corroboration covers what slips through.
2. **Corroborated.** A pull request no tool recorded is the session's only when every fact below holds. Each comes from a different source and rules out a different mistake.

| Fact | Source | Rules out |
| --- | --- | --- |
| Its head repository is this repository, by GitHub's ID | GitHub | A fork's branch of the same name, and the spelling of a renamed remote |
| Its head branch is one recorded for the session: the worktree had it checked out while the session was in it | `session_branches`, from the worktree's `HEAD` log, which records every checkout | Another session's pull request stacked on this branch |
| Its commit list, `PullRequest.commits`, holds one of the session's own commits that TJ recorded on that head branch. The look reads the first 100, and when the commit isn't among them and `hasNextPage` is set, follow-up requests read the further pages for that pull request only. GitHub computes the list against the base and keeps it after a merge, a squash or a rebase, so TJ records no base commit of its own. The worktree's `HEAD` log moved to that commit while the session was the only session in the worktree, in the same second as the commit's committer time. | GitHub's commit list, TJ's launch records, `session_commits`, the `HEAD` log and the commit itself | A colleague's newer branch: one cut after the session's commit merged doesn't list it, and one cut from the session's unmerged branch lists it on a head branch the commit wasn't recorded on. Also a pull request merged before the session arrived; an old branch name checked out again; a commit made elsewhere and checked out here; work done while another session was there too; a session that only looked; and a local branch that differs from what GitHub holds |

- ✔ On Git 2.56.1, a commit, an amend, each commit a rebase replayed and a cherry-pick each wrote their `HEAD` log entry in the same second as their committer time. A checkout of an existing commit wrote its entry later than the commit's time.
- TJ records each own and shared commit, and each branch the worktree had checked out while the session was in it, as it reads them.
- It records a corroborated link when it finds it, with the commit that made it. So a pull request opened after the worktree went, or after its log expired, is still linked.

Not used, because each is one signal that is wrong on its own:

- The branch in the session's folder merged. That finishes every session started in a checkout whose branch merged long ago.
- A merge time compared with a launch time, which mixes GitHub's clock with this machine's.
- The agent's shell commands. TJ Agents parsed them and missed merges made elsewhere ([case 11](cases.md#1-tj-agents-failures-as-acceptance-cases)).
- The agent saying it is done, other than through the `finish` tool.
- Inactivity, which ends a session that is waiting for your answer.

### 2.2 Rules

- **A merge or a judgement counts only while the worktree still matches it.** If the worktree gains changes, commits or a new pull request before TJ starts removing it, and no other session has been in it since the finish, a session finished as Merged or Judged is unfinished again. Where another session has been in it, a change made after the finish while that session was there is that session's, so the first stays finished and the gates keep what is new. Releasing the first session's hold doesn't count as it being there. Before the first session finishes, the shared rule of [what is left](#2-how-tj-learns-the-work-is-finished) applies instead. Declared and Item closed stay, because nothing in the worktree decides them, until the session runs again.
- **New work is measured against what the finish recorded,** with one subtraction everywhere: what is left, minus the session's `finish_items`, what its declaration listed or `--abandon` left. A look uses it to decide whether a Declared or Abandoned session has new work, and `tj finish` and releasing a hold use it for their checks, so work given up with `--abandon` neither reopens the session at the next look nor blocks releasing its hold. Each item is recorded so new work can be told from it:
  - a change, by its checkout, path and content hash, so a recorded file whose content has changed since is new work, and the same path in another checkout is a different change;
  - a commit, by its ID;
  - an open pull request, by its repository ID and number;
  - an unknown fact, by its kind and path, such as a moved worktree by the path TJ recorded;
  - a running subagent, by its ID.

  Every blocking kind is recorded, so subtracting `finish_items` covers everything `--abandon` gave up, and a hold over abandoned work can always be released.
- **A finished session that runs again is read again.** While a launch of a finished session runs, after `tj recover <session id>` for example, every look reads the checkouts it is in. A new own commit, a new pull request of its own, or changes in a worktree only it is in, beyond what its finish recorded, make its work unfinished again, whatever its outcome, so `tj recover` reopens it after a shutdown.
- **TJ reads each checkout's branch, head, new `HEAD` log entries, local commits and changes at every look**, and records what it finds, for every checkout of the repository that:
  - a session neither finished nor unknown is in or was in;
  - a running launch of a session is in, whatever its outcome;
  - is a worktree under `.worktrees/` of a session finished as Merged or Judged, running or closed, until the worktree is removed. That is what lets the first rule see a change there. It holds from 2i, before 2j's sweep exists, so such a worktree is read until you remove it.

  It reads each `HEAD` log on from the last entry it recorded, found by its time and commit, not by its place in the file. A log that shrank or lost its first entries has expired, not been recreated.
- **Each look also asks the forge about the branches of Merged and Judged sessions' worktrees** until they are removed, so a new pull request from such a branch, such as a backport with no new local commit, makes the session unfinished. From 2j the sweep watches those branches as worktrees due for removal; in 2i the look asks for them itself.
- **When a launch of a finished session ends,** TJ takes one look for that session at once, so work done in that launch counts before `tj recover` next chooses.
- **A removal never relies on a link.** A wrong link can only end a session early, which `tj recover <session id>` undoes, in a recreated worktree if need be ([L6](design.md#4-decisions)). A worktree goes only when Git and GitHub prove that everything in it is merged or in the default branch ([removing a worktree](removal.md)).
- **This replaced a plan rule.** The [plan](../../plans/migration/PLAN.md#candidate-feature-merges) said a merged pull request alone couldn't finish a session, because TJ Agents' agent had to deliver its final result before it closed itself. Here TJ ends a session only after its turn ends, and keeps the final message readable ([ending a finished session](#4-ending-a-finished-session)). So the merge of the session's own pull requests, with nothing left, is the finished fact, and the plan's row now says so.

Given up:

- A session that reviews or merges a pull request someone else wrote, and commits nothing, finishes by its `finish` tool or `tj finish`, or by that pull request merging if it registered it with `watch_pull_request`.
- Shared commits, made while two sessions were in one worktree, link no pull request, so those sessions finish by a recorded pull request, their item or a declaration, once the shared commits are merged. Two sessions that `tj recover` reopens in one worktree share it again. Today's handoff opens its recipient in the sender's worktree and meets this until step 3b gives each recipient a worktree of its own.
- A session that works in a worktree through absolute paths from another folder isn't in it, so its commits there aren't its own until step 3b's `worktree` tool puts it there.
- A rebase run with `--committer-date-is-author-date` keeps the old commit times, so the commits it replays aren't counted.
- A `HEAD` log entry Git expired before TJ read it, after 90 days by default, is gone. TJ reads at every look, so only entries written while no runtime ran for that long are lost.
- Commits that no branch reaches any more, such as those an amend or a rebase replaced, or those on a branch deleted unmerged, keep nothing unfinished. Removal saves them as refs ([removing](removal.md#4-removing)); in your checkout they stay in Git's history until it expires them.
- In your checkout, a session's edit counts by its path and content, so a later edit to the same file by you replaces it, and a change TJ couldn't date counts for no one. Both are listed.

---

## 3. Watching for it

From [step 2i](../core.md#step-2i-finished-work). The background runtime does the watching: it holds every session's work, and only it outlives every session.

| When | What the runtime does | Why |
| --- | --- | --- |
| While it runs | A look: one GraphQL request through `gh` for each repository with a reason to look, as the lists under this table say, at the wait loop's existing cadence: every 15 seconds, backing off to 2 minutes while nothing changes, and slower still as the budget runs down | One request per repository, not per session |
| When it starts | The same, at once | Catches merges made while no TJ ran |
| Before `tj recover` chooses or lists | The same, for every repository in scope, each with its own 10-second limit | A session whose pull request merged overnight isn't reopened only to close again |
| Before it exits idle | The same, once more | A tab closed last is cleaned up before the runtime leaves |

**Which repositories a look covers.** A repository has a reason to look while it has:

- an unfinished session, or a running session of any outcome;
- a Merged or Judged session's worktree not yet removed;
- a pending tracker transition;
- an open item whose sessions have all finished, until a look sees it closed;
- a pending removal, or a worktree to sweep.

**Which branches it watches.**

- Each branch the `HEAD` log shows checked out in a worktree under `.worktrees/` that an unfinished or running session is or was in.
- For an unfinished session, each branch in its `session_branches` and the branch of each of its `session_commits`, so a worktree removed by hand doesn't hide them.
- The branch of a Merged or Judged session's worktree not yet removed.
- The branch of any worktree due for a sweep, including ones made by hand that a session in this store has used, and those in the old sibling folders, so their merges are seen too.
- Before it asks, it reads each such worktree's branch, head and new `HEAD` log entries, two quick Git reads, and records its starter and any commits that are a session's own.

**What the request asks,** each as an alias, with branch names passed as variables:

- For each watched branch, whether any pull request from it is open (`states: OPEN`, `first: 1`), asked separately, so an open pull request is always seen.
- For each watched branch, its other pull requests, newest first, 5 a page.
- Each recorded pull request, by number.
- Each candidate pull request's commit list, its first 100 commits.
- The pull requests of each commit not yet known merged.
- The state of every linked issue.
- `rateLimit { remaining resetAt }`, which every request reads.

**Bounds and paging.**

- Every alias kind is bounded per request: at most 50 branches, each with its open-pull-request question and a page of 5 others; 50 recorded pull requests; 50 commits not yet known merged, each with its first 5 pull requests; and 50 issues. What doesn't fit waits for the next look, oldest first.
- When a branch's page of pull requests is full and `hasNextPage` is set, follow-up requests read its further pages, newest first, as for commits.
- When a candidate's first 100 commits don't hold the session's commit and `hasNextPage` is set, follow-up requests read that pull request's further pages only, 100 at a time.
- Follow-up requests are at most 10 a look.
- **Nothing unread counts as none.** A page not yet read, or a request that failed, makes that branch's pull requests unknown. Unknown fails Merged evidence and the removal's [gate 10](removal.md#3-gates), so a branch reused for a new open pull request after an old merged one is never Merged.

**One budget for you, not per repository.**

- GitHub's GraphQL limit of 5,000 points an hour is yours, across every repository and your own `gh` use, so the runtime spends from one budget across all repositories.
- A full request asks for about 550 connections (50 branches' open and other pull requests, up to 300 commit lists, 50 recorded pull requests' commit lists and 50 commits' pull requests), and GitHub charges about one point per hundred, so it costs about 6 points; each follow-up page costs about 1.
- Each request reads `rateLimit { remaining resetAt }`. As `remaining` falls, looks slow down, spread so the rest lasts until `resetAt`.
- Looks stop above a reserve of 1,000 points, left for your other `gh` use, and resume after `resetAt`. While they are stopped, nothing finishes and nothing is removed, and `tj status` says why.

- **The repository is GitHub's, not the remote's spelling.** TJ asks `gh repo view` once per repository for its name and ID, following renames. Here `origin` still says `tjdevkit/tjterm`, which GitHub forwards to `tjentic/tjentic`. A pull request counts only when its head repository has that ID.
- **The runtime stays running** while a session is open, an unfinished session has an open pull request, a tracker transition is pending ([completing the tracker item](#5-completing-the-tracker-item)), a [wake turn](#11-the-tab) is running, a removal is in progress, waiting for a process to leave, or waiting out its quiet hour or quiet day. This widens [step 2f](../core.md#starting-and-stopping-the-runtime)'s "no pull-request wait remains", so a merged hand-made worktree goes when its hour is up, not when the next session starts a runtime.
- **GitHub unreachable or `gh` signed out:** nothing changes, and `tj status` says when TJ last looked. Unknown is never finished.
- **`watch_pull_request`'s closeout receipt** no longer finishes a session. The closeout still sets the item's phase to `closed` in the Rust store's `items` table ([`sqlite.rs`](https://github.com/tjentic/tjentic/blob/7ca816c/tj/src/sqlite.rs#L849-L852)), as today's handoff relies on and [#330](https://github.com/tjentic/tjentic/issues/330)'s switch keeps; any change to how ownership is released is [#334](https://github.com/tjentic/tjentic/issues/334)'s. The pull request the tool records is the session's, a recorded link ([which pull requests are the session's](#21-which-pull-requests-are-the-sessions)).

---

## 4. Ending a finished session

From [step 3b](../core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool), with the Codex driver; Claude follows in step 7.

| Step | What happens | Why |
| --- | --- | --- |
| 1 | The runtime records the outcome, and the store sends the session process a `Finished` event through the `work_events` outbox, delivered once. The event belongs to the launch running when it was recorded, and only that launch's session process takes it. When that launch ends, any of its events not yet taken are marked expired. A new launch never takes an old launch's event: it works out the session's state afresh, and is ended only through a new event, such as `tj finish`'s. An event recorded while no launch of the session was running belongs to none and is expired at once. So a session you resume later to read is never ended for an old event, whichever launcher ran it before. Expiry only decides whether a launcher takes an event: the runtime always acts on `Finished` and `Reopened` for removals, expired or not. | The runtime knows the forge. Only the session process knows turns, and it owns the client. |
| 2 | The session process waits for a safe point: the turn has ended, no subagent is running, no permission prompt is waiting and nothing is queued | An agent's final report reaches you before anything closes. TJ Agents closed sessions mid-report. |
| 3 | It waits for 60 seconds of quiet ([L5](design.md#4-decisions)). A turn you type holds the session open: the work stays finished, but TJ won't end the session until you close the tab or run `tj finish`, which releases the hold and waits for steps 2 to 4 again. A turn TJ starts, such as a message, restarts the wait. Just before it ends the session, whatever the outcome, the process requires a look begun after the session's last turn ended, and asks the runtime for one if the latest stored look is older. It reads the work state from that look and doesn't end a session whose work is no longer finished. | You may still want the session. The relay sees which turns come from the terminal. |
| 4 | On Kitty, it waits while the tab is the active tab of the focused window | You may be reading it. Typing needs focus, so a draft you are typing is never lost. |
| 5 | It ends the client's process groups as [step 2g](../core.md#step-2g-process-groups-and-the-terminal) does (`SIGTERM`, 5 seconds, `SIGKILL`, then escaped descendants), records its launch's end as `finished`, and exits with status 0 | Identity comes from TJ's own launch record, never from inside the agent, never by matching a pattern |
| 6 | The terminal closes the tab, because its program exited. TJ never searches for a tab or closes one itself. Tabs TJ opens don't use Kitty's `--hold`, which would leave a shell there. From step 2k, when a launch in a tab `tj recover` opened exits before it is [confirmed](recovery.md#1-tj-recover), whether its client failed to spawn or exited after it started, TJ's launcher keeps the tab open itself, showing the error until you press a key; from step 3b a handoff recipient does the same. TJ marks such a launch with a hidden `--pause-on-error` option on its command line rather than an environment variable, so nothing the agent runs in the tab inherits it. | Finding a tab by its title is what failed in TJ Agents: clients rewrite titles. A session you started from your own shell leaves you at that shell, whose folder then keeps the worktree until you leave it. |
| 7 | The runtime sees the launch end, checks that every group it recorded is gone, and only then [removes the worktree](removal.md) | Removal starts only once the session has let go |

2i records each finished session's outcome, what recorded it (a merge, an item closed, `tj finish`, the `finish` tool, an abandonment with what was left, or, from 3c, a judgement), its pull request or item, and its last message, read from its transcript through the history adapter. [#318](https://github.com/tjentic/tjentic/issues/318)'s `tj status` shows them, as [its design](https://github.com/tjentic/tjentic/blob/e8a96f05c6e819f98944119394d12b9f0e2f88ec/designs/tj-status/design.md) says. `tj recover <session id>` resumes any of them ([`tj recover`](recovery.md#1-tj-recover)).

`tj finish` ([L15](design.md#4-decisions)):

- **Which session:** `tj finish <session>`, or `tj finish` in the session's own tab, which finds the session from its parent processes and refuses outside a TJ session. An agent's call may name only its own session, as the held-session bullet below says, and a wake turn's agent uses the `finish` tool from 3b.
- **An unfinished session:** it first takes a fresh look, as on a held session, then makes the declaration's checks, refusing on anything blocking and listing what is listed, records Declared by `tj finish`, and returns `declared`. A running session then ends at the same safe point as any finished session, steps 2 to 4: after its turn, a minute of quiet, and never while its tab is in front of you. There is no faster path for `tj finish`.
- **A finished session still running,** because a turn you typed holds it open or you resumed it to read:
  - The hold check applies only when a hold exists. A launcher that reports no turns never places a typed-turn hold, so a finished Claude session before step 7 has none: `! tj finish` there makes L4's checks and prints `recorded`, as the bullet on a launcher that can't take events says. `NotTyped` arises only for a held session.
  - Who ran it is decided by its ancestry ([L15](decisions.md#15-l15-tj-finish-with-no-argument)). It is yours only under no launcher and not under the daemon, or under the session's own launcher, naming that session, while the launcher reports turns and has no turn in progress. Any other call is an agent's. An agent finishes only its own session: a call naming any session but the one whose launcher it is under, or made under the daemon, is refused with `NotOwnSession` before any look, finished or not, and nothing is recorded; yours may name any session. On its own session, an agent's call releases the hold only while its turn was typed (`turn_typed`); otherwise it refuses with `NotTyped` and keeps the hold. Under a launcher that reports no turns, the refusal says to close the tab or run `tj finish` from your own terminal. A background process the agent left running, calling after the turn ended, counts as yours ([#371](https://github.com/tjentic/tjentic/issues/371)).
  - It takes a fresh look and makes the checks again. Anything blocking, a running subagent included, refuses it and keeps the hold. If the fresh look finds new work, the session is unfinished and the case above applies.
  - Otherwise it writes a `HoldReleased` event to the `work_events` outbox for the running launch, records nothing again and returns `ending`. That launch's session process takes the event and ends the session at step 2 to 4's safe point: after its turn, a minute of quiet, and never while its tab is in front of you. So `! tj finish` typed in the tab in front ends the session once you move away from it.
- **A running launcher that can't take events,** as its launch records: a Claude session before step 7's driver, or any launch whose launcher doesn't take `Finished` events, has no session process to end it. On a finished session `tj finish` takes a fresh look and makes the checks, as for a held one: anything blocking refuses it, and new work makes the session unfinished, as above. Otherwise it records nothing new and returns `recorded`, not `ending`. On an unfinished one it records the declaration and returns `declared`. Either way it says the tab stays until you close it, or until a launcher that can end it runs the session.
- **With work left:** `tj finish <session id> --abandon`, run where no TJ launcher, nor any `codex app-server` process, is among its parent processes, records Abandoned, with what was left, and returns `abandoned`.
- **A finished session with nothing to end,** because no launch of it runs: it records nothing new and returns `recorded`.
- **Until step 3b** no launcher takes events, so `tj finish` returns `declared`, `recorded` or `abandoned`, and nothing returns `ending`; the worktree waits until you close the tab.

---

## 5. Completing the tracker item

From [step 2i](../core.md#step-2i-finished-work) for GitHub and [step 2l](../core.md#step-2l-azure-boards-items) for Azure Boards. TJ carries out what a merged pull request declares, as the platforms do, and nothing else.

| Tracker | What happens | Why |
| --- | --- | --- |
| GitHub Issues | GitHub closes an issue named by a closing keyword, such as `Closes #150`, in a pull request merged into the default branch. TJ reads the state. It writes nothing. | GitHub already does it. A design pull request says `Refs #150`, and its issue stays open for the build. |
| Azure Boards | For a pull request linked to a session TJ tracks and merged into the default branch after that link was recorded, as [below](#5-completing-the-tracker-item), each `fix`, `fixes` or `fixed` directly before `AB#<id>`, in any case, moves that one item. The target is the first state of its type in the `Resolved` category, or the first in `Completed` when there is none, read from the [states API](https://learn.microsoft.com/en-us/rest/api/azure/devops/wit/work-item-type-states/list?view=azure-devops-rest-7.1). An item already in a `Resolved`, `Completed` or `Removed` category state isn't written. The write adds a history line naming the pull request and the merge commit. | This is the [Azure Boards app](https://learn.microsoft.com/en-us/azure/devops/boards/github/link-to-from-github?view=azure-devops)'s default rule ✔. A state or category name before `AB#`, such as `Closed AB#7`, is left to the app, so TJ only ever does what the app would do. Where the app is installed it acts first, and TJ finds nothing to write. |
| Policy | TJ writes to Azure Boards only when the tracker's settings say `complete = "allow"`, as `create = "allow"` gates creating items ([L8](design.md#4-decisions)) | The plan asks TJ to consult the project's policy before transitioning the tracker |
| The item stays open | When every session linked to an item has finished and the item is still open, `tj status` says so. The item stays in the runtime's batched look until a look sees it closed, so its state doesn't go stale | A final pull request that said `Refs` instead of `Closes` would otherwise leave the item open unnoticed. Closing it is a judgement, so TJ shows it rather than closing it. |

**How this fits `dev:work-items`.** The convention says "a merged PR alone does not resolve it". A closing keyword is the pull request's author declaring that merging meets the item's resolution condition. The convention decides whether to write one, and TJ only carries out what was written, as GitHub does. A one-sentence clarification of this is proposed to `dev:work-items` ([delivery](design.md#9-delivery)).

**Which merges owe a transition.**

- A transition is owed only for a pull request linked to a session TJ tracks, merged after that link was recorded.
- It is never owed for a branch no tracked session used, or for a merge from before TJ tracked it, such as an old merge the first look finds.
- Each is owed once, by pull request and item. If a person moves the item back afterwards, TJ doesn't move it again.

TJ records each transition it owes as pending as soon as it sees the merge, and as applied once written, by pull request and item.

- **Pending:** a pending transition gives its repository a reason to look and the runtime a reason to stay running, so it is written even after every session has closed.
- **Retries:** a failed write is retried with growing gaps, from the next look and doubling up to an hour. TJ reads the state before each write, so a write whose answer was lost isn't repeated.
- **Giving up:** after 7 days of failures TJ stops trying, records the transition failed, and `tj status` shows the failure with Azure's last answer.

TJ never applies a transition twice: like the Azure Boards app, it acts on the merge, not on every look, so an item a person moves back stays where they put it. A session's finish never waits for its tracker.
