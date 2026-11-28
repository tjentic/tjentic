# Run checks, hand off tasks and follow pull requests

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
Implementing an agreed protocol normally uses L4. Independently deciding
whether that protocol can safely resume another session's work can require L1.
The assessment saves the selected model, effort and reason before launch.
Configure each rung from L1 to L6 under `[codex.L1]` through `[codex.L6]` in
`~/.config/tjentic/lanes.toml` (or under `$XDG_CONFIG_HOME` or `%APPDATA%`).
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
reason. The state lives under `$XDG_STATE_HOME/tjentic` (normally
`~/.local/state/tjentic` on Linux).
`tj` also reads a database or lane configuration from the TJ Term preview when
the corresponding TJentic file is absent.

If the native terminal owns the target thread, finish that session and use
`resume` after it releases the writer lock. An interrupted delivery checks
native history for the original result. An uncertain receipt requires
inspection. If TJ stopped during the check itself, inspect its effects before
using `tj workflow retry-check widgets`. To pause between foreground runs use
`tj workflow hold widgets "waiting for input"`. Use `tj workflow release widgets`
after resolving the reason.

## Choose how to run work in a managed session

A managed Claude or Codex session receives TJ’s routing guidance at launch.
You can ask it to keep work in the conversation, use a native subagent, or
give a separate session an item. For example, asking for an independent review
of a function can use a native subagent when the host provides one. The parent
integrates the findings. Asking Claude to own the parser migration uses TJ’s
injected `handoff` tool and gives the assignment its own session and receipt.
A request to draft the assignment produces a draft.

The agent makes this choice while answering the request. TJ does not run a
separate model on each message. Its lane assessment starts when a handoff is
dispatched. An opened tab and an offered transfer are pending. Ownership moves
when the recipient records the assignment.

Claude rebuilds its native system prompt on managed launch and resume, so even
a conversation started outside TJ gets the current guidance on its first managed
turn. TJ asks Claude to load the handoff tool up front. Claude can still accept
a prompt before the server connects. Its native startup wait is capped at five
seconds. The routing guidance is already present during that interval. With
Claude Code 2.1.332, native `ToolSearch` can discover `mcp__tj_watch__handoff`
as the server connects. On 2.1.296 an immediate first request can lack both
tools. Once Claude shows `tj_watch` connected in `/mcp`, the handoff tool is
available. You can also run `tj handoff --host HOST "TASK"` in the item's Kitty
terminal.
[Claude Code MCP startup and tool search](https://code.claude.com/docs/en/mcp#configure-mcp-tool-search)

On an exact Codex resume, TJ adds the current guidance if the thread needs it.
If a native session already holds the writer, TJ allows reattachment when the
saved developer context contains the current guidance. Codex can show the
conversation read-only until its original writer closes. If the saved guidance
is stale, TJ stops before opening the terminal. Finish the active turn, close the session holding
the writer, and run `tj codex --resume SESSION_UUID` again. The Codex daemon
can retain a live thread’s previous MCP tool list after an update. Only the
owning daemon can report which tools that thread loaded.

## Hand off a task

In a Kitty tab in the item's Git worktree, choose the recipient with
`--host claude` or `--host codex`. In a `tj codex` session, this command sends
a new task to Claude.

```sh
tj handoff --host claude "Review the parser change"
```

The receiving Claude Code or Codex conversation opens in another tab in the
same window, in the item's worktree. TJ sends the assignment as the first prompt
and transfers ownership when the native session records it.
You can keep using your original tab while the recipient starts.

To send an existing item from Claude to Codex, run
`tj handoff --host codex ITEM --next "Review the parser change"`.
The active conversation identifies the sender. Every new handoff requires a
recipient host, including handoffs within the same host and from a plain shell.
Use `tj workflow status ITEM` in the item's worktree to check who received the
task. If the recipient closes before receiving it, use
`tj handoff --retry TRANSFER_ID`. The retry uses the recorded destination.

## Wait for a linked pull request

In `tj codex` or `tj claude`, ask the agent to finish a GitHub issue when its linked PR merges. Include the issue URL. When the PR is the sole remaining condition, the injected `watch_pull_request` tool reads the issue's closing links using your authenticated `gh` CLI and verifies the PR head against the checkout. It records the issue URL as the item name unless the session supplies an existing TJ item name.

The Rust listener follows the PR after the terminal closes. Starting either managed launcher recovers outstanding waits. A merge of the accepted revision records one local closeout. A changed revision, changed link, or closed-unmerged PR leaves the item open and sends the owner a review event. The owner can explicitly register a replacement PR for the same issue once its head matches the checkout. Earlier observations and notices stay tied to the old registration. Check the result in the item's worktree with `tj workflow status ITEM`. External issue updates and terminal cleanup are separate operations.

Before sending a review event, the listener rechecks the item’s owner, hold, accepted revision and latest local check. It records the claim and releases SQLite before contacting the host. A hold or handoff can take effect while that send is in flight. In `tj workflow status ITEM`, a `queued` receipt means Codex accepted the message and an `emitted` receipt means TJ flushed the event to Claude’s monitor stream. The background listener keeps polling other waits while Codex acknowledges a send. TJ retries a definite failure to start the send. If the host’s acknowledgement is lost, the receipt is `uncertain`. A listener interrupted during submission can leave a `dispatching` receipt. Inspect the recorded session before resending either one.

Claude’s session plugin runs `tj watch` to receive events. On versions without plugin monitors the tool can arm a native background Bash subscription. Codex uses its native queue addressed to the recorded thread. Routine merges and unchanged CI use zero model requests.
