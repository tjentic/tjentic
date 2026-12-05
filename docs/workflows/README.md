# Run checks, hand off tasks and follow pull requests

On the `rust-only` branch, which is rebuilding TJ in Rust, this page is rewritten stage by stage. It gives the store, `store.sqlite3`, and the commands as this branch builds them, and describes the rest as the `tj` installed from `main` does it; [how TJentic is built](../architecture/README.md) says what this branch's `tj` has so far.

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
TJ's defaults for each rung live in its code, so TJ needs no configuration file.
To change a client's rungs, set every rung from L1 to L6 under `[claude.L1]`
through `[claude.L6]` or `[codex.L1]` through `[codex.L6]` in
`~/.config/tjentic/lanes.toml` (or under `$XDG_CONFIG_HOME` or `%APPDATA%`). A
client whose table the file leaves out keeps its defaults. Each section sets
`effort` and can set a preferred `tier`: `opus`, `sonnet` or `fable` for
Claude, and `astra`, `sol`, `terra` or `luna` for Codex.
TJ reads Codex's current model catalog before each new launch.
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
tj handoff "Review the parser change" --title "Parser change review" --lane L4 --reason "Ordinary review of an agreed change"
```

`--title` says what the work is in plain words, at most 6 words and 32
characters, and not only a number. It names the recipient's tab and
[its session](../sessions/README.md#session-names).

TJ needs `--title` for a new task. It also needs one for an item that has no
title yet and is named by a reference, a URL or a number, or was created by an
earlier handoff. An offer you made before can be repeated without it. TJ keeps
the first title an offer records for an item, even if that offer is later
cancelled: a later handoff may leave `--title` out, and a different one is
ignored with a notice.

For a GitHub item named by a reference such as `#150` or its URL, TJ puts the
reference before your words, as in `tjentic#150 Closeout and tj recover`; the
tracker's own title is too long for a tab. Another name shaped like a reference,
such as `AB#123`, leads your words as you typed it. Other work, an Azure Boards
item named by its bare ID or URL included, is named by your words alone.

Choose the lane with the `agent:lanes` skill. TJ refuses a handoff without
`--lane` and `--reason`, and it sets the model and effort from the lane.

A handoff opens separate work in a tab of its own. Each item has one owning
session, and its work stays in that tab: TJ never moves an item to another tab.
When the session's context fills, the client compacts it in the same tab. TJ
refuses a session's handoff in these cases:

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
  all cancelled, with none accepted, isn't owned either: it never became
  anyone's work. Once a recipient has accepted it, it stays owned.
- The command runs inside a Claude session but its session ID is missing, as
  with `env -u CLAUDE_CODE_SESSION_ID tj handoff`.

A session may rerun its own unanswered offer of a new task after a failed
launch. An item stays owned until its merged pull request's closeout, so one
finished without a watched pull request is still owned. TJ does not yet check
that a new task is genuinely separate work. The same refusals apply to
`tj workflow run`.

The receiving Claude Code or Codex conversation opens in another tab in the
same window, in the item's worktree. TJ sends the assignment as the first prompt
and transfers ownership when the native session records it.
Your original tab carries on with its own item while the recipient starts.

For a tracked item that no session owns, use
`tj handoff ITEM --next "Review the parser change" --title "Parser change review" --lane L4 --reason "WHY"`.
An item a session owns can't be offered: its work stays in that session's tab.
`--to THREAD` resumes an existing recipient in a new tab on the lane's model
and effort, so it takes a lane too. TJ refuses `--to` the thread that already
owns the item.
From a plain shell, supply `--host claude` or `--host codex` when starting a handoff.
A shell can't move an item that a session owns. TJ's refusal names the owning
session and the `tj recover --resume SESSION_ID` that reopens it. For a shell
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

## Review a pull request

Run `tj review` from any folder of a clone of the pull request's repository. Name the pull request as a number, `#N`, `OWNER/REPO#N` or its URL. Inside a session it reviews with that session's client; from a shell, add `--host claude`. TJ refuses to review with Codex: its read-only sandbox can read every file your account can, your credentials included.

```sh
tj review 190
tj review tjentic/tjentic#190 --host claude
```

