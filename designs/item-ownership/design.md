# An item's work stays in the tab that owns it

| Fact | Value |
| --- | --- |
| Status | Proposed, 3 Dec 2026. Decisions O1, O4 and O5 are Tommy's, made on 3 Dec 2026 and relayed by the coordinating tab; the rest are proposed. Step 1 is built at Tommy's request ahead of acceptance. |
| Level | Full ([requirements](requirements.md#7-blast-radius-and-level)) |
| Requirements | [The requirements](requirements.md). This page links them and doesn't repeat them. |
| Item | [#265](https://github.com/tjentic/tjentic/issues/265) |
| Scope | Ownership in the store; the handoff, `create_item`, `watch_pull_request` and `merge` gates; the delegate tools and how each driver confines a subagent; how each driver keeps a tab's item through compaction; the text TJ injects; and the rule text that goes from instruction files and `agent:lanes` |
| Builds on | The [core design](../core.md), accepted 30 Nov 2026: [lanes and delegation](../core.md#35-lanes-and-delegation), [TJ's tools](../core.md#37-tjs-tools-and-errors) and [permission prompts](../core.md#38-permission-prompts-in-subagents) |
| Code read | `main` at `7b7f69d`, 3 Dec 2026, and agent-standards `main` at `fbcfade` |

### In 30 seconds

- **Nothing moves an item between tabs.** `--successor` is gone. A session can't hand off its own item and a shell can't take it. A closed tab is resumed with `tj recover --resume`, and only Tommy releases an item whose tab can't be.
- **A full context is compacted where it is.** Both clients compact automatically, and TJ leaves that on. TJ puts the tab's item in the text each client rebuilds after compaction. It reads no context use.
- **A tab owns one item, bound once.** The first of an accepted handoff, a `tj workflow run`, a `create_item` or a pull-request wait gives an unowned tab its item. After that, a `create_item` files separate work, and TJ refuses this tab's pull-request wait or merge for anything but its own item.
- **A subagent is confined to its tab's item.** It runs in the item's worktree, its client refuses writes outside it, and it gets none of the tools that create separate work.
- **The rule leaves the text.** Each sentence in an instruction file, `agent:lanes` or TJ's hints goes in the step that makes TJ enforce it, and the refusal carries the guidance from then on.

---

## 1. The boundary

| Inside | Outside |
| --- | --- |
| Which tab owns which item, and the gates that read it: handoff, `tj workflow run`, `create_item`, `watch_pull_request`, `merge`, `delegate` | When to delegate: [#105](https://github.com/tjentic/tjentic/issues/105), decision D6 |
| What a subagent may write and call | Which lane a subagent runs on: [lanes and delegation](../core.md#35-lanes-and-delegation), decision D2 |
| What a tab's main thread may write, on Codex | Claude's own screen, until [step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation) replaces it |
| Keeping a tab's item through compaction | The clients' compaction itself |
| The text TJ injects and the rule text in instruction files and `agent:lanes` | Who merges: the [review gate](../review-gate/design.md) and core step 3's merge tool |

It talks to the store's `items`, `transfers` and `pr_waits` tables, each client's launch options and control protocol, and the tracker through `create_item`.

## 2. The plan

### 2.1 Ownership

An item's owner is one session: `items.thread`. A live item is one whose `phase` isn't `closed`.

- **One live item per session.** The store holds the rule: a partial unique index on `items(thread)` for live items with an owner. A second binding fails in the store, whichever command tried it, so no caller can forget the check.
- **Bound once, at the first of:** an accepted handoff; a `tj workflow run`; a `create_item` from a tab that owns nothing; a `watch_pull_request` from a tab that owns nothing. A tab that has done none of these owns nothing, and its delegations belong to its worktree alone.
- **A new task's item has no owner until a recipient accepts it.** Today the sender owns it in between (`handoff.py`, `bind_worktree(..., thread=caller)`), which would give the sender a second item. The transfer records the sender, so nothing is lost.
- **An untracked item can take its tracker reference once.** A handoff's task has a prose name. When its tab files the tracker item for that same work, `create_item` with `item: "this-tab"` renames the tab's item to the new reference, so the tab still owns one item. Why: without this, a tab that files its own item, as this design's tab filed #265, would make its own work separate.
- **Ownership ends only at closeout or release.** A merged pull request's closeout closes the item, as today. `tj item release ITEM` sets the owner to none, after the person types the item's name at an interactive terminal ([O7](#3-decisions)).

### 2.2 Nothing moves an item (built in step 1)

- `tj handoff` has no `--successor`. A session's handoff that names an item it owns is refused, except a rerun of its own unanswered offer of a new task after a failed launch. A shell's handoff of an item a session owns is refused, and the refusal gives `tj recover --resume SESSION_ID`.
- The refusals carry the guidance, at the moment it applies: "This session already owns ITEM, so its work stays in this tab: a part that needs a fresh context goes to a subagent, and a full context is compacted here. TJ never moves an item to another tab."
- `--retry` and `--cancel` of a saved transfer are unchanged.

### 2.3 Compaction in place

Both clients compact a full context by themselves: Claude at about 92% of its window (seven automatic compactions in tjentic sessions, 28 Nov to 2 Dec, fired between 366,085 and 373,814 tokens of a 400,000 window), Codex at its `model_auto_compact_token_limit`. TJ leaves that on and never passes `DISABLE_AUTO_COMPACT` or `DISABLE_COMPACT`.

What TJ adds is that the tab's item survives the compaction:

| Client | Where the item goes | Why it survives |
| --- | --- | --- |
| Codex | The thread's `developerInstructions`, with the conventions: one line, "This tab owns ITEM in WORKTREE." When ownership binds mid-thread, the driver resumes the thread with the new text between turns, as it does for a pin move. | Codex rebuilds developer instructions after every compaction ✔ ([standards in a thread](../core.md#32-codex-driver)) |
| Claude, headless | `appendSystemPrompt`. Ownership bound mid-session reaches it at the next resume in a new process. | A compaction keeps the system prompt ✔ |
| Claude's own screen | `--append-system-prompt`, only when the tab owns its item at launch | Ownership bound after launch can't reach the screen until step 9. The compaction summary usually keeps it; the plan records the gap. |

TJ reads no context use. Reading Claude's transcripts or Codex's `token_count` events would only matter for handing off before compaction, which Tommy ruled out ([O1](#3-decisions)).

### 2.4 A tab's gates

| Call from a tab | When it owns nothing | When it owns ITEM |
| --- | --- | --- |
| `create_item` | Files the item and binds it as the tab's | `item` is required. `"this-tab"`, only while ITEM has no tracker reference, gives ITEM that reference. `"separate"` files a new item that the tab doesn't own. The result says how to hand it off. |
| `watch_pull_request` | Binds the issue's item | Refused unless the issue is ITEM's |
| `merge` (core step 3) | Merges as designed | Refused unless the pull request is ITEM's, naming the handoff |
| `delegate` (steps 5 and 7) | Starts the subagent in the tab's worktree | Starts it in ITEM's worktree. Refused when the task names another live item or a repository other than ITEM's, naming the handoff. |
| `tj handoff` | As today | As 2.2 |

`tj status` lists each item filed as `"separate"` that no tab owns, with the tab that filed it and when. That makes "five items in 24 hours, none handed off" visible on one screen without TJ guessing which ones Tommy wants started.

On Codex, from step 3, the main thread runs with `sandbox: workspaceWrite`, with writable roots of the repository's worktrees and the system temporary folders and network access on. A write to another repository is refused there, which is the separate-work test TJ can observe. Claude's own screen gets no such confinement until step 9 ([O3](#3-decisions)).

### 2.5 Subagents

A TJ subagent is started by `delegate` (core steps 5 and 7). Native spawning is already off in both clients from those steps ✔ ([lanes and delegation](../core.md#35-lanes-and-delegation)). On top of the lane, TJ confines it:

| | Codex | Claude, headless |
| --- | --- | --- |
| Where it runs | `thread/start` with `cwd` at ITEM's worktree | `claude -p` started in ITEM's worktree |
| Writes | `sandbox: workspaceWrite`, writable root the worktree and the system temporary folders, network on | `Edit`, `Write` and `NotebookEdit` outside the worktree answered `deny` in `can_use_tool`. Whether Claude's sandbox also confines `Bash` writes is checked in step 6, or the plan records the gap. |
| TJ's tools | All but `delegate` and its companions, `create_item`, `watch_pull_request` and `merge` | The same |
| Commands | The plan records that Codex has no rule matching a command's arguments ✔ | `--disallowedTools` for `Bash(gh issue create*)`, `Bash(gh pr create*)`, `Bash(tj handoff*)`, `Bash(claude *)` and `Bash(codex *)` |

Every delegate result, `list_agents` row, `tj status` row and `tj open` title reads "part of ITEM", beside the lane ([lanes and delegation](../core.md#35-lanes-and-delegation)).

Until steps 5 and 7, native subagents stay on, with no confinement ([O4](#3-decisions)). The rule text about subagents stays until those steps too, and goes in the step that replaces it.

### 2.6 Who is calling

Today TJ treats a caller as a shell when the client's session variable is missing, so `env -u CLAUDECODE tj handoff` passes as a shell. From core step 3 a tool call names its thread, because the driver receives it. From step 8 the `tj` command finds its caller by its process ancestors, which a child can't unset; on Linux that relies on TJ being the session process's parent, and on Windows on a job object. Until then the plan keeps the gap.

### 2.7 The text that goes

| Text | Where | Goes in |
| --- | --- | --- |
| The successor and "when the user asks" sentences of the injected hints | `sessions/claude.py`, `sessions/codex.py` | Step 1 |
| The assignment's "stays in this session, with subagents … Hand off only separate work, when requested" | `workflows/handoff.py` | Step 1 |
| The successor refusal and the "stop working" notice | `workflows/ownership.py`, `workflows/handoff.py` | Step 1 |
| The principle "Each item has one owning session…", replaced by the vision's row | `AGENTS.md` | Step 1 |
| "An item stays in the session that owns it… Hand it on only when that context is spent, as its successor…" | `agent:lanes` | Step 1, agent-standards |
| "A different item or goal goes to a separate session" | `agent:lanes` | Core step 3, with the one-item gates |
| "Delegate related work that needs a fresh context to a subagent…" | `agent:lanes` | With #105's design (D6) |
| "Keep subagent work in the current conversation…" and the successor clause | Tommy's own `~/AGENTS.md` | Tommy edits it; TJ doesn't touch a person's own files |
| The rest of the handoff hint: the command's syntax | `sessions/*.py` | Step 8, when handoff becomes a TJ tool with its own schema |

A tool's own description, such as `delegate`'s "part of the item this tab owns", stays. It describes TJ's interface, and the tool's refusal backs it up.

## 3. Decisions

| # | Decision | Status | Chosen | Rejected, and why |
| --- | --- | --- | --- | --- |
| O1 | A tab whose context is spent | Decided, Tommy, 3 Dec 2026 | Compacted in place; `--successor` goes | A successor before automatic compaction (#260): it moves the item, the one thing the invariant forbids, and needs TJ to read each client's usage records |
| O2 | When a tab gets its item | Proposed | Bound once, at the first binding call (2.1) | Every tab owns an item from launch: a tab started for a quick question would need a name for its work before it had any |
| O3 | Confining a tab's main thread | Proposed | Codex from step 3, network on; Claude's screen recorded as a gap until step 9 | Confining Claude's screen now needs a permission mode other than bypass, which Tommy uses |
| O4 | Native subagents before TJ's `delegate` ships | Decided, Tommy, 3 Dec 2026 | Kept, with the gap recorded | Disabling them now: no subagents at all on Claude until step 7 |
| O5 | Where the invariant is written | Decided, Tommy, 3 Dec 2026 | One principle row in the vision, as his decision, and TJ's refusals | Any `AGENTS.md` or skill text: an instruction an agent has to remember |
| O6 | Reading context use | Proposed | TJ reads none | Reading it to show in `tj status`: no decision depends on it yet |
| O7 | Releasing an orphaned item | Undecided ([open question](requirements.md#9-open-questions)) | Recommended: `tj item release`, confirmed by typing the item's name at an interactive terminal | A plain command: any agent's shell could run it. A store edit by hand: a manual step |
| O8 | A new task's item before acceptance | Proposed | No owner; the transfer records the sender | The sender owns it, as today: a second item in the sender's tab |
| O9 | `create_item` from an owning tab | Proposed | A required `item` of `"this-tab"` or `"separate"` | Asking the agent to say whether it's "part of" the item (#260): an item with its own tracker reference is separate by the invariant, so the only real choices are naming the tab's own item or filing separate work |

## 4. What could go wrong

| Risk | What is done about it |
| --- | --- |
| The one-item index needs a new store schema, which replaces the database, and live waits and sessions are left in the copy | The index ships with core step 3's first schema change, not alone. The usual `.vN.bak` copy is kept. |
| Running sessions keep the old hint, which names `--successor`, until they restart | The flag's refusal is argparse's `unrecognized arguments: --successor`, and the next attempt meets the ownership refusal, which says what to do |
| An item owned by a session that can't be resumed is stuck | `tj item release`, Tommy only (O7); until it ships, the plan records it beside #179 |
| A tab files a gap it noticed, with `"separate"`, and nobody starts it | `tj status` lists it with the tab and the time. The trigger that starts it is #105's (D6). |
| A tab does separate work in its own worktree without a new item | TJ can't see it. Its pull-request wait and merge are refused once the work gets an item of its own; until then the receipts show it. |
| The Codex sandbox refuses a legitimate write: a client's own state, a cache or a tool's lock file | The writable roots include the system temporary folders. Native cases in step 3 run a build and the tests in the sandbox, and any folder they need is added by name. |
| `gh api` gets past a rule on `gh` commands | The same gap as merging; the plan already records it |
| Reference matching misses a prose mention such as "issue 150" | Unchanged from #173, recorded in the plan |

## 5. The tests

| Case | Done-when line | Step | Tier |
| --- | --- | --- | --- |
| A session's handoff of its own item is refused, the refusal names no route that moves it, and no transfer is written | 1 | 1 (built) | Python unit, `test_ownership.py` |
| `tj handoff ITEM --successor` exits with `unrecognized arguments: --successor` and writes nothing | 2 | 1 (built) | Python, `test_cli.py` |
| A shell's handoff of a session's item is refused, naming `tj recover --resume` | 2 | 1 (built) | Python unit |
| After `/compact`, `thread/compact/start` and a forced automatic compaction, the first request carries the conventions and "This tab owns ITEM" once | 3 | 3, 6 | Native |
| A tab owning a tjentic item delegates an agent-standards change: refused, naming the handoff, and no thread or process starts | 4 | 5, 7 | Native |
| A subagent asked to edit a file in another worktree and in another repository is refused by its client, and both files are unchanged | 5 | 5, 6 | Native |
| A subagent's tool list has no `create_item`, `watch_pull_request`, `merge` or delegate tools; on Claude, its `gh issue create` and `tj handoff` are refused | 6 | 5, 6 | Native |
| `create_item` with `"separate"` files the item unowned; this tab's `watch_pull_request` for it is refused; `tj status` lists it | 7 | 3 | Integration, then native |
| `create_item` with `"this-tab"` from a tab with an untracked item renames it; a second `"this-tab"` is refused | 8 | 3 | Integration |
| A second live binding for one session fails in the store, whichever command tries it | 1 | 3 | Integration, real SQLite |
| `watch_pull_request` or `merge` for another item's pull request is refused | 9 | 3, 6 | Integration against a fake `gh` |
| `env -u CLAUDECODE tj handoff <own item>` is refused | 10 | 8 | Integration, real processes |
| In a disposable repository with no instruction files or plugins, the native cases above pass, and the first request carries no delegation policy | 11 | each | Native |
| Each subagent's receipt, `list_agents` row, `tj status` row and `tj open` title reads "part of ITEM" | 12 | 5, 7 | Native |
| The 3 Dec case (#260): five `"separate"` items filed in one tab show in `tj status` with their tab and time | 7 | 3 | Native |

## 6. Running it

Nothing to set up. Each step ships in TJ's own build, and a running session gets it at its next launch. Step 1 needs only the updated `tj`. The schema change in step 3 replaces the database once, after copying it beside itself, as every schema change does ([when the session database is replaced](../../docs/sessions/README.md#when-the-session-database-is-replaced)). Rollback is reverting the step's pull request. A database already rebuilt stays rebuilt, and the copy holds the old one.

## 7. Delivery

| Step | Builds | State |
| --- | --- | --- |
| 1 | The Python `tj`: `--successor` removed, the refusals and hints rewritten, the vision row, `AGENTS.md` and the plan updated | Built, in review |
| 1, agent-standards | `agent:lanes` loses the successor and "item stays" sentences | In review |
| Core 3 | The one-item index; `create_item`'s `item`; the `watch_pull_request` and `merge` gates; the item in Codex's developer instructions; the main thread's sandbox; `tj status`' list of unstarted separate items | Waits for core step 3 |
| Core 5 and 7 | `delegate`'s confinement, withheld tools and "part of ITEM", for Codex and then Claude | Waits for those steps and #105's design |
| Core 6 | Claude headless: the item in `appendSystemPrompt`, `can_use_tool` write confinement, the `Bash` sandbox check | Waits for core step 6 |
| Core 8 | Handoff in Rust: a new task's item unowned until acceptance (O8), the caller found by process, `tj item release` (O7), the hint replaced by the tool's schema | Waits for core step 8 |
| Core 9 | Claude's main conversation: the item after compaction and write confinement | Waits for core step 9 |

The acceptance cases for steps 3 to 9 wait in the [plan](../../plans/migration/PLAN.md#one-item-per-tab) until each step's design takes them.

## 8. Checklist answers

### Python, step 1

| Item | Answer |
| --- | --- |
| Distribution, modules, public API | Unchanged: `tjentic`'s `cli`, `workflows.handoff`, `workflows.ownership`, `workflows.runner` and `sessions.claude`/`codex`. No new module or export. |
| Entry point and I/O | Unchanged; argparse drops one option |
| Dependency direction | Unchanged |
| Records, enums, dispatch, behaviour owner | Unchanged: `refuse_owned_work` loses a branch, and the `_OWNED` query loses a clause only a successor offer could reach |
| Adapters, protocols | Not applicable |
| Exceptions, absence, reporting | `TjenticError`, as today; new texts only |
| Packages | None needed |
| Tests | `test_ownership.py`, `test_cli.py` and `test_handoff.py`, as in [the tests](#5-the-tests); the successor-only scenarios are removed with the flag |
| Toolchain | Unchanged |

### Rust, core steps 3 to 9

Each step's building agent writes the detailed answers into the core design's [checklist section](../core.md#26-design-checklist-for-steps-2-and-3) before it writes code, as steps 2c and 2d did. What this design decides:

| Item | Answer |
| --- | --- |
| Crates | One package, `tj`, unchanged |
| Modules | Ownership rules go in `domain::item`, beside item creation, as an `ownership` submodule: what a session owns and what a call may do with it. The store adapter stays in `sqlite`. The drivers apply confinement in their own adapters, `codex` and `claude`. |
| Visibility | `domain::item::ownership` exports the decision type and its error; the store's index and queries stay `pub(crate)` in `sqlite` |
| Wiring | The session command builds the store and passes it to the driver; nothing reads ownership from the environment |
| Names | `Ownership`, a tab's live item or none; `Relation`, `create_item`'s `this-tab` or `separate`; `Confinement`, a subagent's worktree, writable roots and withheld tools |
| Values | `Relation` is a closed enum; the worktree is the existing `Worktree`, whose invariants the store already checks |
| Entities | The item, with its existing stored ID; ownership is its `thread` field |
| Aggregates | The item is the root; its transfers and waits are held by ID, as today |
| State | An item's owner goes from none to a session once, by a binding call, and back to none only by closeout or release; each transition is a method returning a result |
| Behaviour | `Ownership::admits(call)` decides each gate in 2.4; no free functions |
| Events | Binding and release are recorded in the store; `tj status` reads them. No other module reacts. |
| Ports | The existing store port gains "bind owner" and "release"; no port exists only for a mock |
| Wire and row types | `create_item`'s `item` argument converts to `Relation` at the tool edge; rows stay in `sqlite` |
| Storage | Diesel and SQLite, as selected; the binding runs in one transaction with the index as the final check; a unique violation maps to "already owns", not to a storage error; the schema change is a new baseline version |
| Error enums | One per gate: `BindError` gains `AlreadyOwns`; `DelegateError` gains `OtherItem` and `OtherRepository`; `ReleaseError` for release. Each names the item and the route to take. |
| Panics | None: every refusal is a result |
| Crates compared | No general-purpose need: the sandbox and permission options are the clients' own, and the store is the existing Diesel adapter |
| Tests | As [the tests](#5-the-tests): store cases against real SQLite in `tests/it`, gates as unit tests beside `ownership`, the rest native |
| Toolchain | Unchanged; no `unsafe` |

## 9. Open questions

The requirements' [open questions](requirements.md#9-open-questions), O7 and Claude's screen, are the only ones.

## 10. Status and change log

| Date | Change |
| --- | --- |
| 3 Dec 2026 | Proposed, with Tommy's decisions O1, O4 and O5. #260's two proposals are folded in: its successor before compaction is rejected by O1, and its question at item creation becomes O9. |

Not verified when written: Claude's `--autocompact` flag on the screen and whether Claude's sandbox confines `Bash` writes; a Codex main thread doing a full build under `workspaceWrite`. The code was read at `main` `7b7f69d` on 3 Dec 2026. The compaction thresholds come from tjentic's Claude transcripts, 28 Nov to 2 Dec 2026, read by the session that owned #260.
