# An item's work stays in the tab that owns it

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 4 Dec 2026, in a comment on [#266](https://github.com/tjentic/tjentic/pull/266). O1, O3, O4, O5 and O2's binding by `create_item` are his decisions of 3 Dec 2026, relayed by the coordinating tab. On 4 Dec 2026 he accepted O7, O10, O11, O13, O14 and O18, rejected O15's override, and asked for this page to be cut to the rules, with each later step's mechanism in that step's design. O2's other calls, O6, O8, O9, O12 and O17 are this design's. Step 1 is built: [#269](https://github.com/tjentic/tjentic/pull/269) and [agent-standards#34](https://github.com/tjentic/agent-standards/pull/34). |
| Level | Full ([requirements](requirements.md#7-blast-radius-and-level)) |
| Requirements | [The requirements](requirements.md). This page links them and doesn't repeat them. |
| Item | [#265](https://github.com/tjentic/tjentic/issues/265) |
| Scope | The rules: which tab owns which item, the gates that refuse other work, compaction in place, what a tab and its subagents may write and call, short messages between tabs, and the rule text that goes. How each core step builds them, with the evidence and acceptance cases, is in that step's section of the [core design](../core.md#6-build-order). |
| Builds on | The [core design](../core.md), accepted 30 Nov 2026: [lanes and delegation](../core.md#35-lanes-and-delegation), [TJ's tools](../core.md#37-tjs-tools-and-errors) and [permission prompts](../core.md#38-permission-prompts-in-subagents). O10, O11 and O13 depart from it, and the core design records each since Tommy accepted them. |
| Code read | `main` at `92fefe7`, and agent-standards `main` at `fbcfade`, 3 Dec 2026 |

### In 30 seconds

- **Nothing moves an item between tabs.** `--successor` is gone. A session can't hand off its own item, and a shell can't take it. A full context is compacted where it is, with the tab's item in the text each client rebuilds afterwards. A closed tab is resumed with `tj recover`, as [decision L13 in #151](https://github.com/tjentic/tjentic/blob/d5c5f842b04ec767fe5f1dd5979f021d6bb7c92c/designs/session-lifecycle/decisions.md#13-l13-tj-recovers-forms-for-one-session-listing-and-search) says.
- **A tab's session owns one item in its life.** Every `create_item` says whether its item is this tab's or separate, and a pull-request wait or merge binds a tab that owns nothing. After that the tab files only separate work, and TJ refuses its wait or merge for any other item. New work after its item closes goes to a new tab.
- **A subagent writes only where its item's work needs.** It may read anywhere. A write outside its item's worktree and tool folders fails or asks a person, and it gets no tool or command that creates separate work.
- **Tabs sync by short messages, rarely.** A tab sends another a one-line TJ message, addressed by the item that tab owns. It arrives at the recipient's next turn.
- **The rule leaves the text.** The invariant's own wording moved in step 1 into the vision and TJ's refusals. Guidance that TJ doesn't enforce yet stays until the step that enforces it.

---

## 1. The boundary

| Inside | Outside |
| --- | --- |
| Which tab owns which item, and the gates that read it: handoff, `tj workflow run`, `create_item`, `watch_pull_request`, `merge`, `delegate` and `message_tab` | When to delegate: [#105](https://github.com/tjentic/tjentic/issues/105), decision D6 |
| What a tab's main thread and its subagents may write and call | How each client confines them: the core design's steps for the [Codex driver](../core.md#63-step-3-codex-driver-and-relay), [Codex delegation](../core.md#65-step-5-delegation-on-codex-and-tj-open), [headless Claude](../core.md#66-step-6-claude-driver-headless), [Claude's screen](../core.md#67-step-7-claudes-own-screen-claude-delegation-and-the-acp-subagent-view), [the cutover](../core.md#68-step-8-cutover-to-one-tj) and [your main conversation](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation), each with its cases |
| Keeping a tab's item through compaction | The clients' compaction itself |
| Short messages between tabs | Their storage and delivery: step 2e's messages and each driver |
| The text TJ injects, and the rule text in instruction files and `agent:lanes` | Which lane a subagent runs on: [lanes and delegation](../core.md#35-lanes-and-delegation), decision D2 |
| | Who merges: the [review gate](../review-gate/design.md) and core step 3's merge tool |
| | How TJ knows a caller is a person: the core design's open question [review before ready](../core.md#7-open-questions), which release waits for ([O7](#3-decisions)) |

It talks to the store's `items`, `transfers` and `pr_waits` tables, each client's launch options and control protocol, and the tracker through `create_item`.

---

## 2. The plan

### 2.1 Ownership

An item's owner is one session, `items.thread`, and a live item is one whose `phase` isn't `closed`. A session's other links to items aren't ownership, such as the several items [one session can work on](../../docs/sessions/README.md).

An item a handoff offered, until an offer of it is accepted:
- An open offer holds it.
- A declined offer leaves it with its sender, as today.
- Once its latest offer is cancelled, nobody owns it, as the Python `tj` treats it today. A tab's binding of it then records an accepted transfer to that tab in the same transaction, the record the Python `tj` reads. So both programs count it as the tab's, and its own handoff of it and a shell's are refused as for any owned item.

A tab is the terminal that shows a session. Ownership follows the tab's main thread:

| In a tab | What happens to its item |
| --- | --- |
| Codex `/new` or `/fork`, or `/resume` to a thread that has never bound another item and holds no filing of the tab's item | The binding, live or closed, moves to the new main thread in the same tab, with the item's pull-request waits and its pending tab messages, so neither is stranded. |
| Codex `/resume` to a thread that owns another item, once bound one, such as a released thread, or holds a filing of the tab's item | Each thread keeps its own item, so no session ever has two. The one the tab left is like a closed tab's. |
| A Codex fork the tab doesn't show | Owns nothing |
| Claude `/clear` on its own screen | Claude starts a conversation TJ doesn't see until step 9. TJ's tools keep the session the tab launched with, so its waits still bind as that session, which keeps its one item. A `/resume` on the screen that switches to another session's conversation still waits as the launch session, so that session's item is refused as another tab's. The plan records both until step 9. |

A tab's separate-item filings on every Codex `/new`, `/fork` and `/resume`, whether or not the binding moves or the tab owns an item:
- The new main thread gets them, and the thread it left keeps them. So neither the thread that filed an item nor a later main thread of its tab can take it back, even resumed in another tab.
- A thread that left the tab before a filing is another tab for that item, and may bind it.
- No thread both owns an item and holds a filing of it: a new main thread doesn't get a filing of the item it owns, and the binding doesn't follow to a thread that holds one.

The rules:

- **One item per session, in its life** ([O18](#3-decisions)). A session binds once. A session whose item has closed binds no other, so new work after a merge goes to a tab of its own, as Tommy's test for separate work says. A session whose binding moved with its tab to a new thread still counts it, so resumed in another tab it binds nothing new.
  - The Rust binding call checks this in its own transaction, counting the session's live and closed items. An item the session has offered, and not yet seen accepted, doesn't count. SQLite runs one writer at a time, so the check needs no index.
  - Until step 8 the Python handoff gives a new task's item to its sender while the offer is open, and Python's `tj workflow start --thread` and `tj handoff --to` bind an existing session with no check. `tj workflow run` binds a new thread, so it gives no session a second item. The plan records the gap. From step 8 those routes are gone, so the check holds for every caller. A session they left with two live items keeps both and binds no third, which is why there is no unique index: it would reject that session at the cutover.
- **Bound at the first of:**
  - an accepted handoff;
  - a `tj workflow run`;
  - a `create_item` with `item: "this-tab"`;
  - a `watch_pull_request` or `merge` from a tab that owns nothing, for an item no tab owns or offers and this tab didn't file as separate work. An issue whose live item row no tab owns binds that row, never a second one, when the row is in this tab's worktree. Another worktree's row is refused, since a tab's sandbox and subagents work in its own worktree.
- **A handoff names its item** in its receipt and `tj status` row, and the recipient's tab title starts with it, from step 8, so each tab shows which item it holds ([done-when 12](requirements.md#6-done-when)).
- **A new task's item has no owner until a recipient accepts it**, from step 8 ([O8](#3-decisions)). The transfer records the sender.
- **An acceptance fails when its item was bound meanwhile**, for every offer, so no offer moves an item a tab owns ([done-when 2](requirements.md#6-done-when)).
  - From step 8 it fails when any tab holds the item, since O8 leaves an offered item unowned, and names the holder.
  - Until then the sender is excepted, because the Python offer of a new task gives the sender its item while the offer is open. The Python acceptance already fails when the owner is no longer the sender, without naming the holder.
- **An untracked item can take its tracker reference once.** A handoff's task has a prose name. When its tab files the tracker item for that same work, or waits on an existing issue, or merges the one pull request that closes it, and [the gates](#24-a-tabs-gates)'s evidence rows allow it ([O17](#3-decisions)), TJ stores the reference beside the item rather than renaming it.
  - Only an issue with no live item row gives a reference, and a reference belongs to one item, so one issue never gets two items. A closed row doesn't count.
  - Not renaming it keeps the Python `find_item`, the refusal's spellings and the tab title working. The Rust gates match both the name and the reference. The Python `find_item` and `owned_items_named` read only the name until step 8, a gap the plan records.
  - A retried `create_item` finishes the first, and a wait is idempotent by its issue.
  - Why: without this, a tab that files its own item, as this design's tab filed #265, would make its own work separate.
- **Ownership ends at closeout or release.**
  - A merged pull request's closeout closes the item, as today. The session still counts it as its one item.
  - Other tabs' gates and bindings read only live items. When a pull request closes an item by mistake and its issue is reopened, a new tab binds a new item for that issue, and the closed row blocks neither.
  - Release is only for an item whose session can't be resumed ([requirement 2](requirements.md#3-requirements)). It sets the owner to none, and the store's `pr_owner_changed` trigger ✔ parks the item's waits until a tab binds it. The released session still counts the item, so if it is resumed after all it binds nothing new.
  - A wrong reference isn't undone by release. A person clears the reference an untracked item took, which ends the item's wait on that issue, so its pull request can't later close the item. The session keeps its item.
  - Only a person releases an item or clears a reference, and TJ does either only once it can tell a person from an agent: the answer to how `tj approve` knows its caller is a person ([O7](#3-decisions)). The plan records the gap until then.

### 2.2 Nothing moves an item (built in step 1)

- `tj handoff` has no `--successor`. A session's handoff that names an item it owns is refused, with one exception: a rerun of its own unanswered offer of a new task after a failed launch. The exception covers only an item TJ created for that task, so an older build's offer of an item its sender owned can't be rerun.
- A shell's handoff of an item a session owns is refused. The refusal names how to resume the owning session ([L13 in #151](https://github.com/tjentic/tjentic/blob/d5c5f842b04ec767fe5f1dd5979f021d6bb7c92c/designs/session-lifecycle/decisions.md#13-l13-tj-recovers-forms-for-one-session-listing-and-search)).
- The refusal carries the guidance at the moment it applies: "This session already owns ITEM, so its work stays in this tab: a part it needs, such as investigation, goes to a subagent, and a full context is compacted here. TJ never moves an item to another tab."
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
| Claude's own screen | `--append-system-prompt` at launch, from step 7: the tab's item, and from step 8, when the Rust handoff launches a recipient, the item it is offered | Ownership bound after launch can't reach the screen until step 9. Whether Claude's compaction summary keeps the item is unverified, and the plan records the gap. |

TJ reads no context use. Reading Claude's transcripts or Codex's `token_count` events would only matter for handing off before compaction, which Tommy ruled out ([O1](#3-decisions)).

### 2.4 A tab's gates

A pull-request wait or merge is refused on evidence that the pull request is other work, so a step's pull request that closes nothing still merges.
- Each refusal applies to the tabs its row names.
- A refusal names the route of every row that matches, since each is its own reason and clearing one leaves the others. Each route it names works when run, by that tab or, where the route is Tommy's, by him.
- The rows apply to the item a call would bind and to every issue it would attach.
- Until a tab has `message_tab`, or the owning tab can receive one, a refusal that would name it names the owning tab and its item instead, as `tj status` shows them. Claude's screen receives from step 3, through the `tj watch` monitor, and sends from step 7. A Codex tab the Python `tj codex` opens sends and receives from step 8.
- An allowed wait or merge from an untracked tab gives ITEM the issue's reference ([O17](#3-decisions)), as the second table says.

| Evidence | Refused for | The refusal names | Why |
| --- | --- | --- | --- |
| The pull request closes, or the wait names, an issue whose live item another tab owns | Every tab | `message_tab` | That item's work is its own tab's ([requirement 1](requirements.md#3-requirements)) |
| It closes, or the wait names, an issue whose item an open handoff offers to another tab | Every tab | The open offer, which `tj status` shows with its recipient | The offer gives the item to its recipient ([ownership](#21-ownership)) |
| It closes, or the wait names, an issue this tab filed as separate, while no tab owns it and no offer holds it | Every tab | `tj handoff REFERENCE` | Filing it as separate said it isn't this tab's work, and doing it here is the #260 failure |
| It closes, or the wait names, an issue another tab filed as separate, while no tab owns it and no offer holds it | A tab whose item is untracked | `tj handoff REFERENCE` | Taking its reference would fold separate work into ITEM. A tab that owns nothing may take it, as a tab of its own. |
| It closes, or the wait names, an issue with a live item row that no tab owns or offers | A tab whose item is untracked | A tab of its own for that item | The issue already has an item ([requirement 1](requirements.md#3-requirements)) |
| Its head branch is checked out in a worktree that only another tab's item uses | Every tab | `message_tab` | It was built there, so it is that item's work whatever it closes. A worktree this tab also uses, or two items share, is no evidence either way, until [#179](https://github.com/tjentic/tjentic/issues/179) gives each item its own. |
| It closes an issue other than ITEM's | A tab whose item is tracked | Removing that issue's closing keyword or splitting the pull request, and a tab of its own for the issue | Work with its own tracker item is separate work ([requirement 5](requirements.md#3-requirements)) |
| It closes issues of more than one item | A tab whose item is untracked, or that owns nothing | Splitting the pull request, and a tab of its own for each issue that isn't this tab's | A tab owns one item ([requirement 1](requirements.md#3-requirements)) |

"A tab of its own" is `tj handoff REFERENCE` where the handoff can offer that item. Until step 8 the Python handoff offers only a row its caller owns, or a new row in its own worktree. So for an existing row it doesn't own, or one in another worktree, the refusal names a step for Tommy instead: he opens a tab in the row's worktree, whose wait binds the row ([ownership](#21-ownership)). Nothing yet keeps an agent from opening that tab itself: core step 3 decides how `tj codex` and `tj claude` run from a sandboxed thread, Claude's screen is unconfined until step 9, and the plan records the gap. From step 8 the handoff offers any unowned live row.

What an allowed call does:

| Call | When the tab owns nothing | When it owns ITEM |
| --- | --- | --- |
| `create_item` | `item` is required. `"this-tab"` files the item and binds it. `"separate"` files it unowned. | `"this-tab"` gives ITEM its tracker reference, only while it has none. `"separate"` files it unowned. The result names `tj handoff REFERENCE`. |
| `watch_pull_request` and `merge` (core step 3) | Binds the item of the waited issue, or of the one issue the pull request closes, if it closes one. `item` is left out, names the waited issue, or names a new item, which takes the issue as its reference. Naming any other existing item is refused, since that item would close when an unrelated issue's pull request merges. | A tab that owns ITEM can wait only for ITEM, so its wait is ITEM's. `item` is left out, names the waited issue in any spelling, as the Python tool sends it, or names ITEM by name or reference. Any other name is refused, naming ITEM. A session that owns two items, as a tab the Python `tj` opens can until step 8, names one, or the wait is refused naming both. While ITEM is untracked, it takes the reference of the waited issue, or of the one issue a merged pull request closes ([O17](#3-decisions)), and `tj status` shows it. |
| `delegate` | Starts the subagent in the tab's worktree, confined to it as a subagent is to ITEM's, and its receipt, row and title say it is part of a tab with no item yet | Starts it in ITEM's worktree |
| `tj handoff` | As today | As in [nothing moves an item](#22-nothing-moves-an-item-built-in-step-1) |

A tab whose session's item has closed, or whose session has bound an item and owns none now, because it moved to another thread or was released, is refused `create_item` with `"this-tab"`, a wait, a merge and `delegate`, each naming a new tab, also when ITEM's issue is reopened ([O18](#3-decisions)). Until step 8 that new tab is a handoff under a new task name, since the Python handoff of the issue's own name offers the closed row, and the plan records the gap. It may still file separate work and send tab messages.

A `"separate"` item gets no workflow row, only a record of the tab that filed it and when.
- `tj handoff REFERENCE --next ACTION` from the filing tab creates its row and offers it, as a handoff of a named item does today.
- A declined or cancelled offer leaves the item unowned and still filed by that tab, so the tab can offer it again and another tab may bind it. Until step 8 the Python handoff leaves the filing tab holding the row after a declined offer, and the plan records the gap; after a cancelled one nobody owns it, as [ownership](#21-ownership) says.
- `tj status` lists each separate item that no tab owns, with its tab and time. That makes "five items in 24 hours, none handed off" visible on one screen, without TJ guessing which ones Tommy wants started.
- The filing tab can't take it back: its wait, merge, reference or workflow run for that item is refused. A workflow run binds the item to a new thread that the run drives, not to a tab Tommy watches, so separate work goes through a handoff instead. Another tab, such as one Tommy opens for it, may bind it. The Python `tj workflow run` and `tj workflow start --thread` can still bind it until step 8.

`delegate` doesn't read the task's text. Investigation the tab needs may read another item or repository, as D6's 29 Nov failure requires, so only writes are confined ([what a tab and its subagents may write](#25-what-a-tab-and-its-subagents-may-write)).

Every gate applies to tabs the Rust core starts, in the steps [delivery](#7-delivery) lists. A tab the Python `tj` opens, from `tj codex`, `tj claude`, a `tj handoff` recipient or `tj recover`, gets only the pull-request wait gate, through `tj-listener register`, until step 8 replaces the Python launcher. Until step 7 the Python `create_item` passes the listener no session.

### 2.5 What a tab and its subagents may write

**A Codex main thread**, from step 3 ([O3](#3-decisions)):
- Writes go to ITEM's worktree, or to the launch worktree while the tab owns nothing, and to what the work needs: the worktree's Git directories, the temporary folders and the toolchain caches. A commit, a build from a cold cache and a test run work without asking. The repository's other worktrees hold other items, so they aren't writable.
- A write elsewhere fails, or asks as the person's own approval settings say. TJ keeps those settings, as on Tommy's Claude tab ([O15](#3-decisions)). Under his `never` the write fails, and a one-off, such as an edit to his own `~/AGENTS.md`, is his to make. That failure is the separate-work test TJ can observe.
- Nothing the thread runs can loosen these settings: it can't write the client's own settings or reach TJ's sockets. A command it starts through TJ's `process` tool runs under the same sandbox and command rules.
- Network access stays on, so pushing, `gh` and `tj handoff` work. Separate work is handed off from this thread, and pushing is the item's own work.
- Claude's own screen gets this confinement from step 9.

**A subagent**, started by `delegate` on Codex in step 5 and on Claude in step 7:
- It runs in ITEM's worktree and may read anywhere. It writes as a main thread does, to ITEM's worktree and what its work needs, never to TJ's state. A write outside fails, or goes to the person's own approval settings, as the core's [permission prompts](../core.md#38-permission-prompts-in-subagents) say ([O15](#3-decisions)). TJ never answers it. The person refuses separate work there and hands it off. On Claude, TJ's subagents start in `acceptEdits` with Claude's sandbox confining their writes ([O10](#3-decisions)). Where that sandbox isn't running, TJ leaves out the `Bash` allow rule, so every command waits for a person.
- It gets no tool or command that creates separate work or reaches another tab: none that files a tracker item, opens a pull request, registers or merges a pull-request wait, delegates, hands off, starts a session or messages another tab. Each is withheld alone, inside a compound command and through TJ's `process` tool.
- Its `report` returns the problem to its parent in its result, rather than offering an issue.
- Every delegate result, `list_agents` row, `tj status` row and `tj open` title reads "part of ITEM", beside the lane.

Until those steps, native subagents stay on with no confinement ([O4](#3-decisions)): Codex's until step 5 ([O11](#3-decisions)), Claude's until step 7. The rule text about subagents stays until then.

Two items can share one worktree until [#179](https://github.com/tjentic/tjentic/issues/179)'s first point is fixed, because a handoff still opens the recipient in the sender's worktree. Until then, confining a write to ITEM's worktree doesn't keep it off the other item there, and a branch in a shared worktree is no evidence of its item ([the gates](#24-a-tabs-gates)). The plan records the gap.

### 2.6 Messages between tabs

Tabs work independently. When one needs another to know something, such as "I'm done with this PR", it calls `message_tab` with the item the other tab owns and one line of text. Because a tab owns one item, the item names the tab.

- **Addressing.** The item is named by its tracker reference, or by its name and worktree while it is untracked. A name that matches items in several worktrees is refused, listing them. TJ finds the item's owner. It refuses when no tab owns the item, naming the tracker item instead; when the owning tab can't receive tab messages yet, naming that tab and its item; and when the item is the sender's own.
- **What arrives.** The recipient sees, at its next turn, "From the tab that owns SENDER-ITEM: TEXT", or "From a tab in WORKTREE: TEXT" when the sender owns nothing, with each pull request or issue as a full link. A closed tab gets it when it resumes. On Codex the message waits for that turn and never starts one. On Claude's screen until step 9 it comes through the `tj watch` monitor, as a pull-request notice does, which can start a turn in an idle session ([O13](#3-decisions)). Step 9's view holds it for the next turn.
- **Short and rare.** The text is one line of at most 200 characters ([O12](#3-decisions)). A longer one is refused, naming a handoff for new work and the tracker item for a record. TJ shows each message in both tabs' `tj status`, so a pair of tabs that talk often is visible.
- **Not from subagents.** A subagent reports to its parent only, so `message_tab` is withheld from it.
- **One route.** Each client's own cross-session messaging stays until `message_tab` reaches that client, then is withheld, as native subagents are.

| | Codex | Claude's own screen |
| --- | --- | --- |
| Receives | 3, in tabs `tj-listener codex` starts; 8 in tabs `tj recover` reopens | 3, through the `tj watch` monitor ([O13](#3-decisions)); 9 through TJ's view |
| Sends | 3, in tabs `tj-listener codex` starts | 7, when the screen gets TJ's tools with its session |

### 2.7 Who is calling

Today TJ treats a caller as a shell when the client's session markers are missing: `CODEX_THREAD_ID` for Codex, and both `CLAUDECODE` and `CLAUDE_CODE_SESSION_ID` for Claude. So `env -u CLAUDECODE -u CLAUDE_CODE_SESSION_ID tj handoff` passes as a shell, and a shell's `--from SESSION` then acts as that session.

TJ doesn't read a caller's identity from its environment. From core step 3 a tool call names its thread, because the driver receives it. From step 8 the `tj` command finds its caller by its process ancestors, and `--from` goes. A caller TJ can't place in a session, such as one started through another process manager, is a shell with no person proven behind it: it can't move an item. Its new task's text isn't checked against any session's item, since TJ can't tell it from Tommy's own shell, and the plan records the gap.

### 2.8 The text that goes

The invariant's own wording went in step 1, because Tommy's decision O5 puts it only in the vision and TJ's refusals. A sentence that guides an agent where TJ doesn't refuse yet stays until the step that refuses, so an agent is never left with neither the text nor the refusal ([O14](#3-decisions)). The plan records each as a gap.

| Text | Where | Goes in |
| --- | --- | --- |
| The hints' successor, "when the user asks" and "Continue the user's other work here" sentences; the assignment's "stays in this session…"; the successor refusal and "stop working" notice; the principle "Each item has one owning session…", which the vision's row replaces; and "An item stays in the session that owns it…" | `sessions/*.py`, `workflows/handoff.py`, `workflows/ownership.py`, `AGENTS.md`, `agent:lanes` | Step 1 (built), with [agent-standards#34](https://github.com/tjentic/agent-standards/pull/34) |
| "A different item or goal goes to a separate session" | `agent:lanes` | Core step 7, once both clients have the one-item gates |
| "Delegate related work that needs a fresh context to a subagent…" | `agent:lanes` | With #105's design (D6) |
| "Keep subagent work in the current conversation…" and the successor clause | Tommy's own `~/AGENTS.md` | Tommy edits it. TJ doesn't touch a person's own files. |
| The rest of the handoff hint: the command's syntax | `sessions/*.py` | Step 8, when handoff becomes a TJ tool with its own schema |
| Every pointer to the `agent:lanes` skill: both hints, both `--lane` help texts, the missing-lane refusal, the handoff's assignment and [the workflows page](../../docs/workflows/README.md). A repository that selects no standards never loads that skill, yet every TJ feature works without them ([the vision's harness principle](../../VISION.md#3-principles), Tommy, 2 Dec 2026). | `sessions/*.py`, `cli.py`, `workflows/lanes.py`, `workflows/handoff.py`, `docs/workflows/README.md` | What replaces them is [an open question in the core design](../core.md#7-open-questions), which owns lanes. Steps 5 and 7 for `delegate`, and step 8 for handoffs and workflow runs, unless Tommy asks for the Python change sooner. |

A tool's own description, such as `delegate`'s "part of the item this tab owns", stays. It describes TJ's interface, and the tool's refusal backs it up.

---

## 3. Decisions

| # | Decision | Status | Chosen | Rejected, and why |
| --- | --- | --- | --- | --- |
| O1 | A tab whose context is spent | Decided, Tommy, 3 Dec 2026 | Compacted in place; `--successor` goes | A successor before automatic compaction (#260): it moves the item, the one thing the invariant forbids, and needs TJ to read each client's usage records |
| O2 | When a tab gets its item | Decided: by Tommy for `create_item`, 3 Dec 2026; by this design for the other calls | Bound once, at the first binding call ([ownership](#21-ownership)) | Every tab owns an item from launch: a tab started for a quick question would need a name for its work before it had any |
| O3 | Confining a tab's main thread | Decided, Tommy, 3 Dec 2026 | Codex from step 3, network on ([what a tab and its subagents may write](#25-what-a-tab-and-its-subagents-may-write)); Claude's screen a recorded gap until step 9 | Confining Claude's screen now needs a permission mode other than bypass, which Tommy uses |
| O4 | Native subagents before TJ's `delegate` ships | Decided, Tommy, 3 Dec 2026 | Kept, with the gap recorded | Disabling them now: no subagents at all on Claude until step 7 |
| O5 | Where the invariant is written | Decided, Tommy, 3 Dec 2026 | One principle row in the vision, and TJ's refusals | Any `AGENTS.md` or skill text stating it: an instruction an agent has to remember |
| O6 | Reading context use | Decided, this design | TJ reads none | Reading it to show in `tj status`: no decision depends on it yet |
| O7 | Releasing an orphaned item | Decided, Tommy, 4 Dec 2026 | Answered with `tj approve`'s question of how TJ knows its caller is a person ([ownership](#21-ownership)); until then the plan records the gap | A typed confirmation at a terminal: an agent gets one with `script` or a pseudo-terminal. A plain command: any agent's shell could run it. |
| O8 | A new task's item before acceptance | Decided, this design | No owner, from step 8; the transfer records the sender | The sender owns it, as today: a second item in the sender's tab |
| O9 | What `create_item` asks | Decided, this design | A required `item` of `"this-tab"` or `"separate"`, from every tab. `"this-tab"` is how `create_item` binds, as Tommy decided. | Binding a tab that owns nothing without asking: a coordinating tab, or one that files a gap it noticed, would own that item and couldn't hand it off. Asking whether it's "part of" the item (#260): an item with its own reference is separate by the invariant. |
| O10 | Confining a Claude subagent's writes | Decided, Tommy, 4 Dec 2026; [core step 6](../core.md#66-step-6-claude-driver-headless) confirms the mechanism | TJ's Claude subagents start in `acceptEdits`, with an allow rule for `Bash` and Claude's sandbox confining their writes to a Codex subagent's roots, so only a write outside reaches `can_use_tool` and waits for a person. This departs from the core's [permission prompts](../core.md#38-permission-prompts-in-subagents) rule that a subagent starts in its parent's permission mode, and the core design records it. | Denying in `can_use_tool` under the parent's bypass mode: `Edit` and `Write` never reach it. Another mode with no allow rules: every command would reach TJ, which never answers "allow". |
| O11 | Codex's native subagents between steps 3 and 5 | Decided, Tommy, 4 Dec 2026 | Kept on until step 5, following O4. `--disable multi_agent` and the "No stray spawning" case move from core step 3 to step 5, and the core design records it. | Turning them off at step 3, as the core design said: Codex tabs have no subagents for two steps |
| O12 | How TJ keeps tab messages short and rare | Decided, this design | One line of at most 200 characters, shown in both tabs' `tj status` | A count limit per tab: any number is arbitrary and would block a "merged" message when it matters. No limit: tabs would hold a conversation, which is one tab's work split in two. |
| O13 | Tab messages on Claude's screen before step 9 | Decided, Tommy, 4 Dec 2026 | Delivered through the `tj watch` monitor. A tab message's text is an agent's, even as one line prefixed with its sender, so this widens the vision's exception and core D4, which allowed that monitor for notices only. Both record it. | Waiting for step 9's view: Claude tabs couldn't hear "I'm done with this PR" for six steps |
| O14 | The two `agent:lanes` sentences TJ doesn't enforce yet ([the text that goes](#28-the-text-that-goes)) | Decided, Tommy, 4 Dec 2026 | Each stays until the step that enforces it, so an agent is never left with neither the text nor a refusal | Removing them now, as O5 reads: until core step 7 nothing would tell an agent where separate work goes |
| O15 | TJ's approval settings for the threads it starts | Decided, Tommy, 4 Dec 2026 | The person's own approval policy and reviewer, as on Tommy's Claude tab, and the core's [permission prompts](../core.md#38-permission-prompts-in-subagents) stand. TJ still sets the sandbox ([O3](#3-decisions)), so under his `never` a write outside the roots fails rather than asking. What is given up: with settings like his, an attempt at separate work fails silently rather than reaching him, and a configured `auto_review` would let a model approve a prompt. | `on-request` with `approvalsReviewer: "user"` on every thread TJ starts, overriding his settings: about 12 prompts an hour in his own sessions (below) |
| O17 | How an untracked item takes an existing issue's reference | Decided, this design | By the wait, or the merge of the one pull request that closes it, when the evidence rows allow it. A tab that owns ITEM can wait only for ITEM (requirement 1), so its wait is ITEM's. What is given up: the reference is taken implicitly, and in a worktree two items share TJ can't tell whose the issue is. That is bounded to one issue per untracked item, and [what could go wrong](#4-what-could-go-wrong) records it until #179, when the branch is required instead. | Evidence only, a pull request built in ITEM's own unshared worktree: until #179 every handoff recipient shares its sender's worktree, so none could link an existing issue. An argument of its own on the wait, like `create_item`'s `"this-tab"`: from a tab that owns ITEM it says nothing the tab's state doesn't. Asking Tommy: TJ can't tell a person's confirmation from an agent's (O7). |
| O18 | Whether a tab whose item has closed may bind another | Decided, Tommy, 4 Dec 2026 | No. A tab binds once in its life, so new work after a merge goes to a tab of its own, as Tommy's test for separate work says. The one-item check counts the session's closed item too, and requirement 1 reads "one item in its life". What is given up: an early pull request that closes the item by mistake leaves the rest of the work to a new tab, which the refusal names. | Rebinding after closeout: the tab carries on with new work, the 2 Dec failure |

<details>
<summary>The override O15 proposed, against how Tommy runs, checked on 4 Dec 2026 before he rejected it</summary>

- **Today he is asked nothing.** His Codex `config.toml` sets `never`, `:danger-full-access` and `auto_review`.
- **Under the rejected override**, his 83 Codex sessions of 25 to 30 Nov would have asked him about 700 times. About 450 of those are estimated from the commands the sessions ran.
- **The rate.** The 31 sessions started in a repository would have asked 338 times in 28 active hours, about 12 an hour, with a median of 6 per session and a maximum of 94.
- **The causes.** Most were edits and commits in other repositories and worktrees, notes written to `~/Documents`, and `git worktree add`. The prompt rules added `tj handoff`, `tj plugins update`, and `tj codex` or `tj claude`, mostly with `--help`.

</details>

There is no O16: where an agent learns its lane without standards is [an open question in the core design](../core.md#7-open-questions), which owns lanes.

---

## 4. What could go wrong

| Risk | What is done about it |
| --- | --- |
| Two Claude tabs wake each other with tab messages until step 9 | Each message is one line an agent chose to send, and both tabs' `tj status` show it, so a pair that talks often is visible. Step 9's view holds a message for the next turn, and the plan records the gap until then. |
| The Python handoff, `tj workflow start --thread` and `tj handoff --to` give a session a second item until step 8 | The one-item rule is a check in the Rust binding, which those routes bypass until step 8 removes them ([ownership](#21-ownership)). The plan records the gap. |
| The confinement refuses legitimate work, such as a commit or a cache, or misses a route out, such as a socket, a clone, a Git hook or a compound command | Each step's cases name what must keep working and what must be refused, on Linux and Windows. What a step can't close goes in the plan with its next step before the step merges. |
| An offer an older build saved still moves an item when its recipient accepts it | Its sender can't rerun it ([nothing moves an item](#22-nothing-moves-an-item-built-in-step-1)). None was outstanding on the maintainer's machine, TJ's only installation, when step 1 was built on 3 Dec 2026. |
| Running sessions keep the old hint, which names `--successor`, until they restart | The flag is refused as unknown, and the next attempt meets the ownership refusal, which says what to do |
| A tab files a gap with `"separate"`, and nobody starts it | `tj status` lists it with the tab and time. The trigger that starts it is #105's (D6). |
| A tab does separate work without a new item, or with one filed by `gh issue create` or `tj item create` | TJ can't see it. A tracked tab's wait and merge for that work are refused once it has an issue. An untracked tab's wait or merge gives ITEM that issue's reference (O17). Only `create_item`'s `"separate"` makes it refused there. The receipts and `tj status` show it. |
| A tab that owns nothing, or an untracked one, takes another tab's unlinked work by a wait or merge. A wait needs only the pull request's head checked out in the tab's own worktree, and a merge needs nothing. | No evidence refuses it while the other tab's worktree is shared or no longer has the branch checked out. `tj status` shows each reference with its tab, and the other tab's later wait or merge is refused, naming the holder. A person clearing the reference (O7) undoes an untracked tab's taking. A tab that owned nothing bound the item instead, so nothing is cleared: the rightful tab sends it a tab message, and it finishes that work as its own item. The plan records the gap until #179 lets the branch be required. |
| A pull request that closes nothing, from a branch that no single item's worktree has checked out, can be merged by any tab | TJ has no evidence whose it is. Each item getting its own worktree ([#179](https://github.com/tjentic/tjentic/issues/179)) narrows it, and the plan records the gap. |
| An early pull request closes the item by mistake, and the rest of the work can't continue in the tab (O18) | The refusal of a second binding names a new tab. Its wait for the reopened issue binds a new item, which the closed row doesn't block ([ownership](#21-ownership)). |
| `gh api` gets past a rule on `gh` commands | The same gap as merging, which the plan already records |
| Reference matching misses a prose mention such as "issue 150" | Unchanged from #173, recorded in the plan |

---

## 5. The tests

Step 1's cases are built. Each later case is in the core design's section for the step that builds it, and maps to these done-when lines:

| Done-when | Cases |
| --- | --- |
| 1 | Built: a session's handoff of its own item is refused, naming no route that moves it, and no transfer is written; a shell's handoff of a session's item is refused, naming how to resume the owning session (Python unit, `test_ownership.py`) |
| 2 | Built: `tj handoff ITEM --successor` exits with `unrecognized arguments: --successor` and writes nothing (`test_cli.py`); an older build's saved offer of an item its sender owns isn't rerun (Python unit). Step 8: an accepted offer never moves an owned item. |
| 3 | Step 3 for Codex, step 6 for headless Claude and its subagents, step 9 for Claude's screen: the item after compaction |
| 4 | Step 3: the main thread's writes |
| 5 | Step 5 for Codex, steps 6 and 7 for Claude: a subagent stays in its item's worktree |
| 6 | Step 5 for Codex, steps 6 and 7 for Claude: a subagent creates no separate work, and its withheld commands are refused inside compound commands. Step 8: the handoff tool is withheld. |
| 7 | Step 3 for Codex, step 7 for Claude, where the #260 incident happened, step 8 for every tab: separate items |
| 8 | Step 3: an untracked item takes its reference once |
| 9 | Step 3 for Codex, step 7 for Claude: the evidence gates, and the refusal's route works |
| 10 | Step 8: identity isn't read from the environment |
| 11 | Steps 3 and 5 to 9, each step that builds ownership: any repository, no text, on Linux and Windows |
| 12 | Steps 5 and 7: "part of ITEM". Step 8: a handoff names its item. |
| 13 | Step 3 for Codex and for Claude's receiving, step 7 for Claude's sending, step 8 for a tab `tj recover` reopens: tab messages |
| 14 | Step 3 for Codex, step 7 for Claude, step 8 for every tab: one item in a tab's life |

---

## 6. Running it

Nothing to set up. Each step ships in TJ's own build, and a running session gets it at its next launch.

Until step 8, every schema change replaces the database after copying it beside itself, as [remove-agent-store's D1](../remove-agent-store/design.md#3-decisions) decides ([when the session database is replaced](../../docs/sessions/README.md#when-the-session-database-is-replaced)). Step 3's ships with that step's first schema change, not alone. It starts ownership empty: live waits and sessions stay in the copy, each live session binds again at its next binding call, and an item that closed before it isn't counted against its session. Each schema change after it and before step 8 empties ownership the same way, and the plan records that gap. Step 8's carries the ownership records forward, the one exception to D1, which [the core design's store](../core.md#25-store) records, and its case says what survives. Rollback for either is reverting the step's pull request and restoring the `.vN.bak` copy, because an older build refuses the newer database.

---

## 7. Delivery

| Step | Builds | State |
| --- | --- | --- |
| 1 | The Python `tj`: `--successor` removed, a rerun limited to a new task's offer, and the refusals and hints rewritten. Also the vision row, and `AGENTS.md`, `docs/workflows/README.md`, the plan and the native recovery check updated. | Built, [#269](https://github.com/tjentic/tjentic/pull/269) |
| 1, agent-standards | `agent:lanes` loses the successor and "item stays" sentences | Built, [agent-standards#34](https://github.com/tjentic/agent-standards/pull/34) |
| [Core 3](../core.md#63-step-3-codex-driver-and-relay) | Codex: the one-item check, `create_item`'s `item`, separate items, the wait and merge gates, the item in developer instructions, the main thread's sandbox and `message_tab`. Claude: the check on pull-request waits, and receiving tab messages. `docs/sessions/README.md` says that a session's links to items aren't ownership, and that a session owns at most one item in its life. | Waits for core step 3 |
| [Core 5](../core.md#65-step-5-delegation-on-codex-and-tj-open) | Codex `delegate`'s confinement, withheld tools and commands, and "part of ITEM"; native subagents off | Waits for that step and #105's design |
| [Core 6](../core.md#66-step-6-claude-driver-headless) | Claude headless: the item in `appendSystemPrompt`, O10's write confinement and the withheld commands | Waits for core step 6 |
| [Core 7](../core.md#67-step-7-claudes-own-screen-claude-delegation-and-the-acp-subagent-view) | Claude's screen and Claude delegation: `create_item`'s `item`, the merge gate, the item at launch, subagent confinement and sending tab messages | Waits for core step 7 |
| [Core 8](../core.md#68-step-8-cutover-to-one-tj) | Handoff in Rust, so every tab gets every gate: the one-item check for every caller, O8 with its failed acceptance, the handoff naming its item and offering any unowned row, the caller found by process, `--from` removed and the hint replaced by the tool's schema; release once O7's answer is built | Waits for core step 8 |
| [Core 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation) | Claude's main conversation: the item after compaction, and write confinement | Waits for core step 9 |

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

The answers are in the core design's [checklist](../core.md#26-design-checklist-for-steps-2-and-3), under "Item ownership", beside step 3's, and each step's building agent completes them before it writes code.

---

## 9. Open questions

None.

---

## 10. Status and change log

Accepted 4 Dec 2026.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 3 Dec 2026 | Proposed, with Tommy's decisions O1 to O5. #260's two proposals are folded in: its successor before compaction is rejected by O1, and its question at item creation becomes O9. |
| 3 Dec 2026 | Messages between tabs ([messages between tabs](#26-messages-between-tabs), O12), from Tommy's requirement relayed by the coordinating tab |
| 3 Dec 2026 | The one-item rule is a check in the Rust binding until step 8, not an index, since the Python handoff shares the store. The gates apply to tabs the Rust core starts. |
| 3 Dec 2026 | A Codex main thread's confinement states guarantees, and core step 3's design settles the relay's mechanism. TJ's threads pass `approvalsReviewer: "user"` (O15). Commands that write TJ's state or can self-update ask Tommy. |
| 3 Dec 2026 | A subagent's blocked write fails or waits for a person, as the core's permission prompts say |
| 3 Dec 2026 | Pull-request waits and merges are gated by refusals on evidence, applied to every tab, so a step's pull request that closes nothing still merges. A tab's wait is its item's, and an untracked item takes an issue's reference from its wait or merge (O17). |
| 3 Dec 2026 | An acceptance fails once its item is bound elsewhere, from step 8, and release clears a reference an untracked item took |
| 3 Dec 2026 | Where an agent learns its lane without standards moved to the plan's lane gap, for core §3.5 |
| 3 Dec 2026 | Whether a tab may bind again after its item closes is O18 |
| 4 Dec 2026 | Tommy accepted O7, O10, O11, O13, O14 and O18. A tab binds once in its life. |
| 4 Dec 2026 | Cut to the rules, at Tommy's request. Each later step's mechanism, evidence and cases moved to that step's section of the core design, and the Rust checklist answers to its checklist. TJ's L4 review at `0c64d59` found six blocking defects, which became cases there or plan gaps: a refusal's route that works, a declined offer of a separate item, ownership through step 8's schema change, the full list of withheld commands, compound commands at step 5, and Git hooks and config in the sandbox. |
| 4 Dec 2026 | The binding's check, which counts closed items, holds for every caller from step 8, and step 8 adds no unique index, which would reject a session the Python routes left with two live items. Until step 8, a refusal for an item row the Python handoff can't offer names a step for Tommy: a tab in that row's worktree, whose wait binds it. |
| 4 Dec 2026 | From TJ's last review: a session whose binding moved to a new thread still counts it; other tabs' gates read only live items, so a reopened issue gets a new item; commands through TJ's `process` tool get the caller's sandbox and withheld commands; and a Claude subagent gets no `Bash` allow rule where Claude's sandbox isn't running. |
| 4 Dec 2026 | Release is only for an item whose session can't be resumed, and the released session still counts it. A wrong reference is cleared by a person instead, and the session keeps its item. |
| 4 Dec 2026 | Done-when 5 follows O15: a subagent's write outside its worktree changes nothing unless the person's own approval settings let it through. Every schema change after step 3 carries ownership forward. |
| 4 Dec 2026 | Tommy rejected O15's override: TJ's threads keep the person's own approval settings, and the main thread's sandbox makes a write outside its roots fail under his `never`. He accepted the requirements and design. |
| 5 Dec 2026 | From TJ's review at ddede37: a tab's binding moves only to a thread that has never bound another item, and its separate filings move either way. Schema changes before step 8 empty ownership, as remove-agent-store's D1 decides, and only step 8's carries it forward. Requirements 4 and 5 follow the person's approval settings, as done-when 5 does. The O15 figures describe the rejected override, step 1's refusal is quoted as built, and the done-when map names only steps with each case. |
| 5 Dec 2026 | From TJ's review at 3a7f6c6: a filing of the item a tab's new main thread owns is dropped. The gates say what a tab whose item has closed may do, and who is calling names each client's session markers. Step 3's docs keep sessions' links to several items, lane guidance without standards is an open question in the core design, the L13 links are pinned to a commit, and links name their subject. |
| 5 Dec 2026 | From TJ's review at f61638a: a tab's new main thread gets its separate filings and the old thread keeps them, so neither can take one back. An offer-created item whose every offer was cancelled is unowned, as in the Python `tj`, and a session whose binding moved or was released is refused as a closed one is. The requirements return to Proposed for the lines changed after acceptance. |
| 5 Dec 2026 | From TJ's review at c333afd and an independent review: a session is spent when it has bound an item and owns none now, so a `/resume` back ends it. No thread both owns an item and holds a filing of it. A binding of a cancelled offer's item records an accepted transfer, so the Python `tj` counts it too. `tj workflow run` binds a new thread, not the caller. A recipient's launch item and a reopened issue's handoff wait for step 8, and a Claude tab's waits keep its launch session. |
| 5 Dec 2026 | From TJ's review at fca6fb5: a filing's refusal applies only while no tab owns the item and no offer holds it, so its route always works. On Claude's screen until step 9 a tab message can start a turn, through the monitor O13 chose, and §4 records the risk. The offered-item rules and the filing rules are lists, and the rejected override's figures fold away. |
</details>

Code read: `main` at `92fefe7` and step 1 at `7be96b4`, 3 Dec 2026. Not verified when written: none of the native cases for core steps 3 to 9 has run. What each step's section marks ✔ was checked by this design's reviewers, on Codex 0.172.0 for Codex, and each step's section lists what is unverified.
