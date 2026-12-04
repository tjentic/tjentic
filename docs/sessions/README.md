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

Before a command that starts a session or writes plugin settings, `tj` compares the commit it was built from with the commit its branch names now, using `git ls-remote` at the URL it was installed from. The commands are `tj claude`, `tj codex`, `tj recover --resume`, `tj recover --open`, `tj handoff` with a task, `--retry` or `--to`, `tj workflow` apart from `status`, and `tj plugins update` apart from `--dry-run`. Other commands never check.

If the build is behind, `tj` copies the workflow database, has uv rebuild it from the branch, and replaces itself with the new build, which starts the session in the same terminal. A build takes about 30 seconds when only TJ's code changed and up to 3 minutes the first time. uv's build folders live under `~/.cache/tjentic` (`$XDG_CACHE_HOME/tjentic`), and clearing them costs one cold build. Press Ctrl-C to stop an update; nothing starts, and the next command tries again. A background runtime still running the old build retires when the next session connects and finds its program replaced, and that session starts the new build's runtime; until a session connects, the old one keeps polling.

The copy is `workflows.sqlite3.<time>.<commit>.bak` beside the database, named for the build that wrote the data. `tj` keeps the three newest. A copy that fails stops the update.

`tj` starts nothing, and says why and what to do, when it can't check or update: the network is down, the branch is gone, `uv` or `git` isn't on PATH, the build failed, uv changed nothing, or a uv tool didn't install it. On Windows it refuses a build that is behind and prints the command to run once every `tj` and `tj-listener` is closed. At a plain shell the message adds that `claude` and `codex` still run on their own. Inside a Claude or Codex session it tells the agent to report the refusal instead.

Some builds start with a one-line notice, because none follows a branch: an install from a folder or wheel, one with no install record, and one pinned to a commit. A checkout run in place, such as `uv run tj`, starts as it is.

To roll back, close every `tj` tab, stop the background runtime with `pkill -f 'tj-liste[n]er.*(runtime|serve)'`, or on Windows, once no `tj review` is running, `taskkill /IM tj-listener.exe /F`, which stops every `tj-listener` since Windows can't replace a running one, and install the earlier build pinned to its commit:

```sh
uv tool install --force 'git+https://github.com/tjentic/tjentic.git@COMMIT'
```

Delete `workflows.sqlite3-journal` if it exists, then copy the newest `.bak` for that commit over `workflows.sqlite3`. Anything written after the copy is lost. A pinned build isn't updated: install from `@main` to follow the branch again.

## Find a past conversation

Use `tj recover` to list Claude Code and Codex conversations or search their text, including conversations you started with plain `claude` or `codex`. When you know the exact UUID, resume it from any directory.

```sh
tj recover
tj recover --list
tj recover "the phrase you remember"
tj recover --all "the phrase you remember"
tj recover --resume SESSION_UUID
```

`tj recover --list` lists as plain `tj recover` does, and `--limit`, `--all` and `--json` list too: none of them reopens a session. From a Git checkout, the default listing includes conversations from its registered worktrees and their subdirectories, but not from a repository nested inside them. Outside Git it uses the current directory. Use `--all` to search other projects, `--limit N` for more results, and `--json` for scripts. Each result shows its provider, session ID and recorded directory. `[directory missing]` marks a deleted worktree. `[interrupted]` marks a session whose TJ terminal stopped without exiting, for example when the computer shut down. A conversation linked to a tracker item shows that item.

Claude conversations are read from your Claude profile (`CLAUDE_CONFIG_DIR`, normally `~/.claude`). Codex conversations come from Codex's own history service for the current account, so archived sessions are not listed. [Codex thread listing and search](https://github.com/openai/codex/blob/3d86e43b075adeba2193ec5c22ac92f55afd82e6/codex-rs/app-server/README.md#local-history-by-account)

`tj recover --resume` opens the session through the same launcher as `tj claude` and `tj codex`, so the resumed host has TJ's workflow tools and handoff instructions and receives the project's selected standards. It refuses, without starting anything, when:

- the recorded directory no longer exists;
- another TJ terminal still has the session open;
- Claude still has the session open in a process outside TJ;
- Codex reports an active writer. Close any terminal using the session and retry. Codex's app-server daemon can retain a thread after its last terminal closes. If that happens, finish other Codex work, run `codex app-server daemon stop`, then retry the same session ID. An ordinary reboot also releases the writer.

