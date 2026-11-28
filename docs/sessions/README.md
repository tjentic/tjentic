# Open and recover sessions

## Open a session

From your project directory, run `tj claude` for Claude Code or `tj codex` for Codex. Each launcher uses that host's executable on your PATH, account, and settings. To reopen a Claude conversation, run `tj claude --resume SESSION_ID` in its project. Use `tj codex --resume SESSION_ID` to open a saved Codex conversation in its recorded directory with TJ's handoff instructions.

## Recover a Codex session

Install the preview with `uv tool install .` from a checkout, or run `uv run --locked tj --help` to try the checkout's environment. The command uses the developer's existing Codex CLI, account and native settings. Python 3.12 or newer is required.

```sh
tj recover
tj recover "the phrase you remember"
tj recover --all "the phrase you remember"
tj recover --resume YOUR_SESSION_UUID
```

From a Git checkout, the default listing includes sessions from its registered worktrees and their subdirectories. Outside Git it uses the current directory. Use `--all` to search other projects, `--limit N` for more results, and `--json` for scripts. Each result identifies its provider, session ID and recorded directory. The list and search ask Codex for non-archived interactive sessions visible to the current account using its native history service. Codex manages its own history indexes. [Codex thread listing and search](https://github.com/openai/codex/blob/3d86e43b075adeba2193ec5c22ac92f55afd82e6/codex-rs/app-server/README.md#local-history-by-account)

A disconnected worktree can still appear with its recorded path. If a different repository takes over that path, its sessions can be found with `--all`.

An explicit resume can be run from any directory. TJ resolves the exact UUID and checks that its original directory still exists before handing the terminal to `codex resume --no-daemon --cd DIRECTORY UUID`. The independent Codex client acquires the native exclusive writer lock. If another process owns the session or its directory has vanished, finish or recover that situation before retrying. No personal plugin, Git remote or TJ account is required. [Codex writer lock](https://github.com/openai/codex/blob/3d86e43b075adeba2193ec5c22ac92f55afd82e6/codex-rs/rollout/src/writer_lock.rs#L45-L85)

This preview targets Codex 0.172.0 on Arch Linux. Claude recovery and native Windows host acceptance are pending.
