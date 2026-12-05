# Requirements: a merged session ends itself and its worktree goes

| Fact | Value |
| --- | --- |
| Status | Proposed, 5 Dec 2026, for Tommy to accept with [#151](https://github.com/tjentic/tjentic/pull/151), before the [design](design.md) |
| Level | Full: removing a worktree deletes what `git revert` can't bring back, and it changes the structure of the Rust core and the store |
| Item | [#150](https://github.com/tjentic/tjentic/issues/150) |
| Serves | The [vision](../../VISION.md): [the experience](../../VISION.md#2-the-experience), where `tj claude` or `tj codex` is the only thing you start by hand; the principles that [a mistake TJ could prevent is a TJ gap](../../VISION.md#3-principles) and that stopping processes is TJ's harness, not a standard's; and [who owns what](../../VISION.md#4-who-owns-what), where TJ owns sessions |
| Scope | The first version of the session lifecycle, which Tommy put, as `tj finish`, straight after the [Rust-only switch](../rust-only/design.md) on 5 Dec 2026. The rest of #151 is [later stages](design.md#7-later-stages). |

### In 30 seconds

- When a session's pull request merges, TJ ends that session between turns, its tab closes, and its worktree goes once nothing in it is work.
- Nothing is removed until Tommy has seen what will be, and a bad build can be rolled back without losing a worktree.
- Any doubt keeps: a client mid-turn isn't ended, a tab TJ can't identify isn't closed, and a worktree with any unknown fact stays.

---

## 1. Problem

- Nothing ends a finished session or removes its worktree. About 40 worktrees had piled up by 1 Dec 2026, each removed by hand.
- TJ Agents asked agents to close themselves and clean up, through hooks and skills.
- It failed in twenty ways, recorded in the [full design's cases](https://github.com/tjentic/tjentic/blob/9160b1a/designs/session-lifecycle/cases.md#1-tj-agents-failures-as-acceptance-cases): sessions closed mid-report, "done" reported with the folder still there, a late cleaner removing a worktree after a failure.

---

## 2. Who it's for

- **Tommy**, who runs many sessions at once and shouldn't clean up after them.
- **Agents working through TJ**, which shouldn't be asked to close themselves or remove their worktree.

---

## 3. Goals

- A session whose own pull request merged into the default branch, with nothing of its work left, is ended by TJ, with no agent turn and nothing asked of the agent.
- Its tab closes because TJ's program in it exits.
- Its worktree goes once Git and GitHub prove nothing in it is work, never on a session's word.

---

## 4. Non-goals

- Reopening sessions by work or tab (`tj recover`'s new forms), recreating a removed worktree for you, `tj finish` as a command, `--abandon`, tracker items and a judged finish: [later stages](design.md#7-later-stages).
- Sessions and worktrees outside `.worktrees/`.
- Deleting branches, local or remote.
- Keeping an unsent draft in a tab out of sight: TJ can't see what you typed until the drivers draw the composer.

---

## 5. Constraints

- Rust only, on the switch's crate, `store.sqlite3` and runtime. No client hooks, nothing injected into a client, no bot identity.
- Never end a client mid-turn. Never close a tab TJ can't identify. Never remove a worktree when any fact it needs is unknown: unknown keeps the worktree.
- Tommy's guarantees, 4 Dec 2026: nothing is removed until Tommy has seen what will be; a bad build can be rolled back without losing a worktree.

---

## 6. Done when

Each line is checked by at least one [acceptance case](design.md#5-tests), which names it.

- **D1:** a session TJ launched in a worktree under `.worktrees/` is recorded finished when its own pull requests have merged into the default branch and nothing of its work is left, and only then.
- **D2:** a finished session is ended only between turns, never while its tab is in front of you, and never once a turn has begun after the finish; its tab closes because TJ's program exited.
- **D3:** a worktree is removed only when every gate holds, checked again just before Git runs; doubt keeps it, with the reason shown.
- **D4:** nothing is removed in a repository until Tommy has seen its preview and confirmed it, and no agent can confirm for him.
- **D5:** after any removal, rolling back to an earlier build, or a store reset, loses no worktree and no record needed to recreate it.

---

## 7. Open questions

- [ ] **Turn boundaries from each client's transcript** (owner: the ending step's builder): can TJ prove from Claude's and Codex's own transcripts that a turn ended? A client it can't prove this for isn't ended by TJ. The [design](design.md#8-open-questions) has the detail.