TJ does not change your hosts' trust settings. Each host applies its own decision when the session opens: Claude Code 2.1.332 resumed without asking in a directory whose trust had been revoked, and Codex 0.172.0's own `codex resume` re-trusted the directory, with or without TJ.

Recovery was verified on Arch Linux with Codex 0.172.0 and Claude Code 2.1.332 from an installed wheel, after stopping every TJ, Claude and Codex process. Native recovery on Windows remains unverified; its automated tests run in CI.

## Reopen what was open

After a shutdown, a crash or a terminal that quit, run `tj recover --open` in any checkout of the repository, from inside a Kitty window.

```sh
tj recover --open
```

It reopens, all at once in new tabs of that window, every session of the repository whose last tab stopped while it was open: its terminal hung up, TJ's process was terminated, the client crashed, or the process is gone with nothing recorded. A tab you closed or quit, a session TJ ended, a subagent, a session whose work is finished, and a session already open stay as they are. A session whose work is unknown, as one recorded before TJ tracked work, is tracked once a resume's client starts, and is reopened from then on; a resume that never started its client changes nothing. The command lists the sessions it found already open, and names other repositories that may have sessions to reopen, once each, by their main checkout or else their first worktree, counted from TJ's records alone without asking their hosts, including an independent repository cloned under `.worktrees/`. A session's folder belongs to this repository when it is there and its Git folder is this repository's, as for a worktree, a submodule or a checkout whose Git folder is elsewhere. A folder that is gone belongs to it if Git registered a worktree there, or it was in `<checkout>/.worktrees/` or `<checkout>.worktrees/`, which also says which other repository a deleted worktree was in. A new `tj codex` session is recorded against its launch only when its terminal exits normally, so one that was open at a shutdown or a crash is neither reopened nor listed.

A session that a process outside TJ has open is listed as already open. A session is listed as `nothing to resume` and not opened when the host no longer holds its conversation, which is a Claude transcript with at least one turn or the rollout of the recorded Codex thread, as when its `tj claude` terminal stopped before the first prompt. That is not a failure, and the next run says the same; resume it by hand with `tj recover --resume` if you want to try again. A launch that ended before its client started, as when a shutdown cut off a reopen, counts for nothing: the session is as it was, and the next run reopens it.

Each tab opens in the session's recorded folder and runs `tj recover --resume SESSION_UUID`, with the same state and client folders as the `tj recover --open` that opened it (`PATH`, `CODEX_HOME`, `CLAUDE_CONFIG_DIR`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `LOCALAPPDATA` and `APPDATA`); one that the opening TJ doesn't have is removed from the tab, so Kitty's own value never stands in for it. Before it opens any tab, `tj recover --open` runs the same update check as `tj recover --resume`, so no tab waits for a build. A session counts as reopened only once its launcher has recorded that the client started: the client has run for 3 seconds without exiting, after the standards check and, for Codex, after it took the session, and all within 30 seconds. A launch that binds the session and then fails, as Codex does when it already holds the session, is reported as not opened with what TJ saw, and so is one whose client exits before that confirmation: TJ says it started, then exited after so many seconds, from when the launch was recorded to when the launcher saw the client exit, and how it ended. A client that ran those seconds counts as reopened, whatever happened to it after. A client that was never started, as when the standards check failed, never started. Each exits the command with an error. If recording the start fails, the session keeps running, but TJ cannot see that it started, so `tj recover --open` reports it as not opened, because its client had not started in time, and exits with an error: look at the new tab before resuming that session again. A tab keeps what it shows on screen until you press a key when its client exits with an error, exits before it was confirmed running even if it quit cleanly, or anything else fails.

TJ checks each session's worktree and directory first:

