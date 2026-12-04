# Open and recover sessions

## Install TJentic

Install uv, Git, Python 3.12 or newer, and the native CLI you intend to use (`claude` or `codex`). The install builds the bundled Rust listener, so it also needs Cargo and a C compiler.

```sh
uv tool install git+https://github.com/tjentic/tjentic.git@main
```

This install follows `main` and keeps itself current, as [Keep TJentic current](#keep-tjentic-current) says. An install from a folder (`uv tool install .`) or from a wheel isn't kept current. To try the command directly from a checkout, run `uv run --locked tj --help`.

## Open a session

From your project directory, run `tj claude` for Claude Code or `tj codex` for Codex. The launcher uses that host's executable on your PATH, account and settings. If your project selects contributor plugins, install and check them for the host you plan to use. [Set up contributor plugins](../project-standards/README.md)

To resume a **known session ID**, run `tj claude --resume SESSION_UUID` or `tj codex --resume SESSION_UUID` from any directory. Replace `SESSION_UUID` with the conversation's UUID. TJ opens it in the directory its host recorded, with TJ's workflow tools and the project's selected standards.

## Keep TJentic current

Before a command that starts a session or writes plugin settings, `tj` compares the commit it was built from with the commit its branch names now, using `git ls-remote` at the URL it was installed from. The commands are `tj claude`, `tj codex`, `tj recover --resume`, `tj handoff` with a task, `--retry` or `--to`, `tj workflow` apart from `status`, and `tj plugins update` apart from `--dry-run`. Other commands never check.

If the build is behind, `tj` copies the workflow database, has uv rebuild it from the branch, and replaces itself with the new build, which starts the session in the same terminal. A build takes about 30 seconds when only TJ's code changed and up to 3 minutes the first time. uv's build folders live under `~/.cache/tjentic` (`$XDG_CACHE_HOME/tjentic`), and clearing them costs one cold build. Press Ctrl-C to stop an update; nothing starts, and the next command tries again. A PR listener still running the old build hands over to the new one.

The copy is `workflows.sqlite3.<time>.<commit>.bak` beside the database, named for the build that wrote the data. `tj` keeps the three newest. A copy that fails stops the update.

`tj` starts nothing, and says why and what to do, when it can't check or update: the network is down, the branch is gone, `uv` or `git` isn't on PATH, the build failed, uv changed nothing, or a uv tool didn't install it. On Windows it refuses a build that is behind and prints the command to run once every `tj` and `tj-listener` is closed. At a plain shell the message adds that `claude` and `codex` still run on their own. Inside a Claude or Codex session it tells the agent to report the refusal instead.

Some builds start with a one-line notice, because none follows a branch: an install from a folder or wheel, one with no install record, and one pinned to a commit. A checkout run in place, such as `uv run tj`, starts as it is.

To roll back, close every `tj` tab, stop the PR listener with `pkill -f 'tj-liste[n]er.*serve'`, and install the earlier build pinned to its commit:

```sh
uv tool install --force 'git+https://github.com/tjentic/tjentic.git@COMMIT'
```

Delete `workflows.sqlite3-journal` if it exists, then copy the newest `.bak` for that commit over `workflows.sqlite3`. Anything written after the copy is lost. A pinned build isn't updated: install from `@main` to follow the branch again.

## Find a past conversation

Use `tj recover` to list Claude Code and Codex conversations or search their text, including conversations you started with plain `claude` or `codex`. When you know the exact UUID, resume it from any directory.

```sh
tj recover
tj recover "the phrase you remember"
tj recover --all "the phrase you remember"
tj recover --resume SESSION_UUID
```

From a Git checkout, the default listing includes conversations from its registered worktrees and their subdirectories, but not from a repository nested inside them. Outside Git it uses the current directory. Use `--all` to search other projects, `--limit N` for more results, and `--json` for scripts. Each result shows its provider, session ID and recorded directory. `[directory missing]` marks a deleted worktree. `[interrupted]` marks a session whose TJ terminal stopped without exiting, for example when the computer shut down. A conversation linked to a tracker item shows that item.

Claude conversations are read from your Claude profile (`CLAUDE_CONFIG_DIR`, normally `~/.claude`). Codex conversations come from Codex's own history service for the current account, so archived sessions are not listed. [Codex thread listing and search](https://github.com/openai/codex/blob/3d86e43b075adeba2193ec5c22ac92f55afd82e6/codex-rs/app-server/README.md#local-history-by-account)

`tj recover --resume` opens the session through the same launcher as `tj claude` and `tj codex`, so the resumed host has TJ's workflow tools and handoff instructions and receives the project's selected standards. It refuses, without starting anything, when:

- the recorded directory no longer exists;
- another TJ terminal still has the session open;
- Claude still has the session open in a process outside TJ;
- Codex reports an active writer. Close any terminal using the session and retry. Codex's app-server daemon can retain a thread after its last terminal closes. If that happens, finish other Codex work, run `codex app-server daemon stop`, then retry the same session ID. An ordinary reboot also releases the writer.

TJ does not change your hosts' trust settings. Each host applies its own decision when the session opens: Claude Code 2.1.332 resumed without asking in a directory whose trust had been revoked, and Codex 0.172.0's own `codex resume` re-trusted the directory, with or without TJ.

Recovery was verified on Arch Linux with Codex 0.172.0 and Claude Code 2.1.332 from an installed wheel, after stopping every TJ, Claude and Codex process. Native recovery on Windows remains unverified; its automated tests run in CI.

## Link a session to a tracker item

A session and a tracker item each exist on their own. Link them, with an optional role, when the work belongs together. One session can work on several items, and one item can have several sessions.

```sh
tj sessions link --session claude:SESSION_UUID --item https://github.com/OWNER/REPO/issues/42 --role reviewer
tj sessions show claude:SESSION_UUID
tj sessions linked --item https://github.com/OWNER/REPO/issues/42
tj sessions items
```

An item is a GitHub or Azure Boards URL, any other absolute URL, or `provider:scope:id`. A bare `42` is refused because a repository's Git remote does not decide its tracker.

## How a TJ terminal's ending is recorded

When a `tj claude`, `tj codex` or `tj recover --resume` terminal ends, TJ records how, and `tj sessions show` reports it as the session's `end_reason`:

| Ending | When |
| --- | --- |
| `quit` | The client exited with status 0 and its terminal didn't hang up. |
| `tab-closed` | The launch's own terminal hung up, and TJ confirmed that only the tab closed (below). |
| `hangup` | TJ's launcher received a hang-up signal, or its terminal hung up, and TJ couldn't confirm that only the tab closed. |
| `terminated` | TJ's launcher received a terminate signal, such as `SIGTERM`, first. |
| `crashed` | The client exited with a non-zero status or was killed by a signal, and the terminal didn't hang up. |
| `not-started` | TJ refused the launch, or the client couldn't start. |

A hang-up counts as a closed tab only on Linux, and only when all of these hold:

- the launch's own terminal reports the hang-up. A hang-up signal alone isn't enough: a crashed shell, or `kill -HUP` on the launcher, sends one while the tab stays open;
- the terminal program is Kitty, the one terminal TJ supports, found as the parent of the shell in the tab, and it still runs 3 seconds after the hang-up. TJ waits those 3 seconds before recording the ending, writing nothing to the terminal. In any other terminal, or when TJ can't read that parent, a hang-up is `hangup`: the parent can be a helper that outlives the terminal, such as `flatpak-session-helper` or the systemd behind `systemd-run --pty`;
- logind says the system isn't preparing to shut down and your login session isn't closing;
- `systemctl is-system-running` doesn't say the system is stopping.

TJ asks logind through `busctl` and systemd through `systemctl`, allowing each one second. When either command is missing, fails or takes longer, TJ can't confirm, and the ending is `hangup`. Quitting the terminal program, logging out and shutting down therefore record `hangup` or `terminated`, never `tab-closed`. While TJ waits, the session is still open, so resuming it straight after closing its tab is refused as already open; try again a few seconds later. On macOS every hang-up is `hangup`. On Windows TJ watches no terminal and gets no hang-up: closing a console records `terminated` when the launcher receives the console's break signal first, otherwise `quit` or `crashed` by the client's exit status, and nothing at all when Windows ends the launcher before it can record.

A tab is closed when you quit the client or closed its tab, and **stopped while open** when it ended any other way: a hang-up TJ couldn't confirm, a terminate signal, a crash, or a launcher that disappeared without recording anything, as at a power cut. A stopped tab still held your work when it stopped. A launch whose ending is `closed`, which TJ builds before schema version 8 recorded for every ending, has an unknown tab.

## See which sessions' work is finished

TJ records whether each session's work is finished, apart from whether its tab is open. A session has work once it starts a worktree under `.worktrees/`, commits in one, has a linked item or has a pull request of its own. Its work finishes when:

- its pull requests are all merged or closed, at least one merged, and nothing of its work is left anywhere else;
- with no pull request, each of its linked GitHub issues was seen open by a `status` after it was linked, and has closed since, and nothing is left. An issue linked when it was already closed, or that closed before any `status` saw it open, doesn't finish it until it is reopened and closed again; or
- you declare it finished.

A pull request is a session's when `watch_pull_request` recorded it, or when its head carries a commit the session made in its worktree while it was the only session there, from a branch it had checked out there, that the pull request's base didn't already hold. Nothing is left when no pull request of its is open, every commit of its that a branch still reaches is merged, the worktree it was last in has no changes and a merged `HEAD`, and, in a checkout outside `.worktrees/` such as your primary one, every commit it made there alone is on a remote and no change it made there alone is still there. A worktree made again at the same path is a new worktree: the sessions of the old one were never in it.

TJ dates the changes in a checkout outside `.worktrees/` by snapshots, taken when a launch there starts, binds or ends and at every `status`. A change counts against a session only when the session was there alone from the snapshot before the one that first saw it until that one. A change you make there while no session runs is yours.

Some facts leave the work unfinished as unknown, which `status` lists, because TJ can't prove that nothing is left:

- a checkout of the repository the session was in that Git can't read;
- a pull request GitHub has no record of, such as a mistyped watched number;
- a pull request, or a watched one, in another GitHub repository, and a commit in another repository's checkout that a branch still reaches. `status` reads one repository;
- a branch with more pull requests than GitHub lists in one answer, 100, since one of them could be the session's.

An unknown fact never makes finished work unfinished. New work does: a commit, a change or a pull request a finished session gains after it finished, whenever it runs again.

```sh
tj-listener status
tj-listener finish claude:SESSION_UUID --summary "Answered the question; nothing to change"
```

`status` reads the current folder's repository: each checkout a session ran in, then GitHub in one request through your `gh`. It records what is new, then lists the finished sessions with how they finished, the unfinished ones with what is left, and open issues whose sessions have all finished. If GitHub can't be asked, nothing finishes and it says why. `finish` records your declaration without checking anything left. If the look it makes first finds the session already finished, by its merge or its item, it says so and records that instead, without your summary. Until TJ ends finished sessions, both only record: the session keeps running, and its worktree stays.

## When the session database changes

TJ keeps sessions, tracker links and managed launches in its workflow database. When a new TJ build changes that database, its first run copies the old one beside it as `workflows.sqlite3.vN.bak`, where N is the old schema version. From version 7 on, TJ then upgrades the database in place and keeps its records. The upgrade marks every launch with no recorded ending as belonging to the cutover, whether its launcher still runs or was killed without recording one: however it ends, it counts as stopped while open. A session whose current launch is one of these has untracked work; every other session has unknown work.

A database older than version 7 is replaced instead: TJ starts a new, empty one. Your conversations stay in Claude's and Codex's own history, so `tj recover` still finds them. Tracker links, pull-request waits, reports, undelivered messages, workflow items and handoffs stay only in the copy. The one exception is a database that holds only the tables TJ's Python side creates first: TJ copies it the same way but builds its own tables beside them, so its workflow items and handoffs stay and the rest start empty. To return to the previous TJ build, install it and restore that copy.
