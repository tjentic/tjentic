# Open and recover sessions

## Install TJentic

Install uv, Python 3.12 or newer, and the native CLI you intend to use (`claude` or `codex`). Run the following from the TJentic checkout. Source builds compile the bundled Rust listener and require Cargo and a C compiler.

```sh
uv tool install .
```

A prebuilt wheel includes the listener. To try the command directly from the checkout, run `uv run --locked tj --help`.

## Open a session

From your project directory, run `tj claude` for Claude Code or `tj codex` for Codex. The launcher uses that host's executable on your PATH, account and settings. If your project selects contributor plugins, install and check them for the host you plan to use. [Set up contributor plugins](../project-standards/README.md)

To resume a **known session ID**, use the command for its host. Replace `SESSION_UUID` with the conversation's UUID.

- From the Claude conversation's project directory, run `tj claude --resume SESSION_UUID`.
- Run `tj codex --resume SESSION_UUID` to open the saved Codex conversation in its recorded directory with TJentic's workflow tools.

## Find a past Codex conversation

Use `tj recover` to list Codex sessions or search their conversation text. When you know the exact UUID, you can also resume it directly.

Native recovery was tested with Codex 0.172.0 on Arch Linux. Native Windows recovery remains unverified.

```sh
tj recover
tj recover "the phrase you remember"
tj recover --all "the phrase you remember"
tj recover --resume YOUR_SESSION_UUID
```

From a Git checkout, the default listing includes sessions from its registered worktrees and their subdirectories. Outside Git it uses the current directory. Use `--all` to search other projects, `--limit N` for more results, and `--json` for scripts. Each result identifies its provider, session ID and recorded directory. The list and search ask Codex for non-archived interactive sessions visible to the current account using its native history service. Codex manages its own history indexes. [Codex thread listing and search](https://github.com/openai/codex/blob/3d86e43b075adeba2193ec5c22ac92f55afd82e6/codex-rs/app-server/README.md#local-history-by-account)

A disconnected worktree can still appear with its recorded path. If a different repository takes over that path, its sessions can be found with `--all`.

An explicit resume can be run from any directory. TJ resolves the exact UUID and checks that its original directory still exists before handing the terminal to `codex resume --no-daemon --cd DIRECTORY UUID`. The independent Codex client acquires the native exclusive writer lock. If another process owns the session or its directory has vanished, finish or recover that situation before retrying. Codex history works with your existing account in a repository without a remote or personal plugins. [Codex writer lock](https://github.com/openai/codex/blob/3d86e43b075adeba2193ec5c22ac92f55afd82e6/codex-rs/rollout/src/writer_lock.rs#L45-L85)
