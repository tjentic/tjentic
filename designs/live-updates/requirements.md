# Requirements: a publisher's merge reaches every running session

| Fact | Value |
| --- | --- |
| Status | Proposed, 20 Dec 2026 |
| Level | Full, as the [blast radius](#7-blast-radius-and-level) shows |
| Item | [#54](https://github.com/tjentic/tjentic/issues/54), core step 4a |
| Design | Written once these are accepted |

### In 30 seconds

- A merged skill reaches a running session hours or days later, or never. Pins move only when Renovate next runs, about every four hours, and Claude's own screen never reloads.
- Wanted: the pin moves within a minute or two of the merge, and every running session, in every project, picks it up by itself, without losing anything you typed.
- You decided on 20 Dec 2026 that TJ types `/reload-plugins` into Claude's screen itself, only when Claude is idle and the input box is empty.

---

## 1. The problem

- **29 Nov 2026:** lane rules merged in agent-standards reached no session, because nothing moved the pin ([PR #28](https://github.com/tjentic/tjentic/pull/28)).
- **1 to 4 Dec 2026:** two long Claude sessions kept the 30 Nov copies of every standard for two days, because Claude doesn't reload a running session ([#331](https://github.com/tjentic/tjentic/issues/331)).
- **4 Dec 2026:** a pin pull request took 22 hours to merge ([marketplace#25](https://github.com/tjentic/marketplace/pull/25), [#376](https://github.com/tjentic/tjentic/issues/376)). Renovate opens one about every four hours and merges it only on a later visit.
- **20 Dec 2026, Claude Code 2.1.353:** with the plugin already updated on disk, a running Claude session kept sending the old skill text until something reloaded it.

## 2. Who it's for

You and anyone running long `tj claude` or `tj codex` sessions, the agents in those sessions, who otherwise follow old rules, and publishers, whose merged rules should apply at once.

## 3. Goals

1. A publisher's merge moves the marketplace's pin with no person acting: the pin pull request opens within a minute, and merges as soon as its required checks pass.
2. Within 10 seconds of the pin moving, every running session whose project selects that plugin has the new revision, or as soon as its current turn ends.
3. Changed always-on skills, the rules TJ puts in front of every request, reach the running session too, not only the skill list.
4. Nothing you typed is lost, changed or sent: an unsent draft stays exactly as it was.
5. A session that can't take an update says so, where you look at sessions, and records a report.
6. It works for any marketplace a repository declares, not only tjentic's ([#535](https://github.com/tjentic/tjentic/pull/535)).

## 4. Non-goals

- Holding one project on an older pin ([core §3.4](../core.md#34-live-updates-and-pins), stated cost).
- Reviewing what changed between two pins ([#376](https://github.com/tjentic/tjentic/issues/376) owns the pin pull request's review).
- Moving pins in a user's private marketplace ([#463](https://github.com/tjentic/tjentic/issues/463)).
- TJ's own view of Claude's conversation ([core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation)), and updating `tj` itself ([self-update](../self-update.md)).

## 5. Constraints

- **Your decisions, 20 Dec 2026:** publish and subscribe, near immediate, on a solid architecture, the same for Claude and Codex; TJ types `/reload-plugins` into Claude's screen only when Claude is idle and the input box is empty; Codex updates through TJ's own internals.
- Typing into Claude's screen reverses [decision D4](../core.md#decisions-before-building) and, for this one case, the principle against reaching into a client. The vision and `AGENTS.md` change by your dated decision, in the pull request that accepts the design.
- Only a commit already on a publisher's default branch can become a pin, so no key, if leaked, can load unmerged code into sessions.
- One subscriber per machine asks GitHub, whatever the number of sessions, and an unchanged marketplace costs nothing against the rate limit.
- Linux and Windows. Offline, a session keeps what it has and catches up when GitHub answers again.
- No folder a running turn may read is deleted. TJ's code names no organisation or standard.

## 6. Done when

1. A skill change merged in a publisher moves the marketplace pin within 2 minutes, with no person acting, and an idle `tj claude` session's next request lists the new skill.
2. With an unsent draft in Claude's input box, nothing is typed until the box is empty; the draft is never changed or sent.
3. A busy session takes the update within 10 seconds of its turn ending.
4. A changed always-on skill is in the running session's next request after it updates, as [question 1](#9-open-questions)'s answer allows.
5. With two projects open, each takes only the plugins it selects; an unchanged marketplace causes no reload and no request beyond free 304 answers.
6. A broken revision keeps the old one loaded, records a report, and the session shows the update waiting.
7. After the runtime restarts, or the network drops and returns, the next pin move still arrives, once.
8. A session loads exactly one copy of each selected plugin, the pinned one, the case in [#54](https://github.com/tjentic/tjentic/issues/54)'s comment of 1 Dec 2026.
9. The same cases pass for `tj codex`, as [question 3](#9-open-questions)'s answer times them.

## 7. Blast radius and level

Full. It adds a credential that opens pull requests in the marketplace, changes how every `tj claude` runs Claude's screen, and reverses a principle and decision D4. The marketplace's part reverts cleanly; the screen change reverts with a release of `tj`.

## 8. Links

[#54](https://github.com/tjentic/tjentic/issues/54), [#55](https://github.com/tjentic/tjentic/issues/55) (core step 4b), [#331](https://github.com/tjentic/tjentic/issues/331), [#160](https://github.com/tjentic/tjentic/issues/160), [#376](https://github.com/tjentic/tjentic/issues/376), [#463](https://github.com/tjentic/tjentic/issues/463), [#535](https://github.com/tjentic/tjentic/pull/535); the vision's "a publisher's merge reaches running sessions" and its known gap for Claude's screen ([VISION.md](../../VISION.md)); [core §3.3, §3.4 and step 4a](../core.md#34-live-updates-and-pins).

## 9. Open questions

| # | Question | Who answers | Recommended |
| --- | --- | --- | --- |
| 1 | `/reload-plugins` doesn't change always-on skills (tested 20 Dec 2026). May TJ restart Claude's screen in the same tab, resuming the same conversation, to apply them? | Tommy | Yes, only when Claude is idle, the box is empty and no background task runs; otherwise at the next launch |
| 2 | Where does the code that moves pins live: in the marketplace's own workflow, which runs with no TJ open, or in TJ, as core step 4b planned with your `gh`? | Tommy | The marketplace's workflow; close [#55](https://github.com/tjentic/tjentic/issues/55) and update the principle that says TJ moves pins |
| 3 | A running Codex session can only be updated once TJ drives Codex through its app-server (core step 3). Until then, may Codex take new pins at its next launch only? | Tommy | Yes |
