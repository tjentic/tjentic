# How TJ decides a session's work is finished

TJ records whether each session's work is finished, apart from whether its tab is open. `tj status` and `tj finish` decide it, as [See which sessions' work is finished](../sessions/README.md#see-which-sessions-work-is-finished) shows. This page explains how.

## When work finishes

A session has work once it starts a worktree under `.worktrees/`, commits in one, has a linked item or has a pull request of its own. Its work finishes when:

- its pull requests are all merged or closed, at least one merged, and nothing of its work is left anywhere else;
- with no pull request, each of its linked items is a GitHub issue of the repository that was seen open by a `status` after it was linked, and has closed since, and nothing is left. An issue linked when it was already closed, or that closed before any `status` saw it open, doesn't finish it until it is reopened and closed again. Every linked item counts: one TJ can't ask about, such as an Azure Boards work item, a plain URL or another repository's issue, keeps it unfinished by its items; or
- you declare it finished with `tj finish`, once nothing left in a worktree under `.worktrees/`, no open pull request, no fact TJ couldn't read and no running subagent holds it. What is left in a checkout outside `.worktrees/` is listed but doesn't hold it. Only `tj finish <session> --abandon`, from a shell outside every TJ session, finishes work that something holds.

A session opened with `--parent`, a subagent's own conversation, isn't one of an item's sessions, and neither is one opened with `--parent` that one, however deep: each belongs to the main session at the top of its line. A `--parent` naming a session TJ never recorded, as an earlier TJ allowed, ends the line there. Their linked items, the pull requests they watch and their launches count as the main session's: a launch of any of them after it finished has its work checked again. They give it work, hold it and finish it as its own do. `status` asks GitHub about them through the main session, records their items' states with it, and lists the items once it has finished. `tj finish` on a subagent's session refuses and names its main session, which is the one to finish.

When unfinished work has nothing left but no outcome holds, `status` says why and what to do: its pull requests closed without merging, its items aren't closed, closed before a look saw them open or can't be checked because they aren't GitHub issues of this repository, or it links nothing that could finish it. It names the command that declares it finished, `tj finish <host:session-id> --summary "…"`.

A pull request is a session's when `watch_pull_request` recorded it, or when its head carries a commit the session made in its worktree while it was the only session there, from a branch it had checked out there, that the pull request's base didn't already hold. For a merged pull request, the base is the first parent of its merge commit, which TJ fetches by its object name with the pull request's head, as it may have merged while TJ asked; if the remote won't give it, whether the pull request is the session's is unknown, which holds the session. A watched pull request or linked issue named by the repository's name before a rename is the repository's, as GitHub tells by its ID.

## What is left

Nothing is left when no pull request of the session's is open, every commit of its that a branch still reaches is merged, every worktree under `.worktrees/` where it was the last session to come has no changes and a merged `HEAD`, and, in a checkout outside `.worktrees/` such as your primary one, every commit it made there alone is on a remote and no change it made there alone is still there. A commit still counts once its checkout is removed, while a branch of the repository reaches it.

Changes count wherever the session ran, in any repository: uncommitted changes in another repository's checkout hold a session that a merge here would otherwise finish.

## Worktrees and who started them

TJ doesn't follow a worktree Git moved, as `git worktree move` does. A look finds the move when Git reads the worktree TJ recorded, by its Git folder, at another path: at the path a launch is in now, or, when its recorded path is empty, among the checkouts `git worktree list` gives. It then reads and records nothing more of that worktree, and what was done in it is unknown for every session that ran at either path, which `status` lists as "the worktree TJ read at … moved to …: declare its work finished with `tj finish`". Those sessions stay unfinished until you declare them. TJ keeps the path it recorded. Moving a worktree TJ made is rare, and unknowns hold. A worktree made again at the same path is a new worktree: the sessions of the old one were never in it. TJ tells it by when Git made its folder, or, on a file system that records no creation time such as NFS, by the folder's inode. The old one is gone, as if removed: what a session that stayed in it after its last snapshot did there is unknown, as below.

The session that started a worktree is the one whose launch was there first, once that launch's client runs. A launch that is opening hasn't started its client, so it starts nothing yet; a later snapshot or `status` decides. While the first launch runs without a session, as a new Codex session's does until its first conversation, no session has started the worktree yet; the session it binds to starts it. A subagent's launch starts a worktree for its parent session.

A launch that never bound a session, such as a new Codex session quit before it made a conversation, is no session's. A launch whose client never started, which ends `not-started`, was never there at all: no look reads its checkout for it, and it never counts as its session running again after a finish. Neither takes over the worktree it was in, nor starts it.

## Snapshots

TJ snapshots a checkout when a launch there starts, binds or ends, and at every `status`, recording its commits, the session that started it and its changes. At a start, Git reads the checkout before anything is written, and TJ records the snapshot with the launch, in one transaction, so a launcher stopped while Git reads leaves nothing behind. At a bind or an end, TJ records the launch first, then snapshots. Git has 10 seconds for its whole reading of a checkout, hashing every changed file in one process; past that, Git is stopped and the checkout is unknown for its sessions. A changed entry is known by its content: a file by its Git object name, a symbolic link by the text of its target, without following it, so a link that points nowhere isn't deleted, and an untracked repository inside the checkout by the name, kind, size and modification time of each of its files, its Git folder left out. A gitlink, a submodule or a repository staged inside the checkout, is a change while its repository is at another commit than the checkout's index records, known by that commit, read from its Git folder's files, and by its files as above, so a commit or an edit there changes it. TJ never runs Git in a repository inside a checkout, nor lets Git run its own status there, since its configuration, such as `core.fsmonitor`, could run any command; every Git command TJ runs sets `core.fsmonitor=false`. A snapshot that fails is written to `runtime.log` in TJ's state folder; the launch is recorded all the same.

While a launch that hasn't bound its session yet runs in a checkout, as a new Codex session's does until its terminal exits, no snapshot or look records anything of it: whose its work is can't be told. The first reading after it binds records what was done there.

A reading is recorded only if, as it is written, the launches in the checkout and their sessions' are as they were when it started, and no other reading of the checkout was recorded meanwhile. Otherwise it is dropped: its commits aren't credited to anyone, and the next snapshot or look reads the checkout again from where the last recorded reading ended. A look lists such a checkout as unknown for its sessions.

Removing a worktree loses nothing once every session that was in it has quit, since the snapshot at each ending recorded what it had done. A worktree removed while a session is still in it, such as by the session itself before it quits, leaves what that session did since the last snapshot unknown: `status` lists the worktree as gone for that session until you finish it. A checkout that is gone before TJ ever read it is unknown for all its sessions.

TJ dates the changes in a checkout outside `.worktrees/` by these snapshots. A change counts against a session only when the session was there alone, in one launch or launches one after another, from the snapshot before the one that first saw it until that one. A launch is there from its start up to its end, so one that ended at a snapshot isn't there after it. A change you make there while no session runs is yours.

A launch whose tab stopped without TJ recording an ending, as at a power cut, counts as still there until something shows it went: a later launch of its session, such as resuming it; a restart of the computer since it started, which TJ tells on Linux by the boot's ID and on macOS and Windows by the launch having started before the computer did; or its being from before schema version 8, whose old launcher records its ending. Until then, TJ dates no change in that checkout.

A launch credited to a parent session TJ has no record of is left out, and the look writes that to `runtime.log`. `sessions open` refuses such a parent.

## Unknown facts

Some facts leave the work unfinished as unknown, which `status` lists, because TJ can't prove that nothing is left:

- a checkout the session was in that Git can't read, in any repository, such as one with a broken `.git` file or configuration, one Git refuses as another user's, one Git took more than 10 seconds to read, or one removed, made again or moved as above;
- a checkout launches came to or left while the look read it, until the next look;
- a pull request GitHub has no record of, such as a mistyped watched number;
- a pull request, or a watched one, in another GitHub repository, and a commit in another repository that a branch still reaches, or whose repository is gone or can't be read. `status` asks GitHub about one repository;
- a branch, or a commit, with more pull requests than GitHub lists in one answer, 100, since one of them could be the session's, or the one that merged it.

An unknown fact never makes finished work unfinished. New work does: a commit, a change or a pull request a finished session gains after it finished. A pull request counts from when TJ recorded its evidence: the commits that link it, or, for a watched one, whose watch TJ records no time for, the session's start. TJ looks for new work once a launch of the session, or of its subagent, ran after it finished: one started after, or still running then, even if it has ended since. A session a merge finished is also checked for changes in its worktree, whatever runs.

## What a look asks GitHub

`status` reads each checkout a session ran in, then asks GitHub through your `gh` about the sessions of the current folder's repository, in requests of at most 50 questions each. `gh` runs in the checkout without `GIT_DIR`, `GH_REPO` or the other variables that would point it at another repository, as Git does. It fetches the remote whose URL, as Git resolves it with `insteadOf`, names the GitHub repository, `origin` first. A URL that names another GitHub repository counts as naming this one when GitHub says that name is this repository's, as after a rename: TJ asks GitHub for the ID of every such name, with those of the watched pull requests and linked issues, in one request and compares it with the repository's. A name GitHub has no record of or won't show is another repository's. When none does, as for an SSH host alias, it fetches the remote whose `HEAD` is set, else `origin`, else the only remote, never one whose URL names another GitHub repository. Without the remote's `HEAD`, it takes the default branch from GitHub.

It asks about finished work only when it is checked again, and about each issue linked to a session of the repository until a `status` sees it closed. It never asks about a commit already found merged: once GitHub shows a commit in a merged pull request whose head contains it, TJ records it merged. A fetch or a request to GitHub that takes more than 10 minutes is stopped, and nothing finishes. If GitHub can't be asked, nothing finishes.

Ctrl-C, `SIGTERM` or `SIGHUP` stops `status` or `finish`: TJ kills the `git` and `gh` it runs, each of which it also stops after 10 minutes, and records nothing more. What it recorded before stays, each part whole.

A look writes a session's result only when something it is recorded with changed: its work, its items' states or its pull requests. A look decides each session from what it read when it started. If anything it decided from changed while it waited on GitHub, such as a declaration, another look's result, a new link or a new launch of the session, that session's result is dropped and the next look decides again.

## Declaring work finished

`finish` records your declaration without checking anything left. It looks first, so the session's commits are its own before it finishes. If that look finds the session already finished, by its merge or its item, it says so and records that instead, without your summary. When the folder the session was last in is gone, it looks through the repository TJ recorded for it; when that is gone too, it says no look ran and why. The look asks about the session's items, and its subagents' sessions', whether or not it launched in the repository, as for a session `sessions link` recorded. Either way, it lists the session's open items, with its subagents' sessions', whose sessions have now all finished: those GitHub said are open, and those it gave no state of, such as another tracker's, or all of them when GitHub couldn't be asked or no look ran, when not recorded closed.

Both `status` and `finish` only record the outcome: the session keeps running, and its worktree stays.
