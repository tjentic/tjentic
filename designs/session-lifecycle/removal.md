# Session lifecycle: removing a worktree

| Fact | Value |
| --- | --- |
| Part of | The [session lifecycle design](design.md), whose status, decisions and change log cover this page |
| Built in | Step [2j](../core.md#step-2j-worktree-removal), in the runtime |
| Cases | [Step 2j's cases](cases.md#22-step-2j-worktree-removal) |

### In 30 seconds

- The runtime removes only in a repository whose removal owner Tommy made its store, one repository at a time under a lock in Git's common directory.
- It removes only under `.worktrees/`, or a merged one in an old sibling folder, timed by [the evidence](#2-evidence-that-permits-removal), or one `tj recover` recreated there.
- It removes only when Git and GitHub prove that everything in it is merged or in the default branch.
- Eleven gates must hold, and are checked again just before Git runs. Any doubt keeps the worktree, and `tj status` says why.
- Commits only Git's history reaches are saved as refs first, and the store row is a journal, so a removal cut off at any point is finished or kept safely.

---

## 1. When

From [step 2j](../core.md#step-2j-worktree-removal), in the runtime.

- **One removal at a time per repository.** A sweep holds a lock in the repository's Git common directory, `<git-common-dir>/tjentic-removal.lock`, so no two runtimes ever remove in one repository at once, whatever their state folders.
- **Tommy gives a store a repository's removals; no store takes them.** A store removes in a repository only after Tommy has seen that repository's removal preview and confirmed it.

  Confirming makes this store the repository's removal owner, recorded in `<git-common-dir>/tjentic-removal-owner`, with the store's ID and its state folder, and in the store's `removal_owners`. This is 2j's first guarantee, applied per repository.
- **Nothing becomes the owner automatically,** so a scratch or development store never removes in a real clone unless Tommy confirms there. Tests confirm in their scratch repositories the same way.
- **Confirming moves ownership,** from another store, or from a new database in the same state folder. The preview names the current owner and its folder.
- **In a repository it owns,** the evidence applies to every worktree, recorded or not, as [gate 1](#3-gates) and [L3](decisions.md#3-l3-which-worktrees-does-tj-remove-and-how) allow: merged, unused or recreated evidence under `.worktrees/`, and only merged or recreated evidence in an old sibling folder.

  So the old sibling folders' merged worktrees go, as Tommy accepted ([open question](design.md#8-open-questions)).
- How the preview and the confirmation work is designed with 2j's own build ([running it](design.md#7-running-it)).

The sweep runs: after a session finishes and its processes are gone; at each look, for every other worktree under `.worktrees/`, or in an old sibling folder, of a repository this store owns; and every minute while a worktree is kept with `InUse`, waiting for a process to leave. Once it has left, the removal's last recheck takes a fresh listing first if the last complete one began more than 5 minutes earlier ([§4](#4-removing)).

**Installing 2j** guarantees that nothing is removed in a repository until Tommy has seen its preview and confirmed it, as above, and that once 2j has run, no rollback of any part loses a worktree or the records needed to recreate one ([running it](design.md#7-running-it)).

---

## 2. Evidence that permits removal

Each is proven by Git and GitHub. Which session finished never decides whether a worktree is removed without evidence; it can change only the timing: unused evidence skips the day's wait when the last session in the worktree finished, and the quiet hour is waived when a session finished by that merge.

- **Merged:** a pull request from the worktree's branch merged into its base, the merge commit is in that base branch just fetched, no pull request from the branch is open, and everything the worktree holds is in the merge, as [nothing left](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) compares it.

  A stacked pull request whose base branch was deleted follows the chain on GitHub: B merged into A, and A's pull request merged into the default branch, at most 5 levels, each pull request merged, ending at the default branch.

  A chain TJ can't follow keeps the worktree, and `tj status` shows "kept: base deleted" (`Reason::BaseDeleted`).
- **Unused:** its `HEAD` is in the freshly fetched default branch and it has no changes, and either the last session in it has finished work and nothing in it changed since that finish, or nothing in it has changed for a day: its `HEAD` log and every file that isn't ignored are more than a day old.

  Any other worktree waits the day, because one you created a moment ago looks the same. It also covers one an agent tidied up after its merge, as `dev:pull-requests` says: switching to the default branch leaves no branch to show the merge.
- **Quiet, unless a session in it finished by that merge:** besides merged evidence, TJ first saw the merge at least an hour ago, and nothing in the worktree changed since then: its `HEAD` log and every file that isn't ignored are older than that moment. Both times are this machine's, so GitHub's clock never enters.

  A session that works there through absolute paths, as agents do until step 3b's [`worktree` tool](recovery.md#2-where-a-sessions-worktree-and-pull-requests-come-from), has no process inside for gate 6 to see.

  The plan's "recheck the session for pending work" has no session to recheck here, so an hour without Git activity stands in for it.
- **Recreated:** `tj recover` recreated it from a removal journal, as its row in `recreations` records, with the head it was recreated at and the reopening launch, and all of these hold:
  - its `HEAD` is still that journal's head;
  - it has no changes;
  - no session runs there;
  - either the session it was recreated for has launched there since and stopped, or its client didn't start, within the wait of `tj recover` or `tj recover --open` ([`tj recover`](recovery.md#1-tj-recover) step 6) or when `tj recover <session id>` resumed it, or no launch has used it since it was recreated and it has been quiet for a day, as unused evidence measures it.

  So a tab still starting is never left without its folder, and one recreated for a session nobody reopened doesn't stay for ever.

  A sweep reads `recreations`, so a recreated worktree is held to this evidence only until new work appears in it; from then on it is an ordinary worktree, and merged or unused evidence about the new work applies. It came back only so a finished session could be read in place, as [L6](design.md#4-decisions) intends.

  - **The comparison point** is the head the first removal recorded in its journal, which is the commit the worktree is recreated at, whether that removal rested on merged or unused evidence. The second removal deletes the branch only when its tip is still that head, unchanged since the recreation; whether it equals the merge doesn't matter.
  - **New work** is measured against the head the worktree was recreated at, not its branch's tip: its `HEAD` has moved from that head, or it has changes.

    A worktree recreated detached, after its branch moved on, holds no new work while neither is true, so it goes again once its session stops unchanged, as [L6](design.md#4-decisions) says. Once it holds new work, it is an ordinary worktree: merged or unused evidence about the new work applies.
  - **Saved refs** keep any commit the default branch doesn't reach before a later removal, as for any removal.

---

## 3. Gates

Every one must hold. All are checked again right before Git runs. The sweep and `tj status` evaluate them through one read-only evaluation, so `status` shows each worktree's would-be verdict without the runtime.

- **`tj status` never fetches and never writes.** It evaluates the gates on what the store and Git already hold.
- **Each repository's last fetch time and its last look's error** are recorded, and `tj status` shows them.
- **Each verdict shows what it rests on:** the merge, the fetch and the quiet hour it used, or the gate that keeps the worktree.
- **Verdicts read what the looks recorded,** each branch's merge, open pull request and when TJ first saw the merge among them, so `tj status` needs no fetch. **A verdict that needs a fact not yet gathered** shows as "unknown until the first look", such as a merge not yet fetched, or a quiet hour that hasn't started.

  Only the runtime's look gathers it, and the sweep decides then. TJ reads Git with `--no-optional-locks`, so its own reads never rewrite a worktree's index ✔ by the reviewer.

| # | Gate | Refused when | Why |
| --- | --- | --- | --- |
| 1 | Location | The path isn't `<checkout>/.worktrees/<name>` of the same repository. For merged evidence, with the quiet hour as [the evidence](#2-evidence-that-permits-removal) sets it, or recreated evidence for a worktree `tj recover` recreated there, an old sibling folder `<checkout>.worktrees/<name>` beside any checkout of the repository also passes. | `dev:branching` puts every worktree under `.worktrees/`. The old sibling folders are where worktrees went before that rule, and Tommy accepted removing them on 2 Dec 2026, so they go once merged, timed as [the evidence](#2-evidence-that-permits-removal) times any merged worktree. The rest belong to someone else, such as Claude Code's `.claude/worktrees/`, or `~/projects/tjentic/tjentic` here. They are reported, never removed. TJ never creates a new worktree in a sibling folder. `tj recover` recreates one there only at the path a session was recorded in, because a client finds a conversation by its folder ([L6](design.md#4-decisions)). |
| 2 | Registration | It isn't a linked worktree registered in this repository, its `.git` file and the `gitdir` entry Git keeps for it don't name each other, or it is the primary checkout | Proves it is a worktree of this repository and not its main checkout. Git can't prove it is the same worktree as before: one removed and added again at the same path looks identical (✔ by the reviewer), so nothing here relies on that. |
| 3 | Lock | `git worktree lock` holds it | Claude Code locks the worktrees of its running subagents: two here on 1 Dec 2026. Locking is also how you hold a worktree you want kept. |
| 4 | Nested | A `.git` file or folder lies anywhere below its top, ignored folders included: a nested worktree, a submodule or an independent repository | ✔ `git worktree remove` deleted each with its contents |
| 5 | Unfinished or held | A session with unfinished work is or was in it (`cleanup::Reason::Unfinished`), a running session is in it, even a finished one (`Reason::Running`), or a hold is set on the item whose worktree it is (`Reason::Held`). Holds lived in the Python `tj workflow`'s tables, which [#330](https://github.com/tjentic/tjentic/issues/330)'s switch removes, so none can be set until [#334](https://github.com/tjentic/tjentic/issues/334)'s task loop brings them back. | `tj recover` will reopen that session there; a hold is the plan's explicit "keep this" |
| 6 | In use | Any process of the same user has its working folder, its executable or a path on its command line inside it, found through `sysinfo` on Linux and Windows, or on Linux has a file inside it open or mapped, read from `/proc`. One of your processes TJ can't read is unknown and keeps the worktree. Other users' processes, and those you can't read by design, such as root daemons, aren't checked | An editor, a shell, a language server, or something a session left behind. A session can also run its plugins and tools from another worktree: on 2 Dec 2026 a Claude here loaded its plugin folder and MCP server from a worktree in `tjentic.worktrees/` while working in another (by the reviewer). TJ names it. |
| 7 | Changes | `git status --porcelain=v2 --untracked-files=all --ignore-submodules=none` shows anything; the flag overrides the repository's `status.showUntrackedFiles` ✔. Or an index entry marked `skip-worktree` or `assume-unchanged` has its file present (`git ls-files -v`). Or a merge, rebase, cherry-pick, revert or bisect is in progress. | ✔ Git's own check deleted an untracked file under `status.showUntrackedFiles=no`, and an edited `skip-worktree` file that `git status` doesn't show |
| 8 | Ignored | It holds an ignored entry that is neither a cache, meaning a folder with a [`CACHEDIR.TAG`](https://bford.info/cachedir/), nor matches the `disposable` patterns the project declares in its `.tjentic/config.toml` ([L11](decisions.md#11-l11-ignored-files-in-a-worktree)), in both the worktree's own copy and the default branch's copy as last fetched. If either can't be read, no ignored entry is disposable and the worktree is kept. TJ has no built-in list: this repository's own patterns, `dist/`, `build/`, `*.egg-info/` and `__pycache__/`, are declared in its `.tjentic/config.toml` like any project's | A local `.env` or notes in an ignored folder can be someone's only copy. Cargo's `target/`, uv's `.venv/`, and pytest's, mypy's and Ruff's caches mark themselves ✔. |
| 9 | Evidence | Merged, unused or recreated evidence, as above, doesn't hold; for merged evidence that includes its quiet hour, a condition of merged evidence, not evidence of its own. A detached `HEAD` has no branch, so it has no merge evidence. | [How TJ learns the work is finished](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) |
| 10 | Open pull request | An open pull request of the repository has the worktree's branch as its head branch, or has the worktree's `HEAD` as its head commit, whoever opened it (`cleanup::Reason::OpenPull`). Each look lists the repository's open pull requests once, with their head commits ([what a look asks](tabs-and-work.md#3-watching-for-it)); an unread page or a failed request makes them unknown, which keeps the worktree | Work under review is ended by its merge, never by a removal. Merged evidence from an earlier pull request could otherwise hold for a branch with a second one still open. |
| 11 | Known and owned | Any fact the gates above need couldn't be read, or this store isn't the repository's removal owner in `<git-common-dir>/tjentic-removal-owner` | Unknown is not gone, and only Tommy gives a store a repository's removals |

---

## 4. Removing

The store row is the journal. Its shape, and how a removal cut off is finished, are designed and reviewed with 2j's stage, as Tommy decided on 4 Dec 2026; this design states the steps and the guarantees.

1. **Save commits only Git's history reaches.** Some commits in the worktree's `HEAD` log or its branch's log may be reachable from no other ref and not from the merged head, or, for unused evidence, which has no merge, not from the default branch: work on a detached `HEAD`, or commits a reset dropped.

   For each newest such commit, TJ writes a ref `refs/tj/saved/<removal>/<n>`, and the journal lists them. Removing the worktree and the branch deletes both logs, and Git would later prune the commits ✔.
2. **Check every gate again,** right before Git runs, ignored files and open pull requests included, as [§3](#3-gates) says. A gate that fails keeps the worktree, as `Kept` with its reason. A process in the worktree (gate 6) keeps it as `Kept` with `Reason::InUse`, so launches are allowed there, and the next sweep tries again. This last recheck before `Removing` needs the repository's last complete listing of open pull requests, `repositories.open_pulls_began_at`, to have begun at most 5 minutes earlier, or takes a fresh complete listing first; if that fails, the worktree is kept. An empty list with a fresh time means no open pull request.
3. **Record `Removing`,** with the path, the head, the branch and the ignored entries that will go. `Removing` is set only here, right before Git runs.

   The transaction that records it refuses if a launch has opened in that folder since the gate check, keeping the worktree, and the transaction that opens a launch refuses on `Removing`. The store serializes both, so a removal and a new session never meet.
4. Run `git worktree remove <path>`, without `--force`, so Git checks once more. If Git refuses with the worktree intact, Git still listing it and its `.git` file in place, the removal is `Kept` with `Reason::GitRefused` and Git's message.

   If Git fails after deleting part of it, TJ restores it right away, in the same run. It brings back only the tracked files Git removed, at the journalled head, repairs the worktree's Git link if it is gone, and deletes nothing. Then it records `Kept` with `Reason::GitRefused`.

   A worktree kept as `GitRefused` is ordinary: launches and `tj recover` are allowed there. A later removal goes through every gate again, and backs off, doubling from the sweep interval up to a day.

   `Stuck` exists only while that restore hasn't succeeded, because it failed or TJ was cut off. Each sweep retries the restore, never the removal, and launches are refused until it succeeds; `tj recover <session id>` runs the same restore first instead of waiting.

   No gate applies to a restore, because it deletes nothing, so a hand-made worktree with no session is restored too. A folder gone that Git no longer lists records `Removed`. `tj status` shows which command clears it.
5. Once the worktree is gone, TJ deletes the local branch if it still exists and its tip is in the merge, the merged head or an ancestor of it, or for an unused worktree in the default branch; for a recreated worktree with no new work, only if its tip is still the journalled head it was recreated at; once it has new work, the ordinary rule above applies.

   It runs `git update-ref -d refs/heads/<branch> <tip>` with the tip it just read, so Git deletes the branch only if nothing moved it since, and then `git config --remove-section branch.<branch>` if that section exists, so a later branch of the same name inherits no upstream.

   First TJ checks that no other worktree has the branch checked out. It never deletes the default branch, nor a branch a GitHub ruleset protects, the repository's way of naming a branch as persistent. A branch already gone, deleted by an agent as `dev:pull-requests` says, is fine.

   A branch holding commits the merge lacks is kept, and the record says why. For a worktree recreated after a merged removal, the merge in step 1 is the one its first removal proved, which that removal's record keeps. One recreated after an unused removal has no merge: step 1 saves the commits the default branch doesn't reach.
6. Record `Removed`, with what happened to the branch, only once the folder is gone and Git no longer lists the worktree. An empty folder left behind is not removed. `tj status` then says removed, and lists a branch it kept, with its reason, as a remainder, not as pending.

- **While removing,** a worktree in `Removing` isn't read for work, and no launch may begin there, nor in one kept as `Stuck`, whose restore hasn't succeeded. A worktree kept for any other reason, such as changed files, a process in it or Git refusing to remove it intact, takes a launch.
- **Never by hand:** TJ never deletes files itself, and never runs `git worktree prune`, which acts on every worktree of the repository ✔ by the reviewer.

### 4.1 A removal cut off

2j's stage designs and reviews how these hold:

- A removal cut off at any point is finished or kept safely at the next start.
- Every gate is checked again right before Git deletes anything, so nothing written meanwhile is lost.
- A removal that Git had finished is completed: its branch step and `Removed`.
- A worktree Git partly deleted is restored in place, by the same run, the next sweep or `tj recover <session id>`, and any later removal of it checks every gate again.

---

## 5. Kept worktrees

Each is recorded with its reason: changes, a hidden file, an ignored file, a process and its name, an open pull request, a lock, a hold, Git refusing, a stuck removal, a location TJ doesn't own. `tj status` lists them until they go. A kept worktree is shown, not reported again and again.
