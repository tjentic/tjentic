# Requirements: an item's work stays in the tab that owns it

| Fact | Value |
| --- | --- |
| Status | Proposed 3 Dec 2026. Tommy decided its substance that day, relayed by the coordinating tab: drop `--successor`, one item per tab, confined subagents, the rule text replaced by TJ's refusals, and one vision row. This page awaits his acceptance. |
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

Every rule against this is text an agent has to remember: Tommy's own `AGENTS.md`, this repository's `AGENTS.md`, the `agent:lanes` task and the hints TJ adds to each session. TJ's own refusal recommended `--successor`, which moved an owned item to a new tab whenever the agent said its context was spent. TJ records an owner only for an accepted handoff, a `tj workflow run` or a pull-request wait. A tab started with `tj claude` owns nothing, so no ownership check applies to it. Native subagents run outside TJ, and Claude Code's own Agent tool invites side quests.

---

## 2. Who it's for

- **The person running TJ**, Tommy today, who reviews, approves and watches each piece of separate work in a tab of its own, and needs to see which tab is doing what.
- **Agents in TJ sessions**, in any repository, which get a refusal that names the right route at the moment they take the wrong one.
- **Other contributors' repositories**, which get the same behaviour without writing any instructions.

---

## 3. Requirements

| # | Requirement |
| --- | --- |
| 1 | A tab owns at most one live item, and an item has at most one owning tab. TJ knows a tab's item from the moment the tab has one. |
| 2 | No command, option or tool moves an item from its tab to another. A closed tab's item continues when that tab's session resumes. Only a person, never an agent, releases an item from a tab whose session can't be resumed. |
| 3 | When a tab's context fills, it is compacted in the same tab. The tab's item and the repository's standards are in front of the model after every compaction. |
| 4 | A subagent works only on part of its tab's item. It may read anywhere, but writes only to that item's worktree and the folders its tools need, never to another item's worktree or repository. It creates no tracker item, pull request, handoff or further subagent. |
| 5 | Separate work goes to a tab of its own. Separate work is work the person reviews, approves and watches being built; work the owned item can merge without; work with its own tracker item; or work in another repository. Where TJ can tell that a tab or subagent is doing separate work itself, it stops it at that call: it refuses and names the handoff, or, where the client's sandbox blocks a write, the write fails or waits for the person. |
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

- No hooks or other workarounds inside a client: only launch options, each client's control protocol and TJ's own tools ([vision](../../VISION.md#6-what-tj-never-does)).
- The Python `tj` runs handoffs and shares one store with the Rust core until [core step 8](../core.md#68-step-8-cutover-to-one-tj). A rule in that store must not break the Python handoff. New behaviour goes into the Rust core, except where Tommy asks for a Python change, as he did for step 1.
- Claude's own screen accepts no outside control until [core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation), so there TJ can refuse only through launch options.
- Agents share Tommy's `gh` login and user account. `gh api` gets past any rule a client applies to `gh` commands, as it does for merging. TJ can't tell Tommy's shell from an agent's by its terminal.
- TJ confines writes only through each client's own sandbox and permissions. What gets past them, such as `gh api`, is a gap TJ records with its next step, not one it works around.
- It works on Linux and Windows.

---

## 6. Done when

1. A handoff of an item a session owns, from that session or from a shell, is refused, and the refusal offers no route that moves the item.
2. `tj handoff --successor` is refused, and no offer moves an item a session already owned, including one an older build saved.
3. A tab whose context passes the client's limit is compacted in that tab. Its first request afterwards still carries the standards and names the tab's item.
4. On Codex, a tab's own write to another repository changes nothing unless Tommy approves it in that tab, and no model approves it for him; the agent is told how to hand it off, or the plan records that the client gives TJ no way to, while its commit and a build from a cold cache still work, and `tj handoff` works or asks Tommy.
5. A subagent can read another worktree or repository, but the subagent's write there changes nothing unless a person approves it. Its commit and a cold-cache build in its own worktree still work.
6. A subagent has no tool that creates an item, a pull request, a handoff or a subagent. Its `gh issue create`, `gh pr create` and their `new` aliases, `tj handoff`, `tj item create` and `tj workflow run` are refused, alone or inside a compound command.
7. A `create_item` that files separate work leaves it unowned. The filing tab's later pull-request wait, merge, reference or workflow run for it is refused, whether that tab owns nothing or an untracked item; `tj status` lists it until a tab takes it, and a handoff from the filing tab gives it a tab.
8. A tab whose item is untracked can file or name that item's tracker reference, and still owns one item.
9. A pull-request wait or merge is refused when its pull request closes another tab's item, one this tab filed as separate or one an open handoff offers to another tab, or was built in a worktree only another tab's item uses. From a tab whose item is tracked, it is also refused when it closes any issue besides that item's; from any other tab, when it closes issues of more than one item. A tab whose item is untracked gives it an issue's reference only by a wait that names the item or a pull request built in the item's own worktree, which no other item uses. A step's pull request that closes nothing still merges.
10. From an agent's shell that removed its session variable, a new task whose text names the session's item is refused, and so is a handoff whose `--from` names another session, also when `tj` starts through another process manager.
11. Cases 1 to 9 pass in a disposable repository with no `AGENTS.md`, no `CLAUDE.md` and only the plugins TJ requires, none of which carries delegation policy, and no request TJ sends carries any.
12. Every subagent's and handoff's receipt, `tj status` row and view title names its item.
13. A tab sends the tab that owns another item a one-line message naming a pull request. The recipient sees it at its next turn, with the sender's item and the pull request's full link, including after its closed tab is resumed. A longer message is refused, naming the handoff and the tracker item, and a subagent has no way to send one.

---

## 7. Blast radius and level

Full, by these factors:

- **B5 control:** it changes TJ's gates for delegation, handoff and merging, and what an agent may write.
- **B3 shared data:** it changes the ownership rule in the store both `tj` programs read, and its schema change replaces that database.
- **B1 no:** a revert doesn't bring back the replaced database. Its `.vN.bak` copy does.
- **B2 dependents:** it removes `--successor`, which agents and running sessions' hints use.

The vision's floor also makes a change to TJ's gates at least full.

---

## 8. Links

- [#265](https://github.com/tjentic/tjentic/issues/265), and [#260](https://github.com/tjentic/tjentic/issues/260), folded into it
- The vision's principle row on an item's tab, added in step 1 ([#269](https://github.com/tjentic/tjentic/pull/269))
- The core design's [step 2e messages](../core.md#step-2e-messages), which tab messages are built on
- [#105](https://github.com/tjentic/tjentic/issues/105), when TJ delegates (D6); [#179](https://github.com/tjentic/tjentic/issues/179), an item whose owner closed and handoffs that share a worktree; [#150](https://github.com/tjentic/tjentic/issues/150), [#168](https://github.com/tjentic/tjentic/pull/168) and [#173](https://github.com/tjentic/tjentic/issues/173), the handoff refusals so far
- The core design's [lanes and delegation](../core.md#35-lanes-and-delegation), which this extends from which lane a subagent runs on to what it may touch

---

## 9. Open questions

- [ ] **Releasing an item whose tab can't be resumed** (owner: Tommy). An agent's shell can get a terminal with `script` or a pseudo-terminal, so a typed confirmation doesn't prove a person. *Recommendation:* answer it with the core design's open question [review before ready](../core.md#7-open-questions), which asks how `tj approve` knows its caller is a person, and record the gap in the plan until then.
