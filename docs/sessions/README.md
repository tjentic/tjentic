# Open and recover sessions

On the `rust-only` branch, which is rebuilding TJ in Rust, this page is rewritten stage by stage. It gives the store, `store.sqlite3`, and the commands as this branch builds them, and describes the rest as the `tj` installed from `main` does it; [how TJentic is built](../architecture/README.md) says what this branch's `tj` has so far.

## Install TJentic

Install Git and the native CLI you intend to use (`claude` or `codex`), and TJentic from `main`, which needs uv and Python 3.12 or newer, and Cargo and a C compiler to build its bundled Rust listener:

```sh
uv tool install git+https://github.com/tjentic/tjentic.git@main
```

The `rust-only` branch has no Python and no installer yet; stage 8 of the [Rust-only switch](../../designs/rust-only/design.md) builds one. To try its `tj` from a checkout, which needs Cargo and a C compiler, run `cargo run --locked -- --help`, with TJ's folders pointed at scratch folders as the [contributor instructions](../../AGENTS.md#verify-a-contribution) say. It doesn't launch sessions yet.

## Open a session

From your project directory, run `tj claude` for Claude Code or `tj codex` for Codex. The launcher uses that host's executable on your PATH, account and settings. If your project selects contributor plugins, install and check them for the host you plan to use. [Set up contributor plugins](../project-standards/README.md)

To resume a **known session ID**, run `tj claude --resume SESSION_UUID` or `tj codex --resume SESSION_UUID` from any directory. Replace `SESSION_UUID` with the conversation's UUID. TJ opens it in the directory its host recorded, with TJ's workflow tools and the project's selected standards.

## Session names

A handoff opens a Kitty tab with a [title](../workflows/README.md#hand-off-a-task), and TJ gives the session in it that exact name. Claude Code shows it in its prompt box and session picker, and other sessions list and message it by that name. Codex stores it as the thread's name. TJ records the name, so resuming the session through TJ gives it again, replacing a name you set in the client since.

TJ titles no tab for `tj claude` or `tj codex`, so a session started that way keeps the name its client gives it.

## Keep TJentic current

This section describes the build installed from `main`. Before a command that starts a session or writes plugin settings, `tj` compares the commit it was built from with the commit its branch names now, using `git ls-remote` at the URL it was installed from. The commands are `tj claude`, `tj codex`, `tj recover --resume`, `tj handoff` with a task, `--retry` or `--to`, `tj workflow` apart from `status`, and `tj plugins update` apart from `--dry-run`. Other commands never check.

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
tj recover "the phrase you remember"
tj recover --all "the phrase you remember"
tj recover --resume SESSION_UUID
```

From a Git checkout, the default listing includes conversations from its registered worktrees and their subdirectories, but not from a repository nested inside them. Outside Git it uses the current directory. Use `--all` to search other projects, `--limit N` for more results, and `--json` for scripts. Each result shows its provider, session ID and recorded directory. `[directory missing]` marks a deleted worktree. `[interrupted]` marks a session whose TJ terminal stopped without exiting, for example when the computer shut down. A conversation linked to a tracker item shows that item.

A `tj` built from the `rust-only` branch lists with `tj recover` and searches with `tj recover --search "the phrase you remember"`. From a Git checkout it lists the project's conversations, as above; outside Git, those in the current folder and every folder under it, so run it from your home folder to search every project. `--all`, `--resume` and a bare search phrase are refused. It can't resume a session yet: `tj recover SESSION_UUID` will, finding the session's client and recorded folder itself. Its `tj sessions` commands print tables, not JSON.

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

## When the store is reset

A `tj` built from the `rust-only` branch keeps sessions, tracker links, managed launches, worktree claims, items, handoffs, waits, messages and reports in its store, `store.sqlite3` in TJ's state folder. While the store's schema is in development, TJ never upgrades it. The first run of a build with a new baseline copies the store beside it as `store.sqlite3.<version>.<time>.bak`, where the version is the old baseline's, records a report naming the copy, and starts a new, empty one. It waits until no other TJ process has the store open, and gives up after 10 seconds, saying so. A build refuses a store a newer build wrote, naming its version. Your conversations stay in Claude's and Codex's own history, so `tj recover` still finds them. Everything else stays only in the copy. To return to the previous TJ build, install it and restore that copy. TJ never opens the Python build's `workflows.sqlite3`.
