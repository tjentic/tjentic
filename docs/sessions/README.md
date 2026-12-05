# Open and recover sessions

On the `rust-only` branch, which is rebuilding TJ in Rust, this page is rewritten stage by stage. It gives the store, `store.sqlite3`, and the commands as this branch builds them, and describes the rest as the `tj` installed from `main` does it; [how TJentic is built](../architecture/README.md) says what this branch's `tj` has so far.

## Install TJentic

Install Git and the native CLI you intend to use (`claude` or `codex`). On Windows, also install the MSVC build tools; the installer names the `winget` command when they're missing. Then run the installer from a clone of this repository:

```sh
./install.sh            # Linux and macOS
.\install.ps1           # Windows
```

It builds `tj` from `main` with Cargo, using the toolchain `main` pins through rustup, or any Cargo at or above the crate's `rust-version`, and installs rustup's minimal profile when there is neither. The build uses `--locked`, so it gets the dependencies CI tested, and keeps its files under TJ's cache folder (`$XDG_CACHE_HOME/tjentic/build`, normally `~/.cache/tjentic/build`, or `%LOCALAPPDATA%\tjentic\cache\build` on Windows) rather than a small `/tmp`. It puts Cargo's `bin` folder on `PATH` for new shells, removes a Python `tj` that uv installed once the new one runs, and checks that `tj --version` names the commit it built. `--branch NAME` follows another branch, `--commit COMMIT` pins one commit, given in full, `--path FOLDER` builds a checkout as it is, and `--repository URL` installs from another clone; `.\install.ps1` takes `-Branch`, `-Commit`, `-Path` and `-Repository`.

Until the switch merges this branch into `main`, `main` holds the Python `tj`, so install this branch with `--branch rust-only`, and only for testing, under a scratch `HOME` and `CARGO_HOME` as well as the scratch folders the [contributor instructions](../../AGENTS.md#verify-a-contribution) give. With your own, the installer would put this branch's `tj`, which can't launch sessions yet, in your Cargo `bin`, edit your shell profiles, and uninstall your uv-installed `tj`.

This branch's `tj` doesn't launch sessions yet. To try it from a checkout, run `cargo run --locked -- --help`, with TJ's folders pointed at scratch folders as the [contributor instructions](../../AGENTS.md#verify-a-contribution) say.

## Open a session

From your project directory, run `tj claude` for Claude Code or `tj codex` for Codex. The launcher uses that host's executable on your PATH, account and settings. If your project selects contributor plugins, install and check them for the host you plan to use. [Set up contributor plugins](../project-standards/README.md)

To resume a **known session ID**, run `tj claude --resume SESSION_UUID` or `tj codex --resume SESSION_UUID` from any directory. Replace `SESSION_UUID` with the conversation's UUID. TJ opens it in the directory its host recorded, with TJ's workflow tools and the project's selected standards.

## Session names

A handoff opens a Kitty tab with a [title](../workflows/README.md#hand-off-a-task), and TJ gives the session in it that exact name. Claude Code shows it in its prompt box and session picker, and other sessions list and message it by that name. Codex stores it as the thread's name. TJ records the name, so resuming the session through TJ gives it again, replacing a name you set in the client since.

TJ titles no tab for `tj claude` or `tj codex`, so a session started that way keeps the name its client gives it.

## Keep TJentic current

Before a command that starts or resumes a session, `tj` compares the commit it was built from with the commit its branch names now, using `git ls-remote` at the URL Cargo's install record (`.crates2.json`, beside Cargo's `bin` folder) names. On this branch `tj review` checks; `tj claude`, `tj codex`, `tj recover` with a session and `tj handoff` with a task, `--retry` or `--to` will when they're built. Other commands never check.

If the build is behind, `tj` copies its store, has Cargo rebuild it from the branch with the toolchain the branch pins, and runs the command again from the new build, in the same terminal. The build reuses TJ's cache folder, so it compiles only what changed; clearing the folder costs one cold build. Press Ctrl-C to stop an update; nothing starts, and the next command tries again. Two `tj` never update one install at once: the second waits for the first and starts its build. A background runtime of the old build retires when the next session connects and finds its program replaced.

The copy is `store.sqlite3.<time>.<commit>.bak` beside the store, named for the build that wrote the data. `tj` keeps the newest copy of each of the last three builds copied, and never removes the copies a reset keeps. A copy that fails stops the update.

`tj` starts nothing, and says why and what to do, when it can't check or update: the network is down, the branch is gone, `git` or `cargo` isn't on PATH, the build failed, or Cargo installed nothing new. On Windows, which can't replace a running program, it refuses a build that is behind and prints the `cargo install` command to run once every `tj` is closed; running `install.ps1` again does the same. At a plain shell the message adds that `claude` and `codex` still run on their own. Inside a Claude or Codex session it tells the agent to report the refusal instead.

A build installed from a folder or pinned to a commit starts with a one-line notice, because neither follows a branch. A build run where Cargo built it, such as `cargo run`, starts as it is.

To roll back, close every `tj` tab and stop the background runtime, which keeps the store open while a wait remains, and on Windows keeps `tj.exe` from being replaced:

```sh
pkill -f 'tj --state .* runtime$'   # Linux and macOS
taskkill /IM tj.exe /F              # Windows, once no tj review is running
```

Then install the earlier build pinned to its full 40-digit commit; in a clone, `git rev-parse` gives it from the 12 digits in a `.bak` name:

```sh
./install.sh --commit COMMIT
```

Then copy the newest `.bak` for that commit over `store.sqlite3`, after deleting `store.sqlite3-journal` and `store.sqlite3-wal` if they exist. Anything written after the copy is lost. A pinned build isn't updated: run `./install.sh` to follow `main` again.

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