The `tj` built from the `rust-only` branch finds the plugins itself. Claude reviews from a Claude or a Codex session without `--host`; a shell still adds `--host claude`. The plugins are those the base branch's `.claude/settings.json` and `.codex/config.toml` select, plus those the pull request adds, plus your clone's personal layer and `design` and `personal`, which TJ loads in every session. TJ reads the [tjentic marketplace](https://github.com/tjentic/marketplace)'s pins from GitHub, or uses the pins it last read when GitHub can't be reached and says so, and holds each plugin in its own copy at its pin, through the state folder's runtime, as a session does. A copy that doesn't hold exactly its pin's files is fetched again, once. A plugin the marketplace doesn't list, or that TJ can't fetch or check, stops the review before anything is posted.

On the `rust-only` branch the lane comes from what the pull request changes. Each changed path gets a subject: a design under `designs/`, critical code where one of the base branch's `critical-paths` patterns matches, documents for a Markdown file, and code otherwise. The review runs on the most capable lane of its subjects: L1 for a design, L2 for critical code, and L4 for code and documents. The comment names each subject with its paths' count, lane and procedure, and the lane the review ran on. That branch reads one `[review]` table in `.tjentic/config.toml`, at the base branch, and refuses the `review` and `review-documents` keys, naming the key that replaced each:

```toml
[review]
code = "dev:review"
critical = "dev:review"
documents = "documentation:review"
design = "design:review"
critical-paths = ["src/**", "migrations/**"]
```

Each key is optional. `critical` falls back to `code`'s procedure, because critical code is code; any other subject without a key follows TJ's own instructions, never another subject's procedure. A pattern matches the whole path, case-sensitively: `*` within one folder, `**` across any number. Without `critical-paths`, no path is critical. A pull request with several subjects is reviewed once, on the most capable lane, and the second pass follows each subject's procedure for its paths. This repository keeps the old keys until the switch, because the installed `tj` from `main` reviews its pull requests.

`tj review` needs Git 2.41 or newer. TJ fetches the pull request's head and the base branch from the repository's GitHub URL, not from a remote, so for a private repository git needs an HTTPS credential for github.com (`gh auth setup-git` gives it yours). It fetches only those two commits and their history into a new, empty repository under `reviews/` in TJ's cache folder (`~/.cache/tjentic` on Linux, `%LOCALAPPDATA%\tjentic\cache` on Windows), checks the head out there, detached, and removes it afterwards; the next review removes a folder that a killed review left. None of your branches, stashes or work in progress is in it, and no git hook or filter of yours runs there. It reviews the whole pull request, from its merge base with the base branch to its head, never only what changed since an earlier review. Your own folder and your other worktrees are never touched.

The review runs two headless passes of the client on lane L4 (on the `rust-only` branch, its subjects' lane, as above), with the model and effort the `[lanes]` table of your `config.toml` gives it: by default Claude Sonnet at `high`. The first is Claude Code's built-in reviewer, `/code-review`. The second checks the change against the conventions of the plugins a session in your clone loads, each checked against its marketplace pin (on the `rust-only` branch, TJ's own copy at the pin, as above), and returns the findings in TJ's own JSON shape. Only the `tjentic` marketplace's plugins are applied: the comment names any selected plugin of another marketplace as not reviewed against. A plugin install that is missing or behind its pin stops the review before anything is posted; with the build from `main`, run `tj plugins update` for that client. Neither pass keeps a transcript or loads your client settings or the pull request's, or starts an MCP server. A pass sees the pull request's base and head and nothing else of your machine: Claude has only its Read, Grep and Glob tools, reads only the review's repository, and gets the diff from TJ. Claude does add the signed-in account's email to every pass's context, and offers no setting to leave it out, so text in a pull request could steer the reviewer to repeat it in a finding; the [plan](../../plans/migration/PLAN.md) records that gap. Neither pass gets a GitHub or Azure DevOps token from your environment (`GH_TOKEN`, `AZURE_DEVOPS_EXT_PAT` and the like).

A repository names the procedure the second pass follows in its committed `.tjentic/config.toml`, which TJ reads at the base branch, so a pull request can't change its own review:

```toml
review = "dev:review"
review-documents = "documentation:review"
```

`review-documents` applies when every changed path ends in `.md`, and falls back to `review`. With neither line, the second pass applies the conventions with TJ's own instructions.

TJ posts one comment naming the head and the range, then sets the head's `review` commit status, linked to that comment. Reviewer text in the comment is shown as code, so nothing in it can mention anyone, link or embed:

| Status | When | `tj review` exits |
| --- | --- | --- |
| `pending` | The passes are running | |
| `success` | No finding is serious | 0 |
| `failure` | At least one is: a finding rated `CRITICAL` or `HIGH`, or any finding that could expose a secret, credential or private file | 1 |
| `error` | A pass crashed, ran past 30 minutes, was stopped, returned output TJ can't read, couldn't read all of the change (a binary file over 256 KiB counts as unread), or wrote to the checkout, or GitHub refused the comment | 2 |

A `MEDIUM` or `LOW` finding doesn't fail the review unless it could expose a secret, credential or private file. The comment marks each one that doesn't:

- **Fix in this PR**: the pull request's own change brings it or makes it worse. Fix it before merging; the next `tj review` at the new head confirms the fix.
- **Filed as** an issue: it was there before and the change doesn't worsen it. TJ files it before posting the comment, in the tracker `.tjentic/tracker.toml` selects on the base branch, as `tj item create` would, or in the pull request's own repository when the base selects none. Findings on one file and rule share one issue, which describes each. A later review of the same pull request by you links the open issue you filed for the same file and rule instead of filing another; someone else's review files its own.
- **Not filed**: it is outside the change, but TJ couldn't file it, and the comment says why. The base branch's `.tjentic/tracker.toml` may list several trackers and no default, not allow creation or not be valid. The tracker may require fields TJ's issues don't carry, or need a credential or a `tj item allow` approval you haven't given, or the repository may have Issues turned off. A request may also have failed. You may also have stopped the review while it filed. Filing never changes the status; once the cause is fixed, the next review files it. A review that didn't read all of the change files nothing, and its status is `error` for that reason.

`tj review` also exits 2 when it stops before setting a status, for example when `gh` isn't signed in, the head moved or the pull request is closed or merged, so exit 1 always means a finding blocks the merge. Ctrl-C, closing the terminal or a `SIGTERM` stops the passes and sets `error`. When GitHub refuses the comment, `tj review` prints it in the terminal, so its findings aren't lost.

A status belongs to one commit, so a new push needs a new review. When the pull request moves on while a review runs, `tj review` and its comment say so. A repository's ruleset can require the `review` status.

The status is set with your own `gh` login. A Claude session that `tj claude` starts refuses `gh api` calls on commit statuses, reads included, so agents read the result with `gh pr checks`. That refusal is a guardrail, so the gate stops mistakes, not an agent that forges the status on purpose; the [plan](../../plans/migration/PLAN.md) records that gap.
