# An item's work stays in the tab that owns it

| Fact | Value |
| --- | --- |
| Status | Proposed 3 Dec 2026. O1, O3, O4, O5 and O2's binding by `create_item` are Tommy's decisions of that day, relayed by the coordinating tab. O2's other calls, O6, O8, O9, O12 and O17 are this design's, and O7, O10, O11, O13, O14 and O15 are open, all for his acceptance. Step 1 is built at his request, in [#269](https://github.com/tjentic/tjentic/pull/269). |
| Level | Full ([requirements](requirements.md#7-blast-radius-and-level)) |
| Requirements | [The requirements](requirements.md). This page links them and doesn't repeat them. |
| Item | [#265](https://github.com/tjentic/tjentic/issues/265) |
| Scope | Ownership in the store; the handoff, `create_item`, `watch_pull_request` and `merge` gates; the Codex main thread's sandbox; the delegate tools and how each driver confines a subagent; how each driver keeps a tab's item through compaction; short messages between tabs; the text TJ injects; and the rule text that goes from instruction files and `agent:lanes` |
| Builds on | The [core design](../core.md), accepted 30 Nov 2026: [lanes and delegation](../core.md#35-lanes-and-delegation), [TJ's tools](../core.md#37-tjs-tools-and-errors) and [permission prompts](../core.md#38-permission-prompts-in-subagents). [O10, O11, O13 and O15](#3-decisions) depart from it, or from the vision's monitor exception, for Tommy's acceptance. |
| Code read | `main` at `92fefe7`, and agent-standards `main` at `fbcfade`, 3 Dec 2026 |

### In 30 seconds

- **Nothing moves an item between tabs.** `--successor` is gone. A session can't hand off its own item, and a shell can't take it. A full context is compacted where it is, with the tab's item in the text each client rebuilds afterwards. A closed tab is resumed with `tj recover --resume`.
- **A tab owns one item, bound once.** Every `create_item` says whether its item is this tab's or separate, and a pull-request wait or merge binds a tab that owns nothing. After that the tab files only separate work, and TJ refuses its wait or merge for any other item.
- **A subagent writes only where its item's work needs.** It may read anywhere. A write outside its item's worktree and tool folders fails or asks a person, and it gets none of the tools that create separate work.
- **Tabs sync by short messages, rarely.** A tab sends another a one-line TJ message, addressed by the item that tab owns, on step 2e's messages. It arrives at the recipient's next turn.
- **The rule leaves the text.** The invariant's own wording moves in step 1 into the vision and TJ's refusals. Guidance that TJ doesn't enforce yet stays until the step that enforces it.

---

## 1. The boundary

| Inside | Outside |
| --- | --- |
| Which tab owns which item, and the gates that read it: handoff, `tj workflow run`, `create_item`, `watch_pull_request`, `merge`, `delegate` | When to delegate: [#105](https://github.com/tjentic/tjentic/issues/105), decision D6 |
| Short messages between tabs, on step 2e's messages | How a message reaches the model: each driver's delivery, from core step 3 |
| What a subagent may write and call | Which lane a subagent runs on: [lanes and delegation](../core.md#35-lanes-and-delegation), decision D2 |
| What a tab's main thread may write, on Codex | Claude's own screen, until [step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation) replaces it |
| Keeping a tab's item through compaction | The clients' compaction itself |
| The text TJ injects and the rule text in instruction files and `agent:lanes` | Who merges: the [review gate](../review-gate/design.md) and core step 3's merge tool |
| | How TJ knows a caller is a person: the core design's open question [review before ready](../core.md#7-open-questions), which release waits for |

It talks to the store's `items`, `transfers` and `pr_waits` tables, each client's launch options and control protocol, and the tracker through `create_item`.

---

## 2. The plan

### 2.1 Ownership

An item's owner is one session, `items.thread`, and a live item is one whose `phase` isn't `closed`. A session's other links to items aren't ownership, such as the several items [one session can work on](../../docs/sessions/README.md).

A tab is the terminal that shows a session. Ownership follows the tab's main thread:

| In a tab | What happens to its item |
| --- | --- |
| Codex `/new`, or `/fork` or `/resume` to a thread that owns nothing | The relay sees the terminal's request ([relay](../core.md#32-codex-driver)) and moves the binding to the new main thread, in the same tab. The move re-registers the item's pull-request waits for the new thread and re-addresses its pending tab messages, so neither is stranded on the old one. The tab's separate-item filings move too, on every such request and whether or not the tab owns an item, so the new thread can't take back an item the tab filed as separate. |
| Codex `/resume` to a thread that owns another item | Each thread keeps its own item. The one the tab left is like a closed tab's. |
| A Codex fork the tab doesn't show | Owns nothing |
| Claude `/clear` on its own screen | Claude starts a session TJ doesn't see until step 9. The old session keeps the item, and the tab could bind a second: a gap the plan records. |

The rules:

- **One live item per session.** Until step 8, the Rust binding call checks in its own transaction that the session owns no other live item. An item the session has offered, and not yet seen accepted, doesn't count. From step 8, a partial unique index on `items(thread)` for live items holds the rule for every caller.
  - Why two stages: until step 8, the Python handoff gives a new task's item to its sender while the offer is open, and Python's `tj workflow run`, `tj workflow start --thread` and `tj handoff --to` bind with no check.
  - An index would fail those `INSERT`s with a traceback, because their `ON CONFLICT(worktree,name)` covers only its own index.
  - The plan records the Python gap.
  - Step 8's index is a schema change too. Its rebuild keeps each session's most recently bound live item, since that is the tab's current work, and clears the owner of any other, which `tj status` then lists as unowned. The `.vN.bak` copy keeps the old state. The index covers only rows whose `thread` isn't empty.
- **Bound once, at the first of:**
  - an accepted handoff;
  - a `tj workflow run`;
  - a `create_item` with `item: "this-tab"`;
  - a `watch_pull_request` or `merge` from a tab that owns nothing, for an item no tab owns or offers and this tab didn't file as separate work. An issue whose item row exists with no owner binds that row, never a second one.
- **A new task's item has no owner until a recipient accepts it**, from step 8 ([O8](#3-decisions)). The transfer records the sender.
- **An acceptance fails when its item was bound meanwhile**, for every offer, so no offer moves an item a tab owns ([done-when 2](requirements.md#6-done-when)).
  - From step 8 it fails when any tab holds the item, since O8 leaves an offered item unowned, and names the holder.
  - Until then the sender is excepted, because the Python offer of a new task gives the sender its item while the offer is open. The Python acceptance already fails when the owner is no longer the sender, without naming the holder.
- **An untracked item can take its tracker reference once.** A handoff's task has a prose name. When its tab files the tracker item for that same work, or waits on an existing issue, or merges the one pull request that closes it, and 2.4's evidence rows allow it ([O17](#3-decisions)), TJ stores the reference in a Rust table beside `items`, rather than renaming the item.
  - Only an issue with no item row of its own gives a reference, and a reference belongs to one item, checked in the binding's transaction, so one issue never has two items.
  - Not renaming it keeps the Python `find_item`, the refusal's spellings and the tab title working.
  - The Rust gates match both the name and the reference. Python's `owned_items_named` reads only the name until step 8, so until then a Python handoff that names the reference isn't matched to its owner, a gap the plan records.
  - `create_item`'s result is recorded under its `request_id`, so a retry after an interruption finishes it. A wait is idempotent by its issue.
  - Why: without this, a tab that files its own item, as this design's tab filed #265, would make its own work separate.
- **Ownership ends at closeout or release.**
  - A merged pull request's closeout closes the item, as today.
  - Release sets the owner to none. It also clears a reference an untracked item took and removes the wait that gave it, so a wrong one can be undone without its pull request later closing the item. Clearing the owner fires the store's `pr_owner_changed` trigger ✔, which parks the item's waits for a new owner. They resume when a tab binds the item.
  - Who may release is undecided ([O7](#3-decisions)).

### 2.2 Nothing moves an item (built in step 1)

- `tj handoff` has no `--successor`. A session's handoff that names an item it owns is refused, with one exception: a rerun of its own unanswered offer of a new task after a failed launch. The exception covers only an item TJ created for that task, so an older build's offer of an item its sender owned can't be rerun.
- A shell's handoff of an item a session owns is refused. The refusal gives `tj recover --resume SESSION_ID`.
- The refusal carries the guidance at the moment it applies: "This session already owns ITEM, so its work stays in this tab: investigation it needs goes to a subagent, and a full context is compacted here. TJ never moves an item to another tab."
- The hints TJ injects keep only the command's syntax. The handoff's assignment ends with how to open a task in a tab of its own.
- `--retry` and `--cancel` of a saved transfer are unchanged.

### 2.3 Compaction in place

Both clients compact a full context by themselves:
- Claude at about 92% of its window. Seven automatic compactions in tjentic sessions, 28 Nov to 2 Dec, fired between 366,085 and 373,814 tokens of a 400,000 window.
- Codex at its `model_auto_compact_token_limit`.

TJ leaves that on and never passes `DISABLE_AUTO_COMPACT` or `DISABLE_COMPACT`.

What TJ adds is that the tab's item survives the compaction:

| Client | Where the item goes | Why it survives |
| --- | --- | --- |
| Codex | The thread's `developerInstructions`, with the conventions: one line, "This tab owns ITEM in WORKTREE." When ownership binds mid-thread, the driver resumes the thread with the new text between turns, as it does for a pin move. | Codex rebuilds developer instructions after every compaction ✔ ([standards in a thread](../core.md#32-codex-driver)) |
| Claude, headless | `appendSystemPrompt`. When ownership binds mid-session, the driver resumes it in a new process between turns, as it does for a pin move. | A compaction keeps the system prompt ✔ |
| Claude's own screen | `--append-system-prompt` at launch, from step 7: the tab's item, or the item a handoff recipient is offered | Ownership bound after launch can't reach the screen until step 9. Whether Claude's compaction summary keeps the item is unverified, and the plan records the gap. |

TJ reads no context use. Reading Claude's transcripts or Codex's `token_count` events would only matter for handing off before compaction, which Tommy ruled out ([O1](#3-decisions)).

### 2.4 A tab's gates

A pull-request wait or merge is refused on evidence that the pull request is other work, so a step's pull request that closes nothing still merges.
- Each refusal applies to the tabs its row names.
- A refusal names the route of every row that matches, since each is its own reason and clearing one leaves the others.
- An allowed wait or merge from an untracked tab gives ITEM the issue's reference ([O17](#3-decisions)), in the second table.


| Evidence | Refused for | The refusal names | Why |
| --- | --- | --- | --- |
| The pull request closes, or the wait names, an issue whose item another tab owns | Every tab | `message_tab` | That item's work is its own tab's ([requirement 1](requirements.md#3-requirements)) |
| It closes, or the wait names, an issue whose item an open handoff offers to another tab | Every tab | The open offer, which `tj status` shows with its recipient | The offer gives the item to its recipient (2.1) |
| It closes, or the wait names, an issue this tab filed as separate | Every tab | `tj handoff REFERENCE` | Filing it as separate said it isn't this tab's work, and doing it here is the #260 failure |
| It closes, or the wait names, an issue another tab filed as separate | A tab whose item is untracked | `tj handoff REFERENCE` | Taking its reference would fold separate work into ITEM. A tab that owns nothing may take it, as a tab of its own. |
| Its head branch is checked out in a worktree that only another tab's item uses | Every tab | `message_tab` | It was built there, so it is that item's work whatever it closes. A worktree this tab also uses, or two items share, is no evidence either way, until [#179](https://github.com/tjentic/tjentic/issues/179) gives each item its own. |
| It closes an issue other than ITEM's | A tab whose item is tracked | Removing that issue's closing keyword or splitting the pull request, and `tj handoff REFERENCE` for the issue | Work with its own tracker item is separate work ([requirement 5](requirements.md#3-requirements)) |
| It closes issues of more than one item | A tab whose item is untracked, or that owns nothing | Splitting the pull request, and `tj handoff REFERENCE` for each issue that isn't this tab's | A tab owns one item ([requirement 1](requirements.md#3-requirements)) |

What an allowed call does:

| Call | When the tab owns nothing | When it owns ITEM |
| --- | --- | --- |
| `create_item` | `item` is required. `"this-tab"` files the item and binds it. `"separate"` files it unowned. | `"this-tab"` gives ITEM its tracker reference, only while it has none. `"separate"` files it unowned. The result names `tj handoff REFERENCE`. |
| `watch_pull_request` and `merge` (core step 3) | Binds the item of the waited issue, or of the one issue the pull request closes, if it closes one. The wait's `item` names a new item, as today, and that item takes the issue as its reference; naming an existing item no tab owns binds it. | A tab that owns ITEM can wait only for ITEM, so its wait is ITEM's: `item` is left out or names ITEM, by name or reference. An `item` equal to the waited issue's URL counts as left out, since the Python tool fills it that way; any other name is refused, naming ITEM. While ITEM is untracked, ITEM takes the reference of the waited issue, or of the one issue a merged pull request closes ([O17](#3-decisions)), and `tj status` shows it. |
| `delegate` | Starts the subagent in the tab's worktree | Starts it in ITEM's worktree |
| `tj handoff` | As today | As in 2.2 |

A `"separate"` item gets no workflow row, only a record of the tab that filed it and when.
- `tj handoff REFERENCE --next ACTION` from the filing tab creates its row and offers it, as a handoff of a named item does today, so the route works before step 8.
- `tj status` lists each separate item that no tab owns, with its tab and time. That makes "five items in 24 hours, none handed off" visible on one screen, without TJ guessing which ones Tommy wants started.
- The filing tab can't take it back: its wait, merge, reference or workflow run for that item is refused. Filing it as separate said it isn't this tab's work, and doing it here is the #260 failure. Another tab, such as one Tommy opens for it, may bind it. The Python `tj workflow run` and `tj workflow start --thread` can still bind it until step 8.

`delegate` doesn't read the task's text. Investigation the tab needs may read another item or repository, as D6's 29 Nov failure requires, so only writes are confined (2.6).

Each gate reaches each client in its own step:
- Every gate applies to tabs the Rust core starts: Codex tabs `tj-listener codex` opens from step 3, and Claude's screen from step 7.
- A tab the Python `tj` opens, from `tj codex`, `tj claude`, a `tj handoff` recipient or `tj recover --resume`, gets only the pull-request wait gate, through `tj-listener register`. Step 8 replaces the Python launcher, and the plan records the gap until then.

| Gate | Codex, from `tj-listener codex` | Claude's own screen |
| --- | --- | --- |
| The one-item check | 3 | 3 for pull-request waits, which reach the Rust store with the session; 7 for the rest |
| `create_item`'s `item` | 3 | 7. Until then the Python tool passes the listener no session. |
| `watch_pull_request` | 3 | 3, through the same store call |
| `merge` | 3 | 7, when the screen gets the merge tool |
| The item after compaction | 3 | 7 at launch; 9 after launch |
| The main thread's writes (2.5) | 3 | 9 |
| Subagents (2.6) | 5 | 7, with the headless driver from step 6 |

### 2.5 The main thread's writes, on Codex

From step 3 ([O3](#3-decisions)), each main thread TJ starts runs in Codex's workspace-write sandbox. Its prompts reach Tommy, never a model ([O15](#3-decisions)). The confinement guarantees:

| Guarantee | Why |
| --- | --- |
| Writes go to ITEM's worktree, or to the launch worktree while the tab owns nothing, and to what the work needs: the worktree's Git directories, the temporary folders and the toolchain caches | A commit, a build from a cold cache and a test run work without asking. The repository's other worktrees aren't included, because they hold other items. |
| A shell write elsewhere fails. An edit there, or a command the model asks to run unsandboxed, asks Tommy in his own terminal. | He refuses separate work there, or allows a one-off such as an edit to his own `~/AGENTS.md` |
| No model decides a prompt meant for Tommy, and nothing loosens these settings without him | A configured `auto_review` would decide otherwise, and Tommy's `config.toml` sets it ✔ |
| A sandboxed command can't reach the relay's or the app-server's socket | Codex sends each approval request to every subscribed connection, and any of them can answer ([permission prompts](../core.md#38-permission-prompts-in-subagents)). A command that reached either socket could answer its own prompt or loosen its thread. |
| Network access stays on, and `tj handoff`, `tj item create`, `git push` and `gh` work from the main thread, or ask Tommy | Separate work is handed off from this thread, and pushing is the item's own work |
| The client's own settings aren't writable: `config.toml`, the command rules and the hooks | A running app-server re-reads `$CODEX_HOME/config.toml` at every `thread/start` ✔, so writing it would let the agent loosen later threads, change command rules or add hooks |

The mechanism is [core step 3's relay](../core.md#63-step-3-codex-driver-and-relay). Step 3's design settles it with native cases before any code. The reviews of this design established what that design has to handle:

<details>
<summary>What step 3's design settles, with the evidence so far</summary>

| Question | What is known on Codex 0.172.0, 3 Dec 2026 |
| --- | --- |
| Which requests can change the approval policy, reviewer, sandbox, permissions, `cwd` or writable roots | Six requests can: `thread/start`, `thread/resume`, `thread/fork`, `turn/start`, `thread/settings/update` and `turn/settings/update` ✔. Several also take `environments[].runtimeWorkspaceRoots` and `cwd`. On `thread/start`, `permissions` can't be combined with `sandbox` ✔. The relay pins each setting, and treats a `thread/settings/updated` it didn't cause as a loosening to undo. |
| Whether settings survive a resume or fork in a new app-server | A resume in a new app-server came back with the home's `default_permissions` ✔; a fork is unchecked. So every start, resume and fork that TJ sends or relays carries the sandbox, and the next `turn/start` carries the full policy. That includes TJ's own resumes for a pin move, a binding or a tab message. |
| The reviewer | `approvalsReviewer: "user"` overrides a configured `auto_review` ✔ |
| Git directories | A commit in a linked worktree needs both `--git-common-dir` and `--git-dir` writable ✔. That removes Codex's protection of `.git/hooks` and `.git/config`, which is no wider than Claude's screen in bypass mode today. |
| What a Python `tj handoff` writes from a sandboxed thread | A Codex recipient's thread is created in the sender's process, which writes a dated rollout under `$CODEX_HOME/sessions/` and to Codex's state database. It also writes TJ's store, as do `tj item create`, `tj review` and a self-update, and a command could rewrite ownership there and undo 2.4's gates. A self-update also rebuilds TJ's install and writes `~/.cache/tjentic`. Every command that checks for an update first can start one: `tj handoff`, `tj review`, every `tj workflow` command but `status`, `tj recover --resume`, `tj plugins update`, `tj claude` and `tj codex`. Each asks Tommy through a `prompt` rule, since a writable install would let a command replace TJ, so `tj review` asks every time until step 8. For the other `tj` commands that write TJ's state, step 3 chooses between a `prompt` rule and making those folders roots, recorded as a gap until step 8, when the commands are TJ's own. |
| Unix sockets | With the network on, a sandboxed command can connect to sockets outside its roots ✔: those that `systemd-run --user` and `kitten @ launch` use, and the app-server's own. Codex's managed network proxy profile blocks them and keeps the network ✔. It also breaks the Python handoff's kitty launch and `gh`'s keyring over D-Bus. Step 3 decides the profile, and step 8's Rust handoff removes the kitty launch. Where no profile keeps both, the socket guarantee wins: `tj handoff` asks Tommy through a `prompt` rule until step 8, and step 3's design brings him the choice for `gh`. |
| Telling Tommy's own permission change from the terminal's default | The relay pins each setting, yet a change Tommy makes with the terminal's permissions command should stand for that thread. Step 3 finds how the terminal's request shows which it is. |
| Clones | A rule on `git clone` can ask Tommy. `git -C DIR clone`, `git worktree add`, and `git init` followed by `git fetch` get past such a prefix rule ✔. |
| Whether the model asks after a blocked shell write | Unverified. An `apply_patch` edit outside the roots asks directly ✔. |
| What the agent is told | The relay sees each command's result. When a write outside the roots fails, it can add a notice naming the handoff; otherwise the plan records the missing guidance. |

</details>

What it doesn't stop, each recorded in the plan with its next step:
- **A clone into a writable folder, or a socket outside the sandbox other than the relay's and the app-server's.** These stay open until step 3's design decides the network profile and the clone rules.
- **TJ's store, if step 3 makes TJ's state folder writable.** A command could rewrite ownership there until step 8.
- **Other items' worktrees inside ITEM's.** When ITEM's worktree is the primary checkout, its `.worktrees/` folder lies inside the root ✔, so other items' linked worktrees are writable. That closes when each item gets a linked worktree of its own ([#179](https://github.com/tjentic/tjentic/issues/179)).
- **Items filed without the choice.** The main thread's `tj item create` and `gh issue create` skip `create_item`'s `item`. From step 8, when the command is Rust's, `tj item create` inside a session requires `--item this-tab` or `--item separate`. A rule on `gh issue create` catches only that spelling, so `gh` stays a gap, as `gh api` is for merging.

A change Tommy makes with the terminal's permissions command stands for that thread, since only he types there, once the sockets are closed to sandboxed commands. A write to another repository fails or asks Tommy: that is the separate-work test TJ can observe. Claude's own screen gets no such confinement until step 9.

### 2.6 Subagents

A TJ subagent is started by `delegate`: on Codex in core step 5, on Claude in core step 7. It may read anywhere. TJ confines its writes and its tools:

| | Codex | Claude, headless |
| --- | --- | --- |
| Where it runs | `thread/start` with `cwd` at ITEM's worktree | `claude -p` started in ITEM's worktree |
| Writes | The sandbox of 2.5, with its parent's `on-request` and `approvalsReviewer: "user"`, as the core's permission prompts say. Its roots are ITEM's worktree, its Git directories, the temporary folders and the caches, and not TJ's state folder, since the commands that write it are withheld. | Undecided ([O10](#3-decisions)) |
| TJ's tools | All but `delegate` and its companions, `create_item`, `watch_pull_request`, `merge` and `message_tab` | The same |
| `report` | Returns the problem to the parent in its result, rather than offering an issue | The same |
| Commands | Codex's command rules can forbid a prefix: `prefix_rule(pattern = ["gh", "pr", "create"], decision = "forbidden")` gives `forbidden` ✔. Step 5 checks whether a thread can load rules of its own rather than the machine-wide `$CODEX_HOME/rules`, or the plan records the gap. | `--disallowedTools` for `Bash(gh issue create*)`, `Bash(gh issue new*)`, `Bash(gh pr create*)`, `Bash(gh pr new*)`, `Bash(az boards work-item create*)`, `Bash(tj handoff*)`, `Bash(tj item create*)`, `Bash(tj workflow run*)`, `Bash(tj workflow start*)`, `Bash(claude *)` and `Bash(codex *)` |

The same commands are withheld in both clients. Step 6's check of compound commands, such as `cd x && gh pr create`, covers them.

A subagent's shell write outside its roots fails.
- An edit there, or a command the model asks to run unsandboxed, becomes a prompt that waits for a person, as the core's [permission prompts](../core.md#38-permission-prompts-in-subagents) say.
- TJ never answers it. The person refuses separate work there and hands it off.

Every delegate result, `list_agents` row, `tj status` row and `tj open` title reads "part of ITEM", beside the lane.

Until those steps, native subagents stay on with no confinement ([O4](#3-decisions)), and the rule text about subagents stays. The core design turns Codex's native subagents off in step 3, two steps before `delegate` ([O11](#3-decisions)).

Two items can share one worktree until [#179](https://github.com/tjentic/tjentic/issues/179)'s first point is fixed, because a handoff still opens the recipient in the sender's worktree. Until then, confining a subagent to ITEM's worktree doesn't keep it off the other item there, and a branch in a shared worktree is no evidence of its item (2.4). The plan records the gap.

### 2.7 Who is calling

Today TJ treats a caller as a shell when the client's session variable is missing. So `env -u CLAUDECODE tj handoff` passes as a shell, and a shell's `--from SESSION` then acts as that session.

- **From core step 3**, a tool call names its thread, because the driver receives it.
- **From step 8**, the `tj` command finds its caller by its process ancestors:
  - On Linux, TJ marks each session process a child subreaper (`PR_SET_CHILD_SUBREAPER`), so a double fork stays below it.
  - On Windows, each session runs in a job that forbids breakaway.
  - A launcher that asks another process manager to start `tj`, such as `systemd-run --user`, `tmux new -d` or `kitty @ launch`, escapes any ancestry. A caller TJ can't place in a session is therefore treated as a shell with no person proven behind it: it can't move an item, and `--from` goes.
- **Until step 8**, the plan keeps the gap.

### 2.8 Messages between tabs

Tabs work independently. When one needs another to know something, such as "I'm done with this PR", it calls `message_tab` with the item the other tab owns and one line of text. Because a tab owns one item, the item names the tab.

- **Addressing.** The item is named by its tracker reference, or by its name and worktree while it is untracked. A name that matches items in several worktrees is refused, listing them. TJ finds the item's owner. It refuses when no tab owns the item, naming the tracker item instead, and when the item is the sender's own.
- **Storing.** The call carries a `request_id`, which becomes the message's ID. TJ sends it through step 2e's `Messages` to the owner's session, so a retry stores one message. The body reads "From the tab that owns SENDER-ITEM: TEXT", or "From a tab in WORKTREE: TEXT" when the sender owns nothing, and each pull request or issue in it is a full link.
- **Delivery.** The recipient's driver submits its pending messages at its next turn and records each receipt.
  - Delivery is at least once, as for every message TJ sends. A crash between submitting and recording can repeat one, and a recorded receipt keeps it from coming back after a resume.
  - A closed tab gets its messages when it resumes: from step 3 when `tj-listener codex` resumes it, and from step 8 through `tj recover --resume`.
  - Codex receives them as input before its next turn. Claude's screen receives them through the monitor that brings review notices today, if Tommy accepts that departure ([O13](#3-decisions)).
- **Short and rare.** The text is one line of at most 200 characters ([O12](#3-decisions)). A longer one is refused, naming a handoff for new work and the tracker item for a record. TJ shows each message in both tabs' `tj status`, so a pair of tabs that talk often is visible.
- **Not from subagents.** A subagent reports to its parent only, so `message_tab` is withheld from it (2.6).
- **One route.** Each client's own cross-session messaging stays until `message_tab` reaches that client, then is withheld, as native subagents are.

| | Codex | Claude's own screen |
| --- | --- | --- |
| Receives | 3, in tabs `tj-listener codex` starts | 3 through the notice monitor if O13 is taken, otherwise 9 |
| Sends | 3, in tabs `tj-listener codex` starts | 7, when the screen gets TJ's tools with its session |

### 2.9 The text that goes

The invariant's own wording goes in step 1, because Tommy's decision O5 puts it only in the vision and TJ's refusals. A sentence that guides an agent where TJ doesn't refuse yet stays until the step that refuses, so an agent is never left with neither the text nor the refusal. The plan records each as a gap. Keeping the two `agent:lanes` sentences below until then needs Tommy's acceptance ([O14](#3-decisions)).

| Text | Where | Goes in |
| --- | --- | --- |
| The successor, "when the user asks" and "Continue the user's other work here" sentences of the injected hints | `sessions/claude.py`, `sessions/codex.py` | Step 1 |
| The assignment's "stays in this session, with subagents … Hand off only separate work, when requested" | `workflows/handoff.py` | Step 1 |
| The successor refusal and the "stop working" notice | `workflows/ownership.py`, `workflows/handoff.py` | Step 1 |
| The principle "Each item has one owning session…", which the vision's row replaces | `AGENTS.md` | Step 1 |
| "An item stays in the session that owns it… Hand it on only when that context is spent, as its successor…" | `agent:lanes` | Step 1, [agent-standards#34](https://github.com/tjentic/agent-standards/pull/34) |
| "A different item or goal goes to a separate session" | `agent:lanes` | Core step 7, once both clients have the one-item gates, if O14 is taken; otherwise now |
| "Delegate related work that needs a fresh context to a subagent…" | `agent:lanes` | With #105's design (D6), if O14 is taken; otherwise now |
| "Keep subagent work in the current conversation…" and the successor clause | Tommy's own `~/AGENTS.md` | Tommy edits it. TJ doesn't touch a person's own files. |
| The rest of the handoff hint: the command's syntax | `sessions/*.py` | Step 8, when handoff becomes a TJ tool with its own schema |
| Every pointer to the `agent:lanes` skill: both hints, both `--lane` help texts, the missing-lane refusal, the handoff's assignment and [the workflows page](../../docs/workflows/README.md). A repository that selects no standards never loads that skill, yet every TJ feature works without them ([the vision's harness principle](../../VISION.md#3-principles), Tommy, 2 Dec 2026). | `sessions/*.py`, `cli.py`, `workflows/lanes.py`, `workflows/handoff.py`, `docs/workflows/README.md` | What replaces them is core [§3.5](../core.md#35-lanes-and-delegation)'s to decide, and the plan's lane-table gap holds the options. Steps 5 and 7 for `delegate`, and step 8 for handoffs and workflow runs, unless Tommy asks for the Python change sooner. |

A tool's own description, such as `delegate`'s "part of the item this tab owns", stays. It describes TJ's interface, and the tool's refusal backs it up.

---

## 3. Decisions

| # | Decision | Status | Chosen | Rejected, and why |
| --- | --- | --- | --- | --- |
| O1 | A tab whose context is spent | Decided, Tommy, 3 Dec 2026 | Compacted in place; `--successor` goes | A successor before automatic compaction (#260): it moves the item, the one thing the invariant forbids, and needs TJ to read each client's usage records |
| O2 | When a tab gets its item | Decided: by Tommy for `create_item`, 3 Dec 2026; by this design for the other calls | Bound once, at the first binding call (2.1) | Every tab owns an item from launch: a tab started for a quick question would need a name for its work before it had any |
| O3 | Confining a tab's main thread | Decided, Tommy, 3 Dec 2026 | Codex from step 3, network on (2.5); Claude's screen a recorded gap until step 9 | Confining Claude's screen now needs a permission mode other than bypass, which Tommy uses |
| O4 | Native subagents before TJ's `delegate` ships | Decided, Tommy, 3 Dec 2026 | Kept, with the gap recorded | Disabling them now: no subagents at all on Claude until step 7 |
| O5 | Where the invariant is written | Decided, Tommy, 3 Dec 2026 | One principle row in the vision, and TJ's refusals | Any `AGENTS.md` or skill text stating it: an instruction an agent has to remember |
| O6 | Reading context use | Decided, this design | TJ reads none | Reading it to show in `tj status`: no decision depends on it yet |
| O7 | Releasing an orphaned item | Undecided ([open question](requirements.md#9-open-questions)) | Recommended: answer it with `tj approve`'s question of how TJ knows its caller is a person | A typed confirmation at a terminal: an agent gets one with `script` or a pseudo-terminal. A plain command: any agent's shell could run it. |
| O8 | A new task's item before acceptance | Decided, this design | No owner, from step 8; the transfer records the sender | The sender owns it, as today: a second item in the sender's tab |
| O9 | What `create_item` asks | Decided, this design | A required `item` of `"this-tab"` or `"separate"`, from every tab. `"this-tab"` is how `create_item` binds, as Tommy decided. | Binding a tab that owns nothing without asking: a coordinating tab, or one that files a gap it noticed, would own that item and couldn't hand it off. Asking whether it's "part of" the item (#260): an item with its own reference is separate by the invariant. |
| O10 | Confining a Claude subagent's writes | Undecided (owner: step 6's design; Tommy accepts the departure) | Recommended: start TJ's Claude subagents in `acceptEdits`, with an allow rule for `Bash` and Claude's sandbox confining its writes to the same roots as a Codex subagent's (2.6). The client itself then accepts work inside the worktree, and only a write outside reaches `can_use_tool`, where it waits for a person as the core's rule says. This departs from the core's [permission prompts](../core.md#38-permission-prompts-in-subagents) rule that a subagent starts in its parent's permission mode. If step 6 finds that work inside the worktree would reach TJ, record the gap instead. | Denying in `can_use_tool` under the parent's bypass mode: `Edit` and `Write` never reach it. Another mode with no allow rules: every command would reach TJ, which never answers "allow". Step 6 also checks that `Bash`'s `dangerouslyDisableSandbox` reaches `can_use_tool` or is switched off. |
| O11 | Codex's native subagents between steps 3 and 5 | Undecided (owner: Tommy) | Recommended, following O4: keep them on until step 5, which moves `--disable multi_agent` and the "No stray spawning" case from core step 3 to step 5. | Turning them off at step 3, as the core design says: Codex tabs have no subagents for two steps |
| O12 | How TJ keeps tab messages short and rare | Decided, this design | One line of at most 200 characters, shown in both tabs' `tj status` | A count limit per tab: any number is arbitrary and would block a "merged" message when it matters. No limit: tabs would hold a conversation, which is one tab's work split in two. |
| O13 | Tab messages on Claude's screen before step 9 | Undecided (owner: Tommy) | Recommended: deliver them through the notice monitor. The vision's exception and core D4 allow that monitor for notices only, and a tab message's text is an agent's, even as one line prefixed with its sender, so this departs from that exception. | Waiting for step 9's view: Claude tabs couldn't hear "I'm done with this PR" for six steps |
| O14 | The two `agent:lanes` sentences TJ doesn't enforce yet (2.9) | Undecided (owner: Tommy) | Recommended: keep each until the step that enforces it, so an agent is never left with neither the text nor a refusal | Removing them now, as O5 reads: until core step 7 nothing would tell an agent where separate work goes |
| O15 | TJ's approval settings for the threads it starts | Undecided (owner: Tommy) | Recommended: `on-request` with `approvalsReviewer: "user"` on every thread TJ starts, resumes or forks, overriding the `approval_policy`, `approvals_reviewer` and `default_permissions` in Tommy's own `config.toml`. It departs from the core's [permission prompts](../core.md#38-permission-prompts-in-subagents), where the client's own settings apply. | Keeping his settings: `never` hides an attempt at separate work, and `auto_review` lets a model approve on his behalf |
| O17 | How an untracked item takes an existing issue's reference | Decided, this design | By the wait, or the merge of the one pull request that closes it, when the evidence rows allow it. A tab that owns ITEM can wait only for ITEM (requirement 1), so its wait is ITEM's. What is given up: the reference is taken implicitly, and in a worktree two items share TJ can't tell whose the issue is. That is bounded to one issue per untracked item, and §4 records it until #179, when the branch is required instead. | Evidence only, a pull request built in ITEM's own unshared worktree: until #179 every handoff recipient shares its sender's worktree, so none could link an existing issue. An argument of its own on the wait, like `create_item`'s `"this-tab"`: from a tab that owns ITEM it says nothing the tab's state doesn't. Asking Tommy: TJ can't tell a person's confirmation from an agent's (O7). |

There is no O16: where an agent learns its lane without standards is an open question for core [§3.5](../core.md#35-lanes-and-delegation), which owns lanes, and the plan's lane gap holds it.

---

## 4. What could go wrong

| Risk | What is done about it |
| --- | --- |
| The Python handoff and `tj workflow run` give a session a second item until step 8 | Until then the one-item rule is a check in the Rust binding, not an index that would break Python's writes (2.1). The plan records the gap. |
| The schema change replaces the database, and live waits and sessions are left in the copy | It ships with core step 3's first schema change, not alone. The usual `.vN.bak` copy is kept. |
| Keeping sandboxed commands off TJ's sockets also cuts `gh`'s keyring and the Python handoff's kitty launch, on the evidence so far | The socket guarantee wins (2.5). Until step 8, `tj handoff` asks Tommy through a `prompt` rule, and step 3's design brings him the choice for `gh` if no profile keeps both. |
| A writable TJ state folder exposes the store, where a command could rewrite ownership | Step 3 prefers a `prompt` rule for each `tj` command that writes TJ's state (2.5). A writable folder is recorded as a gap until step 8. |
| The sandbox refuses a legitimate write: a commit or a cache | 2.5's guarantees name what must keep working. Step 3's native cases run a commit from a linked worktree, a `tj handoff` from the main thread, and a cold-cache `cargo build` and `uv sync` in the sandbox. A folder they need is added by name, except TJ's state folder, which 2.5 leaves to step 3's choice, and TJ's install, which asks Tommy. |
| An offer an older build saved still moves an item when its recipient accepts it | Its sender can't rerun it (2.2). None was outstanding on the maintainer's machine, TJ's only installation, when step 1 was built on 3 Dec 2026. |
| Tabs the Python `tj` opens miss the Rust gates until step 8 | Only the pull-request wait gate reaches them, through `tj-listener register`. The plan records the rest, and step 8 closes it. |
| An agent works on another repository through a clone in a temporary folder, or through a socket outside the sandbox | Step 3's design decides the network profile and the clone rules (2.5). The plan records the gap until then. |
| Running sessions keep the old hint, which names `--successor`, until they restart | The flag is refused as unknown, and the next attempt meets the ownership refusal, which says what to do |
| An item whose session can't be resumed is stuck. Step 1 removed the shell's `--successor`, the only route. | O7, with `tj approve`. Until then the plan records the gap beside #179. |
| A tab files a gap with `"separate"`, and nobody starts it | `tj status` lists it with the tab and time. The trigger that starts it is #105's (D6). |
| A tab does separate work without a new item, or with one filed by `gh issue create` or `tj item create` | TJ can't see it. A tracked tab's wait and merge for that work are refused once it has an issue. An untracked tab's wait or merge gives ITEM that issue's reference (O17). Only `create_item`'s `"separate"` makes it refused there. The receipts and `tj status` show it. |
| A tab that owns nothing, or an untracked one, takes another tab's unlinked work. A wait can only do so in a worktree they share, since it needs the pull request's head checked out in the tab. A merge can from anywhere, when no single item's worktree has the branch checked out. | From step 3, `tj status` shows each reference with its tab. The other tab's later wait or merge is refused with `message_tab`, which Codex tabs receive from step 3 and Claude's screen as O13 decides. Release (O7, step 8) undoes it (2.1). The plan records the gap until #179 lets the branch be required. |
| A pull request that closes nothing, from a branch that no single item's worktree has checked out, can be merged by any tab | TJ has no evidence whose it is. Each item getting its own worktree ([#179](https://github.com/tjentic/tjentic/issues/179)) narrows it, and the plan records the gap. |
| Claude's `/clear` lets a tab bind a second item | TJ can't see it before step 9, and the plan records it |
| On Windows, Codex's sandbox can't protect world-writable folders, and Claude's sandbox is unchecked | Each step's native cases run on Windows, and a failure is recorded as a gap before the step merges |
| `gh api` gets past a rule on `gh` commands | The same gap as merging, which the plan already records |
| Reference matching misses a prose mention such as "issue 150" | Unchanged from #173, recorded in the plan |

---

## 5. The tests

| Case | Done-when line | Step | Tier |
| --- | --- | --- | --- |
| A session's handoff of its own item is refused, naming no route that moves it, and no transfer is written | 1 | 1 (built) | Python unit, `test_ownership.py` |
| A shell's handoff of a session's item is refused, naming `tj recover --resume` | 1 | 1 (built) | Python unit |
| `tj handoff ITEM --successor` exits with `unrecognized arguments: --successor` and writes nothing | 2 | 1 (built) | Python, `test_cli.py` |
| An older build's saved offer of an item its sender owns isn't rerun | 2 | 1 (built) | Python unit |
| After `/compact`, `thread/compact/start` and a forced automatic compaction, the first request carries the conventions and "This tab owns ITEM" once | 3 | 3 Codex, 9 Claude | Native |
| With Tommy's `approval_policy = "never"`, `approvals_reviewer = "auto_review"` and `default_permissions` in the home configuration, and across a resume and a fork in a new app-server, a Codex main thread's write to another repository fails, or asks Tommy and changes nothing when he refuses; no model decides it, and the agent is told how to hand it off or the plan records that it can't be. A `thread/settings/update` the terminal didn't send is undone, while a permissions change Tommy makes in the terminal stands. A sandboxed command can't connect to the relay's or the app-server's socket. Writes to `$CODEX_HOME/config.toml`, its command rules and its hooks fail. Its commit from a linked worktree and cold-cache `cargo build` and `uv sync` succeed without asking; `git push`, `gh pr create`, `tj item create`, `tj review` and `tj handoff` succeed or ask Tommy. | 4 | 3 | Native |
| A subagent reads a file in another worktree and in another repository; its writes to both fail or wait for a person, and change nothing when refused; its commit and a cold-cache build in ITEM's worktree succeed | 5 | 5, 7 | Native |
| Each refusal in 2.4's tables names its route, from a tab that owns nothing, one with an untracked item and one with a tracked item, and names every matching row's route. A tracked tab merges a step's pull request from its worktree that closes nothing, and the base of a stack, and is refused one that closes another issue. An untracked tab takes the reference of an issue its wait or merge names, also in a shared worktree, and is refused one another tab filed as separate. A branch in a worktree two items share refuses nothing. An item an open handoff offers is refused to every other tab. | 9 | 3, 7 | Integration against a fake `gh` |
| An offer's acceptance fails, naming the holder, once any tab holds its item | 2 | 8 | Integration |
| A subagent's tool list has none of `create_item`, `watch_pull_request`, `merge` or the delegate tools, and its withheld commands are refused, alone and after `cd x &&` | 6 | 5, 7 | Native |
| `create_item` with `"separate"` files the item unowned. Whether this tab owns nothing or an untracked item, its wait, merge and reference for the item are refused, and from step 8 its workflow run. `tj status` lists it; `tj handoff REFERENCE` from this tab offers it; another tab that owns nothing binds it by a wait or merge, and an untracked tab's wait or merge for it is refused, naming `tj handoff REFERENCE`. | 7 | 3 Codex, 7 Claude | Integration, then native |
| `create_item` with `"this-tab"` from a tab whose item is untracked gives it the reference, as does its wait for an issue with no item row that the evidence rows allow, with `item` left out, and `tj status` shows it. A wait naming another item is refused, naming ITEM. A second reference by either route is refused, a repeated wait for the same issue isn't a second, and a retry with the same `request_id` finishes an interrupted `create_item`. | 8 | 3 | Integration |
| A second live binding for one session is refused by the Rust binding call, and from step 8 by the index | 1 | 3, 8 | Integration, real SQLite |
| From an agent's shell with its session variable removed, a new task whose text names the session's item, and a handoff with `--from` naming another session, are refused, also when `tj` starts through `systemd-run --user`, `setsid -f` or `tmux new -d` | 10 | 8 | Integration, real processes |
| In a disposable repository with no instruction files and only TJ's required plugins, the native cases above pass in tabs the Rust core starts, and their first request carries no delegation policy | 11 | 3, 5, 7; every tab from 8 | Native |
| Each subagent's receipt, `list_agents` row, `tj status` row and `tj open` title reads "part of ITEM" | 12 | 5, 7 | Native |
| The 3 Dec case (#260): five `"separate"` items filed in one Claude tab show in `tj status` with their tab and time | 7 | 7 | Native |
| A tab's `message_tab` to the tab owning another item reaches it at its next turn, with the sender's item and a full link; a resumed closed tab gets it then; a two-line or 201-character text is refused | 13 | Codex 3, and 8 for a tab `tj recover` resumes; Claude 3 if O13 is taken, otherwise 9, and 7 for sending | Unit for the text, integration for storing, native for delivery |
| A subagent has no `message_tab` | 13 | 5, 7 | Native |
| The native cases of steps 3, 5 and 7, on Windows | 4, 5 | 3, 5, 7 | Native, Windows |

---

## 6. Running it

Nothing to set up. Each step ships in TJ's own build, and a running session gets it at its next launch. Step 1 needs only the updated `tj`.

The schema change in step 3 replaces the database once, after copying it beside itself, as every schema change does ([when the session database is replaced](../../docs/sessions/README.md#when-the-session-database-is-replaced)). Rollback is reverting the step's pull request and restoring the `.vN.bak` copy, because an older build refuses the newer database.

---

## 7. Delivery

| Step | Builds | State |
| --- | --- | --- |
| 1 | The Python `tj`: `--successor` removed, a rerun limited to a new task's offer, and the refusals and hints rewritten. Also the vision row, and `AGENTS.md`, `docs/workflows/README.md`, the plan and the native recovery check updated. | In review, [#269](https://github.com/tjentic/tjentic/pull/269) |
| 1, agent-standards | `agent:lanes` loses the successor and "item stays" sentences | In review, [agent-standards#34](https://github.com/tjentic/agent-standards/pull/34) |
| Core 3 | Codex: the one-item check, `create_item`'s `item`, separate-item records, the wait and merge gates, the item in developer instructions, the main thread's sandbox, `tj status`' list of separate items, and `message_tab`. Claude: the check on pull-request waits, and receiving tab messages if O13 is taken. `docs/sessions/README.md` loses "One session can work on several items". | Waits for core step 3 |
| Core 5 | Codex `delegate`'s confinement, withheld tools and "part of ITEM"; native subagents off, if O11 is taken | Waits for that step and #105's design |
| Core 6 | Claude headless: the item in `appendSystemPrompt`, O10's write confinement and the `Bash` sandbox check | Waits for core step 6 |
| Core 7 | Claude's screen and Claude delegation: `create_item`'s `item`, the merge gate, the item at launch, subagent confinement and sending tab messages | Waits for core step 7 |
| Core 8 | Handoff in Rust, so every tab gets every gate: the one-item index, O8 with its failed acceptance, reference matching for the Python routes' replacements, the caller found by process, `--from` removed and the hint replaced by the tool's schema; release once O7 is answered | Waits for core step 8 |
| Core 9 | Claude's main conversation: the item after compaction, and write confinement | Waits for core step 9 |

The acceptance cases for steps 3 to 9 wait in the [plan](../../plans/migration/PLAN.md#one-item-per-tab) until each step's design takes them.

---

## 8. Checklist answers

### 8.1 Python, step 1

| Item | Answer |
| --- | --- |
| Distribution, modules, public API | Unchanged: `tjentic`'s `cli`, `workflows.handoff`, `workflows.ownership`, `workflows.runner` and `sessions.claude`/`codex`. No new module or export. |
| Entry point and I/O | Unchanged; argparse drops one option |
| Dependency direction | Unchanged |
| Records, enums, dispatch, behaviour owner | Unchanged. `refuse_owned_work` loses a branch, and `offered_by` counts only a new task's offer. The `_OWNED` query is unchanged, so an accepted task stays owned when an older build's later offer of it was cancelled. An older build's open offers are in [what could go wrong](#4-what-could-go-wrong). |
| Adapters, protocols | Not applicable |
| Exceptions, absence, reporting | `TjenticError`, as today, with new texts only |
| Packages | None needed |
| Tests | `test_ownership.py`, `test_cli.py` and `test_handoff.py`, as in [the tests](#5-the-tests). The successor-only scenarios are removed with the flag. |
| Toolchain | Unchanged |

### 8.2 Rust, core steps 3 to 9

Each step's building agent writes the detailed answers into the core design's [checklist section](../core.md#26-design-checklist-for-steps-2-and-3) before it writes code, as steps 2c and 2d did. What this design decides:

| Item | Answer |
| --- | --- |
| Crates | One package, `tj`, unchanged. Step 8's process control (a subreaper on Linux, a job on Windows) is compared in step 8's design. |
| Modules | A new `domain::ownership` owns the rules: what a session owns, what each gate admits, and separate items. It sits beside `domain::owner`, whose `Owner` is a session's identity, and apart from `domain::item`, which creates tracker items. The store adapter stays in `sqlite`. The drivers apply confinement in their own adapters, `codex` and `claude`. |
| Visibility | `domain::ownership` exports its types and errors. The store's queries stay `pub(crate)` in `sqlite`. |
| Wiring | The session command builds the store and passes it to the driver. Nothing reads ownership from the environment. |
| Names | `Ownership`, a session's live item or none; `Relation`, `create_item`'s `this-tab` or `separate`; `Confinement`, a subagent's worktree, writable roots and withheld commands; `SeparateItem`, an item a tab filed as separate work; `Note`, a tab message's one line; the tool `message_tab` |
| Values | `Relation` is a closed enum. The worktree is the existing `Worktree`, whose invariants the store already checks. `ownership::Note` holds one line of 1 to 200 characters; `Note::new` returns `NoteError { Blank, Lines, Long }`, and the note becomes step 2e's `message::Body` with the sender's item. |
| Entities | The workflow item's ID stays text until step 8, since the two programs spell it differently: Python writes a hyphenated `uuid4`, and Rust's `Store::bind` lets the store write 32 hex characters. From step 8 it is `TypedUuid<WorkflowItem>`, hyphenated. `SeparateItem` has `Id<SeparateItem>` from the store, with its tracker reference, worktree, filing session and time. |
| Aggregates | The workflow item is the root. Its transfers and waits are held by ID, as today. |
| State | An item's owner goes from none to a session once, by a binding call, follows the tab to its new main thread (2.1), and goes back to none only by closeout or release. Each transition is a method returning a result. |
| Behaviour | `Ownership` has one method per gate in 2.4, `create`, `watch`, `merge` and `delegate`, each returning its own result, and `follow` for a new main thread. There are no free functions. |
| Events | Binding returns the new ownership. The tool handler passes it to the Codex driver, which resumes the thread with the new developer instructions (2.3). Release raises nothing a module reacts to, beyond the store's `pr_owner_changed` trigger. |
| Ports | `ownership::ports::Bindings`, the store as a boundary, since the core gives each area one port: bind, follow, release, finding an item's owner, and the separate items, each with its own error. `follow` re-addresses the item's pending messages in the same transaction, a write 2e's `Messages` port lacks, so `Bindings` owns it. `sqlite` implements it. The gates need a pull request's closing references and head branch, which the `forge` port gains, and each worktree's checked-out branch, through a new `ownership::ports::Worktrees` that the `worktree` adapter implements. `Bindings` also reads open offers, and moves a tab's separate filings on a Codex `/new`, or `/fork` or `/resume` to a thread that owns nothing. No port exists only for a mock. |
| Wire and row types | `create_item`'s `item` argument converts to `Relation` at the tool edge. `watch_pull_request`'s `item` keeps its meaning. Rows stay in `sqlite`. |
| Storage | Diesel and SQLite, as selected. The one-item check runs in the binding's transaction. From step 8 the index is the final check, and its unique violation maps to "already owns", not to a storage error. Separate items get a table with the filing session and time, and untracked items' tracker references get a table beside `items` (2.1). The schema change is a new baseline version. |
| Error enums | Each `Bindings` operation has its own error in `domain::ownership`: `BindError` with `AlreadyOwns { item }`, `FollowError`, `OwnerError`, `FileError` for filing a separate item and `SeparateError` for listing them; `sqlite`'s own `BindError` converts into the domain one at the adapter. `domain::session::BindError`, about launches, is unchanged. Each other gate in 2.4 has its own error in `domain::ownership`. `WaitRefusal` and `MergeRefusal` each hold `Reasons<R>`, a non-empty list of that gate's own reason enum, one per matching row, so one refusal carries every route. `Reasons<R>` lives in `domain::ownership`. The reason enums are `WaitReason` and `MergeReason`, covering another tab's item (`OwnedElsewhere`), an item an open offer holds (`Offered`), an item this tab filed as separate (`FiledHere`), another tab's separate item (`FiledElsewhere`), another item's worktree (`BuiltElsewhere`), an issue besides ITEM's (`OtherIssue`), issues of several items (`SeveralItems`) and, for the wait, a name other than ITEM's (`NotThisItem`), each with the item. `CreateItemError` covers a second `"this-tab"`. Each names the item and the route to take. Reading open offers has `OffersError`, and the `Worktrees` port `ListWorktreesError`. An acceptance gets `domain::ownership::AcceptOfferError::BoundElsewhere { owner }` in step 8, apart from `domain::wait::AcceptError`. Release's enum waits for O7. `message_tab` has `MessageTabError { Ambiguous { matches }, NoOwner { item }, OwnItem, Lookup(OwnerError), Note(NoteError), Send(SendError) }`, with the port's `OwnerError` and 2e's `SendError` as sources. |
| Panics | None: every refusal is a result |
| Crates compared | No general-purpose need until step 8: the sandbox and permission options are the clients' own, and the store is the existing Diesel adapter |
| Tests | As in [the tests](#5-the-tests): store cases against real SQLite in `tests/it`, gates as unit tests beside `ownership`, and the rest native |
| Toolchain | Unchanged, with no `unsafe` |

---

## 9. Open questions

- [ ] **O7, releasing an orphaned item** (owner: Tommy), as in the [requirements](requirements.md#9-open-questions)
- [ ] **O10, confining a Claude subagent's writes** (owner: step 6's design, with Tommy accepting the departure from the core design)
- [ ] **O13, tab messages on Claude's screen before step 9** (owner: Tommy)
- [ ] **O11, Codex's native subagents between steps 3 and 5** (owner: Tommy)
- [ ] **O14, the two `agent:lanes` sentences TJ doesn't enforce yet** (owner: Tommy)
- [ ] **O15, TJ's approval settings for the threads it starts** (owner: Tommy)

---

## 10. Status and change log

Proposed 3 Dec 2026.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 3 Dec 2026 | Proposed, with Tommy's decisions O1 to O5. #260's two proposals are folded in: its successor before compaction is rejected by O1, and its question at item creation becomes O9. |
| 3 Dec 2026 | Changed after the independent review:<ul><li>The one-item rule is a check in the Rust binding until step 8, so it doesn't break the Python handoff.</li><li>The Codex sandbox names its real fields and every folder a commit, a handoff and a build need.</li><li>`delegate` confines writes and no longer reads the task's text.</li><li>`create_item` always asks whether its item is this tab's or separate.</li><li>Each gate has a step per client.</li><li>Claude subagent writes are undecided (O10), and so are Codex's native subagents (O11).</li><li>Release waits for `tj approve`'s answer.</li><li>Ownership follows a tab's main thread.</li><li>A pull request is ITEM's by its closing references.</li><li>The Rust checklist is corrected, and the Windows and shared-worktree gaps are added.</li></ul> |
| 3 Dec 2026 | Messages between tabs (2.8, O12), from Tommy's requirement relayed by the coordinating tab |
| 3 Dec 2026 | Changed after the second independent review:<ul><li>The gates are scoped to tabs the Rust core starts; Python-opened tabs wait for step 8.</li><li>The filing tab can't take back its own separate item.</li><li>The main thread asks Tommy on a blocked write (`on-request`), and its Git directories and client homes are named.</li><li>The clone, nested-worktree and unchosen-filing gaps are recorded.</li><li>A move on `/new` rebinds waits and messages.</li><li>An untracked item can merge its own pull request.</li><li>O11 follows from O4, and tab messages on Claude's screen become O13.</li><li>The Rust checklist gives a port, per-gate methods and the item ID's spelling.</li></ul> |
| 3 Dec 2026 | Changed after the third independent review:<ul><li>TJ's threads pass `approvalsReviewer: "user"`, so no configured `auto_review` model decides (O15).</li><li>The relay replaces every approval and sandbox field.</li><li>The client homes aren't writable roots.</li><li>A subagent's blocked write waits for a person, as the core says, instead of being denied.</li><li>An untracked item adopts only the pull request from its own branch.</li><li>The process-manager and clone routes are standing gaps.</li><li>The O5 transition is its own decision (O14), and O11 is undecided.</li></ul> |
| 3 Dec 2026 | Changed after the fourth independent review:<ul><li>2.5 states what the main thread's confinement guarantees, and hands core step 3's design the relay's details with the evidence found: the six requests that change settings, their loss on a resume, sockets and the proxy profile, and the handoff's writes.</li><li>A wait adopts an issue only through a pull request from the tab's own branch.</li><li>The wording of a blocked subagent write is corrected.</li><li>Cells that depend on O11 and O14 are conditional.</li></ul> |
| 3 Dec 2026 | Changed after the fifth independent review, and for the lane-guidance gap that the audit tab raised:<ul><li>2.5 guarantees that sandboxed commands can't reach the relay's or app-server's sockets, and that handoffs, filing and pushing work.</li><li>A tab that owns nothing can't take another tab's work through a wait or merge, and every merge refuses an issue filed as separate.</li><li>The branch evidence depends on #179.</li><li>The `agent:lanes` pointers give way to TJ's own lane guidance.</li></ul> |
| 3 Dec 2026 | Changed after the sixth independent review:<ul><li>2.4's wait and merge rules are one table of refusals on evidence, applied to every tab, so a step's pull request that closes nothing still merges, and a shared worktree is no evidence.</li><li>The separate-item refusal is the filing tab's again, so another tab may take the item.</li><li>TJ's state folder is no longer a writable root: step 3 chooses, and the risk of a writable store and the conflict between the socket guarantee and `gh` are recorded.</li><li>Where an agent learns its lane without standards is O16.</li></ul> |
| 3 Dec 2026 | Changed after the seventh independent review:<ul><li>An untracked item takes an issue's reference only through a pull request built in its own unshared worktree, as before the sixth review.</li><li>An item an open handoff offers is refused to other tabs.</li><li>Each refusal names a route that works, and the first matching row wins.</li><li>Every `tj` command that writes TJ's state is step 3's choice.</li><li>O16 moved to the plan's lane-table gap as an open question for core §3.5, which owns lanes.</li><li>A stale test row is removed.</li></ul> |
| 3 Dec 2026 | Changed after the eighth independent review:<ul><li>An untracked item can take an existing issue's reference by a wait that names it, a declaration like `create_item`'s, so a tab in a shared worktree has a route before #179.</li><li>An acceptance that fails once its item is bound elsewhere moves into 2.1, for step 8.</li><li>A refusal names every matching row's route, and the offered-item row names the open offer.</li><li>A command that can self-update asks Tommy.</li><li>Separate filings move on every Codex `/new`.</li></ul> |
| 3 Dec 2026 | Changed after the ninth independent review:<ul><li>How an untracked item takes an existing issue's reference became a decision: evidence or a declaration, refused for separate items, with the unverified declaration as a risk.</li><li>An unproven issue's refusal names both routes.</li><li>The acceptance rule covers every offer, and the Python gap is dropped, since the Python acceptance already refuses.</li><li>A refusal carries every matching reason.</li><li>Every command that can self-update asks Tommy.</li></ul> |
| 3 Dec 2026 | Changed after the tenth independent review:<ul><li>The declaration through the wait's `item` is dropped, since that field already names the item to bind. An untracked item takes the reference of the issue its wait or merge names, refused for another tab's separate item (O17).</li><li>A release clears a reference an untracked item took.</li><li>Each gate has its own reason enum.</li></ul> |
| 3 Dec 2026 | Changed after the eleventh independent review:<ul><li>A tab that owns ITEM can wait only for ITEM, so its wait is ITEM's, and the Python tool's default `item` counts as left out.</li><li>Only an issue with no item row gives a reference, and a reference belongs to one item.</li><li>Release also removes the wait that gave a reference.</li><li>The risks of O17 are stated with their steps, and the reason enums are named.</li></ul> |

</details>

Not verified when written:
- Claude's `acceptEdits` behaviour and whether its sandbox confines `Bash` writes (O10).
- Whether the Codex terminal sends a sandbox policy on every turn, and whether a Codex thread can load command rules of its own.
- Whether a Codex model asks to run a write unsandboxed after the sandbox blocks it.
- That the proxy profile breaks the kitty launch and `gh`'s keyring, inferred from its blocking sockets, and what a Python handoff writes in `$CODEX_HOME`, read from the code.
- Whether a fork in a new app-server keeps TJ's settings.
- Whether Claude's compaction summary keeps the item.
- Both sandboxes on Windows.

The independent reviews checked these on Codex 0.172.0 on 3 Dec 2026, in throwaway folders:
- each request's sandbox, approval and reviewer fields, and their loss on a resume in a new app-server;
- that `.git` and a linked worktree's Git directory stay read-only under a writable root;
- that a cold cache's folders are read-only;
- that `prefix_rule` forbids or asks for a command, by prefix only;
- that a sandboxed command reaches sockets outside its roots with the network on, and that the managed network proxy profile stops it;
- that a running app-server re-reads `config.toml` at each `thread/start`;
- that an `apply_patch` edit outside the roots asks directly.

The code was read at `main` `92fefe7` on 3 Dec 2026. The compaction thresholds come from tjentic's Claude transcripts, 28 Nov to 2 Dec 2026, read by the session that owned #260.