- A worktree that is gone is brought back once for all the sessions that ran in its folder, where Git still registers it. TJ never removes a registration, and makes nothing where the folder that would hold it is missing, which may be a drive that is not mounted.
  - **Git still registers it.** Its files are written from the worktree's own index into `<folder>.tj-restoring`, its `.git` file last, written in the form the registration has, relative or absolute, and that is moved to the folder once Git finds it as that worktree, so a run that is cut off leaves only the sibling, never half a worktree where one is looked for, and the next restore of that folder deletes the sibling first. Git's registration is kept, so the folder holds the branch or detached `HEAD` it held when it was deleted, and any rebase state. Files that were staged return; changes that were never staged are gone. It is then judged as a folder that was never deleted: a branch the session never had there, or a detached `HEAD`, refuses it, and TJ never puts it back on the recorded branch. A registration that is locked, or whose index holds unmerged entries from a merge or rebase that stopped on a conflict, is refused and left as it is. If a step fails, what TJ made is removed and the registration is untouched.
  - **It was moved by hand.** If a folder in the repository's `.worktrees/` or a `<checkout>.worktrees/` folder holds a `.git` file that names the registration, as after `mv .worktrees/a .worktrees/b`, TJ writes nothing at the old path and reports "it was moved to the new path: run `git worktree repair` there". A move to anywhere else can't be detected, and the old path is restored as though it had been deleted.
  - **Git no longer registers it.** TJ reports that Git no longer registers it, so it can't restore it, with the session, and opens no tab. It does not make the folder again, because nothing records which repository a forgotten folder belonged to.
  - It is looked for only where Git registered a worktree of this repository, or in or below the repository's `.worktrees/` or a registered checkout's `<checkout>.worktrees/` folder; any other missing folder, such as a deleted nested repository, is no session of this repository's, and nothing is said of it. TJ says what it did.
- The directory the session ran in, below the worktree's root, must be there too. If it is not, TJ reports that and opens no tab, even when it made the worktree again.
- The branch TJ holds for a session is the one the most recent launch whose client started recorded when it bound. A launch's client counts as started unless it ended `not-started`, which covers launches from before TJ recorded the start and launches lost in a crash with no ending. When that launch recorded no branch, as on a detached `HEAD`, the session has no recorded branch; an older launch's branch, or that of a launch whose client never started, is not used.
- A folder under `.worktrees/` that is no worktree of the repository now, or holds a branch the session never had there, is reported and not opened. TJ knows only the branch a launch bound on: it does not yet record the branches a session switches to, so a session that switched branch under `.worktrees/` is refused.
- When no branch was recorded for the session, a folder under `.worktrees/` opens as it is, with a line saying no branch was recorded.
- A folder elsewhere, such as the primary checkout, opens as recorded, and a changed branch is reported.

A session whose worktree was removed on purpose, so Git no longer registers it, or whose folder holds a branch it never had there, is listed as not opened with its reason and its session ID. That is not a failure: the command exits with status 0 if everything else reopened. Nothing dismisses such a session yet.

A folder under `<checkout>.worktrees/`, where worktrees were once made, is checked exactly as one under `.worktrees/`, and so is a session that ran below one. Only one `tj recover --open` runs for a repository at a time, under a lock file in its Git folder (`tj-recover.lock`), and a second says another is running and opens nothing.

A session whose folder is there and that Git refuses, as for a repository it will not trust, or a worktree whose registration is gone, is listed as not opened with its session, its folder and Git's own message, and that is a failure.

Whatever TJ did to a session's folder is reported, whether or not its tab then opened or was picked up, and Ctrl-C, or a terminate or hangup, stops it from restoring more folders or opening more tabs, and it prints what it knew and exits with status 130. `tj` leaves Ctrl-C to the program that does the work, and Git, Kitty and Codex run in process groups of their own, so a terminal's Ctrl-C reaches only the program that decides, and a restore is not left half-way. A listener that a signal killed makes `tj` exit with 128 and the signal's number.

Outside Kitty, or when `KITTY_WINDOW_ID` names a window Kitty doesn't list, it opens nothing, lists the stopped sessions it found with their folders, and says what is wrong with the terminal. tmux and Windows Terminal are not supported yet.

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

When a `tj claude`, `tj codex` or `tj recover --resume` terminal ends, TJ records how, and `tj sessions show` reports it as the session's `end_reason`. One case gets no session record yet: a new `tj codex` conversation whose tab closed, hung up or was terminated before TJ bound it, because TJ finds a new Codex conversation only after Codex exits ([#286](https://github.com/tjentic/tjentic/issues/286)). Its launch keeps the ending, but no session shows it.

