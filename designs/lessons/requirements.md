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
- Once a day, while the learner is there, TJ holds one finished change until they have answered a question or skipped the lesson.
- Every other change merges as it does today, and so does everything while the learner is away or asleep.
- The day's lesson is done when the learning tool has scored an answer. An agent saying so isn't enough.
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
    urgent{"Does the change finish<br>urgent work, a P1, or<br>hold only documents?"}
    merge("The change merges now. Its<br>lesson waits for the learner<br>if they haven't had it")
    today{"Has the learner answered<br>a question or skipped a<br>lesson today, or has TJ<br>held a change today?"}
    there{"Has the learner sent<br>an agent a message in<br>the last 30 minutes?"}
    offer["TJ holds the merge, and<br>the agent offers the<br>learner a lesson on the<br>change in a new chat"]
    answer{"What does the learner do?"}
    lesson["The lesson explains the change<br>and asks a question about it,<br>and the learning tool scores<br>the learner's answer"]
    after("The change merges. What the<br>learner asked to have changed<br>becomes work of its own")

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
questions.urgent = { text = "Does the change finish urgent work, a P1, or hold only documents?", answers = { yes = "merge", no = "today" } }
questions.today = { text = "Has the learner answered a question or skipped a lesson today, or has TJ held a change today?", answers = { yes = "merge", no = "there" } }
questions.there = { text = "Has the learner sent an agent a message in the last 30 minutes?", answers = { yes = "offer", no = "merge" } }
steps.offer = { text = "TJ holds the merge, and the agent offers the learner a lesson on the change in a new chat", then = "answer" }
questions.answer = { text = "What does the learner do?", answers = { "takes the lesson" = "lesson", "skips the lesson" = "merge", "sends no agent a message for 30 minutes" = "merge" } }
steps.lesson = { text = "The lesson explains the change and asks a question about it, and the learning tool scores the learner's answer", then = "after" }
outcomes.after = { text = "The change merges. What the learner asked to have changed becomes work of its own" }
outcomes.merge = { text = "The change merges now. Its lesson waits for the learner if they haven't had it" }
```

</details>

---

## 2. The problem

- **No lesson has been offered.** The rule is in a skill, `learning:explain`, that no step loads, so an agent has to remember it. None of the [seven cases](#7-the-learning-designs-seven-cases) that ask TJ for help is built.
- **A lesson before every merge doesn't fit the work.** 22 pull requests that change Rust merged on 31 Dec 2026, and 15 the day before. Holding each would stop the work, and holding none teaches nothing.
- **TJ can't tell whether anyone is there.** An agent that waits for an answer at night waits until morning.

**Who it's for:** anyone who wants to learn from what their agents write. Nobody else is held.

---

## 3. Goals

1. **TJ's code starts it.** No agent, skill or memory note has to remember a lesson.
2. **It can't be put off by accident.** On a day the learner works, TJ holds one change until they have answered a question or skipped its lesson.
3. **Work goes on without the learner.** At most one change waits, none while they are away, and nothing urgent ever does.
4. **Known is known.** What the learner answered well isn't asked again until the learning tool says it's due.
5. **Nothing is lost.** The lesson of a change that merged without one can be listed and taken later.

---

## 4. For Tommy to decide

| Question | Recommended | Instead |
| --- | --- | --- |
| 1. How hard does TJ push? | One change a day waits for its lesson. All the others merge. The learner can turn it off | Hold every change, which stops the work on a busy day. Or only offer, which is easy to ignore |
| 2. When is the learner there? | They sent any agent a message in the last 30 minutes, from a terminal, an app or a phone. Only messages to Claude count so far: TJ can't yet tell who wrote one to Codex | The computer's idle time, which calls someone on a phone away. A schedule, which is wrong on any unusual day. A command, which has to be remembered |
| 3. What about work that merged already? | A list of what there is to know about how TJentic works, [18 concepts](https://github.com/tjentic/tjentic/pull/1075), which the learning tool can teach, score and bring back | One lesson for each of the old pull requests: over 100, many about code that has since changed |
| 4. When is a lesson done? | The learning tool scored any answer that day, one from a review that was due included. A wrong one counts, and the tool asks about that concept again soon. An agent could still write a false answer until L4 below is built | Every concept in the change answered well, which could hold a merge for days |

---

## 5. Who does what

| Part | Home | Why |
| --- | --- | --- |
| When a lesson happens, on which change, opening its chat, holding the merge, telling whether the learner is there | TJ's code | Each has one right result, which code can produce |
| Explaining, asking, scoring, and when to ask again | The learning plugin and its tool | They work without TJ, and the tool does all of it today |
| What there is to know about TJentic | This repository, as a concept map in the learning tool's format | It describes this code, and changes with it |
| What the learner knows | The learner's private record | It follows them to every computer. TJ only reads it, through the tool |

**Not in this:** teaching while an agent builds, changing how lessons or scores work, and keeping other people's merges waiting.

**A day** is the learning tool's, from midnight UTC. Late in the evening in the Americas is already the next one.

**Constraints:** it works in a terminal and in an app, on Linux, macOS and Windows, for Claude and Codex. Someone who types only to Codex counts as away until TJ can tell who wrote a message there. Nothing about the learner reaches GitHub, apart from what the learning tool writes to their private record. Where TJ can't tell, such as when the learning tool won't run, it holds nothing and says why.

---

## 6. Done when

1. With the learner there and no answer today, the first merge of a change to code that an agent asks for is refused, and the agent gets the offer to pass on. A change to documents alone merges.
2. Taking the lesson opens a new chat on that change. Once the tool has scored an answer, the held merge goes through.
3. Skipping the lesson lets the merge through.
4. Every other change that day merges without waiting, whatever the learner does about the first.
5. With no message from the learner for 30 minutes, nothing is held. A change already held goes through when the 30 minutes are up, without anyone asking again.
6. A message that an agent or TJ wrote doesn't count as the learner's.
7. `tj lesson` lists each change whose review passed here and whose lesson nobody took or skipped, however it merged, and starts one.
8. A change whose work item is P1 is never held, nor one that a subagent merges.
9. Someone who never asked for lessons is never held.
10. With the learning tool missing or GitHub out of reach, the merge goes through and the agent is told what was wrong.

---

## 7. The learning design's seven cases

The cases are [L1 to L7](https://github.com/tommystandards/learning/blob/main/designs/learning-system.md#76-what-tjentic-adds). The last three wait on something outside this repository.

| Case | When | Why |
| --- | --- | --- |
| L3, a lesson is offered | In two parts: the offer now ([#1065](https://github.com/tjentic/tjentic/pull/1065)), and the hold with this design | The offer changes nothing about what may merge. Where a project names a lesson skill, everyone who reviews there gets that one line |
| L1, the lesson starts knowing what the learner knows | With this design | TJ opens the lesson's chat, so it can put the tool's output in its first message |
| L6, reviews due in `tj status` | With [#318](https://github.com/tjentic/tjentic/issues/318) | There is no `tj status` yet. `tj lesson` shows the count until then |
| L2, the new concepts in a change | Later | It needs a detector that the Rust publisher doesn't have |
| L4, the answer is the learner's own words | Next, in a change of its own | TJ has to give the tool what the learner typed, and the tool has to refuse an agent's shell, which it can't yet |
| L5, a subagent records nothing | With L4 | The same refusal |
| L7, only the learner changes who writes code | With L4 | The same refusal, and the setting doesn't exist yet |

---

## 8. Blast radius and level

**Full.** It builds four things: the hold, telling whether the learner is there, opening the lesson, and the list of lessons that wait. It changes when an agent may merge (control). It reverts with `git revert`, and changes no shared data: what TJ keeps is which lessons were offered, on one computer.

---

## 9. Open questions

- [ ] The four in [section 4](#4-for-tommy-to-decide) (owner: Tommy)
