# Design: lessons on finished work

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Jan 2027. Tommy accepts [section 1](#1-how-it-works), with the requirements |
| Requirements | [Lessons on finished work](./requirements.md) |
| Work item | [#1062](https://github.com/tjentic/tjentic/issues/1062) |
| Builds on | [Lanes that TJ's code runs](../lanes/design.md), for opening a chat, and TJ's hook, which both clients run before a tool call |
| Changes later | The hold moves to TJ's own merge once [#512](https://github.com/tjentic/tjentic/pull/512) is built |

### In 30 seconds

- TJ's hook already sees each command before it runs. It learns one more rule: once a day, `gh pr merge` waits for a lesson.
- The learner is there when they typed to an agent in the last 30 minutes, as the saved conversations show.
- The day's lesson is done when the person's learning tool says it scored an answer today. TJ saves no score of its own.
- `tj lesson` lists the lessons that wait, starts one and skips one. `tj lesson wait` ends when the held merge may go.

---

## 1. How it works

```mermaid
sequenceDiagram
    participant L as Tommy,<br/>the learner
    participant A as The agent that<br/>built a change
    participant J as TJ, the program<br/>running the agent
    participant T as The learning tool,<br/>which keeps his scores
    A->>J: Asks to merge the change
    J->>T: Asks whether Tommy answered a question today
    T-->>J: Says he answered none
    Note over J: Finds a message Tommy<br/>typed 5 minutes ago,<br/>so he is there
    J-->>A: Holds the merge until Tommy has had<br/>a lesson, and gives the offer to pass on
    A->>L: Offers a lesson on the change
    L->>J: Takes it, and TJ opens a new chat on the change
    L->>T: Answers the lesson's question,<br/>which the tool scores and saves
    J-->>A: Says the merge may go, because Tommy has answered
    A->>J: Merges the change
```

If Tommy types nothing for 30 minutes, TJ tells the agent the same at that point, and the lesson waits for him: [every path](./requirements.md#1-what-happens). Any other change that day merges at once.

### 1.1 Key code

**What a person and a project set, and what anyone can run**

```toml
# ~/.config/tjentic/config.toml: one person's choice, for every project that names a lesson skill
[lessons]
hold = true               # hold one change a day for its lesson. The default is false
away-after-minutes = 30   # the default
record = ["learning", "due", "--json"]   # required with hold: prints JSON with `answered_today`

# .tjentic/config.toml: the project's, read at the base branch, as #1065 built it
[lessons]
skill = "<plugin>:<skill>"
```

```text
tj lesson              the lessons that wait, newest first, and what `record` says is due
tj lesson start [PR]   opens a chat that teaches it: the newest that waits, unless you name one
tj lesson skip [PR]    takes it off the list, and lets its merge go
tj lesson wait PR      ends once PR may merge, and says why
```

**What the agent reads when its merge is held**

```text
TJ holds this merge: the user is here and hasn't had a lesson today.
1. Offer it to them: "Before this merges, learn how it works. Shall I open the lesson?"
2. On a yes, run `tj lesson start 1048`. On a no, run `tj lesson skip 1048`.
3. Run `tj lesson wait 1048`, and merge once it ends.
```

- Step 3 says how, for each client: Claude runs it in the background and is woken when it ends. Codex waits for it in the same turn, as it does for `tj review`.

**The files**

```text
src/
├── domain/lesson.rs         # new: the rule below, with no I/O
├── lessons.rs               # the offer; changed: lists each offer nobody took, and today's held change
├── lessons/record.rs        # new: runs the person's `record` command and reads `answered_today`
├── history/claude.rs        # changed: when the user last typed, in Claude's saved conversations
├── history/codex.rs         # changed: the same, in Codex's
├── gates/pull_requests/lesson.rs  # new: what the hook asks before a merge
├── agents/hook.rs           # changed: takes `gh pr merge`, and T3 Code's merge tool, to that gate
├── agents/claude.rs, agents/codex/driver.rs  # changed: the hook is there for anyone with `hold`
├── config.rs                # changed: the user's [lessons] table
└── cli/lesson.rs            # new: the commands above
```

**The rule**

```rust
/// What decides whether a finished change waits for its lesson.
pub struct Moment {
    /// Whether the user has a change held each day.
    pub wanted: bool,
    /// Whether anyone reads what the agent that merges says: false for a subagent.
    pub heard: bool,
    /// Whether the change holds only documents, as `tj review` tells them apart.
    pub documents: bool,
    /// Whether it closes a P1 work item.
    pub urgent: bool,
    /// Whether the user answered a question today, in any subject.
    pub answered: bool,
    /// What happened today to the one change a day may hold.
    pub today: Option<Held>,
    /// When the user last typed to any agent.
    pub typed: Option<DateTime<Utc>>,
    /// How long after that they count as away.
    pub away_after: TimeDelta,
}

pub enum Held { ThisChange, AnotherChange, Skipped }

pub enum Ruling {
    Hold,
    Merge(Because),
}

pub enum Because { Unwanted, Unheard, Documents, Urgent, Answered, AnotherHeld, Skipped, Away }

impl Moment {
    /// Hold only when nothing says to merge.
    pub fn rule(&self, now: DateTime<Utc>) -> Ruling { … }
}
```

- What can't be read, such as the tool's answer, never reaches the rule: the gate lets the merge through and says what failed.

### 1.2 Decisions

| Decision | Status | Why | What it affects |
| --- | --- | --- | --- |
| One change a day waits for its lesson, only while the learner is there | Undecided: [questions 1 and 2](./requirements.md#4-for-tommy-to-decide) | The learner does learn, and work goes on | When an agent may merge. Changes the decision of 30 Nov 2026 |
| The hook holds the merge | Proposed | Agents merge with `gh` today, and only the hook sees that. TJ's own merge isn't built | `gh pr merge --auto` is held too. A merge on GitHub's page isn't, but its lesson is still listed |
| A person turns the hold on, not the project | Proposed | A gate a project sets would hold people who never asked | It has no `[gates]` table, unlike TJ's other rules |
| A typed message is the only sign that the learner is there | Undecided: question 2 | It works for Claude in a terminal, in T3 Code and from a phone, and is already saved | Someone who reads for 30 minutes, or types only to Codex, counts as away, and the merge goes |
| The person's own learning tool says whether today's lesson is done, and any answer counts | Undecided: question 4 | TJ keeps no score and names no tool: `record` is the person's setting | A due review answered first also frees the merge. An agent that wrote a false answer would too, until L4 |
| What the learner asks to have changed becomes a work item for the session that built it | Proposed | The change passed its review, and a held merge can't wait for a second round | A second pull request, rather than a change to the first |
| A lesson's chat opens on L4 without an agent judging the lane | Proposed | Every lesson is the same kind of work, so the lane has one right answer | An exception to "an agent judges each piece of work". `tj lane` lists it with that reason |
| A concept map of TJentic covers what merged before | Undecided: question 3. Written in [#1075](https://github.com/tjentic/tjentic/pull/1075) | The learning tool needs no change to teach, score and repeat it | Whoever changes the code keeps it true. CI checks only its form |

---

## 2. Worked example

Times are UTC.

1. **At 10:00 Tommy asks for a fix, and its pull request passes at 10:20.**
   - The agent runs `gh pr merge 1048`. TJ finds no answer today and a message from 10:00, so it holds.
2. **At 10:25 another agent merges #1049.** TJ already holds one change today, so it goes at once.
3. **At 10:30 Tommy says yes to the lesson.**
   - `tj lesson start 1048` opens a chat. Its first message holds the request and what `record` printed.
4. **He answers the lesson's question at 10:40, and asks for a clearer name.**
   - `tj lesson wait` asks `record` each minute, sees an answer today, and ends. The agent merges.
   - The lesson's agent files the new name as a work item owned by the session that built #1048, which TJ tells.
5. **At 03:00 the next day a change passes.** Nobody has typed since midnight, so it merges, and `tj lesson` lists it in the morning.

---

## 3. Telling whether the learner is there

TJ reads every conversation saved in the last 30 minutes, each from its end back to the last message a person typed, and takes the newest of them all. Without one, the learner is away.

| Conversation | What counts as typed by a person |
| --- | --- |
| Claude in a terminal | A message Claude marks `human`, unless TJ wrote it |
| Claude in T3 Code | A message from the app, without the line T3 Code puts on top of another agent's, unless TJ wrote it |
| Codex | Nothing yet: the build starts by finding out how Codex marks one |
| One of TJ's reviews or subagents | Nothing |

- **TJ knows what it wrote:** the first message of a handoff, a fork, a restart or a lesson, and the messages it queues. Claude marks a handoff `human` too, so the mark alone would take one at 03:00 for a person.
- **Checked on two weeks of real conversations:** the marks are as above, and 30 minutes splits working from being away.
- A conversation on another computer isn't seen. There the learner counts as away, and the merge goes.

---

## 4. What could go wrong

| Risk | What happens |
| --- | --- |
| The hook gives up after 20 seconds, and then says nothing | The gate asks last what is slow, both at once: `record` and GitHub, 12 seconds each at most. Past that the merge goes, and the agent is told why. `record` took 6 seconds here |
| `record` isn't installed, fails or prints something else | The merge goes, and the agent is told. `tj setup` checks it too |
| GitHub can't say what the change holds or whether its item is P1 | The merge goes, and the agent is told |
| The agent ends its turn and never waits | Only that one change stays open. `tj lesson` shows it as free to merge, and TJ says so in the next message to that session |
| The learner goes to bed during the lesson | The hold ends 30 minutes after their last message |
| The learner works on and ignores the offer | That one change waits. Everything else merges |
| A merge names a pull request in another repository | It isn't held: only the session's own project says whether it teaches |
| An agent skips a lesson by itself | It can, and `tj lesson` shows who skipped what. L4 closes that gap |
| The repository is public | The offer, the scores and the skips are never posted |

---

## 5. Tests

| Done when | Test |
| --- | --- |
| 1, 3, 4, 5, 8, 9 | `Moment::rule`, one table of cases |
| 1, 4, 10 | The hook, given `gh pr merge`, with and without `--auto`, and a stand-in `record` and `gh` that answer, fail or hang |
| 2 | `tj lesson start` opens a recipient with a stand-in client, and the same merge passes once `record` reports an answer |
| 5 | `tj lesson wait` with a clock the test moves |
| 5, 6 | Two saved conversations, the older changed last, with an agent's message, a handoff and a restart among them |
| 7 | `tj lesson` after one offer is taken, one skipped and one left |
| 9 | A session without `hold` merges with nothing asked |

---

## 6. Delivery

1. **The offer**, in [#1065](https://github.com/tjentic/tjentic/pull/1065), and **the concept map**, in [#1075](https://github.com/tjentic/tjentic/pull/1075). Neither holds anything, so neither waited for this design.
2. **All of this design**, in one pull request.

Going back: set `hold = false`. Before reverting to a `tj` without this, take the `[lessons]` table out of your own `config.toml`, because an older `tj` refuses a table it doesn't know and starts nothing.

---

## 7. Options

<details>
<summary>Where could the hold live?</summary>

| Option | For | Decision |
| --- | --- | --- |
| TJ's hook | It sees every merge an agent asks for, in both clients and in apps, once every session of someone with `hold` has it | Chosen until TJ merges by itself |
| TJ's own merge | The right home: one place, and no hook | Later: [#512](https://github.com/tjentic/tjentic/pull/512) is still requirements |
| A required check on GitHub | It would hold a merge from anywhere | Rejected: it shows one person's lessons to everyone, and holds everyone |
| `tj review` holds its own result back | No new part | Rejected: a passed review would read as unfinished |

</details>

<details>
<summary>How does a held merge go on?</summary>

| Option | For | Decision |
| --- | --- | --- |
| The agent waits for `tj lesson wait` | Agents already wait for `tj review` the same way | Chosen. A finished background command was seen to wake Claude in T3 Code |
| TJ merges by itself when the hold ends | Nothing has to wait | Later, with [#512](https://github.com/tjentic/tjentic/pull/512): TJ has no merge of its own yet |
| TJ sends the session a message | Nothing has to wait | Rejected: TJ wakes no Codex session |

</details>

<details>
<summary>Where could TJ keep which lessons wait?</summary>

| Option | For | Decision |
| --- | --- | --- |
| A small file for each pull request in TJ's state folder | No change to the store that running sessions share | Chosen |
| A table in the store | Everything in one place | Rejected: a new schema for a list one command reads |
| The learner's private record | The same list on every computer | Later: the learning tool has no event for it |

</details>

<details>
<summary>The Rust design checklist</summary>

| Item | Answer |
| --- | --- |
| Crates, toolchain | Unchanged, and no new dependency |
| Modules and names | In [the files](#11-key-code) above |
| Values and state | `Moment`, `Held` and `Ruling`. Nothing has an ID or a life cycle of its own |
| Ports | One, for `record`, which is another program. The clock is passed in |
| Wire types | `answered_today`, read in `lessons/record.rs`, and the conversations' lines, in `history` |
| Storage | One file for each pull request, written whole. No transaction |
| Errors | One enum each for running `record`, reading conversations and opening the lesson. The gate turns each into a merge with a reason |
| Events | None |

</details>

---

## 8. Open questions

- [ ] The four in the [requirements](./requirements.md#4-for-tommy-to-decide) (owner: Tommy)
- [ ] How Codex marks a message a person typed (owner: whoever builds step 2)

Not verified: that Codex waits as long for `tj lesson wait` as for `tj review`. TJ was read at `916397d2`, and the learning tool on 2 Jan 2027.
