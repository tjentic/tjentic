# Requirements: a publisher's merge reaches every running session

| Fact | Value |
| --- | --- |
| Status | Proposed, 20 Dec 2026; questions answered by research, 22 Dec 2026 |
| Level | Full, as the [blast radius](#7-blast-radius-and-level) shows |
| Item | [#54](https://github.com/tjentic/tjentic/issues/54), core step 4a |
| Design | Written once these are accepted |

### In 30 seconds

- A merged skill reaches a running session hours or days later, or never. Pins move only when Renovate gets through, and Claude's own screen never reloads.
- Wanted: the pin moves within about 2 minutes of the merge, and every running session, in every project, picks it up by itself, without losing anything you typed.
- You decided on 20 Dec 2026 that TJ types `/reload-plugins` into Claude's screen itself, only when Claude is idle and the input box is empty.

---

## 1. The problem

- **29 Nov 2026:** lane rules merged in agent-standards reached no session, because nothing moved the pin ([PR #28](https://github.com/tjentic/tjentic/pull/28)).
- **1 to 4 Dec 2026:** two long Claude sessions kept the 30 Nov copies of every standard for two days, because Claude doesn't reload a running session ([#331](https://github.com/tjentic/tjentic/issues/331)).
- **20 to 22 Dec 2026:** no pin has moved since 20 Dec 00:09. The pin pull request ([marketplace#55](https://github.com/tjentic/marketplace/pull/55)) has waited 46 hours for a `review` status that Renovate's rebuilds keep clearing, with over 30 publisher commits behind it.
- **20 Dec 2026, Claude Code 2.1.353:** with the plugin updated on disk, a running session kept the old skill until something reloaded it, and its always-on skills, read once at start, never change.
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

## 4. Non-goals

Holding one project on an older pin ([core §3.4](../core.md#34-live-updates-and-pins)); reviewing what changed between pins ([#376](https://github.com/tjentic/tjentic/issues/376)); a user's private marketplace ([#463](https://github.com/tjentic/tjentic/issues/463)); TJ's own view of Claude ([core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation)); updating `tj` itself ([self-update](../self-update.md)).

## 5. Constraints

- **Your decisions, 20 Dec 2026:** publish and subscribe, near immediate, on a solid architecture, the same for Claude and Codex; TJ types `/reload-plugins` into Claude's screen only when Claude is idle and the input box is empty; Codex updates through TJ's own internals. **22 Dec 2026:** TJ has full control and may build whatever Rust it needs.
- Typing into Claude's screen reverses [decision D4](../core.md#decisions-before-building) and, for this case, the principle against reaching into a client. The vision and `AGENTS.md` change by your dated decision, with the design.
- Only a commit already on a publisher's default branch can become a pin, so no leaked key can load unmerged code into sessions.
- One request per marketplace every few seconds per machine, whatever the number of sessions; an unchanged marketplace costs nothing against GitHub's rate limit.
- Linux and Windows. Offline, a session keeps what it has. No folder a running turn may read is deleted. TJ's code names no organisation or standard. Your sign-in and requests never go anywhere but the provider, and TJ stores no request content.

## 6. Done when

1. A skill change merged in a publisher is pinned within about 2 minutes, with no person acting, and an idle `tj claude` session's next request lists the new skill.
2. With a draft in Claude's input box, a dialog open or a permission prompt waiting, nothing is typed; the draft is never changed or sent.
3. A busy session takes the update within 10 seconds of its turn ending.
4. A changed always-on skill is in the next request of the running session and of its subagents, and the conversation's earlier requests are unchanged.
5. With two projects open, each takes only the plugins it selects; an unchanged marketplace causes no reload and costs only free 304 answers.
6. A broken revision, or a reload Claude refuses, keeps the old one loaded, records a report, and the session shows the update waiting.
7. After the runtime restarts, or the network returns, the next pin move arrives once. If TJ is killed, your terminal is left usable.
8. A session loads exactly one copy of each selected plugin, the pinned one, the case in [#54](https://github.com/tjentic/tjentic/issues/54)'s comment of 1 Dec 2026.
9. The same cases pass for `tj codex`, as [question 3](#9-open-questions) times them.

## 7. Blast radius and level

Full. It puts TJ in the path of every Claude model request, adds two GitHub Apps that open pull requests in the marketplace, changes how every `tj claude` runs Claude's screen, and reverses a principle and decision D4. The marketplace's part reverts cleanly; the rest reverts with a release of `tj`.

## 8. Links

[#54](https://github.com/tjentic/tjentic/issues/54), [#55](https://github.com/tjentic/tjentic/issues/55) (core step 4b), [#331](https://github.com/tjentic/tjentic/issues/331), [#160](https://github.com/tjentic/tjentic/issues/160), [#376](https://github.com/tjentic/tjentic/issues/376) and [PR #377](https://github.com/tjentic/tjentic/pull/377), [#463](https://github.com/tjentic/tjentic/issues/463), [#535](https://github.com/tjentic/tjentic/pull/535); the vision's "a publisher's merge reaches running sessions" and its known gap for Claude's screen ([VISION.md](../../VISION.md)); [core §3.3, §3.4 and step 4a](../core.md#34-live-updates-and-pins).

## 9. Open questions

| # | Question | Who answers | Recommended, from the research of 20 to 22 Dec 2026 |
| --- | --- | --- | --- |
| 1 | Claude reads always-on skills once, and nothing outside Claude can change them. May each `tj claude` session be Claude's model gateway (`ANTHROPIC_BASE_URL`), passing every request on to Anthropic unchanged except for adding changed always-on skills as one new system message? | Tommy | Yes. Tested with a stand-in model: the next request carries the new skills, the system prompt and prompt cache stay as they were, also across a resume, and subagents get them too. Your subscription sign-in and auto mode pass through. Your one check with your real sign-in comes first. A restart instead would rewrite the system prompt and stop background tasks |
| 2 | Where does the code that moves pins live? | Tommy | A `tj` command run by the marketplace's own workflow, which each publisher's merge starts, with two narrow GitHub Apps of yours: about 2 minutes, with no TJ open. It replaces core step 4b's plan ([#55](https://github.com/tjentic/tjentic/issues/55)) and decision D7; Renovate stops moving these pins |
| 3 | A running Codex session can only be updated through the relay of core step 3. Until then, may Codex take new pins at its next launch only? | Tommy | Yes. Tested: the relay's switch takes about a second, keeps the draft and anything typed during it, and moves plugins, hook approval and rules together |
