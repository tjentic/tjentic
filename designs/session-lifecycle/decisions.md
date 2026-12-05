# Session lifecycle: the options behind each decision

| Fact | Value |
| --- | --- |
| Part of | The [session lifecycle design](design.md), whose [decisions table](design.md#4-decisions) records each outcome and who decided it |

### In 30 seconds

- **Finished from facts ([L1](#1-l1-how-does-tj-learn-a-sessions-work-is-finished)):** a session's work finishes from TJ's commands, GitHub and the tracker, and a pull request is its own when TJ's tools recorded it or three facts agree.
- **Tab and work apart ([L2](#2-l2-what-does-a-tab-record-and-what-does-tj-recover-reopen)):** a tab counts as closed only on positive evidence; `tj recover` reopens unfinished work, and `--open` tabs that stopped while open.
- **Ending between turns ([L5](#5-l5-how-does-a-finished-session-end)):** a finished session ends after a minute of quiet, never while its tab is in front, and a turn you type holds it. In tmux the active pane of an attached session is in front; where TJ can't tell, it isn't ended while its client runs, only when the tab closes or you run `tj finish`.
- **One session, listing and search ([L13](#13-l13-tj-recovers-forms-for-one-session-listing-and-search)):** `tj recover <session id>` reopens one session from any folder; `--list` and `--search` open nothing; the other forms cover the sessions under the current folder.
- **`tj finish` here ([L15](#15-l15-tj-finish-with-no-argument)):** with no argument it finishes the session it runs in, every form makes the checks, and only `--abandon`, outside every TJ session, gives work up.

Each section below is one decision: the options, which was chosen and why, and what was given up. Each outcome and its status live in the main page's [decisions table](design.md#4-decisions).

---

## 1. L1: How does TJ learn a session's work is finished?

**Recommended:** the outcomes, links and rules in [how TJ learns the work is finished](tabs-and-work.md#2-how-tj-learns-the-work-is-finished). Each outcome is a fact that TJ's commands, GitHub or the tracker record.

Two judgements are left, as [§2](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) says: which pull requests are a session's, recorded by TJ's tools where they exist and otherwise made only when three independent facts agree; and, from step 3c, whether an unfinished session no fact can finish is done, [L14](#14-l14-a-judged-finish-when-no-fact-decides)'s judged finish.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| Pull requests recorded by TJ's tools, else corroborated by three facts; nothing left for an automatic outcome, and nothing blocking for a declaration, whoever declares, through the `finish` tool or `tj finish` ([L15](#15-l15-tj-finish-with-no-argument)) | Yes | |
| Claims and a pull request number baseline: the first proposal | | A claim says who owned a worktree, not who did the work in it. A session placed in another's worktree became a guest that no merge could finish. Sessions from before step 2i needed settled claims. A pull request counted when its number was above a baseline or TJ had seen it open, so a review session finished when the pull request it reviewed merged. Ten review passes went into those edge cases. A session's own commits replace all of it with a fact Git already records. |
| Recorded pull requests only | | Deterministic, but nothing finishes by a merge until step 3b for Codex and step 7 for Claude. Worktrees would keep piling up until then: on 1 Dec 2026, 14 were merged and idle. |
| The agent's shell commands, such as `gh pr create` and `gh pr merge` | | TJ Agents parsed them and missed merges made in the browser or by auto-merge |
| The agent says it is done | | TJ Agents' failure: finished sessions skipped their close at least five times. The `finish` tool keeps this only with TJ's checks. |
| The branch in the session's folder merged | | Finishes every session started in a checkout whose branch merged long ago, every session whose local branch is behind an earlier merge, and every session placed in another's worktree |
| A merged pull request, whatever the worktree holds | | A commit made after the merge, or a second pull request, would be thrown away or orphaned |
| Only the item closing | | A design pull request says `Refs`, so its item stays open for the build. An item can span several pull requests, and many sessions have no item. |
| Age or inactivity | | Ends a session waiting on your answer; safe only with automatic commits |

Given up: as listed in [how TJ learns the work is finished](tabs-and-work.md#2-how-tj-learns-the-work-is-finished).

---

## 2. L2: What does a tab record, and what does `tj recover` reopen?

**Recommended:** the two facts recorded apart, as in [a session's tab and its work](tabs-and-work.md#1-a-sessions-tab-and-its-work), and the two forms of `tj recover` in [`tj recover`](recovery.md#1-tj-recover).

How a closed tab is told from one that stopped:

| Option | What it means |
| --- | --- |
| **Only positive evidence counts as a close (recommended)** | A tab is closed by you only when the session process saw you quit the client with its terminal still up, or saw a hangup while its terminal kept running and logind and systemd reported no logout or shutdown. Every other ending counts as stopped while open. Each fact is one the session process observes itself. |
| Ask logind alone, the first proposal | A KDE logout quits Kitty before logind prepares to shut down, so the launcher would see a plain hangup and record a close |
| Trust the client's exit status | Claude Code exits with status 0 when its terminal hangs up ✔, so every closed tab and every logout would look like a quit |
| Record only that a launch ended, as today | A crash, a shutdown and a closed tab look alike, so `--open` can't exist |
| Close sessions only through a TJ key or command, and count every other ending as stopped | Deterministic, but you close tabs with Kitty's own keys, so every one of them would come back with `--open`. The later TUI closes sessions this way as well. |

What each form reopens:

| Option | `tj recover` | `tj recover --open` |
| --- | --- | --- |
| **One form for each fact (recommended)** | Unfinished work, whatever its tab | Tabs that stopped while open, whatever their work, except finished work |
| The bare form reopens both | Unfinished work, and tabs that stopped while open | Only tabs that stopped while open. One command after a reboot brings everything back, but the bare form then reopens conversations with no work, which the outcome asked on 1 Dec 2026 didn't include. |
| The bare form reopens unfinished work only if its tab was open | Unfinished work whose tab stopped while open | As recommended. Closing a tab would hide unfinished work until someone remembers it: the hand step the outcome removes. |

Where `--open` looks:

| Option | What it means |
| --- | --- |
| **The current repository, like the bare form (recommended)** | One rule for both forms. A shutdown stops every repository's sessions, so you run it in each, and each run names the other repositories that have sessions to reopen. |
| Every repository | One command after a shutdown, but tabs that were in several windows would open in one, and sessions of other repositories would open from this one |

[L13](#13-l13-tj-recovers-forms-for-one-session-listing-and-search) replaced this choice on 4 Dec 2026: every form now covers the sessions under the current folder, so one run from `~` reopens every project's, and a run from a project's folder only that project's.

Given up: a tab closed by quitting Kitty, including by closing the last tab Kitty had open, counts as stopped while open, because the terminal went with it. `--open` reopens it, and you close it again.

A session you closed whose work is unfinished comes back at `tj recover` until you run `tj finish <session id>`, since its tab is gone, or `tj finish <session id> --abandon` from a plain terminal if work is left ([L15](#15-l15-tj-finish-with-no-argument)).

---

## 3. L3: Which worktrees does TJ remove, and how?

**Decided by this design:** the evidence, gates and steps in [removing a worktree](removal.md).

| Option | Chosen | Rejected because |
| --- | --- | --- |
| `.worktrees/`, and merged or recreated worktrees in the old sibling `<checkout>.worktrees/` folders; eleven gates; history-only commits saved as refs; Git's own check; a cut-off removal covered by the guarantees in [removal §4.1](removal.md#41-a-removal-cut-off), designed with 2j's stage | Yes | |
| Only worktrees TJ created | | None exist until step 3b, so every worktree piling up until then would stay. The gates make the location rule enough. |
| **A store removes in a repository only once Tommy has confirmed its preview there**, making it the removal owner, and there on evidence for every worktree | Yes | |
| The first store to sweep a repository claims it | | A scratch or development store could become the owner of a real clone without Tommy seeing anything |
| Only worktrees the runtime's own store recorded | | The old sibling folders' merged worktrees, which no session of the store used, would never go, against Tommy's acceptance of 2 Dec 2026 |
| Any merged worktree, anywhere | | Would remove `~/projects/tjentic/tjentic`, a linked worktree whose pull request merged, and with it the `.worktrees/` inside it |
| Keep a worktree whose history holds commits reachable nowhere else | | Every amend and rebase leaves such commits, so most worktrees would stay. A saved ref costs nothing and keeps them. |

Given up:

- **Old sibling `<checkout>.worktrees/` folders:** TJ removes a worktree there only on merged evidence, timed as [the evidence](removal.md#2-evidence-that-permits-removal) times any merged worktree, or on recreated evidence. It keeps every other one, unused ones included, until someone removes it ([open question](design.md#8-open-questions), accepted).
- **Any other folder outside `.worktrees/`:** TJ removes nothing there.
- **Saved refs** stay until someone deletes them.

---

## 4. L4: A session that never opens a pull request

An investigation, or a question answered with no code, has no merge to wait for.

| Option | What it means |
| --- | --- |
| **TJ's `finish` tool, with checks (recommended)** | The agent calls `finish` with a one-line summary. TJ refuses it, saying why, while anything [blocking](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) is left: an open pull request of the session's, its own or shared commits not yet merged, changes in a worktree under `.worktrees/` it was in, an unknown fact such as a moved worktree, or a running subagent. What is left in a checkout outside `.worktrees/`, commits on no remote and changes made while it ran there alone, is listed, not refused, because you work there too and the agent knows which are its own; an automatic outcome waits for those too. `tj finish` makes the same checks ([L15](#15-l15-tj-finish-with-no-argument)). An open pull request means the merge will finish the session. If the agent never calls it, the session stays unfinished and `tj recover` reopens it: nothing is lost. Arrives with each driver's tools: step 3b for Codex, step 7 for Claude's screen. |
| Only you, or the item closing | Every such session waits for `tj finish` or its item. Simple, but sessions pile up in `tj recover` and you do it by hand. |
| Inactivity | A session idle for some hours finishes. Rejected for the reason in L1. |

Whether the work is done is a judgement only the agent or you can make, so a tool the agent may call is not a deterministic step left to an agent. TJ checks the deterministic part. [L14](#14-l14-a-judged-finish-when-no-fact-decides) later added a judged fallback, after the agent's `finish` tool, for a session with no pull request and no item.

Given up: an agent that forgets to call `finish` leaves its session for you, or from 3c for the judge, and the checks can't tell whether the work is truly done.

---

## 5. L5: How does a finished session end?

| Option | What it means |
| --- | --- |
| **Between turns, a minute of quiet, not in front, your turn holds (recommended)** | As in [ending a finished session](tabs-and-work.md#4-ending-a-finished-session). The minute lets a message TJ sent finish. Not ending a tab in front of you keeps you from losing what you are reading or typing. A turn you type means you still want it, until you close the tab or run `tj finish`, which releases the hold and still waits for a safe point ([L15](#15-l15-tj-finish-with-no-argument), for Tommy to accept). Costs: a tab you left in the background with an unsent draft loses the draft. The minute and the Kitty check are each a little more code. |
| At the end of the turn, at once | Simplest. The tab can vanish while you read the agent's last answer, a TJ Agents failure. |
| Only when you confirm | Never surprising, but it is the hand step you asked to remove |

Given up: a finished session can stay open a minute or more after its turn, and as long as you keep it in front or a turn you typed holds it.

---

## 6. L6: A missing worktree at `tj recover`

| Option | What it means |
| --- | --- |
| **Recreate it, and say so (recommended)** | One TJ removed comes back from its journal: the same branch at the head it had, fetched from `refs/pull/<n>/head` if the commit is gone, so a finished session can be resumed and read in place; a journalled branch that no longer exists, as after a merged removal, is created again at the journalled head, and the worktree is detached only when the name now points at another commit; TJ removes it again once that session stops, if nothing in it changed. Any other comes back from its branch, local or else remote. `tj recover` says what it recreated, and that changes never committed are gone. With nothing to recreate it from, it reports the session and opens nothing. |
| Report it and skip | What the plan asks today, and what resuming one session does today. You recreate the worktree by hand, which is the hand step the outcome removes, and a finished session can't be resumed once TJ removed its worktree. |

Never: open the session somewhere else. TJ Agents did that, and the plan records it as a failure.

Given up: recreating needs TJ's own records, and a commit gone from Git needs GitHub's `refs/pull/<n>/head`; a worktree TJ has no record of is only reported.

---

## 7. L7: Remote branches

| Option | What it means |
| --- | --- |
| **GitHub deletes them (recommended)** | Turn on "Automatically delete head branches" (`delete_branch_on_merge`, off on every tjentic repository on 4 Dec 2026, turned on with Tommy's approval before 2j installs) for the tjentic repositories, as step 1 added rulesets. GitHub retargets a stacked pull request to the merged one's base when it deletes that base. Deleting a base branch by hand closes the pull requests on it, as an agent did on 29 Nov 2026. Step 3's merge tool already deletes a branch once its pull request shows merged. TJ removes only local branches. In repositories you don't own, remote branches stay. |
| TJ deletes them | `git push --delete` with `--force-with-lease` at the merged head, refused while any open pull request has the branch as its base. Works everywhere, but repeats what GitHub does better. |
| Leave them | They pile up on GitHub, harmless but untidy |

Given up: a repository without the setting keeps merged remote branches until someone deletes them, since TJ never deletes one itself.

---

## 8. L8: Tracker items

| Option | What it means |
| --- | --- |
| **The platforms' own rules (recommended)** | As in [completing the tracker item](tabs-and-work.md#5-completing-the-tracker-item). GitHub closes by its closing keywords, and TJ writes nothing. On Azure Boards TJ applies the app's default rule under `complete = "allow"`, so it never does what the app wouldn't. `tj status` shows items left open after all their sessions finished. |
| Never write | Azure items stay open unless the team installs the Azure Boards app. That is the "nobody by hand" outcome only where the app exists. |
| Mirror the whole app | Also state and category names before `AB#`. More to build for a form rarely written. |
| Close every item linked to a finished session | Closes an item whose build is still to come, like a design's, and breaks `dev:work-items` |

Given up: an item named with a state or category word, such as `Closed AB#7`, waits for the Azure Boards app or a person, and an item no merge declared stays open.

---

## 9. L9: Where it goes in the build order

| Option | What it means |
| --- | --- |
| **2i to 2l in step 2, and 3b after step 3 (recommended)** | **2i** after #330's switch: each session's tab and work, watching GitHub, `tj finish`, and the records [#318](https://github.com/tjentic/tjentic/issues/318)'s `tj status` shows, for every session, whichever launcher started it. **2j** after 2i: worktree removal, built and reviewed alone because it destroys data. **2k** after 2j: `tj recover` reopening, through each client's launcher. Changed on 4 Dec 2026, for Tommy to accept: 2k's first pull requests merge before 2j, which depends on them, because they never recreate anything: they restore a worktree Git still registers in place and report the rest. 2j then adds recreation, with [#307](https://github.com/tjentic/tjentic/issues/307) for worktrees Git has forgotten. **2l** after 2i: Azure Boards, on the core's HTTP client as it is, `ureq` per #330's [R8](../rust-only/design.md#3-decisions), through the tracker port, so it doesn't depend on step 4a's swap. Changed on 4 Dec 2026, for Tommy to accept: every part is built after #330's switch ([§6 of #330's design](../rust-only/design.md#6-delivery)), which builds 2g and 2h, so no part waits on those steps separately. **3b** after 3 and 2k: TJ ends finished Codex sessions, and the `worktree`, `pull_request` and `finish` tools. Steps 5, 7 and 9 carry their cases. Each part adds at most one domain module, as the core design asks. Since Tommy accepted the order, 2i also records how each launch ended ([L2](design.md#4-decisions)), and 3b also builds the `pull_request` tool ([L12](design.md#4-decisions)). Claude sessions are ended for you only from step 7; until then you close their tab and TJ does the rest. |
| All of it in step 3b | One step, but nothing is cleaned up until the Codex driver ships, and Claude sessions still pile up |
| After step 8 | One build for both clients, and months more of removing worktrees by hand |

The core design said worktree commands wait for the core. Cleanup and recovery are the harness's own lifecycle, not a command, so 2i to 2l are core.

Given up: Codex sessions end themselves only from step 3b and Claude's from step 7, and recreation waits for 2j.

---

## 10. L10: Sessions recorded before step 2i

**Decided by this design:**

- **Unknown.** Their work is unknown, and so is their tab.

  From [#330](https://github.com/tjentic/tjentic/issues/330)'s switch, TJ's fresh database holds no session from before it, so these are the conversations in a client's history that TJ's store doesn't hold, and any session TJ recorded before 2i's tables existed ([a session's tab and its work](tabs-and-work.md#1-a-sessions-tab-and-its-work)).

  Treating every recorded conversation as unfinished would reopen months of them.
- **Found and reopened by hand.** `tj recover --search` finds them, and `tj recover <session id>` reopens one and tracks it from then on. Neither bulk form reopens them.
- **Worktrees.** Unknown work doesn't hold a worktree, so a worktree they were in is still removed with merged evidence after the quiet hour, or unused after a quiet day, because neither needs a session.

Given up: the bulk forms never reopen sessions from before 2i, and their unknown work holds no worktree.

---

## 11. L11: Ignored files in a worktree

`git worktree remove` deletes ignored files without asking. Most are build output, but a local `.env` or notes in an ignored folder can be someone's only copy.

| Option | What it means |
| --- | --- |
| **Caches and declared patterns go; anything else keeps the worktree (recommended)** | A folder holding a `CACHEDIR.TAG` declares itself a cache that its tool can rebuild: Cargo's `target/`, uv's `.venv/`, and pytest's, mypy's and Ruff's caches here ✔. A project lists any other rebuildable output in `.tjentic/config.toml` as `[worktrees] disposable = [...]`, in `.gitignore` syntax, which Git itself matches. Anything else ignored keeps the worktree, and `tj status` names it. TJ has no built-in list: the tjentic repository declares its own, `dist/`, `build/`, `*.egg-info/` and `__pycache__/`, in its `.tjentic/config.toml` as any project does. |
| Delete them, as Git does, and list them | Nothing piles up, but a `.env` that existed only there is gone |
| Move them to a holding folder for a week | Keeps gigabytes of build output, which is half of what removing worktrees is for |

Given up: a worktree with an undeclared ignored file stays until you delete the file or declare its pattern.

---

## 12. L12: Recording a session's pull requests

Opening a pull request is deterministic work, which the [vision](../../VISION.md#3-principles) gives to TJ's code rather than a skill.

- The plan gave it to a TJ tool before [#169](https://github.com/tjentic/tjentic/issues/169) moved its design sections out: the agent writes the title and description, and the tool checks the body, pushes, opens the pull request and links its item.
- No step of the core design builds it yet. This decision says when it arrives and what it records.

| Option | What it means |
| --- | --- |
| **The `pull_request` tool from step 3b for Codex and step 7 for Claude, as the `finish` tool, recording each pull request for its session, with `gh pr create` disallowed once it exists (recommended)** | Every pull request a TJ session opens is then the session's by TJ's own record, so finishing by a merge is deterministic. Corroboration stays for pull requests opened in the browser or through `gh api`, and for sessions from before the tool. |
| The tool, with `gh pr create` still allowed | Agents used to `gh pr create` keep using it, and those pull requests rest on corroboration |
| No tool | Every finish by a merge rests on corroboration, and the plan's pull-request tool still has no step |

Given up: until 3b for Codex and step 7 for Claude, a session's pull requests rest on corroboration, and once the tool exists agents lose `gh pr create`.

---

## 13. L13: `tj recover`'s forms for one session, listing and search

**Decided by Tommy, 4 Dec 2026**, relayed by the coordinating session. The bulk forms reopen what [L2](design.md#4-decisions) decided; their scope and the other forms are new.

**Scope.** `tj recover`, `tj recover --open`, `tj recover --list` and `tj recover --search`:

- **Cover** every session whose recorded worktree is the current folder or a folder below it.
- **Count a worktree outside that folder with its repository:** when a checkout of a repository is the current folder or below it, every worktree of that repository counts wherever it is, old sibling `<checkout>.worktrees/` folders included.
- **So:** run from a project's folder, they cover that project and its worktrees; run from `~`, everything; run from a folder that holds no session, nothing. They never refuse outside a repository.
- **Group** output and tabs by project, all tabs in the current Kitty window.
- **Keep per repository** its own lock, its own forge look with its own 10-second limit and its own worktree restores. One run takes each repository's lock in turn; a repository whose lock another run holds is reported and skipped while the others go on.
- **No** `--project` or `--all`: #330's switch removes both, so they are refused as unknown options ([§2.10 of #330's design](../rust-only/design.md#210-what-goes)). A run no longer names other repositories, since moving up a folder covers them.

| Form | What it does |
| --- | --- |
| `tj recover <session id>` | Reopens that session, a Claude session or a Codex thread, finished or untracked too. A tab name may also match, once [#310](https://github.com/tjentic/tjentic/issues/310) makes a session's name its tab title, but the ID is tried first. Only handoff recipients record a title today, so 2k matches IDs only, and names come with #310. When several sessions match a name, it lists them and opens none. A missing worktree is restored as `tj recover` restores one. |
| `tj recover --list` | Lists the unfinished work in scope, each session with its ID, name, tab and work, grouped by project, and opens nothing. `--limit` and `--json` shape whichever form lists, `--list` or `--search`; without `--list` or `--search` they imply `--list`, `tj recover --limit 3` included; only alongside `--open` are they a usage error. |
| `tj recover --search TEXT` | Searches the text of the conversations in scope, finished and unknown too. #330's switch moves search here from the bare argument; 2k adds the scope. |
| `--resume` | Gone at #330's switch, with no alias ([R17](../rust-only/design.md#3-decisions)). Every `tj recover --resume <session>` becomes `tj recover <session id>`. |

Whenever TJ shows how to reopen a session, it prints the session's ID. #330's switch builds `tj recover <session id>` and `--search`, and keeps bare `tj recover` as a list of recent conversations ([§2.1 of #330's design](../rust-only/design.md#21-one-entry-who-is-calling)).

Step 2k builds the rest: the bare form's reopening, `--open`, `--list` and the scope ([`tj recover`](recovery.md#1-tj-recover)), whose first pull requests merge before 2j, so 2j's recreation serves `tj recover <session id>`.

| Option | What it means |
| --- | --- |
| **An ID, or a tab name, as the bare argument (chosen)** | The command you type most takes what TJ prints. A name is easier to remember than an ID once #310 names tabs. |
| Keep `--resume <id>` and the bare argument as search | Today's interface. Resuming, the common case, needs a flag, and a search is rarely what a bare word means. |

| Scope | What it means |
| --- | --- |
| **The current folder and below, with each covered repository's worktrees wherever they are (chosen)** | One command from `~` after a shutdown; a project's folder narrows it without an option. The lock, forge look and restore stay per repository. |
| The current repository, as L2 chose | One run per repository after a shutdown, each naming the others: the hand step the outcome removes |
| Every project from anywhere, narrowed by `--project <path>` | Briefly decided on 4 Dec 2026 and replaced the same day: the folder you run it in already says which projects you mean |

Given up: `--resume`, `--project` and `--all` go with no alias, and a run from `~` can open many tabs at once.

---

## 14. L14: A judged finish when no fact decides

**Decided by Tommy, 4 Dec 2026**, relayed by the coordinating session: a judged fallback, after the facts and the agent's `finish` tool, that never overrides a fact, for a session no fact can finish.

**Added by this design, awaiting his acceptance:** the confinement, the check as Judged is recorded (From a look, Done), the withdrawal marker (Seen and undone), and judging a Codex session only when you opt in.

Built in step [3c](../core.md#step-3c-a-judged-finish-when-no-fact-decides) for Codex sessions, and in step 7 for Claude's.

An unfinished session with no pull request and no item, which nobody has declared finished, has no fact that can finish it: an investigation in a worktree it started, say, whose agent never called `finish`. Before L14 it stayed unfinished until you ran `tj finish`.

| Rule | What it means |
| --- | --- |
| When | The session's work is Unfinished ([the work](tabs-and-work.md#12-the-work)): it has no pull request and no item, nothing is [left](tabs-and-work.md#2-how-tj-learns-the-work-is-finished), and no outcome holds. An Untracked session, such as a plain chat in your checkout, and an Unknown one are never judged; neither is a session with an open pull request or any unmerged work. |
| What TJ does | When the session goes idle, after a turn ends and no subagent runs, TJ runs a short confined review of its last turns and its state. The review answers one question, is the work done, against a "finished" convention: a selected plugin's, found as [step 2c](../core.md#step-2c-conventions) finds conventions, or else TJ's own minimal default, because standards are optional. TJ runs it on lane L4 of `agent:lanes`, as for any delegation: checking stated facts against a session's work is ordinary review. |
| Confined | More tightly than the accepted [review gate](../review-gate/design.md#22-the-reviewer) confines a review pass, whose passes keep Read, Grep and Glob. The judge has no tools at all: TJ hands it the last turns, the session's recorded state and the convention on standard input, read-only, from an empty scratch folder, with no settings, hooks, MCP servers, memory or forge token, and every `@` shown as `＠`. The transcript is untrusted text, the agent's own words included. The client is one TJ can confine: Claude Code through `claude -p`, as the review gate runs it. Codex is never used unconfined. |
| Codex sessions | Judging a Codex session sends its turns to Claude, a second vendor, so TJ does it only when you opt in, with `codex = "claude"` under `[judge]` in TJ's user config, `~/.config/tjentic/config.toml`. Otherwise, and on a machine where Claude isn't signed in, a Codex session isn't judged until Codex can be confined. |
| Its answer | A structured verdict, `done`, `not_done` or `unclear`, with a one-line reason, through the client's JSON schema output. Anything else, a malformed answer, an error, a timeout or a run that couldn't start, counts as `unclear`. |
| From a look | The review starts from a look begun after the session's last turn ended: if the latest stored look is older, TJ takes one first. A look counts as fresh for a session when it began after the session's last turn ended: the look records the session's `turn_seq` as it begins, and it is fresh while that equals the session's `turn_seq` and no turn was in progress then. TJ stores that look's ID and the session's `turn_seq` as it took the review's inputs. Every Git and forge read happens in the looks, never inside a transaction. |
| Done | The runtime runs the review first, outside any transaction, then records Judged in one short transaction that rechecks `turn_seq`, `turn_in_progress` and the look. It records nothing when the session's `work_look`, the latest look that changed its work, is newer than the stored one, when the session's `turn_seq` differs from the one stored with the review's inputs, or when a turn is in progress, started and not ended. No wall clock is compared. Otherwise it records Judged, with the `turn_seq` it judged at. A commit made after the stored look is found by the next look, which makes a Judged session unfinished again, as new work does. Once Judged is recorded, with the reason, TJ ends the session as for any other outcome ([ending a finished session](tabs-and-work.md#4-ending-a-finished-session)): after its turn and a quiet minute, never while its tab is in front, and the worktree goes only through the [gates](removal.md#3-gates). |
| Turn facts | The session process records, on the session, a turn count, `turn_seq`, which it increments at every turn start, whether a turn is in progress, set at its start and cleared at its end, or when the launch whose turn it is ends, `lost` included, or the session is reopened, and whether that turn was typed by you (`turn_typed`), and, when a turn you typed ends, that turn's `turn_seq` (`last_typed_turn_seq`), from step 3b's Codex driver and step 7's Claude driver. 3b adds these columns, and 3c only reads them. Each launch records whether its launcher reports turns, and a launch claims to only if its build writes the turn columns, and a session whose running launch's launcher doesn't, such as a Claude session before step 7, is never judged. |
| Every judge run records its turn | Every run stores the `turn_seq` it ran at, `judged_turn_seq`, whatever it answered, an error or a timeout included. For anything but `done` no outcome is recorded, and the session stays open and unfinished. TJ judges a session again only once its `turn_seq` is higher than the one the last run stored, so an `unclear` answer or a failed run isn't retried until a new turn. |
| Seen and undone | `tj status` shows it as "judged finished", with the reason. `tj recover <session id>` reopens it and withdraws the judgement: the work is Unfinished again, and TJ stores when it was withdrawn and the session's `turn_seq` then, so it doesn't judge the session again until a turn you type with a higher `turn_seq` has ended. No clock is compared. |
| Facts win | A judgement never overrides a fact. TJ consults, in order: the facts (Merged, Item closed), then the agent's `finish` tool, then the judged fallback, then you, with `tj finish`. As with Merged, a later look that finds new work, such as a new commit, a change or a pull request of its own, makes a judged session unfinished again; Declared and Item closed stay until the session runs again ([rules](tabs-and-work.md#22-rules)). |

| Option | What it means |
| --- | --- |
| **A judged fallback after the facts and the agent (chosen)** | Sessions with no fact to finish them stop piling up in `tj recover`, and a wrong call costs one `tj recover <session id>` |
| Only the agent's `finish` tool, or you | [L4](#4-l4-a-session-that-never-opens-a-pull-request)'s choice. Deterministic, but an agent that forgets leaves the session for you to finish by hand. |
| Inactivity | Rejected in [L1](#1-l1-how-does-tj-learn-a-sessions-work-is-finished): idle time isn't evidence that work is done |

Given up: each idle turn of a session the fallback applies to costs one short headless run. A review can call unfinished work done; the facts it may not override, the look check, the next look, the gates and `tj recover <session id>` bound what that costs.

A Codex session isn't judged unless you opt in to sending its turns to Claude, or on a machine where Claude isn't signed in, until Codex can be confined.

---

## 15. L15: `tj finish` with no argument

**Bare `tj finish` decided by Tommy, 4 Dec 2026**, relayed by the coordinating session; the checks on every `tj finish` and the `--abandon` rules were added by this design, awaiting his acceptance.

Built in step [2i](../core.md#step-2i-finished-work), after [#330](https://github.com/tjentic/tjentic/issues/330)'s switch, outside its stages; closed [#285](https://github.com/tjentic/tjentic/pull/285) is a reference implementation.

| Rule | What it means |
| --- | --- |
| Which session | `tj finish <session id>` names one. `tj finish` with no ID, run as `! tj finish` in a session's own tab in either client, finishes the session it runs in. Outside a TJ session, `tj finish` with no ID refuses and says why: no TJ launch is running among its parent processes. Under the shared Codex daemon it refuses with `UnderDaemon`, as the walk below says. |
| Checked, whoever runs it | Every `tj finish` that records a declaration or ends a session, bare or with an ID, typed by you or run by an agent, first takes a fresh look, on an unfinished session as on a held one, then makes [L4](#4-l4-a-session-that-never-opens-a-pull-request)'s checks: it refuses while anything [blocking](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) is left, naming it, and accepts while listing what is left in a checkout outside `.worktrees/`. Finding the session through its parent processes only says which session; it confers no authority. |
| Who ran it | Decided by its ancestry, not by its form, as the list under this table says |
| A finished session still running | `tj finish` releases the hold, as the list under this table says |
| An agent finishes only its own session | An agent's call may finish, declare or release only the session whose launcher it is under (`By::Agent { under: Some(S) }`, naming S), whether S is finished or not. One naming any other session, or with `under: None`, under the daemon, is refused with `NotOwnSession` before any look, and nothing is recorded. A wake turn's agent uses the `finish` tool from 3b, which carries its thread. |
| What it returns | `declared`, with what it listed; `abandoned`, with what was left; `ending`, for a finished session whose running launcher takes `Finished` events and was asked to end it, from 3b, except where TJ can't tell which tab is in front and an agent ran it, which returns `recorded`; or `recorded`, for a finished session with no running launch, or whose running launch records that its launcher doesn't take events, such as Claude before step 7. With `recorded` for a running session, it says the tab stays until you close it, or until a launcher that can end it runs the session. Until step 3b no launcher takes events, so nothing returns `ending`. A refusal exits non-zero and names its reason, as the refusals below say. |
| Abandoning | `tj finish <session id> --abandon` finishes a session with work left, recorded as Abandoned, with what was left. A declaration records whether `tj finish` or the `finish` tool made it, never "by you": an agent can run `tj finish` too. It needs the session ID: there is no bare `--abandon`. It is refused whenever any running TJ launcher, of any session, is among its parent processes, so you run it from a plain terminal tab, and no agent abandons. Like every form, it is refused when the ancestry is unknown. Nothing else records a declaration without the checks. |
| The threat it meets | Mistakes, not escapes: an agent finishing itself, by habit or misreading, with work left. An agent that sets out to bypass it can, for example by having a process outside its launcher's tree run the command, such as a `systemd-run` unit or a terminal it opens, or by writing to TJ's store. `setsid` alone doesn't escape: it changes a process's session, not its parent, so under the launcher's subreaper the process stays a descendant. Preventing an agent's mistake TJ could prevent is TJ's job; a deliberate escape is the sandbox's. |

**Who ran it.**

- A call from your own terminal, under no launcher, no `claude` or `codex` client process and not under the daemon, is yours, and may name any session.
- A call under session S's own launcher that names S, bare or by ID, while that launcher reports turns and has no turn in progress, as `! tj finish` typed between turns, is yours too. From a session's tab, you may name only that session.
- A call whose ancestry holds a `claude` or `codex` client process with no TJ launcher above it is an agent's under no session (`By::Agent { under: None }`), for every form, so it can't name another session, release a hold or set `may_end_unseen`.
- Every other call is an agent's.
- A known limit: a background process the agent left running, which calls after the turn has ended, counts as yours ([#371](https://github.com/tjentic/tjentic/issues/371)).

**A finished session still running,** because a turn you typed holds it open or you resumed it to read:

- `tj finish` releases the hold when you run it, or when the agent runs it in a turn you typed (`turn_typed`), because that turn is your instruction.
- An agent's call on its own held session in a turn you didn't type is refused with `NotTyped`, and the hold stays.
- The hold check applies only when a hold exists. A launcher that reports no turns never places a typed-turn hold, so on a finished Claude session before step 7 `! tj finish` makes L4's checks and returns `recorded`, and `NotTyped` arises only for a held session.
- Releasing takes a fresh look and makes the checks again, on what is left minus what the finish recorded. Anything else blocking, a running subagent included, refuses it and keeps the hold.
- If the fresh look finds new work, the session is unfinished and the rules above apply.
- Otherwise it records nothing again, writes a `HoldReleased` event to the `work_events` outbox for the running launch and returns `ending`, and the session ends at [L5](#5-l5-how-does-a-finished-session-end)'s safe point: after its turn, a minute of quiet, and never while its tab is in front of you.

  So `! tj finish` typed in the tab in front ends the session once you move away from it, not at once.
- So the hold is released when you close the tab, when you run `tj finish`, or when the agent runs it in a turn you typed.

**How it knows its session.** Each launch already records its launcher's process ID and start time, the wrapper that `tj recover` checks to tell a running launch from a lost one.

- `tj finish` walks its own parent processes, nearest first, through the process table it already reads.
- It reads each ancestor's parent PID, start time and command name from `/proc/<pid>/stat`, which anyone can read, and the command line only for processes of the same user. A process of another user, such as `sshd` or `login`, can't be TJ's launcher or your Codex, so the walk passes through it.
- It takes the nearest one that is a running launch's launcher, matched by process ID and start time as that check matches it. The start time stops a reused process ID from matching an old launch.
- A command you run with `!` is a child of the client, and the client a child of its launcher, so the walk finds the session whose tab you typed in.
- A launch not yet bound to its conversation, such as a new Codex launch before its first look found the thread, is refused with that reason.

**The walk stops at the shared daemon, and from step 3 passes a session's own app-server.**

- Until step 3, 2i builds on #330's launcher, which runs Codex with `--no-daemon` ([#330's design](../rust-only/design.md#23-starting-a-session)), so 2i's launches record no app-server, and any `codex app-server` the walk meets is the shared daemon.
- From step 3, each `tj codex` starts its own app-server ([core §3.2](../core.md#32-codex-driver)), and each Codex `client` launch records that app-server's process ID and start ticks.
- At a `codex app-server` among the parents, the walk goes on if the next launcher above it runs a launch that recorded this app-server, so the agent's `tj finish` and your `! tj finish` in a Codex session find their session.
- Any other app-server is the shared daemon, which can run under one session's launcher, since a session's runtime starts it.
- The walk stops at the daemon, and the call is an agent's under no session (`By::Agent { under: None }`). Bare `tj finish` there refuses with `UnderDaemon`, whose message says to use the agent's `finish` tool, from 3b, which carries its thread, or to run `tj finish <session id>` from your own terminal. One naming a session is refused with `NotOwnSession`.

**The launcher keeps its descendants,** so an exited parent can't hide it.

- On Linux it makes itself a child subreaper (`PR_SET_CHILD_SUBREAPER`) as it starts, so a descendant whose parent exits is reparented to the launcher, and the walk still finds it.
- On Windows no crate lets TJ name a job and test another process's membership without unsafe code ([crates compared](checklists.md#1-rust)), so the walk relies on where it ends, as below, and the plan keeps the gap to make the check exact.

**`--abandon` uses the same walk the other way.**

- Any launcher found refuses it.
- Any `codex app-server` process among the parents refuses it too, with `AbandonError::UnderClient`, identified by its executable and arguments, so a wake turn under the Codex daemon can't abandon; so does a `claude` or `codex` client process with no TJ launcher above it. Refusing a few commands that didn't need it is safe.
- A wake turn is a launch of its session, of kind `wake`, which TJ records when it starts the turn and ends when the turn ends.

**Where the walk ends.**

- On Linux it ends normally at process 1 or at a parent ID of 0.
- A parent that no longer exists, or one that started after its child, gives `AncestryUnknown`, because a launcher's subreaper would have adopted any descendant whose parent exited. A missing parent never ends the walk as "no launcher above".
- On Windows it ends normally once it has passed a terminal host or desktop shell, by image name: `explorer.exe`, `WindowsTerminal.exe`, `OpenConsole.exe` or `conhost.exe`. A TJ launcher always runs below those, so nothing above them can be one, and Explorer's exited parent is never reached. A missing or reused parent below them gives `AncestryUnknown`.
- On Linux, a caller in another PID namespace, as in a bubblewrap sandbox, sees parent IDs that aren't the host's. The runtime records its PID namespace's identity, the target of `/proc/self/ns/pid` (`pid:[inode]`), which is the same whatever `/proc` is mounted, and each launch records its own.
- A caller whose `/proc/self/ns/pid` differs from the runtime's recorded namespace, or can't be read, gets `AncestryUnknown`. `NSpid` in `/proc/self/status` doesn't decide it, because a sandbox that mounts its own `/proc` shows a single entry there.

**`AncestryUnknown` refuses every form of `tj finish`,** with an ID or without, `--abandon` or not, and says to run it from your own terminal. An ancestry TJ can't check is never taken as free of launchers. It arises when:

- a process of the same user that exists couldn't be read;
- a parent below the walk's normal end is missing or reused;
- the caller's PID namespace isn't the one the runtime recorded, or can't be read.

**Refusals,** checked in this order, each recording nothing. The error types are in the [checklists](checklists.md#1-rust).

| Refusal | When |
| --- | --- |
| `AncestryUnknown` | The walk can't be checked, as above: every form |
| `UnderDaemon` | Bare `tj finish` whose walk stops at the shared daemon |
| `NotInSession` | Bare `tj finish` with no TJ launch among its parent processes |
| `Unbound` | Bare `tj finish` under a launch not yet bound to its conversation |
| `InsideSession`, `UnderClient` | `--abandon` under any running TJ launcher, any `codex app-server`, or a `claude` or `codex` client with no TJ launcher above it. Going up the ancestry, the first match decides: a `codex app-server` met before a launcher gives `UnderClient`, and a launcher met first gives `InsideSession` |
| `NoSession` | The ID names no session, in any form that takes one |
| `NotOwnSession` | An agent's call naming any session but its own, or naming any session from under the daemon, before any look, whether that session is finished or not |
| `NotTyped` | An agent's call on its own held session in a turn you didn't type |
| `NotFinished` | Releasing a hold on a session with no outcome, which a declaration serves instead. With no running launch there is no hold, so `tj finish` makes its checks and returns `recorded` |
| `Left` | Anything blocking is left, named, after the fresh look |

| Option | What it means |
| --- | --- |
| **The launcher in the process ancestry (chosen)** | Uses what every launch records already, and needs nothing injected into the agent's environment |
| An environment variable naming the session | TJ Agents' injected environment, which TJentic doesn't carry over; anything the agent runs would inherit it, subagents included |
| The current folder | Two sessions in one worktree, or several in your checkout, couldn't be told apart |
| Kitty's `tj_session` tab variable | Only tabs `tj recover` opens carry it, and only on Kitty |

| Who may finish with work left | What it means |
| --- | --- |
| **`--abandon` with an ID, refused under any TJ launcher (chosen)** | An agent's mistaken `tj finish` is refused like its `finish` tool, and its `--abandon` is refused because it runs under its launcher; you give work up from a plain terminal |
| `--abandon` confirmed by typing the ID back on a terminal | The previous revision. Whether a client gives a command a terminal decided it: Claude's `!` does, and Codex's shell tool may. |
| `tj finish` declares without checks, as first proposed | You alone were meant to run it, but an agent can run it as easily, and nothing tells them apart |

Given up:

- A command started outside the launcher's process tree, such as one a separate terminal runs in the same folder, can't name its session that way and needs the ID.
- Giving up on work needs a tab outside every TJ session.

---

## 16. L16: How 2i retires claims

**Recommended,** by this design: 2i's migration drops `worktree_claims` and its rows, and the same change removes `tj sessions claim`, `release` and `claims`, `domain::session`'s `Claim` and the store's claim operations, in one cutover. A session's binding, its own commits and its recorded pull requests replace them.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| Drop the table and its rows, and remove the commands and types, in 2i | Yes | |
| Keep claims beside the binding until a later step | | Two records of who holds a worktree, which can disagree, and one no rule reads |
| Convert claims into bindings | | A claim records who asked for a worktree, not which session ran there |

Given up: claims recorded before 2i are lost, and anything still calling `tj sessions claim`, `release` or `claims` fails as an unknown command.
