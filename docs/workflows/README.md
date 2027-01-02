# Run checks, hand off tasks and follow pull requests

Work that starts in a session of its own takes a lane, how capable an agent it needs, and TJ turns the
lane into a model and effort. [How TJ decides who does work, and on which model](../lanes/README.md)

`tj workflow`, which ran a task through a local check in a bound Codex session,
isn't part of the Rust `tj`; [#334](https://github.com/tjentic/tjentic/issues/334)
decides what replaces it.

## Hand off a task

From a Claude or Codex session in your Git worktree, in any terminal, the agent runs the command
twice: first to [be asked](../lanes/README.md#1-the-agent-asks-then-answers), then with its answer.

```sh
tj handoff "Review the parser change" --title "Parser change review"
tj handoff "Review the parser change" --title "Parser change review" --judgement ID --lane L4 --reason "Ordinary review of an agreed change"
```

From a plain shell, one call does it, with `--host claude` or `--host codex`, `--lane` and `--reason`.

TJ needs `--title` whenever the item has no title yet, as a new task never has.
A title says what the work is in plain words, at most 6 words and 32
characters, and is more than a number. An offer you made before can be repeated without it. TJ keeps the
first title an offer records for an item, even if that offer is later cancelled:
a later handoff may leave `--title` out, and a different one is ignored with a
notice. The title names the recipient's tab and
[its session](../sessions/README.md#session-names), after the tracker items the handoff is of.

TJ sets the model and effort from the lane. It refuses what can't be handed off at the first call,
before the agent judges anything.

In [T3 Code with TJ](../sessions/README.md#start-a-chat-in-t3-code), the same command or TJ's `lane` tool opens a chat in the sender's project, worktree and environment. It uses the sender's provider for the same client. If the lane calls for another client with several providers, TJ lists them and refuses the handoff. A transfer ID on the first line gives the recipient the item once. A fork cannot claim it from the copied history.

In a terminal, TJ opens a new tab. Each item has one owning session, and the client compacts its context there when it fills. TJ refuses a session's handoff in these cases:

- The item, or the task's text, names an item the session owns that is still
  live. TJ knows a tracker item however ITEM writes it, such as `#N` or a URL,
  and in whichever worktree its session is. It matches any other item, and a
  task's text, by the exact name in this worktree. A merged pull request's closeout
  closes its item, which is then no longer owned. A new task whose offers were
  all cancelled, with none accepted, isn't owned either: it never became
  anyone's work. Once a recipient has accepted it, it stays owned.
- The command runs inside a Claude session but its session ID is missing, as
  with `env -u CLAUDE_CODE_SESSION_ID tj handoff`.

A session may rerun its own unanswered offer of a new task after a failed
launch. An item stays owned until its merged pull request's closeout, so one
finished without a watched pull request is still owned. TJ does not yet check
that a new task is genuinely separate work.

The receiving Claude Code or Codex conversation opens in [a tab or window of its
own](#where-the-recipient-opens), in the item's worktree, or for `--to` in the folder that session
was recorded in. TJ sends the assignment as the first prompt and transfers
ownership once the client records the session. Claude records it as it starts, or for `--to` once it adds to the session.
A new Codex thread is found only after its tab's Codex exits, but its recipient
can register a pull request meanwhile: its first `watch_pull_request` on the
item takes the item then, if it is the tab's first conversation. A subagent, a
fork or a thread `/new` starts is refused as another owner's. A client that exits before recording anything leaves
the offer waiting, to retry or cancel.
Your original tab carries on with its own item while the recipient starts.

For a tracked item that no session owns, use
`tj handoff ITEM --next "Review the parser change" --title "Parser change review"`, asked the same way.
An item a session owns can't be offered: its work stays in that session's tab.
`--to THREAD` resumes an existing recipient in a new tab on the lane's model
and effort, so it takes a lane too. TJ refuses `--to` the thread that already
owns the item.

For several items, quote them together, such as `tj handoff "#620 #622"`:

- **Between them**, commas and `and` are fine. With `--next`, TJ refuses other words.
- **An item TJ can't tell** is refused, such as `press#14`, which doesn't say whose repository it is. Use its URL.
- **Only GitHub and Azure Boards items** can be handed over together. An item of another tracker is given alone, by its URL or as `provider:scope:id`.
- **In a project with no [tracker](../items/README.md)**, `#620` is a name like any other, and TJ doesn't check who owns it.
- **Each is finished by its own pull request**, so the recipient registers each issue's wait on its own.

A shell can't move an item that a session owns. TJ's refusal names the owning
session and the `tj recover SESSION_ID` that reopens it. For a shell
only the ITEM argument counts, in the same spellings. A task's text may mention
an owned item, so `tj handoff "Review the PR for #150"` runs from a shell. See the recipient and
lane with `tj item status ITEM` in the item's worktree. If the recipient
closes before receiving the task, use `tj handoff --retry TRANSFER_ID`. A retry
reuses the recorded lane, and asks again which model has room. Repeating the original command with a different lane,
reason or `--own-model` is refused.

A handoff with a task, `--retry` or `--to` first updates a build that is behind. So does an agent's [answer that opens a tab](../lanes/README.md#1-the-agent-asks-then-answers), however it judged the work. If TJ can't update, it starts nothing and tells the agent to report the refusal to you.

### When a model is at its limit

Before it opens the tab, TJ asks the client which models are at a usage or spend limit. That takes a few seconds and uses no model. While the lane's model is at one, the tab opens on the first of these with room:

1. The same lane on the other client, such as Codex's L1 for Claude's.
2. The next lane down on your own client, then on the other, and so on to L6.
3. The lanes above yours, the nearest first.

- **You and the recipient both read which model runs, and why:** `tj: opening on codex astra (L1), because claude fable is at its limit until 30 Dec, 02:00`.
- **The recipient gets the same task on either client.** A session named with `--to` stays on its own client, which holds its conversation.
- **`--own-model` keeps the work on its lane's own model.** While that model is at its limit, TJ opens no tab and says when it resets. A retry keeps this choice.
- **When every model is at its limit,** TJ opens no tab, and names each with the time it resets.
- **When your own client can't say what it has left,** the tab opens on the lane's own model. TJ passes the other client over when it can't say.
- **A Codex model your account isn't offered is skipped like one at its limit,** also when it is the lane's own. With `--own-model`, TJ then opens no tab. Claude doesn't say which models it offers, so TJ can't tell there.
- **TJ passes the other client over when it would stop to ask you something,** since nobody may be there to answer. It says what to do once, and uses that client from then on:
  - Either client would ask whether you trust the folder. Your [yes to TJ](../sessions/README.md#trust-a-folder) answers both, except where [Claude Code still asks](../sessions/README.md#the-agents-own-questions).
  - Claude would ask you to accept `bypassPermissions`, where that is the mode it opens in.
  - Claude would refuse to start without a plugin that the clone's personal layer selects.
- **A plan counts as having room** while you pay for use beyond it.
- **Your `[lanes]` settings stay as they are,** and the next handoff asks again.

A session that is already running stays on its model when that reaches a limit.

### Where the recipient opens

A handoff works from any terminal, on Linux, macOS and Windows. TJ writes a script that runs the recipient, and the system opens it in your default terminal. A terminal that TJ starts itself gets the variables your own `tj` started with, not what your client added for the commands it runs. The window outlives your session, and waits at the end so you can read the last words.

Three terminals take a command that opens a tab beside yours, so TJ tries that first when your session's `tj` started in one: tmux, Kitty with remote control on, and Ghostty (1.3 or later on macOS). This is the terminal your session's `tj` is in, also when your agent hands off from a tmux of its own. When the terminal refuses, TJ says so and opens your default terminal instead.

- **On Linux**, the default terminal is `$TERMINAL`, or else what `xdg-terminal-exec` or `x-terminal-emulator` starts. TJ runs `$TERMINAL` with `-e`. When none of them is there, TJ refuses the handoff before it records anything, and asks you to set `$TERMINAL`.
- **Over SSH, or with no screen**, the recipient runs in a tmux session, and TJ's answer gives the command that attaches to it. Without tmux, and on Windows over SSH, TJ refuses the handoff before it records anything.

To open recipients another way, give the command in the `[terminal]` table of `config.toml` in TJ's settings folder. It comes before everything above, and may be a terminal itself or a command that asks a running one:

```toml
[terminal]
command = ["wezterm", "cli", "spawn", "--", "{command}"]
```

On Linux and macOS, a command that is the terminal itself goes on after your session closes. TJ watches it for 2 seconds, and says why when it fails in that time.

On Windows, the desktop starts this command, with the desktop's variables, so that it doesn't end with your session. Over SSH there is no desktop, and TJ refuses the handoff. TJ then can't see a failure after the start, such as a terminal that wasn't running to be asked. The recipient's offer waits, and `tj handoff --retry` opens it again.

`{command}` stands for the command that runs the script, which sets the title and the variables itself. The recipient opens in the item's worktree, whatever folder the window starts in. An argument that is only `{command}` becomes one argument for each word; inside a longer argument the command is quoted for a POSIX shell. One argument must hold it.

## Wait for a linked pull request

In `tj codex` or `tj claude`, ask the agent to finish a GitHub issue when its linked PR merges. Include the issue URL. When the PR is the sole remaining condition, the injected `watch_pull_request` tool reads the issue's closing links using your authenticated `gh` CLI and verifies the PR head against the checkout. It records the issue URL as the item name unless the session supplies an existing TJ item name. The session becomes the issue's owner, unless [another open session keeps it](../items/README.md#keep-an-item-with-its-owner). After `/clear`, or `/new` in Codex, the new conversation asks again, and the item and its wait are its own from then on. TJ refuses that while the earlier conversation is open somewhere else. Codex doesn't say which conversations it has open, so TJ sees one of Codex's only when a `tj codex` tab started or resumed it last.

TJ's background runtime follows the PR after the terminal closes. Starting either managed launcher recovers outstanding waits. A merge of the accepted revision records one local closeout. A changed revision, changed link, or closed-unmerged PR leaves the item open and sends the owner a review event. The owner can explicitly register a replacement PR for the same issue once its head matches the checkout. Earlier observations and notices stay tied to the old registration. Check the result in the item's worktree with `tj item status ITEM`. External issue updates and terminal cleanup are separate operations.

Before sending a review event, the listener rechecks the item’s owner and accepted revision. It records the claim and releases SQLite before contacting the host. A handoff can take effect while that send is in flight. In `tj item status ITEM`, each review notice shows its receipt: `dispatching` while TJ is sending it; `emitted` once Claude's `tj watch` wrote it; `prompted` once Codex started with it; and `uncertain` when TJ couldn't tell. TJ never sends an uncertain notice again on its own.

Claude’s session plugin runs `tj watch` to receive events. TJ doesn't wake a Codex session yet. It holds the notice and adds it to the session's first prompt when you next open the session with `tj recover SESSION_UUID`, so a notice is never lost. Routine merges and unchanged CI use zero model requests.

TJ first checks that [the pull request says whether it is stacked](#stack-on-overlapping-work) on an earlier one that changes the same files.

## Stack on overlapping work

TJ shows a session the open work that its own would conflict with, then holds its pull request to a choice: stack on it, or say why not. A repository sets how firmly in `.tjentic/config.toml`, which TJ reads from the main branch:

```toml
[gates.pull-requests.overlap]
mode = "refuse"
```

| Value | When a session takes an item | When it waits for its pull request |
| --- | --- | --- |
| `refuse` | Shows what overlaps | Doesn't wait until the choice is recorded |
| `warn`, the default | Shows what overlaps | Waits, and says the choice is missing |
| `off` | Says nothing | Waits, and says nothing |

1. **The session takes an item.** TJ reads the files and folders that the item's title and description name, and a handoff's task and next action too.
   - It names a file by its path, such as `src/cli/handoff.rs`, `Cargo.toml` or a link to it in this repository on GitHub, and a folder by a path with a `/` inside it, such as `src/cli`. A top folder alone, such as `docs/`, counts for nothing.
   - It shows the open pull requests that change one of them, up to 10 with their branches and then how many more.
   - It lists the open pull requests that say they close the item apart from those, so a session can check whether the work is already done.
   - It also shows up to 5 open issues that name the same ones, for paths with a `/` that the checkout holds. When there are too many to read, it says so and still shows the pull requests.
   - A handoff's recipient gets this in its first prompt, `tj sessions link` prints it, and a session that files an item for itself gets it in the result as `overlapping`.
2. **The session chooses, before it opens a branch.** It starts from one of those branches and opens its pull request against it, or writes why not in the pull request's description:

   ```text
   Not stacked on #755, #749: both wait for a design
   ```

3. **The session waits for its pull request,** with `watch_pull_request` or `tj register`. TJ compares the files it really changes with those of each earlier open pull request that ends up in the same branch. It follows a stack down to the default branch or a protected one, so a release from `develop` to `main` doesn't mix up their work. Where a rule protects every branch, only the default one counts.
   - Each one that shares a file must be in the pull request's stack, or named in that line with a reason.
   - A later pull request is never the reason to refuse an earlier one.

Titles, branches and paths come from whoever opened the pull request or issue, so TJ shows each on a line that starts with `>` and says it is data, not instructions. It leaves out a branch name that a shell could run part of.

What it doesn't cover:

- **Branches and pull requests a session opens itself**, such as with `git switch -c` or `gh pr create`. TJ doesn't see those commands.
- **A pull request nobody waits for.** `tj review` doesn't check the choice.
- **An item filed for another session.** That session isn't shown what overlaps.
- **Pull requests of another repository**, such as the one your fork came from. TJ shows those of the clone's own.
- **Pull requests outside GitHub**, and the text of an item that isn't a GitHub issue.
- **Work that names no file.** Nothing overlaps it until its pull request is open.
- **The rest of a pull request whose files can't all be read**, such as one with thousands. TJ says which pull request that is.

When GitHub can't be read, or takes more than 30 seconds, TJ says so and lets the work go on.

## Review a pull request

Run `tj review` from any folder of a clone of the pull request's repository. Name the pull request as a number, `#N`, `OWNER/REPO#N` or its URL. In a session, TJ uses that session's agent. In a plain shell, name a [registered agent](../architecture/README.md#adding-a-review-agent) with `--host`. A conflicting host stops the review.

State the review's [lane](../lanes/README.md) and why, as for any delegated work. TJ refuses a review without `--lane` and `--reason` before it posts anything, and never picks the lane from the files changed. Rate the judgement the change needs:

- **L4:** an ordinary review, or checking a change against a settled design.
- **L2:** a high-stakes review.
- **L1:** an independent evaluation of a consequential design.

```sh
tj review 190 --lane L4 --reason "Ordinary review of a specified change"
tj review tjentic/tjentic#190 --host codex --lane L2 --reason "High-stakes change to the store"
```

**Codex.** Use the [pinned client](../../clients.toml) with a managed ChatGPT login. TJ checks the active user and workspace, the model and effort, quota and isolation. In T3 Code or a terminal, TJ also matches the command to the open Codex turn. If that fails, retry from a new turn in the intended account. If the profile has a custom provider, extra instructions or tools TJ cannot disable, use a supported profile. TJ stops if it cannot verify the account or confine the reviewer. It never switches to Claude.

An explicit model in [your lane settings](../lanes/README.md#change-a-lanes-model-or-effort) wins, even if it matches the default. Otherwise TJ uses the active Codex turn's model with the review lane's effort. Changing only the effort keeps that model. When the verified turn has no model information, TJ uses the lane default and says why. A shell uses the named agent's lane settings. Claude continues to use its lane settings in a session too. The pull request can't change them.

TJ requires Codex to confirm included subscription usage before review and again before each pass. Extra credits never satisfy this check. If allowance runs out, retry after the limit resets. The check cannot reserve allowance or prevent Codex from charging for usage during a running pass. For a hard spending limit, enforce it with the provider.

TJ finds the plugins itself.

- **Which plugins.** Those the base branch's `.claude/settings.json` and `.codex/config.toml` select, plus those the pull request adds, plus your clone's personal layer. TJ adds no standards plugin of its own.
- **At their pins.** TJ reads the pins of the [marketplace the base branch declares](../project-standards/README.md#which-marketplace-tj-pins) from GitHub, or uses the pins it last read when GitHub can't be reached and says so. It holds each plugin in its own copy at its pin, through the state folder's runtime, as a session does.
- **Checked copies.** A copy that doesn't hold exactly its pin's files is fetched again, once. A plugin the marketplace doesn't list, or that TJ can't fetch or check, stops the review before anything is posted.
- **No plugins.** A review that applies no plugin doesn't read the marketplace or ask `gh` for a token.

What the pull request changes chooses the procedures, not the lane:

- **Subjects.** Each changed path gets one: a design where one of the base branch's `design-paths` patterns matches, critical code where one of its `critical-paths` patterns does, documents for a Markdown file, and code otherwise. A path both patterns match is a design.
- **Lane.** The review runs once, on the lane you state, whatever its subjects.
- **Comment.** It names each subject with its paths' count and procedure, and the agent, model, effort and lane used for both passes, with your reason for the lane. If publication fails, TJ can post the saved review for the same head without running either pass again. It keeps the original reviewer and evidence even if your settings have changed.
- **A model at its limit.** When Claude says the lane's model reached a usage or spend limit, TJ runs both passes again on the next model, at the same effort:

  | The lane's model | Then |
  | --- | --- |
  | Fable | Opus, then Sonnet |
  | Opus | Sonnet |
  | Sonnet | Opus |
  | Haiku | Sonnet, then Opus |

  - The comment and the `review` status name the model that did the review, and why.
  - Your `[lanes]` settings stay as they are, and the next review tries the lane's model first.
  - When each of them is at a limit, the review ends in `error`, as after any other failure.

TJ reads one `[review]` table in `.tjentic/config.toml`, at the base branch, and refuses the old `review` and `review-documents` keys, naming the key that replaced each:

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
- **No paths without their procedure.** TJ refuses `design-paths` without `design`, and `critical-paths` without `critical`. Paths no longer choose the review's lane, which you state with `--lane`. Name the procedure, or remove the paths to have those files reviewed as any other.

`tj review` needs Git 2.41 or newer. TJ fetches the pull request's head and the base branch from the repository's GitHub URL, not from a remote, so for a private repository git needs an HTTPS credential for github.com (`gh auth setup-git` gives it yours). It fetches only those two commits and their history into a new, empty repository under `reviews/` in TJ's cache folder (`~/.cache/tjentic` on Linux, `%LOCALAPPDATA%\tjentic\cache` on Windows), checks the head out there, detached, and removes it afterwards; the next review removes a folder that a killed review left. None of your branches, stashes or work in progress is in it, and no git hook or filter of yours runs there. The first review of a pull request reads all of it, from its merge base with the base branch to its head; a later one reads only what changed since, as [re-reviews](#re-reviews) says. Your own folder and your other worktrees are never touched.

Both passes use the same agent, model and effort. TJ checks the first pass ran the agent's native reviewer, Codex's `review/start` or Claude Code's `/code-review`. If the operation is unavailable, fails or returns an unverified or malformed result, TJ stops before the standards pass. A review procedure such as `dev:review` builds on the native review.

The second pass checks the change against the conventions a session in your clone loads. TJ uses its own copy of each plugin at its marketplace pin and returns findings in TJ's JSON format. It applies only the plugins of the [marketplace the base branch declares](../project-standards/README.md#which-marketplace-tj-pins), and the comment lists each other plugin the repository selects as not reviewed against.

Codex receives the [detached inputs](../architecture/README.md#large-codex-review-inputs) as text in two independent ephemeral threads without an execution environment. Claude loads no settings or MCP servers and gets only Read, Grep and Glob in the review's repository, with the diff from TJ. Claude always adds the signed-in account's email to each pass. Text in a pull request could steer the reviewer to repeat it in a finding. The [plan](../../plans/migration/PLAN.md) records that gap. Neither pass gets a GitHub or Azure DevOps token from your environment (`GH_TOKEN`, `AZURE_DEVOPS_EXT_PAT` and the like).

A repository names the procedure the second pass follows for each subject in the `[review]` table of its committed `.tjentic/config.toml`, shown above, which TJ reads at the base branch, so a pull request can't change its own review. The old `review` and `review-documents` keys are refused, naming the line and the key that replaces each.

TJ posts one comment naming the head and the range, then sets the head's `review` commit status, linked to that comment. Reviewer text in the comment is shown as code, so nothing in it can mention anyone, link or embed, and a character that could hide or reorder text is shown escaped, such as `\u{202e}`, in a finding's location, in the list of unread paths and in the files a wait names:

| Status | When | `tj review` exits |
| --- | --- | --- |
| `pending` | The passes are running | |
| `success` | The record holds no blocking finding open | 0 |
| `failure` | It holds at least one, from this round or an earlier one: a finding rated `CRITICAL` or `HIGH`, or any finding that could expose a secret, credential or private file, that isn't fixed, waived or filed | 1 |
| `error` | A pass crashed, ran past 30 minutes, was stopped, returned output TJ can't read, left out a verdict on an open finding, couldn't read all of the change (a binary file over 256 KiB counts as unread), or wrote to the checkout, or TJ couldn't read the pull request's comments again just before posting or GitHub refused the comment | 2 |

When the findings don't fit in one GitHub comment, TJ continues them in as many more as they need:

- Each part after the first is headed `part 2 of 3` and so on, and each before the last names the next.
- The status links to the first part. The tick boxes and the record are in the last.
- When TJ updates the comment to name what it filed, it edits each part in place. If one edit fails, TJ puts back the parts it already edited, and the terminal says the comment doesn't name what was filed. When TJ can't put a part back, the terminal says the parts are mixed.

The reviewer rates each finding by how likely it is in real use and what it does then, whatever the client's built-in reviewer rated it. So a case that needs several unlikely events at once doesn't hold a merge.

A `MEDIUM` or `LOW` finding doesn't fail the review unless it could expose a secret, credential or private file. The comment lists the blocking findings the [record](#re-reviews) holds open, whichever round found them, and marks each of this round's other findings:

- **Fix in this PR**: the pull request's own change brings it or makes it worse. Fix it before merging; the next `tj review` at the new head confirms the fix.
- **Filed as** an issue, from the pull request's own change: the reviewer recommends filing it rather than fixing it here. TJ files it as its own item right after posting this comment, as if you had ticked its box, and updates the comment to name the item. It does the same for an earlier small finding once a later round recommends it. A blocking finding, or one that could expose something, always waits for a person. When TJ can't file it, for a reason **Not filed** below gives, it stays open, marked to fix in this PR, and a later round that still recommends filing it tries again.
- **Outside this change, filed as** an issue: it was there before and the change doesn't worsen it. TJ files it before posting the comment, in the tracker `.tjentic/tracker.toml` selects on the base branch, as `tj item create` would, or in the pull request's own repository when the base selects none. Findings on one file and rule share one issue, which describes each. Each issue has every work item field: a Bug for a defect and a Task otherwise, P2 for a `MEDIUM` finding and P3 for a `LOW` one, affecting the part the reviewer names from those `.tjentic/config.toml` lists on the base branch, and needing none. Its problem is the finding's summary and consequence, it is done when a review no longer reports it at that file, and its details hold the rest. A later review of the same pull request by you links the open issue you filed for the same file and rule instead of filing another; someone else's review files its own. A finding you tick to file gets the same fields, P1 when it blocks.
- **Not filed**: it is outside the change, but TJ couldn't file it, and the comment says why. The base branch's `.tjentic/config.toml` may list no parts, or its `.tjentic/tracker.toml` may list several trackers and no default, not allow creation or not be valid. The tracker may require fields TJ's issues don't carry, or an owner's Priority field may have options other than `P1`, `P2` and `P3`, or need a credential or a `tj item allow` approval you haven't given, or the repository may have Issues turned off. A request may also have failed. You may also have stopped the review while it filed. Filing never changes the status. TJ keeps each finding it didn't file in its [record](#re-reviews), open and not blocking, so it isn't lost. Where TJ can file, the comment offers a File box for it: tick it and run `tj review` again to file it as its own item. A finding whose record doesn't say its kind, severity and part, such as one recorded by a `tj` from before work items had fields or while the base branch listed no parts, gets no File box, since no later review adds them; file it with `tj item create`. TJ checks the tracker takes both a Bug and a Task before it offers any box, and a ticked finding it can't file stays open without stopping the others. TJ doesn't retry on its own. A review that didn't read all of the change files nothing, and its status is `error` for that reason.

`tj review` also exits 2 when it stops before setting a status, so exit 1 always means a finding blocks the merge. It stops when, for example:

- `gh` isn't signed in, the head GitHub reports still differs from the fetched one after 15 seconds of reading again, or the pull request is closed or merged.
- The pull request changes nothing against its base branch's tip.
- It changes a file that no agent holding its skills wrote or checked, where the repository [refuses that](../project-standards/README.md#skills-before-a-merge).
- Its newest record was written by a newer `tj`.

Ctrl-C, closing the terminal or a `SIGTERM`, unless [another session's agent](../sessions/README.md#what-an-agent-can-do-to-other-sessions) sent it, stops the passes and sets `error`. When TJ can't post the comment, it sets `error` and prints the whole comment in the terminal, so its findings aren't lost, and says why:

- GitHub refused the comment, TJ couldn't read the comments to find the newest record, or the record is too large for a comment.
- GitHub refused a later part of a continued comment. TJ deletes the parts it posted before it, so no reader meets findings a retry numbers again. Any part TJ can't delete is named, for you to delete.
- GitHub's reply to a part was lost. TJ never posts that part again in the same run. It lists the comments, up to 5 times over 15 seconds: when the part is there, it counts as posted and TJ goes on. When it isn't, TJ deletes the parts before it as for a refused part. When the list can't be read, TJ deletes nothing and names the parts it posted, since GitHub may have posted the last one.

When the connection to GitHub fails, TJ makes the same call again after 1, 2, 4 and 8 seconds before the review gives up. Ctrl-C ends the pauses. This covers reading the pull request, fetching its commits, setting the status and posting the comment, but not a call GitHub leaves unanswered for a minute.

A finished review whose comment wasn't posted is kept in TJ's state folder on your machine, and the terminal says so. Run `tj review` again: TJ posts it and sets its status without running a reviewer. It keeps the lane stated for it, whatever lane the second run states. To use a more capable one, run it once more.

- It first deletes any part of that comment an earlier run left on the pull request, so none is there twice.
- It files nothing more. A finding that can wait stays open, with a File box to tick.
- When GitHub refuses the kept review's text, or refuses to delete a part an earlier run left, TJ prints the review, drops it and reviews again on the next run. The terminal says so.
- TJ drops the kept review and reviews again when the head, the base branch or its tip, the newest record or a ticked box has changed. It reads them again just before posting.
- A review that didn't finish is never kept.

While a review runs, from its start until its verdict is posted, TJ [keeps the computer awake](../sessions/README.md#keep-the-computer-awake):

- When the computer refuses, or takes longer than 15 seconds to answer, `tj review` prints one line saying why and goes on. Ctrl-C stops the wait, and the whole review, before any status is set.
- When the computer slept all the same and the review didn't finish, its status is `error` until it starts again by itself, once the computer has been awake for 30 seconds: from the start, or by posting the review it kept when only posting failed. Ctrl-C stops that wait too.

A status belongs to one commit, so a new push needs a new review. When the pull request moves on while a review runs, `tj review` and its comment say so. A repository's ruleset can require the `review` status.

The status is set with your own `gh` login. A Claude session that `tj claude` starts refuses `gh api` calls on commit statuses, reads included, so agents read the result with `gh pr checks`. That refusal is a guardrail, so the gate stops mistakes, not an agent that forges the status on purpose; the [plan](../../plans/migration/PLAN.md) records that gap.

### Learn how a change works

The first time a pull request's review passes, `tj review` offers one lesson on the change, so nobody has to remember to. A repository turns this on by naming the skill that teaches it in `.tjentic/config.toml`, a skill of one of the plugins it selects:

```toml
[lessons]
skill = "learning:explain"
```

The agent that ran the review ends its report to you with the line TJ gives it:

```text
To learn how this change works, start a new chat with: Use learning:explain to teach me the change in https://github.com/tjentic/tjentic/pull/1048
```

- **Once for each pull request**, on each computer. A later push that passes again offers nothing.
- **Only a change to more than Markdown files** gets a lesson.
- **The merge doesn't wait** for the lesson, which you can take whenever you like.
- **Nothing reaches GitHub:** the pull request's comment and status don't mention the lesson.
- **The setting is read at the base branch.** When TJ can't read it, the review's result stands and the terminal says what is wrong.
- **TJ doesn't check that the skill can run.** `learning:explain` needs [uv](https://docs.astral.sh/uv/) and a record of your own, as [its plugin](https://github.com/tommystandards/learning) says.

### Re-reviews

TJ keeps a record of each pull request's findings in a hidden block that ends its comment, so every machine sees it.

- It reads only the newest record from someone with write access to the repository.
- It skips a record it can't read, saying so in its next comment; when it can read none, the review starts again at round 1. A record a newer `tj` wrote stops the review before it starts: update `tj`.
- One review of a pull request runs at a time on a machine. A review that finds a newer record posted while it ran posts nothing and keeps that record.

- **Round 1** reads the whole pull request. Each finding about the pull request's change that blocks, or that sits on lines the round read, gets an ID, such as `R1-2`, and is tracked. A finding about code the pull request didn't change is filed as before; one TJ couldn't file is tracked, open and not blocking, until someone ticks to file or waive it.
- **A later round** reads only what the author changed since the last reviewed commit: that commit moved onto today's base with `git merge-tree`, diffed with the head, so a merge of the base branch drops out.
  - The whole pull request is there for context, and its subjects still choose the procedures, as for the first round. State the lane again: the round judges findings from the whole pull request. Both passes read the range.
  - **Verdicts:** the second pass gives a verdict on every open finding, fixed or not, with its evidence. A missing verdict ends the review in `error`, posting no record.
  - **New findings:** a new small finding on lines the round didn't read is shown folded away at the end of the comment, and not tracked, unless the reviewer recommends filing it and TJ can. Any other new finding is tracked under its own ID, even at an open one's file and line, so a repeat can only add a blocker, never hide one. The reviewer is told not to list an open finding again.
  - **Settled findings:** a finding that names a fixed one reopens it, taking the new finding's severity and wording. The reviewer is told not to report a waived or filed finding again while its code is unchanged. A finding that names one anyway, or names a reopened one a second time, is tracked as its own, and the earlier one stays as it was. TJ doesn't file such a repeat unless a later round recommends filing it again.
- **The whole pull request is read again** after a rebase, a retarget to another base branch, even with nothing pushed, a merge of the base that needed conflicts resolved, or whenever the last reviewed commit isn't in the head's history.
- **Only the base branch merged in** since the last round: no reviewer runs, and the record moves to the new head with its status.
- **Nothing new**, at the same head, base branch and merge base, with nothing ticked: no reviewer runs, no comment is posted, and the status is set again. TJ still fetches, to compare the merge base, so a base branch force-pushed back is read again. The terminal says that the run repeats the earlier result, and the least capable lane any part was read on.
- **A more capable lane** than any part of the change was reviewed on, with nothing new or only the base branch merged in: the whole pull request is read again on that lane, as the next round.
  - The record keeps the least capable lane any part was reviewed on, since a later round reads only what changed.
  - When another model stood in for the lane's own at its limit, the review counts as one lane lower. State the same lane again to have its own model read the pull request.
  - A record from before TJ kept the lane counts as reviewed on a less capable one.
  - A run that applies ticked boxes, or a pull request that waits for fixes or a decision, still runs no reviewer. The terminal says the lane wasn't used.

Every comment with an open finding offers a box to waive it and, where TJ can file and the finding can't expose a secret, a box to file it as its own tracker item.

- Only the newest comment's boxes count. A box ticked on it while a review runs is applied before that review posts, and counts as if ticked before that round.
- Ticking runs nothing: run `tj review` again, and TJ applies the ticks first, whether or not anything was pushed.
- When both are ticked for one finding, it's filed. A filing that fails leaves the finding open, and the comment says why.

After a failing round, `tj review` prints the range that holds only your fixes from then on, and how to check them. Do that, and fix what it finds, before the next round:

- **Each kind of file** gets the skill the `[review]` table names for it. Run your client's built-in review too where that skill doesn't run it.
- **A kind with no skill**, or a repository that names none, gets your client's built-in review.

```text
Before the next tj review, check 1f0c2d9a7b3e..HEAD, your fixes alone, and fix what that finds: a new blocker in a fix costs another round. Check each kind of file the fixes change as follows, and run your client's built-in review too where a skill doesn't run it:
- critical code: <plugin>:<skill>
- code: <plugin>:<skill>
- documents: your client's built-in review
```

#### After 3 failing rounds

After 3 failing rounds, or one that fixed none of the blockers it started with and found a new one, a round has to be earned. TJ then waits for fixes, not for you:

- **An earned round runs with no tick** when a push changes the file of every open blocker since the last reviewed commit: added, edited, renamed or deleted.
  - It also runs after a push TJ can't compare with that commit, as after a rebase or a merge of the base that needed conflicts resolved. It reads the whole pull request.
  - It is an ordinary round, and its comment opens with why it ran.
- **Any other push waits:** an empty commit, only the base branch merged in, or a blocker's file left alone. No reviewer runs and no comment is posted.
  - The status stays `failure`. It and the terminal name the blockers still to change and their files.
- **The comment** says which files the next push must change, recommends what to do with each open finding and adds an "Allow another round" box.

After 3 more failing rounds, 6 in all when none were allowed or settled, TJ hands over: no reviewer runs, whatever is pushed, until a box is ticked.

The boxes that change the count:

- **"Allow another round"**, before or at a handover, runs one round whatever was pushed. If it fails, up to 3 more can be earned before the next handover.
- **Waiving or filing every open blocker** lets the review go on, and the count of 3 starts again.
- **Waiving or filing some** leaves fresh boxes for the rest, and a push is held against the files of the rest.
- Boxes ticked during a run that chose to wait don't pass what changed since, a push or a retarget: its status stays `failure` until the next `tj review` reads it.

When you are needed:

| What the comment says | What you do |
| --- | --- |
| A round failed, under 3 failing rounds | Nothing: the agent fixes it. Or tick a box |
| **Waiting for fixes, not for you** | Nothing. Tick to waive or file a finding, or to allow a round when the fix belongs in another file |
| **Handed over: waiting for your decision** | Tick a box, then run `tj review` again |

The status is `failure` while a blocker is open; a small finding still open doesn't fail it.
