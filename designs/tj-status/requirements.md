# Requirements: `tj status`, what every session is doing and what needs Tommy

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Level | Full, compact: it adds a module and a command to the Rust core, which [the vision](../../VISION.md#5-how-work-happens) floors at full. It only reads, so it reverts cleanly (B1); scripts, agents and `tj dashboard` read its output (B2). Tommy confirmed the level on 4 Dec 2026. |
| Item | [#318](https://github.com/tjentic/tjentic/issues/318), which these mirror, with the scope Tommy set on 4 Dec 2026 |
| Design | [The `tj status` design](design.md) |

### In 30 seconds

- Tommy can't see what his tabs are doing. On 3 and 4 Dec 2026 about 10 tabs ran at once, one sat on a permission prompt for 14 hours unseen, and an agent spent the night relaying pull-request states every 30 minutes. Tommy: "this CAN'T keep going on, where I need to ask you something that is deterministic all the time."
- `tj status` is the interface that answers it: one model of every TJ session, printed once as text or JSON, and a stream of changes. It is not a screen. The live screen is `tj dashboard` ([#319](https://github.com/tjentic/tjentic/issues/319)), which draws this model and has no data of its own.

---

## 1. Requirements

| # | Requirement |
| --- | --- |
| R1 | One model holds every TJ session in every project Tommy works in, across organisations and repositories, read from TJ's own records and the tracker, with no agent involved. A folder narrows it to the sessions under that folder. One session can be asked for by its name or id. |
| R2 | Each session has: its project; its tab's title, the session's name ([#310](https://github.com/tjentic/tjentic/issues/310)); its tracker item as a full URL; its state, one of running, waiting for Tommy, idle, stopped, finished and safe to close, or ended; why it needs Tommy, in one line, such as a permission prompt, a question or a decision on a pull request, and since when; when it last moved; and whether `tj recover` from its folder would reopen it. |
| R3 | Each open or merged pull request of a session's item has: its full URL; draft, ready or merged; its CI result; its `tj review` result with the counts of blocking and to-fix findings; and how many decisions or design changes its description lists for Tommy. The counts come from TJ's own review status and the pull request's description, never an agent's summary. |
| R4 | A session waiting on a permission prompt or a question shows as waiting for Tommy, for Claude and Codex alike. Where a client gives TJ no way to know, the model says the state is unknown, never running or fine, and the plan records the gap. |
| R5 | `tj status` prints the model once for a person, sessions that need Tommy first, and `tj status --json` prints the same data once for scripts and agents. |
| R6 | A program can subscribe to the model and receive each change as it happens, without polling, so the dashboard and agents stay current. |
| R7 | It stays fast with 20 sessions across several repositories: one tracker read per repository, never one per session, and never more often than a set interval however many readers there are. |
| R8 | When a source can't be read, as when `gh` is signed out, the model says which source failed and when it last succeeded, and keeps what it last knew. |
| R9 | Every pull request and issue it names is a full URL. |

Out of scope: the screen, its layout, colours and clicks ([#319](https://github.com/tjentic/tjentic/issues/319)); switching to a tab ([#311](https://github.com/tjentic/tjentic/issues/311)); flagging stalled sessions past a threshold ([#309](https://github.com/tjentic/tjentic/issues/309)), which reads this model's last-moved time; subagents, which come with delegation in [core step 5](../core.md#65-step-5-delegation-on-codex-and-tj-open).

## 2. Acceptance

- `tj status` lists every TJ session with R2's fields, with no agent involved.
- A Claude session at a permission prompt shows waiting for Tommy within one refresh; a Codex session does too once TJ can see it, and until then the plan records the gap.
- A pull request's review counts and decisions match its `review` status and its description.
- `tj status --json` prints the same sessions and fields as `tj status`.
- A subscriber receives a session's change without asking again.
- Every pull request and issue is a full URL.