| Ending | When |
| --- | --- |
| `quit` | The client exited with status 0 and its terminal didn't hang up. |
| `tab-closed` | The launch's own terminal hung up, and TJ confirmed that only the tab closed (below). |
| `hangup` | TJ's launcher received a hang-up signal, or its terminal hung up, and TJ couldn't confirm that only the tab closed. |
| `terminated` | TJ's launcher received a terminate signal, such as `SIGTERM`, or a Ctrl+C, before the client exited on its own, or after a hang-up before TJ recorded the ending, its 3-second wait included. A Ctrl+C reaches the client too, so this holds even when the client exits of it first. Also when TJ stopped the client itself after an error, such as a handoff that couldn't be assigned, while the client still ran. |
| `crashed` | The client exited on its own with a non-zero status, or was killed by a signal TJ didn't send, and the terminal didn't hang up. |
| `not-started` | TJ refused the launch, the client couldn't start, or a hang-up, a terminate signal or a Ctrl+C reached TJ before the client started. |

A hang-up counts as a closed tab only on Linux, and only when all of these hold:

- the launch's own terminal reports the hang-up. A hang-up signal alone isn't enough: a crashed shell, or `kill -HUP` on the launcher, sends one while the tab stays open;
- the terminal program is Kitty, the one terminal TJ supports, found as the parent of the shell in the tab, and it still runs 3 seconds after the hang-up. TJ waits those 3 seconds before recording the ending, writing nothing to the terminal. In any other terminal, or when TJ can't read that parent, a hang-up is `hangup`: the parent can be a helper that outlives the terminal, such as `flatpak-session-helper` or the systemd behind `systemd-run --pty`;
- logind says the system isn't preparing to shut down and your login session isn't closing;
- `systemctl is-system-running` doesn't say the system is stopping.

TJ asks logind through `busctl` and systemd through `systemctl`, allowing each one second. When either command is missing, fails or takes longer, TJ can't confirm, and the ending is `hangup`. Quitting the terminal program, logging out and shutting down therefore record `hangup` or `terminated`, never `tab-closed`. Closing Kitty's last tab records `hangup` too, because Kitty quits with it, so that session counts as stopped while open. While TJ waits, the session is still open, so resuming it straight after closing its tab is refused as already open; try again a few seconds later. A Ctrl+C while TJ waits doesn't stop it, and TJ records the ending from a process of its own, so neither a Ctrl+C nor closing the tab while it does stops the recording. On macOS TJ watches the launch's terminal too, but doesn't look for the terminal program, so every hang-up is `hangup`, including one the client answers by exiting with status 0. TJ tells that the terminal hung up by asking it for its settings, which a hung-up terminal refuses; on Linux it also polls the terminal. The macOS behaviour follows from how macOS revokes a closed terminal and hasn't been run on a Mac. On Windows TJ watches no terminal and gets no hang-up: closing a console records `terminated` when the launcher receives the console's break signal first, otherwise `quit` or `crashed` by the client's exit status, and nothing at all when Windows ends the launcher before it can record.

A tab is closed when you quit the client or closed its tab, and **stopped while open** when it ended any other way: a hang-up TJ couldn't confirm, a terminate signal, a crash, or a launcher that disappeared without recording anything, as at a power cut. A stopped tab still held your work when it stopped. A launch whose ending is `closed`, which TJ builds before schema version 8 recorded for every ending, has an unknown tab, unless it belongs to the upgrade's cutover (below): a cutover launch stopped while open however it ended, `closed` included.

## When the session database changes

TJ keeps sessions, tracker links and managed launches in its workflow database. When a new TJ build changes that database, its first run copies the old one beside it as `workflows.sqlite3.vN.bak`, where N is the old schema version. From version 7 on, TJ then upgrades the database in place and keeps its records, except worktree claims. The upgrade to version 8 retires claims and the `tj-listener sessions claim`, `release` and `claims` commands, so the claims remain only in `workflows.sqlite3.v7.bak`. The upgrade marks every launch with no recorded ending as belonging to the cutover, whether its launcher still runs or was killed without recording one: however it ends, it counts as stopped while open. A session whose current launch is one of these has untracked work; every other session has unknown work.

### When the session database is replaced

A database older than version 7 is replaced instead: TJ starts a new, empty one. Your conversations stay in Claude's and Codex's own history, so `tj recover` still finds them. Tracker links, pull-request waits, reports, undelivered messages, workflow items and handoffs stay only in the copy. The one exception is a database that holds only the tables TJ's Python side creates first: TJ copies it the same way but builds its own tables beside them, so its workflow items and handoffs stay and the rest start empty. To return to the previous TJ build, install it and restore that copy.
