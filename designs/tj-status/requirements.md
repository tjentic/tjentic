# Requirements: `tj status`, what every session is doing and what needs Tommy

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Level | Full, compact: it adds a module and a command to the Rust core, which [the vision](../../VISION.md#5-how-work-happens) floors at full. It only reads, so it reverts cleanly (B1); scripts, agents and `tj dashboard` read its output (B2). Tommy confirmed the level on 4 Dec 2026. |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318), which these mirror, with the scope Tommy set on 4 Dec 2026 |
| Serves | The vision's "`tj status` shows what is waiting or behind" ([VISION.md](../../VISION.md#2-the-experience)) |
| Design | [The `tj status` design](design.md) |

### In 30 seconds

- Tommy can't see what his tabs are doing. On 3 and 4 Dec 2026 about 10 tabs ran at once, one sat on a permission prompt for 14 hours unseen, and an agent spent the night relaying pull-request states every 30 minutes. Tommy: "this CAN'T keep going on, where I need to ask you something that is deterministic all the time."
- `tj status` is the interface that answers it: one model of every TJ session, printed once as text or JSON, and a stream of changes.
- It is not a screen. The live screen is `tj dashboard` ([#319](https://github.com/tjentic/tjentic/issues/319)), which draws this model and has no data of its own.

---

## 1. Who it's for

| Reader | Needs |
| --- | --- |
| Tommy | One look at what needs him, across every project, without asking an agent |
| `tj dashboard` | The same model, kept current without its own data layer |
| Agents and scripts | A stable JSON form, so no agent relays status by hand |

---

## 2. Requirements

| # | Requirement |
| --- | --- |
| R1 | One model holds every session TJ launched, in every project Tommy works in, across organisations and repositories, read from TJ's own records, the clients' own reports and the tracker, with no agent involved. A folder narrows it to the sessions under that folder. One session can be asked for by its name or id. |
| R2 | Each session has: its project; its tab's title, the session's name ([#310](https://github.com/tjentic/tjentic/issues/310)); its tracker item as a full URL; its state, one of running, waiting for Tommy, idle, stopped, finished, ended or unknown; why it needs Tommy, in one line, and since when; and when it last moved. Once `tj recover` can say so ([core step 2k](https://github.com/tjentic/tjentic/blob/c8ff16ff9c09d8975aaa4b724309fb3f81fd36f4/designs/session-lifecycle/design.md#4-decisions), L13), whether `tj recover` from its folder would reopen it. |
| R3 | Each of a session's own pull requests, open or merged, has: its full URL; draft, ready or merged; its CI result; its `tj review` result with the counts that result reports; and how many decisions and design changes its description lists for Tommy to accept, or that it lists none. The review result comes from TJ's own review, never an agent's summary. |
| R4 | A session waiting on a permission prompt or a question shows as waiting for Tommy, for Claude and Codex alike. Where a client gives TJ no way to know, the state is unknown, never running, idle or finished, and the plan records the gap. |
| R5 | Needs Tommy holds only what Tommy must do himself: answer a prompt or question, decide points on a pull request, or accept a ready pull request's design changes. Sessions that need him come first. |
| R6 | `tj status` prints the model once for a person, and `tj status --json` prints the same data once for scripts and agents. |
| R7 | A program can subscribe to the model and receive each change as it happens, without polling. |
| R8 | Any number of readers together cost the tracker no more than one refresh a minute, and a reader gets an answer in under 2 seconds with 20 sessions across several repositories. |
| R9 | When a source can't be read, as when `gh` is signed out or rate-limited, the model says which source failed and when it last succeeded, and keeps what it last knew. |
| R10 | Every pull request and issue it names is a full URL. |

### Constraints

- It reads only, every section of it. It never writes TJ's store, never rebuilds it, and never touches a client's files or settings, as [the vision](../../VISION.md#6-what-tj-never-does) and the principle of controlling clients only through TJ's own interfaces require.
- It works on Linux and Windows. Where a terminal gives TJ no tab titles, the session's name stands in.
- It works for an agent with no network: the tracker's fields say they couldn't be read.

### Out of scope

- The screen, its layout and its clicks: [#319](https://github.com/tjentic/tjentic/issues/319). Switching to a tab: [#311](https://github.com/tjentic/tjentic/issues/311). Flagging stalled sessions: [#309](https://github.com/tjentic/tjentic/issues/309), which reads this model's last-moved time.
- Finished sessions' outcomes, kept worktrees and open items whose sessions all finished: the [session lifecycle design](https://github.com/tjentic/tjentic/blob/c8ff16ff9c09d8975aaa4b724309fb3f81fd36f4/designs/session-lifecycle/design.md)'s sections of `tj status`, built in core step 2i and 2j.
- What is behind: a session that needs a restart for updates ([core step 3](../core.md#63-step-3-codex-driver-and-relay)), a Claude screen behind the marketplace pin and pin pull requests left open ([step 4](../core.md#64-step-4-live-updates-and-pins)). Each step adds its field to this model.
- Subagents, which come with delegation in [core step 5](../core.md#65-step-5-delegation-on-codex-and-tj-open).

---

## 3. Acceptance

- `tj status` lists every session TJ launched with R2's fields, and lists each once, a session that was reopened included.
- A Claude session at a permission prompt shows waiting for Tommy, with the time it started waiting, on the next read. A Codex session shows unknown, and the plan records the gap until TJ can see it.
- A session whose launcher was killed, or whose tab closed without TJ seeing it, shows stopped, never running or waiting.
- A pull request's review counts match its `review` status, and its decisions match its description.
- `tj status --json` prints the same sessions and fields as `tj status`.
- Ten readers in one minute cause one tracker refresh; a rate-limited or signed-out `gh` is named as the failed source, and the last pull requests stay.
- A subscriber receives a session's change without asking again.
- Every pull request and issue is a full URL.

---

## 4. Open questions

- [ ] Whether `tj status` is one command with the session lifecycle's sections, or two commands. Owner: Tommy, [design D1](design.md#7-for-tommy-to-decide).
- [ ] Which section of a pull request's description holds decisions for Tommy. Owner: Tommy, [design D5](design.md#7-for-tommy-to-decide).
