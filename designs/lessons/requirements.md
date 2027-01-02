# Requirements: lessons on finished work

| Fact | Value |
| --- | --- |
| Status | Proposed 2 Jan 2027, for Tommy to accept with the [high-level design](./design.md#1-how-it-works) |
| Level | Full: it changes when a change may merge ([blast radius](#8-blast-radius-and-level)) |
| Work item | [#1062](https://github.com/tjentic/tjentic/issues/1062) |
| Changes | One decision of the [learning design](https://github.com/tommystandards/learning/blob/main/designs/learning-system.md#71-the-procedure), of 30 Nov 2026: every merge waits for the lesson. Here one a day does, and none while the learner is away |
| Read | TJ at `916397d2` and the learning tool at `74a8d47`, 2 Jan 2027 |

### In 30 seconds

- **The learner** is someone who has TJ teach them the code its agents write. Here that's Tommy.
- Once a day, while the learner is there, TJ holds one finished change until they take or skip a lesson on it.
- While the learner is away or asleep, and once that day's lesson is done, everything merges as it does today.
- A lesson is done when the learning tool has scored the learner's own answer, never because an agent says so.
- Work that merged before this is taught part by part, from a list of what there is to know about TJentic.

---

## 1. What happens

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["An agent asks to merge<br>a finished change to<br>TJentic's code"])
    urgent{"Does the change finish<br>urgent work, a P1?"}
    merge("The change merges now. Its<br>lesson waits for the learner<br>if they haven't had it")
    today{"Has the learner finished<br>or skipped a lesson today?"}
    there{"Has the learner sent<br>an agent a message in<br>the last 30 minutes?"}
    offer["TJ holds the merge, and<br>the agent offers the<br>learner a lesson on the<br>change in a new chat"]
    answer{"What does the learner do?"}
    lesson["The lesson explains the change<br>and asks a question about it,<br>and the learning tool scores<br>the learner's answer"]
    after("The change merges, with<br>whatever the learner<br>asked to have changed")

    start --> urgent
    urgent -->|"yes"| merge
    urgent -->|"no"| today
    today -->|"yes"| merge
    today -->|"no"| there
    there -->|"yes"| offer
    there -->|"no"| merge
    offer --> answer
    answer -->|"takes the lesson"| lesson
    answer -->|"skips the lesson"| merge
    answer -->|"sends no agent<br>a message for<br>30 minutes"| merge
    lesson --> after
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "An agent asks to merge a finished change to TJentic's code", then = "urgent" }
questions.urgent = { text = "Does the change finish urgent work, a P1?", answers = { yes = "merge", no = "today" } }
questions.today = { text = "Has the learner finished or skipped a lesson today?", answers = { yes = "merge", no = "there" } }
questions.there = { text = "Has the learner sent an agent a message in the last 30 minutes?", answers = { yes = "offer", no = "merge" } }
steps.offer = { text = "TJ holds the merge, and the agent offers the learner a lesson on the change in a new chat", then = "answer" }
questions.answer = { text = "What does the learner do?", answers = { "takes the lesson" = "lesson", "skips the lesson" = "merge", "sends no agent a message for 30 minutes" = "merge" } }
steps.lesson = { text = "The lesson explains the change and asks a question about it, and the learning tool scores the learner's answer", then = "after" }
outcomes.after = { text = "The change merges, with whatever the learner asked to have changed" }
outcomes.merge = { text = "The change merges now. Its lesson waits for the learner if they haven't had it" }
```

</details>

---

## 2. The problem

- **No lesson has been offered.** The rule is in a skill, `learning:explain`, that no step loads, so an agent has to remember it. None of the [seven cases](#7-the-learning-designs-seven-cases) that ask TJ for help is built.
- **A lesson before every merge doesn't fit the work.** 22 pull requests that change Rust merged on 31 Dec 2026, and 15 the day before. Holding each would stop the work, and holding none teaches nothing.
- **TJ can't tell whether anyone is there.** An agent that waits for an answer at night waits until morning.

**Who it's for:** anyone who wants to learn from what their agents write. Nobody else is held or asked.

---

## 3. Goals

1. **TJ's code starts it.** No agent, skill or memory note has to remember a lesson.
2. **It can't be put off by accident.** On a day the learner works, TJ holds one change until its lesson is done or skipped.
3. **Work goes on without the learner.** Nothing waits for a lesson while they are away, and nothing urgent ever does.
4. **Known is known.** What the learner answered well isn't asked again until the learning tool says it's due.
5. **Nothing is lost.** The lesson of a change that merged without one can be listed and taken later.

---

## 4. For Tommy to decide

| Question | Recommended | Instead |
| --- | --- | --- |
| 1. How hard does TJ push? | One lesson a day holds a merge. The number is the learner's setting | Hold every change, which stops the work on a busy day. Or only offer, which is easy to ignore |
| 2. When is the learner there? | They sent any agent a message in the last 30 minutes, from a terminal, an app or a phone | The computer's idle time, which calls someone on a phone away. A schedule, which is wrong on any unusual day. A command, which has to be remembered |
| 3. What about work that merged already? | A list of what there is to know about how TJentic works, about 20 concepts, which the learning tool already knows how to teach, score and bring back | One lesson for each of the old pull requests: over 100, many about code that has since changed |
| 4. When is a lesson done? | The learning tool scored one answer. A wrong one counts for today, and the tool asks about that concept again soon | Every concept in the change answered well, which could hold a merge for days |

---

## 5. Who does what

| Part | Home | Why |
| --- | --- | --- |
| When a lesson happens, on which change, opening its chat, holding the merge, telling whether the learner is there | TJ's code | Each has one right result, which code can produce |
| Explaining, asking, scoring, and when to ask again | The learning plugin and its tool | They work without TJ, and the tool does all of it today |
| What there is to know about TJentic | This repository, as a concept map in the learning tool's format | It describes this code, and changes with it |
| What the learner knows | The learner's private record | It follows them to every computer. TJ only reads it, through the tool |

**Not in this:** teaching while an agent builds, changing how lessons or scores work, and keeping other people's merges waiting.

**Constraints:** it works in a terminal and in an app, on Linux, macOS and Windows, for Claude and Codex. Nothing about the learner reaches GitHub, apart from what the learning tool writes to their private record. Where TJ can't tell, such as when the learning tool won't run, it holds nothing and says why.

---

## 6. Done when

1. With the learner there and no lesson done today, an agent's merge of a change to code is refused, and the agent gets the offer to pass on. A change to documents alone merges.
2. Taking the lesson opens a new chat on that change. Once the tool has scored an answer, the same merge goes through, and so does every later one that day.
3. Skipping the lesson lets the merge through, and TJ holds no other that day.
4. With no message from the learner for 30 minutes, the merge goes through at once. One already held goes through when the 30 minutes are up, without anyone asking again.
5. A message another agent sent doesn't count as the learner's.
6. `tj lesson` lists each change that merged without its lesson, and starts one.
7. A change whose work item is P1 is never held.
8. Someone who never asked for lessons is never held or offered one.
9. With the learning tool missing or GitHub out of reach, the merge goes through and TJ says what was wrong.

---

## 7. The learning design's seven cases

The cases are [L1 to L7](https://github.com/tommystandards/learning/blob/main/designs/learning-system.md#76-what-tjentic-adds). The last three wait on something outside this repository.

| Case | When | Why |
| --- | --- | --- |
| L3, a lesson is offered | In two parts: the offer now, without waiting for these requirements, and the hold with this design | The offer changes nothing about what may merge |
| L1, the lesson starts knowing what the learner knows | With this design | TJ opens the lesson's chat, so it can put the tool's output in its first message |
| L6, reviews due in `tj status` | With [#318](https://github.com/tjentic/tjentic/issues/318) | There is no `tj status` yet. `tj lesson` shows the count until then |
| L2, the new concepts in a change | Later | It needs a detector that the Rust publisher doesn't have |
| L4, the answer is the learner's own words | Next, in a change of its own | TJ has to give the tool what the learner typed, and the tool has to refuse an agent's shell, which it can't yet |
| L5, a subagent records nothing | With L4 | The same refusal |
| L7, only the learner changes who writes code | With L4 | The same refusal, and the setting doesn't exist yet |

---

## 8. Blast radius and level

**Full.** It builds five things: the hold, telling whether the learner is there, opening the lesson, the list of lessons that wait, and the concept map. It changes when an agent may merge (control). It reverts with `git revert`, and changes no shared data: what TJ keeps is which lessons were offered, on one computer.

---

## 9. Open questions

- [ ] The four in [section 4](#4-for-tommy-to-decide) (owner: Tommy)
