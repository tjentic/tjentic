# Requirements: every skill arrives when it's needed

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Full: it changes what stops an agent in every repository, and what a publisher may publish |
| Item | [#1058](https://github.com/tjentic/tjentic/issues/1058) |
| Design | [The design](design.md) |

### In 30 seconds

- A **skill** is a page of rules for one kind of work. TJ gives an agent a skill's text before it writes a file or runs a command the skill names.
- Much work is neither, such as planning, acting on a review or reporting. Skills for that arrive only when the agent thinks to open them.
- Each skill will say when it loads, in one of five ways, and the publishing check will refuse one that doesn't.
- Fewer skills then sit in every conversation from its start: 5 instead of 15.

---

## 1. What an agent is given, and when

```mermaid
sequenceDiagram
    participant S as Sam, a developer
    participant A as Sam's agent
    participant T as TJ, which runs the agent
    S->>A: Asks "Why did exports lose rows?", and for a fix
    T-->>A: Adds the rules for finding what let a mistake happen, because Sam wrote "why did"
    A->>T: Is about to write its first file
    T-->>A: Stops that write once, with the rules for planning a change
    A->>T: Writes the fix, and is about to push it
    T-->>A: Stops that push once, with the rules for reporting to Sam
    A->>S: Reports in the shape those rules ask for
```

```yaml
# What a skill's author writes in SKILL.md, using the keys the skill needs
metadata:
  covers-files: ["docs/**/*.md"]           # today: before it writes one of these
  covers-commands: ["git commit"]          # today: before it runs this
  covers-new-files: ["designs/**/*.md"]    # new: before it creates one, not when it edits one
  covers-moments: [plan, report]           # new: when it does this, however it does it
  covers-phrases: ["why did"]              # new: when its user writes this
```

| Moment | When |
| --- | --- |
| `plan` | The agent is about to change something for the first time |
| `review` | It starts reviewing something itself |
| `findings` | It is about to get a review's findings |
| `failed-check` | It reads or reruns a check that failed |
| `report` | It is about to finish something, so a report comes next |

---

## 2. The problem, and who it's for

- An audit on 1 January 2027 counted 1,550 of 7,337 missed skills as offered to the agent and never opened.
- 18 of the 91 skills this repository selects name no file or command, after every one that could was given one. They cover planning, reviews, findings, reports and mistakes.
- 15 skills avoid this by sitting in every conversation from its start: 7,109 words, whatever the work is.
- A command isn't the only way to act. In two weeks T3 Code's own merge tool ran 13 times. The skills for merging name `gh pr merge`, which that tool doesn't match.
- Only this repository stops an agent to give it the text. In nine publishers of these skills TJ just names the skill, since that is the default.
- **For Tommy,** who has to ask which rules an agent used. **For a skill's author,** who can't say "when planning". **For agents,** who get the rules before the work.

---

## 3. Goals and non-goals

1. An agent has each skill's text before the work it's about, without choosing to open it.
2. It gets a skill only when its work needs it.
3. No skill can be published that doesn't say when it loads.

Not goals:

- **Proving an agent followed a skill.** The review judges the work.
- **Choosing skills with a model.** It would be wrong sometimes, and nobody could say why.
- **Offering lessons:** [#1062](https://github.com/tjentic/tjentic/issues/1062). **Giving skills back after a compaction:** [#1044](https://github.com/tjentic/tjentic/issues/1044). **Checking files before a merge:** [#1056](https://github.com/tjentic/tjentic/issues/1056).

**Constraints:** it works for Claude and Codex, in a terminal and in an app, with any standards or none. A fault in it never stops an agent's work. The keys are safe on a TJ that doesn't know them yet.

---

## 4. Done when

| # | Check |
| --- | --- |
| 1 | The publishing check refuses a skill that is neither always on nor says when it loads, and one that names a moment that doesn't exist |
| 2 | For each of the five moments, an agent that never opened a skill naming it has its text before that step goes ahead. A test shows each in Claude and in Codex |
| 3 | A skill that names new files loads when one is created, and doesn't when one is edited |
| 4 | A skill that names a phrase is with the agent when it first reads a message holding it, and isn't for a message without it |
| 5 | Merging, opening a pull request and reading a failed check through an app's own tool count as the commands they stand for |
| 6 | 2, 4 and 5 hold in a terminal and in an app's chat |
| 7 | In a repository that sets nothing, the agent gets the text, not only the skill's name |
| 8 | All 91 skills this repository selects pass check 1, and only the 5 that no step or phrase could bring are always on |
| 9 | A skill is given once to an agent until its conversation compacts, and a fault in TJ's hook lets the work go on |

---

## 5. Blast radius and level

Full, and large: three new ways to say when a skill loads, a stricter default and a publishing check.

- **B1:** reverts cleanly. **B3:** no shared data.
- **B2, B4:** every publisher's skills, and every session once `tj` updates itself.
- **B5:** yes. An agent is stopped at more steps, in every repository, and a publisher's check can refuse a skill.

---

## 6. Open questions

- [ ] Whether these requirements and the [high-level design](design.md#1-how-a-skill-arrives) are accepted, with the decisions marked undecided there (owner: Tommy)

Sources: #1058 and its comments, and the publishers' newest skills, read 2 Jan 2027. The counts of use come from Claude's saved conversations on one computer over the 14 days before.
