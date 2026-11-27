# TJ Term

TJ Term opens Claude Code or Codex in your terminal. This preview also finds saved Codex conversations and can hand a task to another Codex session.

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

[Contributor instructions](AGENTS.md)

## Run a task through a local check with Codex

From the target Git worktree, give TJ a unique item name, the task you authorize,
and the project's check command. Put the command and its arguments last.

```sh
tj workflow run widgets --task "Handle an empty widget list" --check python -m pytest
tj workflow status widgets
tj workflow resume widgets
```

TJ runs a read-only assessment on the configured L6 model. It chooses L1 for
critical design, L2 for high-stakes judgment, L3 for investigation, L4 for
specified implementation, L5 for mechanical work, or L6 for clerical work.
The assessment saves the selected model, effort and reason before launch.
Configure each rung from L1 to L6 under `[codex.L1]` through `[codex.L6]` in
`~/.config/tjterm/lanes.toml` (or under `$XDG_CONFIG_HOME` or `%APPDATA%`).
Each section sets `effort` and can set a preferred `tier` (`astra`, `sol`, `terra`
or `luna`). TJ reads Codex's current model catalog before each new selection.
Within the requested family it chooses the newest model. Existing items retry
with their recorded model and effort.

To start at verification in a saved conversation, bind that conversation from
its Git worktree.

```sh
tj workflow start widgets --thread SESSION_UUID --check python -m pytest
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

## Hand off one task and keep working

Open `tj codex` in a Git worktree. In the Codex conversation, for example,
say “Hand off X and keep this terminal on Y. X is to review the parser change.
For Y, update the usage example here.” A fresh assignment can start directly
from that request. The sender and receiver share the item's worktree.
Codex applies its usual permissions when it runs the command.

TJ assesses a fresh recipient's assignment and launches the selected Codex model
and effort. The receipt records the lane and the reason. Retrying the transfer
uses the same selection.

The same operation is available from the shell. Use a unique local name for a
new item. From outside Codex, `--from SENDER_UUID` identifies its originating
conversation. An existing item already has a recorded sender.

```sh
tj handoff X --next "Review the parser change"
tj workflow status X
tj handoff --retry TRANSFER_UUID
```

TJ creates a new Codex conversation by default. Use `--to RECEIVER_UUID` to
select an existing conversation in the item's worktree. It must release its
native writer before TJ can deliver the offer. The original conversation owns
the item until the recipient replies to that specific offer. Acceptance saves
the new owner and queues the next action together. A local process delivers
that action to the receiver while the sending terminal stays available.

Status includes the transfer ID, receiver, acknowledgement and assignment
result. Retry uses the same ID and reconciles outstanding delivery against
native history. Use `tj handoff --cancel TRANSFER_UUID` to withdraw an unsent
offer. Use `tj codex --resume RECEIVER_UUID` to reopen an idle recipient.
