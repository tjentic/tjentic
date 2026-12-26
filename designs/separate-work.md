# Brief: TJ tells a conversation when it starts separate work

| Fact | Value |
| --- | --- |
| Status | Proposed, 24 Dec 2026 |
| Level | Brief: a new notice in every Claude session. It refuses nothing and stores nothing, and `git revert` undoes it. |
| Work item | [#260](https://github.com/tjentic/tjentic/issues/260) |
| Serves | The vision's [principle](../VISION.md#3-principles) that a tab's own conversation holds one item's work, and decision [D6](core.md#decisions-before-building), when TJ decides to delegate |

## Requirements

The session of 23 and 24 Dec 2026 knew the rule and still did separate work in its own conversation, twice, until Tommy noticed. A rule the agent must remember is no fix.

1. When a session's own conversation starts work outside its own, TJ tells it within one tool call what it saw and where that work goes: a subagent, or `tj handoff`. Nobody has to notice or ask.
2. Outside means: a change in another repository; a second branch in its own; three commands against another repository since it last delegated; and holding 300,000 tokens, then each 100,000 more.
3. Work on the session's own branch in its own repository draws nothing, and neither does anything a subagent does.
4. No hook, nothing typed into the client, no new text at a session's start and no store change. It works in a repository that selects no plugin.
5. It is measured on real sessions, with false alarms counted as well as misses.

## Approach

- **A second monitor.** TJ's monitor plugin already runs `tj watch` beside every Claude session. It gains a second command, `tj drift`, which needs neither the store nor the runtime, so a store fault can't silence it.
- **It reads the conversation Claude records.** `tj drift` finds the calling session's transcript and reads the main conversation's tool calls and token counts. It replays what is already there without printing, to learn the session's branches, then follows the file and prints one line of JSON per notice. A subagent's calls are recorded elsewhere, so delegated work never counts.
- **The rules are pure code** in `domain::drift`: a `Course` holds the session's repository, its branches and its counts, and `observe` takes each `Step` and returns the notices. A change is `git commit`, `push`, a new branch or worktree, or `gh pr create`. Which repository a command addresses comes from its folder, `git -C`, `cd`, `gh --repo`, `gh api repos/…` and the paths it names. After a notice, the next one about another repository waits for ten more such commands or a delegation.
- **Why a notice, not a refusal.** Claude's own screen offers no veto without a hook. Its settings can't tell the main conversation from a subagent, and its block on writes outside the folder covers file tools only: the real session made 214 of 236 calls through the shell and none through a file tool. So the refusal waits for TJ's Claude driver (core steps 6, 7 and 9), which applies the same rules before a call runs. Codex waits for step 3: TJ sees nothing of a live Codex turn today.

## Rust checklist

- **Modules:** `domain::drift` owns the rules, and `domain::drift::reading` how a shell command is read. `history::claude::recording` reads a conversation as Claude records it. `worktree::clones` finds the clone that holds a path. `cli::drift` is the command.
- **Types:** `drift::Course` is the state, fed a `Step` whose `Action` is a tool call or a token count, and returns each `Notice`, which may carry a `Change`. `drift::Repository` is a clone with its names on GitHub. None has an invariant to check, so none has a fallible constructor.
- **Ports:** `drift::ports::Repositories` stands for Git and the file system. `worktree::Clones` implements it, and unit tests use one held in memory.
- **Wire types:** `recording` owns the transcript's entry types and turns each into a `Step` at the edge. No domain type derives serde.
- **Errors:** opening and reading a transcript return `history::claude::ReadError`. A line that isn't a whole, valid entry is skipped.
- **Dependencies:** `normalize-path` resolves `..` in a path that may not exist: `std`'s equivalent is unstable, and `path-clean` was last released in 2023. `shlex`, already a dependency, splits a command into words.
- **Unchanged:** one crate, no storage, no entity or event, and no toolchain change.

## Measured, 24 Dec 2026

| Real session | Tool calls | Notices | Reading |
| --- | --- | --- | --- |
| 23 and 24 Dec, the #260 case | 236 | 9 | Both cases Tommy caught by hand, one ten minutes before he did. Four more nobody caught: changes in two other repositories and an investigation of a third. Two on size. One on a second feature Tommy had given that session. |
| The #627 session, own work only | 62 | 0 | No false alarm |
| The session that built this | 39 | 0 | No false alarm |

Tests: the rules as unit tests on the real commands, replays of two recorded conversations through the built `tj`, a conversation followed while it is written, the monitor plugin's two commands, and a native case where the pinned Claude's own screen gives the model a notice. The 29 Nov, 3 Dec and 5 Dec sessions are no longer on disk, so their cases are written from their descriptions.

## Open questions

- [ ] **A session given two features.** (owner: Tommy) TJ can't see what you typed, so it calls the second branch separate work, as the vision says. *Recommendation:* keep it; the notice costs one line, and that session filled its context twice.
- [ ] **Compacting earlier.** (owner: Tommy) Claude can be started with a smaller compaction size. *Recommendation:* leave Claude's default until you name a size; TJ only says when a conversation is large.
