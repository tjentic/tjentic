# Session lifecycle: the options behind each decision

| Fact | Value |
| --- | --- |
| Part of | The [session lifecycle design](../session-lifecycle.md), whose [decisions table](../session-lifecycle.md#4-decisions) records each outcome and who decided it |

### In 30 seconds

- Each section is one decision of the main page: the options considered, which was chosen and why, and what was given up.
- Each outcome and its status live in the main page's decisions table; this page holds only the reasoning.

---

## 1. L1: How does TJ learn a session's work is finished?

**Recommended:** the outcomes, links and rules in [how TJ learns the work is finished](tabs-and-work.md#2-how-tj-learns-the-work-is-finished). Each outcome is a fact that TJ's commands, GitHub or the tracker record. The one judgement, which pull requests are a session's, is recorded by TJ's tools where they exist. Otherwise four independent sources must agree.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| Pull requests recorded by TJ's tools, else corroborated by four sources; nothing left, except your own `tj finish` | Yes | |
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

Given up: a tab closed by quitting Kitty, including by closing the last tab Kitty had open, counts as stopped while open, because the terminal went with it. `--open` reopens it, and you close it again. A session you closed whose work is unfinished comes back at `tj recover` until you run `tj finish`.

---

## 3. L3: Which worktrees does TJ remove, and how?

**Decided by this design:** the evidence, gates and steps in [removing a worktree](removal.md).

| Option | Chosen | Rejected because |
| --- | --- | --- |
| `.worktrees/` only; ten gates; history-only commits saved as refs; Git's own check; `--force` only to finish a journalled removal that can hold nothing new | Yes | |
| Only worktrees TJ created | | None exist until step 3b, so every worktree piling up until then would stay. The gates make the location rule enough. |
| Any merged worktree, anywhere | | Would remove `~/projects/tjentic/tjentic`, a linked worktree whose pull request merged, and with it the `.worktrees/` inside it |
| Keep a worktree whose history holds commits reachable nowhere else | | Every amend and rebase leaves such commits, so most worktrees would stay. A saved ref costs nothing and keeps them. |
| `--force` to finish a cut-off removal after checking the worktree's identity | | Git can't prove identity: a worktree removed and added again at the same path looks the same. Allowing only deletions makes identity unnecessary. |
| TJ deletes what a cut-off removal left once the `.git` file is gone | | Needs symlink-safe deletion, Git's content filters, exact file names and `git worktree prune`, which acts on every worktree of the repository (third review). Keeping it as stuck is rare and safe. |

Given up: worktrees outside `.worktrees/` and the old sibling folders stay until someone removes them, except merged ones in a sibling folder after the quiet hour ([open question](../session-lifecycle.md#8-open-questions), accepted). Saved refs stay until someone deletes them.

---

## 4. L4: A session that never opens a pull request

An investigation, or a question answered with no code, has no merge to wait for.

| Option | What it means |
| --- | --- |
| **TJ's `finish` tool, with checks (recommended)** | The agent calls `finish` with a one-line summary. TJ refuses it, saying why, while a subagent runs or anything is left, as [how TJ learns the work is finished](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) defines it: an open pull request of the session's, its own or shared commits not yet merged, changes in a worktree under `.worktrees/` it was in, or, in your checkout, commits on no remote and changes made while it ran there alone. In your checkout the tool lists those instead of refusing, because you work there too and the agent knows which are its own; an automatic outcome waits for them. An open pull request means the merge will finish the session. If the agent never calls it, the session stays unfinished and `tj recover` reopens it: nothing is lost. Arrives with each driver's tools: step 3b for Codex, step 7 for Claude's screen. |
| Only you, or the item closing | Every such session waits for `tj finish` or its item. Simple, but sessions pile up in `tj recover` and you do it by hand. |
| Inactivity | A session idle for some hours finishes. Rejected for the reason in L1. |

Whether the work is done is a judgement only the agent or you can make, so a tool the agent may call is not a deterministic step left to an agent. TJ checks the deterministic part.

---

## 5. L5: How does a finished session end?

| Option | What it means |
| --- | --- |
| **Between turns, a minute of quiet, not in front, your turn holds (recommended)** | As in [ending a finished session](tabs-and-work.md#4-ending-a-finished-session). The minute lets a message TJ sent finish. Not ending a tab in front of you keeps you from losing what you are reading or typing. A turn you type means you still want it. Costs: a tab you left in the background with an unsent draft loses the draft. The minute and the Kitty check are each a little more code. |
| At the end of the turn, at once | Simplest. The tab can vanish while you read the agent's last answer, a TJ Agents failure. |
| Only when you confirm | Never surprising, but it is the hand step you asked to remove |

---

## 6. L6: A missing worktree at `tj recover`

| Option | What it means |
| --- | --- |
| **Recreate it, and say so (recommended)** | One TJ removed comes back from its journal: the same branch at the head it had, fetched from `refs/pull/<n>/head` if the commit is gone, so a finished session can be resumed and read in place; TJ removes it again once that session stops, if nothing in it changed. Any other comes back from its branch, local or else remote. `tj recover` says what it recreated, and that changes never committed are gone. With nothing to recreate it from, it reports the session and opens nothing. |
| Report it and skip | What the plan asks today, and what resuming one session does today. You recreate the worktree by hand, which is the hand step the outcome removes, and a finished session can't be resumed once TJ removed its worktree. |

Never: open the session somewhere else. TJ Agents did that, and the plan records it as a failure.

---

## 7. L7: Remote branches

| Option | What it means |
| --- | --- |
| **GitHub deletes them (recommended)** | Turn on "Automatically delete head branches" (`delete_branch_on_merge`, off on `tjentic/tjentic` on 1 Dec 2026) for the tjentic repositories, as step 1 added rulesets. GitHub retargets a stacked pull request to the merged one's base when it deletes that base. Deleting a base branch by hand closes the pull requests on it, as an agent did on 29 Nov 2026. Step 3's merge tool already deletes a branch once its pull request shows merged. TJ removes only local branches. In repositories you don't own, remote branches stay. |
| TJ deletes them | `git push --delete` with `--force-with-lease` at the merged head, refused while any open pull request has the branch as its base. Works everywhere, but repeats what GitHub does better. |
| Leave them | They pile up on GitHub, harmless but untidy |

---

## 8. L8: Tracker items

| Option | What it means |
| --- | --- |
| **The platforms' own rules (recommended)** | As in [completing the tracker item](tabs-and-work.md#5-completing-the-tracker-item). GitHub closes by its closing keywords, and TJ writes nothing. On Azure Boards TJ applies the app's default rule under `complete = "allow"`, so it never does what the app wouldn't. `tj status` shows items left open after all their sessions finished. |
| Never write | Azure items stay open unless the team installs the Azure Boards app. That is the "nobody by hand" outcome only where the app exists. |
| Mirror the whole app | Also state and category names before `AB#`. More to build for a form rarely written. |
| Close every item linked to a finished session | Closes an item whose build is still to come, like a design's, and breaks `dev:work-items` |

---

## 9. L9: Where it goes in the build order

| Option | What it means |
| --- | --- |
| **2i to 2l in step 2, and 3b after step 3 (recommended)** | **2i** after 2f: each session's tab and work, watching GitHub, `tj finish` and `tj status`, for every session, whichever launcher started it. **2j** after 2i and 2g: worktree removal, built and reviewed alone because it destroys data. **2k** after 2j: `tj recover` reopening, through each client's installed launcher. **2l** after 2h and 2i: Azure Boards, which needs 2h's HTTP on tokio. **3b** after 3 and 2k: TJ ends finished Codex sessions, and the `worktree`, `pull_request` and `finish` tools. Steps 5, 7, 8 and 9 carry their cases. Each part adds at most one domain module, as the core design asks. Since Tommy accepted the order, 2i also records how each launch ended ([L2](../session-lifecycle.md#4-decisions)), and 3b also builds the `pull_request` tool ([L12](../session-lifecycle.md#4-decisions)). Claude sessions are ended for you only from step 7; until then you close their tab and TJ does the rest. |
| All of it in step 3b | One step, but nothing is cleaned up until the Codex driver ships, and Claude sessions still pile up |
| After cutover | One build for both clients, and months more of removing worktrees by hand |

The core design said worktree commands wait for the core. Cleanup and recovery are the harness's own lifecycle, not a command, so 2i to 2l are core.

---

## 10. L10: Sessions recorded before step 2i

**Decided by this design:** their work is unknown, except for sessions still running when the migration runs, which belong to the cutover: their work is untracked, and their tab counts as stopped while open once their old launcher ends them ([a session's tab and its work](tabs-and-work.md#1-a-sessions-tab-and-its-work)). `tj recover --list --all` shows them. `tj recover` never reopens them by itself, and `tj recover <session id>` tracks one from then on. Treating every recorded conversation as unfinished would reopen months of them. Their tab is unknown too, so `tj recover --open` doesn't reopen them either. Unknown work doesn't hold a worktree, so a worktree they were in is still removed with merged evidence after the quiet hour, or unused after a quiet day, because neither needs a session.

---

## 11. L11: Ignored files in a worktree

`git worktree remove` deletes ignored files without asking. Most are build output, but a local `.env` or notes in an ignored folder can be someone's only copy.

| Option | What it means |
| --- | --- |
| **Caches and declared patterns go; anything else keeps the worktree (recommended)** | A folder holding a `CACHEDIR.TAG` declares itself a cache that its tool can rebuild: Cargo's `target/`, uv's `.venv/`, and pytest's, mypy's and Ruff's caches here ✔. A project lists any other rebuildable output in `.tjentic/config.toml` as `[worktrees] disposable = [...]`, in `.gitignore` syntax, which Git itself matches. Anything else ignored keeps the worktree, and `tj status` names it. Step 2j adds TJentic's own list: `dist/`, `build/`, `*.egg-info/` and `__pycache__/`. |
| Delete them, as Git does, and list them | Nothing piles up, but a `.env` that existed only there is gone |
| Move them to a holding folder for a week | Keeps gigabytes of build output, which is half of what removing worktrees is for |

---

## 12. L12: Recording a session's pull requests

Opening a pull request is deterministic work, which the [vision](../../VISION.md#3-principles) gives to TJ's code rather than a skill, and the plan gave it to a TJ tool before [#169](https://github.com/tjentic/tjentic/issues/169) moved its design sections out: the agent writes the title and description, and the tool checks the body, pushes, opens the pull request and links its item. No step of the core design builds it yet. This decision says when it arrives and what it records.

| Option | What it means |
| --- | --- |
| **The `pull_request` tool from step 3b for Codex and step 7 for Claude, as the `finish` tool, recording each pull request for its session, with `gh pr create` disallowed once it exists (recommended)** | Every pull request a TJ session opens is then the session's by TJ's own record, so finishing by a merge is deterministic. Corroboration stays for pull requests opened in the browser or through `gh api`, and for sessions from before the tool. |
| The tool, with `gh pr create` still allowed | Agents used to `gh pr create` keep using it, and those pull requests rest on corroboration |
| No tool | Every finish by a merge rests on corroboration, and the plan's pull-request tool still has no step |

---

## 13. L13: `tj recover`'s forms for one session, listing and search

**Decided by Tommy, 4 Dec 2026**, relayed by the coordinating session. The bulk forms reopen what [L2](../session-lifecycle.md#4-decisions) decided; their scope and the other forms are new.

**Scope.** `tj recover`, `tj recover --open`, `tj recover --list` and `tj recover --search` act on every session whose recorded worktree is the current folder or a folder below it. A worktree outside that folder counts with its repository: when a checkout of a repository is the current folder or below it, every worktree of that repository counts wherever it is, old sibling `<checkout>.worktrees/` folders included. Run from a project's folder, the forms cover that project and its worktrees; run from `~`, they cover everything; run from a folder that holds no session, they find nothing. They never refuse outside a repository. Output is grouped by project, and every tab opens in the current Kitty window, grouped by project. Each repository keeps its own lock, its own forge look with its own 10-second limit and its own worktree restores: one run takes each repository's lock in turn, and a repository whose lock another run holds is reported and skipped while the others go on. `--project` and `--all` don't exist, so both are refused as unknown options; the shipped `--all` goes by `personal:one-cutover`. A run no longer names other repositories, since moving up a folder covers them.

| Form | What it does |
| --- | --- |
| `tj recover <session id>` | Reopens that session, a Claude session or a Codex thread, finished or untracked too. A tab name may also match, once [#310](https://github.com/tjentic/tjentic/issues/310) makes a session's name its tab title, but the ID is tried first. When several sessions match a name, it lists them and opens none. A missing worktree is restored as `tj recover` restores one. |
| `tj recover --list` | Lists the unfinished work in scope, each session with its ID, name, tab and work, grouped by project, and opens nothing. `--limit` and `--json` shape the list. |
| `tj recover --search TEXT` | Searches the text of the conversations in scope, finished and unknown too, which `tj recover <text>` does today |
| `--resume` | Gone, with no alias, by `personal:one-cutover`. Every `tj recover --resume <session>` becomes `tj recover <session id>`, including the command each reopened tab runs until the Rust drivers. |

Whenever TJ shows how to reopen a session, it prints the session's ID. The forms are built in step 2k ([`tj recover`](recovery.md#1-tj-recover)); until then, resuming one session is the Python `tj recover --resume`, which 2j's recreation already serves.

| Option | What it means |
| --- | --- |
| **An ID, or a tab name, as the bare argument (chosen)** | The command you type most takes what TJ prints. A name is easier to remember than an ID once #310 names tabs. |
| Keep `--resume <id>` and the bare argument as search | Today's interface. Resuming, the common case, needs a flag, and a search is rarely what a bare word means. |

| Scope | What it means |
| --- | --- |
| **The current folder and below, with each covered repository's worktrees wherever they are (chosen)** | One command from `~` after a shutdown; a project's folder narrows it without an option. The lock, forge look and restore stay per repository. |
| The current repository, as L2 chose | One run per repository after a shutdown, each naming the others: the hand step the outcome removes |
| Every project from anywhere, narrowed by `--project <path>` | Briefly decided on 4 Dec 2026 and replaced the same day: the folder you run it in already says which projects you mean |
