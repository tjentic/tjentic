# Run checks, hand off tasks and follow pull requests

## Run a task through a local check with Codex

Every `tj workflow` operation except `status` can start Codex, so each first updates a build that is behind, as [Keep TJentic current](../sessions/README.md#keep-tjentic-current) describes.

From the target Git worktree, give TJ a unique item name, the task you authorize,
and the project's check command. Put the command and its arguments last.

```sh
tj workflow run widgets --task "Handle an empty widget list" \
  --lane L4 --reason "Implements an agreed design" --check python -m pytest
tj workflow status widgets
tj workflow resume widgets
```

Every command that launches a session takes the delegation's lane and the
reason for it. Run the `agent:lanes` skill to choose the lane, then pass
`--lane L1` to `--lane L6` and `--reason "WHY"`. TJ refuses the command without
both, and it makes no model call of its own: TJ turns the lane into a model and
effort, so you never pick a model. L1 is for critical design, L2 for high-stakes
judgment, L3 for investigation, L4 for specified implementation, L5 for
mechanical work and L6 for clerical work. A change to the structure of code the
project's instructions name as critical, adding, removing, renaming, moving or
reshaping a module, type, error or public interface, uses L3 or a more capable
lane unless the design or task already decides each part of it, its shape and
where it lives.
TJ saves the lane, model, effort and reason before launch.
Configure each rung from L1 to L6 under `[codex.L1]` through `[codex.L6]` in
`~/.config/tjentic/lanes.toml` (or under `$XDG_CONFIG_HOME` or `%APPDATA%`).
Each section sets `effort` and can set a preferred `tier` (`astra`, `sol`, `terra`
or `luna`). TJ reads Codex's current model catalog before each new launch.
Within the requested family it chooses the newest model. Existing items retry
with their recorded lane, model and effort.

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

## Hand off a task

From a managed Claude or Codex session in a Kitty tab in your Git worktree, run the following command.

```sh
tj handoff "Review the parser change" --lane L4 --reason "Ordinary review of an agreed change"
```

Choose the lane with the `agent:lanes` skill. TJ refuses a handoff without
`--lane` and `--reason`, and it sets the model and effort from the lane.

A handoff is for separate work: a different item or goal. Each item has one
owning session, and its work stays in that tab, with subagents for parts that
need a fresh context. TJ refuses a session's handoff in these cases:

- The item, or the task's text, names an item the session owns that is still
  live, in any worktree. It matches the item's exact name in this worktree. It
  also matches an item whose name is a GitHub issue or pull request reference,
  when the text has that reference in one of these forms, in any letter case:
  - a URL: `https://github.com/owner/repo/issues/N` or `.../pull/N`, with or
    without `https://` or `www.`, or
    `https://api.github.com/repos/owner/repo/issues/N` or `.../pulls/N`;
  - `owner/repo#N`;
  - `repo#N`, for a repository with that name in the worktree's
    `.tjentic/tracker.toml`;
  - `#N`, for each GitHub repository in that file.

  Prose such as "issue 150" isn't matched. A merged pull request's closeout
  closes its item, which is then no longer owned. A new task whose offers were
  all cancelled, with none accepted, isn't owned either: it never
  became anyone's work. Once a recipient has accepted it, cancelling a later
  offer leaves it owned.
- The command runs inside a Claude session but its session ID is missing, as
  with `env -u CLAUDE_CODE_SESSION_ID tj handoff`.

When that session's context is spent, pass `--successor` with the item's exact
name: TJ tells the sender at once that it must stop working on the item when
the recipient accepts it. `--successor` does not allow a task that only
mentions the item, or another spelling of it. An item stays owned until its
merged pull request's closeout, so one finished without a watched pull request is
still owned. TJ does not check that the
sender's context is spent, or that a new task is genuinely separate work. The
same refusals apply to `tj workflow run`, which has no `--successor`.

The receiving Claude Code or Codex conversation opens in another tab in the
same window, in the item's worktree. TJ sends the assignment as the first prompt
and transfers ownership when the native session records it.
You can keep using your original tab for other work while the recipient starts.

For an existing item, use
`tj handoff ITEM --next "Review the parser change" --lane L4 --reason "WHY"`.
`--to THREAD` resumes an existing recipient in a new tab on the lane's model
and effort, so it takes a lane too. TJ refuses `--to` the thread that already
owns the item.
From a plain shell, supply `--host claude` or `--host codex` when starting a handoff.
A shell can't move an item that a session owns unless it passes `--successor`
with the item's exact name; TJ's refusal names the owning session. For a shell
only the ITEM argument counts, in the same spellings. A task's text may mention
an owned item, so `tj handoff "Review the PR for #150"` runs from a shell. See the recipient and
lane with `tj workflow status ITEM` in the item's worktree. If the recipient
closes before receiving the task, use `tj handoff --retry TRANSFER_ID`. A retry
reuses the recorded lane. Repeating the original command with a different lane
or reason is refused.

A handoff with a task, `--retry` or `--to` first updates a build that is behind. If it can't, it starts nothing and tells the agent to report the refusal to you.

## Wait for a linked pull request

In `tj codex` or `tj claude`, ask the agent to finish a GitHub issue when its linked PR merges. Include the issue URL. When the PR is the sole remaining condition, the injected `watch_pull_request` tool reads the issue's closing links using your authenticated `gh` CLI and verifies the PR head against the checkout. It records the issue URL as the item name unless the session supplies an existing TJ item name.

The Rust listener follows the PR after the terminal closes. Starting either managed launcher recovers outstanding waits. A merge of the accepted revision records one local closeout. A changed revision, changed link, or closed-unmerged PR leaves the item open and sends the owner a review event. The owner can explicitly register a replacement PR for the same issue once its head matches the checkout. Earlier observations and notices stay tied to the old registration. Check the result in the item's worktree with `tj workflow status ITEM`. External issue updates and terminal cleanup are separate operations.

Before sending a review event, the listener rechecks the item’s owner, hold, accepted revision and latest local check. It records the claim and releases SQLite before contacting the host. A hold or handoff can take effect while that send is in flight. In `tj workflow status ITEM`, a `queued` receipt means Codex accepted the message and an `emitted` receipt means TJ flushed the event to Claude’s monitor stream. The background listener keeps polling other waits while Codex acknowledges a send. TJ retries a definite failure to start the send. If the host’s acknowledgement is lost, the receipt is `uncertain`. A listener interrupted during submission can leave a `dispatching` receipt. Inspect the recorded session before resending either one.

Claude’s session plugin runs `tj watch` to receive events. On versions without plugin monitors the tool can arm a native background Bash subscription. Codex uses its native queue addressed to the recorded thread. Routine merges and unchanged CI use zero model requests.
