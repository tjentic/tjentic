# Open and recover sessions

## Install TJentic

Install uv, Python 3.12 or newer, and the native CLI you intend to use (`claude` or `codex`). Run the following from the TJentic checkout. Source builds compile the bundled Rust listener and require Cargo and a C compiler.

```sh
uv tool install .
```

A prebuilt wheel includes the listener. To try the command directly from the checkout, run `uv run --locked tj --help`.

## Open a session

From your project directory, run `tj claude` for Claude Code or `tj codex` for Codex. The launcher uses that host's executable on your PATH, account and settings. If your project selects contributor plugins, install and check them for the host you plan to use. [Set up contributor plugins](../project-standards/README.md)

To resume a **known session ID**, run `tj claude --resume SESSION_UUID` or `tj codex --resume SESSION_UUID` from any directory. Replace `SESSION_UUID` with the conversation's UUID. TJ opens it in the directory its host recorded, with TJ's workflow tools and the project's selected standards.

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
- Codex still has the session loaded and it was not left that way by TJ's own last terminal, for example in another Codex terminal or in Codex's app-server daemon after a plain `codex` terminal closed. Close the other terminal. If none is open, run `codex app-server daemon restart` when no other Codex work is running, then retry. On Unix, a session that TJ's last terminal left loaded, unchanged since, can reattach. On Windows, TJ waits for the native writer to be released before a new terminal can resume that session.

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

## Move TJ Agents sessions into TJ

TJ keeps sessions, tracker links, managed launches and worktree claims in its workflow database. The first run of this version upgrades that database and keeps a copy of the previous one beside it as `workflows.sqlite3.vN.bak`, where N is the previous schema version (including 0 for the original workflow schema). To return to the previous TJ build, install it and restore that copy.

To bring over TJ Agents' Agent Store records, preview the import, then run it once:

```sh
tj sessions import --from ~/.local/share/agent-store/agent-store.db --dry-run
tj sessions import --from ~/.local/share/agent-store/agent-store.db
```

The import reads Agent Store 0.2 and 0.6 databases without changing them. The preview leaves TJ's own database untouched. The import copies the workflow database first and reports where. Records TJ already has are kept. If any record cannot be represented, nothing is imported and the message names the row. Running it again adds nothing.
