# Requirements: a merged session ends itself and its worktree goes

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026 |
| Work item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Design | [design.md](design.md) |
| Level | Full: removing a worktree deletes what `git revert` can't bring back, and TJ's store gains tables in every installation ([section 7](#7-blast-radius-and-level)) |

### In 30 seconds

- When a session's pull request merges, TJ ends that session between turns, its tab closes, and its worktree goes once nothing in it is work.
- Nothing is removed until Tommy has seen what will be, and going back to an earlier build loses no worktree.
- Any doubt keeps: a client mid-turn isn't ended, a tab TJ can't identify isn't closed, and a worktree with anything unknown stays.

---

## 1. The problem

- Nothing ends a finished session or removes its worktree. About 40 worktrees had piled up by 1 Dec 2026, each removed by hand.
- TJ Agents asked agents to close themselves and clean up. Sessions closed mid-report, said "done" with the folder still there, and a late cleaner removed a worktree after a failure.

**Who it's for:** Tommy, who runs many sessions at once and shouldn't clean up after them; and agents working through TJ, which shouldn't be asked to close themselves.

---

## 2. Goals

1. A session whose own pull request merged into the default branch, with nothing of its work left, is ended by TJ. No agent turn is needed and nothing is asked of the agent.
2. Its tab closes because TJ's program in it exits.
3. Its worktree goes once Git and GitHub prove nothing in it is work, never on a session's word.

---

## 3. Non-goals

- A `tj finish` command, `--abandon`, moving tracker items, and finishing by a model's judgement. [#150](https://github.com/tjentic/tjentic/issues/150) keeps them for later.
- Reopening sessions by work or by tab, and recreating a removed worktree for you.
- Worktrees outside the repository's `.worktrees/` folder.
- Deleting branches, local or remote.
- Keeping an unsent draft in a tab out of sight: TJ can't see what you typed until its drivers draw the composer.

---

## 4. Constraints

- No client hooks, nothing injected into a client, no bot identity ([what TJ never does](../../VISION.md#6-what-tj-never-does)).
- Never end a client mid-turn. Never close a tab TJ can't identify. Never remove a worktree when any fact about it is unknown.
- Tommy's two guarantees, 4 Dec 2026: nothing is removed until he has seen what will be, and a bad build can be rolled back without losing a worktree.
- Works wherever `tj` runs; outside Kitty, sessions stay open and keep their worktrees.

---

## 5. Done when

Each line is checked by an [acceptance case](design.md#6-tests).

- **D1:** a session TJ launched in a worktree under `.worktrees/` is recorded finished when its own pull requests have merged into the default branch and nothing of its work is left, and only then.
- **D2:** a finished session is ended only between turns, never while its tab is in front of you, and never once a new turn has begun; its tab closes because TJ's program exited.
- **D3:** a worktree is removed only when every check holds, run again just before Git removes it; doubt keeps it, and `tj worktrees` shows why.
- **D4:** nothing is removed in a repository until Tommy has seen its preview and confirmed it, and no agent can confirm for him.
- **D5:** after any removal, rolling back to an earlier build or a store reset loses no worktree and nothing needed to recreate it.

---

## 6. Links

- Serves the vision's [experience](../../VISION.md#2-the-experience), where `tj claude` or `tj codex` is all you start by hand, and the [principle](../../VISION.md#3-principles) that a mistake TJ could prevent is a TJ gap.
- Builds on how TJ ends a session's [process groups](../../docs/architecture/README.md#process-groups) and [when the store is reset](../../docs/sessions/README.md#when-the-store-is-reset).

---

## 7. Blast radius and level

**Full.** It deletes folders that `git revert` can't bring back (reversibility), it ends running clients (control), and it runs in every repository that uses TJ (reach).

---

## 8. Open questions

- [ ] **Can each client's transcript prove a turn ended?** (owner: whoever builds it, as its first step) A client it can't prove this for isn't ended by TJ. The [design's open questions](design.md#8-open-questions) have the detail.
