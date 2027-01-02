# Requirements: no action before its skills

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027. Nothing here is built until the code of [#1081](https://github.com/tjentic/tjentic/pull/1081), the accepted design every part of TJ asks which skills an action needs, is merged |
| Level | Full: it changes what stops an agent in every repository |
| Item | [#884](https://github.com/tjentic/tjentic/issues/884) |
| Design | [The design](design.md) |

### In 30 seconds

- A **skill** is a page of rules for one kind of work. TJ holds each action of an agent until the agent has every skill that covers it: any action, any skill, any language.
- When `tj` is missing, killed or hangs, the action waits too. Today it goes ahead.
- Two things still get past everywhere: what an agent says, and what a command does inside itself. In Codex [a few more](design.md#11-what-is-held-and-what-gets-past) do.
- The files a command leaves are to be caught before the merge, by [#1056](https://github.com/tjentic/tjentic/issues/1056), where a repository sets it to `refuse`.
- A session opened without TJ works as it does today.

---

## 1. What a person sees

```mermaid
sequenceDiagram
    participant S as Sam, a developer
    participant A as Sam's agent
    participant T as TJ, which runs the agent
    S->>A: Asks for a fix to the late exports, and an email to the customers
    A->>T: Is about to write two tests at once
    T-->>A: Stops both, with the rules for tests
    A->>T: Writes both again, by those rules, and TJ lets them through
    A->>T: Is about to send the email with the mail tool
    T-->>A: Stops that once, with the rules for writing to customers
    Note over T: A cleanup of old programs deletes TJ
    A->>T: Is about to push the fix
    T-->>A: The push stops, because TJ didn't answer
    A->>S: Says what is wrong with TJ, and that the push is waiting
```

What the agent gets then, from Claude in a terminal:

```text
PreToolUse:Bash hook error: [/path/to/tj hook …]: failed; blocking because onFailure is "block"
```

When TJ runs but can't tell, its own message says what failed and how to go on, as [#1081](https://github.com/tjentic/tjentic/pull/1081) has it.

---

## 2. The problem, and who it's for

TJ asks through a hook, a small program that Claude and Codex run before some actions. An action gets past it in each of these ways:

| What happens | What follows today |
| --- | --- |
| The hook is missing, crashes, is killed, takes too long or prints something wrong | Claude goes ahead, in all seven ways tried. Codex's documentation says it does too. #1081 settles what TJ says when it runs and fails, and leaves the rest to this page |
| A project's settings turn all hooks off, even when the agent writes that setting itself | TJ is asked about nothing more in that Claude session |
| The agent takes two actions at once | TJ stops the first. The second goes ahead before the agent has read a word, in both clients. #1081 settles this |
| The agent uses a tool that is neither an editor nor a shell, such as one that sends email | TJ isn't asked |

**For anyone** who relies on TJ to hold agents to a repository's rules. **For a skill's author,** whose skill may be about neither files nor commands.

---

## 3. Goals and non-goals

1. In a session TJ opened, no action starts before the agent has every skill that covers it. That goes for its subagents too.
2. When TJ doesn't answer, the action waits, as #1081 has it wait when TJ can't tell.
3. Nothing the project or the agent writes turns this off.
4. What still gets past is written down, with where it is caught.

Not goals:

- **Which skills an action needs, and how a skill says so.** [#1081](https://github.com/tjentic/tjentic/pull/1081) settles both, and this adds nothing to a skill.
- **Stopping an agent that sets out to get round TJ,** such as by ending its process. This is for mistakes.
- **Showing that an agent followed a skill.** The review judges the work.

**Constraints:** Claude and Codex, in a terminal and in an app, on Linux, macOS and Windows, both run unmodified. Their screens, sign-in, permission questions, sandbox and tool servers work as before. A repository that sets this gate to `warn` or `off` is never stopped.

---

## 4. Done when

| # | Check |
| --- | --- |
| 1 | A made-up skill covers a file, a command and a tool server's tool. In each client, in a terminal and in an app, and in a subagent, none of the three happens until the agent has the skill's text |
| 2 | With `tj` deleted, crashing or killed, a file isn't written, a command doesn't run and a tool isn't used, in each of those places. So it is when `tj` hangs, in Claude, and for files and commands in Codex in an app |
| 3 | When TJ can't read its own files, each of those places stops the action and says what #1081 has the hook say |
| 4 | A project's setting that turns all hooks off changes nothing, whether it was there first or the agent wrote it. Where a person's or an organisation's stops TJ's hook, TJ says at the start that the session isn't held |
| 5 | Two actions taken at once both wait, everywhere but Codex in a terminal and the subagents TJ runs on Codex |
| 6 | An action that no skill covers goes ahead with nothing shown, and the check takes under a tenth of a second |
| 7 | In an app, Codex's agent can't write, delete, move or run anything, or type into an open shell, before its skills, even when TJ's hook never runs |
| 8 | At `warn` no action is stopped, also when `tj` is missing, crashes or hangs. A session opened with the client's own command has nothing of TJ's in it |
| 9 | Codex's sandbox, permission questions, tool servers and the commands a person types work the same with TJ and without, but that one typed while the agent works waits for its turn to end |
| 10 | The docs list what still gets past, for each client and place |

---

## 5. Blast radius and level

Full, and large: an action waits when TJ doesn't answer, TJ is asked about every tool, TJ answers Claude itself in an app, and Codex reaches the machine through TJ in an app.

- **B1, B3:** it reverts cleanly and touches no shared data.
- **B2, B4:** every session opened with TJ, once `tj` updates itself.
- **B5:** yes. A fault in TJ can stop every agent it runs.

---

## 6. Open questions

- [ ] Whether to build this, knowing that a missing or broken `tj` then stops every agent it opened until it is fixed (owner: Tommy)

Sources: #884, #1058 and #1056, TJ at `3bc0e209`, and tests of Claude Code 2.1.332 and Codex 0.172.0, run on 2 Jan 2027 as [the design](design.md#11-what-was-checked) says.
