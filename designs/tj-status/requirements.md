# Requirements: `tj status`

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026 |
| Level | Full, confirmed by Tommy on 4 Dec 2026 ([blast radius](#7-blast-radius-and-level)) |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318) |
| Design | [The `tj status` design](design.md) |
| Serves | The [vision's experience](../../VISION.md#2-the-experience): "`tj status` shows what is waiting or behind" |

### In 30 seconds

- Today nobody can see what every tab is doing without asking an agent, which polls GitHub and relays it.
- `tj status` lists every session TJ started, what each one is doing, what it needs from Tommy and its pull requests. `--json` prints the same for scripts and agents.
- It only reads, so it answers in under 2 seconds whatever GitHub is doing. `tj dashboard` ([#322](https://github.com/tjentic/tjentic/pull/322)) draws the same data as a live screen.

---

## 1. The problem

- On 3 and 4 Dec 2026 about 10 tabs ran at once. One sat at a permission prompt for 14 hours before anyone noticed.
- An agent spent a night relaying pull-request states every 30 minutes, because nothing else could answer "what is each tab doing?".
- That answer is deterministic, so TJ should give it, not an agent.

**Who it's for:** Tommy, looking across every project; scripts and agents, which need a stable form; and `tj dashboard`, which needs the same data without its own.

---

## 2. Goals

1. One command lists every session TJ started, in every project, without asking an agent.
2. For each session it shows its tab's title, project, item, state, what it needs from Tommy and since when, and when it last moved.
3. For each of a session's pull requests it shows draft, ready or merged, CI, the `tj review` result with its counts, and how many decisions it asks of Tommy that he hasn't answered.
4. A session waiting at a permission prompt or a question shows as waiting for Tommy. Where TJ can't tell, it says "unknown", never "running" or "idle".
5. What needs Tommy comes first, longest wait first.
6. A program can subscribe and get each change as it happens.

---

## 3. Non-goals

- The screen: [#322](https://github.com/tjentic/tjentic/pull/322). Switching to a tab: [#311](https://github.com/tjentic/tjentic/issues/311). Flagging a stalled session: [#309](https://github.com/tjentic/tjentic/issues/309).
- How a session ended and whether its work finished: the [session lifecycle](https://github.com/tjentic/tjentic/pull/151) records those, and `tj status` adds them once it does.
- What is broken and what waits on it: the [priority requirements](../priority/requirements.md) list it.
- A TJ tool for agents to ask Tommy: [#406](https://github.com/tjentic/tjentic/issues/406).
- Subagents, which come with delegation ([core step 5](../core.md#65-step-5-delegation-on-codex-and-tj-open)).

---

## 4. Constraints

- It only reads. It never contacts GitHub, writes or resets TJ's store, starts a background process, or changes a client's files.
- It works on Linux and Windows, and with no network, saying which sources it couldn't read.
- Every pull request and issue it names is a full URL.

---

## 5. Done when

1. `tj status` lists each session TJ started once, with goal 2's fields, and a folder or a session's name narrows the list.
2. A Claude session at a permission prompt shows waiting for Tommy, and since when, on the next read. A Codex session shows unknown until TJ can see Codex's prompts.
3. A session whose launcher was killed shows stopped, never running or waiting.
4. A pull request's review counts match its `review` status, and its open asks clear once Tommy ticks them on GitHub.
5. `tj status --json` holds the same sessions and fields as `tj status`.
6. With 20 sessions across several repositories, it answers in under 2 seconds, even while GitHub is slow.
7. Ten readers in a minute cause at most one GitHub request per repository. A signed-out or rate-limited `gh` is named, with when TJ last read GitHub, and the last answers stay.
8. A subscriber gets a session's change within 2 seconds, without asking again.

---

## 6. Links

- Item [#318](https://github.com/tjentic/tjentic/issues/318); the screen, [#319](https://github.com/tjentic/tjentic/issues/319).
- The [review gate](../review-gate/design.md), whose `review` status gives the review result.

---

## 7. Blast radius and level

**Full.** It adds a command, store fields and a runtime job to the Rust core (B2: scripts, agents and the dashboard read its output). It changes no shared data and reverts cleanly (B1, B3), except that recording each launch's tab and Claude process changes the store's baseline, which resets the live store once with a copy, as every baseline change does while the schema is in development.

---

## 8. Open questions

- [ ] How asks are found until [#406](https://github.com/tjentic/tjentic/issues/406) gives agents TJ's own way to ask (owner: Tommy). See the [design's decisions](design.md#6-decisions).

Sources: [#318](https://github.com/tjentic/tjentic/issues/318) and its comments, read 23 Dec 2026.
