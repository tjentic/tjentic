# Run checks, hand off tasks and follow pull requests

## Choose a lane

Every command that delegates work, `tj handoff` and `tj review`, takes the work's
lane and the reason for it: pass `--lane L1` to `--lane L6` and `--reason "WHY"`. TJ
refuses the command without both. It turns the lane into a model and effort and
never chooses the lane itself, so you never pick a model. Choose the lane the work
needs:

- **L1:** critical design or an equally consequential evaluation.
- **L2:** high-stakes judgment or review.
- **L3:** investigation or an open local design choice.
- **L4:** specified implementation or an ordinary review.
- **L5:** mechanical work.
- **L6:** clerical work.

A change to the structure of code the project's instructions name as critical,
adding, removing, renaming, moving or reshaping a module, type, error or public
interface, uses L3 or a more capable lane unless the design or task already
decides each part of it, its shape and where it lives.

TJ's defaults for each lane live in its code, so TJ needs no settings file;
`tj lanes` prints them. To change one, set its `model` family, its `effort` or
both in the `[lanes]` table of `config.toml` in TJ's settings folder
(`~/.config/tjentic`, under `$XDG_CONFIG_HOME`, or `%APPDATA%\tjentic`):

```toml
[lanes.claude.L4]
model = "opus"
effort = "high"
```

A family is `opus`, `sonnet`, `haiku` or `fable` for Claude, and `astra`, `sol`,
`terra` or `luna` for Codex. For Codex, TJ reads Codex's model list as the session
starts and runs the newest model of the family.

`tj workflow`, which ran a task through a local check in a bound Codex session,
isn't part of the Rust `tj`; [#334](https://github.com/tjentic/tjentic/issues/334)
decides what replaces it.

## Hand off a task

From a managed Claude or Codex session in a Kitty tab in your Git worktree, run the following command.

```sh
tj handoff "Review the parser change" --title "Parser change review" --lane L4 --reason "Ordinary review of an agreed change"
```

