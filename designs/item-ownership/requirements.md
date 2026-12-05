# Requirements: an item's work stays in the tab that owns it

| Fact | Value |
| --- | --- |
| Status | Proposed, 5 Dec 2026, for the lines changed since Tommy accepted the page on 4 Dec 2026, in a comment on [#266](https://github.com/tjentic/tjentic/pull/266); the rest stands as he accepted it. He decided its substance on 3 Dec 2026, relayed by the coordinating tab: drop `--successor`, one item per tab, confined subagents, the rule text replaced by TJ's refusals, and one vision row. On 4 Dec 2026 he decided that a tab binds one item in its life, which requirement 1 and done-when 14 say, that TJ keeps his own Codex approval settings, which done-when 4 says, and answered the open question on release. The changed lines, proposed on [#266](https://github.com/tjentic/tjentic/pull/266): requirements 4 and 5 and done-when 5 follow the person's own approval settings, as done-when 4 does since his O15 answer, done-when 10 names the session markers, and done-when 12 covers a tab with no item. |
| Level | Full: B1 no, B2, B3 and B5 yes ([blast radius](#7-blast-radius-and-level)) |
| Item | [#265](https://github.com/tjentic/tjentic/issues/265), which also covers [#260](https://github.com/tjentic/tjentic/issues/260) |
| Design | [The item ownership design](design.md) |

### In 30 seconds

- A tab owns one item. A subagent only does part of that item, such as investigation the tab directly needs. Separate work goes to a tab of its own. A full context is compacted in its tab and never moves to a new one.
- Tommy's test for separate work, 3 Dec 2026: "if its investigation work that YOURE GONNA directly need, then it should obviously be a subagent ... if its something id look into to get feedback on, approve, and watch it implement, then its genuinely truly seperate independent work, then yes its a handoff".
- This is an invariant TJ enforces, not instruction text. Tommy rejects writing it into any `AGENTS.md`.
- Tabs mostly work independently. When they need to sync, which should be rare, they send each other short TJ messages, such as "I'm done with this PR" (Tommy, 3 Dec 2026).

---

## 1. The problem

| When | What happened |
| --- | --- |
| 29 Nov 2026 | A main conversation read files across several repositories itself, after the instructions said to use subagents, and filled its context ([D6](../core.md#decisions-before-building)). |
| 2 Dec 2026 | The session that owned [#150](https://github.com/tjentic/tjentic/issues/150) handed its own design revision to a new tab, then carried on with unrelated work in the old one: Renovate pins, a lanes fix and a Rust standards handoff. Two tabs looked like #150's owner. |
| 3 Dec 2026 | The session that owned #187 filed #252, #255, #257, #258 and #259 in 24 hours and handed off none of them. It ran until Claude compacted it automatically ([#260](https://github.com/tjentic/tjentic/issues/260)). |

Every rule against this is text an agent has to remember, and TJ's own refusal recommended `--successor`, which moved an owned item to a new tab. A tab started with `tj claude` owns nothing, so no ownership check applies to it, and native subagents run outside TJ.

---

## 2. Who it's for

- **The person running TJ**, Tommy today, who reviews and watches each piece of separate work in its own tab.
- **Agents in TJ sessions**, which get a refusal naming the right route when they take the wrong one.
- **Other contributors' repositories**, which get the same behaviour without writing instructions.

---

## 3. Requirements

| # | Requirement |
| --- | --- |
| 1 | A tab's session owns at most one item in its life, and an item has at most one owning tab. TJ knows a tab's item from the moment the tab has one. New work after a tab's item closes goes to a new tab (Tommy, 4 Dec 2026). |
| 2 | No command, option or tool moves an item from its tab to another. A closed tab's item continues when that tab's session resumes. Only a person, never an agent, releases an item from a tab whose session can't be resumed. |
| 3 | When a tab's context fills, it is compacted in the same tab. The tab's item and the repository's standards are in front of the model after every compaction. |
| 4 | A subagent works only on part of its tab's item. It may read anywhere, but writes only to that item's worktree and the folders its tools need, never to another item's worktree or repository unless the person's own approval settings let that write through. It creates no tracker item, pull request, handoff or further subagent. |
| 5 | Separate work goes to a tab of its own. Separate work is work the person reviews, approves and watches being built; work the owned item can merge without; work with its own tracker item; or work in another repository. Where TJ can tell that a tab or subagent is doing separate work itself, it stops it at that call: it refuses and names the handoff, or, where the client's sandbox blocks a write, the write fails or goes to the person's own approval settings. |
| 6 | Each tracker item a tab files is either that tab's own item or separate work, and the tab says which. A tab that already owns a tracked item files only separate work, which is handed off or left filed. |
| 7 | Each subagent and each handoff shows which item it belongs to: in its receipt, in `tj status` and in its own view. `tj status` also lists items a tab filed and nobody has picked up. |
| 8 | All of this holds in a repository with no instruction files and no plugins beyond those TJ requires. TJ's prompts carry no delegation policy, only the facts and tools a session needs. |
| 9 | Each refusal TJ writes says what happened and what to do instead: a subagent, a handoff, compaction or resuming a tab. An option TJ no longer has is refused as unknown. Where a client's sandbox blocks a write, TJ adds what to do instead where the client lets it, and records the gap where it can't. |
| 10 | Tabs work independently. When one tab needs another to know something, such as that a pull request it waits on has merged, it sends that tab a short TJ message. The message reaches the recipient at its next turn, even if its tab was closed and resumed later. Messages stay rare and short: anything longer belongs in a handoff or on the tracker item. Source: Tommy, 3 Dec 2026, relayed by the coordinating tab. |

---

## 4. Non-goals

- Deciding when to delegate: whether a part of the item goes to a subagent or the tab does it itself. That is decision D6, designed in [#105](https://github.com/tjentic/tjentic/issues/105).
- Judging whether work in the same repository and worktree could merge without the item. TJ can't observe that, so it stays the agent's call, made visible by requirement 7.
- Reading a session's context use, or handing off before compaction. That was #260's first proposal, which Tommy's decision supersedes.
- The clients' memory features: the [vision's open question](../../VISION.md#8-open-questions) on them owns that.

---

## 5. Constraints

- No hooks or other workarounds inside a client ([vision](../../VISION.md#6-what-tj-never-does)). TJ confines writes only through each client's sandbox and permissions, and records what gets past them, such as `gh api`, with its next step.
- The Python `tj` shares one store with the Rust core until [core step 8](../core.md#68-step-8-cutover-to-one-tj), and a rule in that store must not break the Python handoff. New behaviour goes into the Rust core unless Tommy asks for a Python change, as he did for step 1.
- Claude's own screen accepts no outside control until [core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation).
- Agents share Tommy's `gh` login and user account, so TJ can't tell his shell from an agent's by its terminal.
- It works on Linux and Windows.

---

## 6. Done when

1. A handoff of an item a session owns, from that session or from a shell, is refused, and the refusal offers no route that moves the item.
2. `tj handoff --successor` is refused, and no offer moves an item a session already owned, including one an older build saved.
3. A tab whose context passes the client's limit is compacted in that tab. Its first request afterwards still carries the standards and names the tab's item.
4. On Codex, a tab's own write to another repository changes nothing unless the person's own approval settings, which TJ keeps, let them approve it; under Tommy's, which never ask, it fails. The agent is told how to hand it off, or the plan records that the client gives TJ no way to, while its commit, a build from a cold cache and `tj handoff` still work.
5. A subagent can read another worktree or repository, but the subagent's write there changes nothing unless the person's own approval settings let it through. Its commit and a cold-cache build in its own worktree still work.
6. A subagent has no tool that creates an item, a pull request, a handoff or a subagent. Its `gh issue create`, `gh pr create` and their `new` aliases, `tj handoff`, `tj item create` and `tj workflow run` are refused, alone or inside a compound command.
7. A `create_item` that files separate work leaves it unowned. The filing tab's later pull-request wait, merge, reference or workflow run for it is refused, whether that tab owns nothing or an untracked item; `tj status` lists it until a tab takes it, and a handoff from the filing tab gives it a tab.
8. A tab whose item is untracked can file or name that item's tracker reference, and still owns one item.
9. A pull-request wait or merge is refused when its pull request closes another tab's item, one this tab filed as separate or one an open handoff offers to another tab, or was built in a worktree only another tab's item uses. From a tab whose item is tracked, it is also refused when it closes any issue besides that item's; from any other tab, when it closes issues of more than one item. A tab whose item is untracked is also refused one that closes an issue another tab filed as separate. A step's pull request that closes nothing still merges.
10. From an agent's shell that removed its session markers, a handoff whose `--from` names another session, or that moves an owned item, is refused, also when `tj` starts through another process manager.
11. Cases 1 to 9 pass in a disposable repository with no `AGENTS.md`, no `CLAUDE.md` and only the plugins TJ requires, none of which carries delegation policy, and no request TJ sends carries any.
12. Every subagent's and handoff's receipt, `tj status` row and view title names its item, or, for a subagent of a tab that owns nothing, says the tab has none yet.
13. A tab sends the tab that owns another item a one-line message naming a pull request. The recipient sees it at its next turn, with the sender's item and the pull request's full link, including after its closed tab is resumed. A longer message is refused, naming the handoff and the tracker item, and a subagent has no way to send one.
14. A tab whose item has closed is refused a second binding, and the refusal names a new tab for new work.

---

## 7. Blast radius and level

Full: B5, since it changes TJ's gates and what an agent may write; B3, since it changes the ownership rule in the store both `tj` programs read; B2, since it removes `--successor`, which running sessions' hints use; and B1 no, since a revert doesn't bring back the replaced database, only its `.vN.bak` copy does. The vision's floor also makes a change to TJ's gates at least full.

---

## 8. Links

- [#265](https://github.com/tjentic/tjentic/issues/265), with [#260](https://github.com/tjentic/tjentic/issues/260) folded in; the vision's principle row on an item's tab, added in [#269](https://github.com/tjentic/tjentic/pull/269)
- The core design's [lanes and delegation](../core.md#35-lanes-and-delegation) and [step 2e messages](../core.md#step-2e-messages), which this builds on
- [#105](https://github.com/tjentic/tjentic/issues/105), when TJ delegates; [#179](https://github.com/tjentic/tjentic/issues/179), worktrees and orphaned items; [#150](https://github.com/tjentic/tjentic/issues/150) and [#173](https://github.com/tjentic/tjentic/issues/173), the handoff refusals so far

---

## 9. Open questions

- [x] **Releasing an item whose tab can't be resumed** (Tommy, 4 Dec 2026). An agent's shell can get a terminal with `script` or a pseudo-terminal, so a typed confirmation doesn't prove a person. Answered with the core design's open question [review before ready](../core.md#7-open-questions), which asks how `tj approve` knows its caller is a person. The plan records the gap until then.
