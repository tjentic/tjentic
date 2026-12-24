# Requirements: a publisher's merge reaches every running session

| Fact | Value |
| --- | --- |
| Status | Proposed 24 Dec 2026. Tommy accepted the page on 22 Dec 2026: "as long as [it] truly reloads every plugin as soon as they have been merged, so all active agents get them", new sessions taking the same shared copies. Added since and waiting for his acceptance: goal 7, the last constraint and done-when 11 to 14, which he decided on 23 Dec 2026 belong here ([#641](https://github.com/tjentic/tjentic/issues/641)), and done-when 10 |
| Level | Full, as the [blast radius](#7-blast-radius-and-level) shows |
| Item | [#54](https://github.com/tjentic/tjentic/issues/54), core step 4a; [#641](https://github.com/tjentic/tjentic/issues/641) |
| Design | [Design](design.md) |

### In 30 seconds

- A merged skill reaches a running session hours or days later, or never. Pins move only when Renovate gets through, and Claude's own screen never reloads.
- Wanted: the pin moves within about 2 minutes of the merge, and every running session, in every project, picks it up by itself, without losing anything you typed.
- You decided on 20 Dec 2026 that TJ types `/reload-plugins` into Claude's screen itself, only when Claude is idle and the input box is empty.
- Proposed 24 Dec 2026: an update of `tj` itself reaches running sessions too. No session is closed for it, none holds it back, and none loses its records.

---

## 1. The problem

- **29 Nov 2026:** lane rules merged in agent-standards reached no session, because nothing moved the pin ([PR #28](https://github.com/tjentic/tjentic/pull/28)).
- **1 to 4 Dec 2026:** two long Claude sessions kept the 30 Nov copies of every standard for two days, because Claude doesn't reload a running session ([#331](https://github.com/tjentic/tjentic/issues/331)).
- **20 to 22 Dec 2026:** no pin moved from 20 Dec 00:09 until the pin pull request ([marketplace#55](https://github.com/tommystandards/marketplace/pull/55)) was merged by hand on 22 Dec at 14:10. Renovate rewrote it 12 times as publishers moved, and merges only on a run after the one that pushed, so it never settled.
- **20 Dec 2026, Claude Code 2.1.353:** with the plugin updated on disk, a running session kept the old skill until something reloaded it, and its always-on skills, read once at start, never change.
- **23 Dec 2026:** `tj` updated itself to a build with a changed store ([#611](https://github.com/tjentic/tjentic/pull/611)), then refused every store command, `tj review` included, because open sessions, some 15 days old, keep the store open for their whole lives. Nobody can close every session to update ([#641](https://github.com/tjentic/tjentic/issues/641)). Once they are closed, the new store starts empty: running sessions' item links, waits and handoffs stay only in a copy.
- **Found 22 Dec 2026:** TJ's subagent rules file reaches no subagent of an interactive Claude (2.1.348 and 2.1.354), and a resume after a rules change rewrites the conversation's system prompt, which Anthropic's current models can refuse, dropping earlier thinking.

## 2. Who it's for

You and anyone running long `tj claude` or `tj codex` sessions, the agents in those sessions, who otherwise follow old rules, and publishers, whose merged rules should apply at once.

## 3. Goals

1. A publisher's merge moves the marketplace's pin with no person acting, merged within about 2 minutes.
2. Within 10 seconds of the pin moving, every running session whose project selects that plugin uses the new revision, or as soon as its current turn ends.
3. Changed always-on skills reach the running session and its subagents too, without rewriting what the conversation already holds.
4. Nothing you typed is lost, changed or sent.
5. A session that can't take an update says so, where you look at sessions, and records a report.
6. It works for any marketplace a repository declares ([#535](https://github.com/tjentic/tjentic/pull/535)).
7. An update of `tj` itself, a changed store included, reaches every running session with no person acting: no session is closed for it, none holds it back, and each still has its records afterwards.

## 4. Non-goals

Holding one project on an older pin ([core §3.4](../core.md#34-live-updates-and-pins)); reviewing a publisher's own changes, which its own pull request reviews; a user's private marketplace ([#463](https://github.com/tjentic/tjentic/issues/463)); TJ's own view of Claude ([core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation)); how `tj` checks for, builds and installs its own update ([self-update](../self-update.md)), which stays as it is: goal 7 starts once the new build is installed.

## 5. Constraints

- **Your decisions, 20 Dec 2026:** publish and subscribe, near immediate, on a solid architecture, the same for Claude and Codex; TJ types `/reload-plugins` into Claude's screen only when Claude is idle and the input box is empty; Codex updates through TJ's own internals. **22 Dec 2026:** TJ has full control and may build whatever Rust it needs.
- Typing into Claude's screen reverses [decision D4](../core.md#decisions-before-building) and, for this case, the principle against reaching into a client. The vision and `AGENTS.md` change by your dated decision, with the design.
- Only a commit already on a publisher's default branch can become a pin, so no leaked key can load unmerged code into sessions.
- Publish and subscribe: each machine is told of a move, once, whatever the number of sessions. While nothing changes, nothing is asked.
- An update of `tj` never waits for a session and never ends one. A `tj` process of an older build, those running before this ships included, never writes to a newer build's store. No store change drops a record: sessions, their item links, pull-request waits, handoffs, messages and held plugin copies.
- Linux and Windows. Offline, a session keeps what it has. No folder a running turn may read is deleted. TJ's code names no organisation or standard. Your sign-in and requests never go anywhere but the provider, and TJ stores no request content.

## 6. Done when

1. A skill change merged in a publisher is pinned within about 2 minutes, with no person acting, and an idle `tj claude` session's next request lists the new skill.
2. With a draft in Claude's input box, a dialog open or a permission prompt waiting, nothing is typed; the draft is never changed or sent.
3. A busy session takes the update within 10 seconds of its turn ending.
4. A changed always-on skill is in the next request of the running session and of its subagents, and the conversation's earlier requests are unchanged.
5. With two projects open, each takes only the plugins it selects; an unchanged marketplace causes no reload and no request.
6. A broken revision, or a reload Claude refuses, keeps the old one loaded, records a report, and the session shows the update waiting.
7. After the runtime restarts, or the network returns, the next pin move arrives once. If TJ is killed, your terminal is left usable.
8. A session loads exactly one copy of each selected plugin, the pinned one, the case in [#54](https://github.com/tjentic/tjentic/issues/54)'s comment of 1 Dec 2026.
9. The same cases pass for `tj codex`, as [question 3](#9-open-questions) times them.
10. Two projects that declare different marketplaces each follow their own, as goal 6 asks.
11. With sessions of an older build open, a `tj` whose store changed runs `tj review` and every other store command at once, and nobody is asked to end a process.
12. After that update, each running session's item links, pull-request waits, handoffs, undelivered messages and held plugin copies are in the new store, and no folder a session loads was deleted.
13. An idle `tj claude` session runs the new build within 10 seconds of the update, and a busy one when its turn ends. Its conversation, its draft and its tab are untouched.
14. A session that can't follow keeps its conversation and never writes to the new store. Its own store commands fail with a message saying to restart it, and it shows where you look at sessions, with the reason.

## 7. Blast radius and level

Full. It puts TJ in the path of every Claude model request, adds two GitHub Apps that open pull requests in the marketplace, changes how every `tj claude` runs Claude's screen, and reverses a principle and decision D4. Goal 7 also changes how the store is replaced when its schema changes, which every `tj` command depends on, and restarts each session's own `tj` processes under a running client. The marketplace's part reverts cleanly; the rest reverts with a release of `tj`.

## 8. Links

[#54](https://github.com/tjentic/tjentic/issues/54), [#55](https://github.com/tjentic/tjentic/issues/55) (core step 4b), [#641](https://github.com/tjentic/tjentic/issues/641), [#331](https://github.com/tjentic/tjentic/issues/331), [#160](https://github.com/tjentic/tjentic/issues/160), [#463](https://github.com/tjentic/tjentic/issues/463), [#535](https://github.com/tjentic/tjentic/pull/535); the vision's "a publisher's merge reaches running sessions" and its known gap for Claude's screen ([VISION.md](../../VISION.md)); [core §3.3, §3.4 and step 4a](../core.md#34-live-updates-and-pins).

## 9. Open questions

None open. Each question became one of your decisions at the top of the [design](design.md#1-how-it-fits-together). Questions 1 to 3 are of 20 Dec 2026; question 4 came with goal 7, and its decisions are proposed and wait for your yes:

| # | Question | Decision in the design |
| --- | --- | --- |
| 1 | How changed always-on skills reach a running Claude | 3: requests pass through TJ, which adds them |
| 2 | Where the code that moves pins lives | 4 and 5: a `tj` command in the marketplace's workflow, with two Apps |
| 3 | When a running Codex session updates | 7: at its next launch until core step 3 |
| 4 | How a running session follows an update of `tj`, what a changed store keeps, and what a session that can't follow does | 8, 9 and 10 |