TJ needs `--title` whenever the item has no title yet, as a new task never has.
A title says what the work is in plain words, at most 6 words and 32
characters, and is more than a number. An offer you made before can be repeated without it. TJ keeps the
first title an offer records for an item, even if that offer is later cancelled:
a later handoff may leave `--title` out, and a different one is ignored with a
notice. The title alone names the recipient's tab and
[its session](../sessions/README.md#session-names).

TJ refuses a handoff without `--lane` and `--reason`, and it sets the model and
effort from the lane.

A handoff opens separate work in a tab of its own. Each item has one owning
session, and its work stays in that tab: TJ never moves an item to another tab.
When the session's context fills, the client compacts it in the same tab. TJ
refuses a session's handoff in these cases:

- The item, or the task's text, names an item the session owns that is still
  live. TJ matches only the item's exact name in this worktree. It doesn't yet
  match a GitHub reference to an owned item, such as `#N` or a URL, or an item
  owned in another worktree. A merged pull request's closeout
  closes its item, which is then no longer owned. A new task whose offers were
  all cancelled, with none accepted, isn't owned either: it never became
  anyone's work. Once a recipient has accepted it, it stays owned.
- The command runs inside a Claude session but its session ID is missing, as
  with `env -u CLAUDE_CODE_SESSION_ID tj handoff`.

A session may rerun its own unanswered offer of a new task after a failed
launch. An item stays owned until its merged pull request's closeout, so one
finished without a watched pull request is still owned. TJ does not yet check
that a new task is genuinely separate work.

The receiving Claude Code or Codex conversation opens in another tab in the
same window, in the item's worktree, or for `--to` in the folder that session
was recorded in. TJ sends the assignment as the first prompt and transfers
ownership once the client records the session. Claude records it as it starts.
A new Codex thread is found only after its tab's Codex exits, but its recipient
can register a pull request meanwhile: its first `watch_pull_request` on the
item takes the item then, if it is the tab's first conversation. A subagent, a
fork or a thread `/new` starts is refused as another owner's. A client that exits before recording anything leaves
the offer waiting, to retry or cancel.
Your original tab carries on with its own item while the recipient starts.

For a tracked item that no session owns, use
`tj handoff ITEM --next "Review the parser change" --title "Parser change review" --lane L4 --reason "WHY"`.
An item a session owns can't be offered: its work stays in that session's tab.
`--to THREAD` resumes an existing recipient in a new tab on the lane's model
and effort, so it takes a lane too. TJ refuses `--to` the thread that already
owns the item.
From a plain shell, supply `--host claude` or `--host codex` when starting a handoff.
A shell can't move an item that a session owns. TJ's refusal names the owning
session and the `tj recover SESSION_ID` that reopens it. For a shell
only the ITEM argument counts, in the same spellings. A task's text may mention
an owned item, so `tj handoff "Review the PR for #150"` runs from a shell. See the recipient and
lane with `tj item status ITEM` in the item's worktree. If the recipient
closes before receiving the task, use `tj handoff --retry TRANSFER_ID`. A retry
reuses the recorded lane. Repeating the original command with a different lane
or reason is refused.

A handoff with a task, `--retry` or `--to` first updates a build that is behind. If it can't, it starts nothing and tells the agent to report the refusal to you.

## Wait for a linked pull request

In `tj codex` or `tj claude`, ask the agent to finish a GitHub issue when its linked PR merges. Include the issue URL. When the PR is the sole remaining condition, the injected `watch_pull_request` tool reads the issue's closing links using your authenticated `gh` CLI and verifies the PR head against the checkout. It records the issue URL as the item name unless the session supplies an existing TJ item name.

TJ's background runtime follows the PR after the terminal closes. Starting either managed launcher recovers outstanding waits. A merge of the accepted revision records one local closeout. A changed revision, changed link, or closed-unmerged PR leaves the item open and sends the owner a review event. The owner can explicitly register a replacement PR for the same issue once its head matches the checkout. Earlier observations and notices stay tied to the old registration. Check the result in the item's worktree with `tj item status ITEM`. External issue updates and terminal cleanup are separate operations.

Before sending a review event, the listener rechecks the item’s owner and accepted revision. It records the claim and releases SQLite before contacting the host. A handoff can take effect while that send is in flight. In `tj item status ITEM`, each review notice shows its receipt: `dispatching` while TJ is sending it; `emitted` once Claude's `tj watch` wrote it; `prompted` once Codex started with it; and `uncertain` when TJ couldn't tell. TJ never sends an uncertain notice again on its own.

Claude’s session plugin runs `tj watch` to receive events. TJ doesn't wake a Codex session yet. It holds the notice and adds it to the session's first prompt when you next open the session with `tj recover SESSION_UUID`, so a notice is never lost and never sent twice. Routine merges and unchanged CI use zero model requests.

## Review a pull request

Run `tj review` from any folder of a clone of the pull request's repository. Name the pull request as a number, `#N`, `OWNER/REPO#N` or its URL, and state the review's lane and why, as for any [delegated work](#choose-a-lane): rate it by the judgement the change needs, such as L4 to check a change against a settled design or for an ordinary review, L2 for a high-stakes review, and L1 for an independent evaluation of a consequential design. TJ refuses a review without `--lane` and `--reason`, before anything is posted, and turns the lane into the model and effort. Claude reviews from a Claude or a Codex session; from a shell, add `--host claude`. TJ refuses to review with Codex: its read-only sandbox can read every file your account can, your credentials included.

```sh
tj review 190 --lane L4 --reason "Ordinary review of a specified change"
tj review tjentic/tjentic#190 --host claude --lane L2 --reason "High-stakes change to the store"
```

TJ finds the plugins itself. Claude reviews from a Claude or a Codex session without `--host`; a shell still adds `--host claude`.

- **Which plugins.** Those the base branch's `.claude/settings.json` and `.codex/config.toml` select, plus those the pull request adds, plus your clone's personal layer. All come from one marketplace, which [project standards](../project-standards/README.md#what-a-session-loads) says how TJ chooses. A base branch that enables plugins of two is refused, unless the pull request leaves at most one. A plugin with no `skills/conventions/` gives the reviewer nothing, and the comment names it as not reviewed against. TJ adds no standards plugin of its own.
- **At their pins.** TJ reads the pins of the [marketplace the repository declares](../project-standards/README.md#project-selection) from GitHub, or uses the pins it last read when GitHub can't be reached and says so. It holds each plugin in its own copy at its pin, through the state folder's runtime, as a session does.
- **Checked copies.** A copy that doesn't hold exactly its pin's files is fetched again, once. A plugin the marketplace doesn't list, or that TJ can't fetch or check, stops the review before anything is posted.
- **No plugins.** A review that applies no plugin doesn't read the marketplace or ask `gh` for a token.

What the pull request changes chooses each part's procedure, not the lane:

- **Subjects.** Each changed path gets one: a design where one of the base branch's `design-paths` patterns matches, critical code where one of its `critical-paths` patterns does, documents for a Markdown file, and code otherwise. A path both patterns match is a design.
- **Lane.** The review runs once, on the lane you state, whatever its subjects.
- **Comment.** It names the lane, its reason, model and effort, and each subject with its paths' count and procedure.

TJ reads one `[review]` table in `.tjentic/config.toml`, at the base branch, and refuses the old `review` and `review-documents` keys, naming the key that replaced each. The paths choose only which paths the `design` and `critical` procedures review:

```toml
[review]
code = "<plugin>:<skill>"
critical = "<plugin>:<skill>"
documents = "<plugin>:<skill>"
design = "<plugin>:<skill>"
design-paths = ["designs/**"]
critical-paths = ["src/**", "migrations/**"]
```

Each key is optional:

- **Procedures.** A subject without a key follows TJ's own instructions, never another subject's procedure. The second pass follows each subject's procedure for its paths.
- **Patterns.** A pattern matches the whole path of a file, case-sensitively: `*` within one folder, `**` across any number. A pattern with no `*`, `?` or `[` matches that path and every path under it, so `migrations` covers `migrations/**`.
- **Refused patterns.** TJ refuses a pattern that no file's path could match:
  - one that starts with `/` or `./`;
  - one that is empty, is `.`, or has an empty, `.` or `..` part, as `src//**`, `src/./**` and `../x` do;
  - one that ends in `/`, such as `designs/`: write `designs`, or `designs/**` for the files under it.
- **Empty lists.** TJ refuses `design-paths = []` and `critical-paths = []`, since a list that names no path does nothing. Leave the key out instead.
- **No paths by default.** Without `design-paths` no path is a design, and without `critical-paths` no path is critical. So TJ refuses a `design` or `critical` procedure set without its paths, since it could never apply.
- **No paths without their procedure.** The paths once chose the review's lane, which `--lane` replaced on 14 December 2026. So TJ refuses `design-paths` without `design` and `critical-paths` without `critical`, naming `tj review --lane`: set the procedure or remove the paths.

`tj review` needs Git 2.41 or newer. TJ fetches the pull request's head and the base branch from the repository's GitHub URL, not from a remote, so for a private repository git needs an HTTPS credential for github.com (`gh auth setup-git` gives it yours). It fetches only those two commits and their history into a new, empty repository under `reviews/` in TJ's cache folder (`~/.cache/tjentic` on Linux, `%LOCALAPPDATA%\tjentic\cache` on Windows), checks the head out there, detached, and removes it afterwards; the next review removes a folder that a killed review left. None of your branches, stashes or work in progress is in it, and no git hook or filter of yours runs there. It reviews the whole pull request, from its merge base with the base branch to its head, never only what changed since an earlier review. Your own folder and your other worktrees are never touched.

The review runs two headless passes of the client on the lane you state, as above, with the model and effort the `[lanes]` table of your `config.toml` gives it: by default Claude Sonnet at `high`.

1. Claude Code's built-in reviewer, `/code-review`.
2. A check of the change against the conventions of the plugins a session in your clone loads, each TJ's own copy at its marketplace pin, as above. It returns the findings in TJ's own JSON shape.

**Which plugins the comment names:**

- **Applied:** those at the pins of the [marketplace the base branch declares](../project-standards/README.md#project-selection), whatever the pull request says of it. Your clone's personal layer names the marketplace only where the base branch uses none.
- **Not reviewed against:** any other plugin the repository selects.
- **Never named:** one that only your clone's personal layer selects. It is named on your terminal, and the comment only counts those applied. A finding, or an issue TJ files, says only that the convention is one your clone selects, though the reviewer's own words could still quote it.

**What a pass can reach:**

- It sees the pull request's base and head and nothing else of your machine. Claude has only its Read, Grep and Glob tools, reads only the review's repository, and gets the diff from TJ.
- It keeps no transcript, loads neither your client settings nor the pull request's, and starts no MCP server.
- It gets no GitHub or Azure DevOps token from your environment (`GH_TOKEN`, `AZURE_DEVOPS_EXT_PAT` and the like).
- Claude adds the signed-in account's email to every pass's context and offers no setting to leave it out, so text in a pull request could steer the reviewer to repeat it in a finding. The [plan](../../plans/migration/PLAN.md) records that gap.

A repository names the procedure the second pass follows for each subject in the `[review]` table of its committed `.tjentic/config.toml`, shown above, which TJ reads at the base branch, so a pull request can't change its own review. The old `review` and `review-documents` keys are refused, naming the line and the key that replaces each.

TJ posts one comment naming the head and the range, then sets the head's `review` commit status, linked to that comment. Reviewer text in the comment is shown as code, so nothing in it can mention anyone, link or embed, and a character that could hide or reorder text is shown escaped, such as `\u{202e}`, in a finding's location and in the list of unread paths:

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

`tj review` also exits 2 when it stops before setting a status, for example when `gh` isn't signed in, the head moved or the pull request is closed or merged, so exit 1 always means a finding blocks the merge. Ctrl-C, closing the terminal or a `SIGTERM` stops the passes and sets `error`. When GitHub refuses the comment, or doesn't confirm that it posted it, `tj review` prints it in the terminal and says which, so its findings aren't lost.

While a review runs, from its start until its verdict is posted, TJ holds the operating system's idle-sleep block:

- It is a systemd-logind `idle` lock on Linux, a power assertion on macOS and an execution state on Windows.
- Sleep you ask for, such as the power menu or closing the lid, still happens.
- When TJ can't take the block, or the computer takes longer than 15 seconds to answer, it prints one line saying why and the review goes on. Ctrl-C stops the wait.
- A desktop that decides automatic suspend from its own session inhibitors rather than logind's, as GNOME may, can still suspend during a review, with no line printed.

A status belongs to one commit, so a new push needs a new review. When the pull request moves on while a review runs, `tj review` and its comment say so. A repository's ruleset can require the `review` status.

The status is set with your own `gh` login. A Claude session that `tj claude` starts refuses `gh api` calls on commit statuses, reads included, so agents read the result with `gh pr checks`. That refusal is a guardrail, so the gate stops mistakes, not an agent that forges the status on purpose; the [plan](../../plans/migration/PLAN.md) records that gap.
