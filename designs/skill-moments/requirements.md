# Requirements: every skill arrives when it's needed

| Fact | Value |
| --- | --- |
| Status | Built 2 Jan 2027, as accepted that day and as [the design](./design.md) says |
| Level | Full: it changes what stops an agent in every repository, and what a skill must say to be published |
| Item | [#1058](https://github.com/tjentic/tjentic/issues/1058) |
| Design | [The design](design.md) |

### In 30 seconds

- A **skill** is a page of rules for one kind of work. An agent should have every skill that covers its work, and no other, in any project.
- So each skill says when it loads, in one format that TJ owns and anyone who publishes skills can write.
- Each that isn't always on also carries a proof: one step that must bring it, and one that must not. TJ's check runs both, and refuses a skill without them.
- TJ knows nothing about any kind of skill, such as tests, and never looks at a skill's name. It compares what an agent is about to do with what each skill says.

---

## 1. What an agent is given, and when

```mermaid
sequenceDiagram
    participant S as Sam, a developer
    participant A as Sam's agent
    participant T as TJ, which runs the agent
    S->>A: Asks "Why did you make exports lose rows?", and for a fix
    T-->>A: Adds the rules for finding what let a mistake happen, because Sam wrote "why did you"
    A->>T: Is about to write its first file, in Rust
    T-->>A: Stops that write once, with the rules for planning a change and for Rust, and none for other languages
    A->>T: Is about to open a pull request
    T-->>A: Stops that once, with the rules for pull requests
    A->>S: Opens the pull request as those rules ask, and reports
```

What a skill's author writes at the top of its `SKILL.md`. This one covers tests inside Rust source files:

```yaml
metadata:
  covers-text: {"**/*.rs": ["#[test]"]}
  loads-on: {write: src/export.rs, text: "#[test]"}  # the proof: a step that must bring it
  not-on: {write: src/export.rs}                     # and one that must not
```

Any one key that matches brings the skill. An always-on skill writes only `always-on: true`, and needs no proof.

| Key | The skill loads | A proof's step | |
| --- | --- | --- | --- |
| `covers-files: ["**/tests/**/*.rs"]` | Before the agent writes one of these | `{write: tests/it/export.rs}` | Today |
| `covers-commands: ["gh pr create"]` | Before it runs this | `{run: gh pr create --fill}` | Today |
| `covers-new-files: ["designs/**/*.md"]` | Before it writes one of these that the main branch doesn't have yet | `{create: designs/export.md}` | New |
| `covers-text: {"**/*.rs": ["#[test]"]}` | Before it adds this text to one of these | `{write: src/export.rs, text: "#[test]"}` | New |
| `covers-tools: ["mail/send_*"]` | Before it uses this tool, by its server and name | `{use: mail/send_message}` | New |
| `covers-moments: [plan, report]` | When it does this, however it does it | Any of the others | New |
| `covers-phrases: ["why did"]` | When its user says this | `{say: Why did it stop?}` | New |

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
- We wrote a proof for each of the 85 skills here that a step or phrase could bring. With what they say today, 26 don't arrive when they should, 3 arrive when they shouldn't, and 9 arrive only by being always on.
- A skill made from the template passes its publisher's check without saying when it loads.
- The format belongs to nobody: TJ's docs give two keys, and the check is one family of publishers' own.
- TJ gives the text only where a repository asks it to. Everywhere else it only names the skill, and none of the nine publishers checked asks.
- **For anyone using TJ,** whose agents miss rules. **For a skill's author,** who can't say "when planning" or tell whether it works. **For agents,** who get the rules before the work.

---

## 3. Goals and non-goals

1. For any work, an agent has every skill that covers it before it starts, without choosing to open it.
2. It gets no skill its work doesn't need.
3. Anyone can write such a skill from one page, for any subject, and know it works before publishing.
4. Whatever TJ adds later asks the same question in the same place, and gets the same answer.

Not goals:

- **Proving an agent followed a skill.** The review judges the work.
- **Choosing skills with a model.** It would be wrong sometimes, and nobody could say why.
- **Choosing how TJ enforces the format.** [#884](https://github.com/tjentic/tjentic/issues/884) compares ways, and each reads the same format.
- **Offering lessons:** [#1062](https://github.com/tjentic/tjentic/issues/1062). **Checking files before a merge:** [#1056](https://github.com/tjentic/tjentic/issues/1056).

**Constraints:** Claude and Codex, in a terminal and in an app, on Linux, macOS and Windows. Any publisher's skills, or none. The keys are safe on a TJ that doesn't know them yet.

---

## 4. Done when

| # | Check |
| --- | --- |
| 1 | `tj skills check` refuses a skill that doesn't say when it loads, isn't always on and lacks its proof, fails it, names a moment that doesn't exist, or is in a folder that doesn't say what it is |
| 2 | Every publisher of the skills selected here runs it in CI and passes, so a skill added later without its proof fails. Only 5 skills are always on |
| 3 | A made-up skill on a subject nobody planned for, in a repository with none of these standards, loads on its step and not on another. Renaming it changes nothing |
| 4 | A file in one language brings no skill for another. A step that no skill covers goes ahead |
| 5 | An agent that never opened a skill has its text before each of the five moments. A test shows each in Claude and in Codex |
| 6 | So it does for a new file, a text, a phrase and a tool TJ has never heard of, and doesn't for an edit to a file the main branch has, a file without the text, a message without the phrase or another tool |
| 7 | Merging, opening a pull request and reading a failed check through an app's own tool count as the commands they stand for |
| 8 | 5, 6 and 7 hold in a terminal and in an app's chat |
| 9 | In a repository that sets nothing, the agent gets the text, not only the skill's name |
| 10 | A skill made from the template is refused until its author says when it loads |
| 11 | A session with a plugin that doesn't follow the format, or gets one of these keys wrong, still starts, and TJ names the skills it can't enforce |
| 12 | A skill is given once, and a step goes ahead only when the agent has read it, even when several steps are sent together. Codex in a terminal is the one exception. After the conversation compacts, the agent has it again before it's next needed |
| 13 | `tj skills for`, the stop before a step and the check before a merge name the same skills for the same change to a file, leaving out moments, which a finished change doesn't show |
| 14 | When TJ fails, it stops the step and says what failed and how to go on. In a repository that chose only to be warned, or nothing, it warns, or says nothing. A broken or missing `tj` never keeps anyone from fixing it |

---

## 5. Blast radius and level

Full, and large: a format with a check for every publisher, five new ways to say when a skill loads, and a stricter default.

- **B1:** reverts cleanly, if the last step is reverted first. **B3:** no shared data.
- **B2, B4:** a format every publisher writes, and every session once `tj` updates itself.
- **B5:** yes. An agent is stopped at more steps, in every repository, and a check can refuse a skill.

---

## 6. Open questions

None.

Sources: #1058 and its comments, and the publishers' newest skills, read 2 Jan 2027.
