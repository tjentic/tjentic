# TJ Term

TJ Term helps you get back to work in a terminal. This preview finds a local Codex conversation by something said in it and resumes the exact session in its recorded working directory.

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

[Contributor instructions](AGENTS.md)

## Run a local check with Codex

Start an item from the Git worktree that contains the saved Codex conversation.
Choose a local item name and pass the project's check as a command and arguments.

```sh
tj workflow start widgets --thread SESSION_UUID --check python -m pytest
tj workflow status widgets
tj workflow resume widgets
```

The check runs at the worktree root. TJ records its exit code, revision, Git
status and the last 16 KiB of output. A failure asks the bound conversation to
repair the work and request another check. A pass leaves the item ready for
local review. Use `status` for the bound session, phase, latest result and hold
reason. The state lives under `$XDG_STATE_HOME/tjterm` (normally
`~/.local/state/tjterm` on Linux).

If the native terminal owns the target thread, finish that session and use
`resume` after it releases the writer lock. An interrupted delivery checks
native history for the original result. An uncertain receipt requires
inspection. If TJ stopped during the check itself, inspect its effects before
using `tj workflow retry-check widgets`. To pause between foreground runs use
`tj workflow hold widgets "waiting for input"`. Use `tj workflow release widgets`
after resolving the reason.
