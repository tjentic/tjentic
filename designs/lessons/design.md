# Design: lessons on finished work

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Jan 2027. Tommy accepts [section 1](#1-how-it-works), with the requirements |
| Requirements | [Lessons on finished work](./requirements.md) |
| Work item | [#1062](https://github.com/tjentic/tjentic/issues/1062) |
| Builds on | [Lanes that TJ's code runs](../lanes/design.md), for opening a chat, and TJ's hook, which both clients run before a tool call |
| Changes later | The hold moves to TJ's own merge once [#512](https://github.com/tjentic/tjentic/pull/512) is built |

### In 30 seconds

- TJ's hook already sees each command before it runs. It learns one more rule: `gh pr merge` may have to wait for the day's lesson.
- The learner is there when a saved conversation holds a message they typed in the last 30 minutes.
- The day's lesson is done when the learning tool says it scored an answer today. TJ saves no score of its own.
- `tj lesson` lists the lessons that wait, starts one and skips one. `tj lesson wait` ends when a held merge may go.

---

## 1. How it works

```mermaid
sequenceDiagram
    participant L as Tommy,<br/>the learner
    participant A as The agent that<br/>built a change
    participant J as TJ, the program<br/>running the agent
    participant T as The learning tool,<br/>which keeps scores
    A->>J: Asks to merge the change
    J->>T: Asks whether Tommy answered a question today
    T-->>J: Says he answered none
    Note over J: Finds a message Tommy<br/>typed 5 minutes ago,<br/>so he is there
    J-->>A: Refuses the merge until today's lesson<br/>is done, and gives the offer to pass on
    A->>L: Offers a lesson on the change
    L->>J: Takes it, and TJ opens a new chat on the change
    L->>T: Answers the lesson's question,<br/>which the tool scores and saves
    J-->>A: Says the merge may go, because Tommy has answered
    A->>J: Merges the change
```

If Tommy types nothing for 30 minutes, TJ tells the agent the same at that point, and the lesson waits for him: [every path](./requirements.md#1-what-happens).

### 1.1 Key code

**What the learner sets, and what anyone can run**

```toml
# ~/.config/tjentic/config.toml: one person's choice, for every project that names a lesson skill
[lessons]
a-day = 1                 # merges held a day. 0, the default, holds none
away-after-minutes = 30   # the default
```

```text
tj lesson              what waits, newest first, with today's lesson and the reviews due
tj lesson start [PR]   opens a chat that teaches it: the newest that waits, unless you name one
tj lesson skip [PR]    lets it go, and holds nothing more today
tj lesson wait PR      ends once PR may merge, and says why
```

**What the agent reads when its merge is held**

```text
TJ holds this merge: the user is here and hasn't had today's lesson.
1. Offer it to them: "Before this merges, learn how it works. Shall I open the lesson?"
2. On a yes, run `tj lesson start 1048`. On a no, run `tj lesson skip 1048`.
3. Run `tj lesson wait 1048` in the background, and merge once it ends.
```

**The files**

```text
src/
├── domain/lesson.rs         # new: the rule below, with no I/O
├── lessons.rs               # the offer `tj review` makes; changed: which lessons wait, kept as files
├── lessons/learning.rs      # new: runs the learning tool and reads its JSON
├── history/claude.rs        # changed: when the user last typed, in Claude's saved conversations
├── history/codex.rs         # changed: the same, in Codex's
├── gates/pull_requests/lesson.rs  # new: what the hook asks before a merge
├── agents/hook.rs           # changed: takes `gh pr merge`, and T3 Code's merge tool, to that gate
├── config.rs                # changed: the user's [lessons] table
└── cli/lesson.rs            # new: the commands above
learning/
├── concepts.toml            # new: what there is to know about how TJentic works
└── teaching.md              # new: how to teach it
```

**The rule**

```rust
/// What decides whether a finished change waits for its lesson.
pub struct Moment {
    /// The lessons the user wants a day.
    pub wanted: u32,
    /// The answers the learning tool scored today, in any subject.
    pub answered: u32,
    /// Whether the user skipped a lesson today.
    pub skipped: bool,
    /// When the user last typed to any agent.
    pub typed: Option<DateTime<Utc>>,
    /// How long after that they count as away.
    pub away_after: TimeDelta,
    /// Whether the change closes a P1 work item.
    pub urgent: bool,
}

pub enum Ruling {
    Hold,
    Merge(Because),
}

pub enum Because { Unwanted, Urgent, Done, Skipped, Away }

impl Moment {
    /// Hold only when nothing says to merge.
    pub fn rule(&self, now: DateTime<Utc>) -> Ruling { … }
}
```

- What can't be read, such as the tool's answer, never reaches the rule: the gate lets the merge through and says what failed.

### 1.2 Decisions

| Decision | Status | Why | What it affects |
| --- | --- | --- | --- |
| One lesson a day holds a merge, and only while the learner is there | Undecided: [questions 1 and 2](./requirements.md#4-for-tommy-to-decide) | The learner does learn, and work goes on | When an agent may merge. Changes the decision of 30 Nov 2026 |
| The hook holds the merge | Proposed | Agents merge with `gh` today, and only the hook sees that. TJ's own merge isn't built | A merge on GitHub's page, or by auto-merge, isn't held. Its lesson isn't listed |
| A typed message is the only sign that the learner is there | Undecided: question 2 | It works in every app and on a phone, and is already saved | Someone who reads for 30 minutes counts as away, and that merge goes |
| The learning tool's record says whether the day's lesson is done | Undecided: question 4 | An agent can't claim it, and TJ keeps no score | A merge waits for the tool, a few seconds |
| A concept map of TJentic covers what merged before | Undecided: question 3 | The tool needs no change to teach, score and repeat it | Someone keeps the map true as the code changes: `tj review` names it when a part changes |

---

## 2. Worked example

1. **At 10:00 Tommy asks for a fix, and its pull request passes at 10:20.**
   - The agent runs `gh pr merge 1048`. TJ finds no answer today and a message from 10:00, so it holds.
2. **Tommy says yes.**
   - `tj lesson start 1048` opens a chat on L4, as a handoff does. Its first message holds the request, `learning due --json` and `learning show rust --json`.
3. **He answers the lesson's question at 10:40.**
   - `tj lesson wait` asks the tool each minute, sees one answer today, and ends.
   - The agent merges. Every other change that day merges at once.
4. **At 23:50 another change passes.** The day's lesson is done, so it merges.
5. **The next day one passes at 03:00.** Nobody has typed since midnight, so it merges, and `tj lesson` lists it in the morning.

---

## 3. Telling whether the learner is there

TJ reads the saved conversations that changed in the last 30 minutes, newest first, and stops at the first message a person typed.

| Where it was typed | How TJ knows a person typed it |
| --- | --- |
| Claude in a terminal | Claude saves `origin.kind` as `human` |
| Claude in T3 Code | It came from the app, and lacks the line T3 Code puts on top of another agent's message, or TJ on a handoff |
| Codex | Not checked yet: the build starts by finding out. Until it can tell, a Codex message counts for nothing |

- Checked on 12 days of real conversations: typed messages could be told apart in both of Claude's rows, and 30 minutes split working from being away.
- A conversation on another computer isn't seen. There the learner counts as away, and the merge goes.

---

## 4. What could go wrong

| Risk | What happens |
| --- | --- |
| The learning tool isn't installed, needs `uv`, or takes longer than 15 seconds | The merge goes, and TJ says what to install. `tj setup` checks it too |
| GitHub can't say whether the work item is P1 | The merge goes |
| The agent ends its turn and never runs `tj lesson wait` | The next message to it says the merge may go, as a review notice does |
| The learner goes to bed during the lesson | The hold ends 30 minutes after their last message |
| Two changes are ready at once | The first is held. The second waits for the same lesson, and both go together |
| `main` moves while a change waits | The same as any pull request that waits. It is held for one lesson, not for days |
| An agent skips a lesson by itself | It can, and `tj lesson` shows who skipped what. L4 closes that gap |
| The learning tool's day is a UTC day | TJ counts skips by the same day, so the two agree. In New York a new day starts at 19:00 or 20:00 |
| The repository is public | The offer, the scores and the skips are never posted. The concept map holds only facts about the code |

---

## 5. Tests

| Done when | Test |
| --- | --- |
| 1, 3, 4, 7, 8 | `Moment::rule`, one table of cases |
| 1, 9 | The hook, given `gh pr merge` with a stand-in learning tool that answers, fails or hangs |
| 2, 6 | `tj lesson start` opens a recipient with a stand-in client, and the same merge passes once the tool reports an answer |
| 4 | `tj lesson wait` with a clock the test moves |
| 4, 5 | Saved conversations of each kind, with an agent's message and a handoff among them |
| The map | `learning check` in CI |

---

## 6. Delivery

1. **The offer**, without waiting for this design: `tj review` offers one lesson when a pull request first passes. It holds nothing.
2. **The concept map.** Lessons on what merged already can start with it, before any of the rest.
3. **`tj lesson`, telling whether the learner is there, and the hold**, in one pull request.

Going back: set `a-day = 0`, or revert. Nothing saved has to change.

---

## 7. Options

<details>
<summary>Where could the hold live?</summary>

| Option | For | Decision |
| --- | --- | --- |
| TJ's hook | It sees every merge an agent makes today, in both clients and in apps | Chosen until TJ merges by itself |
| TJ's own merge | The right home: one place, and no hook | Later: [#512](https://github.com/tjentic/tjentic/pull/512) is still requirements |
| A required check on GitHub | It would hold a merge from anywhere | Rejected: it shows one person's lessons to everyone, and holds everyone |
| `tj review` holds its own result back | No new part | Rejected: a passed review would read as unfinished |

</details>

<details>
<summary>Where could TJ keep which lessons wait?</summary>

| Option | For | Decision |
| --- | --- | --- |
| A small file for each pull request in TJ's state folder | No change to the store that running sessions share | Chosen |
| A table in the store | Everything in one place | Rejected: a new schema for a list one command reads |
| The learner's private record | The same list on every computer | Later: the learning tool has no event for it. Tommy's to ask for in tommystandards/learning |

</details>

<details>
<summary>The Rust design checklist</summary>

| Item | Answer |
| --- | --- |
| Crates, toolchain | Unchanged, and no new dependency |
| Modules and names | In [the files](#11-key-code) above |
| Values and state | `Moment` and `Ruling`. Nothing has an ID or a life cycle of its own |
| Ports | One, for the learning tool, which is another program. The clock is passed in |
| Wire types | The tool's JSON, read in `lessons/learning.rs`, and the conversations' lines, in `history` |
| Storage | One file for each pull request, written whole. No transaction |
| Errors | One enum each for asking the tool, reading conversations and opening the lesson. The gate turns each into a merge with a reason |
| Events | None |

</details>

---

## 8. Open questions

- [ ] The four in the [requirements](./requirements.md#4-for-tommy-to-decide) (owner: Tommy)
- [ ] How Codex marks a message a person typed (owner: whoever builds step 3)

Not verified: how long the learning tool takes on a slow connection. TJ was read at `916397d2`, and the learning tool on 2 Jan 2027.
