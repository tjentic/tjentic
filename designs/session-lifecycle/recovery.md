# Session lifecycle: `tj recover`, and where worktrees come from

| Fact | Value |
| --- | --- |
| Part of | The [session lifecycle design](design.md), whose status, decisions and change log cover this page |
| Built in | Step [2k](../core.md#step-2k-tj-recover-reopens-sessions-by-work-tab-or-id), whose first pull requests, restoring in place, merge before 2j; recreation with 2j; each built after [#330](https://github.com/tjentic/tjentic/issues/330)'s switch, outside its stages; names with [#310](https://github.com/tjentic/tjentic/issues/310); the Rust launchers of steps 3b and 7; the tools of step [3b](../core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool) |
| Cases | [Step 2k's cases](cases.md#23-step-2k-tj-recover-reopens-sessions-by-work-tab-or-id) |

### In 30 seconds

- `tj recover` reopens every unfinished session under the current folder, and `tj recover --open` every session there whose tab stopped while open, untracked ones included, except work already finished. Both reopen them at once, each in its recorded worktree, in new tabs of the current Kitty window, grouped by project.

  Run from `~`, that is every project's ([L13](design.md#4-decisions)).
- `tj recover <session id>` reopens one session, finished or not, and `tj recover --list` lists the unfinished work without opening anything.
- A missing worktree is restored or recreated at its recorded path, and a session is never opened in another session's worktree or in the wrong folder.
- From step 3b, TJ's `worktree` and `pull_request` tools record where a session works and which pull requests are its own.

---

## 1. `tj recover`

From [step 2k](../core.md#step-2k-tj-recover-reopens-sessions-by-work-tab-or-id), except what #330's switch already builds: `tj recover <session id>` and `--search` ([R17](../rust-only/design.md#3-decisions)).

`tj recover` has two bulk forms, one for each fact in [a session's tab and its work](tabs-and-work.md#1-a-sessions-tab-and-its-work) ([L2](design.md#4-decisions)), and the forms of [L13](design.md#4-decisions) for one session and for listing.

**Scope.** Every form but `tj recover <session id>` ([L13](design.md#4-decisions)):

- **Covers** the sessions whose recorded worktree is the current folder or a folder below it.
- **Counts a worktree elsewhere with its repository:** when a checkout of a repository is the current folder or below it, every worktree of that repository counts, wherever it is, old sibling `<checkout>.worktrees/` folders included.
- **So** a run from a project's folder, or from any of its checkouts, covers that project and its worktrees; a run from `~` covers every project; a run from a folder that holds no session finds nothing.
- **Never refuses** outside a repository. There is no `--project` or `--all`: both are refused as unknown options.

**Other folders.** A session in scope whose recorded folder is in no repository, such as a chat started in `~/notes`, is listed under one "Other folders" group.

Its folder has no forge to ask and no worktree to restore, so the forms skip both for it: a session there is reopened if its folder exists, and reported as not reopened if the folder is gone and TJ recorded no common Git folder for it. The group shares one lock, taken like a repository's.

| Form | What it does | For |
| --- | --- | --- |
| `tj recover` | Reopens every session in scope whose work is unfinished, whatever its tab, each in its own tab. One whose tab you closed comes back until its work is finished. | The outcome asked on 1 Dec 2026: no unfinished work is forgotten |
| `tj recover --open` | Reopens every session in scope whose tab stopped while open, whatever its work, except work already finished. Untracked sessions, such as a question asked in the primary checkout, come back too. | After a shutdown, a crash or a terminal that quit: your tabs as they were |
| `tj recover <session id>` | Reopens that one session in its recorded worktree, in the current terminal: a Claude session or a Codex thread, finished or untracked too. Works from any folder. | Picking one session up |
| `tj recover --list` | Lists the unfinished work in scope, each session with its ID, name, tab and work, grouped by project, and opens nothing. `--limit` and `--json` shape whichever form lists, `--list` or `--search`; without `--list` or `--search` they imply `--list`, `tj recover --limit 3` included; only alongside `--open` are they a usage error. | Seeing what the bare form would reopen |
| `tj recover --search TEXT` | Searches the text of the conversations in scope, finished and unknown too, and opens nothing. The switch builds it; 2k gives it the folder scope. | Finding an earlier conversation |

Both bulk forms leave out unknown sessions, subagents and sessions already running, so running both reopens each session once. A finished session is reopened only by `tj recover <session id>`.

**One session.**

- `tj recover <session id>` takes the argument as a session ID. When nothing matches, it says so and opens nothing.
- Tab names come with [#310](https://github.com/tjentic/tjentic/issues/310), which makes a session's name its tab title.

  The store has a title column for each launch, which only a handoff recipient fills today: Python's `workflows/recipient.py` passes `--title` to `sessions open`, and #330's Rust handoff keeps every behaviour of the [workflows page](../../docs/workflows/README.md#hand-off-a-task) ([§2.5 of #330's design](../rust-only/design.md#25-handoff)).

  `tj claude` and `tj codex` record none, so matching titles would find only recipients, and 2k matches IDs only. From #310 the ID is still tried first, then the name, and when several sessions have that name it lists them, with their IDs, and opens none.
- A session recorded before step 2i is tracked from then on ([L10](design.md#4-decisions)).
- A missing worktree is restored or recreated first, as in step 4 below.

**Checks for an update first.**

- Every form that reopens a session, the bare form, `--open` and `tj recover <session id>`, runs TJ's self-update check before it opens anything, so every tab finds `tj` current and no wait includes a build.

  A tab a bulk form opens runs `tj recover <session id>` with a hidden `--update-checked` option the parent passes, so it skips its own check, which its parent has just made.
- `--list` and `--search` open nothing and don't check.
- This supersedes the `tj recover --resume` row of the [self-update design's commands that check first](../self-update.md#21-commands-that-check-first), which stays as built.

**One cutover, at #330's switch.** The switch, not 2k, removes `--resume` from `tj claude`, `tj codex` and `tj recover`, and `tj recover`'s `--all` and `--project`, with no alias, so each is refused as an unknown option.

It makes `tj recover <session id>` the one way to resume and moves text search from the bare argument to `--search`, while bare `tj recover` still lists recent conversations ([§2.1 of #330's design](../rust-only/design.md#21-one-entry-who-is-calling), [R17](../rust-only/design.md#3-decisions)).

2k adds the L13 forms the switch doesn't: the bare form's reopening of unfinished work, which replaces that list, `--open`, `--list` and the folder scope. Whenever TJ shows how to reopen a session, it prints its ID: the hint under a list, a handoff's message and the command each reopened tab runs.

| Step | What `tj recover` does, in either bulk form | Why |
| --- | --- | --- |
| 1 | Finds the sessions in scope and groups them by repository, a repository being identified by its common Git folder, with sessions in no repository under "Other folders". Then it takes each repository's lock in turn: only one `tj recover` reopens a repository's sessions at a time, so no session opens twice. A repository whose lock another run holds is reported and skipped, and the others go on. `tj recover <session id>` works from any folder. | You asked for "at a repository's root"; Tommy widened that on 4 Dec 2026 to the current folder and below ([L13](design.md#4-decisions)). The checkout you call the root here, `~/projects/tjentic/tjentic`, is itself a linked worktree. |
| 2 | Asks the forge about each repository's sessions, not the "Other folders" group's, ([watching for it](tabs-and-work.md#3-watching-for-it)), for up to 10 seconds a repository. If it can't, it uses what it last knew for that repository and says so. `--list` does the same. | Work finished while the machine was off isn't reopened |
| 3 | Chooses each repository's sessions that the form reopens and that aren't open. It considers only `client` launches: a session is open while any of its `client` launches' TJ process is running, checked as a [lost launch](tabs-and-work.md#11-the-tab) is. A session whose launch from #330's baseline is unknown, neither running nor lost, isn't opened: the bulk forms report it, and `tj recover <session id>` refuses, saying it may still be running. A session with a running `wake` launch is reported as "wake turn running" and isn't opened; ended `wake` launches are ignored. Subagents are left out, and handoff recipients included. `tj handoff --successor` is gone, and TJ's fresh database holds no predecessor and successor pairs. | Subagents come back with their parent, through `resume_agent`. A session already running is never opened twice. |
| 4 | Checks each recorded worktree, a repository at a time, as `tj recover <session id>` does for its one session, by the conditions listed under this table | A session is never opened in another session's worktree or in the wrong folder, a failure the plan already records. Clients find a conversation by its folder, so it can't be opened in another one either. Switching branch in your own checkout is normal and changes nothing. |
| 5 | Opens every tab at once in the current Kitty window, grouped by project: `kitten @ --to $KITTY_LISTEN_ON launch --type=tab --match window_id:$KITTY_WINDOW_ID --cwd <worktree> --tab-title <title> --var tj_session=<session> --keep-focus --env <name>=<value>… -- <command>`, where the command carries TJ's hidden `--pause-on-error` and `--update-checked` options, and `--env` forwards `PATH`, `HOME` and every variable the Rust `tj` resolves its folders from, as [#330's design](../rust-only/design.md#21-one-entry-who-is-calling) lists them: `XDG_STATE_HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `LOCALAPPDATA`, `APPDATA`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, every one of them: a set one as `NAME=value`, and an unset one as bare `NAME`, which Kitty treats as removing it. So a reopened tab uses the same state and client folders, scratch ones in a test, as the `tj recover` that opened it, and never inherits Kitty's own value. First it checks that `kitten @ ls` lists that window. | Opening N sessions takes about one startup, not N. TJ Agents trusted inherited terminal variables without checking them. |
| 6 | Reports, grouped by project, a session as reopened only once its launch is confirmed, which the list under this table describes. It waits 30 seconds for that. A launch that ended before it was confirmed is reported as started, then exited after N seconds, with its ending, and its tab keeps the error on screen until a key is pressed. Any other launch is reported with what TJ saw. The self-update check ran before step 1, and each tab skips its own through `--update-checked`, so the wait never includes a build. | A tab that opened, a launch that bound, or a client that was spawned and then failed is not a session picked up |

**Step 4, each recorded worktree.** One line per condition; restoring in place comes with 2k's first pull requests, and recreating with 2j ([delivery](design.md#9-delivery)).

- **Opened as it is:** a folder under `.worktrees/` on a branch the session had there, either the one its last launch recorded when it bound, which no look overwrites, or one TJ saw it check out there itself (`session_branches`). A session that switched or created a branch in its own worktree therefore reopens on it.
- **Opened, the branch reported:** a checkout of yours belongs to no session, and is opened as recorded whatever branch it holds, with a changed branch reported. That is a primary checkout, or any linked checkout outside TJ's folders, such as `~/projects/tjentic/tjentic`.
- **A worktree TJ recreated** gets the strict rule too. A recreation uses the latest removal journal entry for that path, and records, in `session_branches`, the branch it recreated on, or its head as a detached commit when it recreated detached, only for the sessions that entry lists in `removal_sessions`.

  So a session whose path a later worktree served for another session isn't given that session's branch. It records nothing in `session_commits`, so the recreation isn't counted as anyone's work.

  Each of those sessions then opens there by the branch rule above, or the detached rule below, until another session moves it onto its own branch; after that they are refused.
- **A worktree in an old per-session `<checkout>.worktrees/` sibling folder** gets the strict rule `.worktrees/` gets: it opens only while it still holds the session's recorded branch, or is detached at a commit recorded for the session, as the next bullet records them, such as the journalled head 2j recreated it at.

  Otherwise `tj recover` reports "<path> now holds <branch>", or the commit when detached, and doesn't open it, so a session never opens in another session's worktree.
- **Detached, opened as it is:** a folder under `.worktrees/` with a detached `HEAD` at a commit the session had there, recorded as its branches are: when its launch bound, or when TJ saw it there (`session_branches`), or at a commit the session made (`session_commits`).

  When 2j recreates a worktree detached, it records that commit for the session the same way, so the next `tj recover` opens it again.
- **An operation in progress counts as its branch:** a worktree with a rebase, merge, cherry-pick or bisect in progress counts as being on the branch that operation is on, read from `rebase-merge/head-name` or `rebase-apply/head-name` in its Git folder, or from the operation's recorded `HEAD`.

  Its detached `HEAD` is then accepted if that branch is recorded for the session, and the operation is left as it was.
- **No record, opened as it is:** a session with no recorded branch or commit there, Unknown or recorded before 2i, opens its `.worktrees/` folder, or its old `<checkout>.worktrees/` sibling folder, as it is, and `tj recover` reports the branch it holds.

  If another session's records hold that folder on its current branch, step 4 refuses instead and names that session.
- **Not opened, reported:** a folder under `.worktrees/` that now holds a branch a session with records there never had, or any other detached `HEAD`, or that isn't a worktree of the repository any more.
- **Restored in place:** a missing worktree Git still registers comes back from that registration and its index, keeping its branch or detached `HEAD` and any rebase, and is then checked as if it had never gone. A restore is built beside the folder and renamed into place, so one cut off leaves no half-written worktree.

  TJ never removes a registration to recreate a worktree.
- **Restored after a stuck removal (2j):** a worktree left `Stuck`, partly deleted by Git and not yet restored, is restored first, as a sweep would: the missing tracked files come back at the journalled head, its Git link is repaired if gone, nothing is deleted, and `Removal::restored` records it `GitRefused`, an ordinary worktree.
- **Not restored, reported:** a registered one that is locked, whose index is mid-merge, or whose folder was moved with `mv` into `.worktrees/` or `<checkout>.worktrees/`, found by its `.git` file.
- **Recreated from the journal (2j):** a missing worktree TJ removed comes back at the same path ([L6](design.md#4-decisions)) from its journal's branch and head, fetching `refs/pull/<n>/head` if the commit is gone.

  If the journalled branch no longer exists, as after a merged removal deleted it, recreation creates it at the journalled head. Only if the branch's name now names another commit, as the default branch does after a later merge, is it recreated detached at the journalled head, the session opens there, and the report says so.

  Either way it records the branch or the detached head only for the sessions that entry lists, as [a worktree TJ recreated](#1-tj-recover) says.
- **Recreated from a branch (2j, and [#307](https://github.com/tjentic/tjentic/issues/307)):** any other missing worktree TJ recorded as a checkout of its repository comes from the branch of the most recent launch there, of any session, the local branch first and then the remote.

  If that branch now names another commit, it is reported and not opened. Otherwise it records that branch only for the session of that launch. It is an ordinary worktree, not recorded in `recreations`, and held to ordinary evidence.
- **Nothing made, reported:** a missing folder TJ has no record of as a checkout of its repository, as with a clone under `.worktrees/`, since TJ can't tell which repository it was; and one with nothing to recreate from. Until 2j, every missing worktree Git no longer registers is reported this way.
- **Always:** each worktree restored or recreated is reported, and TJ never moves an existing branch.

**Step 6, a confirmed launch.** The launch records two times, kept apart:

- **Spawned** (`client_started_at`): when the launcher started the client, after the standards check, Codex's `acquire` included.
- **Confirmed** (`client_confirmed_at`): written by the launcher only once the client has run a few seconds. Binding confirms nothing.
- A client that exits before then has its spawn time recorded with its ending, and is never confirmed.

The command each tab runs is `tj recover <session id>`, which starts the client through [#330](https://github.com/tjentic/tjentic/issues/330)'s launcher, and from steps 3b and 7 through each client's driver.

Outside Kitty, both bulk forms refuse and name what they found. They also refuse when `TMUX` is set, or when the window check fails: TJ trusts `KITTY_WINDOW_ID` only when `kitten @ ls` shows that window's process as an ancestor of the process asking, TJ's launcher or `tj recover` itself. Under tmux, screen or Zellij the multiplexer's server isn't under the window, so the check fails: then tmux's check decides if `TMUX` is set, and otherwise TJ can't tell. Given up: an editor's terminal inside the window counts as the window. tmux and Windows Terminal are a recorded gap.

---

## 2. Where a session's worktree and pull requests come from

From [step 3b](../core.md#step-3b-ending-finished-sessions-and-tjs-worktree-tool).

- **TJ's `worktree` tool** creates `.worktrees/<name>` on a new `<type>/<name>` branch from the freshly fetched default branch, or on an existing branch to continue its pull request, and records the session that called it as the worktree's starter, in it from then on.

  `dev:branching`'s location and naming rules thereby become TJ's code, as the [vision](../../VISION.md#3-principles) asks of deterministic work.
- **A session launched in a worktree under `.worktrees/`** is its starter if it is the first session there, from step 2i ([the work](tabs-and-work.md#12-the-work)).
- **TJ's `pull_request` tool** pushes the session's branch, checks the body, opens the pull request, links its item and records it for the session ([L12](design.md#4-decisions)).

  From then on `gh pr create` is disallowed in the clients, like `gh pr merge`, with the same gap: `gh api` gets round it, which the plan records with [#340](https://github.com/tjentic/tjentic/issues/340).
- **`git worktree add` is disallowed** in the clients, like `gh pr merge`. It is a guardrail, not a lock: `git -C` and scripts get round it, and the [plan](../../plans/migration/PLAN.md#full-control-of-claude-and-codex) records the gap, with [#339](https://github.com/tjentic/tjentic/issues/339) as its next step.
- **A worktree made by hand** has no starter until a session launches there, so it is removed only with merged evidence after a quiet hour, or unused after a quiet day. While it holds unpublished work, `tj status` lists it as belonging to no session.
- **The handoff** creates its recipient's worktree through the same operation, from step 3b. The recipient always gets a worktree of its own, never the sender's, whatever branch the sender's holds; today's handoff opens it in the sender's.

---

## 3. What you see

```text
~$ tj recover
tjentic/tjentic (~/projects/tjentic/tjentic)
  Asked GitHub about 5 sessions.
  Reopened      claude 7f3a…  docs/150-session-lifecycle    .worktrees/150-session-lifecycle
  Already open  codex  019d…  feature/61-self-update        .worktrees/core-step-2a
  Recreated     codex  01a2…  fix/42-resume-saved-sessions  .worktrees/fix-42-resume-saved-sessions
                from origin/fix/42-resume-saved-sessions; changes not committed before it was deleted are gone
  Not opened    claude 9c1e8d7f-6a5b-4c3d-2e1f-0a9b8c7d6e5f  its worktree and branch are both gone
  Finished      2 sessions whose pull requests merged while TJ wasn't running; their worktrees were removed
tj-agents/python (~/projects/tj-agents/python)
  Asked GitHub about 1 session.
  Reopened      codex  4e2f…  docs/12-imports               .worktrees/12-imports
tjentic/documentation-standards (~/projects/tjentic/documentation-standards)
  Skipped       another tj recover (pid 52110) is reopening this repository's sessions
```

```text
~/projects/tjentic/tjentic$ tj recover --open
tjentic/tjentic (~/projects/tjentic/tjentic)
  Asked GitHub about 7 sessions.
  Reopened      claude 3b9d…  main                          ~/projects/tjentic/tjentic        stopped while open: hangup
  Reopened      claude 7f3a…  docs/150-session-lifecycle    .worktrees/150-session-lifecycle  stopped while open: lost
  Left closed   codex  5d1c2b3a-4f5e-6d7c-8b9a-0f1e2d3c4b5a  you closed its tab at 14:02; tj recover reopens it, because its work is unfinished
```

```text
~/projects/tjentic/tjentic$ tj recover --list
Unfinished work
tjentic/tjentic (~/projects/tjentic/tjentic)
  Asked GitHub about 5 sessions.
  claude 7f3a2c1e-5b9d-4e0a-8c6f-2d1b3a4e5f60  150-session-lifecycle  running             pull request https://github.com/tjentic/tjentic/pull/151 open
  codex  01a2b3c4-d5e6-7f80-9a1b-2c3d4e5f6a7b  42-resume-saved        you closed its tab  2 commits not pushed; its worktree is gone and comes back when reopened
Reopen one with: tj recover SESSION_ID
```

From #310:

```text
$ tj recover lanes-docs
2 sessions are named lanes-docs. Reopen one by its ID:
  claude 9c1e8d7f-6a5b-4c3d-2e1f-0a9b8c7d6e5f  .worktrees/lanes-docs        stopped while open
  codex  5d1c2b3a-4f5e-6d7c-8b9a-0f1e2d3c4b5a  .worktrees/lanes-docs-codex  finished
```

`tj status` is [#318](https://github.com/tjentic/tjentic/issues/318)'s command, and #318 owns its output, as [its design](https://github.com/tjentic/tjentic/blob/e8a96f05c6e819f98944119394d12b9f0e2f88ec/designs/tj-status/design.md) on draft [#328](https://github.com/tjentic/tjentic/pull/328) shows it.

The session lifecycle gives it records: each session's work and outcome, with what recorded it, what was left and its last message, `sessions.last_message`, from 2i; each kept worktree's reason and each removal's state, from 2j; and each item whose sessions have all finished.

Where the two designs disagreed, #318 settled it ([open questions](design.md#8-open-questions)).
