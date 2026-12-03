# Requirements: an item's work stays in the tab that owns it

| Fact | Value |
| --- | --- |
| Status | Proposed. Tommy decided its substance on 3 Dec 2026, relayed by the coordinating tab: drop `--successor`, one item per tab, confined subagents, the rule text replaced by TJ's refusals, and one vision row. This page awaits his acceptance. |
| Level | Full: it changes TJ's delegation and handoff gates, the store's ownership rule that installed builds depend on, and what an agent may do. The [vision](../../VISION.md#5-how-work-happens) makes any change to TJ's gates at least full. |
| Item | [#265](https://github.com/tjentic/tjentic/issues/265), which also covers [#260](https://github.com/tjentic/tjentic/issues/260) |
| Design | [The item ownership design](design.md) |

### In 30 seconds

- A tab owns one item. A subagent only does part of that item: investigation the tab directly needs. Separate work goes to a tab of its own. A full context is compacted in its tab and never moves to a new one.
- Tommy's test for separate work, 3 Dec 2026: "if its investigation work that YOURE GONNA directly need, then it should obviously be a subagent ... if its something id look into to get feedback on, approve, and watch it implement, then its genuinely truly seperate independent work, then yes its a handoff".
- This is an invariant TJ enforces, not instruction text. Tommy rejects writing it into any `AGENTS.md`.

---

## 1. The problem

| When | What happened |
| --- | --- |
| 29 Nov 2026 | A main conversation read files across several repositories itself, after the instructions said to use subagents, and filled its context ([D6](../core.md#decisions-before-building)). |
| 2 Dec 2026 | The session that owned [#150](https://github.com/tjentic/tjentic/issues/150) handed its own design revision to a new tab, then carried on with unrelated work in the old one: Renovate pins, a lanes fix and a Rust standards handoff. Two tabs looked like #150's owner. |
| 3 Dec 2026 | The session that owned #187 filed #252, #255, #257, #258 and #259 in 24 hours and handed off none of them. It ran until Claude compacted it automatically ([#260](https://github.com/tjentic/tjentic/issues/260)). |

Every rule against this today is text an agent has to remember: Tommy's own `AGENTS.md`, this repository's `AGENTS.md`, the `agent:lanes` task and the hints TJ adds to each session. TJ's own refusal text recommended `--successor`, which moved an owned item to a new tab whenever the agent said its context was spent. TJ records an owner only for an accepted handoff, a `tj workflow run` or a pull-request wait, so a tab started with `tj claude` owns nothing and no ownership check applies to it. Native subagents run outside TJ, and Claude Code's own Agent tool invites side quests.

## 2. Who it's for

- **Tommy**, who reviews, approves and watches each piece of separate work in a tab of its own, and needs to see which tab is doing what.
- **Agents in TJ sessions**, in any repository, which get a refusal that names the right route at the moment they take the wrong one.
- **Other contributors' repositories**, which get the same behaviour without writing any instructions.

## 3. Requirements

| # | Requirement |
| --- | --- |
| 1 | A tab owns at most one live item, and an item has at most one owning tab. TJ knows a tab's item from the moment the tab has one. |
| 2 | No command, option or tool moves an item from its tab to another. A closed tab's item continues when that tab's session resumes. Only Tommy releases an item from a tab whose session can't be resumed. |
| 3 | When a tab's context fills, it is compacted in the same tab. The tab's item and the repository's standards are in front of the model after every compaction. |
| 4 | A subagent works only on part of its tab's item: in that item's repository and worktree. It creates no tracker item, pull request, handoff or further subagent. |
| 5 | Separate work goes to a tab of its own. Separate work is: work Tommy reviews, approves and watches being built; work the owned item can merge without; work with its own tracker item; and work in another repository. Where TJ can tell that a tab or subagent is doing separate work itself, it refuses at that call and names the handoff. |
| 6 | A tracker item created from a tab that owns an item isn't that tab's work: it is handed off or left filed. The one exception is a tab whose item has no tracker reference yet, which may file that item's own reference. |
| 7 | Each subagent and each handoff shows which item it belongs to: in its receipt, in `tj status` and in its own view. `tj status` also lists items a tab filed and nobody has picked up. |
| 8 | All of this holds in a repository with no instruction files and no plugins. TJ's prompts carry no delegation policy, only the facts and tools a session needs. |
| 9 | Each refusal says what happened and what to do instead: a subagent, a handoff, compaction or resuming a tab. |

## 4. Non-goals

- Deciding when to delegate, that is, whether a part of the item goes to a subagent or the tab does it itself. That is decision D6, designed in [#105](https://github.com/tjentic/tjentic/issues/105).
- Judging whether work in the same repository and worktree could merge without the item. TJ can't observe that, so it stays the agent's call, made visible by requirement 7.
- Reading a session's context use, or handing off before compaction. That was #260's first proposal, which Tommy's decision supersedes.
- Turning Claude's memory off. It stays on, for temporary notes only (Tommy, via #260).

## 5. Constraints

- No hooks or other workarounds inside a client: only launch options, each client's control protocol and TJ's own tools ([vision](../../VISION.md#6-what-tj-never-does)).
- The Python `tj` runs handoffs until [core step 8](../core.md#68-step-8-cutover-to-one-tj). New behaviour goes into the Rust core, except where Tommy asks for a Python change, as he did for step 1.
- Claude's own screen accepts no outside control until [core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation), so there TJ can refuse only through launch options.
- Agents share Tommy's `gh` login, so `gh api` gets past any rule a client applies to `gh` commands, as it does for merging.
- It works on Linux and Windows.

## 6. Done when

1. A session's handoff of its own item is refused, and the refusal offers no route that moves the item.
2. `tj handoff --successor` is refused, and nothing hands an item to a successor.
3. A tab whose context passes the client's limit is compacted in that tab. Its first request afterwards still carries the standards and names the tab's item.
4. In a tab that owns a tjentic item, delegating a change to another repository is refused, naming the handoff, and no subagent starts.
5. A subagent's write outside its tab's worktree is refused by the client, and nothing changes on disk.
6. A subagent has no tool that creates an item, a pull request, a handoff or a subagent, and its `gh issue create`, `gh pr create` and `tj handoff` are refused.
7. A `create_item` from a tab that owns a tracked item files the new item as separate work. That tab's later pull-request wait or merge for it is refused, and `tj status` lists it until a tab takes it.
8. A `create_item` from a tab whose item is untracked can name that item instead, and the tab keeps one item.
9. A pull-request wait or merge for a pull request that isn't the tab's item is refused.
10. `env -u CLAUDECODE tj handoff <own item>` from an agent's shell is refused.
11. Cases 1 to 9 pass in a disposable repository with no `AGENTS.md`, no `CLAUDE.md` and no plugins, and no request TJ sends carries delegation policy text.
12. Every subagent's and handoff's receipt, `tj status` row and view title names its item.

## 7. Blast radius and level

Full. It changes TJ's gates for delegation, handoff and merging (B5). It changes the store's ownership rule, which installed builds share, so a new schema replaces the database (B4). It removes `--successor`, which agents and running sessions' hints use (B2). The vision's floor makes a change to TJ's gates at least full.

## 8. Links

- [#265](https://github.com/tjentic/tjentic/issues/265), and [#260](https://github.com/tjentic/tjentic/issues/260), folded into it
- The vision's principle row on an item's tab, added in step 1
- [#105](https://github.com/tjentic/tjentic/issues/105), when TJ delegates (D6); [#179](https://github.com/tjentic/tjentic/issues/179), an item whose owner closed; [#150](https://github.com/tjentic/tjentic/issues/150), [#168](https://github.com/tjentic/tjentic/pull/168) and [#173](https://github.com/tjentic/tjentic/issues/173), the handoff refusals so far
- The core design's [lanes and delegation](../core.md#35-lanes-and-delegation), which this extends from which lane a subagent runs on to what it may touch

## 9. Open questions

- [ ] **Releasing an item whose tab can't be resumed** (owner: Tommy). TJ can't yet tell Tommy's shell from an agent's. *Recommendation:* `tj item release ITEM` asks for the item's name to be typed at an interactive terminal, which an agent's shell doesn't have, until core step 8 identifies the caller by process.
- [ ] **Claude's own screen until step 9** (owner: Tommy). Confining its writes needs a permission mode other than the bypass mode Tommy runs. *Recommendation:* record the gap until step 9's view, rather than change his permission mode.
